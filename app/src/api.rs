//! Authenticated JSON/REST API surface exposing every `LexisCore` capability
//! plus the Stitch `AppSource` playback bridge and cached artwork serving.

use crate::media_bridge::{
    self, MediaRegistry, OpenedPlayback, SidecarSubtitle, SubtitleLoadError,
    discover_sidecar_subtitles,
};
use crate::store::{FileHostStore, HostPrefs};
use lexis_core::api::ask::AskFilters;
use lexis_core::api::episodes::{EpisodeRef, TitleLanguage};
use lexis_core::api::library::{ApiMediaKind, Find, LibraryFilter, initial};
use lexis_core::api::live::LiveError;
use lexis_core::api::passes::tmdb_attribution;
use lexis_core::api::rows::HomeReason;
use lexis_core::api::stats::{InterestKind, LaunchSurface};
use lexis_core::api::verdicts::ApiVerdict;
use lexis_core::api::{CoreError, LexisCore};
use lexis_core::ffi::LexisStream;
use lexis_core::source::module::ChoicesState;
use lexis_core::source::{ArtKind, PlaybackState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

/// Shared application state accessed by every loopback HTTP worker thread.
pub struct AppContext {
    pub core: Arc<LexisCore>,
    pub store: Arc<FileHostStore>,
    pub media: Arc<MediaRegistry>,
    pub jitless: bool,
    /// The title the system opened the app for, until the page takes it.
    pub asked: parking_lot::Mutex<Option<Asked>>,
}

#[derive(Serialize)]
pub struct Asked {
    title_id: i64,
    play: bool,
}

impl Asked {
    /// The title of a link of the Top Shelf, none when the library lost it.
    pub fn of(core: &LexisCore, url: &str) -> Option<Self> {
        let query = parse_query(url.strip_prefix("lexis://title?")?);
        let kind = match query.get("kind")?.as_str() {
            "movie" => ApiMediaKind::Movie,
            "show" => ApiMediaKind::Show,
            _ => return None,
        };
        let (name, year) = (query.get("name")?.clone(), query.get("year")?.parse().ok()?);
        Some(Self {
            title_id: core.title_by_shelf_key(kind, name, year).ok()??.id,
            play: query.contains_key("play"),
        })
    }
}

/// Binary or JSON HTTP response emitted by the API router.
pub struct ApiResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl ApiResponse {
    pub fn json(status: u16, value: &impl Serialize) -> Self {
        let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
        Self {
            status,
            content_type: "application/json; charset=utf-8",
            headers: vec![("Cache-Control", "no-store".to_string())],
            body,
        }
    }

    pub fn ok(value: &impl Serialize) -> Self {
        Self::json(200, value)
    }

    pub fn err(status: u16, code: &str, message: impl Into<String>) -> Self {
        Self::json(
            status,
            &json!({
                "error": code,
                "message": message.into(),
            }),
        )
    }

    pub fn core_err(err: CoreError) -> Self {
        match &err {
            CoreError::NotFound { msg } => Self::err(404, "not_found", msg),
            CoreError::InvalidConfig { msg } => Self::err(400, "invalid_config", msg),
            CoreError::Unauthorized { source_id } => Self::json(
                401,
                &json!({
                    "error": "source_unauthorized",
                    "source_id": source_id,
                    "message": err.to_string(),
                }),
            ),
            CoreError::SourceUnavailable { source_id, msg } => Self::json(
                502,
                &json!({
                    "error": "source_unavailable",
                    "source_id": source_id,
                    "message": msg,
                }),
            ),
            CoreError::EmbedModelUnusable { msg } => Self::err(500, "embed_model_unusable", msg),
            CoreError::SchemaTooNew { msg } => Self::err(500, "schema_too_new", msg),
            CoreError::Storage { msg } => Self::err(500, "storage", msg),
        }
    }
}

pub(crate) const MAX_BODY_BYTES: usize = 1024 * 1024;

/// Dispatches an authenticated `/api/*` request.
pub fn dispatch(
    ctx: &Arc<AppContext>,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
    body: &[u8],
    range_header: Option<&str>,
    if_none_match: Option<&str>,
) -> ApiResponse {
    if body.len() > MAX_BODY_BYTES {
        return ApiResponse::err(413, "body_too_large", "request body exceeds 1 MiB limit");
    }
    let segs: Vec<&str> = path
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();

    match (method, segs.as_slice()) {
        ("GET", ["api", "bootstrap"]) => handle_bootstrap(ctx),
        ("GET", ["api", "home"]) => handle_home(ctx, query),
        ("POST", ["api", "home", "open"]) => match ctx.core.record_home_open() {
            Ok(()) => ApiResponse::ok(&json!({ "ok": true })),
            Err(e) => ApiResponse::core_err(e),
        },
        ("POST", ["api", "row-items"]) => handle_row_items(ctx, body),

        ("POST", ["api", "tonight", "defer"]) => handle_tonight_defer(ctx, body),
        ("POST", ["api", "tonight", "queue"]) => handle_tonight_queue(ctx, body),

        // when the evening usually ends: past it the next episode waits for a yes
        ("GET", ["api", "evening"]) => match ctx.core.evening_end(query_i32(query, "tz", 0)) {
            Ok(ends_at) => ApiResponse::ok(&json!({ "ends_at": ends_at })),
            Err(e) => ApiResponse::core_err(e),
        },
        ("GET", ["api", "queue"]) => ApiResponse::ok(&json!({
            "queue": ctx.core.queue(20).unwrap_or_default(),
        })),
        ("GET", ["api", "library"]) => handle_library(ctx, query),
        ("GET", ["api", "detail", id]) => handle_detail(ctx, id),
        ("GET", ["api", "detail", id, "more"]) => handle_detail_more(ctx, id, query),
        // held until background work settles something after `since`: a screen
        // waiting for data that lands later reads it again then, never on a timer
        ("GET", ["api", "changes"]) => ApiResponse::ok(&json!({
            "changes": ctx.core.wait_changes(
                query_i64(query, "since").unwrap_or(0) as u64,
                std::time::Duration::from_secs(25),
            ),
        })),
        ("GET", ["api", "episodes", id]) => handle_episodes(ctx, id),
        ("GET", ["api", "person"]) => handle_person(ctx, query),

        ("GET", ["api", "search"]) => handle_search(ctx, query),
        ("POST", ["api", "ask"]) => handle_ask(ctx, body),

        ("POST", ["api", "taste", "dismiss-review"]) => match ctx.core.dismiss_review() {
            Ok(()) => ApiResponse::ok(&json!({ "ok": true })),
            Err(e) => ApiResponse::core_err(e),
        },

        ("GET", ["api", "stats"]) => handle_stats(ctx, query),
        ("POST", ["api", "stats", "launch"]) => handle_stats_launch(ctx, body),
        ("POST", ["api", "stats", "interest"]) => handle_stats_interest(ctx, body),

        ("POST", ["api", "watch"]) => handle_watch(ctx, body),
        ("POST", ["api", "verdict"]) => handle_verdict(ctx, body),

        ("GET", ["api", "sources"]) => handle_sources_get(ctx),
        ("POST", ["api", "sources", "local"]) => handle_sources_local(ctx, body),
        ("POST", ["api", "sources", "jellyfin"]) => handle_sources_jellyfin(ctx, body),
        ("POST", ["api", "sources", "add"]) => handle_sources_add(ctx, body),
        ("POST", ["api", "sources", "plex", "pin"]) => handle_plex_pin(ctx),
        ("POST", ["api", "sources", "plex", "poll"]) => handle_plex_poll(ctx, body),
        ("POST", ["api", "sources", "plex", "choose"]) => handle_plex_choose(ctx, body),
        ("POST", ["api", "sources", "plex", "cancel"]) => handle_plex_cancel(ctx, body),
        #[cfg(all(feature = "stitch", any(target_os = "macos", target_os = "ios")))]
        ("POST", ["api", "open"]) => handle_open(body),
        ("POST", ["api", "sources", "scan"]) => handle_sources_scan(ctx, body),
        ("POST", ["api", "sources", "catch-up"]) => {
            ApiResponse::ok(&json!({ "library": ctx.core.catch_up() }))
        }
        ("DELETE", ["api", "sources", id]) => handle_sources_delete(ctx, id),

        ("POST", ["api", "tmdb-key"]) => handle_tmdb_key(ctx, body),
        ("POST", ["api", "embeddings", "download"]) => handle_embeddings_download(ctx, body),

        ("GET", ["api", "prefs"]) => handle_prefs_get(ctx),
        ("POST", ["api", "prefs"]) => handle_prefs_post(ctx, body),

        ("POST", ["api", "language"]) => handle_language(ctx, body),

        ("GET", ["api", "live"]) => match ctx.core.live_channels(query_bool(query, "wait")) {
            Ok(list) => ApiResponse::ok(&list),
            Err(e) => ApiResponse::core_err(e),
        },
        ("GET", ["api", "live", "list"]) => match ctx.core.live_source() {
            Ok(source) => ApiResponse::ok(&source),
            Err(e) => ApiResponse::core_err(e),
        },
        ("POST", ["api", "live", "list"]) => handle_live_source(ctx, body),
        ("DELETE", ["api", "live", "list"]) => {
            ctx.core.forget_live_source();
            ApiResponse::ok(&json!({ "ok": true }))
        }
        ("GET", ["api", "live", "guide"]) => handle_live_guide(ctx, query),
        ("GET", ["api", "live", "find"]) => {
            let words = query.get("q").map_or("", String::as_str);
            ApiResponse::ok(&ctx.core.find_live(words))
        }
        ("GET", ["api", "live", id]) => handle_live_programmes(ctx, id),
        ("POST", ["api", "live", id, "favourite"]) => handle_live_favourite(ctx, id, body),
        ("POST", ["api", "live", id, "play"]) => handle_live_play(ctx, id, body),
        ("POST", ["api", "live", id, "watched"]) => handle_live_watched(ctx, id),

        ("GET", ["api", "artwork", "programme", channel, start]) => {
            handle_programme_artwork(ctx, channel, start, if_none_match)
        }
        ("GET", ["api", "artwork", kind, id]) => handle_artwork(ctx, kind, id, if_none_match),

        ("POST", ["api", "play"]) => handle_play(ctx, body),
        ("POST", ["api", "trailer", id]) => handle_trailer(ctx, id),
        ("GET", ["api", "skip", file]) => handle_skip(ctx, file),
        ("POST", ["api", "skip", file]) => handle_credits_seen(ctx, file, body),
        // a picture of a film, as a JPEG: how many lines of text it shows above its subtitles
        #[cfg(target_vendor = "apple")]
        ("POST", ["api", "text-lines"]) => {
            ApiResponse::ok(&json!({ "lines": crate::text::raised_lines(body) }))
        }
        ("GET", ["api", "play", session_id, "stats"]) => handle_play_stats(ctx, session_id),
        #[cfg(target_os = "ios")]
        ("POST", ["api", "brightness"]) => handle_brightness(body),
        #[cfg(target_os = "ios")]
        ("POST", ["api", "volume"]) => handle_volume(body),
        ("POST", ["api", "stop"]) => handle_stop(ctx, body),
        ("GET", ["api", "media", session_id]) => handle_media_range(ctx, session_id, range_header),
        ("GET", ["api", "subtitles", session_id, idx_str]) => {
            handle_subtitle(ctx, session_id, idx_str)
        }

        _ => ApiResponse::err(404, "not_found", format!("unknown route: {method} {path}")),
    }
}

fn parse_body<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, ApiResponse> {
    let slice = if body.is_empty() { b"{}" } else { body };
    serde_json::from_slice(slice)
        .map_err(|e| ApiResponse::err(400, "invalid_json", format!("malformed JSON body: {e}")))
}

fn parse_i64(s: &str, name: &str) -> Result<i64, ApiResponse> {
    s.parse::<i64>()
        .map_err(|_| ApiResponse::err(400, "invalid_param", format!("invalid {name}: {s}")))
}

fn query_i32(query: &HashMap<String, String>, key: &str, default: i32) -> i32 {
    query
        .get(key)
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(default)
}

fn query_u32(query: &HashMap<String, String>, key: &str, default: u32) -> u32 {
    query
        .get(key)
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(default)
}

fn query_i64(query: &HashMap<String, String>, key: &str) -> Option<i64> {
    query.get(key).and_then(|v| v.parse::<i64>().ok())
}

fn query_bool(query: &HashMap<String, String>, key: &str) -> bool {
    matches!(
        query.get(key).map(String::as_str),
        Some("1" | "true" | "yes")
    )
}

fn parse_media_kind(raw: &str) -> Option<ApiMediaKind> {
    match raw.to_ascii_lowercase().as_str() {
        "movie" | "movies" => Some(ApiMediaKind::Movie),
        "show" | "shows" | "series" => Some(ApiMediaKind::Show),
        _ => None,
    }
}

fn handle_bootstrap(ctx: &Arc<AppContext>) -> ApiResponse {
    let prefs = ctx.store.load_prefs();
    let sources = ctx.core.list_sources();
    let source_modules = ctx.core.source_modules();
    let pass_progress = ctx.core.pass_progress().unwrap_or_default();
    let pass_run = ctx.core.pass_now();
    let scan_progress = ctx.core.current_scan();
    let encoder = ctx.core.encoder().unwrap_or_default();
    let step_aside_reach = ctx
        .core
        .step_aside_reach()
        .unwrap_or_else(|_| "default".to_string());
    let tonight_passes = ctx.core.tonight_passes().unwrap_or(3);
    let movies_count = ctx
        .core
        .count_titles(ApiMediaKind::Movie, LibraryFilter::default())
        .unwrap_or(0);
    let shows_count = ctx
        .core
        .count_titles(ApiMediaKind::Show, LibraryFilter::default())
        .unwrap_or(0);

    ApiResponse::ok(&json!({
        "version": env!("CARGO_PKG_VERSION"),
        "language": prefs.language,
        "asked": ctx.asked.lock().take(),
        "prefs": prefs,
        "step_aside_reach": step_aside_reach,
        "tonight_passes": tonight_passes,
        "sources": sources,
        "source_modules": source_modules,
        "has_tmdb_key": ctx.core.has_tmdb_key(),
        "encoder": encoder,
        "pass_progress": pass_progress,
        "pass_run": pass_run,
        "scan_progress": scan_progress,
        "library": ctx.core.library_at(),
        "live": ctx.core.has_live(),
        "queued_writes": ctx.core.queued_writes(),
        "counts": {
            "movies": movies_count,
            "shows": shows_count,
        },
        "tmdb_attribution": tmdb_attribution(),
        "health": {
            "ok": true,
            "active_playback": ctx.media.has_active(),
        },
        "capabilities": {
            "stitch": cfg!(feature = "stitch"),
            "jitless": ctx.jitless,
            "app_source": cfg!(feature = "stitch"),
            "browser": cfg!(all(feature = "stitch", any(target_os = "macos", target_os = "ios"))),
            // the system's own, which the engine stands over a search field
            "search_bar": cfg!(target_os = "tvos"),
        }
    }))
}

fn handle_home(ctx: &Arc<AppContext>, query: &HashMap<String, String>) -> ApiResponse {
    let tz = query_i32(query, "tz", 0);
    let kind = query.get("kind").and_then(|k| parse_media_kind(k));
    // read before what it covers, so a screen holding it re-reads after any later change
    let changes = ctx.core.changes();
    let scan_changes = ctx.core.current_scan().map(|_| changes);
    let until = ctx.core.tonight_until(tz);
    let rows = match ctx.core.browse_rows(kind, tz) {
        Ok(r) => r,
        Err(e) => return ApiResponse::core_err(e),
    };
    let tonight = ctx.core.tonight(tz).ok().flatten();
    // one past the lane tells whether opening it shows more
    let mut queue = ctx.core.queue(21).unwrap_or_default();
    let queue_more = queue.len() > 20;
    queue.truncate(20);
    let review = ctx.core.evening_review(tz).unwrap_or_default();

    ApiResponse::ok(&json!({
        "changes": changes,
        "scan_changes": scan_changes,
        "rows": rows,
        "tonight": tonight,
        "until": until,
        "queue": queue,
        "queue_more": queue_more,
        "review": review,
        "artwork_settled": ctx.core.artwork_settled(),
    }))
}

#[derive(Deserialize)]
struct RowItemsRequest {
    reason: HomeReason,
    #[serde(default)]
    tz_offset_secs: i32,
}

fn handle_row_items(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: RowItemsRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    match ctx.core.row_items(req.reason, req.tz_offset_secs) {
        Ok(items) => ApiResponse::ok(&json!({ "items": items })),
        Err(e) => ApiResponse::core_err(e),
    }
}

#[derive(Deserialize)]
struct DeferRequest {
    title_id: i64,
    #[serde(default)]
    tz_offset_secs: i32,
}

fn handle_tonight_defer(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: DeferRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    match ctx.core.tonight_defer(req.title_id, req.tz_offset_secs) {
        Ok(trio) => ApiResponse::ok(&json!({ "trio": trio })),
        Err(e) => ApiResponse::core_err(e),
    }
}

#[derive(Deserialize)]
struct QueueTonightRequest {
    title_id: i64,
}

fn handle_tonight_queue(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: QueueTonightRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    match ctx.core.queue_tonight(req.title_id) {
        Ok(()) => ApiResponse::ok(&json!({ "ok": true })),
        Err(e) => ApiResponse::core_err(e),
    }
}

/// One page of what the viewer feels like, and with the first one what they can ask for.
fn handle_library(ctx: &Arc<AppContext>, query: &HashMap<String, String>) -> ApiResponse {
    let asked = |key: &str| query.get(key).filter(|s| !s.is_empty()).cloned();
    let kind = query.get("kind").and_then(|k| parse_media_kind(k));
    let find = Find {
        kind: kind.map(Into::into),
        genre: asked("genre"),
        mood: asked("mood"),
        initial: query.get("initial").and_then(|s| initial(s)),
        unwatched: query_bool(query, "unwatched"),
        max_minutes: query.get("max_minutes").and_then(|v| v.parse().ok()),
    };
    let offset = query_u32(query, "offset", 0);
    let limit = query_u32(query, "limit", 60).min(500);

    // Take the cursor before checking the scan and reading the first page. Even
    // a scan ending between these steps will wake an empty grid.
    let scan_changes = if offset == 0 {
        let changes = ctx.core.changes();
        ctx.core.current_scan().map(|_| changes)
    } else {
        None
    };
    let (total, items) = match ctx.core.find(&find, offset, limit) {
        Ok(found) => found,
        Err(e) => return ApiResponse::core_err(e),
    };
    let mut page = json!({ "scan_changes": scan_changes, "total": total, "items": items });
    if let (0, Some(kind)) = (offset, kind) {
        let genres = ctx.core.library_facets(kind).map(|f| f.genres);
        page["genres"] = json!(genres.unwrap_or_default());
        let moods = ctx.core.moods().unwrap_or_default();
        page["moods"] = moods.into_iter().map(|m| m.key).collect();
    }
    ApiResponse::ok(&page)
}

fn handle_detail(ctx: &Arc<AppContext>, id_str: &str) -> ApiResponse {
    let title_id = match parse_i64(id_str, "title_id") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    // read before what it covers, so a change landing meanwhile has the page read again
    let changes = ctx.core.changes();
    let item = match ctx.core.title_item(title_id) {
        Ok(Some(item)) => item,
        Ok(None) => {
            return ApiResponse::err(404, "not_found", format!("title {title_id} not found"));
        }
        Err(e) => return ApiResponse::core_err(e),
    };
    let detail = match ctx.core.title_detail(title_id) {
        Ok(d) => d,
        Err(e) => return ApiResponse::core_err(e),
    };
    let episodes = if item.kind == ApiMediaKind::Show {
        ctx.core.episodes(title_id).unwrap_or_default()
    } else {
        Vec::new()
    };
    let (up_next, left_at) = if item.kind == ApiMediaKind::Show {
        (
            ctx.core.up_next(title_id).ok().flatten(),
            ctx.core.last_watched(title_id).ok().flatten(),
        )
    } else {
        (None, None)
    };
    let after_this = ctx.core.after_this(title_id).ok().flatten();
    let evidence = ctx.core.title_evidence(title_id).ok().flatten();
    let similar = ctx.core.similar_titles(title_id).unwrap_or_default();
    let taste = ctx.core.title_taste(title_id).ok().flatten();
    let learning = ctx.core.learn_title(title_id);
    let trailer = ctx.core.has_trailer(title_id).unwrap_or(false);
    if trailer && !ctx.media.has_active() {
        ctx.core.prepare_trailer(title_id);
    }

    ApiResponse::ok(&json!({
        "changes": changes,
        "item": item,
        "detail": detail,
        "episodes": episodes,
        "up_next": up_next,
        "left_at": left_at,
        "after_this": after_this,
        "evidence": evidence,
        "similar": similar,
        "taste": taste,
        // more is on its way: the page reads the title again once the count moves
        "pending": learning,
        "trailer": trailer,
    }))
}

fn handle_detail_more(
    ctx: &Arc<AppContext>,
    id_str: &str,
    query: &HashMap<String, String>,
) -> ApiResponse {
    let title_id = match parse_i64(id_str, "title_id") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let rail = query
        .get("rail")
        .or_else(|| query.get("kind"))
        .map(String::as_str)
        .unwrap_or("similar");
    let media_kind = query
        .get("media_kind")
        .and_then(|k| parse_media_kind(k))
        .or_else(|| ctx.core.title_item(title_id).ok().flatten().map(|i| i.kind))
        .unwrap_or(ApiMediaKind::Movie);
    let res = match rail {
        "genre" => ctx.core.same_genre(title_id, media_kind),
        "cast" => ctx.core.same_cast(title_id, media_kind),
        "saga" => ctx.core.same_saga(title_id, media_kind),
        _ => ctx.core.similar_titles(title_id),
    };
    match res {
        Ok(items) => ApiResponse::ok(&json!({ "items": items })),
        Err(e) => ApiResponse::core_err(e),
    }
}

fn handle_episodes(ctx: &Arc<AppContext>, id_str: &str) -> ApiResponse {
    let title_id = match parse_i64(id_str, "title_id") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let episodes = match ctx.core.episodes(title_id) {
        Ok(e) => e,
        Err(e) => return ApiResponse::core_err(e),
    };
    let up_next = ctx.core.up_next(title_id).ok().flatten();
    ApiResponse::ok(&json!({
        "episodes": episodes,
        "up_next": up_next,
    }))
}

fn handle_person(ctx: &Arc<AppContext>, query: &HashMap<String, String>) -> ApiResponse {
    let Some(name) = query.get("name").filter(|s| !s.is_empty()) else {
        return ApiResponse::err(400, "missing_param", "missing person name");
    };
    match ctx.core.person_detail(name.clone()) {
        Ok(detail) => ApiResponse::ok(&detail),
        Err(e) => ApiResponse::core_err(e),
    }
}

fn handle_search(ctx: &Arc<AppContext>, query: &HashMap<String, String>) -> ApiResponse {
    let q = query.get("q").cloned().unwrap_or_default();
    let limit = query_u32(query, "limit", 50).min(200);
    match ctx.core.search(q, limit) {
        Ok(results) => ApiResponse::ok(&results),
        Err(e) => ApiResponse::core_err(e),
    }
}

#[derive(Deserialize)]
struct AskRequest {
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    filters: Option<AskFilters>,
    #[serde(default)]
    tz_offset_secs: i32,
}

fn handle_ask(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: AskRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let result = if let Some(filters) = req.filters {
        ctx.core.ask_with(filters, req.tz_offset_secs)
    } else {
        ctx.core
            .ask(req.query.unwrap_or_default(), req.tz_offset_secs)
    };
    match result {
        Ok(res) => ApiResponse::ok(&res),
        Err(e) => ApiResponse::core_err(e),
    }
}

fn handle_stats(ctx: &Arc<AppContext>, query: &HashMap<String, String>) -> ApiResponse {
    let days = query_u32(query, "days", 30).min(90);
    let tz = query_i32(query, "tz", 0);
    match ctx.core.reco_stats(days, tz) {
        Ok(stats) => ApiResponse::ok(&stats),
        Err(e) => ApiResponse::core_err(e),
    }
}

#[derive(Deserialize)]
struct LaunchRequest {
    title_id: i64,
    surface: LaunchSurface,
}

fn handle_stats_launch(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: LaunchRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    match ctx.core.record_launch(req.title_id, req.surface) {
        Ok(()) => ApiResponse::ok(&json!({ "ok": true })),
        Err(e) => ApiResponse::core_err(e),
    }
}

#[derive(Deserialize)]
struct InterestRequest {
    title_id: i64,
    kind: InterestKind,
}

fn handle_stats_interest(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: InterestRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    match ctx.core.record_interest(req.title_id, req.kind) {
        Ok(()) => ApiResponse::ok(&json!({ "ok": true })),
        Err(e) => ApiResponse::core_err(e),
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum WatchRequest {
    Report {
        session_id: Option<String>,
        file_id: i64,
        position_secs: f64,
        duration_secs: f64,
        #[serde(default = "default_playing")]
        state: PlaybackState,
    },
    MarkWatched {
        title_id: i64,
        watched: bool,
    },
    MarkEpisodesWatched {
        file_ids: Vec<i64>,
        watched: bool,
    },
    DismissResume {
        title_id: i64,
        dismissed: bool,
    },
    Watchlist {
        title_id: i64,
        on: bool,
    },
}

fn default_playing() -> PlaybackState {
    PlaybackState::Playing
}

fn handle_watch(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: WatchRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let res = match req {
        WatchRequest::Report {
            session_id,
            file_id,
            position_secs,
            duration_secs,
            state,
        } => {
            let _transition = ctx.media.transition.lock();
            if session_id.is_some_and(|id| !ctx.media.hears(&id, file_id)) {
                return ApiResponse::ok(&json!({ "ok": false }));
            }
            ctx.core
                .report_playback(file_id, position_secs, duration_secs, state)
        }
        WatchRequest::MarkWatched { title_id, watched } => ctx.core.mark_watched(title_id, watched),
        WatchRequest::MarkEpisodesWatched { file_ids, watched } => {
            ctx.core.mark_episodes_watched(file_ids, watched)
        }
        WatchRequest::DismissResume {
            title_id,
            dismissed,
        } => ctx.core.dismiss_resume(title_id, dismissed),
        WatchRequest::Watchlist { title_id, on } => ctx.core.set_watchlist(title_id, on),
    };
    match res {
        Ok(()) => ApiResponse::ok(&json!({ "ok": true })),
        Err(e) => ApiResponse::core_err(e),
    }
}

#[derive(Deserialize)]
struct VerdictRequest {
    title_id: i64,
    verdict: Option<ApiVerdict>,
}

fn handle_verdict(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: VerdictRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    match ctx.core.set_verdict(req.title_id, req.verdict) {
        Ok(()) => ApiResponse::ok(&json!({ "ok": true })),
        Err(e) => ApiResponse::core_err(e),
    }
}

fn handle_sources_get(ctx: &Arc<AppContext>) -> ApiResponse {
    let changes = ctx.core.changes();
    ApiResponse::ok(&json!({
        "changes": changes,
        "sources": ctx.core.list_sources(),
        "modules": ctx.core.source_modules(),
        "scan_progress": ctx.core.current_scan(),
        "pass_progress": ctx.core.pass_progress().unwrap_or_default(),
        "pass_run": ctx.core.pass_now(),
        "has_tmdb_key": ctx.core.has_tmdb_key(),
        "encoder": ctx.core.encoder().unwrap_or_default(),
        "queued_writes": ctx.core.queued_writes(),
    }))
}

#[derive(Deserialize)]
struct AddLocalRequest {
    #[serde(alias = "path")]
    root: String,
    #[serde(default)]
    scan: bool,
}

fn handle_sources_local(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: AddLocalRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let mut values = HashMap::new();
    values.insert("root".to_string(), req.root);
    let id = match ctx.core.add_source("local".to_string(), values) {
        Ok(id) => id,
        Err(e) => return ApiResponse::core_err(e),
    };
    if req.scan {
        ctx.core.scan_and_start_pass(false);
    }
    ApiResponse::ok(&json!({
        "id": id,
        "sources": ctx.core.list_sources(),
    }))
}

/// `api_key`, when given, signs in in place of `password`.
#[derive(Deserialize)]
struct AddJellyfinRequest {
    server_url: String,
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    scan: bool,
}

fn handle_sources_jellyfin(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: AddJellyfinRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let id = match ctx.core.add_jellyfin_source(
        req.server_url,
        req.username,
        req.password,
        req.api_key,
        req.name,
    ) {
        Ok(id) => id,
        Err(e) => return ApiResponse::core_err(e),
    };
    if req.scan {
        ctx.core.scan_and_start_pass(false);
    }
    ApiResponse::ok(&json!({
        "id": id,
        "sources": ctx.core.list_sources(),
    }))
}

#[derive(Deserialize)]
struct AddSourceRequest {
    module: String,
    values: HashMap<String, String>,
}

fn handle_sources_add(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: AddSourceRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    match ctx.core.add_source(req.module, req.values) {
        Ok(id) => ApiResponse::ok(&json!({
            "id": id,
            "sources": ctx.core.list_sources(),
        })),
        Err(e) => ApiResponse::core_err(e),
    }
}

fn handle_plex_pin(ctx: &Arc<AppContext>) -> ApiResponse {
    match ctx.core.link_start("plex".to_string()) {
        Ok(link) => ApiResponse::ok(&json!({
            "code": link.code,
            "handle": link.handle,
            "qr": qr(&link.page),
            "page": link.page,
        })),
        Err(e) => ApiResponse::core_err(e),
    }
}

/// `text` as a QR code: its side in modules, and the dark ones as one SVG path, a run of a row at
/// a time. None when it holds no such text.
fn qr(text: &str) -> Option<serde_json::Value> {
    use std::fmt::Write;
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Low).ok()?;
    let size = code.size();
    let mut path = String::new();
    for y in 0..size {
        let mut x = 0;
        while x < size {
            let run = (x..size).take_while(|&x| code.get_module(x, y)).count() as i32;
            if run > 0 {
                let _ = write!(path, "M{x} {y}h{run}v1h-{run}z");
            }
            x += run + 1;
        }
    }
    Some(json!({ "size": size, "path": path }))
}

/// Shows a page in the system's browser.
#[cfg(all(feature = "stitch", any(target_os = "macos", target_os = "ios")))]
fn handle_open(body: &[u8]) -> ApiResponse {
    #[derive(Deserialize)]
    struct Open {
        page: String,
    }
    let Open { page } = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if !page.starts_with("https://") {
        return ApiResponse::err(400, "invalid_request", "not a page of the web");
    }
    stitch_sdk::window::WindowApp::post(move || {
        let _ = stitch_sdk::window::Shell::open_external(&page);
    });
    ApiResponse::ok(&json!({ "ok": true }))
}

#[derive(Deserialize)]
struct HandleRequest {
    handle: String,
}

fn handle_plex_poll(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: HandleRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let state = match ctx.core.link_poll_once(&req.handle) {
        Ok(s) => s,
        Err(e) => return ApiResponse::core_err(e),
    };
    if state == lexis_core::source::module::LinkState::Linked {
        match ctx.core.link_choices_poll(&req.handle) {
            Ok(ChoicesState::Probing) => ApiResponse::ok(&json!({
                "state": state,
                "choices_ready": false,
                "choices": [],
            })),
            Ok(ChoicesState::Ready { choices }) => ApiResponse::ok(&json!({
                "state": state,
                "choices_ready": true,
                "choices": choices,
            })),
            Err(e) => ApiResponse::core_err(e),
        }
    } else {
        ApiResponse::ok(&json!({
            "state": state,
            "choices_ready": false,
            "choices": [],
        }))
    }
}

#[derive(Deserialize)]
struct PlexChooseRequest {
    handle: String,
    choice_id: String,
    name: String,
}

fn handle_plex_choose(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: PlexChooseRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    match ctx
        .core
        .add_from_choice(req.handle, req.choice_id, req.name)
    {
        Ok(id) => {
            ctx.core.scan_and_start_pass(false);
            ApiResponse::ok(&json!({
                "id": id,
                "sources": ctx.core.list_sources(),
            }))
        }
        Err(e) => ApiResponse::core_err(e),
    }
}

fn handle_plex_cancel(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: HandleRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    ctx.core.link_cancel(req.handle);
    ApiResponse::ok(&json!({ "ok": true }))
}

fn handle_sources_delete(ctx: &Arc<AppContext>, id: &str) -> ApiResponse {
    let decoded = percent_decode(id);
    match ctx.core.remove_source(decoded) {
        Ok(removed) => ApiResponse::ok(&json!({
            "removed": removed,
            "sources": ctx.core.list_sources(),
        })),
        Err(e) => ApiResponse::core_err(e),
    }
}

#[derive(Deserialize, Default)]
struct ScanRequest {
    #[serde(default)]
    full: bool,
}

fn handle_sources_scan(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: ScanRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    ctx.core.scan_and_start_pass(req.full);
    ApiResponse::ok(&json!({
        "started": true,
        "scan_progress": ctx.core.current_scan(),
    }))
}

#[derive(Deserialize)]
struct TmdbKeyRequest {
    key: String,
}

fn handle_tmdb_key(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: TmdbKeyRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if req.key.trim().is_empty() {
        ctx.core.clear_tmdb_key();
        return ApiResponse::ok(&json!({ "has_tmdb_key": false }));
    }
    match ctx.core.set_tmdb_key(req.key) {
        Ok(()) => {
            ctx.core.start_pass();
            ApiResponse::ok(&json!({ "has_tmdb_key": ctx.core.has_tmdb_key() }))
        }
        Err(e) => ApiResponse::core_err(e),
    }
}

#[derive(Deserialize, Default)]
struct EmbeddingsRequest {
    #[serde(default)]
    model: Option<String>,
}

fn handle_embeddings_download(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: EmbeddingsRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if let Some(model) = req.model
        && let Err(e) = ctx.core.set_encoder(model)
    {
        return ApiResponse::core_err(e);
    }
    ctx.core.start_pass();
    ApiResponse::ok(&json!({
        "encoder": ctx.core.encoder().unwrap_or_default(),
        "pass_run": ctx.core.pass_now(),
        "pass_progress": ctx.core.pass_progress().unwrap_or_default(),
    }))
}

fn handle_prefs_get(ctx: &Arc<AppContext>) -> ApiResponse {
    let prefs = ctx.store.load_prefs();
    ApiResponse::ok(&json!({
        "prefs": prefs,
        "step_aside_reach": ctx.core.step_aside_reach().unwrap_or_else(|_| "default".to_string()),
        "tonight_passes": ctx.core.tonight_passes().unwrap_or(3),
    }))
}

#[derive(Deserialize, Default)]
struct PrefsPatch {
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    subtitles_enabled: Option<bool>,
    #[serde(default)]
    preferred_audio_lang: Option<String>,
    #[serde(default)]
    preferred_subtitle_lang: Option<String>,
    #[serde(default)]
    autoplay_next: Option<bool>,
    #[serde(default)]
    skip_intro: Option<bool>,
    #[serde(default)]
    dolby_vision: Option<bool>,
    #[serde(default)]
    hide_spoilers: Option<bool>,
    #[serde(default)]
    player: Option<serde_json::Map<String, Value>>,
    #[serde(default)]
    step_aside_reach: Option<String>,
    #[serde(default)]
    tonight_passes: Option<u32>,
}

fn handle_prefs_post(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let patch: PrefsPatch = match parse_body(body) {
        Ok(p) => p,
        Err(resp) => return resp,
    };
    let mut prefs: HostPrefs = ctx.store.load_prefs();
    if let Some(lang) = patch.language {
        if !matches!(lang.as_str(), "system" | "en" | "fr") {
            return ApiResponse::err(
                400,
                "invalid_language",
                "supported languages: system, en, fr",
            );
        }
        prefs.language = lang;
    }
    if let Some(v) = patch.subtitles_enabled {
        prefs.subtitles_enabled = v;
    }
    if let Some(v) = patch.preferred_audio_lang {
        prefs.preferred_audio_lang = v;
    }
    if let Some(v) = patch.preferred_subtitle_lang {
        prefs.preferred_subtitle_lang = v;
    }
    if let Some(v) = patch.autoplay_next {
        prefs.autoplay_next = v;
    }
    if let Some(v) = patch.skip_intro {
        prefs.skip_intro = v;
    }
    if let Some(v) = patch.dolby_vision {
        prefs.dolby_vision = v;
    }
    if let Some(v) = patch.hide_spoilers {
        prefs.hide_spoilers = v;
    }
    if let Some(v) = patch.player {
        prefs.player = v;
    }
    if let Some(reach) = patch.step_aside_reach
        && let Err(e) = ctx.core.set_step_aside_reach(reach)
    {
        return ApiResponse::core_err(e);
    }
    if let Some(passes) = patch.tonight_passes
        && let Err(e) = ctx.core.set_tonight_passes(passes)
    {
        return ApiResponse::core_err(e);
    }
    ctx.store.save_prefs(&prefs);
    handle_prefs_get(ctx)
}

#[derive(Deserialize)]
struct LanguageChoice {
    title_id: i64,
    #[serde(default)]
    audio: Option<String>,
    /// `off` for no subtitles.
    #[serde(default)]
    subtitle: Option<String>,
}

/// What is heard or read, chosen in the player: the title keeps it, and a film makes its language the
/// general preference.
fn handle_language(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let LanguageChoice {
        title_id,
        audio,
        subtitle,
    } = match parse_body(body) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let film = match ctx.core.title_item(title_id) {
        Ok(item) => item.is_some_and(|i| i.kind == ApiMediaKind::Movie),
        Err(e) => return ApiResponse::core_err(e),
    };
    let choice = TitleLanguage { audio, subtitle };
    if let Err(e) = ctx.core.set_title_language(title_id, &choice) {
        return ApiResponse::core_err(e);
    }
    if film {
        let mut prefs = ctx.store.load_prefs();
        if let Some(v) = choice.audio {
            prefs.preferred_audio_lang = v;
        }
        if let Some(v) = choice.subtitle {
            prefs.subtitles_enabled = v != "off";
            // which of a film's tracks it is says nothing of another title's
            prefs.preferred_subtitle_lang = v.split(' ').next().unwrap_or_default().to_string();
        }
        ctx.store.save_prefs(&prefs);
    }
    ApiResponse::ok(&json!({ "ok": true }))
}

const DRAWING: &str = "image/svg+xml";

/// Whether an image is an SVG one, by its first bytes.
fn is_drawing(path: &Path) -> bool {
    let mut head = Vec::new();
    let read = fs::File::open(path).and_then(|file| file.take(64).read_to_end(&mut head));
    let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&head);
    read.is_ok() && head.trim_ascii_start().starts_with(b"<")
}

fn handle_artwork(
    ctx: &Arc<AppContext>,
    kind_str: &str,
    id_str: &str,
    if_none_match: Option<&str>,
) -> ApiResponse {
    let kind = match kind_str {
        "poster" => ArtKind::Poster,
        "backdrop" => ArtKind::Backdrop,
        "thumb" => ArtKind::Thumb,
        "logo" => ArtKind::Logo,
        "face" => ArtKind::Face,
        "still" => ArtKind::Still,
        "channel" => ArtKind::Channel,
        _ => {
            return ApiResponse::err(
                404,
                "invalid_artwork_kind",
                format!("unknown artwork kind: {kind_str}"),
            );
        }
    };
    let id = match parse_i64(id_str, "artwork_id") {
        Ok(id) => id,
        Err(resp) => return resp,
    };

    serve_artwork(ctx, ctx.core.artwork_file(id, kind), if_none_match)
}

fn handle_programme_artwork(
    ctx: &Arc<AppContext>,
    channel: &str,
    start: &str,
    if_none_match: Option<&str>,
) -> ApiResponse {
    match (parse_i64(channel, "channel"), parse_i64(start, "start")) {
        (Ok(channel), Ok(start)) => {
            let found = ctx.core.programme_artwork(channel, start);
            serve_artwork(ctx, found, if_none_match)
        }
        (Err(resp), _) | (_, Err(resp)) => resp,
    }
}

fn serve_artwork(
    ctx: &Arc<AppContext>,
    found: Result<Option<String>, CoreError>,
    if_none_match: Option<&str>,
) -> ApiResponse {
    let path_str = match found {
        Ok(Some(p)) => p,
        Ok(None) => return ApiResponse::err(404, "artwork_missing", "no artwork available"),
        Err(e) => return ApiResponse::core_err(e),
    };

    // Bounded path safety: ensure resolved file strictly lives inside `cache_dir/artwork`.
    let cache_root = match fs::canonicalize(ctx.core.artwork_cache_dir()) {
        Ok(p) => p,
        Err(_) => return ApiResponse::err(404, "artwork_missing", "artwork cache missing"),
    };
    let resolved = match fs::canonicalize(Path::new(&path_str)) {
        Ok(p) if p.starts_with(&cache_root) => p,
        _ => return ApiResponse::err(403, "invalid_path", "artwork path outside cache"),
    };
    let content_type = match resolved.extension().and_then(|e| e.to_str()) {
        // a page takes any other image for what its bytes are, but not a drawing
        Some("png") if is_drawing(&resolved) => DRAWING,
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    };
    // Artwork is rewritten in place on refresh, so the validator comes from the
    // file's length and mtime: a match costs one stat and no read.
    let etag = match fs::metadata(&resolved) {
        Ok(meta) => {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            // and from its type, which a page keeps with an answer it has
            let drawing = if content_type == DRAWING { "-svg" } else { "" };
            format!("\"{:x}-{mtime:x}{drawing}\"", meta.len())
        }
        Err(_) => return ApiResponse::err(404, "artwork_missing", "artwork unreadable"),
    };
    let mut headers = vec![
        ("ETag", etag.clone()),
        ("Cache-Control", "no-cache".to_string()),
    ];
    if content_type == DRAWING {
        // a drawing opened as a page could run its scripts as the app
        let policy = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox";
        headers.push(("Content-Security-Policy", policy.to_string()));
    }
    if if_none_match.is_some_and(|v| {
        v.split(',')
            .any(|t| t.trim().trim_start_matches("W/") == etag)
    }) {
        return ApiResponse {
            status: 304,
            content_type,
            headers,
            body: Vec::new(),
        };
    }
    let bytes = match fs::read(&resolved) {
        Ok(b) => b,
        Err(_) => return ApiResponse::err(404, "artwork_missing", "artwork unreadable"),
    };
    ApiResponse {
        status: 200,
        content_type,
        headers,
        body: bytes,
    }
}

#[derive(Deserialize)]
struct PlayRequest {
    #[serde(default, alias = "title_id")]
    item_id: Option<i64>,
    #[serde(default)]
    file_id: Option<i64>,
    #[serde(default)]
    media_part_index: Option<usize>,
}

/// Where a file's intro, recap and credits run. The player asks as it opens the file, and its film waits for none of it.
fn handle_skip(ctx: &Arc<AppContext>, file: &str) -> ApiResponse {
    match parse_i64(file, "file_id").map(|file| ctx.core.skip_marks(file)) {
        Ok(Ok(marks)) => ApiResponse::ok(&marks),
        Ok(Err(e)) => ApiResponse::core_err(e),
        Err(resp) => resp,
    }
}

/// The player saw a file's credits begin: `skip_marks` has them from here on.
fn handle_credits_seen(ctx: &Arc<AppContext>, file: &str, body: &[u8]) -> ApiResponse {
    #[derive(Deserialize)]
    struct Seen {
        start_secs: f64,
        end_secs: f64,
    }
    match (parse_i64(file, "file_id"), parse_body(body)) {
        (
            Ok(file),
            Ok(Seen {
                start_secs,
                end_secs,
            }),
        ) => {
            ctx.core.credits_seen(file, start_secs, end_secs);
            ApiResponse::ok(&json!({}))
        }
        (Err(resp), _) | (_, Err(resp)) => resp,
    }
}

/// Has background disk and network work stand aside and opens the session `stream` feeds. One that
/// fails lets that work go on, unless another session still plays.
fn start_session(
    ctx: &Arc<AppContext>,
    title_id: i64,
    file_id: Option<i64>,
    stream: impl FnOnce() -> Result<LexisStream, CoreError>,
    subtitles: Vec<SidecarSubtitle>,
    hdr10: bool,
) -> Result<OpenedPlayback, ApiResponse> {
    ctx.core.pause_scan(true);
    ctx.core.pause_pass(true);
    ctx.core.pause_artwork(true);
    let opened = stream().map_err(ApiResponse::core_err).and_then(|stream| {
        (ctx.media)
            .open(title_id, file_id, stream, subtitles, hdr10)
            .map_err(|msg| ApiResponse::err(500, "stream_register_failed", msg))
    });
    if opened.is_err() && !ctx.media.has_active() {
        ctx.core.playback_ended();
    }
    opened
}

fn handle_trailer(ctx: &Arc<AppContext>, id_str: &str) -> ApiResponse {
    let title_id = match parse_i64(id_str, "title_id") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    ctx.media.supersede(None);
    let _transition = ctx.media.transition.lock();
    let stream = || ctx.core.open_trailer(title_id);
    let opened = match start_session(ctx, title_id, None, stream, Vec::new(), false) {
        Ok(opened) => opened,
        Err(resp) => return resp,
    };
    let item = ctx.core.title_item(title_id).ok().flatten();
    ApiResponse::ok(&json!({
        "url": opened.url,
        "session_id": opened.session_id,
        "file_size": opened.file_size,
        "is_stitch_source": opened.is_stitch_source,
        "title_id": title_id,
        "file_id": null,
        "title": item.map(|i| i.name),
        "subtitle": null,
        "duration_ms": 0,
        "resume_ms": 0,
        "next_episode": null,
        "media": null,
    }))
}

/// The answer for a session of no file: nothing is reported on it.
fn unfiled(opened: Result<OpenedPlayback, ApiResponse>) -> ApiResponse {
    match opened {
        Ok(opened) => ApiResponse::ok(&json!({
            "url": opened.url,
            "session_id": opened.session_id,
            "is_stitch_source": opened.is_stitch_source,
        })),
        Err(resp) => resp,
    }
}

fn handle_live_source(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    #[derive(Deserialize)]
    struct Playlist {
        address: String,
    }
    let Playlist { address } = match parse_body(body) {
        Ok(playlist) => playlist,
        Err(resp) => return resp,
    };
    match ctx.core.set_live_source(&address) {
        Ok(source) => ApiResponse::ok(&source),
        Err(e) => {
            let code = match e {
                LiveError::Unreachable(_) => "list_unreachable",
                LiveError::Empty(_) => "list_empty",
            };
            ApiResponse::err(422, code, e.to_string())
        }
    }
}

fn handle_live_programmes(ctx: &Arc<AppContext>, id_str: &str) -> ApiResponse {
    let id = match parse_i64(id_str, "channel") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    match ctx.core.live_programmes(id) {
        Ok(programmes) => ApiResponse::ok(&json!({ "programmes": programmes })),
        Err(e) => ApiResponse::core_err(e),
    }
}

fn handle_live_guide(ctx: &Arc<AppContext>, query: &HashMap<String, String>) -> ApiResponse {
    let (Some(from), Some(to)) = (query_i64(query, "from"), query_i64(query, "to")) else {
        return ApiResponse::err(400, "invalid_param", "from and to are needed");
    };
    let channels = query.get("channels").map_or("", String::as_str);
    let ids = channels.split(',').filter_map(|id| id.parse().ok());
    match ctx.core.live_guide(ids, from, to) {
        Ok(channels) => ApiResponse::ok(&json!({ "channels": channels })),
        Err(e) => ApiResponse::core_err(e),
    }
}

fn handle_live_watched(ctx: &Arc<AppContext>, id_str: &str) -> ApiResponse {
    let id = match parse_i64(id_str, "channel") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    match ctx.core.live_watched(id) {
        Ok(()) => ApiResponse::ok(&json!({ "ok": true })),
        Err(e) => ApiResponse::core_err(e),
    }
}

fn handle_live_favourite(ctx: &Arc<AppContext>, id_str: &str, body: &[u8]) -> ApiResponse {
    #[derive(Deserialize)]
    struct Favourite {
        on: bool,
    }
    let id = match parse_i64(id_str, "channel") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Favourite { on } = match parse_body(body) {
        Ok(favourite) => favourite,
        Err(resp) => return resp,
    };
    match ctx.core.set_live_favourite(id, on) {
        Ok(()) => ApiResponse::ok(&json!({ "ok": true })),
        Err(e) => ApiResponse::core_err(e),
    }
}

/// Opens a channel on a thread of its own: one that does not answer holds neither the transition nor,
/// once another play is asked for, this one of the few threads that answer the page.
fn handle_live_play(ctx: &Arc<AppContext>, id_str: &str, body: &[u8]) -> ApiResponse {
    #[derive(Deserialize)]
    struct Play {
        #[serde(default)]
        preview: bool,
    }
    let id = match parse_i64(id_str, "channel") {
        Ok(id) => id,
        Err(resp) => return resp,
    };
    let Play { preview } = match parse_body(body) {
        Ok(play) => play,
        Err(resp) => return resp,
    };
    let superseded = || ApiResponse::err(409, "superseded", "another play took its place");
    let (tell, told) = std::sync::mpsc::channel();
    ctx.media.supersede(Some(tell.clone()));
    let core = ctx.core.clone();
    std::thread::spawn(move || {
        let _ = tell.send(Some(core.open_live(id)));
    });
    let Ok(Some(stream)) = told.recv() else {
        return superseded();
    };
    let _transition = ctx.media.transition.lock();
    if told.try_recv().is_ok() {
        return superseded();
    }
    // no title of the library has this id
    let opened = start_session(ctx, 0, None, || stream, Vec::new(), false);
    if opened.is_ok() && !preview {
        // a channel that left the playlist as it opened is no last one
        let _ = ctx.core.live_watched(id);
    }
    unfiled(opened)
}

fn handle_play(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: PlayRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    ctx.media.supersede(None);
    let _transition = ctx.media.transition.lock();
    let (title_id, file_id) = match (req.item_id, req.file_id) {
        (Some(tid), Some(fid)) => (tid, fid),
        (None, Some(fid)) => {
            let tid = match ctx.core.title_for_file(fid) {
                Ok(Some(t)) => t,
                Ok(None) => {
                    return ApiResponse::err(404, "not_found", format!("file {fid} not found"));
                }
                Err(e) => return ApiResponse::core_err(e),
            };
            (tid, fid)
        }
        (Some(tid), None) => {
            let item = match ctx.core.title_item(tid) {
                Ok(Some(i)) => i,
                Ok(None) => {
                    return ApiResponse::err(404, "not_found", format!("title {tid} not found"));
                }
                Err(e) => return ApiResponse::core_err(e),
            };
            let detail = match ctx.core.title_detail(tid) {
                Ok(d) => d,
                Err(e) => return ApiResponse::core_err(e),
            };
            let resolved_file = if let Some(idx) = req.media_part_index {
                detail
                    .versions
                    .get(idx)
                    .map(|v| v.file_id)
                    .or(item.first_file_id)
            } else if item.kind == ApiMediaKind::Show {
                ctx.core
                    .up_next(tid)
                    .ok()
                    .flatten()
                    .map(|ep| ep.file_id)
                    .or(detail.resume_file_id)
                    .or(item.first_file_id)
            } else {
                detail.resume_file_id.or(item.first_file_id)
            };
            let Some(fid) = resolved_file else {
                return ApiResponse::err(404, "no_playable_file", "title has no playable files");
            };
            (tid, fid)
        }
        (None, None) => {
            return ApiResponse::err(
                400,
                "missing_param",
                "provide item_id (or title_id) or file_id",
            );
        }
    };

    let prefs = ctx.store.load_prefs();
    let preferred_subtitle_lang = if prefs.subtitles_enabled {
        prefs.preferred_subtitle_lang
    } else {
        "off".to_string()
    };
    let chosen = ctx.core.title_language(title_id).unwrap_or_default();

    let subtitles = match ctx.core.local_file_location(file_id).ok().flatten() {
        Some((root, file_path)) => discover_sidecar_subtitles(&root, &file_path),
        None => Vec::new(),
    };

    let stream = || ctx.core.open_stream_direct(file_id);
    let hdr10 = !prefs.dolby_vision;
    let opened = match start_session(ctx, title_id, Some(file_id), stream, subtitles, hdr10) {
        Ok(o) => o,
        Err(resp) => return resp,
    };

    let item = ctx.core.title_item(title_id).ok().flatten();
    let detail = ctx.core.title_detail(title_id).ok();
    let episode_match: Option<EpisodeRef> =
        if item.as_ref().is_some_and(|i| i.kind == ApiMediaKind::Show) {
            ctx.core
                .episodes(title_id)
                .ok()
                .and_then(|eps| eps.into_iter().find(|e| e.file_id == file_id))
        } else {
            None
        };

    let title = item
        .as_ref()
        .map(|i| i.name.clone())
        .unwrap_or_else(|| format!("Title {title_id}"));
    let subtitle =
        episode_match
            .as_ref()
            .map(|ep| match (ep.season, ep.episode, ep.title.is_empty()) {
                (Some(s), Some(e), false) => format!("S{s:02}E{e:02} - {}", ep.title),
                (Some(s), Some(e), true) => format!("S{s:02}E{e:02}"),
                (_, _, false) => ep.title.clone(),
                _ => String::new(),
            });

    let (duration_secs, resume_secs) = if let Some(ep) = &episode_match {
        let dur = if ep.resume_duration_secs > 0.0 {
            ep.resume_duration_secs
        } else {
            ep.runtime_secs
        };
        (dur, ep.resume_position_secs)
    } else if let Some(d) = &detail {
        let dur = if d.resume_duration_secs > 0.0 {
            d.resume_duration_secs
        } else {
            d.runtime_secs
        };
        let resume = if d.resume_file_id == Some(file_id) {
            d.resume_position_secs
        } else {
            0.0
        };
        (dur, resume)
    } else {
        (0.0, 0.0)
    };

    let next_episode = ctx.core.next_episode(file_id).ok().flatten();

    ApiResponse::ok(&json!({
        "url": opened.url,
        "session_id": opened.session_id,
        "file_size": opened.file_size,
        "is_stitch_source": opened.is_stitch_source,
        "title_id": title_id,
        "file_id": file_id,
        "title": title,
        "subtitle": subtitle,
        "duration_ms": (duration_secs.max(0.0) * 1000.0).round() as u64,
        "resume_ms": (resume_secs.max(0.0) * 1000.0).round() as u64,
        "next_episode": next_episode,
        "subtitles": opened.subtitles,
        "preferred_audio_lang": chosen.audio.unwrap_or(prefs.preferred_audio_lang),
        "preferred_subtitle_lang": chosen.subtitle.unwrap_or(preferred_subtitle_lang),
        "media": detail.and_then(|d| d.media),
    }))
}

fn handle_play_stats(ctx: &Arc<AppContext>, session_id: &str) -> ApiResponse {
    let Some(session) = ctx.media.get_session(session_id) else {
        return ApiResponse::err(404, "session_not_found", "playback session not active");
    };
    ApiResponse::ok(&json!({ "bytes_read": session.bytes_read() }))
}

#[derive(Deserialize, Default)]
struct StopRequest {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    file_id: Option<i64>,
    #[serde(default)]
    position_secs: Option<f64>,
    #[serde(default)]
    duration_secs: Option<f64>,
}

#[cfg(target_os = "ios")]
fn handle_brightness(body: &[u8]) -> ApiResponse {
    #[derive(Deserialize)]
    struct Change {
        by: Option<f64>,
    }
    match parse_body(body) {
        Ok(Change { by: Some(by) }) => {
            ApiResponse::ok(&json!({ "level": crate::brightness::change(by) }))
        }
        Ok(Change { by: None }) => {
            crate::brightness::restore();
            ApiResponse::ok(&json!({}))
        }
        Err(resp) => resp,
    }
}

#[cfg(target_os = "ios")]
fn handle_volume(body: &[u8]) -> ApiResponse {
    #[derive(Deserialize)]
    struct Change {
        by: f64,
    }
    match parse_body(body) {
        Ok(Change { by }) => match crate::volume::change(by) {
            Some(level) => ApiResponse::ok(&json!({ "level": level })),
            None => ApiResponse::err(404, "not_found", "no slider of the system's"),
        },
        Err(resp) => resp,
    }
}

fn handle_stop(ctx: &Arc<AppContext>, body: &[u8]) -> ApiResponse {
    let req: StopRequest = match parse_body(body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if req.session_id.is_none() && req.file_id.is_none() {
        ctx.media.supersede(None);
    }
    let _transition = ctx.media.transition.lock();
    let stopped = ctx.media.stop(req.session_id.as_deref(), req.file_id);
    if stopped
        && let (Some(fid), Some(pos), Some(dur)) =
            (req.file_id, req.position_secs, req.duration_secs)
    {
        let _ = ctx
            .core
            .report_playback(fid, pos, dur, PlaybackState::Stopped);
    }
    // a film played through kicked the taste: the home it lands on waits for the ticket
    let ticket = if ctx.media.has_active() {
        ctx.core.taste_ticket()
    } else {
        ctx.core.playback_ended()
    };
    ApiResponse::ok(&json!({ "stopped": stopped, "ticket": ticket }))
}

/// Token-authenticated HTTP 206 Range endpoint used only in `--headless-api`
/// dev/test mode when no Stitch `ProfileHandle` is attached.
fn handle_media_range(
    ctx: &Arc<AppContext>,
    session_id: &str,
    range_header: Option<&str>,
) -> ApiResponse {
    let Some(session) = ctx.media.headless_session(session_id) else {
        return ApiResponse::err(404, "session_not_found", "playback session not active");
    };
    let total = session.size();
    if total == 0 {
        return ApiResponse {
            status: 200,
            content_type: "application/octet-stream",
            headers: vec![("Accept-Ranges", "bytes".to_string())],
            body: Vec::new(),
        };
    }

    let (start, end, is_partial) = match range_header.and_then(|h| parse_byte_range(h, total)) {
        Some((s, e)) => (s, e, true),
        None if range_header.is_some() => {
            return ApiResponse {
                status: 416,
                content_type: "application/json; charset=utf-8",
                headers: vec![("Content-Range", format!("bytes */{total}"))],
                body: br#"{"error":"range_not_satisfiable"}"#.to_vec(),
            };
        }
        None => {
            let max_chunk = (total - 1).min(2 * 1024 * 1024 - 1);
            (0, max_chunk, false)
        }
    };

    let want = ((end - start) + 1).min(4 * 1024 * 1024) as usize;
    let bytes = match session.read_at(start, want) {
        Ok(b) => b,
        Err(e) => return ApiResponse::err(500, "stream_read_failed", e.to_string()),
    };
    let actual_end = if bytes.is_empty() {
        start
    } else {
        start + bytes.len() as u64 - 1
    };

    let mut headers = vec![
        ("Accept-Ranges", "bytes".to_string()),
        ("Cache-Control", "no-store".to_string()),
    ];
    let status = if is_partial {
        headers.push((
            "Content-Range",
            format!("bytes {start}-{actual_end}/{total}"),
        ));
        206
    } else {
        200
    };

    ApiResponse {
        status,
        content_type: "application/octet-stream",
        headers,
        body: bytes,
    }
}

fn handle_subtitle(ctx: &Arc<AppContext>, session_id: &str, idx_str: &str) -> ApiResponse {
    let Ok(idx) = idx_str.parse::<usize>() else {
        return ApiResponse::err(
            400,
            "invalid_param",
            format!("invalid subtitle index: {idx_str}"),
        );
    };
    let Some(session) = ctx.media.get_session(session_id) else {
        return ApiResponse::err(404, "session_not_found", "playback session not active");
    };
    let Some(sub) = session.subtitle(idx) else {
        return ApiResponse::err(404, "subtitle_not_found", "subtitle track not found");
    };
    match media_bridge::load_subtitle_vtt(sub) {
        Ok(vtt) => ApiResponse {
            status: 200,
            content_type: "text/vtt; charset=utf-8",
            headers: vec![("Cache-Control", "no-store".to_string())],
            body: vtt.into_bytes(),
        },
        Err(SubtitleLoadError::TooLarge) => ApiResponse::err(
            413,
            "subtitle_too_large",
            "subtitle file exceeds 4 MiB limit",
        ),
        Err(SubtitleLoadError::Io(msg)) => ApiResponse::err(404, "subtitle_unreadable", msg),
    }
}

fn parse_byte_range(header: &str, total: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (from_s, to_s) = first.split_once('-')?;
    if from_s.is_empty() {
        let suffix: u64 = to_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = from_s.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if to_s.is_empty() {
        total - 1
    } else {
        to_s.parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

pub fn parse_query(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[allow(dead_code)]
fn _assert_value_used(_: Value) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_qr_code_draws_every_dark_module_and_no_other() {
        let page = "https://plex.tv/link/?pin=ABCD";
        let drawn = qr(page).unwrap();
        let code = qrcodegen::QrCode::encode_text(page, qrcodegen::QrCodeEcc::Low).unwrap();
        let mut dark = vec![];
        for run in drawn["path"].as_str().unwrap().split_terminator('z') {
            let n: Vec<i32> = run
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect();
            let [x, y, long, 1, back] = n[..] else {
                panic!("{run}")
            };
            assert_eq!(long, back);
            dark.extend((x..x + long).map(|x| (x, y)));
        }
        let side = 0..code.size();
        let all = side.clone().flat_map(|y| side.clone().map(move |x| (x, y)));
        assert_eq!(drawn["size"], code.size());
        assert!(
            dark.into_iter()
                .eq(all.filter(|&(x, y)| code.get_module(x, y)))
        );
        assert!(qr(&"a".repeat(3000)).is_none());
    }
}
