//! Bridges `LexisCore`'s `LexisStream` (local files or authenticated Plex range
//! streams) into Stitch's opaque `AppSource` (`stitch_profile_add_media_source`),
//! keeping credentials and filesystem paths strictly inside Rust.

use crate::store::random_token_128;
use lexis_core::ffi::LexisStream;
use parking_lot::Mutex;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "stitch")]
use std::ffi::c_void;
#[cfg(feature = "stitch")]
use std::sync::mpsc;

/// Chunk size written per `stitch_profile_media_write` call so cancellation is
/// checked promptly during seeks without excessive IPC overhead.
#[cfg(feature = "stitch")]
const WRITE_CHUNK_BYTES: usize = 64 * 1024;

/// Safe Rust wrapper around one open `LexisStream` backing a playback session.
pub struct MediaSession {
    session_id: String,
    title_id: i64,
    file_id: i64,
    file_size: u64,
    stream: Mutex<Option<LexisStream>>,
    closed: AtomicBool,
    cancelled: Mutex<HashSet<u64>>,
}

impl MediaSession {
    pub fn new(
        session_id: String,
        title_id: i64,
        file_id: i64,
        mut stream: LexisStream,
    ) -> std::io::Result<Arc<Self>> {
        let file_size = stream.size()?;
        Ok(Arc::new(Self {
            session_id,
            title_id,
            file_id,
            file_size,
            stream: Mutex::new(Some(stream)),
            closed: AtomicBool::new(false),
            cancelled: Mutex::new(HashSet::new()),
        }))
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn title_id(&self) -> i64 {
        self.title_id
    }

    pub fn file_id(&self) -> i64 {
        self.file_id
    }

    pub fn size(&self) -> u64 {
        self.file_size
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Reads up to `len` bytes starting at `offset`. Clamps cleanly at EOF and
    /// returns an empty `Vec` if `offset >= size()`, `len == 0`, or closed.
    pub fn read_at(&self, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
        if self.is_closed() || len == 0 || offset >= self.file_size {
            return Ok(Vec::new());
        }
        let remaining = (self.file_size - offset) as usize;
        let to_read = len.min(remaining);
        let mut guard = self.stream.lock();
        let Some(stream) = guard.as_mut() else {
            return Ok(Vec::new());
        };
        let mut buf = vec![0u8; to_read];
        let n = stream.read_at(offset, &mut buf)?;
        buf.truncate(n);
        Ok(buf)
    }

    pub fn cancel_stream(&self, stream_id: u64) {
        self.cancelled.lock().insert(stream_id);
    }

    pub fn is_stream_cancelled(&self, stream_id: u64) -> bool {
        self.is_closed() || self.cancelled.lock().contains(&stream_id)
    }

    /// Releases the underlying `LexisStream` immediately (closing its file
    /// descriptor or HTTP connection) so no handles leak.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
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
}

#[derive(Clone)]
struct StitchTarget {
    profile_raw: u64,
    origin: String,
}

struct ActivePlayback {
    session: Arc<MediaSession>,
    stitch_registration: Option<StitchRegistration>,
}

struct StitchRegistration {
    #[cfg(feature = "stitch")]
    profile_raw: u64,
    #[cfg(feature = "stitch")]
    source_url: String,
    #[cfg(feature = "stitch")]
    ctx: Arc<StitchSourceContext>,
}

impl ActivePlayback {
    fn teardown(self) {
        self.session.close();
        #[cfg(feature = "stitch")]
        if let Some(reg) = self.stitch_registration {
            // Close the worker channel immediately so `lexis.media.io` exits without
            // waiting for Stitch's asynchronous `release` callback.
            let _ = reg.ctx.tx.lock().take();
            let profile = stitch_embed::StitchProfile {
                raw: reg.profile_raw,
            };
            let bytes = reg.source_url.as_bytes();
            // SAFETY: `bytes` is valid for `bytes.len()` bytes for the duration of this call.
            let _ = unsafe {
                stitch_embed::stitch_profile_remove_media_source(
                    profile,
                    bytes.as_ptr(),
                    bytes.len(),
                )
            };
        }
        #[cfg(not(feature = "stitch"))]
        let _ = self.stitch_registration;
    }
}

#[derive(Default)]
struct RegistryState {
    active: Option<ActivePlayback>,
    stitch: Option<StitchTarget>,
}

/// Owns at most one active playback session at a time, binding it to the
/// live Stitch `ProfileHandle` when running inside the native Stitch host.
#[derive(Default)]
pub struct MediaRegistry {
    state: Mutex<RegistryState>,
}

impl MediaRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Binds this registry to a live Stitch profile and UI origin (`http://127.0.0.1:<port>`).
    pub fn attach_stitch_profile(&self, profile_raw: u64, origin: String) {
        let mut state = self.state.lock();
        state.stitch = Some(StitchTarget {
            profile_raw,
            origin,
        });
    }

    /// Detaches from the Stitch profile and tears down any active playback session.
    pub fn detach_stitch_profile(&self) {
        let old = {
            let mut state = self.state.lock();
            state.stitch = None;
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
        file_id: i64,
        stream: LexisStream,
    ) -> Result<OpenedPlayback, String> {
        let session_id = random_token_128();
        let session = MediaSession::new(session_id.clone(), title_id, file_id, stream)
            .map_err(|e| format!("failed to measure media stream: {e}"))?;
        let file_size = session.size();

        let (previous, stitch_target) = {
            let mut state = self.state.lock();
            (state.active.take(), state.stitch.clone())
        };
        if let Some(previous) = previous {
            previous.teardown();
        }

        let (url, is_stitch_source, stitch_registration) = match stitch_target {
            Some(target) => {
                #[cfg(feature = "stitch")]
                {
                    let (source_url, ctx) = register_stitch_media_source(
                        target.profile_raw,
                        &target.origin,
                        &session_id,
                        Arc::clone(&session),
                    )?;
                    let full_url = format!("{source_url}/{session_id}");
                    (
                        full_url,
                        true,
                        Some(StitchRegistration {
                            profile_raw: target.profile_raw,
                            source_url,
                            ctx,
                        }),
                    )
                }
                #[cfg(not(feature = "stitch"))]
                {
                    let _ = target;
                    (format!("/api/media/{session_id}"), false, None)
                }
            }
            None => (format!("/api/media/{session_id}"), false, None),
        };

        self.state.lock().active = Some(ActivePlayback {
            session,
            stitch_registration,
        });

        Ok(OpenedPlayback {
            session_id,
            url,
            file_size,
            is_stitch_source,
        })
    }

    /// Stops the active session (or only the session matching `session_id` if provided).
    pub fn stop(&self, session_id: Option<&str>) -> bool {
        let removed = {
            let mut state = self.state.lock();
            let matches = match (state.active.as_ref(), session_id) {
                (Some(_), None) => true,
                (Some(active), Some(id)) => active.session.session_id() == id,
                (None, _) => false,
            };
            if matches { state.active.take() } else { None }
        };
        if let Some(active) = removed {
            active.teardown();
            true
        } else {
            false
        }
    }

    /// Returns the active session if its opaque `session_id` matches.
    pub fn get_session(&self, session_id: &str) -> Option<Arc<MediaSession>> {
        let state = self.state.lock();
        state
            .active
            .as_ref()
            .filter(|a| a.session.session_id() == session_id)
            .map(|a| Arc::clone(&a.session))
    }

    pub fn has_active(&self) -> bool {
        self.state.lock().active.is_some()
    }
}

impl Drop for MediaRegistry {
    fn drop(&mut self) {
        self.detach_stitch_profile();
    }
}

#[cfg(feature = "stitch")]
struct ReadJob {
    stream: u64,
    offset: u64,
    length: u64,
    valid_path: bool,
}

#[cfg(feature = "stitch")]
struct StitchSourceContext {
    session_id: String,
    session: Arc<MediaSession>,
    tx: Mutex<Option<mpsc::Sender<ReadJob>>>,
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
    let state = unsafe { &*(ctx as *const StitchSourceContext) };
    let req_path = if path.text.is_null() || path.length == 0 {
        &[][..]
    } else {
        // SAFETY: Stitch guarantees `path.text` is valid for `path.length` bytes during the callback.
        unsafe { std::slice::from_raw_parts(path.text, path.length) }
    };
    let valid_path = req_path == state.session_id.as_bytes();
    if let Some(tx) = state.tx.lock().as_ref() {
        let _ = tx.send(ReadJob {
            stream,
            offset,
            length,
            valid_path,
        });
    }
}

#[cfg(feature = "stitch")]
extern "C" fn on_stitch_close(ctx: *mut c_void, stream: u64) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: same lifetime invariant as `on_stitch_open`.
    let state = unsafe { &*(ctx as *const StitchSourceContext) };
    state.session.cancel_stream(stream);
}

#[cfg(feature = "stitch")]
extern "C" fn on_stitch_release(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `on_stitch_release` is called exactly once by Stitch (either on add failure
    // or once removed and no player reads it), matching the `Arc::into_raw` in register.
    let state = unsafe { Arc::from_raw(ctx as *const StitchSourceContext) };
    state.session.close();
    let _ = state.tx.lock().take();
}

#[cfg(feature = "stitch")]
fn register_stitch_media_source(
    profile_raw: u64,
    origin: &str,
    session_id: &str,
    session: Arc<MediaSession>,
) -> Result<(String, Arc<StitchSourceContext>), String> {
    let (tx, rx) = mpsc::channel::<ReadJob>();
    let worker_session = Arc::clone(&session);
    std::thread::Builder::new()
        .name("lexis.media.io".into())
        .spawn(move || {
            let profile = stitch_embed::StitchProfile { raw: profile_raw };
            let file_size = worker_session.size();
            while let Ok(job) = rx.recv() {
                if !job.valid_path || worker_session.is_stream_cancelled(job.stream) {
                    let _ = stitch_embed::stitch_profile_media_end(profile, job.stream);
                    continue;
                }
                let mut offset = job.offset;
                let end = job.offset.saturating_add(job.length).min(file_size);
                while offset < end && !worker_session.is_stream_cancelled(job.stream) {
                    let want = ((end - offset) as usize).min(WRITE_CHUNK_BYTES);
                    match worker_session.read_at(offset, want) {
                        Ok(chunk) if !chunk.is_empty() => {
                            let status = unsafe {
                                stitch_embed::stitch_profile_media_write(
                                    profile,
                                    job.stream,
                                    file_size,
                                    chunk.as_ptr(),
                                    chunk.len(),
                                )
                            };
                            if status != stitch_embed::StitchStatus::Ok {
                                break;
                            }
                            offset += chunk.len() as u64;
                        }
                        Ok(_) => break,
                        Err(_) => break,
                    }
                }
                let _ = stitch_embed::stitch_profile_media_end(profile, job.stream);
            }
        })
        .map_err(|e| format!("failed to spawn media I/O thread: {e}"))?;

    let ctx = Arc::new(StitchSourceContext {
        session_id: session_id.to_string(),
        session,
        tx: Mutex::new(Some(tx)),
    });
    let ctx_ptr = Arc::into_raw(Arc::clone(&ctx)) as *mut c_void;

    let source = stitch_embed::StitchMediaSource {
        origin: stitch_embed::StitchText {
            text: origin.as_ptr(),
            length: origin.len(),
        },
        open: Some(on_stitch_open),
        close: Some(on_stitch_close),
        release: Some(on_stitch_release),
        context: ctx_ptr,
    };

    let mut url_buf = [0u8; stitch_embed::STITCH_MEDIA_SOURCE_URL];
    let profile = stitch_embed::StitchProfile { raw: profile_raw };
    // SAFETY: `source` and `origin` remain valid for the duration of the call, and
    // `url_buf` is writable for `STITCH_MEDIA_SOURCE_URL` bytes. On failure Stitch calls
    // `on_stitch_release`, so `ctx_ptr` is never leaked or double-freed.
    let status = unsafe {
        stitch_embed::stitch_profile_add_media_source(profile, &source, url_buf.as_mut_ptr())
    };
    if status != stitch_embed::StitchStatus::Ok {
        return Err(format!(
            "stitch_profile_add_media_source failed with status {status:?}"
        ));
    }
    let url = String::from_utf8(url_buf.to_vec())
        .map_err(|e| format!("invalid UTF-8 media source URL from Stitch: {e}"))?;
    Ok((url, ctx))
}
