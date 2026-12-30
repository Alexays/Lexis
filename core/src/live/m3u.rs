//! The list of a provider's channels (M3U).

use super::playlist;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read};

const MOST: u64 = 32 << 20;
const MOST_CHANNELS: usize = 20_000;

#[derive(Default, Serialize, Deserialize)]
pub struct List {
    pub read_at: i64,
    /// The addresses of its guides.
    pub guides: Vec<String>,
    pub channels: Vec<Channel>,
}

#[derive(Serialize, Deserialize)]
pub struct Channel {
    /// The same in every reading of the list, and exact as a number of the page's.
    pub id: i64,
    pub number: u32,
    pub name: String,
    pub group: Option<String>,
    pub logo: Option<String>,
    pub address: String,
    /// What its guide calls it.
    pub guide_id: String,
    pub guide_name: String,
}

/// Reads the list found at `base`: the channels alone, a film or an episode is a file.
pub fn read(body: impl Read, base: &str) -> io::Result<List> {
    let mut list = List::default();
    let (mut entry, mut group) = (None, None);
    let mut same: HashMap<String, u32> = HashMap::new();
    for line in BufReader::new(body.take(MOST)).split(b'\n') {
        let line = line?;
        let line = text(&line);
        let line = line.trim_start_matches('\u{feff}').trim();
        if let Some(header) = line.strip_prefix("#EXTM3U") {
            let (found, _) = attributes(header);
            for guide in (["x-tvg-url", "url-tvg"].iter())
                .filter_map(|name| found.get(*name))
                .flat_map(|guides| guides.split(','))
            {
                let guide = playlist::join(base, guide.trim());
                if is_http(&guide) && !list.guides.contains(&guide) {
                    list.guides.push(guide);
                }
            }
        } else if let Some(told) = line.strip_prefix("#EXTINF:") {
            entry = Some(attributes(told));
        } else if let Some(name) = line.strip_prefix("#EXTGRP:") {
            group = Some(name.trim().to_string());
        } else if ["#EXT-X-TARGETDURATION", "#EXT-X-STREAM-INF"]
            .iter()
            .any(|tag| line.starts_with(tag))
        {
            // one channel, whose segments are no channels
            return Ok(List::default());
        } else if !line.is_empty() && !line.starts_with('#') {
            let group = group.take();
            let Some((mut told, name)) = entry.take() else {
                continue;
            };
            let address = playlist::join(base, line);
            let path = playlist::path(&address).to_ascii_lowercase();
            if !is_http(&address) || [".mp4", ".mkv", ".avi"].iter().any(|e| path.ends_with(e)) {
                continue;
            }
            let mut told = |name| told.remove(name).filter(|value| !value.is_empty());
            let guide_id = told("tvg-id").unwrap_or_default();
            let guide_name = told("tvg-name").unwrap_or_default();
            let number = (told("tvg-chno").and_then(|number| number.parse().ok()))
                .unwrap_or(list.channels.len() as u32 + 1);
            let name = [&name, &guide_name, &guide_id]
                .into_iter()
                .find(|name| !name.is_empty())
                .map_or_else(|| number.to_string(), String::clone);
            let key = format!("{guide_id}\n{name}");
            let nth = same.entry(key.clone()).or_default();
            *nth += 1;
            let hash = Sha256::digest(format!("{key}\n{nth}"));
            list.channels.push(Channel {
                // 53 bits
                id: hash[..7].iter().fold(0, |id, &b| (id << 8) | i64::from(b)) >> 3,
                number,
                name,
                group: told("group-title").or(group.filter(|group| !group.is_empty())),
                logo: (told("tvg-logo").map(|logo| playlist::join(base, &logo)))
                    .filter(|logo| is_http(logo)),
                address,
                guide_id,
                guide_name,
            });
            if list.channels.len() == MOST_CHANNELS {
                break;
            }
        }
    }
    Ok(list)
}

pub fn is_http(address: &str) -> bool {
    (address.split_once("://")).is_some_and(|(scheme, _)| {
        ["http", "https"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
    })
}

/// Text in UTF-8, or in latin-1 when it cannot be.
pub fn text(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    }
}

/// The attributes of an entry, their names in small letters, and what comes after the comma that
/// ends them.
fn attributes(mut rest: &str) -> (HashMap<String, String>, String) {
    let mut found = HashMap::new();
    loop {
        rest = rest.trim_start();
        let end = rest
            .find(|c: char| matches!(c, '=' | ',') || c.is_whitespace())
            .unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        if let Some(title) = after.strip_prefix(',') {
            return (found, title.trim().to_string());
        }
        let Some(value) = after.strip_prefix('=') else {
            if after.is_empty() {
                return (found, String::new());
            }
            // the length, which has no name
            rest = after;
            continue;
        };
        let (value, after) = quoted(value).unwrap_or_else(|| {
            let bare = value.trim_start_matches('"');
            bare.split_at(
                bare.find(|c: char| c == ',' || c.is_whitespace())
                    .unwrap_or(bare.len()),
            )
        });
        found
            .entry(name.to_ascii_lowercase())
            .or_insert_with(|| value.trim().to_string());
        rest = after;
    }
}

/// A value in quotes, which may hold some itself: the last one has an attribute, the comma or
/// nothing after it.
fn quoted(value: &str) -> Option<(&str, &str)> {
    let value = value.strip_prefix('"')?;
    value.match_indices('"').find_map(|(at, _)| {
        let after = &value[at + 1..];
        let next = after.trim_start();
        let named = next.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        });
        (next.is_empty() || next.starts_with(',') || named).then(|| (&value[..at], after))
    })
}
