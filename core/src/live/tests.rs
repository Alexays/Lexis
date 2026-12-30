//! A test pattern and a tone in six segments of a second, as MPEG-TS and as fragmented MP4, served
//! the ways a channel can be.

use super::{mp4, open, Sample, Unit, KEPT, PICTURE, SOUND, TICKS};
use crate::ffi::LexisStream;
use crate::plex::fake::{FakeServer, Reply};
use crate::source::{Outlook, SourceError};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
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

/// `ts` with a kind of stream of its table of programs told as another.
fn told_as(ts: &[u8], kind: u8, other: u8) -> Vec<u8> {
    let mut ts = ts.to_vec();
    for packet in ts
        .as_chunks_mut::<188>()
        .0
        .iter_mut()
        .filter(|p| p[1] & 0x1f == 0x10 && p[2] == 0)
    {
        let at = packet
            .windows(2)
            .position(|two| two == [kind, 0xe1])
            .unwrap();
        packet[at] = other;
    }
    ts
}

/// Reads a channel until its end, and tells the outlook of each failure on the way.
fn watch(stream: &mut LexisStream) -> (Vec<u8>, Vec<Outlook>) {
    let (mut file, mut failures) = (Vec::new(), Vec::new());
    let mut block = vec![0; 64 << 10];
    loop {
        match stream.read_some(file.len() as u64, &mut block) {
            Ok(0) => return (file, failures),
            Ok(count) => file.extend_from_slice(&block[..count]),
            Err(e) => {
                failures.push(Outlook::of(&e));
                if Outlook::of(&e) == Outlook::Definite || failures.len() == 9 {
                    return (file, failures);
                }
            }
        }
    }
}

fn play(url: &str) -> Vec<u8> {
    let (file, failures) = watch(&mut open(url).unwrap_or_else(|e| panic!("{e}")));
    assert!(failures.is_empty(), "{failures:?}");
    file
}

/// How the tracks of a file are coded, and their samples.
fn tracks(file: &[u8]) -> (Vec<mp4::Entry>, [Vec<Sample>; 2]) {
    let (mut entries, mut samples) = (Vec::new(), [Vec::new(), Vec::new()]);
    let mut segments = mp4::Segments::default();
    let mut units = Vec::new();
    segments.start(file, true, &mut units).unwrap();
    assert_eq!(segments.read(file, &mut units).unwrap(), file.len());
    for unit in units {
        match unit {
            Unit::Entry(_, entry) => entries.push(entry),
            Unit::Sample(kind, sample) => samples[kind].push(sample),
        }
    }
    (entries, samples)
}

/// Checks that a file has the pictures of some clips and the sound of others, all but a few at the
/// ends of a stretch, without a hole and as together as in the clips.
fn assert_plays(file: &[u8], clips: [&[usize]; 2]) {
    let (_, got) = tracks(file);
    let mut shifts = [HashMap::new(), HashMap::new()];
    for kind in [PICTURE, SOUND] {
        let (mut got, mut left) = (got[kind].iter().peekable(), 0);
        let mut last = None;
        for &n in clips[kind] {
            for sample in &tracks(&[INIT, MP4[n]].concat()).1[kind] {
                let Some(next) = got.next_if(|next| next.data == sample.data) else {
                    left += 1;
                    continue;
                };
                shifts[kind].insert(n, next.shown - sample.shown);
                let step = last.map_or(LASTS[kind], |last: i64| next.decode - last);
                last = Some(next.decode);
                let hole = step - LASTS[kind];
                assert!(
                    (-2..=LASTS[PICTURE] + LASTS[SOUND]).contains(&hole) || clips[0] != clips[1],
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
                _ => playlist(72, "2.ts 3.ts 4.ts 5.ts #EXT-X-ENDLIST"),
            }
        }
        _ => clip(path),
    });
    let mut stream = open(&format!("{}/live", server.base_url)).unwrap();
    assert_eq!(stream.size().unwrap(), 1 << 62);
    assert_eq!(asked(&server), ["/live", "/1.ts"]);
    let (file, failures) = watch(&mut stream);
    assert!(failures.is_empty(), "{failures:?}");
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
                "seg/2?a=b/c.d 3?a=http://x {there}/4.ts //{}/5 #EXT-X-ENDLIST",
                there.trim_start_matches("http://")
            ),
        ),
        ("/tv/list/seg/2", _) => panic!("too far from the end"),
        ("/tv/list/3", "a=http://x") => clip(path),
        _ => Reply::status(404),
    }
    });
    let file = play(&format!("{}/channel?key=1", server.base_url));
    assert_plays(&file, [&[3, 4, 5]; 2]);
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
                playlist(3, &format!("{map} {clips} #EXT-X-ENDLIST"))
            }
            _ => clip(path),
        });
        let file = play(&format!("{}/master", server.base_url));
        assert_plays(&file, [&[2, 3, 4]; 2]);
        assert!(asked(&server).contains(&format!("/sound/4.{kind}")));
    }
}

#[test]
fn segments_of_mp4_give_the_file_those_of_mpeg_ts_do() {
    let server = server(|path, _, _| match path {
        "/live" => playlist(
            0,
            "#EXT-X-MAP:URI=\"init.mp4\" 3.m4s 4.m4s 5.m4s #EXT-X-ENDLIST",
        ),
        _ => clip(path),
    });
    let file = play(&format!("{}/live", server.base_url));
    assert_plays(&file, [&[3, 4, 5]; 2]);
}

#[test]
fn he_aac_is_told_by_the_frequency_it_is_heard_at() {
    let server = server(|path, _, _| match path {
        "/live" => playlist(0, "other.ts #EXT-X-ENDLIST"),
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
        ("/live", _) => playlist(
            179_000_003,
            &(dated("a", "Z", 0, 3..=5) + " #EXT-X-ENDLIST"),
        ),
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
             b/5.ts #EXT-X-ENDLIST",
        )
    });
    assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
}

#[test]
fn a_server_that_starts_again_is_entered_near_its_end() {
    let file = replaced(|| playlist(0, "b/0.ts b/3.ts b/4.ts b/5.ts #EXT-X-ENDLIST"));
    assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
}

#[test]
fn segments_that_fell_out_of_the_playlist_are_left() {
    let file = replaced(|| playlist(179_000_005, "a/5.ts #EXT-X-ENDLIST"));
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
        ("/two/live", _) => playlist(0, "/2.ts?s=3 /3.ts?s=3 /4.ts?s=3 /5.ts?s=3 #EXT-X-ENDLIST"),
        _ if query.is_empty() => Reply::status(403),
        _ => clip(path),
    });
    let file = play(&format!("{}/channel", server.base_url));
    assert_plays(&file, [&[0, 1, 2, 3, 4, 5]; 2]);
    let segments = asked(&server)
        .into_iter()
        .filter(|path| path.ends_with(".ts"));
    assert_eq!(segments.count(), 6);
}

/// Serves the last three segments, each as `change` makes it.
fn changed(change: fn(usize) -> Reply) -> (Vec<u8>, Vec<Outlook>) {
    let server = server(move |path, _, _| match path {
        "/live" => playlist(
            0,
            "3.ts #EXT-X-DISCONTINUITY 4.ts #EXT-X-DISCONTINUITY 5.ts #EXT-X-ENDLIST",
        ),
        _ => change(path[1..2].parse().unwrap()),
    });
    let mut stream = open(&format!("{}/live", server.base_url)).unwrap();
    watch(&mut stream)
}

#[test]
fn a_clock_that_wraps_or_jumps_does_not_show() {
    // the second picture of segment 4 is the first after the wrap
    let wraps = changed(|n| body(later(TS[n], (1 << 33) - 504_000 - 9000)));
    let jumps = changed(|n| body(later(TS[n], [0, 0, 0, 1 << 20, 5 << 30, -400_000][n])));
    for (file, failures) in [wraps, jumps] {
        assert!(failures.is_empty(), "{failures:?}");
        assert_plays(&file, [&[3, 4, 5]; 2]);
    }
}

#[test]
fn a_segment_that_is_not_there_is_left() {
    let gone = changed(|n| {
        if n == 4 {
            Reply::status(404)
        } else {
            body(TS[n])
        }
    });
    assert_eq!(gone.1, []);
    assert_plays(&gone.0, [&[3, 5]; 2]);
    let broken = changed(|n| {
        if n == 4 {
            Reply::status(500)
        } else {
            body(TS[n])
        }
    });
    assert_eq!(broken.1, [Outlook::Passing; 2]);
    assert_plays(&broken.0, [&[3, 5]; 2]);
}

#[test]
fn a_track_that_stops_for_a_while_is_a_hole_in_it() {
    for (kind, stream) in [(PICTURE, 0x1b), (SOUND, 0x0f)] {
        // 6 is a stream of private data
        let changed = match stream {
            0x1b => changed(|n| {
                if n == 4 {
                    body(told_as(TS[n], 0x1b, 6))
                } else {
                    body(TS[n])
                }
            }),
            _ => changed(|n| {
                if n == 4 {
                    body(told_as(TS[n], 0x0f, 6))
                } else {
                    body(TS[n])
                }
            }),
        };
        assert_eq!(changed.1, []);
        let mut clips: [&[usize]; 2] = [&[3, 4, 5]; 2];
        clips[kind] = &[3, 5];
        assert_plays(&changed.0, clips);
    }
}

#[test]
fn a_change_of_settings_ends_the_stream_after_what_was_before() {
    let (file, failures) = changed(|n| if n == 5 { body(OTHER) } else { body(TS[n]) });
    assert_eq!(failures, []);
    assert_plays(&file, [&[3, 4]; 2]);
}

#[test]
fn a_read_goes_on_from_the_same_byte_after_a_failure() {
    // sends half of a segment and closes, then the rest
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let cuts = format!("http://{}/4.ts", listener.local_addr().unwrap());
    let cutting = std::thread::spawn(move || {
        let half = TS[4].len() / 2 + 7;
        let mut request = [0; 2048];
        let (mut socket, _) = listener.accept().unwrap();
        assert!(socket.read(&mut request).unwrap() > 0);
        let length = TS[4].len();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n"
        )
        .unwrap();
        socket.write_all(&TS[4][..half]).unwrap();
        drop(socket);
        let (mut socket, _) = listener.accept().unwrap();
        let count = socket.read(&mut request).unwrap();
        let asked = String::from_utf8_lossy(&request[..count]).to_lowercase();
        assert!(
            asked.contains(&format!("range: bytes={half}-\r\n")),
            "{asked}"
        );
        let length = length - half;
        write!(
            socket,
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {length}\r\n\r\n"
        )
        .unwrap();
        socket.write_all(&TS[4][half..]).unwrap();
    });
    let server = server(move |path, _, n| match (path, n) {
        ("/live", 0) => playlist(0, "1.ts 2.ts 3.ts"),
        ("/live", 1) => Reply::status(503),
        ("/live", _) => playlist(1, &format!("2.ts 3.ts {cuts} 5.ts #EXT-X-ENDLIST")),
        ("/5.ts", 0) => Reply::status(502),
        _ => clip(path),
    });
    let (file, failures) = watch(&mut open(&format!("{}/live", server.base_url)).unwrap());
    cutting.join().unwrap();
    // the playlist once at its own address, which is the channel's, and the segment
    assert_eq!(failures, [Outlook::Passing; 2]);
    assert_plays(&file, [&[1, 2, 3, 4, 5]; 2]);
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
        (b"<html><body>".to_vec(), "broken MP4"),
        (Vec::new(), "nothing to play"),
    ] {
        let refusal = refusal(|| playlist(0, "0.ts #EXT-X-ENDLIST"), segment);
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
    let server = server(|path, _, _| match path {
        "/live" => playlist(0, "1.ts 2.ts 3.ts #EXT-X-ENDLIST"),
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
    let (file, failures) = watch(&mut stream);
    assert_eq!(failures, []);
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
    let server = server(|path, _, _| {
        let (mut seed, name) = path[1..]
            .split_once('/')
            .map(|(n, name)| (n.parse::<u64>().unwrap(), name))
            .unwrap();
        let kind = ["ts", "m4s"][seed as usize % 2];
        if name == "live" {
            let map = if kind == "ts" {
                ""
            } else {
                "#EXT-X-MAP:URI=\"init.mp4\" "
            };
            return playlist(
                0,
                &format!("{map}0.{kind} 1.{kind} 2.{kind} #EXT-X-ENDLIST"),
            );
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
    });
    let mut opened = 0;
    for seed in 0..1200 {
        if let Ok(mut stream) = open(&format!("{}/{seed}/live", server.base_url)) {
            opened += 1;
            let (file, _) = watch(&mut stream);
            tracks(&file);
        }
    }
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
                "#EXTM3U\n#EXT-X-TARGETDURATION:{huge}\n{lines}#EXT-X-ENDLIST"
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
