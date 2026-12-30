//! The list of a provider's channels (M3U).

use super::playlist;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read};

const MOST: u64 = 32 << 20;
const MOST_CHANNELS: usize = 20_000;
const MOST_GUIDES: usize = 12;
/// The attributes that are read.
const KNOWN: [&str; 7] = [
    "x-tvg-url",
    "url-tvg",
    "tvg-id",
    "tvg-name",
    "tvg-chno",
    "tvg-logo",
    "group-title",
];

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
    // what tells each channel from the others
    let mut keys = Vec::new();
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
                let more = list.guides.len() < MOST_GUIDES && !list.guides.contains(&guide);
                if more && is_http(&guide) {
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
            let path = playlist::path(&address);
            let file = path.to_ascii_lowercase();
            if !is_http(&address) || [".mp4", ".mkv", ".avi"].iter().any(|e| file.ends_with(e)) {
                continue;
            }
            let mut told = |name| told.remove(name).filter(|value| !value.is_empty());
            let guide_id = told("tvg-id").unwrap_or_default();
            let guide_name = told("tvg-name").unwrap_or_default();
            let number = (told("tvg-chno").and_then(|number| number.parse().ok()))
                .unwrap_or(list.channels.len() as u32 + 1);
            let name = [&name, &guide_name, &guide_id]
                .into_iter()
                .find(|name| !name.is_empty());
            keys.push(format!("{guide_id}\n{}", name.map_or(path, |name| name)));
            list.channels.push(Channel {
                id: 0,
                number,
                name: name.map_or_else(|| number.to_string(), String::clone),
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
    // groups are renamed: one tells a channel only from others of its name
    let (mut twins, mut same) = (HashMap::new(), HashMap::new());
    for key in &keys {
        *twins.entry(key).or_insert(0) += 1;
    }
    for (channel, key) in list.channels.iter_mut().zip(&keys) {
        let group = channel.group.as_ref().filter(|_| twins[key] > 1);
        let nth = same.entry((key, group.cloned())).or_insert(0);
        *nth += 1;
        let hash = Sha256::digest(format!("{key}\n{group:?}\n{nth}"));
        // 53 bits
        channel.id = hash[..7].iter().fold(0, |id, &b| (id << 8) | i64::from(b)) >> 3;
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

/// The known attributes of an entry, and what comes after the comma that ends them.
fn attributes(mut rest: &str) -> (HashMap<&'static str, String>, String) {
    let mut found = HashMap::new();
    // once no quote left ends a value, none ends a later one
    let mut ends = true;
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
        let inside = value.strip_prefix('"').filter(|_| ends);
        let ended = inside.and_then(quoted);
        ends &= inside.is_none() || ended.is_some();
        let (value, after) = ended.unwrap_or_else(|| {
            let bare = value.trim_start_matches('"');
            bare.split_at(
                bare.find(|c: char| c == ',' || c.is_whitespace())
                    .unwrap_or(bare.len()),
            )
        });
        if let Some(known) = KNOWN.iter().find(|known| name.eq_ignore_ascii_case(known)) {
            (found.entry(*known)).or_insert_with(|| value.trim().to_string());
        }
        rest = after;
    }
}

/// What goes on as a value in quotes, which may hold some itself: the last one has an attribute, the
/// comma or nothing after it.
fn quoted(value: &str) -> Option<(&str, &str)> {
    value.match_indices('"').find_map(|(at, _)| {
        let after = &value[at + 1..];
        let next = after.trim_start();
        // no further than the name: each quote of a long line is looked at
        let named =
            next.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || "-_".contains(c));
        let named = named.len() < next.len() && named.starts_with('=');
        (next.is_empty() || next.starts_with(',') || named).then(|| (&value[..at], after))
    })
}
