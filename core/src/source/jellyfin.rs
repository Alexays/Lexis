use super::module::{Field, FieldKind, Setup, SourceModule, Values};
use super::plex::RangeReader;
use super::{
    chapter_marks, completed, ArtKind, ArtUrl, Catalogue, Entry, Pause, PlaybackState, ReadSeek,
    SkipKind, SkipMark, Source, SourceError, WatchSync,
};
use crate::api::CoreError;
use crate::index::db::{
    crew_column, Db, EpisodeMeta, FileMedia, FileRecord, IndexError, MetadataRecord,
    MetadataSource, Score, WatchAuthority, WatchRecord, Writer, MAX_CAST, MAX_COMPOSERS,
    MAX_DIRECTORS, MAX_WRITERS,
};
use crate::index::scan::{ScanError, ScanStats};
use crate::index::MediaKind;
use crate::plex::client::{timed_resolve, STREAM_READ_TIMEOUT};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const CLIENT_NAME: &str = "Lexis";
const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default pagination stride for `/Users/{userId}/Items` scans. Keeps memory
/// bounded even on 10,000+ item libraries while minimizing round trips.
const DEFAULT_PAGE_SIZE: u32 = 200;

/// Retry budget for transient page fetch failures (dropped sockets / 502-504).
const PAGE_ATTEMPTS: u32 = 3;
const RETRY_BACKOFF: Duration = Duration::from_millis(100);

/// Idle pooled sockets per Jellyfin host (matches artwork fetcher concurrency).
const IDLE_CONNECTIONS: usize = 8;

/// Jellyfin ticks per second (100-nanosecond .NET DateTime ticks).
const TICKS_PER_SECOND: f64 = 10_000_000.0;

/// Image sizing requested from Jellyfin's `/Items/{id}/Images/{type}` endpoint.
const POSTER_WIDTH: u32 = 600;
const BACKDROP_WIDTH: u32 = 1920;
const THUMB_WIDTH: u32 = 800;
const STILL_WIDTH: u32 = 640;
const IMAGE_QUALITY: u32 = 90;

/// Item fields requested during library scans so every title carries metadata,
/// provider IDs, media streams (video/audio/subtitles), and watch progress.
const SCAN_FIELDS: &str = "Overview,Genres,People,ProviderIds,MediaSources,MediaStreams,\
DateCreated,Path,ProductionYear,CommunityRating,OfficialRating,RunTimeTicks,UserData,\
PremiereDate,SeriesName,SeriesId,ParentIndexNumber,IndexNumber,ImageTags,BackdropImageTags";

/// What signing in yields: the token every later request carries, the user
/// whose library and watch state it reads, and the name the server gives itself.
/// No `Debug`: the token must not reach a log line.
pub struct SignIn {
    pub token: String,
    pub user_id: String,
    pub server_name: String,
}

fn invalid(msg: &str) -> CoreError {
    CoreError::InvalidConfig {
        msg: msg.to_string(),
    }
}

/// Validates and normalizes a server base URL: http or https, a host, no
/// credentials in the authority, no trailing slash.
pub fn validate_server_url(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.bytes().any(|b| b.is_ascii_control() || b == b' ') {
        return Err(invalid(
            "a Jellyfin server URL must not contain spaces or control characters",
        ));
    }
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .ok_or_else(|| invalid("a Jellyfin server URL must start with http:// or https://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(invalid("a Jellyfin server URL must name a host"));
    }
    Ok(trimmed.to_string())
}

/// The `MediaBrowser` authorization value Jellyfin and Emby both read.
fn auth_header(install_id: &str, token: &str) -> String {
    let device_id: String = install_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    let token: String = token
        .chars()
        .filter(|c| !matches!(c, '"' | '\r' | '\n'))
        .collect();
    format!(
        r#"MediaBrowser Client="{CLIENT_NAME}", Device="{CLIENT_NAME}", DeviceId="{device_id}", Version="{CLIENT_VERSION}", Token="{token}""#
    )
}

fn http_agent(read_timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(read_timeout)
        // a redirect would carry the token headers to another host
        .redirects(0)
        .max_idle_connections_per_host(IDLE_CONNECTIONS)
        .resolver(timed_resolve)
        .build()
}

/// Only the status or the transport error kind: the URL, password or token
/// never reach an error string.
fn sign_in_error(e: ureq::Error) -> CoreError {
    let source_id = "jellyfin".to_string();
    match e {
        ureq::Error::Status(401 | 403, _) => CoreError::Unauthorized { source_id },
        ureq::Error::Status(code, _) => CoreError::SourceUnavailable {
            source_id,
            msg: format!("jellyfin http status {code}"),
        },
        ureq::Error::Transport(t) => CoreError::SourceUnavailable {
            source_id,
            msg: format!("jellyfin transport error: {}", t.kind()),
        },
    }
}

#[derive(Deserialize)]
struct JfAuth {
    #[serde(rename = "AccessToken", default)]
    access_token: String,
    #[serde(rename = "ServerName", default)]
    server_name: String,
    #[serde(rename = "User")]
    user: JfUser,
}

#[derive(Deserialize)]
struct JfUser {
    #[serde(rename = "Id", default)]
    id: String,
    #[serde(rename = "Name", default)]
    name: String,
}

#[derive(Deserialize)]
struct JfPublicInfo {
    #[serde(rename = "ServerName", default)]
    server_name: String,
}

/// Signs `username` in with a password, or with an API key, which names no
/// user of its own: the key then lists the server's users to find whose
/// library to read.
pub fn sign_in(
    server_url: &str,
    username: &str,
    password: &str,
    api_key: Option<&str>,
    install_id: &str,
) -> Result<SignIn, CoreError> {
    let base_url = validate_server_url(server_url)?;
    let username = username.trim();
    if username.is_empty() {
        return Err(invalid("a Jellyfin username must not be empty"));
    }
    let agent = http_agent(Duration::from_secs(15));
    let decode = || CoreError::SourceUnavailable {
        source_id: "jellyfin".to_string(),
        msg: "jellyfin sent an invalid response".to_string(),
    };
    let (token, user_id, server_name) = match api_key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(key) => {
            let header = auth_header(install_id, key);
            let users: Vec<JfUser> = agent
                .get(&format!("{base_url}/Users"))
                .set("Accept", "application/json")
                .set("Authorization", &header)
                .set("X-Emby-Authorization", &header)
                .set("X-Emby-Token", key)
                .call()
                .map_err(sign_in_error)?
                .into_json()
                .map_err(|_| decode())?;
            let user = users
                .into_iter()
                .find(|u| u.name.eq_ignore_ascii_case(username))
                .ok_or_else(|| invalid("the Jellyfin server has no user by that name"))?;
            (key.to_string(), user.id, String::new())
        }
        None => {
            let header = auth_header(install_id, "");
            let auth: JfAuth = agent
                .post(&format!("{base_url}/Users/AuthenticateByName"))
                .set("Accept", "application/json")
                .set("Authorization", &header)
                .set("X-Emby-Authorization", &header)
                .send_json(serde_json::json!({ "Username": username, "Pw": password }))
                .map_err(sign_in_error)?
                .into_json()
                .map_err(|_| decode())?;
            (auth.access_token, auth.user.id, auth.server_name)
        }
    };
    if token.is_empty() || user_id.is_empty() {
        return Err(decode());
    }
    let server_name = if server_name.is_empty() {
        agent
            .get(&format!("{base_url}/System/Info/Public"))
            .call()
            .ok()
            .and_then(|r| r.into_json::<JfPublicInfo>().ok())
            .map(|i| i.server_name)
            .unwrap_or_default()
    } else {
        server_name
    };
    Ok(SignIn {
        token,
        user_id,
        server_name,
    })
}

#[derive(Debug, thiserror::Error)]
enum JellyfinError {
    #[error("the credentials were rejected")]
    Unauthorized,
    #[error("jellyfin http status {0}")]
    Status(u16),
    #[error("jellyfin transport error: {0}")]
    Transport(String),
    #[error("invalid jellyfin response: {0}")]
    Decode(String),
}

impl From<JellyfinError> for SourceError {
    fn from(e: JellyfinError) -> Self {
        match e {
            JellyfinError::Unauthorized => SourceError::Unauthorized,
            JellyfinError::Transport(t) => SourceError::Io(std::io::Error::other(t)),
            JellyfinError::Status(code) if code >= 500 => {
                SourceError::Io(std::io::Error::other(format!("http status {code}")))
            }
            JellyfinError::Status(code) => SourceError::Refused(format!("http status {code}")),
            JellyfinError::Decode(msg) => SourceError::Refused(msg),
        }
    }
}

fn map_request_error(e: ureq::Error) -> JellyfinError {
    match e {
        ureq::Error::Status(401 | 403, _) => JellyfinError::Unauthorized,
        ureq::Error::Status(code, _) => JellyfinError::Status(code),
        ureq::Error::Transport(t) => JellyfinError::Transport(t.kind().to_string()),
    }
}

#[derive(Clone)]
struct JellyfinClient {
    agent: ureq::Agent,
    stream_agent: ureq::Agent,
    base_url: String,
    token: String,
    user_id: String,
    auth_header: String,
}

impl JellyfinClient {
    fn new(base_url: &str, token: &str, user_id: &str, install_id: &str) -> Self {
        Self {
            agent: http_agent(Duration::from_secs(30)),
            stream_agent: http_agent(STREAM_READ_TIMEOUT),
            base_url: base_url.trim_end_matches('/').to_string(),
            token: token.to_string(),
            user_id: user_id.to_string(),
            auth_header: auth_header(install_id, token),
        }
    }

    fn abs_url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn warm(&self) {
        if let Ok(resp) = self
            .stream_agent
            .get(&format!("{}/System/Info/Public", self.base_url))
            .call()
        {
            let _ = resp.into_string();
        }
    }

    fn apply_headers(&self, req: ureq::Request) -> ureq::Request {
        req.set("Accept", "application/json")
            .set("Authorization", &self.auth_header)
            .set("X-Emby-Authorization", &self.auth_header)
            .set("X-Emby-Token", &self.token)
    }

    fn get_json<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, JellyfinError> {
        let mut req = self.apply_headers(self.agent.get(&self.abs_url(path)));
        for (k, v) in query {
            req = req.query(k, v);
        }
        req.call()
            .map_err(map_request_error)?
            .into_json()
            .map_err(|e| JellyfinError::Decode(e.to_string()))
    }

    fn post_json(
        &self,
        path: &str,
        query: &[(&str, String)],
        body: Option<serde_json::Value>,
    ) -> Result<(), JellyfinError> {
        let mut req = self.apply_headers(self.agent.post(&self.abs_url(path)));
        for (k, v) in query {
            req = req.query(k, v);
        }
        let resp = match body {
            Some(v) => req.send_json(v),
            None => req.call(),
        }
        .map_err(map_request_error)?;
        let _ = resp.into_string();
        Ok(())
    }

    fn delete(&self, path: &str) -> Result<(), JellyfinError> {
        let resp = self
            .apply_headers(self.agent.delete(&self.abs_url(path)))
            .call()
            .map_err(map_request_error)?;
        let _ = resp.into_string();
        Ok(())
    }

    fn views(&self) -> Result<Vec<JfView>, JellyfinError> {
        let resp: JfViewsResponse =
            self.get_json(&format!("/Users/{}/Views", self.user_id), &[])?;
        Ok(resp.items)
    }

    fn items_page(
        &self,
        parent_id: &str,
        item_type: &str,
        start_index: u32,
        limit: u32,
    ) -> Result<JfItemsResponse, JellyfinError> {
        let query = vec![
            ("ParentId", parent_id.to_string()),
            ("Recursive", "true".to_string()),
            ("IncludeItemTypes", item_type.to_string()),
            ("Fields", SCAN_FIELDS.to_string()),
            ("StartIndex", start_index.to_string()),
            ("Limit", limit.to_string()),
        ];
        self.get_json(&format!("/Users/{}/Items", self.user_id), &query)
    }

    fn fetch_page_retry(
        &self,
        parent_id: &str,
        item_type: &str,
        start_index: u32,
        limit: u32,
    ) -> Result<JfItemsResponse, JellyfinError> {
        for spent in 1..PAGE_ATTEMPTS {
            match self.items_page(parent_id, item_type, start_index, limit) {
                Err(e) if is_transient(&e) => std::thread::sleep(RETRY_BACKOFF * spent),
                res => return res,
            }
        }
        self.items_page(parent_id, item_type, start_index, limit)
    }
}

fn is_transient(e: &JellyfinError) -> bool {
    matches!(
        e,
        JellyfinError::Transport(_) | JellyfinError::Status(502..=504)
    )
}

#[derive(Deserialize)]
struct JfViewsResponse {
    #[serde(rename = "Items", default)]
    items: Vec<JfView>,
}

#[derive(Deserialize)]
struct JfView {
    #[serde(rename = "Id", default)]
    id: String,
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "CollectionType")]
    collection_type: Option<String>,
}

#[derive(Deserialize)]
struct JfItemsResponse {
    #[serde(rename = "Items", default)]
    items: Vec<JfItem>,
    #[serde(rename = "TotalRecordCount", default)]
    total_record_count: u32,
}

#[derive(Deserialize, Default)]
struct JfItem {
    #[serde(rename = "Id", default)]
    id: String,
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "Overview")]
    overview: Option<String>,
    #[serde(rename = "Genres", default)]
    genres: Vec<String>,
    #[serde(rename = "People", default)]
    people: Vec<JfPerson>,
    #[serde(rename = "ProviderIds", default)]
    provider_ids: HashMap<String, String>,
    #[serde(rename = "MediaSources", default)]
    media_sources: Vec<JfMediaSource>,
    #[serde(rename = "MediaStreams", default)]
    media_streams: Vec<JfMediaStream>,
    #[serde(rename = "DateCreated")]
    date_created: Option<String>,
    #[serde(rename = "PremiereDate")]
    premiere_date: Option<String>,
    #[serde(rename = "ProductionYear")]
    production_year: Option<u16>,
    #[serde(rename = "CommunityRating")]
    community_rating: Option<f32>,
    #[serde(rename = "CriticRating")]
    critic_rating: Option<f32>,
    #[serde(rename = "RunTimeTicks")]
    run_time_ticks: Option<i64>,
    #[serde(rename = "UserData")]
    user_data: Option<JfUserData>,
    #[serde(rename = "SeriesName")]
    series_name: Option<String>,
    #[serde(rename = "SeriesId")]
    series_id: Option<String>,
    #[serde(rename = "ParentIndexNumber")]
    parent_index_number: Option<u16>,
    #[serde(rename = "IndexNumber")]
    index_number: Option<u16>,
    #[serde(rename = "ImageTags", default)]
    image_tags: HashMap<String, String>,
    #[serde(rename = "BackdropImageTags", default)]
    backdrop_image_tags: Vec<String>,
}

#[derive(Deserialize, Default)]
struct JfPerson {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "Role")]
    role: Option<String>,
    #[serde(rename = "Type", default)]
    person_type: String,
}

#[derive(Deserialize, Default)]
struct JfMediaSource {
    #[serde(rename = "Id", default)]
    id: String,
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "Size")]
    size: Option<u64>,
    #[serde(rename = "RunTimeTicks")]
    run_time_ticks: Option<i64>,
    #[serde(rename = "MediaStreams", default)]
    media_streams: Vec<JfMediaStream>,
}

#[derive(Deserialize, Default)]
struct JfMediaStream {
    #[serde(rename = "Type", default)]
    stream_type: String,
    #[serde(rename = "Codec")]
    codec: Option<String>,
    #[serde(rename = "Language")]
    language: Option<String>,
    #[serde(rename = "DisplayTitle")]
    display_title: Option<String>,
    #[serde(rename = "Title")]
    title: Option<String>,
    #[serde(rename = "Profile")]
    profile: Option<String>,
    #[serde(rename = "Width")]
    width: Option<u32>,
    #[serde(rename = "Height")]
    height: Option<u32>,
    #[serde(rename = "VideoRange")]
    video_range: Option<String>,
    #[serde(rename = "VideoRangeType")]
    video_range_type: Option<String>,
    #[serde(rename = "ColorTransfer")]
    color_transfer: Option<String>,
    #[serde(rename = "Channels")]
    channels: Option<u32>,
    #[serde(rename = "IsDefault", default)]
    is_default: bool,
}

#[derive(Deserialize, Default)]
struct JfUserData {
    #[serde(rename = "PlaybackPositionTicks", default)]
    playback_position_ticks: i64,
    #[serde(rename = "PlayCount", default)]
    play_count: u32,
    #[serde(rename = "Played", default)]
    played: bool,
    #[serde(rename = "LastPlayedDate")]
    last_played_date: Option<String>,
}

/// Pure-Rust Jellyfin / Emby direct-play media source.
pub struct JellyfinSource {
    id: String,
    client: JellyfinClient,
    page_size: u32,
}

impl JellyfinSource {
    pub fn new(
        id: &str,
        base_url: &str,
        token: &str,
        user_id: &str,
        install_id: &str,
    ) -> JellyfinSource {
        JellyfinSource {
            id: id.to_string(),
            client: JellyfinClient::new(base_url, token, user_id, install_id),
            page_size: DEFAULT_PAGE_SIZE,
        }
    }

    #[cfg(test)]
    fn with_page_size(mut self, page_size: u32) -> Self {
        self.page_size = page_size.max(1);
        self
    }

    /// Direct-play stream path stored in the `files` table for a given item and
    /// media source.
    pub fn stream_path(item_id: &str, media_source_id: &str) -> String {
        let ms = if media_source_id.is_empty() {
            item_id
        } else {
            media_source_id
        };
        format!("/Videos/{item_id}/stream?static=true&mediaSourceId={ms}")
    }
}

impl Source for JellyfinSource {
    fn id(&self) -> &str {
        &self.id
    }

    /// Always empty: Jellyfin is indexed through `catalogue()`.
    fn list(&self, _dir_path: &str) -> Result<Vec<Entry>, SourceError> {
        Ok(Vec::new())
    }

    /// Opens a direct-play HTTP Range stream against `/Videos/{id}/stream?static=true`
    /// carrying `X-Emby-Token` in a request header (never in the URL).
    fn open(&self, file_path: &str) -> Result<Box<dyn ReadSeek>, SourceError> {
        if !file_path.starts_with('/') || file_path.contains("..") {
            return Err(SourceError::InvalidPath(file_path.to_string()));
        }
        let url = self.client.abs_url(file_path);
        let reader = RangeReader::open(
            self.client.stream_agent.clone(),
            url,
            "X-Emby-Token",
            &self.client.token,
        )?;
        Ok(Box::new(reader))
    }

    fn catalogue(&self) -> Option<&dyn Catalogue> {
        Some(self)
    }

    fn watch_sync(&self) -> Option<&dyn WatchSync> {
        Some(self)
    }

    fn warm(&self) {
        self.client.warm();
    }
}

fn append_query_params(base: &str, params: &str) -> String {
    if base.contains('?') {
        format!("{base}&{params}")
    } else {
        format!("{base}?{params}")
    }
}

impl Catalogue for JellyfinSource {
    fn pull(&self, db: &Writer, paused: &Pause, _full: bool) -> Result<ScanStats, ScanError> {
        pull_library(db, &self.client, &self.id, self.page_size, paused)
    }

    fn art_url(&self, art_path: &str, kind: ArtKind) -> ArtUrl {
        let fallback = self.client.abs_url(art_path);
        let width = match kind {
            ArtKind::Poster => POSTER_WIDTH,
            ArtKind::Backdrop => BACKDROP_WIDTH,
            ArtKind::Thumb => THUMB_WIDTH,
            ArtKind::Still => STILL_WIDTH,
            ArtKind::Logo => {
                return ArtUrl {
                    url: fallback.clone(),
                    fallback,
                    width: 0,
                };
            }
            ArtKind::Face | ArtKind::Channel => {
                debug_assert!(false, "a catalogue was asked for a {kind:?}");
                POSTER_WIDTH
            }
        };
        let url = append_query_params(
            &fallback,
            &format!("maxWidth={width}&quality={IMAGE_QUALITY}"),
        );
        ArtUrl {
            url,
            fallback,
            width,
        }
    }

    fn art_width(&self, kind: ArtKind) -> u32 {
        match kind {
            ArtKind::Poster => POSTER_WIDTH,
            ArtKind::Backdrop => BACKDROP_WIDTH,
            ArtKind::Thumb => THUMB_WIDTH,
            ArtKind::Still => STILL_WIDTH,
            ArtKind::Logo | ArtKind::Face | ArtKind::Channel => 0,
        }
    }

    fn agent(&self) -> ureq::Agent {
        self.client.agent.clone()
    }

    fn token(&self) -> &str {
        &self.client.token
    }

    fn token_header(&self) -> &'static str {
        "X-Emby-Token"
    }

    fn markers(&self, rating_key: &str) -> Result<Vec<SkipMark>, SourceError> {
        // a server older than 10.10 has no segments, its chapters all the same
        let segments: serde_json::Value = (self.client)
            .get_json(&format!("/MediaSegments/{rating_key}"), &[])
            .unwrap_or_default();
        let path = format!("/Users/{}/Items/{rating_key}", self.client.user_id);
        let item: serde_json::Value = self.client.get_json(&path, &[])?;
        let secs = |ticks: &serde_json::Value| Some(ticks.as_f64()? / TICKS_PER_SECOND);
        let segments = segments["Items"].as_array().into_iter().flatten();
        let detected = segments.filter_map(|segment| {
            let kind = match segment["Type"].as_str()? {
                "Intro" => SkipKind::Intro,
                "Recap" => SkipKind::Recap,
                "Outro" => SkipKind::Credits,
                _ => return None,
            };
            Some(SkipMark {
                kind,
                start_secs: secs(&segment["StartTicks"])?,
                end_secs: secs(&segment["EndTicks"])?,
            })
        });
        let chapters = item["Chapters"].as_array().into_iter().flatten();
        let starts: Vec<_> = chapters
            .filter_map(|c| Some((c["Name"].as_str()?, secs(&c["StartPositionTicks"])?)))
            .collect();
        // each runs to the next, the last to the end
        let ends =
            (starts.iter().skip(1).map(|&(_, start)| start)).chain(secs(&item["RunTimeTicks"]));
        let chapters = (starts.iter().zip(ends))
            .map(|(&(name, start), end)| (name.to_string(), start, end))
            .collect();
        Ok(completed(detected.collect(), chapter_marks(chapters)))
    }
}

impl WatchSync for JellyfinSource {
    fn timeline(
        &self,
        rating_key: &str,
        state: PlaybackState,
        position_secs: f64,
        _duration_secs: f64,
    ) -> Result<(), SourceError> {
        let ticks = (position_secs.max(0.0) * TICKS_PER_SECOND).round() as i64;
        let user_id = &self.client.user_id;
        match state {
            PlaybackState::Playing | PlaybackState::Paused => {
                let is_paused = matches!(state, PlaybackState::Paused);
                let path = format!("/Users/{user_id}/PlayingItems/{rating_key}/Progress");
                let query = [
                    ("positionTicks", ticks.to_string()),
                    ("isPaused", is_paused.to_string()),
                ];
                let body = serde_json::json!({
                    "ItemId": rating_key,
                    "PositionTicks": ticks,
                    "IsPaused": is_paused,
                });
                self.client
                    .post_json(&path, &query, Some(body))
                    .map_err(SourceError::from)
            }
            PlaybackState::Stopped => {
                let path = format!("/Users/{user_id}/PlayingItems/{rating_key}/Stopped");
                let query = [("positionTicks", ticks.to_string())];
                let body = serde_json::json!({
                    "ItemId": rating_key,
                    "PositionTicks": ticks,
                });
                self.client
                    .post_json(&path, &query, Some(body))
                    .map_err(SourceError::from)
            }
        }
    }

    fn scrobble(&self, rating_key: &str) -> Result<(), SourceError> {
        let path = format!("/Users/{}/PlayedItems/{rating_key}", self.client.user_id);
        self.client
            .post_json(&path, &[], None)
            .map_err(SourceError::from)
    }

    fn unscrobble(&self, rating_key: &str) -> Result<(), SourceError> {
        let path = format!("/Users/{}/PlayedItems/{rating_key}", self.client.user_id);
        self.client.delete(&path).map_err(SourceError::from)
    }
}

fn committed<T>(
    db: &Writer,
    body: impl FnOnce(&Db) -> Result<T, ScanError>,
) -> Result<T, ScanError> {
    let db = db.lock();
    db.conn()
        .execute_batch("BEGIN IMMEDIATE")
        .map_err(IndexError::from)?;
    let result = body(&db).and_then(|value| {
        db.conn()
            .execute_batch("COMMIT")
            .map_err(IndexError::from)?;
        Ok(value)
    });
    if result.is_err() {
        let _ = db.conn().execute_batch("ROLLBACK");
    }
    result
}

fn pull_library(
    db: &Writer,
    client: &JellyfinClient,
    source_id: &str,
    page_size: u32,
    paused: &Pause,
) -> Result<ScanStats, ScanError> {
    paused.wait();
    let gen = {
        let db = db.lock();
        db.next_scan_gen(source_id)?
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let views = client.views().map_err(|e| ScanError::Source(e.into()))?;
    let mut stats = ScanStats::default();
    let mut total_items = 0u32;

    for view in views {
        let ctype = view.collection_type.as_deref().map(str::to_ascii_lowercase);
        let (pull_movies, pull_shows) = match ctype.as_deref() {
            Some("movies") => (true, false),
            Some("tvshows") => (false, true),
            Some("mixed") | None => (true, true),
            _ => continue,
        };

        if pull_movies {
            walk_items(client, &view.id, "Movie", page_size, paused, |items| {
                let parts = committed(db, |db| {
                    let mut written = 0;
                    for item in items {
                        written += index_movie(db, source_id, &view, item, gen, now)?;
                    }
                    Ok(written)
                })?;
                total_items += items.len() as u32;
                stats.files_seen += parts;
                stats.files_upserted += parts;
                Ok(())
            })?;
        }

        if pull_shows {
            let mut series_names: HashMap<String, String> = HashMap::new();
            walk_items(client, &view.id, "Series", page_size, paused, |items| {
                committed(db, |db| {
                    for item in items {
                        if !item.id.is_empty() && !item.name.is_empty() {
                            series_names.insert(item.id.clone(), item.name.clone());
                        }
                        index_series(db, &view, item, now)?;
                    }
                    Ok(())
                })
            })?;

            walk_items(client, &view.id, "Episode", page_size, paused, |items| {
                let parts = committed(db, |db| {
                    let mut written = 0;
                    for item in items {
                        written +=
                            index_episode(db, source_id, &view, item, &series_names, gen, now)?;
                    }
                    Ok(written)
                })?;
                total_items += items.len() as u32;
                stats.files_seen += parts;
                stats.files_upserted += parts;
                Ok(())
            })?;
        }
    }

    // Protect existing index against a degraded server returning an empty library.
    let has_files = {
        let db = db.lock();
        db.has_files(source_id)?
    };
    if total_items == 0 && has_files {
        return Err(ScanError::Source(SourceError::Refused(
            "the jellyfin library came back empty; the cached files are kept".to_string(),
        )));
    }

    paused.wait();
    stats.files_removed = committed(db, |db| {
        let removed = db
            .conn()
            .execute(
                "DELETE FROM files WHERE source_id = ?1 AND seen_gen < ?2",
                rusqlite::params![source_id, gen],
            )
            .map_err(IndexError::from)? as u32;
        db.prune_orphan_titles()?;
        Ok(removed)
    })?;

    Ok(stats)
}

fn walk_items(
    client: &JellyfinClient,
    parent_id: &str,
    item_type: &str,
    page_size: u32,
    paused: &Pause,
    mut on_page: impl FnMut(&[JfItem]) -> Result<(), ScanError>,
) -> Result<(), ScanError> {
    let mut start = 0u32;
    loop {
        paused.wait();
        let page = client
            .fetch_page_retry(parent_id, item_type, start, page_size)
            .map_err(|e| ScanError::Source(e.into()))?;
        let count = page.items.len() as u32;
        if count > 0 {
            on_page(&page.items)?;
        }
        start = start.saturating_add(count);
        if count == 0 || start >= page.total_record_count {
            break;
        }
    }
    Ok(())
}

fn provider_tmdb_id(provider_ids: &HashMap<String, String>) -> Option<i64> {
    provider_ids
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("tmdb"))
        .and_then(|(_, v)| v.trim().parse::<i64>().ok())
        .filter(|&id| id > 0)
}

fn primary_image_path(item: &JfItem) -> Option<String> {
    let tag = item.image_tags.get("Primary")?;
    if tag.is_empty() {
        Some(format!("/Items/{}/Images/Primary", item.id))
    } else {
        Some(format!("/Items/{}/Images/Primary?tag={tag}", item.id))
    }
}

fn backdrop_image_path(item: &JfItem) -> Option<String> {
    let tag = item.backdrop_image_tags.first()?;
    if tag.is_empty() {
        Some(format!("/Items/{}/Images/Backdrop", item.id))
    } else {
        Some(format!("/Items/{}/Images/Backdrop?tag={tag}", item.id))
    }
}

fn logo_image_path(item: &JfItem) -> Option<String> {
    let tag = item.image_tags.get("Logo")?;
    if tag.is_empty() {
        Some(format!("/Items/{}/Images/Logo", item.id))
    } else {
        Some(format!("/Items/{}/Images/Logo?tag={tag}", item.id))
    }
}

fn write_jellyfin_metadata(
    db: &Db,
    title_id: i64,
    item: &JfItem,
    now: i64,
) -> Result<(), ScanError> {
    let overview = item
        .overview
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let poster_path = primary_image_path(item);
    let backdrop_path = backdrop_image_path(item);
    let tmdb_id = provider_tmdb_id(&item.provider_ids);

    let describes_something = overview.is_some()
        || poster_path.is_some()
        || backdrop_path.is_some()
        || !item.genres.is_empty()
        || !item.people.is_empty()
        || tmdb_id.is_some();
    if !describes_something {
        return Ok(());
    }

    let director_names = crew_column(
        item.people
            .iter()
            .filter(|p| p.person_type.eq_ignore_ascii_case("director"))
            .map(|p| p.name.as_str()),
        MAX_DIRECTORS,
        "",
    );
    let writer_names = crew_column(
        item.people
            .iter()
            .filter(|p| p.person_type.eq_ignore_ascii_case("writer"))
            .map(|p| p.name.as_str()),
        MAX_WRITERS,
        &director_names,
    );
    let composer_names = crew_column(
        item.people
            .iter()
            .filter(|p| p.person_type.eq_ignore_ascii_case("composer"))
            .map(|p| p.name.as_str()),
        MAX_COMPOSERS,
        "",
    );

    let actors: Vec<&JfPerson> = item
        .people
        .iter()
        .filter(|p| p.person_type.eq_ignore_ascii_case("actor") && !p.name.trim().is_empty())
        .take(MAX_CAST)
        .collect();
    let cast_names = actors
        .iter()
        .map(|a| a.name.replace(',', " "))
        .collect::<Vec<_>>()
        .join(",");
    let characters = actors
        .iter()
        .map(|a| a.role.as_deref().unwrap_or("").replace(',', " "))
        .collect::<Vec<_>>()
        .join(",");

    let audience = item
        .community_rating
        .filter(|&r| r > 0.0 && r <= 10.0)
        .map(|value| Score {
            value,
            source: "jellyfin".to_string(),
            votes: None,
        });
    let critics = item
        .critic_rating
        .filter(|&r| r > 0.0 && r <= 100.0)
        .map(|r| Score {
            value: if r > 10.0 { r / 10.0 } else { r },
            source: "rottentomatoes".to_string(),
            votes: None,
        });
    let release_date = item
        .premiere_date
        .as_deref()
        .and_then(|d| d.get(..10))
        .filter(|d| d.len() == 10 && d.as_bytes()[4] == b'-' && d.as_bytes()[7] == b'-')
        .map(str::to_string);

    db.upsert_metadata(&MetadataRecord {
        title_id,
        tmdb_id,
        overview_fr: overview,
        overview_en: None,
        poster_path,
        backdrop_path,
        genres: item
            .genres
            .iter()
            .map(|g| g.replace(',', " "))
            .collect::<Vec<_>>()
            .join(","),
        cast_names: cast_names.clone(),
        director_names,
        writer_names,
        composer_names,
        collections: String::new(),
        critics,
        audience,
        release_date,
        // Catalogue-authoritative row: routes artwork fetches through this
        // source's `Catalogue` implementation and avoids TMDB clobbering.
        source: MetadataSource::Plex,
        fetched_at: now,
    })?;

    if let Some(logo) = logo_image_path(item) {
        db.set_source_logo(title_id, &logo, now)?;
    }
    if !cast_names.is_empty() {
        db.set_cast_characters(title_id, &cast_names, &characters)?;
    }
    Ok(())
}

fn index_series(db: &Db, view: &JfView, item: &JfItem, now: i64) -> Result<(), ScanError> {
    let name = if item.name.trim().is_empty() {
        view.name.as_str()
    } else {
        item.name.as_str()
    };
    let title_id = db.upsert_title(MediaKind::Show, name, item.production_year)?;
    write_jellyfin_metadata(db, title_id, item, now)
}

fn index_movie(
    db: &Db,
    source_id: &str,
    view: &JfView,
    item: &JfItem,
    gen: i64,
    now: i64,
) -> Result<u32, ScanError> {
    let name = if item.name.trim().is_empty() {
        view.name.as_str()
    } else {
        item.name.as_str()
    };
    let title_id = db.upsert_title(MediaKind::Movie, name, item.production_year)?;
    write_jellyfin_metadata(db, title_id, item, now)?;
    upsert_item_files(
        db, source_id, view, item, title_id, None, None, None, gen, now,
    )
}

fn index_episode(
    db: &Db,
    source_id: &str,
    view: &JfView,
    item: &JfItem,
    series_names: &HashMap<String, String>,
    gen: i64,
    now: i64,
) -> Result<u32, ScanError> {
    let show_name = item
        .series_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            item.series_id
                .as_deref()
                .and_then(|sid| series_names.get(sid).map(String::as_str))
        })
        .unwrap_or(&view.name);
    // Pass year = None so episodes attach to the show row created in the Series
    // pass (which holds the show's premiere year, not the episode's air year).
    let title_id = db.upsert_title(MediaKind::Show, show_name, None)?;
    let air_year = item
        .production_year
        .or_else(|| item.premiere_date.as_deref()?.get(..4)?.parse().ok())
        .unwrap_or(0);
    let ep_meta = EpisodeMeta {
        title: item.name.clone(),
        summary: item.overview.clone().unwrap_or_default(),
        still_path: primary_image_path(item).unwrap_or_default(),
        air_year,
    };
    upsert_item_files(
        db,
        source_id,
        view,
        item,
        title_id,
        item.parent_index_number,
        item.index_number,
        Some(&ep_meta),
        gen,
        now,
    )
}

#[allow(clippy::too_many_arguments)]
fn upsert_item_files(
    db: &Db,
    source_id: &str,
    view: &JfView,
    item: &JfItem,
    title_id: i64,
    season: Option<u16>,
    episode: Option<u16>,
    episode_meta: Option<&EpisodeMeta>,
    gen: i64,
    now: i64,
) -> Result<u32, ScanError> {
    let mtime = item
        .date_created
        .as_deref()
        .and_then(parse_iso8601_unix)
        .unwrap_or(0);
    let multi_source = item.media_sources.len() > 1;
    let fallback_sources;
    let sources: &[JfMediaSource] = if item.media_sources.is_empty() {
        fallback_sources = [JfMediaSource {
            id: item.id.clone(),
            name: String::new(),
            size: Some(0),
            run_time_ticks: item.run_time_ticks,
            media_streams: Vec::new(),
        }];
        &fallback_sources
    } else {
        &item.media_sources
    };

    let mut written = 0u32;
    for ms in sources {
        let streams = if ms.media_streams.is_empty() {
            &item.media_streams
        } else {
            &ms.media_streams
        };
        let duration_ticks = ms.run_time_ticks.or(item.run_time_ticks).unwrap_or(0);
        let edition = if multi_source {
            ms.name.clone()
        } else {
            String::new()
        };
        let media = extract_file_media(streams, duration_ticks, edition);
        let duration_secs = media.duration_secs;
        let path = JellyfinSource::stream_path(&item.id, &ms.id);

        let file_id = db.upsert_file(&FileRecord {
            source_id: source_id.to_string(),
            dir: view.id.clone(),
            path,
            size: ms.size.unwrap_or(0),
            mtime,
            seen_gen: gen,
            title_id,
            season,
            episode,
            rating_key: Some(item.id.clone()),
            media,
        })?;
        if let Some(meta) = episode_meta {
            db.upsert_episode_meta(file_id, meta)?;
        }
        if let Some(ud) = &item.user_data {
            if ud.played || ud.playback_position_ticks > 0 || ud.play_count > 0 {
                let plays = if ud.played {
                    ud.play_count.max(1)
                } else {
                    ud.play_count
                };
                let updated_at = ud
                    .last_played_date
                    .as_deref()
                    .and_then(parse_iso8601_unix)
                    .unwrap_or(now);
                db.upsert_watch_state(
                    &WatchRecord {
                        file_id,
                        position_secs: (ud.playback_position_ticks.max(0) as f64)
                            / TICKS_PER_SECOND,
                        duration_secs,
                        watched: ud.played,
                        plays,
                        updated_at,
                    },
                    // its date is when the last play began, older than what that play wrote
                    WatchAuthority::Owner { as_of: now },
                )?;
            }
        }
        written += 1;
    }
    Ok(written)
}

fn extract_file_media(
    streams: &[JfMediaStream],
    duration_ticks: i64,
    edition: String,
) -> FileMedia {
    let video = streams
        .iter()
        .find(|s| s.stream_type.eq_ignore_ascii_case("video"));
    let audio_streams: Vec<&JfMediaStream> = streams
        .iter()
        .filter(|s| s.stream_type.eq_ignore_ascii_case("audio"))
        .collect();
    let primary_audio = audio_streams
        .iter()
        .copied()
        .find(|s| s.is_default)
        .or_else(|| audio_streams.first().copied());

    let video_resolution = video.map(map_resolution).unwrap_or_default();
    let video_codec = video
        .and_then(|v| v.codec.as_deref())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let dynamic_range = video.map(map_dynamic_range).unwrap_or_default();

    let audio_codec = primary_audio
        .and_then(|a| a.codec.as_deref())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let audio_channels = primary_audio.and_then(|a| a.channels).unwrap_or(0);
    let atmos = audio_streams.iter().any(|a| {
        [
            a.profile.as_deref(),
            a.display_title.as_deref(),
            a.title.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|s| s.to_ascii_lowercase().contains("atmos"))
    });

    let collect_langs = |kind: &str| {
        let mut out: Vec<String> = Vec::new();
        for s in streams
            .iter()
            .filter(|s| s.stream_type.eq_ignore_ascii_case(kind))
        {
            if let Some(code) = s.language.as_deref().and_then(normalize_lang_code) {
                if !out.contains(&code) {
                    out.push(code);
                }
            }
        }
        out.join(",")
    };

    FileMedia {
        duration_secs: (duration_ticks.max(0) as f64) / TICKS_PER_SECOND,
        video_resolution,
        video_codec,
        dynamic_range,
        audio_codec,
        audio_channels,
        atmos,
        audio_languages: collect_langs("audio"),
        subtitle_languages: collect_langs("subtitle"),
        edition,
    }
}

fn map_resolution(v: &JfMediaStream) -> String {
    let w = v.width.unwrap_or(0);
    let h = v.height.unwrap_or(0);
    if w >= 3800 || h >= 2000 {
        "4k".to_string()
    } else if w >= 1800 || h >= 1000 {
        "1080".to_string()
    } else if w >= 1200 || h >= 680 {
        "720".to_string()
    } else if w > 0 || h > 0 {
        "sd".to_string()
    } else {
        String::new()
    }
}

fn map_dynamic_range(v: &JfMediaStream) -> String {
    let range_type = v
        .video_range_type
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let range = v.video_range.as_deref().unwrap_or("").to_ascii_lowercase();
    let trc = v
        .color_transfer
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();

    if range_type.contains("dovi") || range_type.contains("dolby") {
        "dolby_vision".to_string()
    } else if range_type.contains("hlg") || trc == "arib-std-b67" {
        "hlg".to_string()
    } else if range_type.contains("hdr") || range == "hdr" || trc == "smpte2084" {
        "hdr10".to_string()
    } else {
        String::new()
    }
}

fn normalize_lang_code(raw: &str) -> Option<String> {
    let primary = raw.trim().split(['-', '_']).next()?.to_ascii_lowercase();
    if primary.is_empty() || primary == "und" || primary == "unk" {
        return None;
    }
    let mapped = match primary.as_str() {
        "eng" => "en",
        "fre" | "fra" => "fr",
        "spa" => "es",
        "ger" | "deu" => "de",
        "ita" => "it",
        "por" => "pt",
        "jpn" => "ja",
        "kor" => "ko",
        "chi" | "zho" => "zh",
        "rus" => "ru",
        "dut" | "nld" => "nl",
        "pol" => "pl",
        "swe" => "sv",
        "nor" | "nob" | "nno" => "no",
        "dan" => "da",
        "fin" => "fi",
        "ara" => "ar",
        "hin" => "hi",
        "tur" => "tr",
        other => other,
    };
    Some(mapped.to_string())
}

/// Parses an RFC 3339 / ISO-8601 UTC or offset timestamp (e.g.
/// `"2024-03-15T18:30:00.0000000Z"` or `"2024-03-15T20:30:00+02:00"`) into
/// Unix seconds without pulling in an external date crate.
pub(crate) fn parse_iso8601_unix(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.len() < 19 {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    let hour: i64 = s.get(11..13)?.parse().ok()?;
    let minute: i64 = s.get(14..16)?.parse().ok()?;
    let second: i64 = s.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour >= 24
        || minute >= 60
        || second >= 60
    {
        return None;
    }

    // Parse optional fractional seconds and timezone suffix (`Z` or `±HH:MM`).
    let mut rest = &s[19..];
    if let Some(after_dot) = rest.strip_prefix('.') {
        let digits = after_dot.bytes().take_while(|c| c.is_ascii_digit()).count();
        rest = &after_dot[digits..];
    }
    let tz_offset_secs: i64 = if rest.is_empty() || rest.eq_ignore_ascii_case("z") {
        0
    } else if (rest.starts_with('+') || rest.starts_with('-')) && rest.len() >= 6 {
        let sign = if rest.starts_with('+') { 1 } else { -1 };
        let tz_h: i64 = rest.get(1..3)?.parse().ok()?;
        let tz_m: i64 = if rest.as_bytes().get(3) == Some(&b':') {
            rest.get(4..6)?.parse().ok()?
        } else {
            rest.get(3..5)?.parse().ok()?
        };
        sign * (tz_h * 3600 + tz_m * 60)
    } else {
        0
    };

    // Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;

    Some(days * 86_400 + hour * 3600 + minute * 60 + second - tz_offset_secs)
}

pub struct JellyfinModule;

impl SourceModule for JellyfinModule {
    fn id(&self) -> &'static str {
        "jellyfin"
    }

    fn glyph(&self) -> &'static str {
        "server"
    }

    fn setup(&self) -> Setup {
        Setup::Fields(vec![
            Field {
                key: "base_url",
                kind: FieldKind::Url,
                required: true,
            },
            Field {
                key: "user_id",
                kind: FieldKind::Text,
                required: true,
            },
            Field {
                key: "token",
                kind: FieldKind::Secret,
                required: true,
            },
        ])
    }

    fn detail(&self, values: &Values) -> String {
        values.get("base_url").cloned().unwrap_or_default()
    }

    fn secret_keys(&self) -> &'static [&'static str] {
        &["token"]
    }

    fn build(&self, id: &str, values: &Values) -> Result<Arc<dyn Source>, CoreError> {
        let base_url = values
            .get("base_url")
            .ok_or_else(|| CoreError::InvalidConfig {
                msg: "a Jellyfin source needs a base_url".to_string(),
            })?;
        let base_url = validate_server_url(base_url)?;
        let token = values
            .get("token")
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| CoreError::InvalidConfig {
                msg: "a Jellyfin source needs a token".to_string(),
            })?;
        let user_id = values
            .get("user_id")
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| CoreError::InvalidConfig {
                msg: "a Jellyfin source needs a user_id".to_string(),
            })?;
        let client_id = values
            .get(crate::api::sources::CLIENT_ID_KEY)
            .map(String::as_str)
            .unwrap_or("lexis");
        Ok(Arc::new(JellyfinSource::new(
            id, &base_url, token, user_id, client_id,
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::testing::MemStore;
    use crate::api::LexisCore;
    use crate::ffi::LexisStream;
    use crate::index::queries::{list_titles, Filter, SortOrder};
    use crate::plex::fake::{query, FakeServer, Reply};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    static NOT_PAUSED: Pause = Pause::new();

    fn sample_jpeg() -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe0];
        bytes.extend_from_slice(&[0x42; 512]);
        bytes
    }

    #[test]
    fn url_validation_accepts_http_https_and_rejects_malformed() {
        assert_eq!(
            validate_server_url("https://media.example.com:8920/").unwrap(),
            "https://media.example.com:8920"
        );
        assert_eq!(
            validate_server_url("http://192.0.2.10:8096").unwrap(),
            "http://192.0.2.10:8096"
        );
        assert!(matches!(
            validate_server_url(""),
            Err(CoreError::InvalidConfig { .. })
        ));
        assert!(matches!(
            validate_server_url("media.example.com:8096"),
            Err(CoreError::InvalidConfig { .. })
        ));
        assert!(matches!(
            validate_server_url("http://"),
            Err(CoreError::InvalidConfig { .. })
        ));
        assert!(matches!(
            validate_server_url("ftp://media.example.com"),
            Err(CoreError::InvalidConfig { .. })
        ));
        assert!(matches!(
            validate_server_url("http://bad host.example.com"),
            Err(CoreError::InvalidConfig { .. })
        ));
    }

    #[test]
    fn iso8601_parser_handles_utc_fractional_and_offsets() {
        assert_eq!(parse_iso8601_unix("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_iso8601_unix("2024-03-15T18:30:00.0000000Z"),
            Some(1_710_527_400)
        );
        assert_eq!(
            parse_iso8601_unix("2024-03-15T20:30:00+02:00"),
            Some(1_710_527_400)
        );
        assert_eq!(parse_iso8601_unix("not-a-date"), None);
    }

    #[test]
    fn password_sign_in_sends_mediabrowser_headers_and_never_leaks_secrets() {
        let server = FakeServer::start(|req| {
            if req.url == "/Users/AuthenticateByName" {
                let auth = req.header("Authorization").unwrap_or("");
                if !auth.starts_with("MediaBrowser Client=\"Lexis\"")
                    || !auth.contains("DeviceId=\"install-42\"")
                    || req.header("X-Emby-Authorization") != Some(auth)
                {
                    return Reply::status(400);
                }
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap_or_default();
                if body["Username"] == "alice" && body["Pw"] == "right-pass" {
                    return Reply::json(
                        r#"{"AccessToken":"jf-tok","ServerName":"Home Jellyfin","User":{"Id":"user-7"}}"#,
                    );
                }
                return Reply::status(401);
            }
            Reply::status(404)
        });

        let ok = sign_in(
            &server.base_url,
            " alice ",
            "right-pass",
            None,
            "install-42",
        )
        .unwrap();
        assert_eq!(ok.token, "jf-tok");
        assert_eq!(ok.user_id, "user-7");
        assert_eq!(ok.server_name, "Home Jellyfin");

        let err = sign_in(&server.base_url, "alice", "wrong-pass", None, "install-42")
            .err()
            .unwrap();
        assert!(matches!(err, CoreError::Unauthorized { .. }));
        let msg = err.to_string();
        assert!(
            !msg.contains("wrong-pass") && !msg.contains(&server.base_url),
            "{msg}"
        );
    }

    #[test]
    fn api_key_sign_in_finds_the_named_user_and_asks_the_server_its_name() {
        let server = FakeServer::start(|req| match req.url.as_str() {
            "/Users" if req.header("X-Emby-Token") == Some("api-key-123") => {
                Reply::json(r#"[{"Id":"user-1","Name":"Admin"},{"Id":"user-99","Name":"Bob"}]"#)
            }
            "/Users" => Reply::status(401),
            "/System/Info/Public" => Reply::json(r#"{"ServerName":"Studio Emby"}"#),
            _ => Reply::status(404),
        });

        let auth = sign_in(&server.base_url, "bob", "", Some("api-key-123"), "dev-1").unwrap();
        assert_eq!(auth.token, "api-key-123");
        assert_eq!(auth.user_id, "user-99");
        assert_eq!(auth.server_name, "Studio Emby");

        let bad = sign_in(&server.base_url, "bob", "", Some("wrong-key"), "dev-1")
            .err()
            .unwrap();
        assert!(matches!(bad, CoreError::Unauthorized { .. }));
        assert!(!bad.to_string().contains("wrong-key"));
        let nobody = sign_in(&server.base_url, "carol", "", Some("api-key-123"), "dev-1");
        assert!(matches!(nobody, Err(CoreError::InvalidConfig { .. })));
    }

    #[test]
    fn paginated_scan_indexes_movies_series_episodes_streams_and_userdata() {
        let server = FakeServer::start(|req| {
            if req.header("X-Emby-Token") != Some("tok-scan") {
                return Reply::status(401);
            }
            if req.url == "/Users/u1/Views" {
                return Reply::json(
                    &serde_json::json!({
                        "Items": [
                            { "Id": "v-movies", "Name": "Movies", "CollectionType": "movies" },
                            { "Id": "v-shows", "Name": "TV Shows", "CollectionType": "tvshows" },
                            { "Id": "v-music", "Name": "Music", "CollectionType": "music" }
                        ]
                    })
                    .to_string(),
                );
            }
            if req.url.starts_with("/Users/u1/Items") {
                let kind = query(&req.url, "IncludeItemTypes").unwrap_or_default();
                let start: usize = query(&req.url, "StartIndex")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let limit: usize = query(&req.url, "Limit")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(200);

                let all: Vec<serde_json::Value> = match kind.as_str() {
                    "Movie" => vec![
                        serde_json::json!({
                            "Id": "mov-1",
                            "Name": "Orbit Horizon",
                            "Type": "Movie",
                            "Overview": "A deep space mission across the outer rim.",
                            "ProductionYear": 2023,
                            "PremiereDate": "2023-10-12T00:00:00.0000000Z",
                            "DateCreated": "2024-02-10T12:00:00Z",
                            "CommunityRating": 8.4,
                            "CriticRating": 91.0,
                            "Genres": ["Sci-Fi", "Drama"],
                            "ProviderIds": { "Tmdb": "123456", "Imdb": "tt9999999" },
                            "People": [
                                { "Name": "Claire Moreau", "Type": "Director" },
                                { "Name": "Elena Vance", "Role": "Commander", "Type": "Actor" },
                                { "Name": "Marcus Lin", "Role": "Navigator", "Type": "Actor" },
                                { "Name": "Sora Sato", "Type": "Composer" }
                            ],
                            "ImageTags": { "Primary": "ptag1", "Logo": "ltag1" },
                            "BackdropImageTags": ["btag1"],
                            "RunTimeTicks": 72_000_000_000i64,
                            "MediaSources": [{
                                "Id": "ms-mov-1",
                                "Size": 25_000_000_000u64,
                                "RunTimeTicks": 72_000_000_000i64,
                                "MediaStreams": [
                                    {
                                        "Type": "Video",
                                        "Codec": "hevc",
                                        "Width": 3840,
                                        "Height": 2160,
                                        "VideoRange": "HDR",
                                        "VideoRangeType": "DOVIWithHDR10"
                                    },
                                    {
                                        "Type": "Audio",
                                        "Codec": "truehd",
                                        "Channels": 8,
                                        "Language": "eng",
                                        "DisplayTitle": "English TrueHD 7.1 Atmos",
                                        "IsDefault": true
                                    },
                                    {
                                        "Type": "Audio",
                                        "Codec": "eac3",
                                        "Channels": 6,
                                        "Language": "fre"
                                    },
                                    {
                                        "Type": "Subtitle",
                                        "Codec": "subrip",
                                        "Language": "eng",
                                        "IsExternal": false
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
                                "PlaybackPositionTicks": 12_000_000_000i64,
                                "PlayCount": 0,
                                "Played": false,
                                "LastPlayedDate": "2024-03-15T18:30:00Z"
                            }
                        }),
                        serde_json::json!({
                            "Id": "mov-2",
                            "Name": "Quiet Harbor",
                            "Type": "Movie",
                            "Overview": "A coastal mystery.",
                            "ProductionYear": 2021,
                            "Genres": ["Thriller"],
                            "ProviderIds": { "Tmdb": "654321" },
                            "ImageTags": { "Primary": "ptag2" },
                            "RunTimeTicks": 54_000_000_000i64,
                            "MediaSources": [{
                                "Id": "ms-mov-2",
                                "Size": 4_000_000_000u64,
                                "MediaStreams": [
                                    { "Type": "Video", "Codec": "h264", "Width": 1920, "Height": 1080, "VideoRange": "SDR" },
                                    { "Type": "Audio", "Codec": "aac", "Channels": 2, "Language": "eng", "IsDefault": true }
                                ]
                            }],
                            "UserData": {
                                "PlaybackPositionTicks": 0,
                                "PlayCount": 2,
                                "Played": true,
                                "LastPlayedDate": "2024-03-10T10:00:00Z"
                            }
                        }),
                    ],
                    "Series" => vec![serde_json::json!({
                        "Id": "ser-1",
                        "Name": "Signal Line",
                        "Type": "Series",
                        "Overview": "Transmissions from an orbital relay.",
                        "ProductionYear": 2022,
                        "Genres": ["Sci-Fi"],
                        "ProviderIds": { "Tmdb": "777001" },
                        "ImageTags": { "Primary": "stag1" },
                        "BackdropImageTags": ["sbtag1"]
                    })],
                    "Episode" => vec![
                        serde_json::json!({
                            "Id": "ep-1",
                            "Name": "First Contact",
                            "Type": "Episode",
                            "Overview": "The beacon activates.",
                            "SeriesName": "Signal Line",
                            "SeriesId": "ser-1",
                            "ParentIndexNumber": 1,
                            "IndexNumber": 1,
                            "ProductionYear": 2022,
                            "ImageTags": { "Primary": "ep1tag" },
                            "RunTimeTicks": 27_000_000_000i64,
                            "MediaSources": [{
                                "Id": "ms-ep-1",
                                "Size": 1_500_000_000u64,
                                "MediaStreams": [
                                    { "Type": "Video", "Codec": "hevc", "Width": 1920, "Height": 1080, "ColorTransfer": "smpte2084" },
                                    { "Type": "Audio", "Codec": "eac3", "Channels": 6, "Language": "eng", "IsDefault": true }
                                ]
                            }],
                            "UserData": { "Played": true, "PlayCount": 1, "PlaybackPositionTicks": 0 }
                        }),
                        serde_json::json!({
                            "Id": "ep-2",
                            "Name": "Drift",
                            "Type": "Episode",
                            "Overview": "Telemetry diverges.",
                            "SeriesName": "Signal Line",
                            "SeriesId": "ser-1",
                            "ParentIndexNumber": 1,
                            "IndexNumber": 2,
                            "ProductionYear": 2022,
                            "ImageTags": { "Primary": "ep2tag" },
                            "RunTimeTicks": 28_000_000_000i64,
                            "MediaSources": [{
                                "Id": "ms-ep-2",
                                "Size": 1_600_000_000u64,
                                "MediaStreams": [
                                    { "Type": "Video", "Codec": "hevc", "Width": 1920, "Height": 1080 }
                                ]
                            }]
                        }),
                    ],
                    _ => Vec::new(),
                };

                let total = all.len();
                let slice: Vec<_> = all.into_iter().skip(start).take(limit).collect();
                return Reply::json(
                    &serde_json::json!({
                        "Items": slice,
                        "TotalRecordCount": total
                    })
                    .to_string(),
                );
            }
            Reply::status(404)
        });

        let db = Writer::new(Db::open_in_memory().unwrap());
        // Force page_size = 1 to exercise multi-page pagination cleanly.
        let source = JellyfinSource::new("jf1", &server.base_url, "tok-scan", "u1", "dev-1")
            .with_page_size(1);

        let stats = source.pull(&db, &NOT_PAUSED, true).unwrap();
        assert_eq!(stats.files_seen, 4);
        assert_eq!(stats.files_upserted, 4);
        assert_eq!(stats.files_removed, 0);

        // Verify pagination happened (>1 page requested for movies & episodes).
        let movie_reqs = server
            .requests()
            .into_iter()
            .filter(|r| r.url.contains("IncludeItemTypes=Movie"))
            .count();
        assert_eq!(movie_reqs, 2);

        let db_guard = db.lock();
        let movies = list_titles(
            &db_guard,
            MediaKind::Movie,
            &Filter::default(),
            SortOrder::Name,
            0,
            10,
        )
        .unwrap();
        assert_eq!(movies.len(), 2);
        let orbit = movies.iter().find(|m| m.name == "Orbit Horizon").unwrap();
        assert_eq!(orbit.year, Some(2023));

        let meta = db_guard.metadata(orbit.id).unwrap().unwrap();
        assert_eq!(meta.tmdb_id, Some(123_456));
        assert_eq!(meta.director_names, "Claire Moreau");
        assert_eq!(meta.composer_names, "Sora Sato");
        assert!(meta.cast_names.contains("Elena Vance"));
        assert_eq!(
            meta.poster_path.as_deref(),
            Some("/Items/mov-1/Images/Primary?tag=ptag1")
        );
        assert_eq!(
            meta.backdrop_path.as_deref(),
            Some("/Items/mov-1/Images/Backdrop?tag=btag1")
        );

        let (res, codec, dr, acodec, ach, atmos, alang, slang, path): (
            String,
            String,
            String,
            String,
            u32,
            bool,
            String,
            String,
            String,
        ) = db_guard
            .conn()
            .query_row(
                "SELECT video_resolution, video_codec, dynamic_range, audio_codec,
                        audio_channels, atmos, audio_languages, subtitle_languages, path
                 FROM files WHERE title_id = ?1",
                rusqlite::params![orbit.id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(res, "4k");
        assert_eq!(codec, "hevc");
        assert_eq!(dr, "dolby_vision");
        assert_eq!(acodec, "truehd");
        assert_eq!(ach, 8);
        assert!(atmos);
        assert_eq!(alang, "en,fr");
        assert_eq!(slang, "en,fr");
        assert_eq!(
            path,
            "/Videos/mov-1/stream?static=true&mediaSourceId=ms-mov-1"
        );

        // Verify UserData resume position (12_000_000_000 ticks = 1200 seconds)
        let (pos, watched): (f64, bool) = db_guard
            .conn()
            .query_row(
                "SELECT w.position_secs, w.watched FROM watch_state w
                 JOIN files f ON f.id = w.file_id WHERE f.title_id = ?1",
                rusqlite::params![orbit.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!((pos - 1200.0).abs() < 0.01);
        assert!(!watched);

        // Verify Series + Episodes
        let shows = list_titles(
            &db_guard,
            MediaKind::Show,
            &Filter::default(),
            SortOrder::Name,
            0,
            10,
        )
        .unwrap();
        assert_eq!(shows.len(), 1);
        assert_eq!(shows[0].name, "Signal Line");
        assert_eq!(shows[0].file_count, 2);
        let show_meta = db_guard.metadata(shows[0].id).unwrap().unwrap();
        assert_eq!(show_meta.tmdb_id, Some(777_001));
    }

    #[test]
    fn a_film_finished_elsewhere_is_seen_though_the_server_dates_it_before_this_devices_row() {
        let played = Arc::new(AtomicBool::new(false));
        let ends = played.clone();
        let server = FakeServer::start(move |req| {
            if req.url == "/Users/u1/Views" {
                return Reply::json(
                    r#"{"Items":[{"Id":"v1","Name":"Movies","CollectionType":"movies"}]}"#,
                );
            }
            // a server moves the date as a play begins, never as it goes on or ends
            Reply::json(&format!(
                r#"{{"TotalRecordCount":1,"Items":[{{"Id":"mov-1","Name":"Quiet Harbor","Type":"Movie",
                    "RunTimeTicks":60000000000,"MediaSources":[{{"Id":"ms-1","Size":1}}],
                    "UserData":{{"PlaybackPositionTicks":6000000000,"Played":{},
                                "LastPlayedDate":"2024-03-10T10:00:00Z"}}}}]}}"#,
                ends.load(Ordering::SeqCst)
            ))
        });
        let db = Writer::new(Db::open_in_memory().unwrap());
        let source = JellyfinSource::new("jf1", &server.base_url, "tok", "u1", "dev-1");
        source.pull(&db, &NOT_PAUSED, true).unwrap();
        let path = JellyfinSource::stream_path("mov-1", "ms-1");
        let file_id = db.lock().file_id("jf1", &path).unwrap().unwrap();
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
        let left_here = |at: i64| {
            let here = WatchRecord {
                file_id,
                position_secs: 1200.0,
                duration_secs: 6000.0,
                watched: false,
                plays: 0,
                updated_at: at,
            };
            (db.lock().upsert_watch_state(&here, WatchAuthority::Report)).unwrap();
        };
        let row = || db.lock().watch_state(file_id).unwrap().unwrap();

        left_here(now - 60);
        played.store(true, Ordering::SeqCst);
        source.pull(&db, &NOT_PAUSED, true).unwrap();
        assert!(row().watched);

        // a row written since the walk began stands
        left_here(now + 60);
        source.pull(&db, &NOT_PAUSED, true).unwrap();
        assert_eq!(row().position_secs, 1200.0);
    }

    #[test]
    fn direct_play_stream_reads_sequentially_and_seeks_with_range_headers() {
        let payload: Vec<u8> = (0..600_000u32).map(|i| ((i * 17) % 251) as u8).collect();
        let served = payload.clone();
        let server = FakeServer::start(move |req| {
            if req.header("X-Emby-Token") != Some("stream-tok") {
                return Reply::status(401);
            }
            if req.url == "/Videos/mov-1/stream?static=true&mediaSourceId=ms-1" {
                let range = req.header("Range").unwrap_or("bytes=0-");
                let (from, to) = range.trim_start_matches("bytes=").split_once('-').unwrap();
                let start: usize = from.parse().unwrap_or(0);
                let end = to
                    .parse::<usize>()
                    .unwrap_or(served.len() - 1)
                    .min(served.len() - 1);
                return Reply {
                    status: 206,
                    headers: vec![(
                        "Content-Range".to_string(),
                        format!("bytes {start}-{end}/{}", served.len()),
                    )],
                    body: served[start..=end].to_vec(),
                };
            }
            Reply::status(404)
        });

        let source = JellyfinSource::new("jf1", &server.base_url, "stream-tok", "u1", "dev-1");
        let path = JellyfinSource::stream_path("mov-1", "ms-1");
        let reader = source.open(&path).unwrap();
        let mut stream = LexisStream::from_reader(reader);

        assert_eq!(stream.size().unwrap(), payload.len() as u64);

        // Sequential read from start
        let mut head = vec![0u8; 4096];
        assert_eq!(stream.read_at(0, &mut head).unwrap(), 4096);
        assert_eq!(head, payload[0..4096]);

        // Sequential continuation inside first buffered chunk (no extra HTTP request)
        let mut next = vec![0u8; 4096];
        assert_eq!(stream.read_at(4096, &mut next).unwrap(), 4096);
        assert_eq!(next, payload[4096..8192]);
        assert_eq!(server.requests().len(), 1);

        // Seek far forward past initial 256 KiB window -> issues exact Range request
        let mut tail = vec![0u8; 2048];
        assert_eq!(stream.read_at(500_000, &mut tail).unwrap(), 2048);
        assert_eq!(tail, payload[500_000..502_048]);
        assert_eq!(server.requests().len(), 2);
        assert_eq!(
            server.requests()[0].header("X-Emby-Token"),
            Some("stream-tok")
        );
        assert!(server.requests()[1]
            .header("Range")
            .unwrap()
            .starts_with("bytes=500000-"));
    }

    #[test]
    fn a_files_marks_are_its_segments_completed_by_its_chapters() {
        let segments = std::sync::atomic::AtomicBool::new(true);
        let server = FakeServer::start(move |req| match req.url.as_str() {
            "/MediaSegments/ep-1" if segments.swap(false, Ordering::SeqCst) => Reply::json(
                r#"{"Items":[{"Type":"Intro","StartTicks":300000000,"EndTicks":900000000},
                    {"Type":"Preview","StartTicks":0,"EndTicks":100000000}]}"#,
            ),
            "/Users/u1/Items/ep-1" => Reply::json(
                r#"{"RunTimeTicks":24000000000,"Chapters":[
                    {"Name":"Intro","StartPositionTicks":310000000},
                    {"Name":"Chapter 2","StartPositionTicks":910000000},
                    {"Name":"End Credits","StartPositionTicks":23000000000}]}"#,
            ),
            _ => Reply::status(404),
        });
        let source = JellyfinSource::new("jf1", &server.base_url, "tok", "u1", "dev-1");
        let marks = || {
            let marks = source.markers("ep-1").unwrap();
            let marks = marks.iter().map(|m| (m.kind, m.start_secs, m.end_secs));
            marks.collect::<Vec<_>>()
        };
        let credits = (SkipKind::Credits, 2300.0, 2400.0);
        assert_eq!(marks(), [(SkipKind::Intro, 30.0, 90.0), credits]);
        // an older server has no segments
        assert_eq!(marks(), [(SkipKind::Intro, 31.0, 91.0), credits]);
    }

    #[test]
    fn watch_sync_reports_played_unplayed_and_progress_ticks() {
        let server = FakeServer::start(|req| {
            if req.header("X-Emby-Token") != Some("sync-tok") {
                return Reply::status(401);
            }
            Reply::json("{}")
        });

        let source = JellyfinSource::new("jf1", &server.base_url, "sync-tok", "u42", "dev-1");
        let ws = source.watch_sync().unwrap();

        ws.timeline("item-9", PlaybackState::Playing, 125.5, 3600.0)
            .unwrap();
        ws.timeline("item-9", PlaybackState::Paused, 200.0, 3600.0)
            .unwrap();
        ws.timeline("item-9", PlaybackState::Stopped, 250.0, 3600.0)
            .unwrap();
        ws.scrobble("item-9").unwrap();
        ws.unscrobble("item-9").unwrap();

        let reqs = server.requests();
        assert_eq!(reqs.len(), 5);

        assert_eq!(reqs[0].method, "POST");
        assert!(reqs[0]
            .url
            .starts_with("/Users/u42/PlayingItems/item-9/Progress"));
        let b0: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!(b0["PositionTicks"], 1_255_000_000i64);
        assert_eq!(b0["IsPaused"], false);

        assert_eq!(reqs[1].method, "POST");
        assert!(reqs[1]
            .url
            .starts_with("/Users/u42/PlayingItems/item-9/Progress"));
        let b1: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert_eq!(b1["PositionTicks"], 2_000_000_000i64);
        assert_eq!(b1["IsPaused"], true);

        assert_eq!(reqs[2].method, "POST");
        assert!(reqs[2]
            .url
            .starts_with("/Users/u42/PlayingItems/item-9/Stopped"));
        let b2: serde_json::Value = serde_json::from_slice(&reqs[2].body).unwrap();
        assert_eq!(b2["PositionTicks"], 2_500_000_000i64);

        assert_eq!(reqs[3].method, "POST");
        assert_eq!(reqs[3].url, "/Users/u42/PlayedItems/item-9");

        assert_eq!(reqs[4].method, "DELETE");
        assert_eq!(reqs[4].url, "/Users/u42/PlayedItems/item-9");
    }

    #[test]
    fn artwork_fetches_primary_poster_and_backdrop_into_local_cache() {
        let img = sample_jpeg();
        let served = img.clone();
        let server = FakeServer::start(move |req| {
            if req.url == "/Users/AuthenticateByName" {
                return Reply::json(
                    r#"{"AccessToken":"art-tok","User":{"Id":"u1"},"ServerName":"ArtSrv"}"#,
                );
            }
            if req.header("X-Emby-Token") != Some("art-tok") {
                return Reply::status(401);
            }
            if req.url == "/Users/u1/Views" {
                return Reply::json(
                    r#"{"Items":[{"Id":"v1","Name":"Movies","CollectionType":"movies"}]}"#,
                );
            }
            if req.url.starts_with("/Users/u1/Items") {
                return Reply::json(
                    &serde_json::json!({
                        "Items": [{
                            "Id": "mov-art",
                            "Name": "Solar Drift",
                            "Type": "Movie",
                            "ProductionYear": 2024,
                            "ImageTags": { "Primary": "p1" },
                            "BackdropImageTags": ["b1"],
                            "MediaSources": [{ "Id": "ms-art", "Size": 1000 }]
                        }],
                        "TotalRecordCount": 1
                    })
                    .to_string(),
                );
            }
            if req.url.starts_with("/Items/mov-art/Images/Primary")
                || req.url.starts_with("/Items/mov-art/Images/Backdrop")
            {
                return Reply {
                    status: 200,
                    headers: vec![("Content-Type".into(), "image/jpeg".into())],
                    body: served.clone(),
                };
            }
            Reply::status(404)
        });

        let cache = tempfile::tempdir().unwrap();
        let store = Arc::new(MemStore::default());
        let core = LexisCore::new(cache.path().to_string_lossy().into_owned(), store).unwrap();
        core.add_jellyfin_source(
            server.base_url.clone(),
            "alice".into(),
            "pw".into(),
            None,
            None,
        )
        .unwrap();
        core.scan_all(true).unwrap();

        let movies = core
            .list_titles(crate::api::library::ApiMediaKind::Movie, 0, 10)
            .unwrap();
        assert_eq!(movies.len(), 1);
        let title_id = movies[0].id;

        let poster = core
            .artwork_file(title_id, ArtKind::Poster)
            .unwrap()
            .unwrap();
        let backdrop = core
            .artwork_file(title_id, ArtKind::Backdrop)
            .unwrap()
            .unwrap();
        assert_eq!(std::fs::read(&poster).unwrap(), img);
        assert_eq!(std::fs::read(&backdrop).unwrap(), img);

        let reqs = server.requests();
        let poster_req = reqs
            .iter()
            .find(|r| r.url.starts_with("/Items/mov-art/Images/Primary"))
            .unwrap();
        assert!(
            poster_req.url.contains("maxWidth=600&quality=90"),
            "{}",
            poster_req.url
        );
        assert_eq!(poster_req.header("X-Emby-Token"), Some("art-tok"));

        let backdrop_req = reqs
            .iter()
            .find(|r| r.url.starts_with("/Items/mov-art/Images/Backdrop"))
            .unwrap();
        assert!(
            backdrop_req.url.contains("maxWidth=1920&quality=90"),
            "{}",
            backdrop_req.url
        );
        assert_eq!(backdrop_req.header("X-Emby-Token"), Some("art-tok"));
    }

    #[test]
    fn unreachable_server_returns_source_unavailable_cleanly() {
        // Bind and immediately drop a TCP listener to obtain an unused loopback port.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let dead_url = format!("http://127.0.0.1:{port}");

        let auth_err = sign_in(&dead_url, "alice", "secret-pw", None, "install-1")
            .err()
            .unwrap();
        assert!(matches!(auth_err, CoreError::SourceUnavailable { .. }));
        assert!(!auth_err.to_string().contains("secret-pw"));

        let cache = tempfile::tempdir().unwrap();
        let store = Arc::new(MemStore::default());
        let core = LexisCore::new(cache.path().to_string_lossy().into_owned(), store).unwrap();
        let mut values = HashMap::new();
        values.insert("base_url".into(), dead_url);
        values.insert("user_id".into(), "u1".into());
        values.insert("token".into(), "super-secret-tok".into());
        let id = core.add_source("jellyfin".into(), values).unwrap();

        let report = core.scan_all(true).unwrap();
        let failed = report.per_source.iter().find(|s| s.id == id).unwrap();
        let err = failed.error.as_deref().unwrap();
        assert!(!err.contains("super-secret-tok"), "{err}");
    }
}
