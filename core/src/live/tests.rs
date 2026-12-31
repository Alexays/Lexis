//! A test pattern and a tone in six segments of a second, as MPEG-TS and as fragmented MP4, served
//! the ways a channel can be. Each ends with `other.ts`, as only another coding ends a stream.

use super::{mp4, open, Sample, Unit, KEPT, PICTURE, SOUND, TICKS};
use crate::ffi::LexisStream;
use crate::plex::fake::{FakeServer, Reply};
use crate::source::{Outlook, SourceError};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

macro_rules! clip {
    ($name:literal) => {
        include_bytes!(concat!("clips/", $name)) as &[u8]
    };
}

const TS: [&[u8]; 6] = [
    clip!("0.ts"),
    clip!("1.ts"),
    clip!("2.ts"),
    clip!("3.ts"),
    clip!("4.ts"),
    clip!("5.ts"),
];
const MP4: [&[u8]; 6] = [
    clip!("0.m4s"),
    clip!("1.m4s"),
    clip!("2.m4s"),
    clip!("3.m4s"),
    clip!("4.m4s"),
    clip!("5.m4s"),
];
const INIT: &[u8] = clip!("init.mp4");
/// Smaller pictures, and HE-AAC.
const OTHER: &[u8] = clip!("other.ts");
/// How long a picture and a frame of sound of the clips last.
const LASTS: [i64; 2] = [9000, 1920];
/// A packet that only takes room.
const NOTHING: [u8; 188] = {
    let mut packet = [0xff; 188];
    (packet[0], packet[1], packet[3]) = (0x47, 0x1f, 0x10);
    packet
};

/// Its picture and its sound have a playlist each.
const APART: &str = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",URI=\"sound/live\"\n\
                     #EXT-X-STREAM-INF:BANDWIDTH=9,AUDIO=\"a\"\npicture/live\n";

/// A server whose answer is by the path, the query, and how many times the path was asked before.
fn server(answer: impl Fn(&str, &str, usize) -> Reply + Send + Sync + 'static) -> FakeServer {
    let asked = Mutex::new(HashMap::new());
    FakeServer::start(move |req| {
        let (path, query) = req.url.split_once('?').unwrap_or((&req.url, ""));
        let mut asked = asked.lock();
        let times: &mut usize = asked.entry(path.to_string()).or_default();
        *times += 1;
        answer(path, query, *times - 1)
    })
}

fn body(bytes: impl Into<Vec<u8>>) -> Reply {
    Reply {
        status: 200,
        headers: Vec::new(),
        body: bytes.into(),
    }
}

fn moved(to: &str) -> Reply {
    Reply {
        status: 302,
        headers: vec![("Location".into(), to.into())],
        body: Vec::new(),
    }
}

/// A playlist of segments of a second from `number`: their addresses, and tags as they are.
fn playlist(number: u64, lines: &str) -> Reply {
    let mut text = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:{number}\n#EXT-X-UNKNOWN\n"
    );
    for line in lines.split_whitespace() {
        let length = if line.starts_with('#') {
            ""
        } else {
            "#EXTINF:1.0,\n"
        };
        text += &format!("{length}{line}\n");
    }
    body(text)
}

/// The clip a path names by its last character before the extension.
fn clip(path: &str) -> Reply {
    let (name, clips) = match path.rsplit_once('.') {
        Some((_, "mp4")) => return body(INIT),
        Some((name, "m4s")) => (name, MP4),
        Some((name, _)) => (name, TS),
        None => (path, TS),
    };
    match name.chars().last().and_then(|n| n.to_digit(10)) {
        Some(n) => body(clips[n as usize]),
        None if name.ends_with("other") => body(OTHER),
        None => Reply::status(404),
    }
}

/// `ts` with the times of its samples `by` later, on the clock of 33 bits.
fn later(ts: &[u8], by: i64) -> Vec<u8> {
    let mut ts = ts.to_vec();
    for packet in ts.as_chunks_mut::<188>().0 {
        let payload = if packet[3] & 0x20 != 0 {
            5 + usize::from(packet[4])
        } else {
            4
        };
        let Some(pes) = packet
            .get_mut(payload..)
            .filter(|p| p.starts_with(&[0, 0, 1]))
        else {
            continue;
        };
        for at in (0..usize::from(pes[7] >> 6).saturating_sub(1)).map(|n| 9 + 5 * n) {
            let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(|n| i64::from(pes[at + n]));
            let time = (a >> 1 & 7) << 30 | b << 22 | (c >> 1) << 15 | d << 7 | e >> 1;
            let time = time + by;
            pes[at] = pes[at] & 0xf1 | (time >> 30 << 1) as u8 & 0xe;
            pes[at + 1] = (time >> 22) as u8;
            pes[at + 2] = (time >> 15 << 1) as u8 | 1;
            pes[at + 3] = (time >> 7) as u8;
            pes[at + 4] = (time << 1) as u8 | 1;
        }
    }
    ts
}

/// `ts` with `room` packets that only take room after each.
fn spread(ts: &[u8], room: usize) -> Vec<u8> {
    let packets = ts.as_chunks::<188>().0.iter();
    packets.fold(Vec::new(), |mut all, packet| {
        all.extend(packet);
        all.extend(NOTHING.repeat(room));
        all
    })
}

/// Some clips as one fragment that starts its segment, their samples `by` later, each with room after.
fn fragment(clips: &[&[u8]], by: i64) -> Vec<u8> {
    let mut samples = tracks(&[INIT, &clips.concat()].concat()).1;
    for sample in samples.iter_mut().flatten() {
        sample.decode += by;
        sample.shown += by;
        sample.data.extend([0; 2000]);
    }
    let mut fragment = Vec::new();
    mp4::fragment(&mut fragment, 1, samples.each_ref().map(|track| &track[..]));
    fragment
}

/// The initialization section of these fragments.
fn map() -> Vec<u8> {
    let mut map = Vec::new();
    let (entries, _) = tracks(&[INIT, MP4[0]].concat());
    mp4::start(&mut map, [Some(&entries[0]), Some(&entries[1])]);
    map
}

/// `ts` with each picture of several packets cut into as many PES packets.
fn cut(ts: &[u8]) -> Vec<u8> {
    let mut all = Vec::new();
    for packet in ts.as_chunks::<188>().0 {
        if packet[1..3] == [1, 0] {
            // the head alone, after bytes that only take room
            let mut head = [0xff; 188];
            head[..6].copy_from_slice(&[0x47, 0x41, 0, 0x30, 169, 0]);
            head[174..].copy_from_slice(&[0, 0, 1, 0xe0, 0, 0, 0x80, 0x80, 5, 0x21, 0, 1, 0, 1]);
            all.extend(head);
        }
        all.extend(packet);
    }
    all
}

/// The packets of `ts` that hold its table of streams.
fn tables(ts: &mut [u8]) -> impl Iterator<Item = &mut [u8; 188]> {
    let packets = ts.as_chunks_mut::<188>().0.iter_mut();
    packets.filter(|p| p[1] & 0x1f == 0x10 && p[2] == 0)
}

/// `ts` with a kind of stream of its table of streams told as another.
fn told_as(ts: &[u8], kind: u8, other: u8) -> Vec<u8> {
    let mut ts = ts.to_vec();
    for packet in tables(&mut ts) {
        let at = packet.windows(2).position(|two| two == [kind, 0xe1]);
        packet[at.unwrap()] = other;
        let end = 5 + usize::from(packet[7]) + 3 - 4;
        let mut crc = u32::MAX;
        for bit in (5 * 8..end * 8).map(|at| u32::from(packet[at / 8] >> (7 - at % 8) & 1)) {
            crc = crc << 1 ^ if crc >> 31 == bit { 0 } else { 0x04c1_1db7 };
        }
        packet[end..end + 4].copy_from_slice(&crc.to_be_bytes());
    }
    ts
}

/// Reads a channel until its end, or a failure.
fn watch(stream: &mut LexisStream) -> (Vec<u8>, io::Result<usize>) {
    let mut file = Vec::new();
    let mut block = vec![0; 64 << 10];
    loop {
        match stream.read_some(file.len() as u64, &mut block) {
            Ok(count @ 1..) => file.extend_from_slice(&block[..count]),
            end => return (file, end),
        }
    }
}

fn play(url: &str) -> Vec<u8> {
    let (file, end) = watch(&mut open(url).unwrap_or_else(|e| panic!("{e}")));
    end.unwrap();
    file
}

/// How the tracks of a file are coded, and their samples.
fn tracks(file: &[u8]) -> (Vec<mp4::Entry>, [Vec<Sample>; 2]) {
    let (mut entries, mut samples) = (Vec::new(), [Vec::new(), Vec::new()]);
    let mut segments = mp4::Segments::default();
    let mut units = Vec::new();
    segments.start(file, [true; 2], &mut units).unwrap();
    segments.read(file, true, &mut units).unwrap();
    for unit in units {
        match unit {
            Unit::Entry(_, entry) => entries.push(entry),
            Unit::Sample(kind, sample) => samples[kind].push(sample),
            Unit::Unread(why) => panic!("{why}"),
        }
    }
    (entries, samples)
}

/// Checks that a file has the pictures of some clips and the sound of others, all but a few at the
/// ends of a stretch, without a hole, each picture in its time and as together as in the clips.
fn assert_plays(file: &[u8], clips: [&[usize]; 2]) {
    assert_plays_until(file, clips, None);
}

/// The same, where only the start of the clip `torn` is there, whatever its length.
fn assert_plays_until(file: &[u8], clips: [&[usize]; 2], torn: Option<usize>) {
    let (_, got) = tracks(file);
    let mut shifts = [HashMap::new(), HashMap::new()];
    for kind in [PICTURE, SOUND] {
        let (mut got, mut left) = (got[kind].iter().peekable(), 0);
        let mut last = None;
        for &n in clips[kind] {
            let mut ended = false;
            for sample in &tracks(&[INIT, MP4[n]].concat()).1[kind] {
                let Some(next) = got.next_if(|next| next.data.starts_with(&sample.data)) else {
                    left += usize::from(torn != Some(n));
                    ended = torn == Some(n) && shifts[kind].contains_key(&n);
                    continue;
                };
                assert!(!ended, "clip {n} has a hole");
                assert!(next.shown >= next.decode);
                shifts[kind].insert(n, next.shown - sample.shown);
                let step = last.map_or(LASTS[kind], |last: i64| next.decode - last);
                last = Some(next.decode);
                let hole = step - LASTS[kind];
                assert!(
                    (-LASTS[kind] / 4..=LASTS[PICTURE] + LASTS[SOUND]).contains(&hole)
                        || clips[0] != clips[1]
                        || torn.is_some_and(|torn| n == torn + 1) && hole.abs() < TICKS,
                    "a hole of {hole} in {n}"
                );
            }
        }
        assert_eq!(got.count(), 0, "samples that are not the clips'");
        assert!(
            left < [3, 12][kind],
            "{left} samples of {kind} are not there"
        );
    }
    let mut shown: Vec<i64> = got[PICTURE].iter().map(|picture| picture.shown).collect();
    shown.sort_unstable();
    let steps = shown.windows(2).map(|two| two[1] - two[0]);
    assert!(steps.min().unwrap() >= LASTS[PICTURE] - 2);
    for (n, sound) in &shifts[SOUND] {
        let apart = shifts[PICTURE].get(n).unwrap_or(sound) - sound;
        assert!(apart.abs() <= 2, "clip {n} has its sound {apart} apart");
    }
}

/// The paths asked for, in order.
fn asked(server: &FakeServer) -> Vec<String> {
    let path = |url: &str| url.split('?').next().unwrap().to_string();
    server.requests().iter().map(|req| path(&req.url)).collect()
}

#[test]
fn a_channel_starts_near_its_end_and_goes_on_as_its_playlist_does() {
    let times = Arc::new(Mutex::new(Vec::new()));
    let told = times.clone();
    let server = server(move |path, _, n| match path {
        "/live" => {
            told.lock().push(Instant::now());
            match n {
                0 | 1 => playlist(70, "0.ts 1.ts 2.ts 3.ts"),
                _ => playlist(72, "2.ts 3.ts 4.ts 5.ts other.ts"),
            }
        }
        _ => clip(path),
    });
    let mut stream = open(&format!("{}/live", server.base_url)).unwrap();
    assert_eq!(stream.size().unwrap(), 1 << 62);
    assert_eq!(asked(&server), ["/live", "/1.ts"]);
    let (file, end) = watch(&mut stream);
    end.unwrap();
    assert_plays(&file, [&[1, 2, 3, 4, 5]; 2]);
    assert_eq!(tracks(&file).1[PICTURE][0].decode, 0);
    let times = times.lock();
    let waits: Vec<Duration> = times.windows(2).map(|two| two[1] - two[0]).collect();
    assert_eq!(waits.len(), 2);
    // a target duration, then half of one as nothing was new
    assert!(waits[0] >= Duration::from_millis(990), "{waits:?}");
    assert!(waits[1] >= Duration::from_millis(490), "{waits:?}");
}

#[test]
fn a_master_playlist_gives_the_largest_picture_that_is_read_wherever_it_is() {
    let elsewhere = server(|path, _, _| clip(path));
    let there = elsewhere.base_url.clone();
    let server = server(move |path, query, _| {
        match (path, query) {
        ("/channel", "key=1") => moved("/tv/eu/master?session=1"),
        ("/tv/eu/master", "session=1") => body(
            "#EXTM3U\r\n\
             #EXT-X-STREAM-INF:BANDWIDTH=900,CODECS=\"avc1.4d401f,mp4a.40.2\",RESOLUTION=1280x720\r\n\
             small\r\n\
             #EXT-X-STREAM-INF:BANDWIDTH=2000,RESOLUTION=1920x1080,CODECS=\"hvc1.1.6.L93,mp4a.40.2\"\r\n\
             hevc\r\n\
             #EXT-X-STREAM-INF:BANDWIDTH=2100,RESOLUTION=1920x1080,CODECS=\"avc1.4d4028,ac-3\"\r\n\
             dolby\r\n\
             #EXT-X-STREAM-INF:BANDWIDTH=1800,RESOLUTION=1920x1080,CODECS=\"avc1.4d4028,mp4a.40.5\"\r\n\
             ../list/live?session=1\r\n\
             #EXT-X-STREAM-INF:BANDWIDTH=9000,RESOLUTION=3840x2160,CODECS=\"avc1.640033,mp4a.40.2\"\r\n\
             huge\r\n",
        ),
        ("/tv/list/live", "session=1") => playlist(
            9,
            &format!(
                "seg/3?a=b/c.d 4?a=http://x {there}/5.ts //{}/other",
                there.trim_start_matches("http://")
            ),
        ),
        ("/tv/list/seg/3", _) => panic!("too far from the end"),
        ("/tv/list/4", "a=http://x") => clip(path),
        _ => Reply::status(404),
    }
    });
    let file = play(&format!("{}/channel?key=1", server.base_url));
    assert_plays(&file, [&[4, 5]; 2]);
}

#[test]
fn sound_apart_from_the_picture_is_played_with_it() {
    for (kind, map) in [("ts", ""), ("m4s", "#EXT-X-MAP:URI=\"init.mp4\"")] {
        let server = server(move |path, _, _| match path {
            "/master" => body(
                "#EXTM3U\n\
                 #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"b\",NAME=\"x\",URI=\"none\"\n\
                 #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x, y\",URI=\"none\"\n\
                 #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"z\",DEFAULT=YES,URI=\"sound/live\"\n\
                 #EXT-X-STREAM-INF:BANDWIDTH=9,AUDIO=\"a\"\npicture/live\n",
            ),
            "/picture/live" | "/sound/live" => {
                let clips = [1, 2, 3, 4].map(|n| format!("{n}.{kind}")).join(" ");
                playlist(3, &format!("{map} {clips} other.ts"))
            }
            _ => clip(path),
        });
        let file = play(&format!("{}/master", server.base_url));
        assert_plays(&file, [&[3, 4]; 2]);
        assert!(asked(&server).contains(&format!("/sound/4.{kind}")));
    }
}

#[test]
fn segments_of_mp4_give_the_file_those_of_mpeg_ts_do() {
    let server = server(|path, _, _| match path {
        "/live" => playlist(0, "#EXT-X-MAP:URI=\"init.mp4\" 4.m4s 5.m4s other.ts"),
        _ => clip(path),
    });
    let file = play(&format!("{}/live", server.base_url));
    assert_plays(&file, [&[4, 5]; 2]);
}

#[test]
fn he_aac_is_told_by_the_frequency_it_is_heard_at() {
    let server = server(|path, _, _| match path {
        "/live" => playlist(0, "other.ts 0.ts"),
        _ => clip(path),
    });
    let (entries, [pictures, sounds]) = tracks(&play(&format!("{}/live", server.base_url)));
    let entry = format!("{:?}", entries[SOUND]);
    // 48 kHz, then AAC-LC at 24 kHz in two channels with its extension at 48 kHz
    assert!(entry.contains("187, 128, 0, 0"), "{entry}");
    assert!(entry.contains("5, 5, 19, 16, 86, 229, 152"), "{entry}");
    assert!(pictures.len() >= 8);
    assert!(sounds
        .windows(2)
        .all(|two| two[1].decode - two[0].decode == 3840));
}

/// Two servers of the same channel, their numbers far apart and their dates the same, that one
/// address leads to in turn.
#[test]
fn a_playlist_that_goes_back_and_forth_between_two_servers_is_followed_on_one() {
    let dated = |server: &str, zone: &str, hour: usize, clips: std::ops::RangeInclusive<usize>| {
        let first = clips.clone().next().unwrap();
        let clips: String = clips.map(|n| format!(" {server}/{n}.ts")).collect();
        format!("#EXT-X-PROGRAM-DATE-TIME:2026-03-01T{hour:02}:00:0{first}.040{zone}{clips}")
    };
    let server = server(move |path, _, n| match (path, n) {
        ("/live", 0) => playlist(179_000_000, &dated("a", "Z", 0, 0..=2)),
        ("/live", 1) => playlist(41, &dated("b", "+0100", 1, 0..=3)),
        ("/live", 2) => playlist(179_000_001, &dated("a", "Z", 0, 1..=4)),
        ("/live", 3) => playlist(43, &dated("b", "+0100", 1, 2..=5)),
        ("/live", _) => playlist(179_000_003, &(dated("a", "Z", 0, 3..=5) + " a/other.ts")),
        _ => clip(path),
    });
    let file = play(&format!("{}/live", server.base_url));
    assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
    assert!(!asked(&server).iter().any(|path| path.starts_with("/b/")));
}

/// Serves three segments, then for good what `after` answers, whose clock is another.
fn replaced(after: fn() -> Reply) -> Vec<u8> {
    let server = server(move |path, _, n| match path {
        "/live" if n == 0 => playlist(
            179_000_000,
            "#EXT-X-PROGRAM-DATE-TIME:2025-12-31T23:59:58Z a/0.ts a/1.ts a/2.ts",
        ),
        "/live" => after(),
        _ if path.starts_with("/b/") => {
            let mut clip = clip(path);
            clip.body = later(&clip.body, 6 << 30);
            clip
        }
        _ => clip(path),
    });
    play(&format!("{}/live", server.base_url))
}

#[test]
fn a_server_that_replaces_another_goes_on_at_the_same_date() {
    let file = replaced(|| {
        playlist(
            40,
            "b/0.ts b/1.ts #EXT-X-PROGRAM-DATE-TIME:2026-01-01T01:00:00.1+01:00 b/2.ts b/3.ts b/4.ts \
             b/5.ts b/other.ts",
        )
    });
    assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
}

#[test]
fn a_server_that_starts_again_is_entered_near_its_end() {
    let file = replaced(|| playlist(0, "b/3.ts b/4.ts b/5.ts b/other.ts"));
    assert_plays(&file, [&[0, 1, 2, 4, 5]; 2]);
}

#[test]
fn segments_that_fell_out_of_the_playlist_are_left() {
    let file = replaced(|| playlist(179_000_005, "a/5.ts a/other.ts"));
    assert_plays(&file, [&[0, 1, 2, 5]; 2]);
}

#[test]
fn a_segment_under_another_query_or_in_a_new_session_is_the_same() {
    let server = server(|path, query, n| match (path, n) {
        ("/channel", 0) => moved("/one/live"),
        ("/channel", _) => moved("/two/live"),
        ("/one/live", 0) => playlist(5, "/0.ts?s=1 /1.ts?s=1 /2.ts?s=1"),
        ("/one/live", 1) => playlist(5, "/0.ts?s=2 /1.ts?s=2 /2.ts?s=2 /3.ts?s=2"),
        ("/one/live", _) => Reply::status(403),
        ("/two/live", _) => playlist(0, "/2.ts?s=3 /3.ts?s=3 /4.ts?s=3 /5.ts?s=3 /other.ts?s=3"),
        _ if query.is_empty() => Reply::status(403),
        _ => clip(path),
    });
    let file = play(&format!("{}/channel", server.base_url));
    assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
    let segments = asked(&server)
        .into_iter()
        .filter(|path| path.ends_with(".ts"));
    assert_eq!(segments.count(), 7);
}

/// Serves the six segments, the last three later, `answer` in place of what it answers.
fn channel(answer: impl Fn(&str, usize) -> Option<Reply> + Send + Sync + 'static) -> Vec<u8> {
    let server = server(move |path, _, n| {
        answer(path, n).unwrap_or_else(|| match (path, n) {
            ("/live", 0) => playlist(0, "0.ts 1.ts 2.ts"),
            ("/live", _) => playlist(0, "0.ts 1.ts 2.ts 3.ts 4.ts 5.ts other.ts"),
            _ => clip(path),
        })
    });
    play(&format!("{}/live", server.base_url))
}

/// Serves the six segments, each as `change` makes it.
fn changed(change: impl Fn(usize) -> Vec<u8> + Send + Sync + 'static) -> Vec<u8> {
    channel(move |path, _| Some(body(change(path[1..2].parse().ok()?))))
}

/// All clips but one.
fn but(left: usize) -> Vec<usize> {
    (0..6).filter(|&n| n != left).collect()
}

#[test]
fn a_clock_that_wraps_or_jumps_does_not_show() {
    let by: [fn(usize) -> i64; 4] = [
        // the second picture of segment 4 is the first after the wrap
        |_| (1 << 33) - 504_000 - 9000,
        |n| [0, 0, 0, 1 << 20, 5 << 30, -400_000][n],
        // three tenths of a second back
        |n| if n < 3 { 0 } else { -27_000 },
        // and a tenth forward
        |n| if n < 3 { 0 } else { 10_000 },
    ];
    std::thread::scope(|scope| {
        for by in by {
            scope.spawn(move || {
                for room in [0, 20] {
                    assert_plays(
                        &changed(move |n| spread(&later(TS[n], by(n)), room)),
                        [&[0, 1, 2, 3, 4, 5]; 2],
                    );
                }
                for tag in ["", "#EXT-X-MAP:URI=\"map\" "] {
                    let server = server(move |path, _, n| match path {
                        "/master" => body(APART),
                        "/picture/live" | "/sound/live" if n == 0 => {
                            playlist(0, &format!("{tag}0.ts 1.ts 2.ts"))
                        }
                        "/picture/live" | "/sound/live" => {
                            playlist(0, &format!("{tag}0.ts 1.ts 2.ts 3.ts 4.ts 5.ts other.ts"))
                        }
                        "/picture/map" | "/sound/map" => body(map()),
                        _ => match path
                            .rsplit('/')
                            .next()
                            .and_then(|name| name[..1].parse().ok())
                        {
                            Some(n) if tag.is_empty() => body(spread(&later(TS[n], by(n)), 20)),
                            Some(n) => body(fragment(&MP4[n..=n], by(n))),
                            None => clip(path),
                        },
                    });
                    let file = play(&format!("{}/master", server.base_url));
                    // the picture ends the file before the last of its sound
                    assert_plays_until(&file, [&[0, 1, 2, 3, 4, 5]; 2], Some(5));
                }
            });
        }
    });
}

/// Its second segment starts with the end of the first, or all of it: the picture does not run ahead.
#[test]
fn sound_that_goes_back_alone_goes_on_beside_the_picture() {
    for from in [22 * 188, 0] {
        let server = server(move |path, _, _| match path {
            "/master" => body(APART),
            "/picture/live" | "/sound/live" => playlist(0, "0.ts rest other.ts"),
            "/picture/rest" => body(spread(&TS[1..].concat(), 20)),
            "/sound/rest" => {
                // after its tables
                let again = [&TS[0][..3 * 188], &TS[0][from..]].concat();
                body(spread(&[again, TS[1..].concat()].concat(), 20))
            }
            _ => clip(path),
        });
        let mut stream = open(&format!("{}/master", server.base_url)).unwrap();
        let mut file = Vec::new();
        let mut block = vec![0; 64 << 10];
        while let count @ 1.. = stream.read_some(file.len() as u64, &mut block).unwrap() {
            file.extend_from_slice(&block[..count]);
            let ends = tracks(&file).1.map(|track| track.last().unwrap().decode);
            let ahead = ends[PICTURE] - ends[SOUND];
            assert!(ahead < 5 * TICKS / 4, "{ahead} ahead");
        }
        assert_plays_until(&file, [&[0, 1, 2, 3, 4, 5]; 2], Some(5));
    }
}

/// Its fourth segment starts with the three before it, and a playlist only ever has one new segment: the
/// sound is waited for in case the picture goes back too, then goes on beside it.
#[test]
fn sound_that_goes_back_a_lot_alone_comes_back() {
    let film = 6 * 10 * LASTS[PICTURE];
    let segment = move |n: usize| later(TS[n % 6], (n / 6) as i64 * film);
    let server = server(move |path, _, n| match path {
        "/master" => body(APART),
        "/picture/live" | "/sound/live" => {
            let names: Vec<String> = (0..16.min(3 + n)).map(|n| format!("{n}.ts")).collect();
            let end = if n < 14 { "" } else { "other.ts" };
            playlist(0, &format!("{} {end}", names.join(" ")))
        }
        "/sound/3.ts" => body(TS[..4].concat()),
        _ => {
            let name = path
                .rsplit('/')
                .next()
                .and_then(|name| name.strip_suffix(".ts"));
            match name.and_then(|name| name.parse().ok()) {
                Some(n) => body(segment(n)),
                None => clip(path),
            }
        }
    });
    let file = play(&format!("{}/master", server.base_url));
    let [picture, sound] = tracks(&file).1;
    assert_eq!(picture.len(), 16 * 10);
    let ends = [&picture, &sound].map(|track| track.last().unwrap().decode);
    assert!((ends[PICTURE] - ends[SOUND]).abs() < TICKS, "{ends:?}");
    let steps = sound.windows(2).map(|two| two[1].decode - two[0].decode);
    assert!(steps.max().unwrap() < TICKS / 2, "sound is missing");
}

/// The clock goes back at segment 3, once the sound of segment 2 is missing or ends early, and a
/// playlist only ever has one new segment: the sound waits for the picture to go back too.
#[test]
fn a_clock_that_goes_back_after_a_hole_in_the_sound_stops_nothing() {
    std::thread::scope(|scope| {
        for early in [false, true] {
            scope.spawn(move || {
                let server = server(move |path, _, n| match path {
                    "/master" => body(APART),
                    "/picture/live" | "/sound/live" => {
                        let clips = ["0.ts", "1.ts", "2.ts", "3.ts", "4.ts", "other.ts"];
                        playlist(0, &clips[..clips.len().min(3 + n)].join(" "))
                    }
                    // two thirds of the first of its three packets of sound
                    "/sound/2.ts" if early => body(&TS[2][..14 * 188]),
                    "/sound/2.ts" => Reply::status(404),
                    _ if path.ends_with("/3.ts") => body(later(TS[3], -400_000)),
                    _ if path.ends_with("/4.ts") => body(later(TS[4], -400_000)),
                    _ => clip(path),
                });
                let file = play(&format!("{}/master", server.base_url));
                let sound: &[usize] = if early {
                    &[0, 1, 2, 3, 4]
                } else {
                    &[0, 1, 3, 4]
                };
                let torn = early.then_some(2);
                assert_plays_until(&file, [&[0, 1, 2, 3, 4], sound], torn);
            });
        }
    });
}

#[test]
fn a_picture_cut_into_several_packets_is_whole() {
    assert!(cut(TS[0]).len() > TS[0].len());
    assert_plays(&changed(|n| cut(TS[n])), [&[0, 1, 2, 3, 4, 5]; 2]);
}

/// A packet with no time goes on with the picture, whatever it starts with.
#[test]
fn a_packet_without_a_time_goes_on_with_the_picture() {
    // a key picture is cut before its picture parameter set
    let split = |ts: &[u8]| {
        let mut all = Vec::new();
        for packet in ts.as_chunks::<188>().0 {
            let set = (packet.windows(4)).position(|at| at[..3] == [0, 0, 1] && at[3] & 0x1f == 8);
            let Some(at) = set.filter(|_| packet[1] & 0x1f == 1 && packet[2] == 0) else {
                all.extend(packet);
                continue;
            };
            let from = 4 + if packet[3] & 0x20 != 0 {
                1 + usize::from(packet[4])
            } else {
                0
            };
            for (start, bytes) in [
                (packet[1], packet[from..at].to_vec()),
                (
                    0x41,
                    [&[0, 0, 1, 0xe0, 0, 0, 0x80, 0, 0][..], &packet[at..]].concat(),
                ),
            ] {
                let room = 184 - bytes.len();
                all.extend([0x47, start, 0, 0x30, room as u8 - 1]);
                all.extend(
                    std::iter::once(0)
                        .chain(std::iter::repeat(0xff))
                        .take(room - 1),
                );
                all.extend(bytes);
            }
        }
        all
    };
    assert!(split(TS[0]).len() > TS[0].len());
    assert_plays(&changed(move |n| split(TS[n])), [&[0, 1, 2, 3, 4, 5]; 2]);
}

/// One segment that is not whole, at the start of a channel and later: only what comes after its damage
/// is not played. The others are so long that their pictures come well before their sound.
#[test]
fn a_segment_that_is_not_whole_is_left() {
    let damages: [(&str, fn(&[u8]) -> Option<Vec<u8>>); 8] = [
        ("missing", |_| None),
        ("empty", |_| Some(Vec::new())),
        ("a page", |_| {
            Some(b"<!DOCTYPE html><html></html>".repeat(99))
        }),
        ("noise", |ts| {
            Some(ts.iter().map(|byte| byte ^ 0x5a).collect())
        }),
        ("without its start", |ts| Some(ts[1000..].to_vec())),
        ("cut", |ts| Some(ts[..ts.len() / 2 + 33].to_vec())),
        ("with a scrambled packet", |ts| {
            let mut ts = ts.to_vec();
            let mut packets = ts.as_chunks_mut::<188>().0.iter_mut();
            packets.rfind(|p| p[1..3] == [1, 0]).unwrap()[3] |= 0xc0;
            Some(ts)
        }),
        ("with a damaged table", |ts| {
            let mut ts = ts.to_vec();
            for packet in tables(&mut ts) {
                let at = packet.windows(2).position(|two| two == [0x1b, 0xe1]);
                packet[at.unwrap()] = 0x24;
            }
            Some(ts)
        }),
    ];
    std::thread::scope(|scope| {
        for (name, damage) in damages {
            for at in [0, 1, 2, 3, 4] {
                scope.spawn(move || {
                    println!("{name}, segment {at}");
                    let file = channel(move |path, _| {
                        let n: usize = path[1..2].parse().ok()?;
                        let (pictures, rest) = TS[n].split_at(10 * 188);
                        let ts = if n == at {
                            damage(TS[n])
                        } else {
                            Some([pictures, &NOTHING.repeat(400)[..], rest].concat())
                        };
                        Some(ts.map_or_else(|| Reply::status(404), body))
                    });
                    match name {
                        "cut" | "with a scrambled packet" => {
                            assert_plays_until(&file, [&[0, 1, 2, 3, 4, 5]; 2], Some(at));
                        }
                        _ => assert_plays(&file, [&but(at); 2]),
                    }
                });
            }
        }
    });
}

#[test]
fn a_segment_that_comes_the_third_time_is_played() {
    let file = channel(|path, n| match (path, n) {
        ("/3.ts", 0) => Some(Reply::status(502)),
        ("/3.ts", 1) => Some(body("busy")),
        _ => None,
    });
    assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
}

/// A server of clips on connections that stay, where `answer` is given that of segment 4 to answer on
/// and how many times it was asked for, and tells whether it stays.
fn failing(answer: fn(&mut TcpStream, usize) -> bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut times = 0;
        for mut socket in listener.incoming().flatten() {
            let mut request = [0; 2048];
            while socket.read(&mut request).is_ok_and(|count| count > 0) {
                let stays = if request.starts_with(b"GET /4") {
                    times += 1;
                    answer(&mut socket, times - 1)
                } else {
                    whole(&mut socket, TS[3])
                };
                if !stays {
                    break;
                }
            }
        }
    });
    address
}

/// Answers with a body as long as `clip`, and tells whether that went well.
fn whole(socket: &mut TcpStream, clip: &[u8]) -> bool {
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", TS[3].len());
    socket.write_all(&[head.as_bytes(), clip].concat()).is_ok()
}

#[test]
fn a_server_that_stops_answering_is_not_waited_for() {
    assert_eq!(TS[3].len(), TS[4].len());
    let all = [0, 1, 2, 3, 4, 5];
    let faults: [(fn(&mut TcpStream, usize) -> bool, &[usize]); 4] = [
        // says nothing on a connection used before
        (
            |socket, n| match n {
                0 => socket.read(&mut [0]).is_err(),
                _ => whole(socket, TS[4]),
            },
            &all,
        ),
        // gives a byte now and then
        (
            |socket, n| {
                if n > 0 {
                    return whole(socket, TS[4]);
                }
                whole(socket, &[]);
                while socket.write_all(&[0x47]).is_ok() {
                    std::thread::sleep(Duration::from_millis(500));
                }
                false
            },
            &all,
        ),
        // closes in the middle, sooner each time
        (
            |socket, n| {
                whole(socket, &TS[4][..4000 - 1000 * n]);
                false
            },
            &[0, 1, 2, 3, 5],
        ),
        // goes on for ever
        (
            |socket, _| {
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
                while socket.write_all(&[0; 1 << 16]).is_ok() {}
                false
            },
            &[0, 1, 2, 3, 5],
        ),
    ];
    std::thread::scope(|scope| {
        for (fault, clips) in faults {
            scope.spawn(move || {
                let there = failing(fault);
                let file = channel(move |path, n| {
                    let list = format!("0.ts 1.ts 2.ts {there}/3 {there}/4 5.ts other.ts");
                    (path == "/live" && n > 0).then(|| playlist(0, &list))
                });
                assert_plays(&file, [clips; 2]);
            });
        }
    });
}

/// A server that writes its answers as it likes, each on a connection of its own, by the path and how
/// many times it was asked for.
fn writing(answer: impl Fn(&mut TcpStream, &str, usize) + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let answer = Arc::new((answer, Mutex::new(HashMap::new())));
    std::thread::spawn(move || {
        for mut socket in listener.incoming().flatten() {
            let answer = answer.clone();
            std::thread::spawn(move || {
                let mut request = [0; 2048];
                let count = socket.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..count]).into_owned();
                let Some(path) = request.split(' ').nth(1) else {
                    return;
                };
                let times = {
                    let mut asked = answer.1.lock();
                    let times: &mut usize = asked.entry(path.to_string()).or_default();
                    *times += 1;
                    *times - 1
                };
                answer.0(&mut socket, path, times);
            });
        }
    });
    address
}

/// The head of an answer of `length` bytes on a connection that does not stay.
fn head(socket: &mut TcpStream, length: usize) {
    let head = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n");
    let _ = socket.write_all(head.as_bytes());
}

fn send(socket: &mut TcpStream, bytes: &[u8]) {
    head(socket, bytes.len());
    let _ = socket.write_all(bytes);
}

/// Six seconds in a segment, of which no more comes until the first pictures were given.
#[test]
fn the_first_picture_waits_for_its_own_bytes_alone() {
    let segment: Vec<u8> = TS.iter().flat_map(|ts| spread(ts, 20)).collect();
    // up to the third picture, which ends the second, and to the end of the first sound
    let needed: usize = 21 * 25 * 188;
    let sent = needed.next_multiple_of(16 << 10);
    println!("{sent} bytes of {}", segment.len());
    assert!(sent < segment.len() / 6);
    let (go, gone) = mpsc::channel::<()>();
    let gone = Mutex::new(gone);
    let address = writing(move |socket, path, _| match path {
        "/live" => send(socket, &playlist(0, "all other.ts").body),
        "/all" => {
            head(socket, segment.len());
            let _ = socket.write_all(&segment[..sent]);
            let _ = gone.lock().recv();
            let _ = socket.write_all(&segment[sent..]);
        }
        _ => send(socket, OTHER),
    });
    let mut stream = open(&format!("{address}/live")).unwrap_or_else(|e| panic!("{e}"));
    let mut start = vec![0; 64 << 10];
    let count = stream.read_some(0, &mut start).unwrap();
    let (_, [pictures, sounds]) = tracks(&start[..count]);
    assert!(pictures[0].key && pictures.len() > 1 && !sounds.is_empty());
    go.send(()).unwrap();
    let (file, end) = watch(&mut stream);
    end.unwrap();
    assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
}

/// The picture's segment does not end before the sound's is asked for.
#[test]
fn sound_apart_comes_beside_the_picture() {
    let (go, gone) = mpsc::channel::<()>();
    let gone = Mutex::new(gone);
    let address = writing(move |socket, path, _| match path {
        "/master" => send(socket, APART.as_bytes()),
        "/picture/live" | "/sound/live" => send(socket, &playlist(0, "0.ts other.ts").body),
        "/picture/0.ts" => {
            let segment = spread(TS[0], 20);
            head(socket, segment.len());
            let _ = socket.write_all(&segment[..1 << 10]);
            let _ = gone.lock().recv();
            let _ = socket.write_all(&segment[1 << 10..]);
        }
        "/sound/0.ts" => {
            go.send(()).unwrap();
            send(socket, TS[0]);
        }
        _ => send(socket, OTHER),
    });
    let file = play(&format!("{address}/master"));
    assert_plays(&file, [&[0]; 2]);
}

/// A segment cut after some of it was given goes on where it was, over the same bytes alone.
#[test]
fn a_segment_cut_midway_is_given_once() {
    let ts: Vec<u8> = TS[1..].iter().flat_map(|ts| spread(ts, 20)).collect();
    let all = tracks(&[INIT, &MP4.concat()].concat()).1;
    for (tag, first, rest) in [
        ("", TS[0].to_vec(), ts),
        (
            "#EXT-X-MAP:URI=\"map\"",
            fragment(&MP4[..1], 0),
            fragment(&MP4[1..], 0),
        ),
    ] {
        for changes in [false, true] {
            let times = Arc::new(AtomicUsize::new(0));
            let (asked, first, rest) = (times.clone(), first.clone(), rest.clone());
            let address = writing(move |socket, path, n| match path {
                "/live" => {
                    let list = format!("{tag} first rest other.ts");
                    send(socket, &playlist(0, &list).body);
                }
                "/map" => send(socket, &map()),
                "/first" => send(socket, &first),
                "/rest" => {
                    asked.fetch_add(1, Ordering::Relaxed);
                    let mut rest = rest.clone();
                    if changes && n > 0 {
                        // in what was given
                        let at = rest.len() / 4;
                        rest[at] ^= 1;
                    }
                    head(socket, rest.len());
                    let sent = [rest.len() * 9 / 10, rest.len()][n.min(1)];
                    let _ = socket.write_all(&rest[..sent]);
                }
                _ => send(socket, OTHER),
            });
            let file = play(&format!("{address}/live"));
            if !changes {
                assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
                assert_eq!(times.load(Ordering::Relaxed), 2);
                continue;
            }
            assert_eq!(times.load(Ordering::Relaxed), 3);
            // what was given before the cut, once
            let got = tracks(&file).1;
            for kind in [PICTURE, SOUND] {
                let same = |(got, sample): (&Sample, &Sample)| got.data.starts_with(&sample.data);
                let from = all[kind].iter().position(|s| same((&got[kind][0], s)));
                assert!(got[kind].iter().zip(&all[kind][from.unwrap()..]).all(same));
            }
            let count = |samples: &[Vec<Sample>; 2]| samples[0].len() + samples[1].len();
            assert!(count(&got) > count(&all) / 3 && count(&got) < count(&all) - 20);
        }
    }
}

/// A segment comes in its server's time, however late the player reads it.
#[test]
fn a_segment_comes_whole_while_the_player_reads_nothing() {
    let (tell, told) = mpsc::channel();
    let tell = Mutex::new(tell);
    let address = writing(move |socket, path, _| match path {
        "/live" => send(socket, &playlist(0, "0.ts other.ts").body),
        "/0.ts" => {
            // more than the system holds for a socket
            let segment = [TS[0], &NOTHING.repeat(100_000)].concat();
            head(socket, segment.len());
            let _ = tell.lock().send(socket.write_all(&segment).is_ok());
        }
        _ => send(socket, OTHER),
    });
    let mut stream = open(&format!("{address}/live")).unwrap();
    assert!(told.recv().unwrap());
    assert_plays(&watch(&mut stream).0, [&[0]; 2]);
}

#[test]
fn a_playlist_that_fails_or_ends_has_nothing_new_yet() {
    let answers: [fn() -> Reply; 5] = [
        || body(""),
        || body("<html>busy</html>"),
        || Reply::status(404),
        || Reply::status(503),
        || playlist(0, "0.ts 1.ts 2.ts #EXT-X-ENDLIST"),
    ];
    std::thread::scope(|scope| {
        for answer in answers {
            scope.spawn(move || {
                let file = channel(move |path, n| (path == "/live" && n == 1).then(answer));
                assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
            });
        }
    });
}

/// The path is the same for all, and the number for the first of each server.
#[test]
fn segments_told_apart_by_their_query_alone_are_all_played() {
    let server = server(|path, query, n| match (path, n) {
        ("/live", 0) => playlist(7, "s?n=0 s?n=1 s?n=2"),
        ("/live", 1) => playlist(8, "s?n=1 s?n=2 s?n=3"),
        ("/live", _) => playlist(0, "s?n=2 s?n=3 s?n=4 s?n=5 s?n=other"),
        _ => clip(query),
    });
    let file = play(&format!("{}/live", server.base_url));
    assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
}

#[test]
fn a_track_that_stops_for_a_while_is_a_hole_in_it() {
    // 6 is a stream of private data
    for (kind, stream) in [(PICTURE, 0x1b), (SOUND, 0x0f)] {
        for at in [0, 3] {
            let file = changed(move |n| match n {
                _ if n == at => told_as(TS[n], stream, 6),
                _ => TS[n].to_vec(),
            });
            let but = but(at);
            let mut clips: [&[usize]; 2] = [&[0, 1, 2, 3, 4, 5]; 2];
            clips[kind] = &but;
            if at == 0 {
                // the file starts with a picture
                clips[SOUND] = &but;
            }
            assert_plays(&file, clips);
        }
    }
}

/// The playlist of the sound fails, or stands still, until the picture of what it lacks has come.
#[test]
fn the_picture_goes_on_without_its_sound_which_joins_it_again() {
    std::thread::scope(|scope| {
        for fails in [true, false] {
            scope.spawn(move || {
                // 1 once pictures came alone, 2 once their sound did
                let stage = Arc::new(AtomicUsize::new(0));
                let reached = stage.clone();
                let server = server(move |path, _, n| {
                    match (path, n.min(1) + reached.load(Ordering::Relaxed)) {
                        ("/master", _) => body(APART),
                        ("/sound/live", 1) if fails => Reply::status(404),
                        ("/picture/live", 0) | ("/sound/live", 0 | 1) => {
                            playlist(0, "0.ts 1.ts 2.ts")
                        }
                        ("/picture/live", 1) => playlist(0, "0.ts 1.ts 2.ts 3.ts 4.ts"),
                        ("/picture/live", 3) => playlist(0, "3.ts 4.ts 5.ts other.ts"),
                        ("/picture/live" | "/sound/live", _) => playlist(0, "2.ts 3.ts 4.ts 5.ts"),
                        _ => clip(path),
                    }
                });
                let mut stream = open(&format!("{}/master", server.base_url)).unwrap();
                let mut file = Vec::new();
                let mut block = vec![0; 64 << 10];
                while let count @ 1.. = stream.read_some(file.len() as u64, &mut block).unwrap() {
                    file.extend_from_slice(&block[..count]);
                    let ends = tracks(&file)
                        .1
                        .map(|samples| samples.last().unwrap().decode);
                    if ends[SOUND] > 11 * TICKS / 2 {
                        stage.store(2, Ordering::Relaxed);
                    } else if ends[PICTURE] > 4 * TICKS {
                        let before = stage.fetch_max(1, Ordering::Relaxed);
                        assert!(before == 1 || ends[SOUND] < 7 * TICKS / 2);
                    }
                }
                assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
            });
        }
    });
}

/// Why a channel is not opened, `segment` being all it has.
fn refusal(live: impl Fn() -> Reply + Send + Sync + 'static, segment: Vec<u8>) -> String {
    let server = server(move |path, _, _| match path {
        "/live" => live(),
        _ => body(segment.clone()),
    });
    match open(&format!("{}/live", server.base_url)).err() {
        Some(SourceError::Refused(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn what_is_not_played_is_refused_by_its_name() {
    let mut scrambled = TS[0].to_vec();
    scrambled
        .as_chunks_mut::<188>()
        .0
        .iter_mut()
        .filter(|p| p[1] & 0x1f == 1)
        .for_each(|p| p[3] |= 0x80);
    for (segment, why) in [
        (told_as(TS[0], 0x1b, 0x24), "HEVC picture"),
        (told_as(TS[0], 0x1b, 0x02), "MPEG-2 picture"),
        (told_as(TS[0], 0x0f, 0x03), "MPEG sound"),
        (scrambled, "encrypted"),
        (b"<html><body>".to_vec(), "damaged"),
    ] {
        let refusal = refusal(|| playlist(0, "0.ts"), segment);
        assert!(refusal.contains(why), "{refusal}");
    }
    for (live, why) in [
        ("#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n0.ts\n", "encrypted"),
        ("#EXT-X-BYTERANGE:9@0\n0.ts\n", "parts of a file"),
        ("#EXT-X-ENDLIST\n", "nothing to play"),
        (
            "#EXT-X-STREAM-INF:CODECS=\"hvc1.1,mp4a.40.2\"\nlive\n",
            "no H.264",
        ),
        (
            "#EXT-X-STREAM-INF:BANDWIDTH=1\nlive\n",
            "only name each other",
        ),
    ] {
        let refusal = refusal(move || body(format!("#EXTM3U\n{live}")), Vec::new());
        assert!(refusal.contains(why), "{refusal}");
    }
    assert!(refusal(|| body("<html>"), Vec::new()).contains("no HLS playlist"));
    assert!(refusal(|| Reply::status(404), Vec::new()).contains("404"));
}

#[test]
fn a_server_that_is_not_there_is_no_refusal() {
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    match open(&format!("http://{closed}/live")).err() {
        Some(SourceError::Io(e)) => assert_eq!(Outlook::of(&e), Outlook::Away),
        other => panic!("{other:?}"),
    }
}

#[test]
fn only_the_last_bytes_read_are_kept() {
    let server = server(|path, _, n| match path {
        "/live" if n == 0 => playlist(0, "1.ts 2.ts 3.ts"),
        "/live" => playlist(0, "1.ts 2.ts 3.ts other.ts"),
        "/other.ts" => clip(path),
        // a quarter of an hour each
        _ => body((0..900).fold(Vec::new(), |mut all, n| {
            let at = path[1..2].parse::<i64>().unwrap() * 900 + n;
            all.extend(later(TS[2], at * TICKS));
            all
        })),
    });
    let mut stream = open(&format!("{}/live", server.base_url)).unwrap();
    let mut past = vec![0; 1000];
    assert!(stream.read_at(1 << 40, &mut past).is_err());
    let (file, end) = watch(&mut stream);
    end.unwrap();
    assert!(file.len() > 2 * KEPT, "{}", file.len());
    let behind = file.len() - KEPT;
    assert_eq!(stream.read_at(behind as u64, &mut past).unwrap(), 1000);
    assert_eq!(past, file[behind..][..1000]);
    assert!(stream.read_at(0, &mut past).is_err());
}

/// Every segment and header damaged in some way of its own: the channel is refused, or read to an
/// end, and what it gives can be read.
#[test]
fn damaged_segments_do_no_harm() {
    const CHANNELS: usize = 80;
    let damaging = |path: &str, _: &str, n: usize| {
        let (mut seed, name) = path[1..]
            .split_once('/')
            .map(|(n, name)| (n.parse::<u64>().unwrap(), name))
            .unwrap();
        let kind = ["ts", "m4s"][seed as usize % 2];
        if ["other.ts", "5.ts"].contains(&name) {
            return clip(path);
        }
        if name == "live" {
            // for a channel that starts with `other.ts`
            let end = if n == 0 { "" } else { "5.ts" };
            let map = if kind == "ts" {
                ""
            } else {
                "#EXT-X-MAP:URI=\"init.mp4\" "
            };
            return playlist(0, &format!("{map}0.{kind} 1.{kind} other.ts {end}"));
        }
        let mut clip = clip(path);
        seed = seed << 8 | u64::from(name.as_bytes()[0]);
        let mut next = |below: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % below
        };
        // most of what can go wrong is in the headers, at the start
        for _ in 0..next(6) {
            let reach = [200, clip.body.len()][next(2)];
            let at = next(reach - 8);
            match next(4) {
                0 => clip.body[at] = next(256) as u8,
                1 => clip.body[at..at + 4].fill([0, 0xff][next(2)]),
                2 => clip.body[at] ^= 1 << next(8),
                _ => drop(clip.body.drain(at..at + next(8))),
            }
        }
        if next(8) == 0 {
            clip.body.truncate(next(4000));
        }
        clip
    };
    let opened = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for first in 0..CHANNELS {
            let opened = &opened;
            scope.spawn(move || {
                let server = server(damaging);
                for seed in (first..1200).step_by(CHANNELS) {
                    if let Ok(mut stream) = open(&format!("{}/{seed}/live", server.base_url)) {
                        opened.fetch_add(1, Ordering::Relaxed);
                        tracks(&watch(&mut stream).0);
                    }
                }
            });
        }
    });
    let opened = opened.into_inner();
    assert!((200..1200).contains(&opened), "{opened}");
}

#[test]
fn damaged_playlists_do_no_harm() {
    let huge = "9".repeat(40);
    let lines = [
        format!("#EXTINF:{huge},\n#EXT-X-MEDIA-SEQUENCE:{huge}\n0.ts\n"),
        format!("#EXT-X-MEDIA-SEQUENCE:{}\n#EXTINF:nan,\n0.ts\n#EXTINF:-1,\n1.ts\n", u64::MAX),
        "#EXT-X-PROGRAM-DATE-TIME:9999-99-99T99:99:60.999+99:99\n0.ts\n".into(),
        "#EXT-X-PROGRAM-DATE-TIME:\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\n0.ts\n".into(),
        "#EXT-X-MAP:URI=\n#EXT-X-MAP\n0.ts\n".into(),
        "://\n?\n#\n//\n0.ts\n".into(),
        format!("#EXT-X-STREAM-INF:RESOLUTION=x,BANDWIDTH={huge},AUDIO=\"\n0.ts\n"),
        "#EXT-X-STREAM-INF:\n".into(),
    ];
    let server = server(move |path, _, _| match path[1..].split_once('/') {
        Some((n, "live")) => {
            let lines = &lines[n.parse::<usize>().unwrap()];
            body(format!(
                "#EXTM3U\n#EXT-X-TARGETDURATION:{huge}\n{lines}other.ts\n"
            ))
        }
        _ => clip(path),
    });
    for n in 0..8 {
        if let Ok(mut stream) = open(&format!("{}/{n}/live", server.base_url)) {
            tracks(&watch(&mut stream).0);
        }
    }
}
