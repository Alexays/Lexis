//! HLS playlists (RFC 8216).

use std::io;
use std::time::Duration;

pub struct Segment<'a> {
    pub address: &'a str,
    /// The address of its initialization section.
    pub map: Option<&'a str>,
    /// Its media sequence number.
    pub number: u64,
    /// In milliseconds, as `date`, when it starts by the server's clock.
    pub length: i64,
    pub date: Option<i64>,
}

pub struct Media<'a> {
    pub target: Duration,
    pub ended: bool,
    pub segments: Vec<Segment<'a>>,
}

pub fn is_master(text: &str) -> bool {
    text.contains("#EXT-X-STREAM-INF")
}

/// The addresses a master playlist gives of the largest picture this reads, the first of equals, and
/// of its sound when that is not in the picture's segments.
pub fn choose(text: &str) -> io::Result<(&str, Option<&str>)> {
    const READ: [&str; 6] = ["avc1", "avc3", "mp4a.40.2", "mp4a.40.5", "wvtt", "stpp"];
    let mut best: Option<((u32, Option<u64>), &str, Option<&str>)> = None;
    let mut variant = None;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(list) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let codecs = attribute(list, "CODECS").unwrap_or("avc1");
            let height = attribute(list, "RESOLUTION")
                .and_then(|size| size.split_once(['x', 'X'])?.1.parse::<u32>().ok())
                .unwrap_or(0);
            let rate = attribute(list, "BANDWIDTH").and_then(|rate| rate.parse::<u64>().ok());
            let read = (codecs.split(','))
                .all(|codec| READ.iter().any(|read| codec.trim().starts_with(read)));
            variant = (read && codecs.contains("avc") && height <= 1080)
                .then(|| ((height, rate), attribute(list, "AUDIO")));
        } else if !line.starts_with('#') {
            if let Some((size, sound)) = variant.take() {
                if best.is_none_or(|(most, ..)| size > most) {
                    best = Some((size, line, sound));
                }
            }
        }
    }
    let (_, picture, group) = best
        .ok_or_else(|| io::Error::other("the channel has no H.264 picture up to 1080p with AAC"))?;
    let sounds = || {
        (text
            .lines()
            .filter_map(|line| line.trim().strip_prefix("#EXT-X-MEDIA:")))
        .filter(|list| {
            attribute(list, "TYPE") == Some("AUDIO") && attribute(list, "GROUP-ID") == group
        })
    };
    let sound = (sounds().find(|list| attribute(list, "DEFAULT") == Some("YES")))
        .or_else(|| sounds().next())
        .and_then(|list| attribute(list, "URI"));
    Ok((picture, sound))
}

pub fn media(text: &str) -> io::Result<Media<'_>> {
    if !text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("#EXTM3U")
    {
        return Err(io::Error::other(
            "the channel's address gives no HLS playlist",
        ));
    }
    let mut media = Media {
        target: Duration::from_secs(1),
        ended: false,
        segments: Vec::new(),
    };
    let (mut number, mut length, mut date, mut map) = (0u64, 0, None, None);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (tag, value) = line.split_once(':').unwrap_or((line, ""));
        match tag {
            "#EXTINF" => {
                let seconds = value
                    .split(',')
                    .next()
                    .and_then(|s| s.trim().parse::<f64>().ok());
                length = (seconds.unwrap_or(0.0).clamp(0.0, 3600.0) * 1000.0) as i64;
            }
            "#EXT-X-TARGETDURATION" => {
                media.target = Duration::from_secs(value.trim().parse().unwrap_or(1).clamp(1, 30));
            }
            "#EXT-X-MEDIA-SEQUENCE" => number = value.trim().parse().unwrap_or(0),
            "#EXT-X-PROGRAM-DATE-TIME" => date = self::date(value).or(date),
            "#EXT-X-MAP" if attribute(value, "BYTERANGE").is_none() => {
                map = attribute(value, "URI")
            }
            "#EXT-X-MAP" | "#EXT-X-BYTERANGE" => {
                return Err(io::Error::other(
                    "the channel's segments are parts of a file",
                ));
            }
            "#EXT-X-KEY" if attribute(value, "METHOD") != Some("NONE") => {
                return Err(io::Error::other("the channel is encrypted"));
            }
            "#EXT-X-ENDLIST" => media.ended = true,
            _ if !line.starts_with('#') => {
                media.segments.push(Segment {
                    address: line,
                    map,
                    number,
                    length,
                    date,
                });
                number = number.wrapping_add(1);
                date = date.map(|date| date + length);
            }
            _ => {}
        }
    }
    // a date counts back as well as forth
    let mut date = None;
    for segment in media.segments.iter_mut().rev() {
        segment.date = segment.date.or(date.map(|date| date - segment.length));
        date = segment.date;
    }
    Ok(media)
}

/// `address` as `base`, an absolute one, has it.
pub fn join(base: &str, address: &str) -> String {
    let scheme = base.find("://").map_or(0, |at| at + 3);
    let origin = base[scheme..]
        .find(['/', '?', '#'])
        .map_or(base.len(), |at| scheme + at);
    let path = base[origin..]
        .find(['?', '#'])
        .map_or(base.len(), |at| origin + at);
    let kept = if address.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty() && scheme.bytes().all(|b| b.is_ascii_alphanumeric())
    }) {
        0
    } else if address.starts_with("//") {
        scheme.saturating_sub(2)
    } else if address.starts_with('/') {
        origin
    } else if address.starts_with('?') {
        path
    } else {
        match base[origin..path].rfind('/') {
            Some(at) => origin + at + 1,
            None => return format!("{}/{address}", &base[..origin]),
        }
    };
    format!("{}{address}", &base[..kept])
}

/// An absolute address without its origin and its query.
pub fn path(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    rest.find('/').map_or("", |at| &rest[at..])
}

/// The value of `name` in an attribute list, without its quotes.
fn attribute<'a>(mut list: &'a str, name: &str) -> Option<&'a str> {
    loop {
        let (key, rest) = list.split_once('=')?;
        let (value, rest) = match rest.strip_prefix('"') {
            Some(rest) => {
                let (value, rest) = rest.split_once('"')?;
                (value, rest.trim_start_matches([',', ' ']))
            }
            None => rest.split_once(',').unwrap_or((rest, "")),
        };
        if key.trim() == name {
            return Some(value.trim());
        }
        list = rest;
    }
}

/// An ISO 8601 date and time in milliseconds: what it counts from matters to none, as dates are only
/// compared to each other.
fn date(text: &str) -> Option<i64> {
    let text = text.trim();
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute) = (number(11, 13)?, number(14, 16)?);
    let rest = text.get(17..)?;
    let (seconds, zone) = rest.split_at(rest.find(['Z', 'z', '+', '-']).unwrap_or(rest.len()));
    let seconds = seconds
        .parse::<f64>()
        .ok()
        .filter(|s| (0.0..61.0).contains(s))?;
    let part = |digits: Option<&str>| digits?.parse::<i64>().ok();
    let ahead = part(zone.get(1..3)).unwrap_or(0) * 60
        + part(zone.get(3..).map(|z| z.trim_start_matches(':'))).unwrap_or(0);
    let ahead = if zone.starts_with('-') { -ahead } else { ahead };
    // years that start in March end with the leap day
    let (year, month) = if month < 3 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day;
    let minutes = (days * 24 + hour) * 60 + minute - ahead.clamp(-1440, 1440);
    Some(minutes * 60_000 + (seconds * 1000.0) as i64)
}
