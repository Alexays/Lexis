//! One playlist followed: which segment comes next, and its bytes.

use super::{mp4, playlist, ts, Unit, PICTURE, SOUND};
use crate::plex::client::STREAM_READ_TIMEOUT;
use crate::source::Outlook;
use std::collections::VecDeque;
use std::io::{self, Read};
use std::time::{Duration, Instant};

const MOST_PLAYLIST: u64 = 8 << 20;
const MOST_MAP: u64 = 1 << 20;
/// What is read of a segment at a time.
const CHUNK: u64 = 64 << 10;
/// How many segments before the end of its playlist a channel starts.
const BEHIND: usize = 3;
/// How many times a segment is asked while the server fails, before the next one.
const TRIES: u8 = 3;
/// How many target durations a playlist without the last segment taken is another server's, before
/// it is the channel's.
const PATIENCE: u32 = 3;

/// A segment by what tells it from the others.
#[derive(Clone)]
struct Place {
    /// Its address without the origin and the query, which may hold a session.
    path: String,
    number: u64,
    /// The date it ends at.
    end: Option<i64>,
}

struct Listed {
    place: Place,
    address: String,
    map: Option<String>,
}

pub struct Feed {
    agent: ureq::Agent,
    /// The channel's own address, and that of the playlist it led to.
    channel: String,
    address: String,
    kind: usize,
    /// Where the sound is, when it is not with the picture.
    sound: Option<String>,
    /// The last segment taken.
    last: Option<Place>,
    listed: VecDeque<Listed>,
    /// When the playlist was last asked for, how long it stays good, and when it last had a segment
    /// more.
    asked: Option<Instant>,
    good: Duration,
    news: Option<Instant>,
    ended: bool,
    segment: Option<Listed>,
    tries: u8,
    body: Option<Box<dyn Read + Send + Sync>>,
    /// How much of the segment came, whether in packets, and what of it is not read yet.
    came: u64,
    packets: bool,
    bytes: Vec<u8>,
    map: Option<String>,
    ts: ts::Ts,
    mp4: mp4::Segments,
}

/// What a step of a feed came to.
pub enum Step {
    More,
    /// A segment is over.
    Segment,
    /// Or left, for that failure.
    Missed(io::Error),
    /// The channel is over.
    End,
}

impl Feed {
    pub fn new(channel: &str) -> Feed {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(STREAM_READ_TIMEOUT)
            .build();
        Feed {
            agent,
            channel: channel.to_string(),
            address: channel.to_string(),
            kind: PICTURE,
            sound: None,
            last: None,
            listed: VecDeque::new(),
            asked: None,
            good: Duration::ZERO,
            news: None,
            ended: false,
            segment: None,
            tries: 0,
            body: None,
            came: 0,
            packets: false,
            bytes: Vec::new(),
            map: None,
            ts: ts::Ts::default(),
            mp4: mp4::Segments::default(),
        }
    }

    /// The feed of the sound that is not with this picture, from where the picture starts.
    pub fn sound(&self) -> Option<Feed> {
        Some(Feed {
            agent: self.agent.clone(),
            address: self.sound.clone()?,
            kind: SOUND,
            last: self.last.clone(),
            ..Feed::new(&self.channel)
        })
    }

    /// One thing more: the playlist again, the wait for it, a segment's start or its next bytes, with
    /// their sound when `sound`.
    pub fn step(&mut self, sound: bool, out: &mut Vec<Unit>) -> io::Result<Step> {
        let Some(segment) = &self.segment else {
            let left = (self.asked).map_or(Duration::ZERO, |asked| {
                self.good.saturating_sub(asked.elapsed())
            });
            if left.is_zero() && !self.ended {
                self.follow()?;
            } else if let Some(next) = self.listed.pop_front() {
                self.last = Some(next.place.clone());
                self.segment = Some(next);
                (self.tries, self.came) = (0, 0);
                self.bytes.clear();
            } else if self.ended {
                return Ok(Step::End);
            } else {
                std::thread::sleep(left);
            }
            return Ok(Step::More);
        };
        let Some(body) = &mut self.body else {
            if segment.map != self.map {
                if let Some(map) = &segment.map {
                    match self.load(map, MOST_MAP) {
                        Ok((bytes, _)) => self.mp4.start(&bytes, sound, out)?,
                        Err(e) => return self.miss(e),
                    }
                }
                self.map.clone_from(&segment.map);
            }
            let mut request = self.agent.get(&segment.address);
            if self.came > 0 {
                request = request.set("Range", &format!("bytes={}-", self.came));
            }
            match request.call() {
                Ok(response) => {
                    let whole = response.status() != 206;
                    let mut body = response.into_reader();
                    if whole {
                        let mut had = body.by_ref().take(self.came);
                        io::copy(&mut had, &mut io::sink()).map_err(cut)?;
                    }
                    self.body = Some(body);
                    return Ok(Step::More);
                }
                Err(e) => return self.miss(failure(e)),
            }
        };
        let held = self.bytes.len();
        let read = body.take(CHUNK).read_to_end(&mut self.bytes);
        let more = (self.bytes.len() - held) as u64;
        if self.came == 0 {
            self.packets = self.bytes.first() == Some(&ts::SYNC);
        }
        self.came += more;
        match read {
            Err(e) if more == 0 => {
                self.body = None;
                return self.miss(cut(e));
            }
            Err(_) => self.body = None,
            Ok(0) => {
                (self.body, self.segment) = (None, None);
                return Ok(Step::Segment);
            }
            Ok(_) => {}
        }
        let used = match self.packets {
            true => self.ts.read(&self.bytes, sound, out)?,
            false => self.mp4.read(&self.bytes, out)?,
        };
        self.bytes.drain(..used);
        Ok(Step::More)
    }

    /// Leaves the segment when it is not there, or not after a few tries.
    fn miss(&mut self, e: io::Error) -> io::Result<Step> {
        let outlook = Outlook::of(&e);
        self.tries += u8::from(outlook == Outlook::Passing);
        if outlook != Outlook::Definite && self.tries < TRIES {
            return Err(e);
        }
        self.segment = None;
        self.ts.leave();
        Ok(Step::Missed(e))
    }

    /// Asks for the playlist and lists the segments that come after the last one taken.
    pub fn follow(&mut self) -> io::Result<()> {
        let asked = Instant::now();
        let (text, from) = self.playlist()?;
        let media = playlist::media(&text)?;
        self.asked = Some(asked);
        self.good = media.target / 2;
        let place = |segment: &playlist::Segment| {
            let address = playlist::join(&from, segment.address);
            Place {
                path: playlist::path(&address).to_string(),
                number: segment.number,
                end: segment.date.map(|date| date + segment.length),
            }
        };
        let segments = &media.segments;
        let lost = self
            .news
            .is_none_or(|news| news.elapsed() >= PATIENCE * media.target);
        let found = self.last.as_ref().and_then(|last| {
            let apart = |s: &playlist::Segment| Some((s.date? + s.length - last.end?).abs());
            let near = |s: &playlist::Segment| apart(s).is_some_and(|apart| apart <= s.length / 2);
            (segments.iter().rposition(|s| place(s).path == last.path))
                .or_else(|| {
                    let same = |s: &playlist::Segment| s.number == last.number;
                    segments
                        .iter()
                        .rposition(|s| same(s) && (near(s) || apart(s).is_none()))
                })
                .or_else(|| segments.iter().rposition(|s| lost && near(s)))
        });
        let next = match found {
            Some(at) => at + 1,
            None if lost => segments.len().saturating_sub(BEHIND),
            None => return Ok(()),
        };
        if let Some(before) = next.checked_sub(1) {
            self.last = Some(place(&segments[before]));
        }
        self.ended = media.ended;
        self.listed = (segments[next..].iter())
            .map(|segment| Listed {
                place: place(segment),
                address: playlist::join(&from, segment.address),
                map: segment.map.map(|map| playlist::join(&from, map)),
            })
            .collect();
        if !self.listed.is_empty() {
            self.news = Some(asked);
            self.good = media.target;
        }
        Ok(())
    }

    /// The text of the playlist and where it was found, from the channel's own address again once
    /// that fails: it may have been a session's.
    fn playlist(&mut self) -> io::Result<(String, String)> {
        let mut failed = io::Error::other("the channel's playlists only name each other");
        for _ in 0..4 {
            match self.load(&self.address, MOST_PLAYLIST) {
                Ok((bytes, from)) => {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    if !playlist::is_master(&text) {
                        self.address.clone_from(&from);
                        return Ok((text, from));
                    }
                    let (picture, sound) = playlist::choose(&text)?;
                    let sound = sound.map(|sound| playlist::join(&from, sound));
                    self.address = match self.kind {
                        PICTURE => playlist::join(&from, picture),
                        _ => sound.clone().unwrap_or_default(),
                    };
                    self.sound = sound;
                }
                Err(e) if self.address == self.channel => return Err(e),
                Err(e) => {
                    failed = e;
                    self.address.clone_from(&self.channel);
                }
            }
        }
        Err(failed)
    }

    /// All of a small file, and the address it was found at.
    fn load(&self, address: &str, most: u64) -> io::Result<(Vec<u8>, String)> {
        let request = self.agent.get(address).timeout(STREAM_READ_TIMEOUT);
        let response = request.call().map_err(failure)?;
        let from = response.get_url().to_string();
        let mut bytes = Vec::new();
        (response.into_reader().take(most).read_to_end(&mut bytes)).map_err(cut)?;
        if bytes.len() as u64 == most {
            return Err(io::Error::other("the channel's playlist has no end"));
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
