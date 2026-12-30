//! Bridges `LexisCore`'s `LexisStream` (local files or authenticated Plex range
//! streams) into Stitch's media sources, a profile's or an in-process page's,
//! keeping credentials and filesystem paths strictly inside Rust.

use crate::store::random_token_128;
use lexis_core::api::CoreError;
use lexis_core::ffi::LexisStream;
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;

/// Hard upper bound for external sidecar subtitle files (4 MiB).
pub const MAX_SUBTITLE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SIDECAR_SUBTITLES: usize = 32;

/// Supported external sidecar subtitle container formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleFormat {
    Srt,
    Vtt,
    Ass,
}

/// Internal sidecar subtitle entry kept strictly inside Rust (`path` never leaves the host).
#[derive(Debug, Clone)]
pub struct SidecarSubtitle {
    pub id: String,
    pub label: String,
    pub lang: String,
    pub format: SubtitleFormat,
    pub path: PathBuf,
}

/// Public subtitle metadata returned by `POST /api/play`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubtitleTrackInfo {
    pub id: String,
    pub label: String,
    pub lang: String,
    pub url: String,
}

/// Failure modes when loading a sidecar subtitle for HTTP serving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubtitleLoadError {
    TooLarge,
    Io(String),
}

#[cfg(any(feature = "stitch", test))]
use lexis_core::source::Outlook;
#[cfg(any(feature = "stitch", test))]
use std::collections::VecDeque;
#[cfg(feature = "stitch")]
use std::ffi::c_void;
#[cfg(any(feature = "stitch", test))]
use std::time::{Duration, Instant};
#[cfg(feature = "stitch")]
use stitch_embed::{StitchMediaSource, StitchStatus, StitchText};
#[cfg(feature = "stitch")]
use stitch_sdk::window::WindowApp;

/// Size of the one buffer each media I/O thread reuses for every read and
/// write to Stitch; cancellation is checked between chunks.
#[cfg(any(feature = "stitch", test))]
const WRITE_CHUNK_BYTES: usize = 512 * 1024;
/// The pause before a source that failed is asked again: doubled each time, up to the longest.
#[cfg(any(feature = "stitch", test))]
const FIRST_PAUSE: Duration = Duration::from_millis(500);
#[cfg(any(feature = "stitch", test))]
const LONGEST_PAUSE: Duration = Duration::from_secs(8);
/// How long a source within reach is asked again while it gives nothing but failures.
#[cfg(any(feature = "stitch", test))]
const PATIENCE: Duration = Duration::from_mins(1);

/// Safe Rust wrapper around one open `LexisStream` backing a playback session.
pub struct MediaSession {
    session_id: String,
    title_id: i64,
    /// None for a trailer: with no file there is nothing to report a position or a watch on.
    file_id: Option<i64>,
    file_size: u64,
    // Serialize cursor access without making close wait for network I/O.
    reader: Mutex<()>,
    stream: Mutex<Option<LexisStream>>,
    subtitles: Vec<SidecarSubtitle>,
    closed: AtomicBool,
    #[cfg(any(feature = "stitch", test))]
    reads: Mutex<VecDeque<ReadJob>>,
    #[cfg(any(feature = "stitch", test))]
    available: parking_lot::Condvar,
    bytes_read: AtomicU64,
}

impl MediaSession {
    pub fn new(
        session_id: String,
        title_id: i64,
        file_id: Option<i64>,
        mut stream: LexisStream,
        subtitles: Vec<SidecarSubtitle>,
    ) -> std::io::Result<Arc<Self>> {
        let file_size = stream.size()?;
        Ok(Arc::new(Self {
            session_id,
            title_id,
            file_id,
            file_size,
            reader: Mutex::new(()),
            stream: Mutex::new(Some(stream)),
            subtitles,
            closed: AtomicBool::new(false),
            #[cfg(any(feature = "stitch", test))]
            reads: Mutex::default(),
            #[cfg(any(feature = "stitch", test))]
            available: parking_lot::Condvar::new(),
            bytes_read: AtomicU64::new(0),
        }))
    }

    pub fn subtitle(&self, idx: usize) -> Option<&SidecarSubtitle> {
        self.subtitles.get(idx)
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn title_id(&self) -> i64 {
        self.title_id
    }

    pub fn file_id(&self) -> Option<i64> {
        self.file_id
    }

    pub fn size(&self) -> u64 {
        self.file_size
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Reads the bytes available at `offset`, at most `buf.len()`, without
    /// waiting to fill `buf`; `0` when closed or at EOF.
    pub fn read_into(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.is_closed() || offset >= self.file_size {
            return Ok(0);
        }
        let to_read = buf.len().min((self.file_size - offset) as usize);
        let _reader = self.reader.lock();
        let Some(mut stream) = self.stream.lock().take() else {
            return Ok(0);
        };
        let result = stream.read_some(offset, &mut buf[..to_read]);
        let mut slot = self.stream.lock();
        if self.is_closed() {
            return Ok(0);
        }
        *slot = Some(stream);
        let n = result?;
        self.bytes_read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }

    /// Reads up to `len` bytes starting at `offset`. Clamps cleanly at EOF and
    /// returns an empty `Vec` if `offset >= size()`, `len == 0`, or closed.
    pub fn read_at(&self, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
        if self.is_closed() || len == 0 || offset >= self.file_size {
            return Ok(Vec::new());
        }
        let remaining = (self.file_size - offset) as usize;
        let to_read = len.min(remaining);
        let mut buf = vec![0u8; to_read];
        let mut filled = 0;
        while filled < to_read {
            match self.read_into(offset + filled as u64, &mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(_) if filled > 0 => break,
                Err(e) => return Err(e),
            }
        }
        buf.truncate(filled);
        Ok(buf)
    }

    /// Bytes served so far: the player derives its stream rate from two samples.
    pub fn bytes_read(&self) -> u64 {
        self.bytes_read.load(Ordering::Relaxed)
    }

    #[cfg(any(feature = "stitch", test))]
    fn queue_read(&self, stream: u64, offset: u64, length: u64) {
        let mut reads = self.reads.lock();
        if !self.is_closed() {
            reads.push_back(ReadJob {
                stream,
                offset,
                end: offset.saturating_add(length).min(self.file_size),
                due: Instant::now(),
                pause: FIRST_PAUSE,
                failing: None,
            });
            self.available.notify_one();
        }
    }

    // The single reader leaves its job queued until completion or cancellation.
    #[cfg(any(feature = "stitch", test))]
    fn next_read(&self) -> Option<ReadJob> {
        let mut reads = self.reads.lock();
        loop {
            if self.is_closed() {
                return reads.front().copied();
            }
            match reads.iter().min_by_key(|read| read.due).copied() {
                Some(read) if read.due <= Instant::now() => return Some(read),
                Some(read) => {
                    self.available.wait_until(&mut reads, read.due);
                }
                None => self.available.wait(&mut reads),
            }
        }
    }

    #[cfg(any(feature = "stitch", test))]
    fn finish_read(&self, stream: u64) -> bool {
        let mut reads = self.reads.lock();
        let Some(index) = reads.iter().position(|job| job.stream == stream) else {
            return false;
        };
        reads.remove(index);
        self.available.notify_one();
        true
    }

    /// Reads for the queued streams until the session closes: `write` answers whether a stream took its
    /// bytes, `end` is called for one that is over and that its player has not closed.
    #[cfg(any(feature = "stitch", test))]
    fn serve(&self, write: impl Fn(u64, &[u8]) -> bool, end: impl Fn(u64)) {
        let mut io_buf = vec![0u8; WRITE_CHUNK_BYTES];
        let mut served = None;
        'reads: while let Some(mut job) = self.next_read() {
            let stream = job.stream;
            let current = || self.reads.lock().iter().any(|read| read.stream == stream);
            while job.offset < job.end && current() {
                let want = ((job.end - job.offset) as usize).min(io_buf.len());
                match self.read_into(job.offset, &mut io_buf[..want]) {
                    Ok(n) if n > 0 && current() => {
                        // the server is back: what waited for it, and that alone, is asked at once
                        let now = Instant::now();
                        served = Some(now);
                        for read in self.reads.lock().iter_mut() {
                            if read.failing.is_none() {
                                read.due = read.due.min(now);
                                read.pause = FIRST_PAUSE;
                            }
                        }
                        if !write(stream, &io_buf[..n]) {
                            break;
                        }
                        job.offset += n as u64;
                        job.pause = FIRST_PAUSE;
                        job.failing = None;
                    }
                    Ok(_) => break,
                    // What is buffered plays on meanwhile.
                    Err(e) => {
                        let now = Instant::now();
                        job.failing = match Outlook::of(&e) {
                            // away for it alone once others were served since it was due
                            Outlook::Away => (served >= Some(job.due)).then_some(now),
                            Outlook::Passing => job.failing.or(Some(now)),
                            Outlook::Definite => break,
                        };
                        if job.failing.is_some_and(|since| now - since >= PATIENCE) {
                            break;
                        }
                        job.due = now + job.pause;
                        job.pause = (job.pause * 2).min(LONGEST_PAUSE);
                        let mut reads = self.reads.lock();
                        if let Some(read) = reads.iter_mut().find(|read| read.stream == stream) {
                            *read = job;
                        }
                        continue 'reads;
                    }
                }
            }
            if self.finish_read(stream) {
                end(stream);
            }
        }
    }

    /// An in-flight read owns the stream until it returns, discarding its result on close.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        #[cfg(any(feature = "stitch", test))]
        {
            let _reads = self.reads.lock();
            self.available.notify_one();
        }
        let _ = self.stream.lock().take();
    }
}

/// Information returned to `/api/play` once a playback session is registered.
#[derive(Debug, Clone)]
pub struct OpenedPlayback {
    pub session_id: String,
    pub url: String,
    pub file_size: u64,
    pub is_stitch_source: bool,
    pub subtitles: Vec<SubtitleTrackInfo>,
}

struct ActivePlayback {
    session: Arc<MediaSession>,
    stitch_registration: Option<StitchRegistration>,
}

struct StitchRegistration {
    #[cfg(feature = "stitch")]
    host: Host,
    #[cfg(feature = "stitch")]
    source_url: String,
}

/// Who plays the media: a Stitch profile and the exact origin of its UI, or a page of this process.
#[derive(Clone)]
pub enum Host {
    Profile(u64, String),
    Page(u64),
}

// A page is called on the main thread alone, but for what it reads.
#[cfg(feature = "stitch")]
impl Host {
    fn origin(&self) -> &str {
        match self {
            #[cfg(not(one_process))]
            Self::Profile(_, origin) => origin,
            _ => "",
        }
    }

    fn add(&self, session: Arc<MediaSession>, hdr10: bool) -> Result<String, String> {
        let add = {
            let host = self.clone();
            move || {
                let origin = host.origin();
                let source = StitchMediaSource {
                    origin: StitchText {
                        text: origin.as_ptr(),
                        length: origin.len(),
                    },
                    open: Some(on_stitch_open),
                    close: Some(on_stitch_close),
                    release: Some(on_stitch_release),
                    context: Arc::into_raw(session) as *mut c_void,
                    hdr10,
                };
                let mut url = [0u8; stitch_embed::STITCH_MEDIA_SOURCE_URL];
                // SAFETY: `source`, `origin` and `url` outlive the call, which releases the
                // session when it fails.
                let status = unsafe {
                    match host {
                        #[cfg(not(one_process))]
                        Self::Profile(raw, _) => stitch_embed::stitch_profile_add_media_source(
                            stitch_embed::StitchProfile { raw },
                            &source,
                            url.as_mut_ptr(),
                        ),
                        #[cfg(one_process)]
                        Self::Profile(..) => StitchStatus::Unsupported,
                        Self::Page(page) => stitch_embed::stitch_page_add_media_source(
                            page,
                            &source,
                            url.as_mut_ptr(),
                        ),
                    }
                };
                match status {
                    StitchStatus::Ok => Ok(String::from_utf8_lossy(&url).into_owned()),
                    status => Err(format!("Stitch refused the media source: {status:?}")),
                }
            }
        };
        match self {
            Self::Profile(..) => add(),
            Self::Page(_) => {
                let (tell, told) = std::sync::mpsc::sync_channel(1);
                WindowApp::post(move || {
                    let _ = tell.send(add());
                });
                told.recv().map_err(|e| e.to_string())?
            }
        }
    }

    fn remove(self, url: String) {
        // SAFETY: `url` is readable for its length.
        match self {
            #[cfg(not(one_process))]
            Self::Profile(raw, _) => unsafe {
                let profile = stitch_embed::StitchProfile { raw };
                stitch_embed::stitch_profile_remove_media_source(profile, url.as_ptr(), url.len());
            },
            #[cfg(one_process)]
            Self::Profile(..) => {}
            Self::Page(page) => WindowApp::post(move || unsafe {
                stitch_embed::stitch_page_remove_media_source(page, url.as_ptr(), url.len());
            }),
        }
    }

    fn write(&self, stream: u64, size: u64, bytes: &[u8]) -> StitchStatus {
        let (at, length) = (bytes.as_ptr(), bytes.len());
        // SAFETY: `bytes` is readable for its length.
        match *self {
            #[cfg(not(one_process))]
            Self::Profile(raw, _) => unsafe {
                let profile = stitch_embed::StitchProfile { raw };
                stitch_embed::stitch_profile_media_write(profile, stream, size, at, length)
            },
            #[cfg(one_process)]
            Self::Profile(..) => StitchStatus::Unsupported,
            Self::Page(page) => unsafe {
                stitch_embed::stitch_page_media_write(page, stream, size, at, length)
            },
        }
    }

    fn end(&self, stream: u64) {
        match *self {
            #[cfg(not(one_process))]
            Self::Profile(raw, _) => {
                let profile = stitch_embed::StitchProfile { raw };
                stitch_embed::stitch_profile_media_end(profile, stream);
            }
            #[cfg(one_process)]
            Self::Profile(..) => {}
            Self::Page(page) => {
                stitch_embed::stitch_page_media_end(page, stream);
            }
        }
    }
}

impl ActivePlayback {
    fn teardown(self) {
        self.session.close();
        #[cfg(feature = "stitch")]
        if let Some(reg) = self.stitch_registration {
            reg.host.remove(reg.source_url);
        }
        #[cfg(not(feature = "stitch"))]
        let _ = self.stitch_registration;
    }
}

#[derive(Default)]
struct RegistryState {
    active: Option<ActivePlayback>,
    /// The session each file's position is heard from: the last one opened on it, until it stops. Another
    /// file opening first does not silence it.
    heard: HashMap<i64, String>,
    host: Option<Host>,
}

impl RegistryState {
    fn session(&self, id: &str) -> Option<Arc<MediaSession>> {
        let session = &self.active.as_ref()?.session;
        (session.session_id() == id).then(|| session.clone())
    }
}

/// Owns at most one active playback session at a time, binding it to the
/// live Stitch `ProfileHandle` when running inside the native Stitch host.
#[derive(Default)]
pub struct MediaRegistry {
    // HTTP workers serialize session changes and their effects on background work.
    // Range reads use only state, even while the next file is opening.
    pub(crate) transition: Mutex<()>,
    state: Mutex<RegistryState>,
    /// What waits, outside the transition, for a live channel to open.
    opening: Mutex<Option<Opening>>,
}

/// Sends the stream that opened, or `None` once another play takes its place.
pub(crate) type Opening = Sender<Option<Result<LexisStream, CoreError>>>;

impl MediaRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Has the channel being opened give way to `by`, the next one or nothing.
    pub(crate) fn supersede(&self, by: Option<Opening>) {
        if let Some(before) = std::mem::replace(&mut *self.opening.lock(), by) {
            let _ = before.send(None);
        }
    }

    /// Has `host` play what opens from now on.
    pub fn attach(&self, host: Host) {
        self.state.lock().host = Some(host);
    }

    /// Lets the host go and tears down any active playback session.
    pub fn detach(&self) {
        let old = {
            let mut state = self.state.lock();
            state.host = None;
            state.active.take()
        };
        if let Some(old) = old {
            old.teardown();
        }
    }

    /// Opens a playback session for `stream`, replacing and closing any prior
    /// session so Stitch `AppSource` handles and file descriptors stay bounded.
    pub fn open(
        &self,
        title_id: i64,
        file_id: Option<i64>,
        stream: LexisStream,
        subtitles: Vec<SidecarSubtitle>,
        hdr10: bool,
    ) -> Result<OpenedPlayback, String> {
        let session_id = random_token_128();
        let subtitle_infos: Vec<SubtitleTrackInfo> = subtitles
            .iter()
            .enumerate()
            .map(|(idx, s)| SubtitleTrackInfo {
                id: s.id.clone(),
                label: s.label.clone(),
                lang: s.lang.clone(),
                url: format!("/api/subtitles/{session_id}/{idx}"),
            })
            .collect();
        let session = MediaSession::new(session_id.clone(), title_id, file_id, stream, subtitles)
            .map_err(|e| format!("failed to measure media stream: {e}"))?;
        let file_size = session.size();

        // A profile cannot detach between registering its source and publishing the session.
        let mut state = self.state.lock();
        if let Some(previous) = state.active.take() {
            previous.teardown();
        }

        let (url, is_stitch_source, stitch_registration) = match &state.host {
            #[cfg(feature = "stitch")]
            Some(host) => {
                let source_url = register_stitch_media_source(host, Arc::clone(&session), hdr10)?;
                (
                    format!("{source_url}/{session_id}"),
                    true,
                    Some(StitchRegistration {
                        host: host.clone(),
                        source_url,
                    }),
                )
            }
            _ => (format!("/api/media/{session_id}"), false, None),
        };

        if let Some(file) = file_id {
            state.heard.insert(file, session_id.clone());
        }
        state.active = Some(ActivePlayback {
            session,
            stitch_registration,
        });

        drop(state);
        Ok(OpenedPlayback {
            session_id,
            url,
            file_size,
            is_stitch_source,
            subtitles: subtitle_infos,
        })
    }

    /// Stops only the playback identified by all supplied fields, and answers whether its position was
    /// still heard: what it stopped at is then the file's.
    pub fn stop(&self, session_id: Option<&str>, file_id: Option<i64>) -> bool {
        let mut state = self.state.lock();
        let named = |session: &str, file: Option<i64>| {
            session_id.is_none_or(|id| session == id) && (file_id.is_none() || file == file_id)
        };
        let before = state.heard.len();
        state
            .heard
            .retain(|&file, session| !named(session, Some(file)));
        let heard = state.heard.len() < before;
        if let Some(active) =
            (state.active).take_if(|a| named(a.session.session_id(), a.session.file_id()))
        {
            active.teardown();
        }
        heard
    }

    /// Whether `file_id`'s position is heard from this session.
    pub fn hears(&self, session_id: &str, file_id: i64) -> bool {
        (self.state.lock().heard.get(&file_id)).is_some_and(|id| id == session_id)
    }

    /// Returns the active session if its opaque `session_id` matches.
    pub fn get_session(&self, session_id: &str) -> Option<Arc<MediaSession>> {
        self.state.lock().session(session_id)
    }

    pub(crate) fn headless_session(&self, session_id: &str) -> Option<Arc<MediaSession>> {
        let state = self.state.lock();
        if state.host.is_some() {
            return None;
        }
        state.session(session_id)
    }

    pub fn has_active(&self) -> bool {
        self.state.lock().active.is_some()
    }
}

impl Drop for MediaRegistry {
    fn drop(&mut self) {
        self.detach();
    }
}

#[cfg(any(feature = "stitch", test))]
#[derive(Clone, Copy)]
struct ReadJob {
    stream: u64,
    offset: u64,
    end: u64,
    /// When the source is asked: at once, or after a pause once it failed.
    due: Instant,
    /// The pause the next failure takes.
    pause: Duration,
    /// Since when the source, within reach, has given it nothing but failures: None has it
    /// asked again as soon as the server is back.
    failing: Option<Instant>,
}

#[cfg(feature = "stitch")]
extern "C" fn on_stitch_open(
    ctx: *mut c_void,
    stream: u64,
    path: stitch_embed::StitchText,
    offset: u64,
    length: u64,
) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` was created by `Arc::into_raw` in `register_stitch_media_source`
    // and remains valid until `on_stitch_release` runs after all `open`/`close` calls end.
    let state = unsafe { &*(ctx as *const MediaSession) };
    let req_path = if path.text.is_null() || path.length == 0 {
        &[][..]
    } else {
        // SAFETY: Stitch guarantees `path.text` is valid for `path.length` bytes during the callback.
        unsafe { std::slice::from_raw_parts(path.text, path.length) }
    };
    let ours = req_path == state.session_id.as_bytes();
    state.queue_read(stream, offset, if ours { length } else { 0 });
}

#[cfg(feature = "stitch")]
extern "C" fn on_stitch_close(ctx: *mut c_void, stream: u64) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: same lifetime invariant as `on_stitch_open`.
    let state = unsafe { &*(ctx as *const MediaSession) };
    state.finish_read(stream);
}

#[cfg(feature = "stitch")]
extern "C" fn on_stitch_release(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `on_stitch_release` is called exactly once by Stitch (either on add failure
    // or once removed and no player reads it), matching the `Arc::into_raw` in register.
    let state = unsafe { Arc::from_raw(ctx as *const MediaSession) };
    state.close();
}

#[cfg(feature = "stitch")]
fn register_stitch_media_source(
    host: &Host,
    session: Arc<MediaSession>,
    hdr10: bool,
) -> Result<String, String> {
    let worker_session = Arc::clone(&session);
    let reader = host.clone();
    std::thread::Builder::new()
        .name("lexis.media.io".into())
        .spawn(move || {
            let file_size = worker_session.size();
            worker_session.serve(
                |stream, bytes| reader.write(stream, file_size, bytes) == StitchStatus::Ok,
                |stream| reader.end(stream),
            );
        })
        .map_err(|e| format!("failed to spawn media I/O thread: {e}"))?;

    host.add(session, hdr10)
}

/// Discovers sibling `.srt`, `.vtt`, `.ass`, and `.ssa` subtitle files matching
/// `media_file`'s stem inside `media_root`. Every candidate is canonicalized and
/// verified to reside inside `media_root` and stay within `MAX_SUBTITLE_BYTES`.
pub fn discover_sidecar_subtitles(media_root: &Path, media_file: &Path) -> Vec<SidecarSubtitle> {
    let Ok(canonical_root) = fs::canonicalize(media_root) else {
        return Vec::new();
    };
    let Some(parent) = media_file.parent() else {
        return Vec::new();
    };
    let Ok(canonical_parent) = fs::canonicalize(parent) else {
        return Vec::new();
    };
    if !canonical_parent.starts_with(&canonical_root) {
        return Vec::new();
    }
    let Some(media_stem) = media_file.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    if media_stem.is_empty() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(&canonical_parent) else {
        return Vec::new();
    };

    let media_stem_lower = media_stem.to_lowercase();
    let mut found: Vec<(String, String, String, SubtitleFormat, PathBuf)> = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let format = if ext.eq_ignore_ascii_case("srt") {
            SubtitleFormat::Srt
        } else if ext.eq_ignore_ascii_case("vtt") {
            SubtitleFormat::Vtt
        } else if ext.eq_ignore_ascii_case("ass") || ext.eq_ignore_ascii_case("ssa") {
            SubtitleFormat::Ass
        } else {
            continue;
        };

        let Some(cand_stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let cand_stem_lower = cand_stem.to_lowercase();
        let suffix = if cand_stem_lower == media_stem_lower {
            ""
        } else if cand_stem_lower.starts_with(&media_stem_lower) {
            let rest = &cand_stem[media_stem.len()..];
            match rest.strip_prefix('.') {
                Some(after_dot) if !after_dot.is_empty() => after_dot,
                _ => continue,
            }
        } else {
            continue;
        };

        // Strictly canonicalize each subtitle inside the configured local media root.
        let Ok(canonical_sub) = fs::canonicalize(&path) else {
            continue;
        };
        if !canonical_sub.starts_with(&canonical_root) {
            continue;
        }
        let Ok(meta) = fs::metadata(&canonical_sub) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_SUBTITLE_BYTES {
            continue;
        }

        let (lang, label) = parse_subtitle_tags(suffix);
        let sort_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        found.push((label, lang, sort_name, format, canonical_sub));
    }

    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    found.truncate(MAX_SIDECAR_SUBTITLES);

    found
        .into_iter()
        .enumerate()
        .map(
            |(idx, (label, lang, _name, format, path))| SidecarSubtitle {
                id: format!("sidecar-{idx}"),
                label,
                lang,
                format,
                path,
            },
        )
        .collect()
}

/// Reads a sidecar subtitle (bounded to `MAX_SUBTITLE_BYTES`) and returns clean WebVTT text.
pub fn load_subtitle_vtt(sub: &SidecarSubtitle) -> Result<String, SubtitleLoadError> {
    let meta = fs::metadata(&sub.path).map_err(|e| SubtitleLoadError::Io(e.to_string()))?;
    if !meta.is_file() {
        return Err(SubtitleLoadError::Io("subtitle is not a file".to_string()));
    }
    if meta.len() > MAX_SUBTITLE_BYTES {
        return Err(SubtitleLoadError::TooLarge);
    }

    let file = fs::File::open(&sub.path).map_err(|e| SubtitleLoadError::Io(e.to_string()))?;
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(256 * 1024));
    file.take(MAX_SUBTITLE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| SubtitleLoadError::Io(e.to_string()))?;
    if bytes.len() as u64 > MAX_SUBTITLE_BYTES {
        return Err(SubtitleLoadError::TooLarge);
    }

    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(err) => err.into_bytes().into_iter().map(|b| b as char).collect(),
    };

    Ok(match sub.format {
        SubtitleFormat::Srt => srt_to_webvtt(&text),
        SubtitleFormat::Vtt => normalize_webvtt(&text),
        SubtitleFormat::Ass => ass_to_webvtt(&text),
    })
}

/// Normalizes a `.vtt` file (strips UTF-8 BOM, normalizes line endings, ensures `WEBVTT` header).
pub fn normalize_webvtt(input: &str) -> String {
    let stripped = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let normalized = stripped.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed_start = normalized.trim_start_matches('\n');
    if trimmed_start.starts_with("WEBVTT") {
        trimmed_start.to_string()
    } else {
        format!("WEBVTT\n\n{trimmed_start}")
    }
}

/// Converts SubRip (`.srt`) text into clean WebVTT (`WEBVTT\n\n`, `,` -> `.` in
/// timestamps, BOM stripped, CRLF normalized, malformed blocks skipped).
pub fn srt_to_webvtt(input: &str) -> String {
    let stripped = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let normalized = stripped.replace("\r\n", "\n").replace('\r', "\n");

    let mut out = String::with_capacity(normalized.len() + 16);
    out.push_str("WEBVTT\n\n");

    let mut lines = normalized.lines().peekable();
    while lines.peek().is_some() {
        // Consume blank lines separating cue blocks.
        while lines.peek().is_some_and(|l| l.trim().is_empty()) {
            lines.next();
        }
        let mut block: Vec<&str> = Vec::new();
        for line in lines.by_ref() {
            if line.trim().is_empty() {
                break;
            }
            block.push(line);
        }
        if block.is_empty() {
            continue;
        }

        // Find the timing line (`start --> end [settings]`), skipping optional numeric cue index.
        let timing_idx = if block[0].contains("-->") {
            Some(0)
        } else if block.len() >= 2
            && block[0].trim().chars().all(|c| c.is_ascii_digit())
            && block[1].contains("-->")
        {
            Some(1)
        } else {
            None
        };

        let Some(t_idx) = timing_idx else {
            continue;
        };
        let Some(vtt_timing) = convert_srt_timing_line(block[t_idx]) else {
            continue;
        };
        let cue_lines = &block[t_idx + 1..];
        if cue_lines.is_empty() {
            continue;
        }

        out.push_str(&vtt_timing);
        out.push('\n');
        for cue in cue_lines {
            out.push_str(&strip_srt_ass_tags(cue.trim_end()));
            out.push('\n');
        }
        out.push('\n');
    }

    out
}

/// A SubRip line without the override blocks of SubStation Alpha (`{\an8}`) its files borrow;
/// other braces are text.
fn strip_srt_ass_tags(text: &str) -> String {
    if !text.contains("{\\") {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{\\") {
        out.push_str(&rest[..start]);
        match rest[start..].find('}') {
            Some(end) => rest = &rest[start + end + 1..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn convert_srt_timing_line(line: &str) -> Option<String> {
    let (left, right) = line.split_once("-->")?;
    let start = normalize_srt_timestamp(left.trim())?;
    let right_trimmed = right.trim();
    let (end_raw, settings) = match right_trimmed.find(|c: char| c.is_ascii_whitespace()) {
        Some(pos) => (&right_trimmed[..pos], right_trimmed[pos..].trim()),
        None => (right_trimmed, ""),
    };
    let end = normalize_srt_timestamp(end_raw)?;
    if settings.is_empty() {
        Some(format!("{start} --> {end}"))
    } else {
        Some(format!("{start} --> {end} {settings}"))
    }
}

fn normalize_srt_timestamp(raw: &str) -> Option<String> {
    let clean = raw.replace(',', ".");
    let (hms, frac_opt) = match clean.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (clean.as_str(), None),
    };
    let parts: Vec<&str> = hms.split(':').collect();
    let (hours, mins, secs) = match parts.as_slice() {
        [h, m, s] => (
            h.parse::<u32>().ok()?,
            m.parse::<u32>().ok()?,
            s.parse::<u32>().ok()?,
        ),
        [m, s] => (0, m.parse::<u32>().ok()?, s.parse::<u32>().ok()?),
        _ => return None,
    };
    if mins > 59 || secs > 59 {
        return None;
    }
    let millis: u32 = match frac_opt {
        None => 0,
        Some(f) if !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()) => {
            let mut buf = [b'0'; 3];
            for (dst, src) in buf.iter_mut().zip(f.as_bytes().iter()) {
                *dst = *src;
            }
            std::str::from_utf8(&buf).ok()?.parse::<u32>().ok()?
        }
        _ => return None,
    };
    Some(format!("{hours:02}:{mins:02}:{secs:02}.{millis:03}"))
}

/// Converts SubStation Alpha (`.ass` / `.ssa`) text into clean WebVTT:
/// strips ASS override tags (`{\...}`), skips vector drawing commands (`\p1`..`\p9`),
/// converts `\N`/`\n` -> newline and `\h` -> NBSP, and converts `H:MM:SS.cs` -> `HH:MM:SS.mmm`.
pub fn ass_to_webvtt(input: &str) -> String {
    let stripped = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let normalized = stripped.replace("\r\n", "\n").replace('\r', "\n");

    let mut out = String::with_capacity(normalized.len() + 16);
    out.push_str("WEBVTT\n\n");

    let mut in_events = false;
    let mut saw_any_section = false;
    let mut start_idx = 1usize;
    let mut end_idx = 2usize;
    let mut text_idx = 9usize;

    for raw_line in normalized.lines() {
        let line = raw_line.trim_start();
        if line.is_empty() || line.starts_with(';') || line.starts_with("!:") {
            continue;
        }
        if line.starts_with('[') && line.trim_end().ends_with(']') {
            saw_any_section = true;
            in_events = line.trim().eq_ignore_ascii_case("[events]");
            continue;
        }
        if saw_any_section && !in_events {
            continue;
        }

        if let Some(rest) = strip_ascii_prefix(line, "format:") {
            let cols: Vec<String> = rest
                .split(',')
                .map(|c| c.trim().to_ascii_lowercase())
                .collect();
            if let Some(s) = cols.iter().position(|c| c == "start") {
                start_idx = s;
            }
            if let Some(e) = cols.iter().position(|c| c == "end") {
                end_idx = e;
            }
            if let Some(t) = cols.iter().position(|c| c == "text") {
                text_idx = t;
            }
            continue;
        }

        let Some(rest) = strip_ascii_prefix(line, "dialogue:") else {
            continue;
        };

        // Split into `text_idx` leading comma-separated fields plus the remainder
        // as dialogue text so commas inside subtitles stay intact.
        let mut fields: Vec<&str> = Vec::with_capacity(text_idx + 1);
        let mut tail = rest;
        for _ in 0..text_idx {
            let Some((head, next)) = tail.split_once(',') else {
                fields.clear();
                break;
            };
            fields.push(head.trim());
            tail = next;
        }
        if fields.len() != text_idx {
            continue;
        }
        fields.push(tail);

        let Some(start_raw) = fields.get(start_idx) else {
            continue;
        };
        let Some(end_raw) = fields.get(end_idx) else {
            continue;
        };
        let Some(text_raw) = fields.get(text_idx) else {
            continue;
        };
        let (Some(start), Some(end)) = (
            normalize_ass_timestamp(start_raw),
            normalize_ass_timestamp(end_raw),
        ) else {
            continue;
        };

        let cleaned = clean_ass_text(text_raw);
        let cue_lines: Vec<&str> = cleaned
            .lines()
            .map(str::trim_end)
            .skip_while(|l| l.trim().is_empty())
            .collect();
        let last_non_empty = cue_lines.iter().rposition(|l| !l.trim().is_empty());
        let Some(last) = last_non_empty else {
            continue;
        };

        out.push_str(&start);
        out.push_str(" --> ");
        out.push_str(&end);
        out.push('\n');
        for cue_line in &cue_lines[..=last] {
            out.push_str(cue_line);
            out.push('\n');
        }
        out.push('\n');
    }

    out
}

fn strip_ascii_prefix<'a>(s: &'a str, prefix_lower: &str) -> Option<&'a str> {
    if s.len() < prefix_lower.len() || !s.is_char_boundary(prefix_lower.len()) {
        return None;
    }
    if s[..prefix_lower.len()].eq_ignore_ascii_case(prefix_lower) {
        Some(&s[prefix_lower.len()..])
    } else {
        None
    }
}

fn normalize_ass_timestamp(raw: &str) -> Option<String> {
    let clean = raw.trim().replace(',', ".");
    let (hms, frac_opt) = match clean.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (clean.as_str(), None),
    };
    let parts: Vec<&str> = hms.split(':').collect();
    let (hours, mins, secs) = match parts.as_slice() {
        [h, m, s] => (
            h.parse::<u32>().ok()?,
            m.parse::<u32>().ok()?,
            s.parse::<u32>().ok()?,
        ),
        _ => return None,
    };
    if mins > 59 || secs > 59 {
        return None;
    }
    let millis: u32 = match frac_opt {
        None => 0,
        Some(f) if !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()) => {
            let mut buf = [b'0'; 3];
            for (dst, src) in buf.iter_mut().zip(f.as_bytes().iter()) {
                *dst = *src;
            }
            std::str::from_utf8(&buf).ok()?.parse::<u32>().ok()?
        }
        _ => return None,
    };
    Some(format!("{hours:02}:{mins:02}:{secs:02}.{millis:03}"))
}

fn clean_ass_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut drawing_mode = false;

    while let Some(c) = chars.next() {
        if c == '{' {
            let mut tag_block = String::new();
            for tc in chars.by_ref() {
                if tc == '}' {
                    break;
                }
                tag_block.push(tc);
            }
            // Detect ASS vector drawing mode (`\p1`..`\p9` on, `\p0` off).
            if let Some(next_draw) = detect_ass_drawing_toggle(&tag_block) {
                drawing_mode = next_draw;
            }
            continue;
        }
        if drawing_mode {
            continue;
        }
        if c == '\\' {
            match chars.peek().copied() {
                Some('N' | 'n') => {
                    chars.next();
                    out.push('\n');
                }
                Some('h') => {
                    chars.next();
                    out.push('\u{00A0}');
                }
                _ => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn detect_ass_drawing_toggle(tag_block: &str) -> Option<bool> {
    let mut result = None;
    let bytes = tag_block.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'\\' && bytes[i + 1] == b'p' && bytes[i + 2].is_ascii_digit() {
            // Ensure this is `\p<digits>` and not `\pos(...)` or `\pbo...`.
            let prev_ok = i == 0 || bytes[i - 1] != b'\\';
            if prev_ok {
                result = Some(bytes[i + 2] != b'0');
            }
        }
        i += 1;
    }
    result
}

fn parse_subtitle_tags(suffix: &str) -> (String, String) {
    if suffix.is_empty() {
        return ("und".to_string(), "Subtitles".to_string());
    }

    let mut lang_code: Option<String> = None;
    let mut lang_name: Option<String> = None;
    let mut qualifiers: Vec<String> = Vec::new();
    let mut extra_words: Vec<String> = Vec::new();

    for raw_tag in suffix.split('.') {
        let tag = raw_tag.trim();
        if tag.is_empty() {
            continue;
        }
        let lower = tag.to_ascii_lowercase();
        match lower.as_str() {
            "sdh" => qualifiers.push("SDH".to_string()),
            "cc" => qualifiers.push("CC".to_string()),
            "hi" => qualifiers.push("HI".to_string()),
            "forced" => qualifiers.push("Forced".to_string()),
            "default" => {}
            "commentary" => qualifiers.push("Commentary".to_string()),
            "signs" => qualifiers.push("Signs".to_string()),
            _ => {
                if lang_code.is_none()
                    && let Some((bcp47, display)) = parse_bcp47_tag(tag)
                {
                    lang_code = Some(bcp47);
                    lang_name = Some(display);
                } else {
                    extra_words.push(capitalize_word(tag));
                }
            }
        }
    }

    let lang = lang_code.unwrap_or_else(|| "und".to_string());
    let base = lang_name.unwrap_or_else(|| {
        if extra_words.is_empty() {
            "Subtitles".to_string()
        } else {
            extra_words.join(" ")
        }
    });

    let label = if qualifiers.is_empty() {
        base
    } else {
        format!("{base} ({})", qualifiers.join(", "))
    };
    (lang, label)
}

fn parse_bcp47_tag(tag: &str) -> Option<(String, String)> {
    let (primary_raw, region_raw) = match tag.split_once(['-', '_']) {
        Some((p, r)) if !r.is_empty() => (p, Some(r)),
        Some(_) => return None,
        None => (tag, None),
    };
    if !(2..=3).contains(&primary_raw.len())
        || !primary_raw.chars().all(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    if let Some(r) = region_raw
        && (!(2..=4).contains(&r.len()) || !r.chars().all(|c| c.is_ascii_alphanumeric()))
    {
        return None;
    }

    let p_lower = primary_raw.to_ascii_lowercase();
    let (iso2, name) = lookup_language(&p_lower)?;
    match region_raw {
        Some(r) => {
            let norm_region = if r.len() == 4 {
                capitalize_word(r)
            } else {
                r.to_ascii_uppercase()
            };
            Some((
                format!("{iso2}-{norm_region}"),
                format!("{name} ({norm_region})"),
            ))
        }
        None => Some((iso2.to_string(), name.to_string())),
    }
}

fn lookup_language(code: &str) -> Option<(&'static str, &'static str)> {
    Some(match code {
        "en" | "eng" => ("en", "English"),
        "fr" | "fra" | "fre" => ("fr", "Français"),
        "es" | "spa" => ("es", "Español"),
        "de" | "deu" | "ger" => ("de", "Deutsch"),
        "it" | "ita" => ("it", "Italiano"),
        "pt" | "por" => ("pt", "Português"),
        "nl" | "nld" | "dut" => ("nl", "Nederlands"),
        "ja" | "jpn" => ("ja", "日本語"),
        "ko" | "kor" => ("ko", "한국어"),
        "zh" | "zho" | "chi" => ("zh", "中文"),
        "ru" | "rus" => ("ru", "Русский"),
        "pl" | "pol" => ("pl", "Polski"),
        "sv" | "swe" => ("sv", "Svenska"),
        "no" | "nor" | "nb" | "nob" => ("no", "Norsk"),
        "da" | "dan" => ("da", "Dansk"),
        "fi" | "fin" => ("fi", "Suomi"),
        "ar" | "ara" => ("ar", "العربية"),
        "tr" | "tur" => ("tr", "Türkçe"),
        "he" | "heb" => ("he", "עברית"),
        "hi" | "hin" => ("hi", "हिन्दी"),
        "uk" | "ukr" => ("uk", "Українська"),
        "cs" | "ces" | "cze" => ("cs", "Čeština"),
        "el" | "ell" | "gre" => ("el", "Ελληνικά"),
        "ro" | "ron" | "rum" => ("ro", "Română"),
        "hu" | "hun" => ("hu", "Magyar"),
        "th" | "tha" => ("th", "ไทย"),
        "vi" | "vie" => ("vi", "Tiếng Việt"),
        "id" | "ind" => ("id", "Bahasa Indonesia"),
        _ => return None,
    })
}

fn capitalize_word(w: &str) -> String {
    let mut chars = w.chars();
    match chars.next() {
        Some(first) => format!(
            "{}{}",
            first.to_uppercase(),
            chars.as_str().to_ascii_lowercase()
        ),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_to_webvtt_converts_timestamps_multiline_cues_bom_and_crlf() {
        let srt = "\u{FEFF}1\r\n00:00:01,250 --> 00:00:04,500\r\nHello world!\r\nSecond line.\r\n\r\n\
                   2\r\n01:02:03,5 --> 01:02:05,05 align:center\r\n<i>Whispered line</i>\r\n";
        let vtt = srt_to_webvtt(srt);
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(!vtt.contains('\u{FEFF}'));
        assert!(!vtt.contains('\r'));
        assert!(vtt.contains("00:00:01.250 --> 00:00:04.500\nHello world!\nSecond line.\n\n"));
        assert!(
            vtt.contains("01:02:03.500 --> 01:02:05.050 align:center\n<i>Whispered line</i>\n\n")
        );
    }

    #[test]
    fn srt_to_webvtt_drops_override_blocks_and_keeps_other_braces() {
        let srt = "1\n00:00:02,000 --> 00:00:04,000\n{\\an8}- What?\n{sighs} No{\\i1}.\n";
        assert_eq!(
            srt_to_webvtt(srt),
            "WEBVTT\n\n00:00:02.000 --> 00:00:04.000\n- What?\n{sighs} No.\n\n"
        );
    }

    #[test]
    fn srt_to_webvtt_skips_malformed_blocks_without_panicking() {
        let srt = "garbage header\n\n\
                   1\nnot-a-timestamp --> also-bad\nIgnored\n\n\
                   2\n00:99:00,000 --> 00:00:05,000\nBad minute\n\n\
                   3\n00:00:02,000 --> 00:00:04,000\nValid cue\n";
        let vtt = srt_to_webvtt(srt);
        assert_eq!(
            vtt,
            "WEBVTT\n\n00:00:02.000 --> 00:00:04.000\nValid cue\n\n"
        );
    }

    #[test]
    fn discover_sidecar_subtitles_extracts_bcp47_and_enforces_root_and_size_cap() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let movies = root.path().join("Movies");
        fs::create_dir_all(&movies).unwrap();

        let media = movies.join("Orbit Drift (2024).mkv");
        fs::write(&media, b"video").unwrap();
        fs::write(
            movies.join("Orbit Drift (2024).en.srt"),
            "1\n00:00:01,000 --> 00:00:02,000\nHi\n",
        )
        .unwrap();
        fs::write(
            movies.join("Orbit Drift (2024).fr-CA.sdh.vtt"),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nBonjour\n",
        )
        .unwrap();
        fs::write(
            movies.join("Orbit Drift (2024).srt"),
            "1\n00:00:01,000 --> 00:00:02,000\nDefault\n",
        )
        .unwrap();
        // Unrelated sibling must be ignored.
        fs::write(
            movies.join("Other Movie.en.srt"),
            "1\n00:00:01,000 --> 00:00:02,000\nNo\n",
        )
        .unwrap();
        // Oversized (> 4 MiB) subtitle must be skipped.
        let oversized = vec![b'a'; (MAX_SUBTITLE_BYTES + 16) as usize];
        fs::write(movies.join("Orbit Drift (2024).de.srt"), &oversized).unwrap();

        // Symlink escaping media root must be rejected.
        let secret = outside.path().join("secret.srt");
        fs::write(&secret, "1\n00:00:01,000 --> 00:00:02,000\nLeaked\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&secret, movies.join("Orbit Drift (2024).es.srt")).unwrap();

        let subs = discover_sidecar_subtitles(root.path(), &media);
        assert_eq!(subs.len(), 3);

        let langs: Vec<&str> = subs.iter().map(|s| s.lang.as_str()).collect();
        let labels: Vec<&str> = subs.iter().map(|s| s.label.as_str()).collect();
        assert!(langs.contains(&"en"));
        assert!(langs.contains(&"fr-CA"));
        assert!(langs.contains(&"und"));
        assert!(!langs.contains(&"de"));
        assert!(!langs.contains(&"es"));
        assert!(labels.contains(&"English"));
        assert!(labels.contains(&"Français (CA) (SDH)"));
        assert!(labels.contains(&"Subtitles"));

        // load_subtitle_vtt also enforces the >4 MiB cap directly.
        let big_sub = SidecarSubtitle {
            id: "big".into(),
            label: "Deutsch".into(),
            lang: "de".into(),
            format: SubtitleFormat::Srt,
            path: movies.join("Orbit Drift (2024).de.srt"),
        };
        assert_eq!(
            load_subtitle_vtt(&big_sub),
            Err(SubtitleLoadError::TooLarge)
        );
    }

    #[test]
    fn ass_to_webvtt_strips_tags_handles_newlines_commas_drawings_and_centiseconds() {
        let ass = "\u{FEFF}[Script Info]\r\nTitle: Synthetic Sample\r\n\r\n\
                   [Events]\r\n\
                   Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r\n\
                   Dialogue: 0,0:00:01.25,0:00:04.50,Default,,0,0,0,,{\\an8\\i1}Hello, world!{\\i0}\\NSecond\\nline\\hhere\r\n\
                   Dialogue: 0,0:01:05.05,0:01:07.99,Signs,,0,0,0,,{\\p1}m 0 0 l 100 100{\\p0}\r\n\
                   Dialogue: 0,1:02:03.4,1:02:05.00,Default,,0,0,0,,{unclosed tag should not panic\r\n\
                   Dialogue: 0,bad,0:00:02.00,Default,,0,0,0,,Skipped\r\n\
                   Dialogue: 0,0:00:06.00,0:00:08.50,Default,,0,0,0,,Clean cue, with comma.\r\n";

        let vtt = ass_to_webvtt(ass);
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(!vtt.contains('\u{FEFF}'));
        assert!(!vtt.contains('\r'));
        assert!(!vtt.contains("\\an8"));
        assert!(!vtt.contains("m 0 0"));
        assert!(vtt.contains(
            "00:00:01.250 --> 00:00:04.500\nHello, world!\nSecond\nline\u{00A0}here\n\n"
        ));
        assert!(vtt.contains("00:00:06.000 --> 00:00:08.500\nClean cue, with comma.\n\n"));
    }

    #[test]
    fn discover_sidecar_subtitles_supports_ass_and_ssa_and_loads_vtt() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("Anime");
        fs::create_dir_all(&dir).unwrap();
        let media = dir.join("Star Drift (2025).mkv");
        fs::write(&media, b"video").unwrap();
        fs::write(
            dir.join("Star Drift (2025).ja.ass"),
            "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
             Dialogue: 0,0:00:02.10,0:00:05.20,Default,,0,0,0,,{\\b1}Launch{\\b0}\\NNow\n",
        )
        .unwrap();
        fs::write(
            dir.join("Star Drift (2025).en.ssa"),
            "[Events]\nFormat: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
             Dialogue: Marked=0,0:00:03.00,0:00:06.50,Default,,0,0,0,,Ready.\n",
        )
        .unwrap();

        let subs = discover_sidecar_subtitles(root.path(), &media);
        assert_eq!(subs.len(), 2);
        let ja = subs.iter().find(|s| s.lang == "ja").expect("ja ass");
        let en = subs.iter().find(|s| s.lang == "en").expect("en ssa");
        assert_eq!(ja.format, SubtitleFormat::Ass);
        assert_eq!(en.format, SubtitleFormat::Ass);
        let ja_vtt = load_subtitle_vtt(ja).unwrap();
        assert!(ja_vtt.contains("00:00:02.100 --> 00:00:05.200\nLaunch\nNow\n\n"));
        let en_vtt = load_subtitle_vtt(en).unwrap();
        assert!(en_vtt.contains("00:00:03.000 --> 00:00:06.500\nReady.\n\n"));
    }

    #[cfg(feature = "stitch")]
    #[test]
    fn cancelled_ranges_leave_only_live_reads() {
        let stream = LexisStream::from_reader(Box::new(std::io::Cursor::new(vec![1u8])));
        let session = MediaSession::new("s".into(), 1, Some(2), stream, Vec::new()).unwrap();
        let ctx = Arc::into_raw(session.clone()) as *mut c_void;
        let open = |id| {
            let path = stitch_embed::StitchText {
                text: b"s".as_ptr(),
                length: 1,
            };
            on_stitch_open(ctx, id, path, 0, 1);
        };
        for id in 1..=4096 {
            open(id);
            let job = session.next_read().unwrap();
            assert!(session.finish_read(job.stream));
            on_stitch_close(ctx, id);
        }
        let late = session.reads.lock().len();
        open(4097);
        for id in 4098..8194 {
            open(id);
            on_stitch_close(ctx, id);
        }
        let queued = session.reads.lock().len();
        assert_eq!((late, queued), (0, 1));
        assert_eq!(session.next_read().unwrap().stream, 4097);
        open(8194);
        on_stitch_close(ctx, 4097);
        assert!(!session.finish_read(4097));
        assert_eq!(session.next_read().unwrap().stream, 8194);
        assert!(session.finish_read(8194));
        on_stitch_release(ctx);
        assert!(session.is_closed());
        assert!(session.next_read().is_none());
    }

    /// Serves its bytes two at a time, but where `fault` has an error for the offset.
    struct Faulty<F>(std::io::Cursor<Vec<u8>>, F);
    impl<F> std::io::Seek for Faulty<F> {
        fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
            self.0.seek(pos)
        }
    }
    impl<F: FnMut(u64) -> Option<Outlook>> Read for Faulty<F> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            // a kind the system also has, and that alone says nothing
            let why = std::io::ErrorKind::NotConnected.into();
            match (self.1)(self.0.position()) {
                Some(Outlook::Definite) => return Err(why),
                Some(outlook) => return Err(outlook.error(why)),
                None => {}
            }
            let n = buf.len().min(2);
            self.0.read(&mut buf[..n])
        }
    }

    /// A session on the bytes 0 to 5.
    fn faulty(fault: impl FnMut(u64) -> Option<Outlook> + Send + 'static) -> Arc<MediaSession> {
        let source = Faulty(std::io::Cursor::new((0..6).collect()), fault);
        let stream = LexisStream::from_reader(Box::new(source));
        MediaSession::new("s".into(), 1, Some(2), stream, Vec::new()).unwrap()
    }

    /// Serves the session on a thread, and hears what each stream is told: bytes, or None at its end.
    fn serve(session: &Arc<MediaSession>) -> std::sync::mpsc::Receiver<(u64, Option<Vec<u8>>)> {
        let (tell, told) = std::sync::mpsc::channel();
        let session = session.clone();
        std::thread::spawn(move || {
            session.serve(
                |stream, bytes| tell.send((stream, Some(bytes.to_vec()))).is_ok(),
                |stream| drop(tell.send((stream, None))),
            );
        });
        told
    }

    const SOON: Duration = Duration::from_secs(20);

    #[test]
    fn a_read_outlives_a_cut_and_goes_on_from_the_same_byte() {
        let (ask, asked) = std::sync::mpsc::channel();
        let mut cuts = [Some(Outlook::Away), None, Some(Outlook::Passing)].into_iter();
        let session = faulty(move |at| {
            ask.send(at).unwrap();
            cuts.next()?
        });
        session.queue_read(1, 0, 4);
        let told = serve(&session);
        assert_eq!(told.recv_timeout(SOON), Ok((1, Some(vec![0, 1]))));
        assert_eq!(told.recv_timeout(SOON), Ok((1, Some(vec![2, 3]))));
        assert_eq!(told.recv_timeout(SOON), Ok((1, None)));
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), [0, 0, 2, 2]);
        session.close();
    }

    /// Returns once the first read queued is in its pause.
    fn asleep(session: &MediaSession) {
        while session.reads.lock()[0].due <= Instant::now() {
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_server_that_is_back_has_what_waited_for_it_asked_again_at_once() {
        // even one lost again at once, whose second cut is a new one
        for mut cuts in [1, 2] {
            let session = faulty(move |at| {
                let away = at == 0 && cuts > 0;
                cuts -= i32::from(away);
                away.then_some(Outlook::Away)
            });
            session.queue_read(1, 0, 2);
            session.reads.lock()[0].pause = Duration::from_hours(1);
            let told = serve(&session);
            asleep(&session);
            session.queue_read(2, 4, 2);
            assert_eq!(told.recv_timeout(SOON), Ok((2, Some(vec![4, 5]))));
            assert_eq!(told.recv_timeout(SOON), Ok((2, None)));
            assert_eq!(told.recv_timeout(SOON), Ok((1, Some(vec![0, 1]))));
            session.close();
        }
    }

    #[test]
    fn a_read_that_always_fails_is_not_asked_again_after_every_block_of_the_film() {
        // the first block tells that the server is back, so the one away is asked once more
        for (outlook, asks) in [(Outlook::Passing, 1), (Outlook::Away, 2)] {
            let (ask, asked) = std::sync::mpsc::channel();
            let session = faulty(move |at| {
                ask.send(at).unwrap();
                (at == 0).then_some(outlook)
            });
            session.queue_read(0, 0, 2);
            session.reads.lock()[0].pause = Duration::from_hours(1);
            let told = serve(&session);
            asleep(&session);
            for block in 1..=5 {
                session.queue_read(block, 4, 2);
                assert_eq!(told.recv_timeout(SOON), Ok((block, Some(vec![4, 5]))));
                assert_eq!(told.recv_timeout(SOON), Ok((block, None)));
            }
            session.close();
            let failed = asked.try_iter().filter(|at| *at == 0).count();
            assert_eq!(failed, asks, "{outlook:?}");
        }
    }

    #[test]
    fn a_source_that_only_fails_is_given_a_minute_and_one_away_no_limit() {
        let session = faulty(|at| match at {
            0 => Some(Outlook::Away),
            _ => Some(Outlook::Passing),
        });
        for (stream, offset) in [(1, 0), (2, 2), (3, 4)] {
            session.queue_read(stream, offset, 2);
        }
        for (read, failed_for) in session.reads.lock().iter_mut().zip([60, 30, 60]) {
            read.pause = Duration::from_hours(1);
            read.failing = Some(Instant::now() - Duration::from_secs(failed_for));
        }
        let told = serve(&session);
        assert_eq!(told.recv_timeout(SOON), Ok((3, None)));
        let waiting: Vec<_> = (session.reads.lock().iter())
            .map(|read| (read.stream, read.failing.is_some()))
            .collect();
        assert_eq!(waiting, [(1, false), (2, true)]);
        session.close();
    }

    #[test]
    fn a_waiting_read_holds_up_neither_the_others_nor_the_close() {
        let session = faulty(|at| match at {
            0 => Some(Outlook::Away),
            2 => Some(Outlook::Definite),
            _ => None,
        });
        session.queue_read(1, 0, 2);
        // no pause ends within the test: only a wake does
        session.reads.lock()[0].pause = Duration::from_hours(1);
        let told = serve(&session);
        asleep(&session);
        session.queue_read(2, 2, 2);
        assert_eq!(told.recv_timeout(SOON), Ok((2, None)), "a refusal ends it");
        session.queue_read(3, 4, 2);
        assert_eq!(told.recv_timeout(SOON), Ok((3, Some(vec![4, 5]))));
        assert_eq!(told.recv_timeout(SOON), Ok((3, None)));
        session.close();
        assert_eq!(told.recv_timeout(SOON), Ok((1, None)));
        let over = std::sync::mpsc::RecvTimeoutError::Disconnected;
        assert_eq!(told.recv_timeout(SOON), Err(over));
    }

    #[test]
    fn closing_a_session_does_not_wait_for_a_blocked_read() {
        use std::io::{Seek, SeekFrom};
        use std::sync::mpsc::{Receiver, Sender, channel};
        use std::time::Duration;

        struct Pending(Sender<()>, Receiver<()>);
        impl Seek for Pending {
            fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
                Ok(u64::from(matches!(pos, SeekFrom::End(_))))
            }
        }
        impl Read for Pending {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0.send(()).unwrap();
                let _ = self.1.recv_timeout(Duration::from_secs(2));
                buf[0] = 1;
                Ok(1)
            }
        }

        let (entered, reading) = channel();
        let (resume, wait) = channel();
        let stream = LexisStream::from_reader(Box::new(Pending(entered, wait)));
        let session = MediaSession::new("s".into(), 1, Some(2), stream, Vec::new()).unwrap();
        std::thread::scope(|scope| {
            let read = scope.spawn(|| session.read_at(0, 1).unwrap());
            reading.recv_timeout(Duration::from_secs(2)).unwrap();
            session.close();
            resume.send(()).expect("close waited for the read");
            assert!(read.join().unwrap().is_empty());
        });
        assert_eq!(
            reading.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        );
        assert_eq!(session.bytes_read(), 0);
    }

    #[test]
    fn a_media_read_hands_over_arrived_bytes_without_waiting_for_more() {
        // Serves two bytes per read, as a socket returns what has arrived.
        struct Trickle(std::io::Cursor<Vec<u8>>, Arc<AtomicU64>);
        impl std::io::Seek for Trickle {
            fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
                self.0.seek(pos)
            }
        }
        impl Read for Trickle {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.1.fetch_add(1, Ordering::Relaxed);
                let n = buf.len().min(2);
                self.0.read(&mut buf[..n])
            }
        }

        let reads = Arc::new(AtomicU64::new(0));
        let source = Trickle(std::io::Cursor::new((0..9).collect()), reads.clone());
        let stream = LexisStream::from_reader(Box::new(source));
        let session = MediaSession::new("s".into(), 1, Some(2), stream, Vec::new()).unwrap();
        let mut buf = [0; 8];
        assert_eq!(session.read_into(3, &mut buf).unwrap(), 2);
        assert_eq!(buf[..2], [3, 4]);
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        assert_eq!(session.read_at(1, 20).unwrap(), (1..9).collect::<Vec<u8>>());
        assert_eq!(session.bytes_read(), 10);
    }

    #[test]
    fn media_session_reads_into_a_reused_buffer_and_counts_bytes() {
        let data: Vec<u8> = (0..40_000u32).map(|i| (i % 251) as u8).collect();
        let stream = LexisStream::from_reader(Box::new(std::io::Cursor::new(data.clone())));
        let session = MediaSession::new("s".into(), 1, Some(2), stream, Vec::new()).unwrap();
        let mut buf = vec![0u8; 16_384];
        let mut offset = 0;
        loop {
            let n = session.read_into(offset, &mut buf).unwrap();
            if n == 0 {
                break;
            }
            assert_eq!(&buf[..n], &data[offset as usize..offset as usize + n]);
            offset += n as u64;
        }
        assert_eq!(offset, 40_000);
        assert_eq!(session.bytes_read(), 40_000);
    }
}
