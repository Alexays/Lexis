//! Guides of programmes (XMLTV), read as a stream: only what the channels need is held.

use super::m3u::{is_http, text, Channel};
use crate::index::rows::days_of;
use flate2::bufread::MultiGzDecoder;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read};

/// How far ahead programmes are kept, in seconds.
const AHEAD: i64 = 36 * 3600;
/// What is read of a guide once open, and what is held of all of them.
const MOST: u64 = 2 << 30;
const MOST_HELD: usize = 32 << 20;
/// The longest text or tag read at once, and how many may come before a guide begins.
const PIECE: usize = 64 << 10;
const PROLOGUE: usize = 64;
/// In characters.
const TITLE: usize = 200;
const SUMMARY: usize = 300;

/// `stop` is 0 only while its guide is read, when that does not tell it.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Programme {
    pub title: String,
    pub start: i64,
    pub stop: i64,
    pub summary: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Guide {
    pub read_at: i64,
    /// Programmes in their order, none over another.
    lists: Vec<Vec<Programme>>,
    /// Which of the lists is a channel's: several channels may show the same.
    of: HashMap<i64, usize>,
    icons: HashMap<i64, String>,
    #[serde(skip)]
    held: usize,
}

impl Guide {
    /// The programmes of a channel that are not over at `now`.
    pub fn coming(&self, channel: i64, now: i64) -> &[Programme] {
        let list = self.of.get(&channel).map_or(&[][..], |&at| &self.lists[at]);
        &list[list.partition_point(|programme| programme.stop <= now)..]
    }

    pub fn icon(&self, channel: i64) -> Option<&String> {
        self.icons.get(&channel)
    }

    /// When the last programme ends.
    pub fn until(&self) -> Option<i64> {
        (self.lists.iter())
            .filter_map(|list| Some(list.last()?.stop))
            .max()
    }

    /// Whether another guide has nothing to add.
    pub fn is_full(&self, channels: &[Channel]) -> bool {
        self.held >= MOST_HELD || channels.iter().all(|c| self.of.contains_key(&c.id))
    }

    /// Gives the channels without programmes those another guide has.
    pub fn fill(&mut self, other: &Guide, channels: &[Channel]) {
        for &Channel { id, .. } in channels {
            if let (false, Some(&at)) = (self.of.contains_key(&id), other.of.get(&id)) {
                self.of.insert(id, self.lists.len());
                self.lists.push(other.lists[at].clone());
            }
            if let Some(icon) = other.icon(id) {
                self.icons.entry(id).or_insert_with(|| icon.clone());
            }
        }
    }

    /// Reads a guide, compressed or not, for the channels without programmes: one that fails gives
    /// nothing.
    pub fn read(&mut self, mut body: impl Read, channels: &[Channel], now: i64) -> io::Result<()> {
        let mut head = Vec::new();
        body.by_ref().take(2).read_to_end(&mut head)?;
        let body = BufReader::with_capacity(PIECE, head.chain(body));
        let left: Vec<_> = (channels.iter())
            .filter(|channel| !self.of.contains_key(&channel.id))
            .map(|channel| {
                let names = [&channel.guide_name, &channel.name].map(|name| name.to_lowercase());
                (channel, names)
            })
            .collect();
        let held = self.held;
        let found = if head == [0x1f, 0x8b] {
            let open = BufReader::with_capacity(PIECE, MultiGzDecoder::new(body).take(MOST));
            self.scan(open, &left, now)
        } else {
            self.scan(body.take(MOST), &left, now)
        };
        if found.is_err() {
            self.held = held;
        }
        self.give(found?, &left);
        Ok(())
    }

    /// What a guide tells of its channels that one of `left` may be.
    fn scan(
        &mut self,
        body: impl BufRead,
        left: &[(&Channel, [String; 2])],
        now: i64,
    ) -> io::Result<HashMap<String, Found>> {
        let ids: HashSet<&str> = (left.iter().map(|(channel, _)| &channel.guide_id[..]))
            .filter(|id| !id.is_empty())
            .collect();
        let known: HashSet<&String> = left.iter().flat_map(|(_, names)| names).collect();
        let mut pieces = Pieces {
            body,
            text: Vec::new(),
            tag: Vec::new(),
        };
        let mut found: HashMap<String, Found> = HashMap::new();
        let mut channel: Option<(String, Found)> = None;
        let mut programme: Option<(String, Programme)> = None;
        // what the element says, when it is one to keep
        let mut words: Option<String> = None;
        let mut before = Some(0);
        while self.held < MOST_HELD && pieces.next()? {
            if let Some(words) = &mut words {
                words.push_str(&unescape(&text(&pieces.text)));
            }
            if let Some(raw) = pieces.tag.strip_prefix(b"![CDATA[") {
                if let Some(words) = &mut words {
                    words.push_str(&text(raw.strip_suffix(b"]]").unwrap_or(raw)));
                }
                continue;
            }
            let (ends, tag) = match pieces.tag.strip_prefix(b"/") {
                Some(tag) => (true, tag),
                None => (false, &pieces.tag[..]),
            };
            let name = (tag.split(|&b| b.is_ascii_whitespace() || b == b'/').next()).unwrap_or(tag);
            if let Some(count) = &mut before {
                *count += 1;
                match name {
                    b"tv" => before = None,
                    _ if *count > PROLOGUE => break,
                    _ => {}
                }
                continue;
            }
            match (name, ends) {
                (b"channel", false) => {
                    channel = attribute(&text(tag), "id").map(|id| (id, Found::default()));
                }
                (b"icon", false) => {
                    if let Some((_, Found { icon, .. })) = &mut channel {
                        let told = || attribute(&text(tag), "src").filter(|src| is_http(src));
                        *icon = icon.take().or_else(told);
                    }
                }
                (b"programme", false) => {
                    let tag = text(tag);
                    let at = |name| time(&attribute(&tag, name)?);
                    programme = attribute(&tag, "channel")
                        .filter(|id| ids.contains(&id[..]) || found.contains_key(id))
                        .and_then(|id| {
                            let start = at("start").filter(|&start| start < now + AHEAD)?;
                            let stop = at("stop").filter(|&stop| stop > start).unwrap_or(0);
                            let programme = Programme {
                                start,
                                stop,
                                ..Default::default()
                            };
                            Some((id, programme))
                        });
                }
                (b"display-name" | b"title" | b"desc", false) => {
                    let kept = channel.is_some() || programme.is_some();
                    words = (kept && !tag.ends_with(b"/")).then(String::new);
                }
                (b"display-name", true) => {
                    if let (Some(words), Some((_, channel))) = (words.take(), &mut channel) {
                        channel.names.push(words.trim().to_lowercase());
                    }
                }
                (b"title" | b"desc", true) => {
                    if let (Some(words), Some((_, programme))) = (words.take(), &mut programme) {
                        // the first is in the guide's own language
                        if name == b"desc" {
                            let summary = || Some(cut(&words, SUMMARY)).filter(|s| !s.is_empty());
                            programme.summary = programme.summary.take().or_else(summary);
                        } else if programme.title.is_empty() {
                            programme.title = cut(&words, TITLE);
                        }
                    }
                }
                (b"channel", true) => {
                    if let Some((id, told)) = channel.take() {
                        if ids.contains(&id[..]) || told.names.iter().any(|n| known.contains(n)) {
                            let found = found.entry(id).or_default();
                            found.names.extend(told.names);
                            found.icon = found.icon.take().or(told.icon);
                        }
                    }
                }
                (b"programme", true) => {
                    if let Some((id, programme)) = programme.take() {
                        self.held += found.entry(id).or_default().take(programme, now);
                    }
                }
                _ => {}
            }
        }
        match before {
            Some(_) => Err(io::Error::other("no guide of programmes")),
            None => Ok(found),
        }
    }

    /// Gives the channels what was found under their id, else under one of their names.
    fn give(&mut self, mut found: HashMap<String, Found>, left: &[(&Channel, [String; 2])]) {
        for found in found.values_mut() {
            found.settle();
        }
        let mut named: HashMap<&String, &String> = HashMap::new();
        let rank = |id: &String| found[id].programmes.is_empty();
        for (id, Found { names, .. }) in &found {
            for name in names {
                let other = named.entry(name).or_insert(id);
                if (rank(id), id) < (rank(other), *other) {
                    *other = id;
                }
            }
        }
        let mut chosen = Vec::new();
        for (channel, names) in left {
            let called = names.iter().filter_map(|name| named.get(name).copied());
            let mut ids = std::iter::once(&channel.guide_id)
                .chain(called)
                .filter_map(|id| Some((id, found.get(id)?)));
            if channel.logo.is_none() {
                if let Some(icon) = ids.clone().find_map(|(_, found)| found.icon.clone()) {
                    self.icons.entry(channel.id).or_insert(icon);
                }
            }
            if let Some((id, _)) = ids.find(|(_, found)| !found.programmes.is_empty()) {
                chosen.push((channel.id, id.clone()));
            }
        }
        let mut placed: HashMap<String, usize> = HashMap::new();
        for (channel, id) in chosen {
            let at = *placed.entry(id).or_insert_with_key(|id| {
                let programmes = found.remove(id).map(|found| found.programmes);
                self.lists.push(programmes.unwrap_or_default());
                self.lists.len() - 1
            });
            self.of.insert(channel, at);
        }
    }
}

/// What a guide tells of one of its channels.
#[derive(Default)]
struct Found {
    names: Vec<String>,
    icon: Option<String>,
    programmes: Vec<Programme>,
    /// When the last programme to have begun did, and that one when it does not tell its end.
    began: i64,
    open: Option<Programme>,
}

impl Found {
    /// Keeps a programme that is not over, and tells how much that takes.
    fn take(&mut self, programme: Programme, now: i64) -> usize {
        if programme.start <= now && programme.start >= self.began {
            self.began = programme.start;
            self.open = None;
        }
        let Programme { start, stop, .. } = programme;
        if programme.title.is_empty() || (1..=now).contains(&stop) {
            return 0;
        }
        if stop == 0 && start <= now {
            if start == self.began {
                self.open = Some(programme);
            }
            return 0;
        }
        let words = programme.title.len() + programme.summary.as_ref().map_or(0, String::len);
        self.programmes.push(programme);
        words + size_of::<Programme>()
    }

    /// Has each programme end where the next begins, at the latest.
    fn settle(&mut self) {
        let programmes = &mut self.programmes;
        programmes.extend(self.open.take());
        programmes.sort_by_key(|programme| programme.start);
        programmes.dedup_by_key(|programme| programme.start);
        let mut next = 0;
        for programme in programmes.iter_mut().rev() {
            if programme.stop == 0 || (1..programme.stop).contains(&next) {
                programme.stop = next;
            }
            next = programme.start;
        }
        programmes.retain(|programme| programme.stop > 0);
        programmes.shrink_to_fit();
    }
}

/// A document as its tags, each with the text before it.
struct Pieces<R> {
    body: R,
    text: Vec<u8>,
    /// Without its brackets, and empty after a text that goes on.
    tag: Vec<u8>,
}

impl<R: BufRead> Pieces<R> {
    fn next(&mut self) -> io::Result<bool> {
        self.text.clear();
        self.tag.clear();
        let mut upto = |end: u8, piece: &mut Vec<u8>| {
            (self.body.by_ref().take(PIECE as u64)).read_until(end, piece)
        };
        upto(b'<', &mut self.text)?;
        if self.text.pop_if(|last| *last == b'<').is_none() {
            return Ok(!self.text.is_empty());
        }
        while self.tag.len() < PIECE {
            let read = upto(b'>', &mut self.tag)?;
            let whole = match &self.tag[..] {
                tag if tag.starts_with(b"!--") => tag.ends_with(b"-->"),
                tag if tag.starts_with(b"![CDATA[") => tag.ends_with(b"]]>"),
                tag => tag.iter().filter(|&&b| b == b'"').count() % 2 == 0,
            };
            if whole || read == 0 {
                break;
            }
        }
        self.tag.pop_if(|last| *last == b'>');
        Ok(true)
    }
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        let (key, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, next) = after[1..].split_once(quote)?;
        if key.split_whitespace().next_back() == Some(name) {
            return Some(unescape(value));
        }
        rest = next;
    }
}

fn unescape(raw: &str) -> String {
    let mut parts = raw.split('&');
    let mut plain = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let known = part.split_once(';').and_then(|(name, rest)| {
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let number = name.strip_prefix('#')?;
                    char::from_u32(match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    })?
                }
            };
            Some((c, rest))
        });
        plain.push(known.map_or('&', |(c, _)| c));
        plain.push_str(known.map_or(part, |(_, rest)| rest));
    }
    plain
}

/// The words of a text, up to `most` characters.
fn cut(text: &str, most: usize) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some((end, _)) = words.char_indices().nth(most) else {
        return words;
    };
    let word = words[..end].rfind(' ').filter(|&at| at > end / 2);
    [&words[..word.unwrap_or(end)], "..."].concat()
}

/// `YYYYMMDDhhmmss` or its beginning, then the zone, UTC when there is none.
fn time(told: &str) -> Option<i64> {
    let told = told.trim();
    let digits = told
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(told.len());
    let (date, zone) = told.split_at(digits);
    let part = |text: &str, from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let day = days_of(
        part(date, 0, 4)?,
        part(date, 4, 6)? as u32,
        part(date, 6, 8)? as u32,
    );
    let clock = [(8, 10), (10, 12), (12, 14)].map(|(from, to)| part(date, from, to).unwrap_or(0));
    let zone = zone.trim().replace(':', "");
    let ahead = part(&zone, 1, 3).unwrap_or(0) * 60 + part(&zone, 3, 5).unwrap_or(0);
    let ahead = match zone.chars().next() {
        Some('+') => ahead,
        Some('-') => -ahead,
        _ => 0,
    };
    Some(((day * 24 + clock[0]) * 60 + clock[1] - ahead) * 60 + clock[2])
}
