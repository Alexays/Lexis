//! Authenticated local loopback HTTP/1.1 server (`127.0.0.1:<port>`) with
//! strict Host/Origin validation, 128-bit session token authentication, bounded
//! worker threads (zero idle polling), and static SPA UI hosting.

use crate::api::{self, ApiResponse, AppContext};
use crate::store::{constant_time_eq, random_token_128};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::thread::JoinHandle;
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

const WORKER_THREADS: usize = 8;
const MAX_BODY_BYTES: usize = 1024 * 1024;

const DOCUMENT_PENDING: u8 = 0;
const SETTINGS_ASKED: u8 = 1;
const DOCUMENT_SERVED: u8 = 2;

/// The app menu's Settings. Asked before the page has its document, it rides the launch's
/// redirect as `#settings`, which the page opens at load: the launch load is never replaced.
#[derive(Clone)]
pub struct SettingsRequest(Arc<AtomicU8>);

impl SettingsRequest {
    /// Asks for Settings; true once the page has its document (and its session cookie), when the
    /// caller moves the page to `#settings` itself.
    pub fn ask(&self) -> bool {
        let asked = (self.0).compare_exchange(
            DOCUMENT_PENDING,
            SETTINGS_ASKED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        asked == Err(DOCUMENT_SERVED)
    }
}

pub struct ServerConfig {
    pub port: u16,
    pub ui_dir: Option<PathBuf>,
    pub dev_origin: Option<String>,
}

pub struct LoopbackServer {
    pub port: u16,
    pub origin: String,
    pub token: String,
    pub settings: SettingsRequest,
    server: Arc<Server>,
    shutdown: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
}

impl LoopbackServer {
    pub fn start(ctx: Arc<AppContext>, config: ServerConfig) -> Result<Self, String> {
        let addr = format!("127.0.0.1:{}", config.port);
        let server =
            Arc::new(Server::http(&addr).map_err(|e| format!("failed to bind {addr}: {e}"))?);
        let port = server
            .server_addr()
            .to_ip()
            .map(|ip| ip.port())
            .ok_or_else(|| "loopback server has no TCP address".to_string())?;
        let origin = format!("http://127.0.0.1:{port}");
        let token = random_token_128();
        let shutdown = Arc::new(AtomicBool::new(false));
        let ui_dir = config.ui_dir.and_then(|p| fs::canonicalize(p).ok());
        let dev_origin = config.dev_origin;
        let settings = SettingsRequest(Arc::new(AtomicU8::new(DOCUMENT_PENDING)));

        let shared = Arc::new(SharedState {
            ctx,
            port,
            token: token.clone(),
            ui_dir,
            dev_origin,
            settings: settings.clone(),
        });

        let mut workers = Vec::with_capacity(WORKER_THREADS);
        for idx in 0..WORKER_THREADS {
            let srv = Arc::clone(&server);
            let flag = Arc::clone(&shutdown);
            let st = Arc::clone(&shared);
            let handle = std::thread::Builder::new()
                .name(format!("lexis.http.{idx}"))
                .spawn(move || {
                    while !flag.load(Ordering::Acquire) {
                        match srv.recv() {
                            Ok(req) => {
                                if flag.load(Ordering::Acquire) {
                                    break;
                                }
                                // a panic in one request answers it 500 (the request's drop)
                                // and keeps the worker serving the next
                                let _ = std::panic::catch_unwind(AssertUnwindSafe(|| {
                                    handle_request(&st, req);
                                }));
                            }
                            Err(_) => break,
                        }
                    }
                })
                .map_err(|e| format!("failed to spawn HTTP worker: {e}"))?;
            workers.push(handle);
        }

        Ok(Self {
            port,
            origin,
            token,
            settings,
            server,
            shutdown,
            workers,
        })
    }

    pub fn launch_url(&self) -> String {
        format!("{}/?token={}", self.origin, self.token)
    }

    pub fn stop(mut self) {
        self.shutdown_inner();
    }

    fn shutdown_inner(&mut self) {
        if self.shutdown.swap(true, Ordering::AcqRel) {
            return;
        }
        // Unblock every worker waiting in `server.recv()`.
        for _ in 0..self.workers.len() + 2 {
            self.server.unblock();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.shutdown_inner();
    }
}

struct SharedState {
    ctx: Arc<AppContext>,
    port: u16,
    token: String,
    ui_dir: Option<PathBuf>,
    dev_origin: Option<String>,
    settings: SettingsRequest,
}

fn header_value<'a>(req: &'a Request, name: &'static str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str().trim())
}

fn is_allowed_host(host: &str, port: u16) -> bool {
    let expected_ip = format!("127.0.0.1:{port}");
    let expected_local = format!("localhost:{port}");
    host.eq_ignore_ascii_case(&expected_ip) || host.eq_ignore_ascii_case(&expected_local)
}

fn allowed_cors_origin<'a>(st: &'a SharedState, origin: &'a str) -> Option<&'a str> {
    let expected_ip = format!("http://127.0.0.1:{}", st.port);
    let expected_local = format!("http://localhost:{}", st.port);
    if origin.eq_ignore_ascii_case(&expected_ip) || origin.eq_ignore_ascii_case(&expected_local) {
        return Some(origin);
    }
    if let Some(dev) = st.dev_origin.as_deref()
        && origin.eq_ignore_ascii_case(dev)
    {
        return Some(origin);
    }
    None
}

fn has_valid_token(req: &Request, query: &HashMap<String, String>, expected: &str) -> bool {
    if let Some(auth) = header_value(req, "Authorization")
        && let Some(bearer) = auth
            .strip_prefix("Bearer ")
            .or_else(|| auth.strip_prefix("bearer "))
        && constant_time_eq(bearer.trim().as_bytes(), expected.as_bytes())
    {
        return true;
    }
    if let Some(hdr) = header_value(req, "X-Lexis-Token")
        && constant_time_eq(hdr.as_bytes(), expected.as_bytes())
    {
        return true;
    }
    if let Some(qtok) = query.get("token")
        && constant_time_eq(qtok.as_bytes(), expected.as_bytes())
    {
        return true;
    }
    header_value(req, "Cookie").is_some_and(|c| {
        c.split(';').any(|kv| {
            kv.trim()
                .strip_prefix("lexis=")
                .is_some_and(|v| constant_time_eq(v.as_bytes(), expected.as_bytes()))
        })
    })
}

fn handle_request(st: &SharedState, mut req: Request) {
    // 1. Strict Host validation against DNS rebinding.
    match header_value(&req, "Host") {
        Some(host) if is_allowed_host(host, st.port) => {}
        _ => {
            respond(
                req,
                ApiResponse::err(403, "forbidden_host", "host header not allowed"),
                None,
            );
            return;
        }
    }

    // 2. Strict Origin validation when present.
    let cors_origin = match header_value(&req, "Origin") {
        Some(orig) => match allowed_cors_origin(st, orig) {
            Some(ok) => Some(ok.to_string()),
            None => {
                respond(
                    req,
                    ApiResponse::err(403, "forbidden_origin", "origin header not allowed"),
                    None,
                );
                return;
            }
        },
        None => None,
    };

    // 3. Handle CORS preflight for allowed dev origins.
    if *req.method() == Method::Options {
        let mut resp = Response::from_data(Vec::new()).with_status_code(StatusCode(204));
        if let Some(orig) = &cors_origin {
            add_cors_headers(&mut resp, orig);
        }
        let _ = req.respond(resp);
        return;
    }

    let raw_url = req.url().to_string();
    let (path, query_str) = match raw_url.split_once('?') {
        Some((p, q)) => (p, q),
        None => (raw_url.as_str(), ""),
    };
    let query = api::parse_query(query_str);

    // 4. API routes require the 128-bit session token.
    if path.starts_with("/api/") || path == "/api" {
        if !has_valid_token(&req, &query, &st.token) {
            respond(
                req,
                ApiResponse::err(401, "unauthorized", "missing or invalid session token"),
                cors_origin.as_deref(),
            );
            return;
        }

        let method = req.method().as_str().to_string();
        let range = header_value(&req, "Range").map(str::to_string);
        let mut body = Vec::new();
        if matches!(
            *req.method(),
            Method::Post | Method::Put | Method::Patch | Method::Delete
        ) {
            let mut limited = req.as_reader().take((MAX_BODY_BYTES + 1) as u64);
            if limited.read_to_end(&mut body).is_err() {
                respond(
                    req,
                    ApiResponse::err(400, "body_read_error", "failed to read request body"),
                    cors_origin.as_deref(),
                );
                return;
            }
            if body.len() > MAX_BODY_BYTES {
                respond(
                    req,
                    ApiResponse::err(413, "body_too_large", "request body exceeds 1 MiB limit"),
                    cors_origin.as_deref(),
                );
                return;
            }
        }

        let if_none_match = header_value(&req, "If-None-Match");
        let api_resp = api::dispatch(
            &st.ctx,
            &method,
            path,
            &query,
            &body,
            range.as_deref(),
            if_none_match,
        );
        respond(req, api_resp, cors_origin.as_deref());
        return;
    }

    // 5. Static UI asset hosting (with dark built-in fallback page if dist/ is absent).
    if *req.method() != Method::Get && *req.method() != Method::Head {
        respond(
            req,
            ApiResponse::err(405, "method_not_allowed", "only GET/HEAD allowed"),
            cors_origin.as_deref(),
        );
        return;
    }
    // The launch URL's token becomes a cookie the page's own requests carry, so no
    // artwork or media URL in the page holds it and a reload stays signed in.
    let launch = query
        .get("token")
        .is_some_and(|t| constant_time_eq(t.as_bytes(), st.token.as_bytes()));
    if launch || (path == "/" && *req.method() == Method::Get) {
        // the page has its document once the request following the launch's redirect asks for
        // it: that one carries the cookie
        let asked = (st.settings.0).fetch_update(Ordering::AcqRel, Ordering::Acquire, |s| {
            Some(match s {
                SETTINGS_ASKED => DOCUMENT_PENDING,
                _ if launch => s,
                _ => DOCUMENT_SERVED,
            })
        }) == Ok(SETTINGS_ASKED);
        if launch || asked {
            let fragment = if asked { "#settings" } else { "" };
            let mut headers = vec![("Location", format!("{path}{fragment}"))];
            if launch {
                headers.push((
                    "Set-Cookie",
                    format!("lexis={}; Path=/; HttpOnly; SameSite=Strict", st.token),
                ));
            }
            let resp = ApiResponse {
                status: 303,
                content_type: "text/plain; charset=utf-8",
                headers,
                body: Vec::new(),
            };
            respond(req, resp, cors_origin.as_deref());
            return;
        }
    }
    let static_resp = serve_static(st.ui_dir.as_deref(), path);
    respond(req, static_resp, cors_origin.as_deref());
}

fn respond(req: Request, api_resp: ApiResponse, cors_origin: Option<&str>) {
    let mut resp = Response::from_data(api_resp.body).with_status_code(StatusCode(api_resp.status));
    if let Ok(h) = Header::from_bytes("Content-Type", api_resp.content_type) {
        resp.add_header(h);
    }
    if let Ok(h) = Header::from_bytes("X-Content-Type-Options", "nosniff") {
        resp.add_header(h);
    }
    for (k, v) in api_resp.headers {
        if let Ok(h) = Header::from_bytes(k, v) {
            resp.add_header(h);
        }
    }
    if let Some(orig) = cors_origin {
        add_cors_headers(&mut resp, orig);
    }
    let _ = req.respond(resp);
}

fn add_cors_headers<R: Read>(resp: &mut Response<R>, origin: &str) {
    for (k, v) in [
        ("Access-Control-Allow-Origin", origin),
        ("Access-Control-Allow-Methods", "GET, POST, DELETE, OPTIONS"),
        (
            "Access-Control-Allow-Headers",
            "Authorization, Content-Type, X-Lexis-Token, Range, If-None-Match",
        ),
        ("Vary", "Origin"),
    ] {
        if let Ok(h) = Header::from_bytes(k, v) {
            resp.add_header(h);
        }
    }
}

fn serve_static(ui_dir: Option<&Path>, path: &str) -> ApiResponse {
    let Some(root) = ui_dir else {
        return fallback_status_page();
    };

    let rel = path.trim_start_matches('/');
    let rel = if rel.is_empty() { "index.html" } else { rel };
    let candidate = root.join(rel);

    if let Ok(resolved) = fs::canonicalize(&candidate)
        && resolved.starts_with(root)
        && resolved.is_file()
        && let Ok(bytes) = fs::read(&resolved)
    {
        return ApiResponse {
            status: 200,
            content_type: mime_for_path(&resolved),
            headers: vec![("Cache-Control", cache_for_path(&resolved).to_string())],
            body: bytes,
        };
    }

    // SPA fallback for client routes without a file extension.
    if !rel.contains('.') {
        let index = root.join("index.html");
        if let Ok(resolved) = fs::canonicalize(&index)
            && resolved.starts_with(root)
            && let Ok(bytes) = fs::read(&resolved)
        {
            return ApiResponse {
                status: 200,
                content_type: "text/html; charset=utf-8",
                headers: vec![("Cache-Control", "no-cache".to_string())],
                body: bytes,
            };
        }
    }

    if rel == "index.html" {
        return fallback_status_page();
    }

    ApiResponse::err(
        404,
        "asset_not_found",
        format!("static asset not found: {path}"),
    )
}

fn mime_for_path(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("ico") => "image/x-icon",
        _ => "application/octet-stream",
    }
}

fn cache_for_path(path: &Path) -> &'static str {
    if path.extension().and_then(|e| e.to_str()) == Some("html") {
        "no-cache"
    } else {
        "public, max-age=31536000, immutable"
    }
}

fn fallback_status_page() -> ApiResponse {
    const HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Lexis</title>
<style>
  :root { color-scheme: dark; }
  body {
    margin: 0; min-height: 100vh; display: grid; place-items: center;
    background: #0B0B0F; color: #F5F5F7;
    font-family: -apple-system, BlinkMacSystemFont, "SF Pro Display", system-ui, sans-serif;
  }
  main { text-align: center; max-width: 480px; padding: 32px; }
  h1 { font-size: 32px; font-weight: 600; letter-spacing: -0.02em; margin: 0 0 12px; }
  p { color: #9898A6; font-size: 15px; line-height: 1.5; margin: 0; }
  code { color: #E5E5EA; background: #181820; padding: 2px 6px; border-radius: 6px; }
</style>
</head>
<body>
  <main>
    <h1>Lexis</h1>
    <p>Native Stitch host and <code>lexis-core</code> API are running. Build <code>ui/dist</code> or pass <code>--ui-dir</code> to load the interface.</p>
  </main>
</body>
</html>
"#;
    ApiResponse {
        status: 200,
        content_type: "text/html; charset=utf-8",
        headers: vec![("Cache-Control", "no-store".to_string())],
        body: HTML.as_bytes().to_vec(),
    }
}
