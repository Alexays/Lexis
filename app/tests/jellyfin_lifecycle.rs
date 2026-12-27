use lexis_app::api::AppContext;
use lexis_app::media_bridge::MediaRegistry;
use lexis_app::server::{LoopbackServer, ServerConfig};
use lexis_app::store::FileHostStore;
use lexis_core::api::LexisCore;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Clone, Debug)]
struct RecordedReq {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
}

impl RecordedReq {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

struct MockJellyfin {
    base_url: String,
    recorded: Arc<Mutex<Vec<RecordedReq>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockJellyfin {
    fn start(movie_bytes: Vec<u8>, poster_bytes: Vec<u8>) -> Self {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("bind mock jellyfin");
        let port = server.server_addr().to_ip().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let rec_clone = Arc::clone(&recorded);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            while !stop_clone.load(Ordering::Relaxed) {
                let Ok(Some(mut req)) = server.recv_timeout(Duration::from_millis(50)) else {
                    continue;
                };
                let method = req.method().as_str().to_string();
                let url = req.url().to_string();
                let headers: Vec<(String, String)> = req
                    .headers()
                    .iter()
                    .map(|h| {
                        (
                            h.field.as_str().as_str().to_string(),
                            h.value.as_str().to_string(),
                        )
                    })
                    .collect();
                let mut body = Vec::new();
                let _ = req.as_reader().read_to_end(&mut body);
                let rec = RecordedReq {
                    method: method.clone(),
                    url: url.clone(),
                    headers,
                };
                rec_clone.lock().push(rec.clone());

                let (status, content_type, extra_headers, resp_body): (
                    u16,
                    &str,
                    Vec<(&str, String)>,
                    Vec<u8>,
                ) = if method == "POST" && url == "/Users/AuthenticateByName" {
                    let parsed: Value = serde_json::from_slice(&body).unwrap_or_default();
                    if parsed["Username"] == "viewer" && parsed["Pw"] == "correct-pass" {
                        (
                            200,
                            "application/json",
                            vec![],
                            serde_json::to_vec(&json!({
                                "AccessToken": "jf-e2e-secret-token",
                                "ServerId": "srv-e2e",
                                "ServerName": "Home Jellyfin",
                                "User": { "Id": "user-e2e" }
                            }))
                            .unwrap(),
                        )
                    } else {
                        (401, "application/json", vec![], b"{}".to_vec())
                    }
                } else if url == "/System/Info/Public" {
                    (
                        200,
                        "application/json",
                        vec![],
                        br#"{"ServerName":"Home Jellyfin","Id":"srv-e2e"}"#.to_vec(),
                    )
                } else if rec.header("X-Emby-Token") != Some("jf-e2e-secret-token") {
                    (401, "application/json", vec![], b"{}".to_vec())
                } else if url == "/Users/user-e2e/Views" {
                    (
                        200,
                        "application/json",
                        vec![],
                        serde_json::to_vec(&json!({
                            "Items": [
                                { "Id": "lib-movies", "Name": "Movies", "CollectionType": "movies" },
                                { "Id": "lib-shows", "Name": "Shows", "CollectionType": "tvshows" }
                            ]
                        }))
                        .unwrap(),
                    )
                } else if url.starts_with("/Users/user-e2e/Items") {
                    let items = if url.contains("IncludeItemTypes=Movie") {
                        json!([
                            {
                                "Id": "jf-mov-1",
                                "Name": "Nebula Express",
                                "Type": "Movie",
                                "Overview": "A synthetic freighter crosses a silent nebula.",
                                "ProductionYear": 2024,
                                "DateCreated": "2024-05-01T12:00:00Z",
                                "CommunityRating": 8.2,
                                "Genres": ["Sci-Fi", "Adventure"],
                                "ProviderIds": { "Tmdb": "901234" },
                                "People": [
                                    { "Name": "Nadia Sol", "Type": "Director" },
                                    { "Name": "Liam Reed", "Role": "Captain", "Type": "Actor" }
                                ],
                                "ImageTags": { "Primary": "p-nebula" },
                                "BackdropImageTags": ["b-nebula"],
                                "RunTimeTicks": 60_000_000_000i64,
                                "MediaSources": [{
                                    "Id": "ms-nebula",
                                    "Size": movie_bytes.len() as u64,
                                    "RunTimeTicks": 60_000_000_000i64,
                                    "MediaStreams": [
                                        {
                                            "Type": "Video",
                                            "Codec": "hevc",
                                            "Width": 3840,
                                            "Height": 2160,
                                            "VideoRange": "HDR",
                                            "VideoRangeType": "DOVI"
                                        },
                                        {
                                            "Type": "Audio",
                                            "Codec": "eac3",
                                            "Channels": 6,
                                            "Language": "eng",
                                            "DisplayTitle": "English E-AC3 5.1 Atmos",
                                            "IsDefault": true
                                        },
                                        {
                                            "Type": "Subtitle",
                                            "Codec": "webvtt",
                                            "Language": "fra",
                                            "IsExternal": true
                                        }
                                    ]
                                }],
                                "UserData": {
                                    "PlaybackPositionTicks": 3_000_000_000i64,
                                    "PlayCount": 0,
                                    "Played": false
                                }
                            }
                        ])
                    } else if url.contains("IncludeItemTypes=Series") {
                        json!([
                            {
                                "Id": "jf-ser-1",
                                "Name": "Relay Nine",
                                "Type": "Series",
                                "Overview": "Outpost telemetry logs.",
                                "ProductionYear": 2023,
                                "Genres": ["Sci-Fi"]
                            }
                        ])
                    } else if url.contains("IncludeItemTypes=Episode") {
                        json!([
                            {
                                "Id": "jf-ep-1",
                                "Name": "Signal",
                                "Type": "Episode",
                                "SeriesName": "Relay Nine",
                                "SeriesId": "jf-ser-1",
                                "ParentIndexNumber": 1,
                                "IndexNumber": 1,
                                "RunTimeTicks": 25_000_000_000i64,
                                "MediaSources": [{
                                    "Id": "ms-ep-1",
                                    "Size": movie_bytes.len() as u64
                                }]
                            }
                        ])
                    } else {
                        json!([])
                    };
                    let total = items.as_array().map_or(0, Vec::len);
                    (
                        200,
                        "application/json",
                        vec![],
                        serde_json::to_vec(&json!({
                            "Items": items,
                            "TotalRecordCount": total
                        }))
                        .unwrap(),
                    )
                } else if url.starts_with("/Items/jf-mov-1/Images/Primary")
                    || url.starts_with("/Items/jf-mov-1/Images/Backdrop")
                {
                    (200, "image/jpeg", vec![], poster_bytes.clone())
                } else if url.starts_with("/Videos/jf-mov-1/stream") {
                    let range = rec.header("Range").unwrap_or("bytes=0-");
                    let (from, to) = range
                        .trim_start_matches("bytes=")
                        .split_once('-')
                        .unwrap_or(("0", ""));
                    let start: usize = from.parse().unwrap_or(0);
                    let end = to
                        .parse::<usize>()
                        .unwrap_or(movie_bytes.len() - 1)
                        .min(movie_bytes.len() - 1);
                    (
                        206,
                        "video/x-matroska",
                        vec![(
                            "Content-Range",
                            format!("bytes {start}-{end}/{}", movie_bytes.len()),
                        )],
                        movie_bytes[start..=end].to_vec(),
                    )
                } else if url.starts_with("/Users/user-e2e/PlayingItems/")
                    || url.starts_with("/Users/user-e2e/PlayedItems/")
                {
                    (200, "application/json", vec![], b"{}".to_vec())
                } else {
                    (404, "application/json", vec![], b"{}".to_vec())
                };

                let mut resp = tiny_http::Response::from_data(resp_body)
                    .with_status_code(status)
                    .with_header(
                        tiny_http::Header::from_bytes("Content-Type", content_type).unwrap(),
                    );
                for (k, v) in extra_headers {
                    resp.add_header(tiny_http::Header::from_bytes(k, v).unwrap());
                }
                let _ = req.respond(resp);
            }
        });

        Self {
            base_url,
            recorded,
            stop,
            handle: Some(handle),
        }
    }

    fn requests(&self) -> Vec<RecordedReq> {
        self.recorded.lock().clone()
    }
}

impl Drop for MockJellyfin {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[test]
fn jellyfin_end_to_end_connect_scan_library_artwork_play_and_watch_sync() {
    let movie_bytes: Vec<u8> = (0..65_536u32).map(|i| ((i * 29) % 251) as u8).collect();
    let mut poster_bytes = vec![0xff, 0xd8, 0xff, 0xe0];
    poster_bytes.extend_from_slice(&[0x55; 256]);
    let jf = MockJellyfin::start(movie_bytes.clone(), poster_bytes.clone());

    let data_dir = tempfile::tempdir().expect("temp data dir");
    let store = Arc::new(FileHostStore::open(data_dir.path()).unwrap());
    let cache = data_dir.path().join("cache");
    let core = LexisCore::new(cache.to_string_lossy().into_owned(), store.clone()).unwrap();
    let media = Arc::new(MediaRegistry::new());
    let ctx = Arc::new(AppContext {
        core,
        store,
        media,
        jitless: true,
        asked: Default::default(),
    });
    let server = LoopbackServer::start(
        ctx,
        ServerConfig {
            port: 0,
            ui_dir: None,
            dev_origin: None,
        },
    )
    .expect("start loopback server");
    let agent = ureq::AgentBuilder::new().build();

    // 1. Auth token is enforced on POST /api/sources/jellyfin
    let unauth = agent
        .post(&format!("{}/api/sources/jellyfin", server.origin))
        .send_json(json!({
            "server_url": jf.base_url,
            "username": "viewer",
            "password": "correct-pass"
        }))
        .unwrap_err();
    assert_eq!(unauth.into_response().unwrap().status(), 401);

    // 2. Wrong Jellyfin password -> 401 and error never leaks password or token
    let bad_pw = agent
        .post(&format!("{}/api/sources/jellyfin", server.origin))
        .set("X-Lexis-Token", &server.token)
        .send_json(json!({
            "server_url": jf.base_url,
            "username": "viewer",
            "password": "leaked-bad-password"
        }))
        .unwrap_err();
    let bad_resp = bad_pw.into_response().unwrap();
    assert_eq!(bad_resp.status(), 401);
    let bad_body = bad_resp.into_string().unwrap();
    assert!(!bad_body.contains("leaked-bad-password"), "{bad_body}");
    assert!(!bad_body.contains("jf-e2e-secret-token"), "{bad_body}");

    // 3. Connect Jellyfin server
    let added: Value = agent
        .post(&format!("{}/api/sources/jellyfin", server.origin))
        .set("X-Lexis-Token", &server.token)
        .send_json(json!({
            "server_url": jf.base_url,
            "username": "viewer",
            "password": "correct-pass",
            "scan": false
        }))
        .unwrap()
        .into_json()
        .unwrap();
    assert_eq!(added["id"], json!("jellyfin"));
    assert_eq!(added["sources"][0]["module"], json!("jellyfin"));
    assert_eq!(added["sources"][0]["name"], json!("Home Jellyfin"));
    assert!(!added.to_string().contains("jf-e2e-secret-token"));

    // 4. Synchronous scan
    let scan: Value = agent
        .post(&format!("{}/api/sources/scan", server.origin))
        .set("X-Lexis-Token", &server.token)
        .send_json(json!({ "full": true, "sync": true }))
        .unwrap()
        .into_json()
        .unwrap();
    assert_eq!(scan["report"]["files_seen"], json!(2));
    assert_eq!(scan["report"]["sources_failed"], json!(0));

    // 5. Verify library & detail metadata
    let library: Value = agent
        .get(&format!(
            "{}/api/library?kind=movie&offset=0&limit=20",
            server.origin
        ))
        .set("Authorization", &format!("Bearer {}", server.token))
        .call()
        .unwrap()
        .into_json()
        .unwrap();
    assert_eq!(library["total"], json!(1));
    assert_eq!(library["items"][0]["name"], json!("Nebula Express"));
    let title_id = library["items"][0]["id"].as_i64().unwrap();
    let file_id = library["items"][0]["first_file_id"].as_i64().unwrap();

    let detail: Value = agent
        .get(&format!("{}/api/detail/{title_id}", server.origin))
        .set("Authorization", &format!("Bearer {}", server.token))
        .call()
        .unwrap()
        .into_json()
        .unwrap();
    assert_eq!(detail["detail"]["tmdb_id"], json!(901234));
    assert_eq!(detail["detail"]["media"]["video_resolution"], json!("4k"));
    assert_eq!(
        detail["detail"]["media"]["dynamic_range"],
        json!("dolby_vision")
    );
    assert_eq!(detail["detail"]["media"]["atmos"], json!(true));
    assert_eq!(detail["detail"]["resume_position_secs"], json!(300.0));

    // 6. Artwork fetch through /api/artwork/poster/{id}
    let mut poster_got = Vec::new();
    let art_resp = agent
        .get(&format!(
            "{}/api/artwork/poster/{title_id}?token={}",
            server.origin, server.token
        ))
        .call()
        .unwrap();
    assert_eq!(art_resp.status(), 200);
    art_resp.into_reader().read_to_end(&mut poster_got).unwrap();
    assert_eq!(poster_got, poster_bytes);

    // 7. Play movie via POST /api/play and verify byte-range direct play!
    let play: Value = agent
        .post(&format!("{}/api/play", server.origin))
        .set("X-Lexis-Token", &server.token)
        .send_json(json!({ "item_id": title_id }))
        .unwrap()
        .into_json()
        .unwrap();
    assert_eq!(play["file_size"], json!(movie_bytes.len()));
    assert_eq!(play["resume_ms"], json!(300_000));
    assert!(!play.to_string().contains("jf-e2e-secret-token"));
    let session_id = play["session_id"].as_str().unwrap();

    let range_resp = agent
        .get(&format!(
            "{}/api/media/{session_id}?token={}",
            server.origin, server.token
        ))
        .set("Range", "bytes=1024-2047")
        .call()
        .unwrap();
    assert_eq!(range_resp.status(), 206);
    let mut chunk = Vec::new();
    range_resp.into_reader().read_to_end(&mut chunk).unwrap();
    assert_eq!(chunk, movie_bytes[1024..2048]);

    // 8. Watch-state sync writeback -> mock Jellyfin receives progress & played calls
    let _: Value = agent
        .post(&format!("{}/api/watch", server.origin))
        .set("X-Lexis-Token", &server.token)
        .send_json(json!({
            "action": "report",
            "file_id": file_id,
            "position_secs": 420.0,
            "duration_secs": 6000.0,
            "state": "paused"
        }))
        .unwrap()
        .into_json()
        .unwrap();

    let _: Value = agent
        .post(&format!("{}/api/watch", server.origin))
        .set("X-Lexis-Token", &server.token)
        .send_json(json!({
            "action": "mark_watched",
            "title_id": title_id,
            "watched": true
        }))
        .unwrap()
        .into_json()
        .unwrap();

    // Give the asynchronous writeback mailbox a brief moment to settle.
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut saw_progress = false;
    let mut saw_played = false;
    while std::time::Instant::now() < deadline && (!saw_progress || !saw_played) {
        let reqs = jf.requests();
        saw_progress = reqs.iter().any(|r| {
            r.url
                .starts_with("/Users/user-e2e/PlayingItems/jf-mov-1/Progress")
        });
        saw_played = reqs
            .iter()
            .any(|r| r.method == "POST" && r.url == "/Users/user-e2e/PlayedItems/jf-mov-1");
        if !saw_progress || !saw_played {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    assert!(
        saw_progress,
        "expected Jellyfin PlayingItems Progress writeback"
    );
    assert!(saw_played, "expected Jellyfin PlayedItems writeback");
    // the token rides in a header, never in a URL a log or a page could see
    assert!(
        jf.requests()
            .iter()
            .all(|r| !r.url.contains("jf-e2e-secret-token"))
    );

    // Stop playback cleanly
    let _: Value = agent
        .post(&format!("{}/api/stop", server.origin))
        .set("X-Lexis-Token", &server.token)
        .send_json(json!({ "session_id": session_id }))
        .unwrap()
        .into_json()
        .unwrap();
}
