use lexis_app::api::{AppContext, Asked};
use lexis_app::media_bridge::{Host, MediaRegistry, MediaSession};
use lexis_app::server::{LoopbackServer, ServerConfig};
use lexis_app::store::FileHostStore;
use lexis_core::api::library::ApiMediaKind;
use lexis_core::api::{HostStore, LexisCore};
use lexis_core::ffi::LexisStream;
use lexis_core::source::PlaybackState;
use serde_json::{Value, json};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

struct TestHarness {
    _data_dir: tempfile::TempDir,
    media_dir: tempfile::TempDir,
    core: Arc<LexisCore>,
    ctx: Arc<AppContext>,
    server: LoopbackServer,
    agent: ureq::Agent,
}

impl TestHarness {
    fn new() -> Self {
        Self::serving(|store| store)
    }

    /// A harness whose core keeps its settings in `core_store(the harness's store)`.
    fn serving(core_store: impl FnOnce(Arc<FileHostStore>) -> Arc<dyn HostStore>) -> Self {
        let data_dir = tempfile::tempdir().expect("temp data dir");
        let media_dir = tempfile::tempdir().expect("temp media dir");

        // Synthetic media fixtures (no real user data).
        fs::create_dir_all(media_dir.path().join("Movies")).unwrap();
        fs::create_dir_all(media_dir.path().join("Shows/Signal Line/Season 01")).unwrap();
        let movie_bytes: Vec<u8> = (0..16_384u32).map(|i| ((i * 31) % 251) as u8).collect();
        fs::write(
            media_dir.path().join("Movies/Orbit Drift (2024).mkv"),
            &movie_bytes,
        )
        .unwrap();
        fs::write(
            media_dir.path().join("Movies/Orbit Drift (2024).en.srt"),
            "\u{FEFF}1\r\n00:00:01,200 --> 00:00:04,800\r\nWelcome aboard.\r\nOrbit check complete.\r\n",
        )
        .unwrap();
        fs::write(
            media_dir.path().join("Movies/Orbit Drift (2024).fr.vtt"),
            "WEBVTT\n\n00:00:01.200 --> 00:00:04.800\nBienvenue à bord.\n",
        )
        .unwrap();
        fs::write(
            media_dir.path().join("Movies/Orbit Drift (2024).ja.ass"),
            "[Events]\r\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r\n\
             Dialogue: 0,0:00:02.50,0:00:05.75,Default,,0,0,0,,{\\an8}Orbit\\NReady\r\n",
        )
        .unwrap();
        fs::write(
            media_dir
                .path()
                .join("Shows/Signal Line/Season 01/Signal Line - S01E01.mp4"),
            b"synthetic-episode-one-bytes-0123456789",
        )
        .unwrap();
        fs::write(
            media_dir
                .path()
                .join("Shows/Signal Line/Season 01/Signal Line - S01E02.mp4"),
            b"synthetic-episode-two-bytes-9876543210",
        )
        .unwrap();

        let store = Arc::new(FileHostStore::open(data_dir.path()).unwrap());
        let cache = data_dir.path().join("cache");
        let core = LexisCore::new(
            cache.to_string_lossy().into_owned(),
            core_store(store.clone()),
        )
        .unwrap();
        let media = Arc::new(MediaRegistry::new());
        let ctx = Arc::new(AppContext {
            core: core.clone(),
            store,
            media,
            jitless: true,
            asked: Default::default(),
        });

        let server = LoopbackServer::start(
            ctx.clone(),
            ServerConfig {
                port: 0,
                ui_dir: None,
                dev_origin: None,
            },
        )
        .expect("start loopback server");

        let agent = ureq::AgentBuilder::new().build();
        Self {
            _data_dir: data_dir,
            media_dir,
            core,
            ctx,
            server,
            agent,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.server.origin, path)
    }

    /// Sends `request` as it is and reads the whole answer.
    fn raw(&self, request: &str) -> String {
        let mut sock = TcpStream::connect(("127.0.0.1", self.server.port)).unwrap();
        sock.write_all(request.as_bytes()).unwrap();
        let mut out = String::new();
        sock.read_to_string(&mut out).unwrap();
        out
    }

    fn get_page(&self, path: &str) -> String {
        let port = self.server.port;
        self.raw(&format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        ))
    }

    fn get_json(&self, path: &str) -> Value {
        let resp = self
            .agent
            .get(&self.url(path))
            .set("Authorization", &format!("Bearer {}", self.server.token))
            .call()
            .expect("GET request failed");
        assert_eq!(resp.status(), 200);
        resp.into_json().expect("valid JSON response")
    }

    fn post_json(&self, path: &str, body: Value) -> Value {
        let resp = self
            .agent
            .post(&self.url(path))
            .set("X-Lexis-Token", &self.server.token)
            .send_json(body)
            .expect("POST request failed");
        assert_eq!(resp.status(), 200);
        resp.into_json().expect("valid JSON response")
    }
}

#[test]
fn the_first_page_can_wait_for_a_background_scan_started_by_adding_a_source() {
    let h = TestHarness::new();
    h.core.pause_scan(true);
    h.post_json(
        "/api/sources/local",
        json!({ "root": h.media_dir.path(), "scan": true }),
    );
    let page = h.get_json("/api/library?kind=show");
    let home = h.get_json("/api/home");
    let progress = h.get_json("/api/sources")["scan_progress"].clone();
    let other = tempfile::tempdir().unwrap();
    let season = other.path().join("Shows/Solar Tide/Season 01");
    fs::create_dir_all(&season).unwrap();
    fs::write(season.join("Solar Tide - S01E01.mp4"), b"fixture").unwrap();
    h.post_json(
        "/api/sources/local",
        json!({ "root": other.path(), "scan": true }),
    );
    h.core.pause_scan(false);
    assert_eq!(progress["sources_total"], 1);
    assert_eq!(page["total"], 0);
    let mut since = page["scan_changes"].as_u64().unwrap();
    while h.core.current_scan().is_some() {
        let next = h
            .core
            .wait_changes(since, std::time::Duration::from_secs(5));
        assert!(next > since);
        since = next;
    }
    let page = h.get_json("/api/library?kind=show");
    assert_eq!(page["total"], 2);
    assert!(page["scan_changes"].is_null());
    assert_eq!(home["scan_changes"], home["changes"]);
}

#[test]
fn a_catch_up_answers_a_newer_count_than_the_home_only_when_the_library_moved() {
    let h = TestHarness::new();
    // a folder written to in the last two seconds is read again whatever it holds
    let date = |dir: &str, secs| {
        let dir = fs::File::open(h.media_dir.path().join(dir)).unwrap();
        dir.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
    };
    for dir in ["Movies", "Shows", "Shows/Signal Line/Season 01"] {
        date(dir, 1000);
    }
    h.post_json("/api/sources/local", json!({ "root": h.media_dir.path() }));
    let catch_up = || {
        let answer = h.post_json("/api/sources/catch-up", json!({}));
        answer["library"].as_u64().unwrap()
    };
    let read = |path| h.get_json(path);
    let first = catch_up();
    let home = read("/api/home")["changes"].as_u64().unwrap();
    assert!(first > 0 && home >= first, "{first} {home}");
    assert_eq!(catch_up(), first);

    fs::write(
        h.media_dir.path().join("Movies/Solar Tide (2023).mkv"),
        b"x",
    )
    .unwrap();
    date("Movies", 2000);
    let moved = catch_up();
    assert!(moved > home, "{home} -> {moved}");
    assert_eq!(read("/api/bootstrap")["library"], json!(moved));
    assert!(read("/api/home")["changes"].as_u64().unwrap() >= moved);
}

#[test]
fn a_page_that_left_a_film_open_never_holds_the_host() {
    let h = TestHarness::new();
    h.post_json("/api/sources/local", json!({ "root": h.media_dir.path() }));
    let first = h.post_json("/api/sources/catch-up", json!({}));
    let film = h.get_json("/api/library?kind=movie")["items"][0]["id"].clone();
    h.post_json("/api/play", json!({ "item_id": film }));
    // one return more than the host has threads
    for _ in 0..9 {
        let again: Value = h
            .agent
            .post(&h.url("/api/sources/catch-up"))
            .set("X-Lexis-Token", &h.server.token)
            .timeout(std::time::Duration::from_secs(10))
            .send_json(json!({}))
            .expect("a film held a return")
            .into_json()
            .unwrap();
        assert_eq!(again, first);
    }
    assert!(h.get_json("/api/home")["changes"].is_u64());
    assert!(h.core.current_scan().is_none());
}

#[test]
fn a_link_of_the_top_shelf_opens_its_title_once() {
    let h = TestHarness::new();
    let root = h.media_dir.path().to_string_lossy().into_owned();
    let values = [("root".to_string(), root)].into();
    h.core.add_source("local".into(), values).unwrap();
    h.core.scan_all(false).unwrap();
    let link = |name: &str| format!("lexis://title?kind=movie&year=2024&name={name}&play");
    *h.ctx.asked.lock() = Asked::of(&h.core, &link("Orbit%20Drift"));
    let asked = h.get_json("/api/bootstrap")["asked"].take();
    assert_eq!(asked["play"], true);
    let film = h
        .core
        .title_by_shelf_key(ApiMediaKind::Movie, "Orbit Drift".into(), 2024);
    assert_eq!(asked["title_id"], film.unwrap().unwrap().id);
    assert!(h.get_json("/api/bootstrap")["asked"].is_null());
    assert!(Asked::of(&h.core, &link("Gone%20Since")).is_none());
    assert!(Asked::of(&h.core, "lexis://title").is_none());
}

#[test]
fn unauthorized_and_foreign_origin_requests_are_rejected() {
    let h = TestHarness::new();

    // Missing token -> 401
    let err = h.agent.get(&h.url("/api/bootstrap")).call().unwrap_err();
    assert_eq!(err.into_response().unwrap().status(), 401);

    // Wrong token -> 401
    let err = h
        .agent
        .get(&h.url("/api/home"))
        .set("Authorization", "Bearer 00000000000000000000000000000000")
        .call()
        .unwrap_err();
    assert_eq!(err.into_response().unwrap().status(), 401);

    // Foreign Origin -> 403 (even with a valid token!)
    let err = h
        .agent
        .get(&h.url("/api/bootstrap"))
        .set("Authorization", &format!("Bearer {}", h.server.token))
        .set("Origin", "https://evil.example")
        .call()
        .unwrap_err();
    assert_eq!(err.into_response().unwrap().status(), 403);

    // Spoofed Host header (DNS rebinding) -> 403
    let mut sock = TcpStream::connect(("127.0.0.1", h.server.port)).unwrap();
    write!(
        sock,
        "GET /api/bootstrap HTTP/1.1\r\nHost: evil.example:{}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
        h.server.port, h.server.token
    )
    .unwrap();
    let mut raw = String::new();
    sock.read_to_string(&mut raw).unwrap();
    assert!(
        raw.starts_with("HTTP/1.1 403 "),
        "expected 403 for spoofed Host, got: {raw}"
    );

    // Query token works for image/media URLs
    let resp = h
        .agent
        .get(&h.url(&format!("/api/bootstrap?token={}", h.server.token)))
        .call()
        .unwrap();
    assert_eq!(resp.status(), 200);

    // Fallback UI page loads without token on `/`
    let html_resp = h.agent.get(&h.url("/")).call().unwrap();
    assert_eq!(html_resp.status(), 200);
    let html = html_resp.into_string().unwrap();
    assert!(html.contains("#0B0B0F") && html.contains("Lexis"));
}

/// The app's store as a bug in a handler meets it: every use panics while armed.
struct Faulty(Arc<FileHostStore>);
static FAULTY: AtomicBool = AtomicBool::new(false);

impl HostStore for Faulty {
    fn get(&self, key: String) -> Option<Vec<u8>> {
        assert!(!FAULTY.load(Ordering::SeqCst), "a handler bug");
        self.0.get(key)
    }

    fn set(&self, key: String, value: Vec<u8>) {
        assert!(!FAULTY.load(Ordering::SeqCst), "a handler bug");
        self.0.set(key, value);
    }
}

#[test]
fn a_panicking_handler_answers_500_and_leaves_the_server_serving() {
    let h = TestHarness::serving(|store| Arc::new(Faulty(store)));
    let root = h.media_dir.path().to_string_lossy().into_owned();
    FAULTY.store(true, Ordering::SeqCst);
    // more panics than the server has workers: each answers its own request only
    for _ in 0..12 {
        let failed = h
            .agent
            .post(&h.url("/api/sources/local"))
            .set("X-Lexis-Token", &h.server.token)
            .send_json(json!({ "root": root }));
        assert!(
            matches!(failed, Err(ureq::Error::Status(500, _))),
            "{failed:?}"
        );
    }
    FAULTY.store(false, Ordering::SeqCst);
    h.post_json("/api/sources/local", json!({ "root": root }));
}

#[test]
fn settings_asked_during_the_launch_ride_its_redirect() {
    let h = TestHarness::new();
    let settings = &h.server.settings;
    let token = &h.server.token;
    // asked before the launch load answers: no load of its own, which would replace the launch
    assert!(!settings.ask());
    assert!(!settings.ask());
    let launch = h.get_page(&format!("/?token={token}")).to_ascii_lowercase();
    assert!(launch.starts_with("http/1.1 303 "), "{launch}");
    assert!(launch.contains("\r\nlocation: /#settings\r\n"), "{launch}");
    // the page then has its document, and the caller moves it to #settings itself
    assert!(h.get_page("/").starts_with("HTTP/1.1 200 "));
    assert!(settings.ask());
}

#[test]
fn settings_asked_between_the_launch_and_its_document_ride_the_document() {
    let h = TestHarness::new();
    let settings = &h.server.settings;
    let launch = h
        .get_page(&format!("/?token={}", h.server.token))
        .to_ascii_lowercase();
    assert!(launch.contains("\r\nlocation: /\r\n"), "{launch}");
    assert!(!settings.ask());
    let page = h.get_page("/").to_ascii_lowercase();
    assert!(page.starts_with("http/1.1 303 ") && page.contains("\r\nlocation: /#settings\r\n"));
    assert!(h.get_page("/").starts_with("HTTP/1.1 200 "));
    assert!(settings.ask());
    // a reload asks nothing more of the session
    assert!(h.get_page("/").starts_with("HTTP/1.1 200 "));
}

#[test]
fn launch_url_trades_its_token_for_a_loopback_cookie() {
    let h = TestHarness::new();
    let raw = |request: String| h.raw(&request);
    let host = format!("127.0.0.1:{}", h.server.port);

    // the launch URL sets the cookie and sends the page on without the token
    let launch = raw(format!(
        "GET /?token={} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n",
        h.server.token
    ));
    assert!(launch.starts_with("HTTP/1.1 303 "), "{launch}");
    let lower = launch.to_ascii_lowercase();
    assert!(lower.contains("\r\nlocation: /\r\n"), "{launch}");
    let cookie = launch
        .lines()
        .find_map(|l| {
            l.strip_prefix("Set-Cookie: ")
                .or_else(|| l.strip_prefix("set-cookie: "))
        })
        .expect("a cookie is set");
    assert!(
        cookie.contains("HttpOnly")
            && cookie.contains("SameSite=Strict")
            && cookie.contains("Path=/")
    );
    let pair = cookie.split(';').next().unwrap();

    // a reload carries only the cookie, and the API answers it
    let api = raw(format!(
        "GET /api/bootstrap HTTP/1.1\r\nHost: {host}\r\nCookie: other=1; {pair}\r\nConnection: close\r\n\r\n"
    ));
    assert!(api.starts_with("HTTP/1.1 200 "), "{api}");
    let forged = raw(format!(
        "GET /api/bootstrap HTTP/1.1\r\nHost: {host}\r\nCookie: lexis=00000000000000000000000000000000\r\nConnection: close\r\n\r\n"
    ));
    assert!(forged.starts_with("HTTP/1.1 401 "), "{forged}");

    // a wrong token in the launch URL sets nothing
    let wrong = raw(format!(
        "GET /?token=0000 HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    ));
    assert!(
        !wrong.to_ascii_lowercase().contains("set-cookie"),
        "{wrong}"
    );
}

#[test]
fn full_api_lifecycle_with_local_media_scan_and_playback() {
    let h = TestHarness::new();

    // 1. Bootstrap & prefs
    let boot = h.get_json("/api/bootstrap");
    assert_eq!(boot["health"]["ok"], json!(true));
    assert_eq!(boot["capabilities"]["jitless"], json!(true));
    // the interface follows the system until a language is pinned, and can follow it again
    assert_eq!(boot["language"], json!("system"));
    let prefs = h.post_json("/api/prefs", json!({ "language": "en" }));
    assert_eq!(prefs["prefs"]["language"], json!("en"));
    let prefs = h.post_json("/api/prefs", json!({ "language": "system" }));
    assert_eq!(prefs["prefs"]["language"], json!("system"));
    let other = h
        .agent
        .post(&h.url("/api/prefs"))
        .set("X-Lexis-Token", &h.server.token)
        .send_json(json!({ "language": "de" }))
        .unwrap_err();
    assert_eq!(other.into_response().unwrap().status(), 400);

    let prefs = h.post_json(
        "/api/prefs",
        json!({ "language": "fr", "tonight_passes": 5, "skip_intro": false }),
    );
    assert_eq!(prefs["prefs"]["language"], json!("fr"));
    assert_eq!(prefs["prefs"]["skip_intro"], json!(false));
    assert_eq!(prefs["tonight_passes"], json!(5));
    let look = json!({ "subtitleSize": "large", "playbackSpeed": 1.25 });
    h.post_json("/api/prefs", json!({ "player": look }));
    h.post_json("/api/prefs", json!({ "hide_spoilers": true }));
    let relaunched = FileHostStore::open(h._data_dir.path()).unwrap();
    assert_eq!(json!(relaunched.load_prefs().player), look);
    assert_eq!(h.get_json("/api/bootstrap")["prefs"]["player"], look);
    // no pref the player does not read: a page decodes every track and has no upscaler
    for key in ["upscaling", "neural_upscaling", "audio_route"] {
        assert!(prefs["prefs"].get(key).is_none(), "{key}");
    }

    // 2. Add local folder source & scan synchronously
    let added = h.post_json(
        "/api/sources/local",
        json!({ "root": h.media_dir.path().to_string_lossy() }),
    );
    let source_id = added["id"].as_str().expect("source id").to_string();
    assert_eq!(added["sources"].as_array().unwrap().len(), 1);

    // a wait held across the scan is answered by it, not by its 25 s bound
    let since = h.get_json("/api/sources")["changes"].as_u64().unwrap();
    let (scan, (waited, held)) = std::thread::scope(|s| {
        let wait = s.spawn(|| {
            let at = std::time::Instant::now();
            (
                h.get_json(&format!("/api/changes?since={since}")),
                at.elapsed(),
            )
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        let scan = h.post_json("/api/sources/catch-up", json!({}));
        (scan, wait.join().unwrap())
    });
    assert!(scan["library"].as_u64().unwrap() > since);
    assert!(waited["changes"].as_u64().unwrap() > since);
    assert!(held < std::time::Duration::from_secs(10), "held {held:?}");
    assert!(h.get_json("/api/queue")["queue"].is_array());

    // 3. Query library (movies + shows)
    let movies = h.get_json("/api/library?kind=movie&offset=0&limit=20");
    assert_eq!(movies["total"], json!(1));
    let movie = &movies["items"][0];
    assert_eq!(movie["name"], json!("Orbit Drift"));
    assert_eq!(movie["year"], json!(2024));
    let movie_id = movie["id"].as_i64().unwrap();
    let movie_file_id = movie["first_file_id"].as_i64().unwrap();

    let shows = h.get_json("/api/library?kind=show&offset=0&limit=20");
    assert_eq!(shows["total"], json!(1));
    let show_id = shows["items"][0]["id"].as_i64().unwrap();

    // 4. Home, detail, episodes, search, ask
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    let home = h.get_json("/api/home?tz=0");
    assert!(home["until"].as_u64().unwrap() > now);
    assert!(home["rows"].is_array());
    assert!(home["queue"].is_array());

    let detail = h.get_json(&format!("/api/detail/{movie_id}"));
    assert_eq!(detail["item"]["name"], json!("Orbit Drift"));
    assert_eq!(detail["detail"]["watched"], json!(false));

    let episodes = h.get_json(&format!("/api/episodes/{show_id}"));
    assert_eq!(episodes["episodes"].as_array().unwrap().len(), 2);

    let search = h.get_json("/api/search?q=Orbit");
    assert_eq!(search["hits"].as_array().unwrap().len(), 1);
    assert_eq!(search["hits"][0]["item"]["id"], json!(movie_id));

    let ask = h.post_json("/api/ask", json!({ "query": "unseen movie" }));
    assert!(ask["filters"]["unseen"].as_bool().unwrap());
    assert!(ask["items"].is_array());

    // 5. Watch position, watchlist, verdict, stats, taste
    h.post_json(
        "/api/watch",
        json!({
            "action": "report",
            "file_id": movie_file_id,
            "position_secs": 120.0,
            "duration_secs": 3600.0,
            "state": "playing"
        }),
    );
    let detail_after_watch = h.get_json(&format!("/api/detail/{movie_id}"));
    assert_eq!(
        detail_after_watch["detail"]["resume_file_id"],
        json!(movie_file_id)
    );
    assert_eq!(
        detail_after_watch["detail"]["resume_position_secs"],
        json!(120.0)
    );

    h.post_json(
        "/api/watch",
        json!({ "action": "watchlist", "title_id": movie_id, "on": true }),
    );
    h.post_json(
        "/api/verdict",
        json!({ "title_id": movie_id, "verdict": "loved" }),
    );
    let detail_after_verdict = h.get_json(&format!("/api/detail/{movie_id}"));
    assert_eq!(detail_after_verdict["detail"]["in_watchlist"], json!(true));
    assert_eq!(detail_after_verdict["detail"]["verdict"], json!("loved"));

    // any write to the library moves the changes count a screen waits on
    let before = h.get_json("/api/sources")["changes"].as_u64().unwrap();
    h.post_json(
        "/api/verdict",
        json!({ "title_id": movie_id, "verdict": "up" }),
    );
    let after = h.get_json("/api/sources")["changes"].as_u64().unwrap();
    assert!(after > before, "{before} -> {after}");
    let waited = h.get_json(&format!("/api/changes?since={before}"));
    assert!(waited["changes"].as_u64().unwrap() >= after);

    let stats = h.get_json("/api/stats?days=30&tz=0");
    assert!(stats["launches"].is_number());

    // 6. Playback via /api/play -> byte range read -> /api/stop
    let old = h.post_json("/api/play", json!({ "item_id": movie_id }));
    let play = h.post_json("/api/play", json!({ "item_id": movie_id }));
    let play_url = play["url"].as_str().unwrap().to_string();
    let session_id = play["session_id"].as_str().unwrap().to_string();
    assert_eq!(play["title"], json!("Orbit Drift"));
    assert_eq!(play["file_size"], json!(16_384));
    assert_eq!(play["resume_ms"], json!(120_000));
    // Filesystem path must never leak in the playback response.
    let play_text = serde_json::to_string(&play).unwrap();
    assert!(!play_text.contains("Orbit Drift (2024).mkv"));
    assert!(!play_text.contains("Orbit Drift (2024).en.srt"));

    // Sidecar subtitles (.srt + .vtt + .ass) must be discovered, authenticated, and served as WebVTT.
    let subs = play["subtitles"].as_array().expect("subtitles array");
    assert_eq!(subs.len(), 3);
    let en_sub = subs
        .iter()
        .find(|s| s["lang"] == json!("en"))
        .expect("en sidecar");
    let fr_sub = subs
        .iter()
        .find(|s| s["lang"] == json!("fr"))
        .expect("fr sidecar");
    let ja_sub = subs
        .iter()
        .find(|s| s["lang"] == json!("ja"))
        .expect("ja ass sidecar");
    assert_eq!(en_sub["label"], json!("English"));
    assert_eq!(fr_sub["label"], json!("Français"));
    assert_eq!(ja_sub["label"], json!("日本語"));
    let en_url = en_sub["url"].as_str().unwrap().to_string();
    let fr_url = fr_sub["url"].as_str().unwrap().to_string();
    let ja_url = ja_sub["url"].as_str().unwrap().to_string();
    assert!(en_url.starts_with(&format!("/api/subtitles/{session_id}/")));

    // Missing token on subtitle endpoint -> 401
    let unauth_sub = h.agent.get(&h.url(&en_url)).call().unwrap_err();
    assert_eq!(unauth_sub.into_response().unwrap().status(), 401);

    // Authenticated via query token (as <track src="...?token=..."> uses) -> 200 text/vtt
    let en_resp = h
        .agent
        .get(&h.url(&format!("{en_url}?token={}", h.server.token)))
        .call()
        .unwrap();
    assert_eq!(en_resp.status(), 200);
    assert!(en_resp.content_type().contains("text/vtt"));
    let en_vtt = en_resp.into_string().unwrap();
    assert!(en_vtt.starts_with("WEBVTT\n\n"));
    assert!(
        en_vtt.contains("00:00:01.200 --> 00:00:04.800\nWelcome aboard.\nOrbit check complete.")
    );

    let fr_resp = h
        .agent
        .get(&h.url(&fr_url))
        .set("Authorization", &format!("Bearer {}", h.server.token))
        .call()
        .unwrap();
    assert_eq!(fr_resp.status(), 200);
    assert!(fr_resp.content_type().contains("text/vtt"));
    assert!(fr_resp.into_string().unwrap().contains("Bienvenue à bord."));

    let ja_resp = h
        .agent
        .get(&h.url(&ja_url))
        .set("Authorization", &format!("Bearer {}", h.server.token))
        .call()
        .unwrap();
    assert_eq!(ja_resp.status(), 200);
    assert!(ja_resp.content_type().contains("text/vtt"));
    let ja_vtt = ja_resp.into_string().unwrap();
    assert!(ja_vtt.contains("00:00:02.500 --> 00:00:05.750\nOrbit\nReady\n"));

    // Out-of-bounds subtitle index -> 404
    let oob_sub = h
        .agent
        .get(&h.url(&format!("/api/subtitles/{session_id}/99")))
        .set("Authorization", &format!("Bearer {}", h.server.token))
        .call()
        .unwrap_err();
    assert_eq!(oob_sub.into_response().unwrap().status(), 404);

    // Verify exact byte range served over the active playback session.
    let range_resp = h
        .agent
        .get(&h.url(&play_url))
        .set("Authorization", &format!("Bearer {}", h.server.token))
        .set("Range", "bytes=100-131")
        .call()
        .unwrap();
    assert_eq!(range_resp.status(), 206);
    assert_eq!(
        range_resp.header("Content-Range"),
        Some("bytes 100-131/16384")
    );
    let mut got = Vec::new();
    range_resp.into_reader().read_to_end(&mut got).unwrap();
    let expected: Vec<u8> = (100..=131u32).map(|i| ((i * 31) % 251) as u8).collect();
    assert_eq!(got, expected);

    // The stats endpoint reports the bytes served to the active session.
    let play_stats = h.get_json(&format!("/api/play/{session_id}/stats"));
    assert_eq!(play_stats["bytes_read"], json!(32));

    // A delayed stop from before a retry cannot overwrite the current resume point.
    let stale = h.post_json(
        "/api/stop",
        json!({ "session_id": old["session_id"], "file_id": old["file_id"], "position_secs": 450.0, "duration_secs": 6000.0 }),
    );
    assert_eq!(stale["stopped"], false);
    assert_eq!(
        h.get_json(&format!("/api/detail/{movie_id}"))["detail"]["resume_position_secs"],
        json!(120.0)
    );

    for (id, file) in [
        (&old["session_id"], movie_file_id),
        (&play["session_id"], -1),
    ] {
        let ignored = h.post_json(
            "/api/watch",
            json!({ "action": "report", "session_id": id, "file_id": file, "position_secs": 330.0, "duration_secs": 6000.0 }),
        );
        assert_eq!(ignored["ok"], false);
        assert_eq!(
            h.get_json(&format!("/api/detail/{movie_id}"))["detail"]["resume_position_secs"],
            json!(120.0)
        );
    }

    let wrong_file = h.post_json(
        "/api/stop",
        json!({ "session_id": session_id, "file_id": -1, "position_secs": 450.0, "duration_secs": 6000.0 }),
    );
    assert_eq!(wrong_file["stopped"], false);

    // A replacement that fails to open leaves the current stream and its scan pause intact.
    h.agent
        .post(&h.url("/api/play"))
        .set("X-Lexis-Token", &h.server.token)
        .send_json(json!({ "item_id": movie_id, "file_id": -1 }))
        .unwrap_err()
        .into_response()
        .unwrap();
    let core = h.core.clone();
    let (ready, start) = std::sync::mpsc::sync_channel(0);
    let (done, scan) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        ready.send(()).unwrap();
        let _ = done.send(core.scan_all(false));
    });
    start.recv().unwrap();
    let parked = scan
        .recv_timeout(std::time::Duration::from_millis(150))
        .is_err();

    // Stop unregisters and closes the stream cleanly, and answers a count past the
    // one the home was read at: a screen holding older data reads it again.
    let home_at = h.get_json("/api/home")["changes"].as_u64().unwrap();
    let stop = h.post_json(
        "/api/stop",
        json!({ "session_id": session_id, "file_id": play["file_id"], "position_secs": 600.0, "duration_secs": 6000.0 }),
    );
    assert_eq!(stop["stopped"], json!(true));
    assert!(stop["ticket"].as_u64().unwrap() > home_at);
    assert!(
        parked,
        "a failed replacement resumed scanning during playback"
    );
    scan.recv_timeout(std::time::Duration::from_secs(10))
        .unwrap()
        .unwrap();
    let gone_stats = h
        .agent
        .get(&h.url(&format!("/api/play/{session_id}/stats")))
        .set("Authorization", &format!("Bearer {}", h.server.token))
        .call()
        .unwrap_err();
    assert_eq!(gone_stats.into_response().unwrap().status(), 404);
    let gone = h
        .agent
        .get(&h.url(&play_url))
        .set("Authorization", &format!("Bearer {}", h.server.token))
        .call()
        .unwrap_err();
    assert_eq!(gone.into_response().unwrap().status(), 404);
    let gone_sub = h
        .agent
        .get(&h.url(&en_url))
        .set("Authorization", &format!("Bearer {}", h.server.token))
        .call()
        .unwrap_err();
    assert_eq!(gone_sub.into_response().unwrap().status(), 404);

    // What is chosen on a title is its own, and the language chosen on a film the general one.
    let languages = |id: i64| {
        let play = h.post_json("/api/play", json!({ "item_id": id }));
        h.post_json(
            "/api/stop",
            json!({ "session_id": play["session_id"], "file_id": play["file_id"] }),
        );
        [
            &play["preferred_audio_lang"],
            &play["preferred_subtitle_lang"],
        ]
        .map(|l| l.as_str().unwrap().to_string())
    };
    h.post_json(
        "/api/language",
        json!({ "title_id": movie_id, "subtitle": "fr sdh 2" }),
    );
    assert_eq!(languages(movie_id)[1], "fr sdh 2");
    assert_eq!(languages(show_id)[1], "fr", "a film's track is its own");
    h.post_json(
        "/api/language",
        json!({ "title_id": movie_id, "audio": "fr", "subtitle": "off" }),
    );
    assert_eq!(
        languages(show_id),
        ["fr", "off"],
        "a series nobody chose for follows the general one"
    );
    h.post_json(
        "/api/language",
        json!({ "title_id": show_id, "audio": "en", "subtitle": "fr" }),
    );
    assert_eq!(languages(show_id), ["en", "fr"]);
    assert_eq!(languages(movie_id), ["fr", "off"]);
    h.post_json(
        "/api/language",
        json!({ "title_id": show_id, "subtitle": "off" }),
    );
    assert_eq!(
        languages(show_id),
        ["en", "off"],
        "the voice stays when the subtitles alone change"
    );

    assert!(h.get_json("/api/evening?tz=0").get("ends_at").is_some());

    // 7. Delete source cleanly
    let del = h
        .agent
        .delete(&h.url(&format!("/api/sources/{source_id}")))
        .set("Authorization", &format!("Bearer {}", h.server.token))
        .call()
        .unwrap();
    assert_eq!(del.status(), 200);
    let del_json: Value = del.into_json().unwrap();
    assert_eq!(del_json["removed"], json!(true));
    assert!(del_json["sources"].as_array().unwrap().is_empty());
}

/// A harness over a scanned library, with its series and its two episodes' files.
fn with_a_series() -> (TestHarness, i64, [i64; 2]) {
    let h = TestHarness::new();
    let root = h.media_dir.path().to_string_lossy().into_owned();
    let values = [("root".to_string(), root)].into();
    h.core.add_source("local".into(), values).unwrap();
    h.core.scan_all(false).unwrap();
    let show = h.get_json("/api/library?kind=show")["items"][0]["id"]
        .as_i64()
        .unwrap();
    let episodes = h.core.episodes(show).unwrap();
    let files = [episodes[0].file_id, episodes[1].file_id];
    (h, show, files)
}

#[test]
fn an_episode_the_next_one_replaced_still_says_where_it_ended() {
    let (h, show, [first, second]) = with_a_series();
    let play = |file: i64| h.post_json("/api/play", json!({ "file_id": file }));
    let ended = |session: &Value| {
        json!({ "action": "report", "session_id": session["session_id"], "file_id": first,
            "position_secs": 990.0, "duration_secs": 1000.0, "state": "stopped" })
    };

    // the page sends the end, the stop and the next play at once: here the play is served first
    let one = play(first);
    let two = play(second);
    assert_eq!(h.post_json("/api/watch", ended(&one))["ok"], true);
    assert!(h.core.episodes(show).unwrap()[0].watched);

    h.core.mark_episodes_watched(vec![first], false).unwrap();
    let stop = h.post_json("/api/stop", ended(&one));
    assert_eq!(stop["stopped"], true);
    assert!(h.core.episodes(show).unwrap()[0].watched);
    let next = two["session_id"].as_str().unwrap();
    assert!(h.ctx.media.get_session(next).is_some(), "it plays on");

    // once stopped it has nothing more to say
    h.core.mark_episodes_watched(vec![first], false).unwrap();
    assert_eq!(h.post_json("/api/watch", ended(&one))["ok"], false);
    assert_eq!(h.post_json("/api/stop", ended(&one))["stopped"], false);
    assert!(!h.core.episodes(show).unwrap()[0].watched);
}

#[test]
fn a_title_read_while_an_episode_plays_never_claims_a_count_it_does_not_hold() {
    let (h, show, [first, _]) = with_a_series();
    // the positions go on from this one, each with the count that has it
    let start = 100.0;
    let mut counts = Vec::new();
    let reads = std::thread::scope(|s| {
        let detail = || h.get_json(&format!("/api/detail/{show}"));
        let reads = s.spawn(move || (0..50).map(|_| detail()).collect::<Vec<_>>());
        while !reads.is_finished() {
            let at = start + counts.len() as f64;
            h.core
                .report_playback(first, at, 1e6, PlaybackState::Playing)
                .unwrap();
            counts.push(h.core.changes());
        }
        reads.join().unwrap()
    });
    for read in reads {
        let shown = read["episodes"][0]["resume_position_secs"]
            .as_f64()
            .unwrap();
        let next = (shown - start + 1.0).max(0.0);
        let claimed = read["changes"].as_u64().unwrap();
        assert!(
            (counts.get(next as usize)).is_none_or(|&count| count > claimed),
            "{shown} shown at the count of a later position"
        );
    }
}

/// A Plex server of one film with a trailer and one without; what it is asked lands in the log.
fn plex_with_a_trailer() -> (String, Arc<Mutex<Vec<String>>>) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let asked = log.clone();
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let url = req.url().to_string();
            asked.lock().unwrap().push(url.clone());
            let film = |key: i64, name: &str| {
                json!({
                    "ratingKey": key.to_string(), "title": name, "year": 2024, "summary": "A film.",
                    "duration": 6_000_000, "viewOffset": 1_200_000, "lastViewedAt": 1_700_000_000,
                    "Media": [{ "Part": [{ "id": key, "key": format!("/library/parts/{key}/1/f.mkv"), "size": 9 }] }],
                })
            };
            let mut with = film(1, "Orbit Drift");
            with["primaryExtraKey"] = json!("/library/metadata/9");
            let body = match url.split('?').next().unwrap() {
                "/library/sections" => {
                    json!({ "Directory": [{ "key": "1", "type": "movie", "title": "Movies" }] })
                }
                "/library/sections/1/all" => {
                    json!({ "totalSize": 2, "Metadata": [with, film(2, "Solar Tide")] })
                }
                "/library/metadata/9" => {
                    json!({ "Metadata": [{ "Media": [{ "Part": [{ "key": "/library/parts/9/1/t.mp4" }] }] }] })
                }
                "/library/parts/9/1/t.mp4" => {
                    let range = tiny_http::Header::from_bytes("Content-Range", "bytes 0-8/9");
                    let _ = req.respond(
                        tiny_http::Response::from_data(*b"a trailer")
                            .with_status_code(206)
                            .with_header(range.unwrap()),
                    );
                    continue;
                }
                _ => Value::Null,
            };
            let status = if body.is_null() { 404 } else { 200 };
            let body = json!({ "MediaContainer": body }).to_string();
            let _ = req.respond(tiny_http::Response::from_string(body).with_status_code(status));
        }
    });
    (base, log)
}

#[test]
fn a_trailer_plays_and_writes_nothing() {
    let (base, log) = plex_with_a_trailer();
    // a Plex server is only ever linked by a code: this one was, on an earlier launch
    let h = TestHarness::serving(|store| {
        let linked = json!([{ "module": "plex", "id": "plex1", "values": { "base_url": base, "token": "tok" } }]);
        store.set("sources.v1".into(), linked.to_string().into_bytes());
        store
    });
    h.core.scan_all(false).unwrap();
    let id = |name: &str| {
        let film = h
            .core
            .title_by_shelf_key(ApiMediaKind::Movie, name.into(), 2024);
        film.unwrap().unwrap().id
    };
    let (film, bare) = (id("Orbit Drift"), id("Solar Tide"));
    assert_eq!(
        h.get_json(&format!("/api/detail/{bare}"))["trailer"],
        json!(false)
    );
    let none = h
        .agent
        .post(&h.url(&format!("/api/trailer/{bare}")))
        .set("X-Lexis-Token", &h.server.token)
        .call()
        .unwrap_err();
    assert_eq!(none.into_response().unwrap().status(), 404);

    let written = || {
        let detail = h.get_json(&format!("/api/detail/{film}"));
        assert_eq!(detail["trailer"], json!(true));
        let queue = h.get_json("/api/queue");
        let prefs = h.get_json("/api/prefs");
        json!([detail["item"], detail["detail"], queue, prefs])
    };
    let before = written();
    assert_eq!(before[1]["resume_position_secs"], json!(1200.0));
    let file = &before[1]["resume_file_id"];

    let play = h.post_json(&format!("/api/trailer/{film}"), json!({}));
    assert_eq!(
        [&play["title"], &play["file_id"]],
        [&json!("Orbit Drift"), &Value::Null]
    );
    let opened = |path: &str| log.lock().unwrap().iter().filter(|url| *url == path).count();
    let part = "/library/parts/9/1/t.mp4";
    assert_eq!(opened(part), 1, "once for its page, read twice, and its press");
    let session = &play["session_id"];
    let bytes = h
        .agent
        .get(&h.url(play["url"].as_str().unwrap()))
        .set("Authorization", &format!("Bearer {}", h.server.token))
        .set("Range", "bytes=2-8")
        .call()
        .unwrap();
    assert_eq!(bytes.into_string().unwrap(), "trailer");

    // reported as if it were the film, the session refuses; stopped at a position, it keeps none
    let at = json!({ "session_id": session, "file_id": file, "position_secs": 5900.0, "duration_secs": 6000.0 });
    let mut report = at.clone();
    report["action"] = json!("report");
    assert_eq!(h.post_json("/api/watch", report)["ok"], json!(false));
    assert_eq!(h.post_json("/api/stop", at)["stopped"], json!(false));
    let stop = json!({ "session_id": session, "position_secs": 5900.0, "duration_secs": 6000.0 });
    assert!(h.ctx.media.has_active());
    assert_eq!(h.post_json("/api/stop", stop)["stopped"], json!(false));
    assert!(!h.ctx.media.has_active());

    assert_eq!(written(), before);
    assert_eq!(h.core.queued_writes(), 0);
    let log = log.lock().unwrap();
    assert!(!log.iter().any(|url| url.starts_with("/:/")), "{log:?}");
}

#[test]
fn app_source_media_session_serves_exact_byte_ranges_and_bounds_eof() {
    let payload: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    let stream = LexisStream::from_reader(Box::new(Cursor::new(payload.clone())));
    let session = MediaSession::new("sess-1".into(), 1, Some(1), stream, Vec::new()).unwrap();

    assert_eq!(session.size(), 10_000);
    assert!(!session.is_closed());

    // Start, middle, and straddling EOF
    assert_eq!(session.read_at(0, 16).unwrap(), payload[..16]);
    assert_eq!(session.read_at(4096, 64).unwrap(), payload[4096..4160]);
    assert_eq!(session.read_at(9990, 64).unwrap(), payload[9990..]);

    // Exact EOF, past EOF, and zero-length reads
    assert!(session.read_at(10_000, 64).unwrap().is_empty());
    assert!(session.read_at(50_000, 64).unwrap().is_empty());
    assert!(session.read_at(100, 0).unwrap().is_empty());

    // Close releases stream and rejects further reads cleanly without leaking
    session.close();
    assert!(session.is_closed());
    assert!(session.read_at(0, 16).unwrap().is_empty());
}

#[test]
fn media_registry_replaces_previous_session_so_handles_stay_bounded() {
    let reg = MediaRegistry::new();
    let s1 = LexisStream::from_reader(Box::new(Cursor::new(b"first-stream".to_vec())));
    let o1 = reg.open(1, Some(10), s1, Vec::new(), false).unwrap();
    let sess1 = reg.get_session(&o1.session_id).unwrap();
    assert!(!sess1.is_closed());

    // Opening a second stream must close the first immediately.
    let s2 = LexisStream::from_reader(Box::new(Cursor::new(b"second-stream".to_vec())));
    let o2 = reg.open(2, Some(20), s2, Vec::new(), false).unwrap();
    assert!(sess1.is_closed());
    assert!(reg.get_session(&o1.session_id).is_none());

    let sess2 = reg.get_session(&o2.session_id).unwrap();
    assert_eq!(sess2.read_at(0, 64).unwrap(), b"second-stream");
    assert!(reg.stop(Some(&o2.session_id), None));
    assert!(sess2.is_closed());
    assert!(!reg.has_active());
}

#[cfg(feature = "stitch")]
#[test]
fn stitch_app_source_registers_and_unregisters_on_live_profile() {
    use stitch_sdk::{
        DispatchMode, EngineConfig, EngineHandle, ProfileConfig, ProfileHandle, ProfileOptions,
    };

    let exe = std::env::current_exe().expect("current_exe");
    // Use MainQueue dispatch (matching the native host) so Stitch's engine thread
    // never runs `deliver()` re-entrantly under its `SESSIONS` mutex.
    let engine_cfg = EngineConfig::new(&exe, &exe, &exe, &exe).dispatch(DispatchMode::MainQueue);
    let engine = EngineHandle::create(&engine_cfg).expect("create Stitch EngineHandle");
    let (profile, _rx) = ProfileHandle::create(
        &engine,
        &ProfileConfig {
            directory: None,
            options: ProfileOptions::default(),
            cookie_key: &[],
            languages: &["en-US"],
        },
    )
    .expect("create Stitch ProfileHandle");

    let reg = MediaRegistry::new();
    reg.attach(Host::Profile(
        profile.handle().raw(),
        "http://127.0.0.1:41234".into(),
    ));

    let data: Vec<u8> = (0..2048u32).map(|i| (i % 251) as u8).collect();
    let opened1 = reg
        .open(
            1,
            Some(100),
            LexisStream::from_reader(Box::new(Cursor::new(data.clone()))),
            Vec::new(),
            false,
        )
        .expect("register first Stitch AppSource");
    assert!(opened1.is_stitch_source);
    assert!(
        opened1.url.starts_with("stitch-source:"),
        "expected stitch-source URL, got {}",
        opened1.url
    );
    let (base, suffix) = opened1.url.split_once('/').expect("base/session_id");
    assert_eq!(base.len(), stitch_embed::STITCH_MEDIA_SOURCE_URL);
    assert_eq!(suffix, opened1.session_id);

    // Replacing with a second playback session cleanly unregisters the first.
    let opened2 = reg
        .open(
            2,
            Some(200),
            LexisStream::from_reader(Box::new(Cursor::new(data))),
            Vec::new(),
            false,
        )
        .expect("register second Stitch AppSource");
    assert!(opened2.is_stitch_source);
    assert_ne!(opened1.url, opened2.url);

    assert!(reg.stop(Some(&opened2.session_id), None));
    assert!(!reg.has_active());

    reg.detach();
    drop(profile);
    drop(engine);
}

#[test]
fn static_ui_dist_serves_index_assets_and_spa_fallback() {
    let data_dir = tempfile::tempdir().expect("temp data dir");
    let ui_dir = tempfile::tempdir().expect("temp ui dir");
    fs::create_dir_all(ui_dir.path().join("assets")).unwrap();
    fs::write(
        ui_dir.path().join("index.html"),
        "<!doctype html><html><head><title>Lexis</title></head><body><div id=\"app\"></div></body></html>",
    )
    .unwrap();
    fs::write(
        ui_dir.path().join("assets/index-test.js"),
        "export const ok = true;\n",
    )
    .unwrap();
    fs::write(
        ui_dir.path().join("assets/style-test.css"),
        ":root { --bg-0: #0b0b0f; }\n",
    )
    .unwrap();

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
            ui_dir: Some(ui_dir.path().to_path_buf()),
            dev_origin: None,
        },
    )
    .expect("start loopback server");
    let agent = ureq::AgentBuilder::new().build();

    // 1. Root serves index.html with no-cache
    let root = agent.get(&format!("{}/", server.origin)).call().unwrap();
    assert_eq!(root.status(), 200);
    assert!(root.content_type().contains("text/html"));
    assert_eq!(root.header("Cache-Control"), Some("no-cache"));
    let html = root.into_string().unwrap();
    assert!(html.contains("<div id=\"app\">"));

    // 2. Hashed JS & CSS assets serve with immutable caching
    let js = agent
        .get(&format!("{}/assets/index-test.js", server.origin))
        .call()
        .unwrap();
    assert_eq!(js.status(), 200);
    assert!(js.content_type().contains("application/javascript"));
    assert_eq!(
        js.header("Cache-Control"),
        Some("public, max-age=31536000, immutable")
    );
    let css = agent
        .get(&format!("{}/assets/style-test.css", server.origin))
        .call()
        .unwrap();
    assert_eq!(css.status(), 200);
    assert!(css.content_type().contains("text/css"));

    // 3. SPA route without extension falls back to index.html
    let spa = agent
        .get(&format!("{}/library", server.origin))
        .call()
        .unwrap();
    assert_eq!(spa.status(), 200);
    assert!(spa.into_string().unwrap().contains("<div id=\"app\">"));

    // 4. Missing asset with extension returns 404 JSON
    let missing = agent
        .get(&format!("{}/assets/missing.js", server.origin))
        .call()
        .unwrap_err();
    assert_eq!(missing.into_response().unwrap().status(), 404);

    // 5. If built ui/dist exists in workspace, confirm real build output is servable too
    let workspace_dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("ui/dist");
    if workspace_dist.join("index.html").is_file() {
        let index_html = fs::read_to_string(workspace_dist.join("index.html")).unwrap();
        assert!(index_html.contains("<div id=\"app\">"));
    }

    server.stop();
}
