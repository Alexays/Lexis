//! A live channel as a film: its HLS playlist becomes one fragmented MP4 without an end, read by
//! offset. The thread that reads does all the work.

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
use feed::{Feed, Step};
use mp4::Entry;
use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

/// The length told of a file that has none.
const END: u64 = 1 << 62;
/// What is kept before the position read, and how far past what is held one may be asked for.
const KEPT: usize = 4 << 20;
/// How long a read goes on without a byte to give.
const PATIENCE: Duration = Duration::from_secs(30);

/// A second of the clock of MPEG-TS, the file's too.
const TICKS: i64 = 90_000;
const PICTURE: usize = 0;
const SOUND: usize = 1;
/// Samples of a track further apart than this are of two stretches of the channel.
const GAP: i64 = TICKS / 2;
/// How long a track goes on without the other, and how many samples and bytes of it are then held.
const ALONE: i64 = 30 * TICKS;
const MOST_SAMPLES: usize = 4096;
const MOST_BYTES: usize = 64 << 20;

/// What a segment holds.
enum Unit {
    /// How the samples to come of a track are coded.
    Entry(usize, Entry),
    Sample(usize, Sample),
}

/// A picture or a frame of sound: when it decodes and when it is shown, and whether a decoder can
/// start with it.
struct Sample {
    decode: i64,
    shown: i64,
    key: bool,
    /// Whether it does not follow the one before it, and is not placed in the file yet.
    apart: bool,
    data: Vec<u8>,
}

impl Sample {
    fn new(decode: i64, shown: i64, key: bool, data: Vec<u8>) -> Sample {
        Sample {
            decode,
            shown,
            key,
            apart: false,
            data,
        }
    }
}

#[derive(Default)]
struct Track {
    entry: Option<Entry>,
    /// The samples not written yet, on the source's clock.
    queue: VecDeque<Sample>,
    /// When the last sample that came decodes.
    last: Option<i64>,
    /// How long after it decodes the first sample of the stretch being written is shown.
    delay: i64,
    /// How long the last sample written lasts, and where the file ends by the times its samples
    /// decode and by those they are shown.
    lasts: i64,
    end: i64,
    shown: i64,
    /// Whether a sample came since the segment began.
    came: bool,
    /// Whether its last segment had none.
    silent: bool,
    /// Whether what comes next does not fit the file.
    over: bool,
}

impl Track {
    /// How many samples follow each other from the first, the time they are all shown until, and
    /// whether more of them may come: `None` while the first has no place in the file.
    fn stretch(&self) -> Option<(usize, i64, bool)> {
        self.queue.front().filter(|first| !first.apart)?;
        let next = (self.queue.iter().skip(1)).position(|sample| sample.apart);
        let count = next.map_or(self.queue.len(), |next| next + 1);
        let more = next.is_none() && self.awaited();
        let last = self.queue[count - 1].decode + self.delay;
        let until = if more { last } else { last + self.lasts.max(1) };
        Some((count, until, more))
    }

    /// Has the first sample follow what is written.
    fn join(&mut self) {
        if let Some(first) = self.queue.front_mut() {
            first.apart = false;
            self.delay = first.shown - first.decode;
        }
    }

    /// Whether more is to come before a stretch of it can be placed.
    fn awaited(&self) -> bool {
        !self.silent && !self.over
    }
}

struct Live {
    /// The picture's, and the sound's when it has its own.
    feeds: Vec<Feed>,
    tracks: [Track; 2],
    /// What the file's clock takes from the source's.
    offset: i64,
    /// How many fragments were written.
    written: u32,
    over: bool,
    /// The bytes of the file from `start` on.
    held: Vec<u8>,
    start: u64,
    pos: u64,
}

/// Opens the channel of the HLS playlist at `url`: H.264 up to 1080p and AAC, in MPEG-TS or
/// fragmented MP4. The stream ends where the channel's coding changes, to be opened again.
pub fn open(url: &str) -> Result<LexisStream, SourceError> {
    let mut live = Live {
        feeds: vec![Feed::new(url)],
        tracks: Default::default(),
        offset: 0,
        written: 0,
        over: false,
        held: Vec::new(),
        start: 0,
        pos: 0,
    };
    let opened = live.feeds[0].follow().and_then(|()| {
        let sound = live.feeds[0].sound();
        live.feeds.extend(sound);
        live.fill()
    });
    match opened {
        Ok(()) if live.held.is_empty() => Err(SourceError::Refused(
            "the channel has nothing to play".into(),
        )),
        Ok(()) => Ok(LexisStream::from_reader(Box::new(live))),
        Err(e) if Outlook::of(&e) == Outlook::Definite => Err(SourceError::Refused(e.to_string())),
        Err(e) => Err(e.into()),
    }
}

impl Live {
    /// Goes on until the byte at the position is held, or the channel is over.
    fn fill(&mut self) -> io::Result<()> {
        let since = Instant::now();
        while self.pos >= self.start + self.held.len() as u64 && !self.over {
            if since.elapsed() >= PATIENCE {
                let why = io::Error::other("the channel sends nothing more");
                return Err(Outlook::Passing.error(why));
            }
            self.advance()?;
        }
        Ok(())
    }

    /// Has the feed that is behind the other take a step, and writes what comes of it.
    fn advance(&mut self) -> io::Result<()> {
        let sound_with_picture = self.feeds.len() == 1;
        let behind = |kind: usize| {
            let track = &self.tracks[kind];
            let stretches = track.queue.iter().filter(|sample| sample.apart).count();
            (track.over, stretches, track.last)
        };
        let at = usize::from(!sound_with_picture && behind(SOUND) < behind(PICTURE));
        let mut units = Vec::new();
        let step = self.feeds[at].step(sound_with_picture || at == SOUND, &mut units)?;
        let over = matches!(step, Step::End);
        for unit in units {
            match unit {
                Unit::Entry(PICTURE, _) | Unit::Sample(PICTURE, _) if at == SOUND => {}
                Unit::Entry(kind, entry) => {
                    let track = &mut self.tracks[kind];
                    if self.written == 0 && track.entry.is_none() {
                        track.entry = Some(entry);
                    } else if track.entry != Some(entry) {
                        track.over = true;
                    }
                }
                Unit::Sample(kind, sample) => self.take(kind, sample),
            }
        }
        let fed = match step {
            Step::Missed(e) if self.written == 0 => return Err(e),
            Step::More => 0..0,
            _ if sound_with_picture => 0..2,
            _ => at..at + 1,
        };
        for track in &mut self.tracks[fed] {
            track.silent = !std::mem::take(&mut track.came);
            track.over |= over;
        }
        self.write();
        Ok(())
    }

    /// Queues a sample, its times on a clock that does not wrap.
    fn take(&mut self, kind: usize, mut sample: Sample) {
        // the clock has 33 bits
        let signed = |time: i64| time << 31 >> 31;
        let near = self.tracks[kind]
            .last
            .or(self.tracks[1 - kind].last)
            .unwrap_or(0);
        let track = &mut self.tracks[kind];
        if track.over {
            return;
        }
        let decode = near + signed(sample.decode.wrapping_sub(near));
        sample.shown = decode + signed(sample.shown.wrapping_sub(sample.decode));
        sample.decode = decode;
        let step = track.last.map(|last| decode - last);
        match step.filter(|step| step.abs() <= GAP) {
            // sound the segment before had
            Some(..=0) if kind == SOUND => return,
            Some(step) => sample.decode += (1 - step).max(0),
            None if !sample.key => return,
            None => sample.apart = true,
        }
        track.last = Some(sample.decode);
        track.came = true;
        track.silent = false;
        track.queue.push_back(sample);
    }

    /// Writes what the tracks have up to one instant, so that the file holds as much of each.
    fn write(&mut self) {
        while !self.over && self.place() {
            let stretches = self.tracks.each_ref().map(Track::stretch);
            let reaches = |open: bool| {
                (stretches.iter().flatten())
                    .filter(move |(.., more)| *more == open)
                    .map(|(_, reach, _)| *reach)
            };
            // where the first track to end does, once the other is there
            let last = (self.tracks.iter().zip(stretches))
                .filter(|(track, _)| track.over)
                .map(|(track, stretch)| {
                    stretch.map_or(track.shown + self.offset, |(_, reach, _)| reach)
                })
                .min()
                .filter(|&last| reaches(true).all(|reach| reach >= last));
            let until = match reaches(true).min() {
                Some(reach) => last.unwrap_or(reach),
                None => reaches(false).max().unwrap_or(0),
            };
            let mut parts = [Vec::new(), Vec::new()];
            for ((track, part), stretch) in (self.tracks.iter_mut().zip(&mut parts)).zip(stretches)
            {
                let until = until - track.delay;
                for left in (0..stretch.map_or(0, |(count, ..)| count)).rev() {
                    let Some(sample) = track.queue.pop_front_if(|sample| sample.decode < until)
                    else {
                        break;
                    };
                    if left > 0 {
                        track.lasts = track.queue[0].decode - sample.decode;
                    }
                    track.end = sample.decode - self.offset + track.lasts;
                    track.shown = track.shown.max(sample.shown - self.offset + track.lasts);
                    part.push((sample, track.lasts));
                }
            }
            self.over = last.is_some();
            if parts.iter().all(Vec::is_empty) {
                break;
            }
            if self.written == 0 {
                let entries = self.tracks.each_ref().map(|track| track.entry.as_ref());
                mp4::start(&mut self.held, entries);
            }
            self.written += 1;
            mp4::fragment(
                &mut self.held,
                self.written,
                self.offset,
                [&parts[0], &parts[1]],
            );
        }
        self.over |= self.tracks.iter().any(|Track { queue, .. }| {
            queue.len() > MOST_SAMPLES
                || queue.iter().map(|sample| sample.data.len()).sum::<usize>() > MOST_BYTES
        });
        let read = (self.pos - self.start) as usize;
        if read > 2 * KEPT {
            self.held.drain(..read - KEPT);
            self.start = self.pos - KEPT as u64;
        }
    }

    /// Gives the next stretches their place, and tells whether there is one to write: a track that is
    /// alone to be apart has a hole, and two that are go on together from where the file is.
    fn place(&mut self) -> bool {
        let [picture, sound] = &mut self.tracks;
        if picture.stretch().is_none() && sound.stretch().is_none() {
            let awaited = |track: &Track| track.queue.is_empty() && track.awaited();
            if awaited(picture) || awaited(sound) {
                return false;
            }
            let ends = picture.shown.max(sound.end);
            let Some(offset) = (picture.queue.front())
                .map(|first| (first.decode - picture.end).min(first.shown - ends))
                .or(sound.queue.front().map(|first| first.decode - ends))
            else {
                return self.tracks.iter().any(|track| track.over);
            };
            let sounding = sound.awaited();
            // sound from before that picture goes where there is none yet
            while (sound.queue.front()).is_some_and(|first| first.decode - offset < sound.end) {
                match sound.queue.get_mut(1) {
                    Some(next) => next.apart = true,
                    None if sounding => return false,
                    None => sound.last = None,
                }
                sound.queue.pop_front();
            }
            self.offset = offset;
            picture.join();
            sound.join();
            return true;
        }
        for (track, other) in [(0, 1), (1, 0)] {
            let Some((_, reach, _)) = self.tracks[other].stretch() else {
                continue;
            };
            let track = &mut self.tracks[track];
            if let Some(first) = track.queue.front().filter(|first| first.apart) {
                let (at, reach) = (first.shown - self.offset, reach - self.offset);
                self.over |= reach - track.shown > ALONE;
                if (track.shown..=reach).contains(&at) {
                    track.join();
                }
            }
        }
        true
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
