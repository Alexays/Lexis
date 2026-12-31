//! One playlist followed: which segment comes next, and what it holds.

use super::{mp4, playlist, signed, ts, Unit, GAP, PICTURE, SOUND, TICKS};
use crate::plex::client::STREAM_READ_TIMEOUT;
use crate::source::Outlook;
use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const MOST_PLAYLIST: u64 = 8 << 20;
const MOST_MAP: u64 = 1 << 20;
const MOST_SEGMENT: u64 = 64 << 20;
/// How many bytes of a file are read before they are looked at.
const BLOCK: usize = 16 << 10;
/// The most film a step waits for: enough that a fragment has several pictures, and no more than one
/// takes.
const MOST_PACE: i64 = 2 * GAP / 3;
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
    /// The next segment on its way, block by block, an empty one last, and how many of its bytes this
    /// try has brought.
    body: Option<Receiver<io::Result<Vec<u8>>>>,
    came: usize,
    /// What came of it on any try, how many of these bytes are done with, and how many a next try has to
    /// bring again: all that were there when some last gave anything.
    bytes: Vec<u8>,
    read: usize,
    used: usize,
    /// How much film a step waits for: as much as was given, for the first picture not to wait.
    pace: i64,
    /// Whether pictures are missing before the next that a decoder can start with.
    lost: bool,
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
            // the picture's and the sound's
            .max_idle_connections_per_host(2)
            .build();
        Feed {
            agent,
            channel: channel.to_string(),
            address: channel.to_string(),
            kinds: [true; 2],
            sound: None,
            last: None,
            listed: VecDeque::new(),
            body: None,
            came: 0,
            bytes: Vec::new(),
            read: 0,
            used: 0,
            pace: 1,
            lost: false,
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

    /// How long a segment lasts at most, on the source's clock.
    pub fn segment(&self) -> i64 {
        self.target.as_millis() as i64 * TICKS / 1000
    }

    /// Whether it gave nothing the last time.
    pub fn still(&self) -> bool {
        self.misses > 0
    }

    /// Whether that was all it had.
    pub fn spent(&self) -> bool {
        self.still() && self.listed.is_empty()
    }

    /// Whether the next segment is on its way.
    pub fn coming(&self) -> bool {
        self.body.is_some()
    }

    /// Whether it is in the middle of a segment.
    pub fn begun(&self) -> bool {
        self.used > 0
    }

    /// Asks for the playlist or for the next segment, or gives what came of it. No failure is the
    /// channel's end: the playlist is asked for again later, and a segment a few times.
    pub fn step(&mut self) -> Vec<Unit> {
        let now = Instant::now();
        let between = !self.coming() && !self.begun();
        if self.listed.is_empty() || between && self.ask <= now {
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
        let mut units = Vec::new();
        let whole = match self.coming() {
            true => self.take(&mut units),
            false => self.start(&mut units).map(|()| false),
        };
        match whole {
            Ok(whole) => {
                if !units.is_empty() || whole {
                    (self.misses, self.failed) = (0, None);
                }
                if !whole {
                    return units;
                }
                self.tries = TRIES;
            }
            Err(e) => {
                self.body = None;
                self.bytes.truncate(self.used);
                self.rest = self.miss(Some(e), self.target / 4);
                self.tries -= 1;
                if self.tries > 0 {
                    return units;
                }
                // the next one is not given as long, until one comes
                (self.rest, self.tries) = (now, 1);
                self.ts.leave(self.begun(), &mut units);
                self.mp4.leave();
                self.lost = true;
            }
        }
        self.last = self.listed.pop_front().map(|segment| segment.place);
        self.body = None;
        self.bytes.clear();
        (self.read, self.used) = (0, 0);
        units
    }

    /// Counts a time without anything, and tells when the next is, later each time.
    fn miss(&mut self, failed: Option<io::Error>, pause: Duration) -> Instant {
        self.failed = failed;
        self.misses += 1;
        Instant::now() + (pause * self.misses).min(MOST_PAUSE)
    }

    /// Asks for the next segment, once its initialization section is known. It comes on a thread of its
    /// own: its time is its server's, whenever the player reads.
    fn start(&mut self, units: &mut Vec<Unit>) -> io::Result<()> {
        let Listed { place, map } = &self.listed[0];
        if *map != self.map {
            self.map = None;
            if let Some(map) = map {
                let (bytes, _) = self.load(map, MOST_MAP)?;
                self.mp4.start(&bytes, self.kinds, units)?;
            }
            self.map.clone_from(map);
        }
        let (give, body) = mpsc::channel();
        let (agent, address, time) = (self.agent.clone(), place.address.clone(), self.time());
        std::thread::Builder::new().spawn(move || {
            let came = load(&agent, &address, time, MOST_SEGMENT, |block| {
                give.send(Ok(block)).is_ok()
            });
            let _ = give.send(came.map(|_| Vec::new()));
        })?;
        (self.body, self.came) = (Some(body), 0);
        Ok(())
    }

    /// Takes what comes of the next segment, until it has given enough film or is whole, and tells
    /// whether it is. A failure leaves everything as the last block that could be read did: the next try
    /// goes on from there, over the same bytes.
    fn take(&mut self, units: &mut Vec<Unit>) -> io::Result<bool> {
        let lead = usize::from(!self.kinds[PICTURE]);
        while let Some(body) = &self.body {
            let short = || Outlook::Passing.error(io::ErrorKind::UnexpectedEof.into());
            let block = body.recv().map_err(|_| short())??;
            let whole = block.is_empty();
            let known = &self.bytes[self.came..];
            let (again, new) = block.split_at(block.len().min(known.len()));
            if !known.starts_with(again) {
                return Err(io::Error::other("the channel's segment is another one"));
            }
            self.came += block.len();
            if whole && self.came < self.bytes.len() {
                return Err(short());
            }
            self.bytes.extend_from_slice(new);
            let left = &self.bytes[self.read..];
            let count = units.len();
            let read = if self.map.is_some() && self.bytes.first() != Some(&ts::SYNC) {
                self.mp4.read(left, whole, units)
            } else {
                let mut ts = self.ts.clone();
                let read = ts.read(left, whole, self.kinds, units);
                if read.is_ok() {
                    self.ts = ts;
                }
                read
            };
            let read = read.inspect_err(|_| units.truncate(count))?;
            self.read += read;
            if read > 0 || units.len() > count {
                self.used = self.bytes.len();
            }
            if self.lost {
                units.retain(|unit| match unit {
                    Unit::Sample(PICTURE, picture) => {
                        self.lost &= !picture.key;
                        !self.lost
                    }
                    _ => true,
                });
            }
            let mut times = units.iter().filter_map(|unit| match unit {
                Unit::Sample(kind, sample) if *kind == lead => Some(sample.decode),
                _ => None,
            });
            let first = times.next();
            let film = first.zip(times.next_back());
            let film = film.map_or(0, |(first, last)| signed(last - first).abs());
            if whole || film >= self.pace {
                self.pace = (self.pace + film).min(MOST_PACE);
                return Ok(whole);
            }
        }
        Ok(false)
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

    /// The time of a whole request: a read timeout does not hold on a connection used again, nor
    /// against a byte now and then.
    fn time(&self) -> Duration {
        STREAM_READ_TIMEOUT.max(self.target)
    }

    /// All of a file, and the address it was found at.
    fn load(&self, address: &str, most: u64) -> io::Result<(Vec<u8>, String)> {
        let mut bytes = Vec::new();
        let from = load(&self.agent, address, self.time(), most, |block| {
            bytes.extend(block);
            true
        })?;
        Ok((bytes, from))
    }
}

/// Gives a file block by block, for as long as they are taken, and the address it was found at.
fn load(
    agent: &ureq::Agent,
    address: &str,
    time: Duration,
    most: u64,
    mut give: impl FnMut(Vec<u8>) -> bool,
) -> io::Result<String> {
    let response = agent.get(address).timeout(time).call().map_err(failure)?;
    let from = response.get_url().to_string();
    let mut body = response.into_reader().take(most);
    loop {
        let mut block = Vec::with_capacity(BLOCK);
        (body.by_ref().take(BLOCK as u64))
            .read_to_end(&mut block)
            .map_err(cut)?;
        if body.limit() == 0 {
            return Err(io::Error::other("the channel sends a file without an end"));
        }
        if block.is_empty() || !give(block) {
            return Ok(from);
        }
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
