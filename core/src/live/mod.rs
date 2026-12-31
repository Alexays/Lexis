//! A live channel as a film: its HLS playlist becomes one fragmented MP4 without an end, read by
//! offset. The thread that reads does all the work, but for the segments, which come on their own.

mod feed;
pub(crate) mod m3u;
mod mp4;
mod playlist;
#[cfg(test)]
mod tests;
mod ts;
pub(crate) mod xmltv;

use crate::ffi::LexisStream;
use crate::source::{sought, Outlook, SourceError};
use feed::Feed;
use mp4::Entry;
use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

/// The length told of a file that has none.
const END: u64 = 1 << 62;
/// What is kept before the position read, and how far past what is held one may be asked for.
const KEPT: usize = 4 << 20;
/// How long a read goes on while no segment gives anything.
const PATIENCE: Duration = Duration::from_secs(30);

/// A second of the clock of MPEG-TS, the file's too.
const TICKS: i64 = 90_000;
const PICTURE: usize = 0;
const SOUND: usize = 1;
/// Samples of a track further apart than this do not follow each other. No fragment is longer.
const GAP: i64 = TICKS / 2;
/// How much of one track is waited with for the other before the file starts without it.
const ALONE: i64 = 12 * TICKS;
const MOST_ALONE: usize = 64 << 20;

/// What a segment holds.
enum Unit {
    /// How the samples to come of a track are coded.
    Entry(usize, Entry),
    Sample(usize, Sample),
    /// What comes is whole, and coded in a way this does not read.
    Unread(String),
}

/// A picture or a frame of sound: when it decodes, when it is shown and how long it lasts, 0 for not
/// told, and whether a decoder can start with it.
struct Sample {
    decode: i64,
    shown: i64,
    lasts: i64,
    key: bool,
    data: Vec<u8>,
}

impl Sample {
    /// One on the source's clock, which has 33 bits.
    fn new(decode: i64, shown: i64, lasts: i64, key: bool, data: Vec<u8>) -> Sample {
        let delay = signed(shown.wrapping_sub(decode)).clamp(-2 * TICKS, 2 * TICKS);
        let decode = decode & ((1 << 33) - 1);
        Sample {
            decode,
            shown: decode + delay,
            lasts: lasts.clamp(0, GAP),
            key,
            data,
        }
    }
}

/// How far apart two times of the source's clock are.
fn signed(time: i64) -> i64 {
    time << 31 >> 31
}

#[derive(Default)]
struct Track {
    entry: Option<Entry>,
    /// The samples without a place in the file yet, on the source's clock.
    came: VecDeque<Sample>,
    /// Those with one that are not written yet.
    placed: Vec<Sample>,
    /// When the next sample may decode at the earliest.
    next: i64,
    /// How long the last sample lasts, and where the track ends by the times its samples decode and by
    /// those they are shown.
    lasts: i64,
    end: i64,
    shown: i64,
}

struct Live {
    /// The picture's, and the sound's when it has its own.
    feeds: Vec<Feed>,
    tracks: [Track; 2],
    /// What the file's clock takes from the source's, once there is a sample.
    offset: Option<i64>,
    /// Whether, in this segment of the sound, pictures got their place, and one set the clock.
    led: bool,
    set: bool,
    /// How far the picture may end before sound that goes back a lot, or more of it, is a repeat.
    until: Option<i64>,
    /// How many fragments were written.
    written: u32,
    /// Whether the channel goes on in a way that does not fit the file.
    over: bool,
    /// The bytes of the file from `start` on.
    held: Vec<u8>,
    start: u64,
    pos: u64,
}

/// Opens the channel of the HLS playlist at `url`: H.264 up to 1080p and AAC, in MPEG-TS or
/// fragmented MP4. The stream ends only where the channel's coding changes, to be opened again.
pub fn open(url: &str) -> Result<LexisStream, SourceError> {
    let mut picture = Feed::new(url);
    picture.step();
    let opened = picture.failed.take().map_or(Ok(()), Err).and_then(|()| {
        let sound = picture.sound();
        let mut live = Live {
            feeds: [picture].into_iter().chain(sound).collect(),
            tracks: Default::default(),
            offset: None,
            led: false,
            set: false,
            until: None,
            written: 0,
            over: false,
            held: Vec::new(),
            start: 0,
            pos: 0,
        };
        live.fill().map(|()| live)
    });
    match opened {
        Ok(live) => Ok(LexisStream::from_reader(Box::new(live))),
        Err(e) if Outlook::of(&e) == Outlook::Definite => Err(SourceError::Refused(e.to_string())),
        Err(e) => Err(e.into()),
    }
}

impl Live {
    /// Goes on until the byte at the position is held, or the channel is over.
    fn fill(&mut self) -> io::Result<()> {
        let mut since = Instant::now();
        while self.pos >= self.start + self.held.len() as u64 && !self.over {
            let nothing = self.written == 0
                && self.tracks.iter().all(|track| track.came.is_empty())
                && self.feeds.iter().all(Feed::spent);
            if nothing || since.elapsed() >= PATIENCE {
                let failed = self.feeds.iter_mut().find_map(|feed| feed.failed.take());
                return Err(match failed {
                    Some(e) if nothing || Outlook::of(&e) == Outlook::Away => e,
                    _ if nothing => io::Error::other("the channel has nothing to play"),
                    _ => Outlook::Passing.error(io::Error::other("the channel sends nothing more")),
                });
            }
            let at = self.turn();
            std::thread::sleep(
                self.feeds[at]
                    .due()
                    .saturating_duration_since(Instant::now()),
            );
            if self.advance(at)? && self.written > 0 {
                since = Instant::now();
            }
        }
        Ok(())
    }

    /// The feed to take a step: one that has nothing on its way, for both to come together, else the
    /// picture's until the sound is behind it or has yet to tell the clock, unless that one stands still
    /// and the other can sooner.
    fn turn(&self) -> usize {
        let now = Instant::now();
        let idle = |feed: &Feed| !feed.coming() && feed.due() <= now;
        if let Some(at) = self.feeds.iter().position(idle) {
            return at;
        }
        let due = |at: usize| self.feeds.get(at).map(Feed::due);
        let waits = |kind: usize| self.written > 0 && !self.tracks[kind].came.is_empty();
        let behind = waits(PICTURE) || self.ahead() > GAP && !waits(SOUND);
        let first = usize::from(self.feeds.len() > 1 && behind);
        match due(1 - first) {
            Some(other) if self.feeds[first].still() && due(first) > Some(other.max(now)) => {
                1 - first
            }
            _ => first,
        }
    }

    /// How far the picture is ahead of the sound: in the file, or in what came for its start, 0 when they
    /// are on two clocks.
    fn ahead(&self) -> i64 {
        let [picture, sound] = &self.tracks;
        if self.written > 0 {
            return picture.end - sound.end;
        }
        match (picture.came.back(), sound.came.back()) {
            (Some(picture), Some(sound)) => {
                Some(signed(picture.decode - sound.decode)).filter(|ahead| ahead.abs() < 60 * TICKS)
            }
            (Some(_), None) => Some(i64::MAX),
            _ => None,
        }
        .unwrap_or(0)
    }

    /// Has a feed take a step, writes what can be of what came, and tells whether something did.
    fn advance(&mut self, at: usize) -> io::Result<bool> {
        let units = self.feeds[at].step();
        let some = !units.is_empty();
        for unit in units {
            match unit {
                Unit::Sample(kind, sample) => {
                    self.tracks[kind].came.push_back(sample);
                }
                Unit::Entry(kind, entry) if self.tracks[kind].entry.as_ref() == Some(&entry) => {}
                Unit::Entry(kind, entry) if self.written == 0 => {
                    self.tracks[kind].came.clear();
                    self.tracks[kind].entry = Some(entry);
                }
                Unit::Unread(why) if self.written == 0 => return Err(io::Error::other(why)),
                Unit::Entry(..) | Unit::Unread(_) => {
                    self.over = true;
                    break;
                }
            }
        }
        if self.over || self.ready() {
            self.place();
            self.write();
        }
        Ok(some)
    }

    /// Whether what came is enough to be placed: at the start of the file it takes both tracks, unless
    /// one has long been alone.
    fn ready(&self) -> bool {
        let [picture, sound] = &self.tracks;
        let alone = |Track { came, .. }: &Track| {
            let ends = came.front().zip(came.back());
            ends.is_some_and(|(first, last)| signed(last.decode - first.decode) >= ALONE)
                || came.iter().map(|sample| sample.data.len()).sum::<usize>() >= MOST_ALONE
        };
        let both = || picture.came.iter().any(|picture| picture.key) && !sound.came.is_empty();
        self.written > 0 || both() || alone(picture) || alone(sound)
    }

    /// Where the file ends.
    fn end(&self) -> i64 {
        self.tracks[PICTURE].shown.max(self.tracks[SOUND].shown)
    }

    /// When a sample decodes on the file's clock: long before the file while that has none.
    fn time(&self, sample: &Sample) -> i64 {
        let end = self.end();
        end + signed(sample.decode - self.offset.unwrap_or(sample.decode + ALONE) - end)
    }

    /// Whether a sample goes on from its track, or leaves a hole in it where the file has the other.
    fn fits(&self, kind: usize, sample: &Sample) -> bool {
        let track = &self.tracks[kind];
        // a clock is not exact to the tick
        let from = track.next.max(track.end - track.lasts / 4);
        (from..=self.end() + GAP).contains(&self.time(sample))
    }

    /// Gives what came its place in the file. The clock is the picture's, and the sound's only where no
    /// picture comes: one that jumps goes on from where the file ends. A track that jumps waits for the
    /// other to do so, or for the end of the sound's segment, or, for sound that goes back,
    /// until the picture went so far that it did not.
    fn place(&mut self) {
        let whole = self.over || self.feeds.last().is_none_or(|feed| !feed.begun());
        let came = self.tracks.each_mut();
        let [mut pictures, mut sounds] = came.map(|track| std::mem::take(&mut track.came));
        while let Some(picture) = pictures.pop_front() {
            let step = self.time(&picture) - self.tracks[PICTURE].end;
            if !picture.key && step.abs() > GAP {
                continue;
            }
            if picture.key && (step > GAP || !self.fits(PICTURE, &picture)) {
                // the sound may go on by the clock as it was
                while let Some(sound) = sounds.pop_front_if(|sound| {
                    self.fits(SOUND, sound) && self.time(sound) <= self.tracks[SOUND].end + GAP
                }) {
                    self.put(SOUND, sound);
                }
                if !self.fits(PICTURE, &picture) {
                    if self.offset.is_some() && sounds.is_empty() && !whole {
                        pictures.push_front(picture);
                        break;
                    }
                    let start = self.end() - (picture.shown - picture.decode);
                    let start = start.max(self.tracks[PICTURE].end);
                    self.offset = Some(picture.decode - start);
                    self.set = true;
                }
            }
            self.put(PICTURE, picture);
            self.led = true;
        }
        // the picture has a turn between two times such sound is left: a jump may yet come
        let went = self.tracks[PICTURE].end;
        let repeats = self.until.is_some_and(|until| went > until);
        if repeats {
            self.until = Some(went);
        }
        while let Some(sound) = sounds.pop_front() {
            if !self.fits(SOUND, &sound) {
                let step = self.time(&sound) - self.tracks[SOUND].end;
                // it repeats, or is from before the picture the clock is of, or goes back alone: from
                // further back, it may be the first past a jump the picture has yet to come to
                let short = step >= -2 * TICKS && self.ahead() > GAP;
                if (-sound.lasts..=0).contains(&step) || step < 0 && (self.set || short || repeats)
                {
                    continue;
                }
                if !whole {
                    if step < 0 {
                        self.until
                            .get_or_insert(went + self.feeds[PICTURE].segment());
                    }
                    sounds.push_front(sound);
                    break;
                }
                if self.led || (-GAP..=0).contains(&step) {
                    continue;
                }
                self.offset = Some(sound.decode - self.end());
            }
            self.until = None;
            self.put(SOUND, sound);
        }
        [self.tracks[PICTURE].came, self.tracks[SOUND].came] = [pictures, sounds];
        if whole {
            (self.led, self.set) = (false, false);
        }
    }

    /// Places a sample at its time, or as soon as it may be.
    fn put(&mut self, kind: usize, mut sample: Sample) {
        let time = self.time(&sample);
        let track = &mut self.tracks[kind];
        sample.shown += time - sample.decode;
        sample.decode = time.max(track.next);
        let count = track.placed.len();
        if let Some(last) = track.placed.last_mut() {
            let step = sample.decode - last.decode;
            if step <= GAP {
                last.lasts = step;
                // a much longer one has a hole
                if count == 1 || step <= 2 * track.lasts {
                    track.lasts = step;
                }
            }
        }
        if sample.lasts > 0 {
            track.lasts = sample.lasts;
        }
        sample.lasts = track.lasts;
        track.next = sample.decode + 1;
        track.end = sample.decode + track.lasts;
        track.shown = track.shown.max(sample.shown + track.lasts);
        track.placed.push(sample);
    }

    /// Writes what has its place, both tracks side by side.
    fn write(&mut self) {
        let placed = (self.tracks.each_mut()).map(|track| std::mem::take(&mut track.placed));
        let mut left = placed.each_ref().map(|samples| &samples[..]);
        while let Some(from) = (left.iter().filter_map(|samples| samples.first()))
            .map(|sample| sample.decode)
            .min()
        {
            if self.written == 0 {
                let entries = self.tracks.each_ref().map(|track| track.entry.as_ref());
                mp4::start(&mut self.held, entries);
            }
            self.written += 1;
            let parts = left.map(|samples| {
                samples.split_at(samples.partition_point(|sample| sample.decode < from + GAP))
            });
            mp4::fragment(&mut self.held, self.written, parts.map(|(part, _)| part));
            left = parts.map(|(_, left)| left);
        }
        let read = (self.pos - self.start) as usize;
        if read > 2 * KEPT {
            self.held.drain(..read - KEPT);
            self.start = self.pos - KEPT as u64;
        }
    }
}

impl Read for Live {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos == END {
            return Ok(0);
        }
        self.fill()?;
        let Some(held) = self.held.get((self.pos - self.start) as usize..) else {
            return Ok(0);
        };
        let count = buf.len().min(held.len());
        buf[..count].copy_from_slice(&held[..count]);
        self.pos += count as u64;
        Ok(count)
    }
}

impl Seek for Live {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = sought(to, self.pos, END)?;
        let most = self.start + (self.held.len() + KEPT) as u64;
        if pos != END && !(self.start..=most).contains(&pos) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a live channel holds nothing there",
            ));
        }
        self.pos = pos;
        Ok(pos)
    }
}
