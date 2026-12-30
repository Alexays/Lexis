//! Live television through the host's routes, its channels served by this process.

use lexis_app::api::AppContext;
use lexis_app::media_bridge::MediaRegistry;
use lexis_app::server::{LoopbackServer, ServerConfig};
use lexis_app::store::FileHostStore;
use lexis_core::api::LexisCore;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PLAYLIST: &str = "#EXTM3U x-tvg-url=\"/guide.xml\"\n\
    #EXTINF:-1 tvg-id=\"one\" tvg-logo=\"/one.png\" group-title=\"News\",One\n/one.m3u8\n\
    #EXTINF:-1,Silent\n/silent\n\
    #EXTINF:-1,Gone\n/gone.m3u8\n";
const SEGMENT: &[u8] = include_bytes!("../../core/src/live/clips/0.ts");

const PICTURE: &str = "GIF89a picture";

/// Serves one channel that plays, one that never answers, how often it was asked for, and one that is
/// not there.
fn provider() -> (String, Arc<AtomicUsize>) {
    let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let silent = asked.clone();
    std::thread::spawn(move || {
        let mut unanswered = Vec::new();
        for request in server.incoming_requests() {
            let body = match request.url().split('?').next().unwrap() {
                "/list" => PLAYLIST.into(),
                "/films" => b"#EXTM3U\n#EXTINF:1,Film\n/film.mp4\n".to_vec(),
                "/guide.xml" => {
                    let host = request.headers().iter().find(|h| h.field.equiv("Host"));
                    let host = host.unwrap().value.as_str();
                    format!(
                        "<tv><programme channel=\"one\" start=\"20200101\" stop=\"20990101\">\
                         <title>Always</title><desc>All of it.</desc><category>News</category>\
                         <icon src=\"http://{host}/always.jpg?password=sesame\"/></programme></tv>"
                    )
                    .into_bytes()
                }
                "/always.jpg" => PICTURE.into(),
                "/one.png" => b"GIF89a logo".to_vec(),
                "/one.m3u8" => {
                    b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n0.ts\n#EXT-X-ENDLIST\n".to_vec()
                }
                "/0.ts" => SEGMENT.to_vec(),
                "/silent" => {
                    unanswered.push(request);
                    silent.fetch_add(1, Ordering::SeqCst);
                    continue;
                }
                _ => {
                    let _ = request.respond(tiny_http::Response::empty(404));
                    continue;
                }
            };
            let _ = request.respond(tiny_http::Response::from_data(body));
        }
    });
    (base, asked)
}

struct Host {
    _data: tempfile::TempDir,
    ctx: Arc<AppContext>,
    server: LoopbackServer,
}

impl Host {
    fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        let store = Arc::new(FileHostStore::open(data.path()).unwrap());
        let cache = data.path().join("cache").to_string_lossy().into_owned();
        let ctx = Arc::new(AppContext {
            core: LexisCore::new(cache, store.clone()).unwrap(),
            store,
            media: Arc::new(MediaRegistry::new()),
            jitless: true,
            asked: Default::default(),
        });
        let config = ServerConfig {
            port: 0,
            ui_dir: None,
            dev_origin: None,
        };
        let server = LoopbackServer::start(ctx.clone(), config).unwrap();
        Self {
            _data: data,
            ctx,
            server,
        }
    }

    fn ask(&self, method: &str, path: &str) -> ureq::Request {
        ureq::request(method, &format!("{}{path}", self.server.origin))
            .set("X-Lexis-Token", &self.server.token)
    }

    /// The status and the body of an answer.
    fn send(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let request = self.ask(method, path);
        let answer = match method {
            "POST" => request.send_json(body),
            _ => request.call(),
        };
        match answer {
            Ok(answer) | Err(ureq::Error::Status(_, answer)) => {
                (answer.status(), answer.into_json().unwrap())
            }
            Err(e) => panic!("{e}"),
        }
    }

    fn get(&self, path: &str) -> Value {
        let (status, body) = self.send("GET", path, Value::Null);
        assert_eq!(status, 200, "{body}");
        body
    }

    fn post(&self, path: &str, body: Value) -> Value {
        let (status, body) = self.send("POST", path, body);
        assert_eq!(status, 200, "{body}");
        body
    }

    /// Keeps the provider's playlist, and tells the ids of its channels.
    fn with_playlist(&self, provider: &str) -> [String; 3] {
        let address = format!("{provider}/list?password=sesame");
        self.post("/api/live/list", json!({ "address": address }));
        let list = self.get("/api/live?wait=1");
        [0, 1, 2].map(|n| list["channels"][n]["id"].as_str().unwrap().to_string())
    }
}

#[test]
fn a_playlist_is_kept_listed_and_forgotten() {
    let (h, (provider, _)) = (Host::new(), provider());
    let bootstrap = || h.get("/api/bootstrap");
    assert_eq!(bootstrap()["live"], json!(false));
    for path in ["/api/live", "/api/live/list", "/api/live/7"] {
        assert_eq!(h.send("GET", path, Value::Null).0, 404);
    }
    for (path, code) in [("/films", "list_empty"), ("/gone", "list_unreachable")] {
        let address = format!("{provider}{path}?password=sesame");
        let (status, body) = h.send("POST", "/api/live/list", json!({ "address": address }));
        assert_eq!((status, &body["error"]), (422, &json!(code)));
        assert!(!body.to_string().contains("sesame"), "{body}");
    }
    assert_eq!(bootstrap()["live"], json!(false));

    let address = format!("{provider}/list?password=sesame");
    let kept = h.post("/api/live/list", json!({ "address": address }));
    assert_eq!(
        (&kept["host"], &kept["channels"]),
        (&json!("127.0.0.1"), &json!(3))
    );
    assert_eq!(
        (&kept["error"], &kept["guide"]),
        (&Value::Null, &json!("loading"))
    );
    let list = h.get("/api/live?wait=1");
    assert_eq!(h.get("/api/live/list")["guide"], json!("ready"));
    let id = list["channels"][0]["id"].as_str().unwrap();
    let always = json!({
        "title": "Always", "start": 1577836800, "stop": 4070908800i64, "genre": "news", "picture": true,
    });
    assert_eq!(
        list["channels"][0],
        json!({
            "id": id, "number": 1, "name": "One", "group": "News", "favourite": false, "logo": true,
            "now": always, "next": null,
        })
    );
    assert_eq!(
        (&list["last"], &list["until"]),
        (&Value::Null, &always["stop"])
    );
    let programmes = h.get(&format!("/api/live/{id}"));
    assert_eq!(programmes["programmes"][0]["summary"], json!("All of it."));

    let silent = list["channels"][1]["id"].as_str().unwrap();
    let path = format!("/api/live/{silent}/favourite");
    assert_eq!(h.post(&path, json!({ "on": true })), json!({ "ok": true }));
    let listed = h.get("/api/live");
    assert_eq!(
        (
            &listed["channels"][0]["name"],
            &listed["channels"][1]["favourite"]
        ),
        (&json!("One"), &json!(true))
    );

    let guide = h.get(&format!(
        "/api/live/guide?from=1600000000&to=1600000001&channels={id},{silent}"
    ));
    assert_eq!(guide, json!({ "channels": { id: [always], silent: [] } }));
    assert_eq!(h.send("GET", "/api/live/guide?from=1", Value::Null).0, 400);
    let found = h.get("/api/live/find?q=ALW%C3%80ys");
    assert_eq!(found["programmes"][0]["programme"], always);
    assert_eq!(found["programmes"][0]["channel"], list["channels"][0]);
    let start = &always["start"];
    let picture = h.ask("GET", &format!("/api/artwork/programme/{id}/{start}"));
    assert_eq!(picture.call().unwrap().into_string().unwrap(), PICTURE);
    let path = format!("/api/artwork/programme/{id}/7");
    assert_eq!(h.send("GET", &path, Value::Null).0, 404);

    let logo = h
        .ask("GET", &format!("/api/artwork/channel/{id}"))
        .call()
        .unwrap();
    assert_eq!(logo.content_type(), "image/png");
    assert_eq!(logo.into_string().unwrap(), "GIF89a logo");

    let everything = [
        bootstrap(),
        h.get("/api/live"),
        h.get("/api/live/list"),
        programmes,
        guide,
        found,
    ];
    let told = json!(everything).to_string();
    assert!(
        !told.contains("sesame") && !told.contains(".m3u8"),
        "{told}"
    );
    assert_eq!(everything[0]["live"], json!(true));
    assert_eq!(everything[0]["sources"], json!([]));

    h.send("DELETE", "/api/live/list", Value::Null);
    assert_eq!(bootstrap()["live"], json!(false));
    assert_eq!(h.send("GET", "/api/live", Value::Null).0, 404);
    let nothing = json!({ "channels": [], "programmes": [] });
    assert_eq!(h.get("/api/live/find?q=always"), nothing);
}

#[test]
fn a_channel_plays_as_a_trailer_does_and_is_the_last() {
    let h = Host::new();
    let [one, _, gone] = h.with_playlist(&provider().0);
    let (status, body) = h.send("POST", &format!("/api/live/{gone}/play"), json!({}));
    assert_eq!(
        (status, &body["error"]),
        (502, &json!("source_unavailable"))
    );
    assert_eq!(h.send("POST", "/api/live/7/play", json!({})).0, 404);
    assert!(!h.ctx.media.has_active());
    assert_eq!(h.get("/api/live")["last"], Value::Null);

    h.post(&format!("/api/live/{one}/play"), json!({ "preview": true }));
    assert!(h.ctx.media.has_active());
    assert_eq!(h.get("/api/live")["last"], Value::Null);
    let watched = |id: &str| {
        h.send("POST", &format!("/api/live/{id}/watched"), Value::Null)
            .0
    };
    assert_eq!([watched(&gone), watched("7")], [200, 404]);
    assert_eq!(h.get("/api/live")["last"], json!(gone));

    let play = h.post(&format!("/api/live/{one}/play"), json!({}));
    assert_eq!(play["is_stitch_source"], json!(false));
    let start = h
        .ask("GET", play["url"].as_str().unwrap())
        .set("Range", "bytes=0-1023");
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut start.call().unwrap().into_reader(), &mut bytes).unwrap();
    assert_eq!(&bytes[4..8], b"ftyp");
    assert_eq!(h.get("/api/live")["last"], json!(one));
    h.post("/api/stop", json!({ "session_id": play["session_id"] }));
    assert!(!h.ctx.media.has_active());
}

#[test]
fn a_channel_that_does_not_answer_gives_way_to_the_next_press() {
    let h = Host::new();
    let (provider, asked) = provider();
    let [one, silent, _] = h.with_playlist(&provider);
    let ended = Mutex::new(Vec::new());
    let until = |done: &dyn Fn() -> bool| {
        let late = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < late, "it never came");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let press = || {
        let (status, body) = h.send("POST", &format!("/api/live/{silent}/play"), json!({}));
        (ended.lock().unwrap()).push((status, body["error"].clone()));
    };
    std::thread::scope(|scope| {
        // more of them than the host has threads
        for before in 0..12 {
            scope.spawn(press);
            until(&|| ended.lock().unwrap().len() == before);
        }
        let play = h.post(&format!("/api/live/{one}/play"), json!({}));
        assert!(h.ctx.media.has_active());

        // the page ends the session it had, then leaves before the channel opens
        until(&|| asked.load(Ordering::SeqCst) == 12);
        scope.spawn(press);
        until(&|| asked.load(Ordering::SeqCst) == 13);
        h.post("/api/stop", json!({ "session_id": play["session_id"] }));
        assert_eq!(ended.lock().unwrap().len(), 12);
        h.post("/api/stop", json!({}));
    });
    let ended = ended.into_inner().unwrap();
    assert_eq!(ended, vec![(409, json!("superseded")); 13]);
    assert!(!h.ctx.media.has_active());
}
