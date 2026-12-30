//! Guides of programmes (XMLTV), read as a stream: only what the channels need is held.

use super::m3u::{is_http, text, Channel};
use crate::index::rows::days_of;
use crate::index::MediaKind;
use crate::metadata::enrich::normalize;
use flate2::bufread::MultiGzDecoder;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read};

/// How far ahead programmes are kept, in seconds.
const AHEAD: i64 = 36 * 3600;
/// What is read of a guide once open, and the longest address of an icon.
const MOST: u64 = 2 << 30;
const ICON: usize = 2 << 10;
/// The longest text or tag read at once, past which no more words are kept, and how many may come
/// before a guide begins.
const PIECE: usize = 64 << 10;
const PROLOGUE: usize = 64;
/// In characters.
const TITLE: usize = 200;
const SUMMARY: usize = 300;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Genre {
    Film,
    Series,
    Sport,
    Kids,
    News,
}

impl Genre {
    /// What TMDB may know it as.
    pub fn kind(self) -> Option<MediaKind> {
        match self {
            Genre::Film => Some(MediaKind::Movie),
            Genre::Series => Some(MediaKind::Show),
            _ => None,
        }
    }

    /// The first that a category names, in French or in English.
    fn of(category: &str) -> Option<Genre> {
        normalize(category).split(' ').find_map(|word| {
            Some(match word {
                "film" | "films" | "movie" | "movies" | "cinema" | "telefilm" | "telefilms" => {
                    Genre::Film
                }
                "serie" | "series" | "feuilleton" | "feuilletons" | "sitcom" | "soap" => {
                    Genre::Series
                }
                "sport" | "sports" | "sportif" | "sportive" | "football" | "soccer" | "rugby"
                | "tennis" | "basketball" | "handball" | "volleyball" | "baseball" | "hockey"
                | "cyclisme" | "cycling" | "athletisme" | "athletics" | "golf" | "boxe"
                | "boxing" => Genre::Sport,
                "jeunesse" | "enfants" | "kids" | "children" | "dessin" | "dessins" | "cartoon"
                | "cartoons" | "animation" => Genre::Kids,
                "info" | "infos" | "information" | "informations" | "news" | "journal"
                | "actualite" | "actualites" => Genre::News,
                _ => return None,
            })
        })
    }
}

/// `stop` is 0 only while its guide is read, when that does not tell it.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Programme {
    pub title: String,
    pub start: i64,
    pub stop: i64,
    pub summary: Option<String>,
    /// A guide kept without it does not read, and is asked for again.
    #[serde(deserialize_with = "Option::deserialize")]
    pub genre: Option<Genre>,
    /// When it was made.
    pub year: Option<u16>,
    /// The address of its picture, which may hold a password.
    pub icon: Option<String>,
}

impl Programme {
    /// About how many bytes it takes.
    fn size(&self) -> usize {
        let texts = self.summary.iter().chain(&self.icon);
        size_of::<Self>() + self.title.len() + texts.map(String::len).sum::<usize>()
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Guide {
    pub read_at: i64,
    /// When it could not be read again since.
    #[serde(skip)]
    pub failed_at: Option<i64>,
    /// About how many bytes it takes.
    pub held: usize,
    /// Programmes in their order, none over another.
    lists: Vec<Vec<Programme>>,
    /// Which of the lists is a channel's: several channels may show the same.
    of: HashMap<i64, usize>,
    icons: HashMap<i64, String>,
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

    /// Reads a guide, compressed or not, for `channels`, and holds up to `room` bytes of it: one that
    /// fails gives nothing.
    pub fn read(
        mut body: impl Read,
        channels: &[&Channel],
        room: usize,
        now: i64,
    ) -> io::Result<Guide> {
        let mut head = Vec::new();
        body.by_ref().take(2).read_to_end(&mut head)?;
        let body = BufReader::with_capacity(PIECE, head.chain(body));
        let named: Vec<_> = (channels.iter())
            .map(|&channel| {
                let names = [&channel.guide_name, &channel.name].map(|name| name.to_lowercase());
                (channel, names)
            })
            .collect();
        let mut guide = Guide {
            read_at: now,
            ..Default::default()
        };
        let found = if head == [0x1f, 0x8b] {
            let open = BufReader::with_capacity(PIECE, MultiGzDecoder::new(body).take(MOST));
            guide.scan(open, &named, room, now)?
        } else {
            guide.scan(body.take(MOST), &named, room, now)?
        };
        guide.give(found, &named, room);
        Ok(guide)
    }

    /// What a guide tells of its channels that one of `named` may be.
    fn scan(
        &mut self,
        body: impl BufRead,
        named: &[(&Channel, [String; 2])],
        room: usize,
        now: i64,
    ) -> io::Result<HashMap<String, Found>> {
        let ids: HashSet<&str> = (named.iter().map(|(channel, _)| &channel.guide_id[..]))
            .filter(|id| !id.is_empty())
            .collect();
        let known: HashSet<&String> = (named.iter().flat_map(|(_, names)| names))
            .filter(|name| !name.is_empty())
            .collect();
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
        // a rating has icons of its own
        let mut rated = false;
        let mut before = Some(0);
        while self.held < room && pieces.next()? {
            let raw = pieces.tag.strip_prefix(b"![CDATA[");
            if let Some(words) = words.as_mut().filter(|words| words.len() < PIECE) {
                words.push_str(&unescape(&text(&pieces.text)));
                words.push_str(&text(
                    raw.map_or(&[], |raw| raw.strip_suffix(b"]]").unwrap_or(raw)),
                ));
            }
            if raw.is_some() {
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
                    let icon = match (&mut channel, &mut programme) {
                        (Some((_, channel)), _) => Some(&mut channel.icon),
                        (_, Some((_, programme))) if !rated => Some(&mut programme.icon),
                        _ => None,
                    };
                    if let Some(icon) = icon {
                        let told = || {
                            attribute(&text(tag), "src")
                                .filter(|src| is_http(src) && src.len() < ICON)
                        };
                        *icon = icon.take().or_else(told);
                    }
                }
                (b"rating" | b"star-rating", _) => rated = !ends && !tag.ends_with(b"/"),
                (b"programme", false) => {
                    rated = false;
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
                (b"display-name" | b"title" | b"desc" | b"category" | b"date", false) => {
                    let kept = channel.is_some() || programme.is_some();
                    words = (kept && !tag.ends_with(b"/")).then(String::new);
                }
                (b"display-name", true) => {
                    if let (Some(words), Some((_, channel))) = (words.take(), &mut channel) {
                        let name = words.trim().to_lowercase();
                        if known.contains(&name) {
                            channel.names.insert(name);
                        }
                    }
                }
                (b"title" | b"desc" | b"category" | b"date", true) => {
                    if let (Some(words), Some((_, programme))) = (words.take(), &mut programme) {
                        // the first is in the guide's own language
                        match name {
                            b"desc" => {
                                let summary =
                                    || Some(cut(&words, SUMMARY)).filter(|s| !s.is_empty());
                                programme.summary = programme.summary.take().or_else(summary);
                            }
                            b"category" => {
                                programme.genre = programme.genre.or_else(|| Genre::of(&words));
                            }
                            b"date" => {
                                programme.year =
                                    words.trim().get(..4).and_then(|year| year.parse().ok());
                            }
                            _ if programme.title.is_empty() => {
                                programme.title = cut(&words, TITLE);
                            }
                            _ => {}
                        }
                    }
                }
                (b"channel", true) => {
                    if let Some((id, told)) = channel.take() {
                        if ids.contains(&id[..]) || !told.names.is_empty() {
                            let size = |text: &String| text.len() + size_of::<String>();
                            let texts = told.names.iter().chain(&told.icon).chain([&id]);
                            self.held += texts.map(size).sum::<usize>() + size_of::<Found>();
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
    fn give(
        &mut self,
        mut found: HashMap<String, Found>,
        channels: &[(&Channel, [String; 2])],
        room: usize,
    ) {
        for found in found.values_mut() {
            self.held += found.settle(room.saturating_sub(self.held));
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
        for (channel, names) in channels {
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
    /// Those a channel of the list has too, in small letters.
    names: HashSet<String>,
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
        let size = programme.size();
        self.programmes.push(programme);
        size
    }

    /// Has each programme end where the next begins, at the latest: one that a shorter one came into
    /// goes on after it, for as long as there is room. Tells how much that takes.
    fn settle(&mut self, room: usize) -> usize {
        let mut programmes = std::mem::take(&mut self.programmes);
        programmes.extend(self.open.take());
        programmes.sort_by_key(|programme| programme.start);
        programmes.dedup_by_key(|programme| programme.start);
        let told = &mut self.programmes;
        told.reserve_exact(programmes.len());
        // the one that was to end last, and when
        let (mut long, mut until) = (0, 0);
        let mut more = 0;
        let end = Programme {
            start: i64::MAX,
            ..Default::default()
        };
        for programme in programmes.into_iter().chain([end]) {
            if let Some(last) = told.last_mut() {
                if last.stop == 0 || last.stop > programme.start {
                    last.stop = programme.start;
                }
                let (start, stop) = (last.stop, until.min(programme.start));
                if start < stop && more < room {
                    let rest = told[long].clone();
                    more += rest.size();
                    told.push(Programme {
                        start,
                        stop,
                        ..rest
                    });
                }
            }
            if programme.stop > until {
                (long, until) = (told.len(), programme.stop);
            }
            told.push(programme);
        }
        told.retain(|programme| (1..i64::MAX).contains(&programme.stop));
        more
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
        let mut quotes = 0;
        while self.tag.len() < PIECE {
            let before = self.tag.len();
            let read = upto(b'>', &mut self.tag)?;
            quotes += self.tag[before..].iter().filter(|&&b| b == b'"').count();
            let whole = match &self.tag[..] {
                tag if tag.starts_with(b"!--") => tag.ends_with(b"-->"),
                tag if tag.starts_with(b"![CDATA[") => tag.ends_with(b"]]>"),
                _ => quotes % 2 == 0,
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

/// `YYYYMMDDhhmmss` or its beginning, then the zone, UTC when there is none. One told by its name may
/// be any of several.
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
        _ if ["", "Z", "UTC", "GMT"].contains(&&zone[..]) => 0,
        _ => return None,
    };
    Some(((day * 24 + clock[0]) * 60 + clock[1] - ahead) * 60 + clock[2])
}
