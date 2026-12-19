//! Chapter markers from Matroska (SeekHead + Chapters) and MP4 (Nero `chpl`),
//! read with a few bounded reads so playback start never scans media payloads.

use lexis_core::ffi::LexisStream;
use serde::Serialize;

/// Total bytes one probe may read, whatever the container claims.
const PROBE_BUDGET: usize = 1024 * 1024;
const MKV_HEAD_WINDOW: u64 = 64 * 1024;
const MAX_SEEK_HEAD_BYTES: usize = 64 * 1024;
const MAX_CHAPTERS_BYTES: usize = 512 * 1024;
const MAX_CHPL_BYTES: usize = 256 * 1024;
const MAX_BOX_HOPS: usize = 64;
const MAX_CHAPTERS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChapterInfo {
    pub title: String,
    pub start_ms: u64,
}

/// Returns the chapters of `stream` sorted by start, or none for an unsupported,
/// malformed or chapterless container.
pub fn extract_chapters(stream: &mut LexisStream) -> Vec<ChapterInfo> {
    let Ok(size) = stream.size() else {
        return Vec::new();
    };
    let mut probe = Probe {
        stream,
        size,
        budget: PROBE_BUDGET,
    };
    let mut chapters = match probe.read(0, 8).as_deref() {
        Some([0x1A, 0x45, 0xDF, 0xA3, ..]) => mkv_chapters(&mut probe),
        Some([_, _, _, _, b'f', b't', b'y', b'p']) => mp4_chapters(&mut probe),
        _ => None,
    }
    .unwrap_or_default();
    chapters.truncate(MAX_CHAPTERS);
    chapters.sort_by_key(|c| c.start_ms);
    for (idx, ch) in chapters.iter_mut().enumerate() {
        if ch.title.is_empty() {
            ch.title = format!("Chapter {}", idx + 1);
        }
    }
    chapters
}

struct Probe<'a> {
    stream: &'a mut LexisStream,
    size: u64,
    budget: usize,
}

impl Probe<'_> {
    /// Reads up to `len` bytes at `offset` (fewer at EOF); `None` once the budget is spent.
    fn read(&mut self, offset: u64, len: usize) -> Option<Vec<u8>> {
        let len = len.min(usize::try_from(self.size.saturating_sub(offset)).unwrap_or(usize::MAX));
        self.budget = self.budget.checked_sub(len)?;
        let mut buf = vec![0u8; len];
        let n = self.stream.read_at(offset, &mut buf).ok()?;
        buf.truncate(n);
        Some(buf)
    }
}

fn title_string(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_matches('\0')
        .trim()
        .to_string()
}

// Matroska

const EBML_HEADER: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_POSITION: u32 = 0x53AC;
const CHAPTERS: u32 = 0x1043_A770;
const CLUSTER: u32 = 0x1F43_B675;
const EDITION_ENTRY: u32 = 0x45B9;
const EDITION_FLAG_HIDDEN: u32 = 0x45BD;
const EDITION_FLAG_DEFAULT: u32 = 0x45DB;
const CHAPTER_ATOM: u32 = 0xB6;
const CHAPTER_TIME_START: u32 = 0x91;
const CHAPTER_FLAG_HIDDEN: u32 = 0x98;
const CHAPTER_FLAG_ENABLED: u32 = 0x4598;
const CHAPTER_DISPLAY: u32 = 0x80;
const CHAP_STRING: u32 = 0x85;

/// Decodes an element header: (id, data size or `None` when unknown, header length).
fn ebml_header(buf: &[u8]) -> Option<(u32, Option<u64>, usize)> {
    let id_len = buf.first()?.leading_zeros() as usize + 1;
    let size_first = *buf.get(id_len)?;
    let size_len = size_first.leading_zeros() as usize + 1;
    if id_len > 4 || size_len > 8 || buf.len() < id_len + size_len {
        return None;
    }
    let id = buf[..id_len]
        .iter()
        .fold(0u32, |v, &b| (v << 8) | u32::from(b));
    let mask = if size_len == 8 { 0 } else { 0xFFu8 >> size_len };
    let size = buf[id_len + 1..id_len + size_len]
        .iter()
        .fold(u64::from(size_first & mask), |v, &b| {
            (v << 8) | u64::from(b)
        });
    let unknown = size == (1u64 << (7 * size_len)) - 1;
    Some((id, (!unknown).then_some(size), id_len + size_len))
}

fn ebml_uint(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .take(8)
        .fold(0, |v, &b| (v << 8) | u64::from(b))
}

/// Children of a master element's payload, stopping at the first malformed one.
fn ebml_children(mut buf: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    std::iter::from_fn(move || {
        let (id, size, header_len) = ebml_header(buf)?;
        let end = header_len.checked_add(usize::try_from(size?).ok()?)?;
        let payload = buf.get(header_len..end)?;
        buf = &buf[end..];
        Some((id, payload))
    })
}

/// Payload of the element `id` at `at`, sliced from `head` when it lies inside it.
fn mkv_element(probe: &mut Probe, head: &[u8], at: u64, id: u32, max: usize) -> Option<Vec<u8>> {
    let cached = |from: u64, len: usize| {
        let start = usize::try_from(from).ok()?;
        head.get(start..start.checked_add(len)?).map(<[u8]>::to_vec)
    };
    let header = cached(at, 12).or_else(|| probe.read(at, 12))?;
    let (found, size, header_len) = ebml_header(&header)?;
    let size = usize::try_from(size?)
        .ok()
        .filter(|&s| found == id && s <= max)?;
    let start = at + header_len as u64;
    let payload = cached(start, size).or_else(|| probe.read(start, size))?;
    (payload.len() == size).then_some(payload)
}

fn mkv_chapters(probe: &mut Probe) -> Option<Vec<ChapterInfo>> {
    let head = probe.read(0, MKV_HEAD_WINDOW as usize)?;
    let (id, size, header_len) = ebml_header(&head)?;
    if id != EBML_HEADER {
        return None;
    }
    let segment_at = header_len.checked_add(usize::try_from(size?).ok()?)?;
    let (id, _, header_len) = ebml_header(head.get(segment_at..)?)?;
    if id != SEGMENT {
        return None;
    }
    let segment_start = (segment_at + header_len) as u64;

    // Top-level elements before the first Cluster: Chapters itself, or SeekHeads pointing at it.
    let mut chapters_at = None;
    let mut seek_heads = Vec::new();
    let mut pos = segment_at + header_len;
    while let Some((id, size, header_len)) = head.get(pos..).and_then(ebml_header) {
        match id {
            CHAPTERS => {
                chapters_at = Some(pos as u64);
                break;
            }
            SEEK_HEAD => seek_heads.push(pos as u64),
            CLUSTER => break,
            _ => {}
        }
        let Some(next) = size
            .and_then(|s| usize::try_from(s).ok())
            .and_then(|s| (pos + header_len).checked_add(s))
        else {
            break;
        };
        pos = next;
    }

    // A SeekHead may point at a second one (often at the end of the file): visit at most four.
    let mut visited = 0;
    while chapters_at.is_none() && visited < 4 {
        let Some(at) = seek_heads.pop() else { break };
        visited += 1;
        let Some(payload) = mkv_element(probe, &head, at, SEEK_HEAD, MAX_SEEK_HEAD_BYTES) else {
            continue;
        };
        for (id, seek) in ebml_children(&payload) {
            if id != SEEK {
                continue;
            }
            let mut target = 0;
            let mut position = None;
            for (id, field) in ebml_children(seek) {
                match id {
                    SEEK_ID => target = ebml_uint(field) as u32,
                    SEEK_POSITION => position = segment_start.checked_add(ebml_uint(field)),
                    _ => {}
                }
            }
            match (target, position) {
                (CHAPTERS, Some(p)) => chapters_at = Some(p),
                (SEEK_HEAD, Some(p)) if p != at => seek_heads.push(p),
                _ => {}
            }
        }
    }

    let payload = mkv_element(probe, &head, chapters_at?, CHAPTERS, MAX_CHAPTERS_BYTES)?;
    Some(mkv_editions(&payload))
}

/// The default edition's visible top-level chapters, else the first visible edition's.
fn mkv_editions(chapters: &[u8]) -> Vec<ChapterInfo> {
    let mut first = None;
    for (_, edition) in ebml_children(chapters).filter(|(id, _)| *id == EDITION_ENTRY) {
        let mut is_default = false;
        let mut hidden = false;
        let mut list = Vec::new();
        for (id, field) in ebml_children(edition) {
            match id {
                EDITION_FLAG_DEFAULT => is_default = ebml_uint(field) != 0,
                EDITION_FLAG_HIDDEN => hidden = ebml_uint(field) != 0,
                CHAPTER_ATOM => list.extend(mkv_atom(field)),
                _ => {}
            }
        }
        if hidden || list.is_empty() {
            continue;
        }
        if is_default {
            return list;
        }
        first.get_or_insert(list);
    }
    first.unwrap_or_default()
}

fn mkv_atom(atom: &[u8]) -> Option<ChapterInfo> {
    let mut start_ns = None;
    let mut visible = true;
    let mut title = String::new();
    for (id, field) in ebml_children(atom) {
        match id {
            CHAPTER_TIME_START => start_ns = Some(ebml_uint(field)),
            CHAPTER_FLAG_HIDDEN => visible &= ebml_uint(field) == 0,
            CHAPTER_FLAG_ENABLED => visible &= ebml_uint(field) != 0,
            CHAPTER_DISPLAY if title.is_empty() => {
                if let Some((_, s)) = ebml_children(field).find(|(id, _)| *id == CHAP_STRING) {
                    title = title_string(s);
                }
            }
            _ => {}
        }
    }
    Some(ChapterInfo {
        title,
        start_ms: start_ns? / 1_000_000,
    })
    .filter(|_| visible)
}

// MP4

/// Payload range of the first `kind` box among the boxes in `start..end`.
fn mp4_find(probe: &mut Probe, mut pos: u64, end: u64, kind: &[u8; 4]) -> Option<(u64, u64)> {
    for _ in 0..MAX_BOX_HOPS {
        let header = probe.read(pos, 16)?;
        let (size, header_len) = match u32::from_be_bytes(header.get(..4)?.try_into().ok()?) {
            0 => (end - pos, 8),
            1 => (u64::from_be_bytes(header.get(8..16)?.try_into().ok()?), 16),
            n => (u64::from(n), 8),
        };
        let box_end = pos
            .checked_add(size)
            .filter(|&e| size >= header_len && e <= end)?;
        if header.get(4..8)? == kind {
            return Some((pos + header_len, box_end));
        }
        if box_end >= end {
            return None;
        }
        pos = box_end;
    }
    None
}

fn mp4_chapters(probe: &mut Probe) -> Option<Vec<ChapterInfo>> {
    let size = probe.size;
    let (start, end) = mp4_find(probe, 0, size, b"moov")?;
    let (start, end) = mp4_find(probe, start, end, b"udta")?;
    let (start, end) = mp4_find(probe, start, end, b"chpl")?;
    let len = usize::try_from(end - start)
        .ok()
        .filter(|&l| l <= MAX_CHPL_BYTES)?;
    Some(parse_chpl(&probe.read(start, len)?))
}

/// Nero `chpl`: version, flags, a reserved u32 in version 1, a u8 count, then
/// per chapter a u64 start in 100 ns units and a u8-prefixed UTF-8 title.
fn parse_chpl(payload: &[u8]) -> Vec<ChapterInfo> {
    let mut pos = if payload.first() == Some(&1) { 8 } else { 4 };
    let Some(&count) = payload.get(pos) else {
        return Vec::new();
    };
    pos += 1;
    let mut chapters = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let Some(start) = payload.get(pos..pos + 8) else {
            break;
        };
        let start_100ns = u64::from_be_bytes(start.try_into().unwrap_or_default());
        let title_len = usize::from(payload.get(pos + 8).copied().unwrap_or(0));
        let Some(title) = payload.get(pos + 9..pos + 9 + title_len) else {
            break;
        };
        chapters.push(ChapterInfo {
            title: title_string(title),
            start_ms: start_100ns / 10_000,
        });
        pos += 9 + title_len;
    }
    chapters
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read, Seek, SeekFrom};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ebml(id: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.push(0x01); // 8-byte size vint
        out.extend_from_slice(&(payload.len() as u64).to_be_bytes()[1..]);
        out.extend_from_slice(payload);
        out
    }

    fn ebml_u(id: &[u8], v: u64) -> Vec<u8> {
        ebml(id, &v.to_be_bytes())
    }

    fn atom(start_ns: u64, title: &str, hidden: bool) -> Vec<u8> {
        let mut body = ebml_u(&[0x91], start_ns);
        if hidden {
            body.extend(ebml_u(&[0x98], 1));
        }
        body.extend(ebml(&[0x80], &ebml(&[0x85], title.as_bytes())));
        ebml(&[0xB6], &body)
    }

    fn mp4_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = ((8 + payload.len()) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        out
    }

    /// A huge file of zeros except a few regions, counting the bytes actually read.
    struct Sparse {
        size: u64,
        pos: u64,
        regions: Vec<(u64, Vec<u8>)>,
        read: Arc<AtomicUsize>,
    }

    impl Read for Sparse {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = (self.size.saturating_sub(self.pos)).min(buf.len() as u64) as usize;
            buf[..n].fill(0);
            for (start, data) in &self.regions {
                let lo = self.pos.max(*start);
                let hi = (self.pos + n as u64).min(start + data.len() as u64);
                if lo < hi {
                    let (d, s, l) = (
                        (lo - self.pos) as usize,
                        (lo - start) as usize,
                        (hi - lo) as usize,
                    );
                    buf[d..d + l].copy_from_slice(&data[s..s + l]);
                }
            }
            self.pos += n as u64;
            self.read.fetch_add(n, Ordering::Relaxed);
            Ok(n)
        }
    }

    impl Seek for Sparse {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.pos = match to {
                SeekFrom::Start(p) => p,
                SeekFrom::End(d) => self.size.saturating_add_signed(d),
                SeekFrom::Current(d) => self.pos.saturating_add_signed(d),
            };
            Ok(self.pos)
        }
    }

    fn sparse_chapters(size: u64, regions: Vec<(u64, Vec<u8>)>) -> (Vec<ChapterInfo>, usize) {
        let read = Arc::new(AtomicUsize::new(0));
        let sparse = Sparse {
            size,
            pos: 0,
            regions,
            read: read.clone(),
        };
        let chapters = extract_chapters(&mut LexisStream::from_reader(Box::new(sparse)));
        (chapters, read.load(Ordering::Relaxed))
    }

    fn ch(title: &str, start_ms: u64) -> ChapterInfo {
        ChapterInfo {
            title: title.into(),
            start_ms,
        }
    }

    #[test]
    fn mkv_follows_seek_heads_to_chapters_past_a_huge_cluster() {
        let mut ordered = ebml_u(&[0x45, 0xDB], 0);
        ordered.extend(atom(5_000_000_000, "Ignored", false));
        let mut default = ebml_u(&[0x45, 0xDB], 1);
        default.extend(atom(300_000_000_000, "Into Orbit", false));
        default.extend(atom(90_000_000_000, "Hidden", true));
        default.extend(atom(0, "", false));
        let mut editions = ebml(&[0x45, 0xB9], &ordered);
        editions.extend(ebml(&[0x45, 0xB9], &default));
        let chapters = ebml(&[0x10, 0x43, 0xA7, 0x70], &editions);

        let seek = |id: &[u8], pos: u64| {
            let mut body = ebml(&[0x53, 0xAB], id);
            body.extend(ebml_u(&[0x53, 0xAC], pos));
            ebml(&[0x4D, 0xBB], &body)
        };
        // The first SeekHead points at a second one at the end, which points at Chapters.
        let gib = 1u64 << 30;
        let tail_seek_head = ebml(
            &[0x11, 0x4D, 0x9B, 0x74],
            &seek(&[0x10, 0x43, 0xA7, 0x70], 2 * gib),
        );
        let mut head = ebml(&[0x1A, 0x45, 0xDF, 0xA3], &[0x42, 0x86, 0x81, 0x01]);
        head.extend([
            0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ]);
        let segment = head.len() as u64;
        head.extend(ebml(
            &[0x11, 0x4D, 0x9B, 0x74],
            &seek(&[0x11, 0x4D, 0x9B, 0x74], 3 * gib),
        ));
        head.extend([
            0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ]);

        let size = segment + 3 * gib + tail_seek_head.len() as u64;
        let (found, read) = sparse_chapters(
            size,
            vec![
                (0, head),
                (segment + 2 * gib, chapters),
                (segment + 3 * gib, tail_seek_head),
            ],
        );
        assert_eq!(found, vec![ch("Chapter 1", 0), ch("Into Orbit", 300_000)]);
        assert!(read <= MKV_HEAD_WINDOW as usize + 512, "read {read} bytes");
    }

    #[test]
    fn mp4_chpl_after_a_huge_mdat() {
        let mut chpl = vec![1, 0, 0, 0, 0, 0, 0, 0, 2];
        for (start, title) in [(1_255_000_000u64, "Acte II"), (0, "Opening")] {
            chpl.extend(start.to_be_bytes());
            chpl.push(title.len() as u8);
            chpl.extend(title.as_bytes());
        }
        let moov = mp4_box(
            b"moov",
            &[
                mp4_box(b"mvhd", &[0; 100]),
                mp4_box(b"udta", &mp4_box(b"chpl", &chpl)),
            ]
            .concat(),
        );
        let mut head = mp4_box(b"ftyp", b"isom\0\0\x02\0");
        let mdat_at = head.len() as u64;
        let mdat_size = 1u64 << 30;
        head.extend(1u32.to_be_bytes());
        head.extend(b"mdat");
        head.extend(mdat_size.to_be_bytes());

        let moov_at = mdat_at + mdat_size;
        let size = moov_at + moov.len() as u64;
        let (found, read) = sparse_chapters(size, vec![(0, head), (moov_at, moov)]);
        assert_eq!(found, vec![ch("Opening", 0), ch("Acte II", 125_500)]);
        assert!(read < 256, "read {read} bytes");
    }

    #[test]
    fn malformed_containers_yield_no_chapters() {
        let cases: &[&[u8]] = &[
            b"",
            b"short",
            b"\x1A\x45\xDF\xA3",
            b"\x1A\x45\xDF\xA3\x00\x00\x00\x00\xFF\xFF\xFF\xFF\xFF\xFF",
            b"\x1A\x45\xDF\xA3\x81\x00\x18\x53\x80\x67\xFF\xFF\x11\x4D\x9B\x74\x90",
            b"\x00\x00\x00\x00ftyp\x00\x00\x00\x00",
            b"\x00\x00\x00\x01ftyp\x00\x00\x00\x00\x00\x00\x00\x04",
            b"\x00\x00\x00\x08ftyp\x00\x00\x00\x18moov\x00\x00\x00\x10udta\x00\x00\x00\x08chpl",
            b"\x00\x00\x00\x08ftyp\x00\x00\x00\x1dmoov\x00\x00\x00\x15udta\x00\x00\x00\x0dchpl\x01\x00\x00\x00\x00",
        ];
        for bytes in cases {
            let mut stream = LexisStream::from_reader(Box::new(Cursor::new(bytes.to_vec())));
            assert!(extract_chapters(&mut stream).is_empty());
        }
    }
}
