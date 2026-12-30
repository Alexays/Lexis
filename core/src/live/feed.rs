//! One playlist followed: which segment comes next, and what it holds.

use super::{mp4, playlist, ts, Unit, PICTURE, SOUND};
use crate::plex::client::STREAM_READ_TIMEOUT;
use crate::source::Outlook;
use std::collections::VecDeque;
use std::io::{self, Read};
use std::time::{Duration, Instant};

const MOST_PLAYLIST: u64 = 8 << 20;
const MOST_MAP: u64 = 1 << 20;
const MOST_SEGMENT: u64 = 64 << 20;
/// How many segments before the end of its playlist a channel starts.
const BEHIND: usize = 3;
/// How many times a segment is asked for before it is left, when the one before it came.
const TRIES: u8 = 3;
/// The longest pause after a failure, or after a playlist with nothing new.
const MOST_PAUSE: Duration = Duration::from_secs(5);
/// How many target durations a playlist without the last segment taken is another server's, before
/// it is the channel's.
const PATIENCE: u32 = 3;

/// A segment by what tells it from the others.
#[derive(Clone)]
struct Place {
    address: String,
    number: u64,
    /// The date it ends at.
    end: Option<i64>,
}

struct Listed {
    place: Place,
    map: Option<String>,
}

pub struct Feed {
    agent: ureq::Agent,
    /// The channel's own address, and that of the playlist it led to.
    channel: String,
    address: String,
    /// Which tracks it gives.
    kinds: [bool; 2],
    /// Where the sound is, when it is not with the picture.
    sound: Option<String>,
    /// The last segment taken or left, and those after it.
    last: Option<Place>,
    listed: VecDeque<Listed>,
    /// How long a segment lasts at most.
    target: Duration,
    /// When the playlist is to be asked for again, when the next segment is, and when there last was
    /// a new one.
    ask: Instant,
    rest: Instant,
    news: Option<Instant>,
    /// How many times in a row it gave nothing, why it last failed, and how many more times the next
    /// segment is asked for.
    misses: u32,
    pub failed: Option<io::Error>,
    tries: u8,
    /// The initialization section `mp4` knows.
    map: Option<String>,
    ts: ts::Ts,
    mp4: mp4::Segments,
}

impl Feed {
    pub fn new(channel: &str) -> Feed {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(STREAM_READ_TIMEOUT)
            .build();
        Feed {
            agent,
            channel: channel.to_string(),
            address: channel.to_string(),
            kinds: [true; 2],
            sound: None,
            last: None,
            listed: VecDeque::new(),
            target: Duration::ZERO,
            ask: Instant::now(),
            rest: Instant::now(),
            news: None,
            misses: 0,
            failed: None,
            tries: 1,
            map: None,
            ts: ts::Ts::default(),
            mp4: mp4::Segments::default(),
        }
    }

    /// The feed of the sound that is not with this picture, from where the picture starts.
    pub fn sound(&mut self) -> Option<Feed> {
        let address = self.sound.clone()?;
        self.kinds[SOUND] = false;
        Some(Feed {
            agent: self.agent.clone(),
            address,
            kinds: [false, true],
            last: self.last.clone(),
            ..Feed::new(&self.channel)
        })
    }

    /// When a step is worth taking.
    pub fn due(&self) -> Instant {
        match self.listed.is_empty() {
            true => self.ask,
            false => self.rest,
        }
    }

    /// Whether it gave nothing the last time.
    pub fn still(&self) -> bool {
        self.misses > 0
    }

    /// Whether that was all it had.
    pub fn spent(&self) -> bool {
        self.still() && self.listed.is_empty()
    }

    /// Asks for the next segment, or for the playlist, and gives what came of it. No failure is the
    /// channel's end: the playlist is asked for again later, and a segment a few times.
    pub fn step(&mut self) -> Vec<Unit> {
        let now = Instant::now();
        if self.listed.is_empty() || self.ask <= now {
            self.ask = match self.list() {
                Ok(true) => now + self.target,
                Ok(false) => self.miss(None, self.target / 2),
                Err(e) => {
                    // the address the channel led to may have been a session's
                    self.address.clone_from(&self.channel);
                    self.miss(Some(e), self.target / 2)
                }
            };
            return Vec::new();
        }
        let units = match self.segment() {
            Ok(units) => {
                (self.misses, self.failed, self.tries) = (0, None, TRIES);
                units
            }
            Err(e) => {
                self.rest = self.miss(Some(e), self.target / 4);
                self.tries -= 1;
                if self.tries > 0 {
                    return Vec::new();
                }
                // the next one is not given as long, until one comes
                (self.rest, self.tries) = (now, 1);
                let mut units = Vec::new();
                self.ts.leave(&mut units);
                units
            }
        };
        self.last = self.listed.pop_front().map(|segment| segment.place);
        units
    }

    /// Counts a time without anything, and tells when the next is, later each time.
    fn miss(&mut self, failed: Option<io::Error>, pause: Duration) -> Instant {
        self.failed = failed;
        self.misses += 1;
        Instant::now() + (pause * self.misses).min(MOST_PAUSE)
    }

    /// What the next segment holds: all of it, or a failure that leaves everything as it was.
    fn segment(&mut self) -> io::Result<Vec<Unit>> {
        let Listed { place, map } = &self.listed[0];
        let mut units = Vec::new();
        if *map != self.map {
            self.map = None;
            if let Some(map) = map {
                let (bytes, _) = self.load(map, MOST_MAP)?;
                self.mp4.start(&bytes, self.kinds, &mut units)?;
            }
        }
        let (bytes, _) = self.load(&place.address, MOST_SEGMENT)?;
        let mut ts = self.ts.clone();
        match map {
            Some(_) if bytes.first() != Some(&ts::SYNC) => self.mp4.read(&bytes, &mut units)?,
            _ => ts.read(&bytes, self.kinds, &mut units)?,
        }
        self.ts = ts;
        self.map.clone_from(map);
        Ok(units)
    }

    /// Asks for the playlist and lists the segments that come after the last one taken: tells whether
    /// there are.
    fn list(&mut self) -> io::Result<bool> {
        let asked = Instant::now();
        let (text, from) = self.playlist()?;
        let media = playlist::media(&text)?;
        self.target = media.target;
        let address = |segment: &playlist::Segment| playlist::join(&from, segment.address);
        let place = |segment: &playlist::Segment| Place {
            address: address(segment),
            number: segment.number,
            end: segment.date.map(|date| date + segment.length),
        };
        let segments = &media.segments;
        let lost = self
            .news
            .is_none_or(|news| news.elapsed() >= PATIENCE * media.target);
        let found = self.last.as_ref().and_then(|last| {
            let find = |is: &dyn Fn(&playlist::Segment) -> bool| segments.iter().rposition(is);
            // without the origin and the query, which may hold a session
            let path = |s: &playlist::Segment| {
                playlist::path(&address(s)) == playlist::path(&last.address)
            };
            let same = |s: &playlist::Segment| s.number == last.number;
            let apart = |s: &playlist::Segment| Some((s.date? + s.length - last.end?).abs());
            let near = |s: &playlist::Segment| apart(s).is_some_and(|apart| apart <= s.length / 2);
            let at = find(&path);
            // a path that repeats is not enough
            let at = match at.and_then(|at| at.checked_sub(1)) {
                Some(before) if path(&segments[before]) => {
                    find(&|s| same(s) && path(s)).or_else(|| find(&|s| address(s) == last.address))
                }
                _ => at,
            };
            at.or_else(|| find(&|s| same(s) && (near(s) || apart(s).is_none())))
                .or_else(|| find(&|s| lost && near(s)))
        });
        let next = match found {
            Some(at) => at + 1,
            None if lost => segments.len().saturating_sub(BEHIND),
            None => return Ok(false),
        };
        if let Some(before) = next.checked_sub(1) {
            self.last = Some(place(&segments[before]));
        }
        self.listed = (segments[next..].iter())
            .map(|segment| Listed {
                place: place(segment),
                map: segment.map.map(|map| playlist::join(&from, map)),
            })
            .collect();
        if self.listed.is_empty() {
            return Ok(false);
        }
        self.news = Some(asked);
        Ok(true)
    }

    /// The text of the playlist and where it was found.
    fn playlist(&mut self) -> io::Result<(String, String)> {
        for _ in 0..3 {
            let (bytes, from) = self.load(&self.address, MOST_PLAYLIST)?;
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if !playlist::is_master(&text) {
                self.address.clone_from(&from);
                return Ok((text, from));
            }
            let (picture, sound) = playlist::choose(&text)?;
            let sound = sound.map(|sound| playlist::join(&from, sound));
            self.address = match self.kinds[PICTURE] {
                true => playlist::join(&from, picture),
                false => sound.clone().unwrap_or_default(),
            };
            self.sound = sound;
        }
        Err(io::Error::other(
            "the channel's playlists only name each other",
        ))
    }

    /// All of a file, and the address it was found at. The time is that of the whole request: a read
    /// timeout does not hold on a connection used again, nor against a byte now and then.
    fn load(&self, address: &str, most: u64) -> io::Result<(Vec<u8>, String)> {
        let time = STREAM_READ_TIMEOUT.max(self.target);
        let request = self.agent.get(address).timeout(time);
        let response = request.call().map_err(failure)?;
        let from = response.get_url().to_string();
        let mut bytes = Vec::new();
        (response.into_reader().take(most).read_to_end(&mut bytes)).map_err(cut)?;
        if bytes.len() as u64 == most {
            return Err(io::Error::other("the channel sends a file without an end"));
        }
        Ok((bytes, from))
    }
}

fn cut(e: io::Error) -> io::Error {
    Outlook::cut(&e).error(e)
}

/// Never the address, which may hold a session.
fn failure(e: ureq::Error) -> io::Error {
    let outlook = Outlook::asked(&e);
    outlook.error(io::Error::other(match e {
        ureq::Error::Status(code, _) => format!("the channel's server answers {code}"),
        ureq::Error::Transport(t) => t.kind().to_string(),
    }))
}
