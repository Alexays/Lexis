//! Fragmented MP4 (ISO/IEC 14496-12): the segments that come so, and the file this writes.

use super::{Sample, Unit, PICTURE, SOUND, TICKS};
use std::io;

/// The sampling frequencies of AAC by their index (ISO/IEC 14496-3 table 1.18).
pub const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];
/// No segment has as many samples.
const MOST_SAMPLES: usize = 1 << 16;
/// The sample flags of one that depends on others.
const NON_SYNC: u32 = 0x1_0000;

/// How a track is coded: its sample entry, whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry(Vec<u8>);

impl Entry {
    /// H.264 by its parameter sets, `None` when they are not.
    pub fn avc(sps: &[Vec<u8>], pps: &[Vec<u8>]) -> Option<Entry> {
        let &[_, profile, compatibility, level, ..] = &sps.first()?[..] else {
            return None;
        };
        let (width, height, depth) = picture(&sps[0])?;
        let mut out = Vec::new();
        put(&mut out, b"avc1", |out| {
            out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
            out.extend_from_slice(&[0; 16]);
            out.extend_from_slice(&width.to_be_bytes());
            out.extend_from_slice(&height.to_be_bytes());
            words(out, &[0x48_0000, 0x48_0000, 0]);
            out.extend_from_slice(&[0, 1]);
            out.extend_from_slice(&[0; 32]);
            out.extend_from_slice(&[0, 24, 0xff, 0xff]);
            put(out, b"avcC", |out| {
                out.extend_from_slice(&[1, profile, compatibility, level, 0xff]);
                for (sets, reserved) in [(sps, 0xe0), (pps, 0)] {
                    out.push(reserved | sets.len() as u8);
                    for set in sets {
                        out.extend_from_slice(&(set.len() as u16).to_be_bytes());
                        out.extend_from_slice(set);
                    }
                }
                if let Some([chroma, luma, other]) = depth {
                    out.extend_from_slice(&[0xfc | chroma, 0xf8 | luma, 0xf8 | other, 0]);
                }
            });
        });
        Some(Entry(out))
    }

    /// AAC-LC at the frequency of index `rate`. A broadcast at 24 kHz or less is the half of HE-AAC
    /// that ADTS can say: its other half is told as an extension, which a decoder of LC skips.
    pub fn aac(rate: u8, channels: u8) -> Entry {
        let mut config = (2u64 << 11 | u64::from(rate) << 7 | u64::from(channels) << 3) << 24;
        let mut heard = rate;
        let mut length = 2;
        if (6..9).contains(&rate) {
            heard = rate - 3;
            config |= 0x2b7 << 13 | 5 << 8 | 1 << 7 | u64::from(heard) << 3;
            length = 5;
        }
        let config = &config.to_be_bytes()[3..3 + length];
        let mut out = Vec::new();
        put(&mut out, b"mp4a", |out| {
            out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
            words(out, &[0, 0, u32::from(channels) << 16 | 16, 0]);
            words(out, &[RATES[usize::from(heard)] << 16]);
            put(out, b"esds", |out| {
                let length = length as u8;
                words(out, &[0]);
                out.extend_from_slice(&[3, 23 + length, 0, 0, 0]);
                out.extend_from_slice(&[4, 15 + length, 0x40, 0x15]);
                out.extend_from_slice(&[0; 11]);
                out.extend_from_slice(&[5, length]);
                out.extend_from_slice(config);
                out.extend_from_slice(&[6, 1, 2]);
            });
        });
        Entry(out)
    }
}

/// The width, the height and, of a high profile, the chroma format and the bit depths less 8 of the
/// pictures of a sequence parameter set (ISO/IEC 14496-10 7.3.2.1.1).
fn picture(sps: &[u8]) -> Option<(u16, u16, Option<[u8; 3]>)> {
    let mut bytes = Vec::with_capacity(sps.len());
    for &byte in sps {
        if byte != 3 || !bytes.ends_with(&[0, 0]) {
            bytes.push(byte);
        }
    }
    let mut at = 32;
    let mut bit = || {
        let bit = bytes.get(at / 8)? >> (7 - at % 8) & 1;
        at += 1;
        Some(u32::from(bit))
    };
    let number = |bit: &mut dyn FnMut() -> Option<u32>| {
        let mut zeros = 0;
        while bit()? == 0 {
            zeros += 1;
        }
        (0..zeros)
            .try_fold(1u32, |n, _| n.checked_mul(2)?.checked_add(bit()?))
            .map(|n| n - 1)
    };
    number(&mut bit)?;
    let mut depth = None;
    if matches!(
        sps[1],
        100 | 110 | 122 | 144 | 244 | 44 | 83 | 86 | 118 | 128
    ) {
        let chroma = number(&mut bit)?;
        if chroma == 3 {
            bit()?;
        }
        let (luma, other) = (number(&mut bit)?, number(&mut bit)?);
        depth = Some([chroma.min(3) as u8, luma.min(6) as u8, other.min(6) as u8]);
        bit()?;
        if bit()? == 1 {
            for list in 0..if chroma == 3 { 12 } else { 8 } {
                let (mut last, mut next) = (8, 8);
                for _ in 0..if bit()? == 0 {
                    0
                } else if list < 6 {
                    16
                } else {
                    64
                } {
                    if next != 0 {
                        let code = i64::from(number(&mut bit)?);
                        let change = if code % 2 == 1 {
                            (code + 1) / 2
                        } else {
                            -code / 2
                        };
                        next = (last + change).rem_euclid(256);
                    }
                    last = if next == 0 { last } else { next };
                }
            }
        }
    }
    number(&mut bit)?;
    match number(&mut bit)? {
        0 => drop(number(&mut bit)?),
        1 => {
            bit()?;
            number(&mut bit)?;
            number(&mut bit)?;
            for _ in 0..number(&mut bit)?.min(255) {
                number(&mut bit)?;
            }
        }
        _ => {}
    }
    number(&mut bit)?;
    bit()?;
    let (width, height) = (
        number(&mut bit)?.checked_add(1)?,
        number(&mut bit)?.checked_add(1)?,
    );
    let fields = 2 - bit()?;
    if fields == 2 {
        bit()?;
    }
    bit()?;
    let mut crop = [0; 4];
    if bit()? == 1 {
        for side in &mut crop {
            *side = number(&mut bit)?;
        }
    }
    let (across, down) = match depth {
        None | Some([1, ..]) => (2, 2),
        Some([2, ..]) => (2, 1),
        _ => (1, 1),
    };
    let size = |blocks: u32, unit: u32, cropped: [u32; 2]| {
        let cropped = cropped[0].checked_add(cropped[1])?.checked_mul(unit)?;
        u16::try_from(blocks.checked_mul(16)?.checked_sub(cropped)?)
            .ok()
            .filter(|&size| size > 0)
    };
    Some((
        size(width, across, [crop[0], crop[1]])?,
        size(
            height.checked_mul(fields)?,
            down * fields,
            [crop[2], crop[3]],
        )?,
        depth,
    ))
}

/// Writes the box `kind`, its size once its body is known.
fn put(out: &mut Vec<u8>, kind: &[u8; 4], body: impl FnOnce(&mut Vec<u8>)) {
    let at = out.len();
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(kind);
    body(out);
    let size = (out.len() - at) as u32;
    out[at..at + 4].copy_from_slice(&size.to_be_bytes());
}

fn words(out: &mut Vec<u8>, words: &[u32]) {
    for word in words {
        out.extend_from_slice(&word.to_be_bytes());
    }
}

/// Writes the start of the file, for tracks coded as `entries`, `None` for one it does not have.
pub fn start(out: &mut Vec<u8>, entries: [Option<&Entry>; 2]) {
    const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];
    put(out, b"ftyp", |out| {
        out.extend_from_slice(b"iso6\0\0\0\x01iso6mp41")
    });
    put(out, b"moov", |out| {
        put(out, b"mvhd", |out| {
            words(out, &[0, 0, 0, TICKS as u32, 0, 0x1_0000, 0x100_0000, 0, 0]);
            words(out, &MATRIX);
            words(out, &[0, 0, 0, 0, 0, 0, 3]);
        });
        for (kind, entry) in entries.into_iter().enumerate() {
            let Some(Entry(entry)) = entry else {
                continue;
            };
            let sound = kind == SOUND;
            put(out, b"trak", |out| {
                put(out, b"tkhd", |out| {
                    words(out, &[3, 0, 0, kind as u32 + 1, 0, 0, 0, 0, 0]);
                    words(out, &[if sound { 0x100_0000 } else { 0 }]);
                    words(out, &MATRIX);
                    let size = if sound { &[0; 4] } else { &entry[32..36] };
                    out.extend_from_slice(&[size[0], size[1], 0, 0, size[2], size[3], 0, 0]);
                });
                put(out, b"mdia", |out| {
                    put(out, b"mdhd", |out| {
                        words(out, &[0, 0, 0, TICKS as u32, 0, 0x55c4_0000])
                    });
                    put(out, b"hdlr", |out| {
                        words(out, &[0, 0]);
                        out.extend_from_slice(if sound { b"soun" } else { b"vide" });
                        out.extend_from_slice(&[0; 13]);
                    });
                    put(out, b"minf", |out| {
                        match sound {
                            true => put(out, b"smhd", |out| words(out, &[0, 0])),
                            false => put(out, b"vmhd", |out| words(out, &[1, 0, 0])),
                        }
                        put(out, b"dinf", |out| {
                            put(out, b"dref", |out| {
                                words(out, &[0, 1]);
                                put(out, b"url ", |out| words(out, &[1]));
                            });
                        });
                        put(out, b"stbl", |out| {
                            put(out, b"stsd", |out| {
                                words(out, &[0, 1]);
                                out.extend_from_slice(entry);
                            });
                            put(out, b"stts", |out| words(out, &[0, 0]));
                            put(out, b"stsc", |out| words(out, &[0, 0]));
                            put(out, b"stsz", |out| words(out, &[0, 0, 0]));
                            put(out, b"stco", |out| words(out, &[0, 0]));
                        });
                    });
                });
            });
        }
        put(out, b"mvex", |out| {
            for id in (1..)
                .zip(entries)
                .filter_map(|(id, entry)| entry.and(Some(id)))
            {
                put(out, b"trex", |out| words(out, &[0, id, 1, 0, 0, 0]));
            }
        });
    });
}

/// Writes the fragment `number`: the samples of each track, that follow each other.
pub fn fragment(out: &mut Vec<u8>, number: u32, tracks: [&[Sample]; 2]) {
    const ENTRY: usize = 16;
    let heads = tracks.map(|samples| match samples.len() {
        0 => 0,
        count => 64 + count * ENTRY,
    });
    let mut data = 24 + heads[0] + heads[1] + 8;
    put(out, b"moof", |out| {
        put(out, b"mfhd", |out| words(out, &[0, number]));
        for (id, samples) in (1..).zip(tracks) {
            let Some(first) = samples.first() else {
                continue;
            };
            put(out, b"traf", |out| {
                put(out, b"tfhd", |out| words(out, &[0x2_0000, id]));
                put(out, b"tfdt", |out| {
                    words(out, &[0x100_0000]);
                    out.extend_from_slice(&first.decode.to_be_bytes());
                });
                put(out, b"trun", |out| {
                    words(out, &[0x100_0f01, samples.len() as u32, data as u32]);
                    for sample in samples {
                        let flags = if sample.key {
                            0x200_0000
                        } else {
                            0x100_0000 | NON_SYNC
                        };
                        let shift = (sample.shown - sample.decode) as i32;
                        let size = sample.data.len();
                        words(
                            out,
                            &[
                                sample.lasts as u32,
                                size as u32,
                                flags,
                                shift.cast_unsigned(),
                            ],
                        );
                        data += size;
                    }
                });
            });
        }
    });
    put(out, b"mdat", |out| {
        for sample in tracks.into_iter().flatten() {
            out.extend_from_slice(&sample.data);
        }
    });
}

/// What an initialization section says of a track.
struct Track {
    id: u32,
    kind: usize,
    timescale: u32,
    /// The time of its clock its presentation starts at.
    start: i128,
    /// The duration, the size and the flags of a sample whose fragment says none.
    defaults: [u32; 3],
}

#[derive(Default)]
pub struct Segments {
    tracks: Vec<Track>,
    /// How many samples of the fragment being read were given, and whether its segment gave any.
    given: usize,
    some: bool,
}

impl Segments {
    /// Reads an initialization section.
    pub fn start(&mut self, bytes: &[u8], kinds: [bool; 2], out: &mut Vec<Unit>) -> io::Result<()> {
        let broken = || io::Error::other("the channel's MP4 segments have no header this reads");
        let moov = child(bytes, b"moov").ok_or_else(broken)?;
        let movie = (child(moov, b"mvhd").and_then(clock)).ok_or_else(broken)?;
        self.tracks.clear();
        for (_, trak) in boxes(moov).filter(|(kind, _)| kind == b"trak") {
            let (mut track, entry) = track(trak, movie).ok_or_else(broken)?;
            if kinds.get(track.kind) != Some(&true)
                || self.tracks.iter().any(|t| t.kind == track.kind)
            {
                continue;
            }
            match (track.kind, entry.get(4..8).unwrap_or_default()) {
                (PICTURE, b"avc1" | b"avc3") | (SOUND, b"mp4a") => {}
                (_, b"encv" | b"enca") => {
                    out.push(Unit::Unread("the channel is encrypted".into()));
                }
                (_, kind) => {
                    let name = String::from_utf8_lossy(kind);
                    out.push(Unit::Unread(format!("the channel is coded in {name}")));
                }
            }
            for (_, trex) in boxes(child(moov, b"mvex").unwrap_or_default()) {
                if word(trex, 4) == Some(track.id) {
                    track.defaults = [12, 16, 20].map(|at| word(trex, at).unwrap_or(0));
                }
            }
            out.push(Unit::Entry(track.kind, Entry(entry.to_vec())));
            self.tracks.push(track);
        }
        Ok(())
    }

    /// Leaves a segment.
    pub fn leave(&mut self) {
        (self.given, self.some) = (0, false);
    }

    /// Reads what came of a segment, `whole` once that is its end, and tells how many bytes are done
    /// with. A sample is given once its bytes are there, in the order its fragment tells.
    pub fn read(&mut self, bytes: &[u8], whole: bool, out: &mut Vec<Unit>) -> io::Result<usize> {
        let broken = || io::Error::other("the channel sends broken MP4 segments");
        let (mut left, mut given, count) = (bytes, self.given, out.len());
        while !left.is_empty() {
            let Some((kind, head, size)) = header(left) else {
                // the longest header is all there
                if left.len() >= 16 {
                    return Err(broken());
                }
                break;
            };
            let Some((body, rest)) = left.split_at_checked(size as usize) else {
                break;
            };
            if kind == *b"moof" {
                let mut skip = given;
                let mut all = true;
                for (_, traf) in boxes(&body[head..]) {
                    let some = out.len();
                    all = (self.samples(left, traf, &mut skip, out)).ok_or_else(broken)?;
                    given += out.len() - some;
                    if !all {
                        break;
                    }
                }
                if !all {
                    break;
                }
                given = 0;
            }
            left = rest;
        }
        let some = self.some || out.len() > count;
        if whole && !(some && left.is_empty()) {
            return Err(broken());
        }
        (self.given, self.some) = if whole { (0, false) } else { (given, some) };
        Ok(bytes.len() - left.len())
    }

    /// The samples past the first `skip` of a track's part of the fragment `bytes` start with, and
    /// whether that is all of them: `None` for a part that is broken.
    fn samples(
        &self,
        bytes: &[u8],
        traf: &[u8],
        skip: &mut usize,
        out: &mut Vec<Unit>,
    ) -> Option<bool> {
        let Some(tfhd) = child(traf, b"tfhd") else {
            return Some(true);
        };
        let (flags, id) = (word(tfhd, 0)?, word(tfhd, 4)?);
        let Some(track) = self.tracks.iter().find(|track| track.id == id) else {
            return Some(true);
        };
        // the bytes are found from the fragment, as segments have no place in a file
        if flags & 1 != 0 {
            return None;
        }
        let mut at = if flags & 2 != 0 { 12 } else { 8 };
        let mut defaults = track.defaults;
        for (default, given) in defaults.iter_mut().zip([8, 0x10, 0x20]) {
            if flags & given != 0 {
                *default = word(tfhd, at)?;
                at += 4;
            }
        }
        let tfdt = child(traf, b"tfdt")?;
        let mut decode = match tfdt.first()? {
            0 => u64::from(word(tfdt, 4)?),
            _ => u64::from(word(tfdt, 4)?) << 32 | u64::from(word(tfdt, 8)?),
        };
        let ticks = |time: i128| {
            ((time - track.start) * i128::from(TICKS)).div_euclid(track.timescale.into()) as i64
        };
        let mut data = 0;
        for (_, trun) in boxes(traf).filter(|(kind, _)| kind == b"trun") {
            let (flags, count) = (word(trun, 0)?, word(trun, 4)?);
            let mut at = 8;
            let mut next = || {
                at += 4;
                word(trun, at - 4)
            };
            if flags & 1 != 0 {
                data = usize::try_from(next()?).ok()?;
            }
            let mut first = if flags & 4 != 0 { Some(next()?) } else { None };
            for _ in 0..count {
                // samples of no byte and no field have no other bound
                if out.len() >= MOST_SAMPLES {
                    return None;
                }
                let mut field = |given: u32, default: u32| match flags & given {
                    0 => Some(default),
                    _ => next(),
                };
                let lasts = field(0x100, defaults[0])?;
                let size = field(0x200, defaults[1])? as usize;
                let flags = field(0x400, first.take().unwrap_or(defaults[2]))?;
                let shift = field(0x800, 0)?.cast_signed();
                let end = data.checked_add(size)?;
                let next = decode.wrapping_add(lasts.into());
                if *skip > 0 {
                    *skip -= 1;
                    (decode, data) = (next, end);
                    continue;
                }
                let Some(bytes) = bytes.get(data..end) else {
                    return Some(false);
                };
                let shown = ticks(i128::from(decode) + i128::from(shift));
                let (decodes, lasts) = (ticks(decode.into()), ticks(next.into()));
                let lasts = lasts.wrapping_sub(decodes);
                let key = track.kind == SOUND || flags & NON_SYNC == 0;
                let sample = Sample::new(decodes, shown, lasts, key, bytes.to_vec());
                out.push(Unit::Sample(track.kind, sample));
                (decode, data) = (next, end);
            }
        }
        Some(true)
    }
}

/// A track of an initialization section, and its sample entry.
fn track(trak: &[u8], movie: u32) -> Option<(Track, &[u8])> {
    let mdia = child(trak, b"mdia")?;
    let stsd = child(child(child(mdia, b"minf")?, b"stbl")?, b"stsd")?;
    let entry = stsd.get(8..)?;
    let timescale = clock(child(mdia, b"mdhd")?)?;
    let start = child(trak, b"edts").and_then(|edts| {
        let elst = child(edts, b"elst")?;
        let wide = elst.first()? == &1;
        let mut pause = 0;
        let edits = elst.get(8..)?.chunks_exact(if wide { 20 } else { 12 });
        edits.into_iter().find_map(|edit| {
            let (lasts, start) = match wide {
                true => (
                    i64::from_be_bytes(*edit.first_chunk()?),
                    i64::from_be_bytes(*edit[8..].first_chunk()?),
                ),
                false => (
                    i32::from_be_bytes(*edit.first_chunk()?).into(),
                    i32::from_be_bytes(*edit[4..].first_chunk()?).into(),
                ),
            };
            if start < 0 {
                pause = i128::from(lasts) * i128::from(timescale) / i128::from(movie);
                return None;
            }
            Some(i128::from(start) - pause)
        })
    });
    let entry = entry.get(..header(entry)?.2.try_into().ok()?)?;
    // where a picture's entry has its size
    entry.get(32..36)?;
    let track = Track {
        id: clock(child(trak, b"tkhd")?)?,
        kind: match child(mdia, b"hdlr")?.get(8..12)? {
            b"vide" => PICTURE,
            b"soun" => SOUND,
            _ => usize::MAX,
        },
        timescale,
        start: start.unwrap_or(0),
        defaults: [0; 3],
    };
    Some((track, entry))
}

/// The number after the two dates of `mvhd`, `tkhd` and `mdhd`, never 0: a timescale or a track.
fn clock(head: &[u8]) -> Option<u32> {
    word(head, if head.first()? == &1 { 20 } else { 12 }).filter(|&number| number > 0)
}

/// The kind, the length of the header and the size of the box `bytes` start with.
fn header(bytes: &[u8]) -> Option<([u8; 4], usize, u64)> {
    let kind = *bytes.get(4..)?.first_chunk()?;
    let (head, size) = match word(bytes, 0)? {
        1 => (
            16,
            u64::from(word(bytes, 8)?) << 32 | u64::from(word(bytes, 12)?),
        ),
        size => (8, size.into()),
    };
    (size >= head as u64).then_some((kind, head, size))
}

/// The bodies of the whole boxes of `bytes`.
fn boxes(mut bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let (kind, head, size) = header(bytes)?;
        let (whole, rest) = bytes.split_at_checked(usize::try_from(size).ok()?)?;
        bytes = rest;
        Some((kind, &whole[head..]))
    })
}

fn child<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(bytes)
        .find(|(found, _)| found == kind)
        .map(|(_, body)| body)
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*bytes.get(at..)?.first_chunk()?))
}
