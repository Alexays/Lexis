//! MPEG-TS (ISO/IEC 13818-1) with H.264 and AAC in ADTS.

use super::mp4::{self, Entry};
use super::{Sample, Unit, PICTURE, SOUND, TICKS};
use std::io;

/// The first byte of a packet.
pub const SYNC: u8 = 0x47;
const PACKET: usize = 188;
/// No picture is this large.
const MOST: usize = 8 << 20;
/// How many parameter sets of a kind an MP4 file can hold.
const MOST_SETS: usize = 31;

#[derive(Clone, Default)]
pub struct Ts {
    pmt: Option<u16>,
    section: Vec<u8>,
    streams: [Stream; 2],
    /// The picture that goes on until the next one starts, and when it decodes and is shown.
    picture: Vec<u8>,
    times: Option<(i64, i64)>,
    /// The parameter sets of the picture, each kind's.
    sets: [Vec<Vec<u8>>; 2],
    /// The two bytes of an ADTS header that say how the sound is coded.
    coded: Option<[u8; 2]>,
    /// The start of a frame of sound whose end is in the next packet, and when it is heard.
    cut: Vec<u8>,
    heard: Option<i64>,
    /// Whether the segment being read has packets of its streams that can be read, and that cannot.
    clear: bool,
    scrambled: bool,
}

#[derive(Clone, Default)]
struct Stream {
    pid: Option<u16>,
    /// The PES packet being read.
    pes: Vec<u8>,
}

impl Ts {
    /// Leaves a segment, and forgets what the next one does not go on from. The last picture is whole,
    /// as its segment was, unless this one had `begun`.
    pub fn leave(&mut self, begun: bool, out: &mut Vec<Unit>) {
        if !begun {
            let _ = self.packet(PICTURE, out);
            let _ = self.picture(out);
        }
        for stream in &mut self.streams {
            stream.pes.clear();
        }
        self.section.clear();
        self.picture.clear();
        self.times = None;
        self.cut.clear();
        self.heard = None;
        (self.clear, self.scrambled) = (false, false);
    }

    /// Reads what came of a segment, `whole` once that is its end, the tracks of `kinds`, and tells how
    /// many bytes it took. A segment that is not whole packets, or has some that cannot be read, is
    /// damaged.
    pub fn read(
        &mut self,
        bytes: &[u8],
        whole: bool,
        kinds: [bool; 2],
        out: &mut Vec<Unit>,
    ) -> io::Result<usize> {
        let damaged = || io::Error::other("the channel sends damaged segments");
        let (packets, rest) = bytes.as_chunks::<PACKET>();
        if whole && !rest.is_empty() || packets.iter().any(|packet| packet[0] != SYNC) {
            return Err(damaged());
        }
        for packet in packets {
            let pid = u16::from_be_bytes([packet[1], packet[2]]) & 0x1fff;
            let starts = packet[1] & 0x40 != 0;
            let head = match packet[3] >> 4 & 3 {
                1 => 4,
                3 => 5 + usize::from(packet[4]),
                _ => continue,
            };
            let Some(payload) = packet.get(head..).filter(|payload| !payload.is_empty()) else {
                continue;
            };
            if pid == 0 || self.pmt == Some(pid) {
                self.table(pid, starts, payload, kinds, out)
                    .ok_or_else(damaged)?;
            } else if let Some(kind) = self.streams.iter().position(|s| s.pid == Some(pid)) {
                let scrambled = packet[3] >> 6 != 0;
                self.scrambled |= scrambled;
                self.clear |= !scrambled;
                if self.scrambled && self.clear {
                    return Err(damaged());
                }
                if scrambled {
                    continue;
                }
                if starts {
                    self.packet(kind, out).ok_or_else(damaged)?;
                }
                let pes = &mut self.streams[kind].pes;
                if (starts || !pes.is_empty()) && pes.len() < MOST {
                    pes.extend_from_slice(payload);
                }
                // one that gives its length needs not wait for the next
                if let [_, _, _, _, high, low, ..] = pes[..] {
                    let length = usize::from(u16::from_be_bytes([high, low]));
                    if length > 0 && pes.len() >= 6 + length {
                        self.packet(kind, out).ok_or_else(damaged)?;
                    }
                }
            }
        }
        if whole {
            if self.scrambled {
                out.push(Unit::Unread("the channel is encrypted".into()));
            } else if !self.clear && out.is_empty() {
                return Err(damaged());
            }
            (self.clear, self.scrambled) = (false, false);
        }
        Ok(packets.len() * PACKET)
    }

    /// A part of the table of programs, or of the one of the first program's streams: `None` for one
    /// that is damaged.
    fn table(
        &mut self,
        pid: u16,
        starts: bool,
        payload: &[u8],
        kinds: [bool; 2],
        out: &mut Vec<Unit>,
    ) -> Option<()> {
        if starts {
            let skip = 1 + usize::from(payload[0]);
            self.section = payload.get(skip..).unwrap_or_default().to_vec();
        } else if !self.section.is_empty() {
            self.section.extend_from_slice(payload);
        }
        let length = |at: usize| {
            Some(usize::from(u16::from_be_bytes([
                self.section.get(at)? & 0xf,
                *self.section.get(at + 1)?,
            ])))
        };
        let Some(table) = length(1)
            .and_then(|length| self.section.get(..3 + length))
            .filter(|table| table[0] == if pid == 0 { 0 } else { 2 })
        else {
            return Some(());
        };
        // its last bytes make the CRC of it all 0
        let crc = table.iter().fold(u32::MAX, |crc, &byte| {
            (0..8).fold(crc ^ u32::from(byte) << 24, |crc, _| {
                (crc << 1) ^ ((crc >> 31) * 0x04c1_1db7)
            })
        });
        let (table, _) = table.split_last_chunk::<4>().filter(|_| crc == 0)?;
        let pid_at = |at: usize| {
            Some(u16::from_be_bytes([
                table.get(at)? & 0x1f,
                *table.get(at + 1)?,
            ]))
        };
        if pid == 0 {
            let (programs, _) = table.get(8..).unwrap_or_default().as_chunks::<4>();
            let first = (programs.iter()).position(|program| program[..2] != [0, 0]);
            self.pmt = first.and_then(|at| pid_at(10 + 4 * at));
        } else {
            let mut at = 12 + length(10).unwrap_or(0);
            let (mut pids, mut other) = ([None; 2], None);
            while let (Some(&kind), Some(pid)) = (table.get(at), pid_at(at + 1)) {
                match kind {
                    0x1b => pids[PICTURE] = pids[PICTURE].or(Some(pid)),
                    0x0f => pids[SOUND] = pids[SOUND].or(Some(pid)),
                    0x01 | 0x02 => other = other.or(Some((PICTURE, "MPEG-2"))),
                    0x24 => other = other.or(Some((PICTURE, "HEVC"))),
                    0x03 | 0x04 => other = other.or(Some((SOUND, "MPEG"))),
                    0x81 | 0x87 => other = other.or(Some((SOUND, "Dolby"))),
                    0x11 => other = other.or(Some((SOUND, "LATM"))),
                    _ => {}
                }
                at += 5 + length(at + 3).unwrap_or(0);
            }
            if let Some((kind, name)) = other.filter(|&(kind, _)| pids[kind].is_none()) {
                if kinds[kind] {
                    let kind = ["picture", "sound"][kind];
                    out.push(Unit::Unread(format!("the channel has {name} {kind}")));
                }
            }
            for (kind, stream) in self.streams.iter_mut().enumerate() {
                stream.pid = pids[kind].filter(|_| kinds[kind]);
            }
        }
        self.section.clear();
        Some(())
    }

    /// Gives the samples of the PES packet read of a stream: `None` for a picture that is damaged.
    fn packet(&mut self, kind: usize, out: &mut Vec<Unit>) -> Option<()> {
        let pes = std::mem::take(&mut self.streams[kind].pes);
        let [0, 0, 1, _, high, low, _, flags, head, ..] = pes[..] else {
            return Some(());
        };
        let end = match usize::from(u16::from_be_bytes([high, low])) {
            0 => pes.len(),
            length => pes.len().min(6 + length),
        };
        let Some(payload) = pes.get(9 + usize::from(head)..end) else {
            return Some(());
        };
        let time = |at: usize| {
            let [a, b, c, d, e] = *pes.get(at..)?.first_chunk()?;
            let [a, b, c, d, e] = [a, b, c, d, e].map(i64::from);
            Some((a >> 1 & 7) << 30 | b << 22 | (c >> 1) << 15 | d << 7 | e >> 1)
        };
        let shown = (flags & 0x80 != 0).then(|| time(9)).flatten();
        if kind == SOUND {
            self.sound(payload, shown, out);
        } else {
            // a picture may be cut anywhere: a packet without the start of one has more of it, and
            // so has one with no time unless it begins at a delimiter
            if starts(payload, shown.is_some()) {
                self.picture(out)?;
                let decode = (flags & 0x40 != 0).then(|| time(14)).flatten();
                self.times = shown.map(|shown| (decode.unwrap_or(shown), shown));
            }
            if self.times.is_some() && self.picture.len() < MOST {
                self.picture.extend_from_slice(payload);
            }
        }
        Some(())
    }

    /// Gives the picture read: its NAL units, each after its length instead of a start code.
    fn picture(&mut self, out: &mut Vec<Unit>) -> Option<()> {
        let stream = std::mem::take(&mut self.picture);
        let Some((decode, shown)) = self.times.take() else {
            return Some(());
        };
        let mut data = Vec::with_capacity(stream.len() + 16);
        let mut sets = [Vec::new(), Vec::new()];
        let mut key = false;
        for unit in units(&stream) {
            match unit[0] & 0x1f {
                kind @ (7 | 8) => {
                    let sets: &mut Vec<Vec<u8>> = &mut sets[usize::from(kind - 7)];
                    if sets.len() < MOST_SETS && !sets.iter().any(|set| set == unit) {
                        sets.push(unit.to_vec());
                    }
                }
                // delimiters, ends and filling
                9..=12 => {}
                kind => {
                    key |= kind == 5;
                    data.extend_from_slice(&(unit.len() as u32).to_be_bytes());
                    data.extend_from_slice(unit);
                }
            }
        }
        // a broadcast repeats its parameter sets where a decoder can start
        key |= !sets[0].is_empty();
        let mut same = true;
        for (sets, known) in sets.iter_mut().zip(&self.sets) {
            same &= sets.iter().all(|set| known.contains(set));
            if sets.is_empty() {
                sets.clone_from(known);
            }
        }
        if !same && sets.iter().all(|sets| !sets.is_empty()) {
            out.push(Unit::Entry(PICTURE, Entry::avc(&sets[0], &sets[1])?));
            self.sets = sets;
        }
        if !data.is_empty() && !self.sets[0].is_empty() {
            out.push(Unit::Sample(
                PICTURE,
                Sample::new(decode, shown, 0, key, data),
            ));
        }
        Some(())
    }

    /// Frames of sound, the first that starts in `payload` heard at `shown`.
    fn sound(&mut self, payload: &[u8], mut shown: Option<i64>, out: &mut Vec<Unit>) {
        let starts = self.cut.len();
        let mut bytes = std::mem::take(&mut self.cut);
        bytes.extend_from_slice(payload);
        let mut at = 0;
        while let Some(&[sync, a, b, c, d, e, _]) = bytes[at..].first_chunk() {
            let length = usize::from(c & 3) << 11 | usize::from(d) << 3 | usize::from(e) >> 5;
            let head = if a & 1 == 0 { 9 } else { 7 };
            let rate = mp4::RATES.get(usize::from(b >> 2 & 15));
            let end = at + length;
            // the next frame, when it is here, says this one is whole
            let next = bytes
                .get(end..end + 2)
                .is_none_or(|n| n[0] == 0xff && n[1] & 0xf6 == 0xf0);
            let (true, true, Some(&rate)) = (
                sync == 0xff && a & 0xf6 == 0xf0 && length > head,
                next,
                rate,
            ) else {
                at += 1;
                continue;
            };
            if at >= starts {
                self.heard = shown.take().or(self.heard);
            }
            let Some(frame) = bytes.get(at + head..end) else {
                break;
            };
            let coded = [b & 0xfd, c & 0xc0];
            if self.coded != Some(coded) {
                if b >> 6 != 1 || b & 1 == 0 && c >> 6 == 0 {
                    let why = "the channel's sound is not AAC-LC or HE-AAC";
                    out.push(Unit::Unread(why.into()));
                    return;
                }
                self.coded = Some(coded);
                out.push(Unit::Entry(
                    SOUND,
                    Entry::aac(b >> 2 & 15, (b & 1) << 2 | c >> 6),
                ));
            }
            if let Some(time) = &mut self.heard {
                let lasts = 1024 * TICKS / i64::from(rate);
                let sample = Sample::new(*time, *time, lasts, true, frame.to_vec());
                out.push(Unit::Sample(SOUND, sample));
                *time += lasts;
            }
            at = end;
        }
        self.cut = bytes.split_off(at);
    }
}

/// Whether a picture starts where these bytes do: at a delimiter or, with a time, at any NAL unit
/// that is no slice past its first macroblock.
fn starts(bytes: &[u8], timed: bool) -> bool {
    let zeros = bytes.iter().take_while(|&&byte| byte == 0).count();
    zeros >= 2
        && matches!(bytes[zeros..], [1, unit, first, ..]
            if unit & 0x1f == 9 || timed && (!matches!(unit & 0x1f, 1..=5) || first & 0x80 != 0))
}

/// The NAL units of a byte stream (ISO/IEC 14496-10 annex B), without the zeros after them.
fn units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let start = |mut at: usize| {
        while let Some(&[a, b, c]) = stream.get(at..)?.first_chunk() {
            match (a, b, c) {
                (0, 0, 1) => return Some(at),
                (.., 2..) => at += 3,
                _ => at += 1,
            }
        }
        None
    };
    let mut next = start(0);
    std::iter::from_fn(move || {
        let from = next? + 3;
        next = start(from);
        let mut unit = &stream[from..next.unwrap_or(stream.len())];
        while let [rest @ .., 0] = unit {
            unit = rest;
        }
        Some(unit)
    })
    .filter(|unit| !unit.is_empty())
}
