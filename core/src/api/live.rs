//! Live television: the viewer's playlist, its guide, and what is kept of them. Channels are not
//! titles: none of this is in the index.

use super::artwork::{artwork_name, sized, CHANNEL_SIZE};
use super::{load_json, source_error, unix_now, CoreError, LexisCore, LIVE_KEY, MAX_FAVOURITES};
use crate::ffi::LexisStream;
use crate::live::m3u::{self, Channel, List};
use crate::live::xmltv::{Guide, Programme};
use crate::metadata::artwork::{artwork_file, ArtworkError, CacheName};
use crate::source::ArtKind;
use parking_lot::{Condvar, Mutex, MutexGuard};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

/// Whether a file is an image a page can draw, by its first bytes.
fn is_image(path: &Path) -> bool {
    let mut head = Vec::new();
    let read = File::open(path).and_then(|file| file.take(4096).read_to_end(&mut head));
    let has = |word: &[u8]| head.windows(word.len()).any(|at| at == word);
    let text = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&head);
    let drawing = text.trim_ascii_start().starts_with(b"<") && has(b"<svg") && !has(b"<html");
    let known: [&[u8]; 6] = [
        b"\x89PNG",
        b"\xff\xd8\xff",
        b"GIF8",
        b"RIFF",
        b"BM",
        b"\0\0\x01\0",
    ];
    let avif = head.get(4..8) == Some(b"ftyp");
    read.is_ok() && (drawing || avif || known.iter().any(|start| head.starts_with(start)))
}

/// How old the playlist and its guide may get, in seconds.
const LIST_AGE: i64 = 24 * 3600;
const GUIDE_AGE: i64 = 12 * 3600;
/// A guide that ends sooner than this is read again, once it is an hour old.
const SHORT: i64 = 6 * 3600;
const SHORT_AGE: i64 = 3600;
/// How long after a failure the same is not asked again.
const PAUSE: i64 = 5 * 60;
/// How long a request waits for the guide.
const WAIT: Duration = Duration::from_secs(25);
/// How long the playlist or a guide may take to come, however its server drips.
const LONGEST: Duration = Duration::from_secs(if cfg!(test) { 6 } else { 5 * 60 });
/// How long a logo may.
const LOGO: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 5 });
/// How long a host that did not answer for one is left alone.
const SILENCE: Duration = Duration::from_secs(60);
/// Hosts that give many logos turn away a program that does not say what it is.
const NAME: &str = concat!(
    "Lexis/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/Alexays/Lexis)"
);
/// How many bytes of all the guides are held.
const MOST_HELD: usize = 32 << 20;

#[derive(Default)]
pub(super) struct LiveTv {
    state: Mutex<Option<State>>,
    /// Something was read, or could not be.
    read: Condvar,
    /// Counts the playlists given or forgotten: one read since the last of them is not kept.
    asked: AtomicUsize,
    logos: OnceLock<ureq::Agent>,
    /// The hosts that did not answer for a logo, and when.
    silent: Mutex<HashMap<String, Instant>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    address: String,
    /// The last one chosen at the end.
    favourites: Vec<i64>,
    last: Option<i64>,
}

#[derive(Default)]
struct State {
    kept: Kept,
    list: Option<Arc<List>>,
    /// Those of the list in its order, each empty until it is read.
    guides: Vec<Guide>,
    /// Lives as long as the thread that reads.
    reading: Weak<()>,
    /// When the last reading of the list failed, and why.
    list_failed: Option<(i64, String)>,
}

#[derive(Debug, thiserror::Error)]
pub enum LiveError {
    #[error("{0}")]
    Unreachable(String),
    #[error("{0} gives no list of channels")]
    Empty(String),
}

#[derive(Serialize)]
pub struct LiveSource {
    /// All that is told of the address.
    host: String,
    channels: usize,
    read_at: i64,
    error: Option<String>,
    guide: &'static str,
}

#[derive(Serialize)]
pub struct LiveSlot {
    title: String,
    start: i64,
    stop: i64,
}

#[derive(Serialize)]
pub struct LiveChannel {
    id: String,
    number: u32,
    name: String,
    group: Option<String>,
    favourite: bool,
    logo: bool,
    now: Option<LiveSlot>,
    next: Option<LiveSlot>,
}

#[derive(Serialize)]
pub struct LiveList {
    channels: Vec<LiveChannel>,
    last: Option<String>,
    /// When the first programme on now ends, or the first to come starts.
    until: Option<i64>,
    guide: &'static str,
}

fn guide_file(nth: usize) -> String {
    format!("guide-{nth}.json")
}

fn no_playlist() -> CoreError {
    CoreError::NotFound {
        msg: "no playlist is kept".to_string(),
    }
}

fn host(address: &str) -> String {
    (ureq::get(address).request_url())
        .map_or_else(|_| "the address".to_string(), |url| url.host().to_string())
}

/// The body of a file, which ends in a failure once it took too long or is not `wanted` any more.
struct Body<W> {
    reader: Box<dyn Read + Send + Sync>,
    late: Instant,
    wanted: W,
}

impl<W: Fn() -> bool> Read for Body<W> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if Instant::now() > self.late || !(self.wanted)() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.reader.read(buf)
    }
}

/// Asks for a file, and tells the address that gave it. A failure names the host alone: the address
/// may hold a password.
fn fetch<W: Fn() -> bool>(address: &str, wanted: W) -> Result<(String, Body<W>), String> {
    let late = Instant::now() + LONGEST;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .build();
    let response = agent.get(address).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("{} answers {code}", host(address)),
        ureq::Error::Transport(t) => format!("{}: {}", host(address), t.kind()),
    })?;
    let from = response.get_url().to_string();
    let body = Body {
        reader: response.into_reader(),
        late,
        wanted,
    };
    Ok((from, body))
}

fn read_list(address: &str, wanted: impl Fn() -> bool) -> Result<Arc<List>, LiveError> {
    let (base, body) = fetch(address, wanted).map_err(LiveError::Unreachable)?;
    let mut list = m3u::read(body, &base)
        .map_err(|e| LiveError::Unreachable(format!("{}: {}", host(address), e.kind())))?;
    if list.channels.is_empty() {
        return Err(LiveError::Empty(host(address)));
    }
    list.read_at = unix_now();
    Ok(Arc::new(list))
}

/// Whether what was read at `read_at` is younger than `age`: a clock set back makes it old.
fn is_young(read_at: i64, now: i64, age: i64) -> bool {
    (0..age).contains(&(now - read_at))
}

impl State {
    fn is_reading(&self) -> bool {
        self.reading.strong_count() > 0
    }

    fn list_due(&self, now: i64) -> bool {
        let failed = |(at, _): &(i64, String)| is_young(*at, now, PAUSE);
        self.list.as_ref().is_none_or(|list| {
            !is_young(list.read_at, now, LIST_AGE) && !self.list_failed.as_ref().is_some_and(failed)
        })
    }

    fn guide_due(&self, guide: &Guide, now: i64) -> bool {
        // one that has nothing for the channels is worth no more reading than the others
        let until = guide.until().or_else(|| self.guided_until());
        let short = until.is_none_or(|until| until < now + SHORT);
        let age = if short { SHORT_AGE } else { GUIDE_AGE };
        !is_young(guide.read_at, now, age)
            && !(guide.failed_at).is_some_and(|at| is_young(at, now, PAUSE))
    }

    /// When the last programme of all the guides ends.
    fn guided_until(&self) -> Option<i64> {
        self.guides.iter().filter_map(Guide::until).max()
    }

    /// Whether `reading` still reads for this playlist.
    fn is_read_by(&self, reading: &Arc<()>) -> bool {
        self.reading.as_ptr() == Arc::as_ptr(reading)
    }

    fn guide_state(&self, now: i64) -> &'static str {
        let over = self.guided_until().is_none_or(|until| until <= now);
        if self.guides.is_empty() {
            "none"
        } else if self.is_reading() {
            "loading"
        } else if over && self.guides.iter().any(|guide| guide.failed_at.is_some()) {
            "failed"
        } else if self.guides.iter().any(|guide| guide.read_at > 0) {
            "ready"
        } else {
            "none"
        }
    }

    fn source(&self) -> LiveSource {
        LiveSource {
            host: host(&self.kept.address),
            channels: self.list.as_ref().map_or(0, |list| list.channels.len()),
            read_at: self.list.as_ref().map_or(0, |list| list.read_at),
            error: self.list_failed.as_ref().map(|(_, why)| why.clone()),
            guide: self.guide_state(unix_now()),
        }
    }

    fn channel(&self, id: i64) -> Result<&Channel, CoreError> {
        (self.list.iter())
            .find_map(|list| list.channels.iter().find(|channel| channel.id == id))
            .ok_or_else(|| CoreError::NotFound {
                msg: format!("channel {id} not found"),
            })
    }

    fn logo<'a>(&'a self, channel: &'a Channel) -> Option<&'a String> {
        let icon = || self.guides.iter().find_map(|guide| guide.icon(channel.id));
        channel.logo.as_ref().or_else(icon)
    }

    /// The programmes of the first guide that has some left for a channel.
    fn coming(&self, id: i64, now: i64) -> &[Programme] {
        (self.guides.iter().map(|guide| guide.coming(id, now)))
            .find(|coming| !coming.is_empty())
            .unwrap_or_default()
    }

    /// The channels the guides before the `nth` leave without programmes, and how much it may hold.
    fn left<'a>(&self, nth: usize, list: &'a List, now: i64) -> (Vec<&'a Channel>, usize) {
        let before =
            |id| (self.guides[..nth].iter()).any(|guide| !guide.coming(id, now).is_empty());
        let channels = list.channels.iter().filter(|channel| !before(channel.id));
        let held: usize = self.guides.iter().map(|guide| guide.held).sum();
        let room = MOST_HELD.saturating_sub(held - self.guides[nth].held);
        (channels.collect(), room)
    }
}

impl LexisCore {
    /// Whether a playlist is kept: reads its key and nothing else.
    pub fn has_live(&self) -> bool {
        (self.store.get(LIVE_KEY.to_string())).is_some_and(|kept| !kept.is_empty())
    }

    /// The playlist as Settings tells it, from what is held.
    pub fn live_source(&self) -> Result<LiveSource, CoreError> {
        let state = self.live_state();
        state.as_ref().map(State::source).ok_or_else(no_playlist)
    }

    /// Reads the playlist at `address` and keeps it in place of any other: the favourites stay, as
    /// a provider's new address has the same channels.
    pub fn set_live_source(&self, address: &str) -> Result<LiveSource, LiveError> {
        let address = address.trim();
        let asked = self.live.asked.fetch_add(1, Relaxed) + 1;
        let wanted = || self.live.asked.load(Relaxed) == asked;
        let list = read_list(address, wanted)?;
        let mut state = self.live_state();
        if !wanted() {
            let why = "another address was given since";
            return Err(LiveError::Unreachable(why.to_string()));
        }
        let mut new = state.take().unwrap_or_default();
        new = State {
            kept: Kept {
                address: address.to_string(),
                ..new.kept
            },
            guides: list.guides.iter().map(|_| Guide::default()).collect(),
            list: Some(list.clone()),
            ..Default::default()
        };
        // first, so that no other playlist's files are ever read as this one's
        let _ = std::fs::remove_dir_all(self.live_dir());
        self.keep_live(&new.kept);
        self.write_live("list.json", &serde_json::to_vec(&*list).unwrap_or_default());
        let state = state.insert(new);
        self.refresh_live(state);
        Ok(state.source())
    }

    pub fn forget_live_source(&self) {
        let mut state = self.live.state.lock();
        self.live.asked.fetch_add(1, Relaxed);
        *state = None;
        self.store.set(LIVE_KEY.to_string(), Vec::new());
        let _ = std::fs::remove_dir_all(self.live_dir());
        self.live.read.notify_all();
    }

    /// The channels in the order they are seen, from what is held, and has what is due read again
    /// meanwhile. Only a playlist never read is waited for, and the next guide to come when `wait`.
    pub fn live_channels(&self, mut wait: bool) -> Result<LiveList, CoreError> {
        let until = Instant::now() + WAIT;
        let mut held = self.live_state();
        self.refresh_live(held.as_mut().ok_or_else(no_playlist)?);
        while (held.as_ref()).is_some_and(|s| s.is_reading() && (wait || s.list.is_none())) {
            if self.live.read.wait_until(&mut held, until).timed_out() {
                break;
            }
            wait = false;
        }
        let state = held.as_ref().ok_or_else(no_playlist)?;
        let Some(list) = &state.list else {
            let why = state.list_failed.as_ref().map(|(_, why)| why.clone());
            return Err(CoreError::SourceUnavailable {
                source_id: "live".to_string(),
                msg: why.unwrap_or_else(|| "the playlist takes long to come".to_string()),
            });
        };
        let now = unix_now();
        let slot = |programme: &Programme| LiveSlot {
            title: programme.title.clone(),
            start: programme.start,
            stop: programme.stop,
        };
        let mut until = None;
        let (mut channels, others): (Vec<_>, Vec<_>) = (list.channels.iter())
            .map(|channel| {
                let coming = state.coming(channel.id, now);
                let (on, next) = match coming.first() {
                    Some(first) if first.start <= now => (Some(first), coming.get(1)),
                    first => (None, first),
                };
                let change = [on.map(|on| on.stop), next.map(|next| next.start), until];
                until = change.into_iter().flatten().min();
                LiveChannel {
                    id: channel.id.to_string(),
                    number: channel.number,
                    name: channel.name.clone(),
                    group: channel.group.clone(),
                    favourite: state.kept.favourites.contains(&channel.id),
                    logo: state.logo(channel).is_some(),
                    now: on.map(slot),
                    next: next.map(slot),
                }
            })
            .partition(|channel| channel.favourite);
        channels.extend(others);
        let last = state.kept.last.filter(|&last| state.channel(last).is_ok());
        Ok(LiveList {
            channels,
            last: last.map(|last| last.to_string()),
            until,
            guide: state.guide_state(now),
        })
    }

    /// The programmes of a channel, from the one on now.
    pub fn live_programmes(&self, id: i64) -> Result<Vec<Programme>, CoreError> {
        let state = self.live_state();
        let state = state.as_ref().ok_or_else(no_playlist)?;
        state.channel(id)?;
        Ok(state.coming(id, unix_now()).to_vec())
    }

    /// Past `MAX_FAVOURITES` the oldest goes.
    pub fn set_live_favourite(&self, id: i64, on: bool) -> Result<(), CoreError> {
        let mut state = self.live_state();
        let state = state.as_mut().ok_or_else(no_playlist)?;
        state.channel(id)?;
        let favourites = &mut state.kept.favourites;
        if favourites.contains(&id) == on {
            return Ok(());
        }
        favourites.retain(|&favourite| favourite != id);
        if on {
            favourites.push(id);
            favourites.drain(..favourites.len().saturating_sub(MAX_FAVOURITES));
        }
        self.keep_live(&state.kept);
        Ok(())
    }

    /// Opens a channel, which takes long when its server does not answer.
    pub fn open_live(&self, id: i64) -> Result<LexisStream, CoreError> {
        let address = match &*self.live_state() {
            Some(state) => state.channel(id)?.address.clone(),
            None => return Err(no_playlist()),
        };
        crate::live::open(&address).map_err(|e| source_error("live", e))
    }

    /// Makes a channel the one watched last.
    pub fn live_watched(&self, id: i64) {
        if let Some(state) = &mut *self.live_state() {
            if state.kept.last.replace(id) != Some(id) {
                self.keep_live(&state.kept);
            }
        }
    }

    /// The logo of a channel. A host that does not answer is left alone for a while: a whole list
    /// may name it, and each request for a logo holds one of the few threads of the page.
    pub(super) fn channel_artwork(&self, id: i64) -> Result<Option<String>, CoreError> {
        let logo = match &*self.live_state() {
            Some(state) => state.logo(state.channel(id)?).cloned(),
            None => None,
        };
        let Some(logo) = logo else {
            return Ok(None);
        };
        let (name, size) = (
            artwork_name(id, ArtKind::Channel),
            sized(CHANNEL_SIZE, &logo),
        );
        let (path, host) = (
            self.artwork_cache_dir().join(format!("{name}-{size}.png")),
            host(&logo),
        );
        if is_image(&path) {
            return Ok(Some(path.to_string_lossy().into_owned()));
        }
        // a host in trouble may have answered with a page
        let _ = std::fs::remove_file(&path);
        if (self.live.silent.lock().get(&host)).is_some_and(|at| at.elapsed() < SILENCE) {
            return Ok(None);
        }
        let agent = self.live.logos.get_or_init(|| {
            ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(3))
                .timeout(LOGO)
                .user_agent(NAME)
                .build()
        });
        let file = CacheName {
            name: &name,
            size: &size,
            ext: "png",
        };
        let begun = Instant::now();
        match artwork_file(agent, &self.cache_dir, file, &logo, None, None) {
            Ok(path) => Ok(is_image(&path).then(|| path.to_string_lossy().into_owned())),
            Err(e) => {
                // one that answers may still stop halfway
                if matches!(e, ArtworkError::Transport(_)) || begun.elapsed() >= LOGO {
                    self.live.silent.lock().insert(host, Instant::now());
                }
                Err(CoreError::SourceUnavailable {
                    source_id: "live".to_string(),
                    msg: e.to_string(),
                })
            }
        }
    }

    fn live_dir(&self) -> PathBuf {
        self.cache_dir.join("live")
    }

    /// What is held, from the store and the disk the first time: none without a playlist.
    fn live_state(&self) -> MutexGuard<'_, Option<State>> {
        fn read<T: DeserializeOwned>(dir: PathBuf, name: &str) -> Option<T> {
            serde_json::from_slice(&std::fs::read(dir.join(name)).ok()?).ok()
        }
        let mut state = self.live.state.lock();
        if state.is_none() && self.has_live() {
            let list: Option<List> = read(self.live_dir(), "list.json");
            let guides = 0..list.as_ref().map_or(0, |list| list.guides.len());
            *state = Some(State {
                kept: load_json(self.store.as_ref(), LIVE_KEY),
                list: list.map(Arc::new),
                guides: guides
                    .map(|nth| read(self.live_dir(), &guide_file(nth)).unwrap_or_default())
                    .collect(),
                ..Default::default()
            });
        }
        state
    }

    fn keep_live(&self, kept: &Kept) {
        let kept = serde_json::to_vec(kept).unwrap_or_default();
        self.store.set(LIVE_KEY.to_string(), kept);
    }

    /// The disk may be full, or the system take the file back: it is read again then.
    fn write_live(&self, name: &str, bytes: &[u8]) {
        let dir = self.live_dir();
        let part = dir.join("part");
        let _ = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(&part, bytes))
            .and_then(|()| std::fs::rename(&part, dir.join(name)));
    }

    /// Has a thread read what is due, unless one does.
    fn refresh_live(&self, state: &mut State) {
        let now = unix_now();
        let list_due = state.list_due(now);
        let due = list_due || state.guides.iter().any(|guide| state.guide_due(guide, now));
        if state.is_reading() || !due {
            return;
        }
        // None only while the core itself is being dropped
        let Some(this) = self.self_ref.upgrade() else {
            return;
        };
        let reading = Arc::new(());
        state.reading = Arc::downgrade(&reading);
        let again = list_due.then(|| state.kept.address.clone());
        std::thread::spawn(move || {
            crate::lower_thread_qos();
            this.read_live(&reading, again);
            drop(reading);
            // a request between its look and its wait holds the lock: it is told too
            drop(this.live.state.lock());
            this.live.read.notify_all();
        });
    }

    /// Reads the playlist when `again` tells its address, then each guide that is due, all of them
    /// when the playlist is new.
    fn read_live(&self, reading: &Arc<()>, again: Option<String>) {
        let wanted = || {
            let state = self.live.state.lock();
            (state.as_ref()).is_some_and(|state| state.is_read_by(reading))
        };
        let mut all = false;
        match again.map(|address| read_list(&address, wanted)) {
            Some(Ok(list)) => {
                all = true;
                let bytes = serde_json::to_vec(&*list).unwrap_or_default();
                self.settle_live(reading, |state| {
                    self.write_live("list.json", &bytes);
                    state.guides.resize_with(list.guides.len(), Guide::default);
                    (state.list, state.list_failed) = (Some(list), None);
                });
                self.live.read.notify_all();
            }
            Some(Err(e)) => self.settle_live(reading, |state| {
                state.list_failed = Some((unix_now(), e.to_string()));
            }),
            None => {}
        }
        let list = |state: &State| state.list.clone();
        let Some(list) = self.live.state.lock().as_ref().and_then(list) else {
            return;
        };
        for (nth, address) in list.guides.iter().enumerate() {
            let now = unix_now();
            let (channels, room) = match &*self.live.state.lock() {
                Some(state) if state.is_read_by(reading) => {
                    if !all && !state.guide_due(&state.guides[nth], now) {
                        continue;
                    }
                    state.left(nth, &list, now)
                }
                _ => return,
            };
            if channels.is_empty() || room == 0 {
                self.settle_live(reading, |state| state.guides[nth].read_at = now);
                continue;
            }
            let guide = (fetch(address, wanted).ok())
                .and_then(|(_, body)| Guide::read(body, &channels, room, now).ok());
            let bytes = serde_json::to_vec(&guide).unwrap_or_default();
            self.settle_live(reading, |state| {
                let held = &mut state.guides[nth];
                match guide {
                    None => held.failed_at = Some(unix_now()),
                    // a file that is empty for a while takes nothing away
                    Some(guide) if guide.until().is_none() && held.until() > Some(now) => {
                        (held.read_at, held.failed_at) = (now, None);
                    }
                    Some(guide) => {
                        self.write_live(&guide_file(nth), &bytes);
                        *held = guide;
                    }
                }
            });
            if nth + 1 < list.guides.len() {
                self.live.read.notify_all();
            }
        }
    }

    /// Has what was read change the state, unless another playlist took its place or none did.
    fn settle_live(&self, reading: &Arc<()>, change: impl FnOnce(&mut State)) {
        let mut state = self.live.state.lock();
        if let Some(state) = state.as_mut().filter(|state| state.is_read_by(reading)) {
            change(state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::MemStore;
    use super::*;
    use crate::plex::fake::{FakeServer, Reply};
    use flate2::{write::GzEncoder, Compression};
    use serde_json::{json, Value};
    use std::io::Write;

    const HOUR: i64 = 3600;

    /// A provider whose files change, a viewer's store and the cache the system may take.
    struct Home {
        server: FakeServer,
        files: Arc<Mutex<HashMap<String, Reply>>>,
        store: Arc<MemStore>,
        cache: tempfile::TempDir,
        core: Arc<LexisCore>,
        now: i64,
    }

    impl Home {
        fn new() -> Home {
            let files: Arc<Mutex<HashMap<String, Reply>>> = Arc::default();
            let served = files.clone();
            let server = FakeServer::start_with_workers(4, move |req| {
                let path = req.url.split('?').next().unwrap();
                match served.lock().get(path) {
                    Some(reply) => Reply {
                        status: reply.status,
                        headers: reply.headers.clone(),
                        body: reply.body.clone(),
                    },
                    None => Reply::status(404),
                }
            });
            let (store, cache) = (Arc::new(MemStore::default()), tempfile::tempdir().unwrap());
            let core = launch(&store, &cache);
            Home {
                server,
                files,
                store,
                cache,
                core,
                now: unix_now(),
            }
        }

        fn serve(&self, path: &str, body: impl Into<Vec<u8>>) {
            let body = body.into();
            let reply = Reply {
                body,
                ..Reply::status(200)
            };
            self.files.lock().insert(path.to_string(), reply);
        }

        fn take(&self, path: &str) {
            self.files.lock().remove(path);
        }

        fn address(&self, path: &str) -> String {
            format!("{}{path}", self.server.base_url)
        }

        /// Keeps the playlist of `text`, and has its guides read.
        fn keep(&self, text: impl Into<Vec<u8>>) -> Value {
            self.serve("/tv/list.m3u", text);
            let address = self.address("/tv/list.m3u?user=zoe&password=sesame");
            self.core
                .set_live_source(&address)
                .unwrap_or_else(|e| panic!("{e}"));
            self.list(true)
        }

        /// The list as it is, or once every guide was read.
        fn list(&self, wait: bool) -> Value {
            loop {
                let list = serde_json::to_value(self.core.live_channels(wait).unwrap()).unwrap();
                if !wait || list["guide"] != "loading" {
                    return list;
                }
            }
        }

        fn programmes(&self, channel: &Value) -> Value {
            let id = channel["id"].as_str().unwrap().parse().unwrap();
            serde_json::to_value(self.core.live_programmes(id).unwrap()).unwrap()
        }

        fn relaunch(&mut self) {
            self.core = launch(&self.store, &self.cache);
        }

        /// Relaunches with what was read made older.
        fn age(&mut self, name: &str, by: i64) {
            let path = self.cache.path().join("live").join(name);
            let mut held: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            held["read_at"] = json!(held["read_at"].as_i64().unwrap() - by);
            std::fs::write(path, held.to_string()).unwrap();
            self.relaunch();
        }

        /// The files asked for since the last time, in order.
        fn asked(&self, before: &mut usize) -> Vec<String> {
            let all = self.server.requests();
            let new = all[*before..]
                .iter()
                .map(|req| req.url.split('?').next().unwrap().to_string());
            let new = new.collect();
            *before = all.len();
            new
        }

        /// A programme from and to some hours from now, `None` when its end is not told.
        fn programme(&self, channel: &str, from: f64, to: Option<f64>, title: &str) -> String {
            let at = |hours: f64| stamp(self.now + (hours * HOUR as f64) as i64);
            let stop = to.map_or(String::new(), |to| format!(" stop=\"{} +0000\"", at(to)));
            let start = at(from);
            format!(
                "<programme start=\"{start} +0000\"{stop} channel=\"{channel}\">\
                 <title lang=\"en\">{title}</title></programme>\n"
            )
        }
    }

    fn launch(store: &Arc<MemStore>, cache: &tempfile::TempDir) -> Arc<LexisCore> {
        LexisCore::new(cache.path().to_string_lossy().into_owned(), store.clone()).unwrap()
    }

    fn stamp(at: i64) -> String {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let ask = "SELECT strftime('%Y%m%d%H%M%S', ?1, 'unixepoch')";
        db.query_row(ask, [at], |row| row.get(0)).unwrap()
    }

    fn gzip(text: &str) -> Vec<u8> {
        let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(text.as_bytes()).unwrap();
        packed.finish().unwrap()
    }

    fn guide(inside: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE tv SYSTEM \"xmltv.dtd\">\n\
             <tv generator-info-name=\"example\">\n{inside}</tv>\n"
        )
    }

    /// A server that sends `text`, then a line at a time without an end.
    fn dripping(text: String, every: Duration) -> String {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut client in server.incoming().flatten() {
                let text = text.clone();
                std::thread::spawn(move || {
                    let _ = client.read(&mut [0; 4096]);
                    let head = "HTTP/1.1 200 OK\r\nContent-Length: 100000000\r\n\r\n";
                    let mut sent = client.write_all((head.to_string() + &text).as_bytes());
                    while sent.is_ok() {
                        std::thread::sleep(every);
                        sent = client.write_all(b"\n");
                    }
                });
            }
        });
        base
    }

    fn names(list: &Value) -> Vec<&str> {
        let channels = list["channels"].as_array().unwrap();
        channels
            .iter()
            .map(|channel| channel["name"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn a_playlist_as_providers_write_them_gives_its_channels() {
        let home = Home::new();
        let mut text = b"\xef\xbb\xbf#EXTM3U\r\n\
            #EXTINF:-1 tvg-id=\"one.example\" tvg-chno=\"12\" tvg-logo=\"/one.png\" group-title=\"News, talk\",Channel \"One\", the first\r\n\
            http://example.com/one/index.m3u8?token=a,b\r\n\
            #EXTINF:-1,Two\r\n#EXTGRP:Films\r\n#EXTVLCOPT:network-caching=1000\r\n\r\n\
            two/index.m3u8\r\n\
            #EXTINF:-1 group-title=\"\" tvg-name=\"Three \"3\" again, live\" radio=false,\r\n\
            //example.com/three\r\n\
            #EXTINF:5400 group-title=\"Films\",A film\r\nhttp://example.com/movie/7.MKV?token=1\r\n\
            #EXTINF:-1,A camera\r\nrtsp://example.com/camera\r\n\
            http://example.com/no-name-before-it\r\n\
            #EXTINF:-1 tvg-chno=x,\r\nHTTPS://example.com/five\r\n"
            .to_vec();
        text.extend(
            b"#EXTINF:-1 group-title=\"G\xe9n\xe9ral\",T\xe9l\xe9\nhttp://example.com/latin",
        );
        let list = home.keep(text);
        let told: Vec<_> = (list["channels"].as_array().unwrap().iter())
            .map(|c| json!([c["number"], c["name"], c["group"], c["logo"]]))
            .collect();
        assert_eq!(
            json!(told),
            json!([
                [12, "Channel \"One\", the first", "News, talk", true],
                [2, "Two", "Films", false],
                [3, "Three \"3\" again, live", null, false],
                [4, "4", null, false],
                [5, "T\u{e9}l\u{e9}", "G\u{e9}n\u{e9}ral", false],
            ])
        );
        let held = std::fs::read(home.cache.path().join("live/list.json")).unwrap();
        let held: Value = serde_json::from_slice(&held).unwrap();
        let address = |n: usize| held["channels"][n]["address"].as_str().unwrap().to_string();
        assert_eq!(address(0), "http://example.com/one/index.m3u8?token=a,b");
        assert_eq!(address(1), home.address("/tv/two/index.m3u8"));
        assert_eq!(address(2), "http://example.com/three");
        assert_eq!(held["channels"][0]["logo"], home.address("/one.png"));
        assert_eq!(
            (&list["guide"], &list["until"], &list["last"]),
            (&json!("none"), &Value::Null, &Value::Null)
        );
    }

    #[test]
    fn a_channel_keeps_its_id_wherever_its_row_goes() {
        let home = Home::new();
        let row = |id: &str, name: &str, path: &str| {
            format!("#EXTINF:-1 tvg-id=\"{id}\",{name}\nhttp://example.com/{path}\n")
        };
        let ids = |list: &Value| {
            let channels = list["channels"].as_array().unwrap();
            channels
                .iter()
                .map(|c| c["id"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        let (one, two) = (row("one", "One", "a"), row("two", "Two", "b"));
        let spare = row("one", "One", "c");
        let before = ids(&home.keep(format!("#EXTM3U\n{one}{two}{spare}")));
        let after = ids(&home.keep(format!(
            "#EXTM3U\n{}{two}{one}{spare}",
            row("new", "New", "d")
        )));
        assert_eq!(
            [&after[1], &after[2], &after[3]],
            [&before[1], &before[0], &before[2]]
        );
        let all: std::collections::HashSet<_> = before.iter().chain(&after).collect();
        assert_eq!(all.len(), 4);

        // several of a name are told apart by their groups, and one without a name by its address
        let sport = |group: &str| {
            format!("#EXTINF:-1 group-title=\"{group}\",Sport\nhttp://example.com/{group}\n")
        };
        let bare = "#EXTINF:-1,\nhttp://example.com/bare\n";
        let two = ["a", "b"].map(sport).concat();
        let before = ids(&home.keep(format!("#EXTM3U\n{two}{bare}")));
        let after = ids(&home.keep(format!("#EXTM3U\n{}{two}{bare}", sport("new"))));
        assert_eq!(after[1..], before);
        assert!(!before.contains(&after[0]));
        assert!(all
            .iter()
            .all(|id| id.len() <= 16 && id.bytes().all(|b| b.is_ascii_digit())));
    }

    #[test]
    fn a_playlist_that_gives_no_channel_is_not_kept_and_its_address_never_told() {
        let home = Home::new();
        home.serve("/page", "<html>\n<p>Sign in\n</html>");
        home.serve(
            "/films",
            "#EXTM3U\n#EXTINF:1,Film\nhttp://example.com/film.mp4\n",
        );
        home.serve(
            "/one.m3u8",
            "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\n1.ts\n",
        );
        let refused = |address: &str| match home.core.set_live_source(address) {
            Ok(_) => panic!("{address} was kept"),
            Err(e) => {
                let why = e.to_string();
                assert!(
                    !["zoe", "sesame", "/page", "http"]
                        .iter()
                        .any(|s| why.contains(s)),
                    "{why}"
                );
                (matches!(e, LiveError::Empty(_)), why)
            }
        };
        for path in ["/page", "/films", "/one.m3u8"] {
            let (empty, why) = refused(&home.address(&format!("{path}?user=zoe&password=sesame")));
            assert!(empty && why.starts_with("127.0.0.1"), "{why}");
        }
        let (empty, why) = refused(&home.address("/gone?user=zoe&password=sesame"));
        assert_eq!((empty, &why[..]), (false, "127.0.0.1 answers 404"));
        for address in ["http://zoe:sesame@127.0.0.1:1/list", "zoe:sesame", ""] {
            assert!(!refused(address).0);
        }
        assert!(!home.core.has_live());
        assert!(matches!(
            home.core.live_channels(false),
            Err(CoreError::NotFound { .. })
        ));
        assert!(matches!(
            home.core.live_source(),
            Err(CoreError::NotFound { .. })
        ));
        assert_eq!(home.store.data.lock().get(LIVE_KEY), None);
        assert!(!home.cache.path().join("live").exists());

        // nor does it take the place of the one kept
        home.keep("#EXTM3U\n#EXTINF:-1,One\nhttp://example.com/1\n");
        refused(&home.address("/gone"));
        assert_eq!(names(&home.list(false)), ["One"]);
        let told = serde_json::to_value(home.core.live_source().unwrap()).unwrap();
        assert_eq!(
            (&told["host"], &told["channels"]),
            (&json!("127.0.0.1"), &json!(1))
        );
        assert_eq!(
            (&told["error"], &told["guide"]),
            (&Value::Null, &json!("none"))
        );
        assert!((home.now..home.now + 60).contains(&told["read_at"].as_i64().unwrap()));
    }

    #[test]
    fn the_last_address_given_is_the_one_kept_however_late_another_answers() {
        let home = Home::new();
        let (arrived, comes) = std::sync::mpsc::channel();
        let (go_on, goes_on) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new((arrived, goes_on));
        let slow = FakeServer::start(move |_| {
            let held = held.lock();
            held.0.send(()).unwrap();
            let _ = held.1.recv();
            Reply {
                body: "#EXTM3U\n#EXTINF:-1,Old\nhttp://example.com/1\n".into(),
                ..Reply::status(200)
            }
        });
        for forgotten in [false, true] {
            std::thread::scope(|scope| {
                let first = scope.spawn(|| home.core.set_live_source(&slow.base_url).is_ok());
                comes.recv().unwrap();
                home.keep("#EXTM3U\n#EXTINF:-1,New\nhttp://example.com/1\n");
                if forgotten {
                    home.core.forget_live_source();
                }
                go_on.send(()).unwrap();
                assert!(!first.join().unwrap());
            });
            assert_eq!(home.core.has_live(), !forgotten);
            if !forgotten {
                assert_eq!(names(&home.list(false)), ["New"]);
            }
        }
    }

    #[test]
    fn channels_have_their_programmes_by_id_then_by_name_then_from_the_next_guide() {
        let home = Home::new();
        let p = |channel, from, to, title| home.programme(channel, from, Some(to), title);
        home.serve("/first.xml", gzip(&guide(&[
            "<channel id=\"one\"><display-name>Two</display-name><icon src=\"http://example.com/1.png\"/></channel>\n",
            "<channel id=\"b&amp;w\"><display-name lang='en'>Second</display-name>\
             <display-name><![CDATA[T\u{c9}L\u{c9} & Co]]></display-name></channel>\n",
            "<!-- <programme channel=\"one\"> -->\n",
            &p("one", -30.0, -29.0, "Over"),
            &p("one", 1.0, 2.0, "Then"),
            &p("one", -1.0, 1.0, "Now"),
            &p("one", 37.0, 38.0, "Too far"),
            &p("b&amp;w", -0.5, 0.5, "By name &#233; &amp; &unknown;"),
            &p("other", -0.5, 0.5, "Nobody's"),
            "<channel id=\"\"><display-name></display-name><icon src=\"http://example.com/0.png\"/></channel>\n",
            "<channel id=\"bare\"><display-name> </display-name><icon src=\"http://example.com/0.png\"/></channel>\n",
            &p("bare", -0.5, 0.5, "Nobody's either"),
            &p("", -0.5, 0.5, "Nor this"),
        ].concat())));
        home.serve(
            "/second.xml",
            guide(
                &[
                    "<channel id=\"one\"><display-name>One</display-name></channel>\n",
                    &p("one", -1.0, 1.0, "Not this one"),
                    &p("four", 3.0, 4.0, "Later"),
                ]
                .concat(),
            ),
        );
        let list = home.keep(
            "#EXTM3U x-tvg-url=\"/first.xml, /second.xml\" url-tvg=\"/second.xml\"\n\
             #EXTINF:-1 tvg-id=\"one\" tvg-name=\"Second\",One\nhttp://example.com/1\n\
             #EXTINF:-1 tvg-id=\"one\" tvg-logo=\"http://example.com/own.png\",One HD\nhttp://example.com/1hd\n\
             #EXTINF:-1 tvg-id=\"none\",t\u{e9}l\u{e9} & co\nhttp://example.com/2\n\
             #EXTINF:-1 tvg-id=\"four\",Four\nhttp://example.com/4\n\
             #EXTINF:-1 tvg-id=\"ONE\",Five\nhttp://example.com/5\n",
        );
        let titles: Vec<_> = (list["channels"].as_array().unwrap().iter())
            .map(|c| json!([c["now"]["title"], c["next"]["title"], c["logo"]]))
            .collect();
        assert_eq!(
            json!(titles),
            json!([
                ["Now", "Then", true],
                ["Now", "Then", true],
                ["By name \u{e9} & &unknown;", null, false],
                [null, "Later", false],
                [null, null, false],
            ])
        );
        let at = |hours: f64| home.now + (hours * HOUR as f64) as i64;
        assert_eq!(
            list["channels"][0]["now"],
            json!({ "title": "Now", "start": at(-1.0), "stop": at(1.0) })
        );
        assert_eq!(
            (&list["guide"], &list["until"]),
            (&json!("ready"), &json!(at(0.5)))
        );
        assert_eq!(
            home.asked(&mut 0),
            ["/tv/list.m3u", "/first.xml", "/second.xml"]
                .map(String::from)
                .to_vec()
        );
    }

    #[test]
    fn programmes_end_where_the_next_begins_and_their_times_have_a_zone_or_not() {
        let home = Home::new();
        let (far, near) = (stamp(home.now + 3 * HOUR), stamp(home.now + HOUR));
        let words = "word ".repeat(100);
        home.serve("/guide", guide(&[
            home.programme("one", -9.0, None, "Before"),
            home.programme("one", 4.0, None, "Last"),
            home.programme("one", -2.0, None, "Now"),
            home.programme("one", -5.0, Some(-4.0), "Over"),
            // in one zone and in another
            format!("<programme start=\"{far} +0200\" channel=\"one\"><title>Next</title>\n\
                      <title lang=\"fr\">Suivant</title><desc>\n  {words}</desc><desc>Other</desc></programme>\n"),
            format!("<programme start='{near} -0130' stop='' channel='one'><title>Third</title><desc/></programme>\n"),
            // no seconds, no zone
            format!("<programme start=\"{}\" channel=\"two\"><title>Bare</title></programme>\n", &near[..12]),
            home.programme("two", 3.0, Some(5.0), "Long"),
            home.programme("two", 4.0, Some(6.0), "Over it"),
            // one inside another, and a zone that may be any of several
            home.programme("three", -1.0, Some(5.0), "Evening"),
            home.programme("three", 1.0, Some(1.5), "News"),
            home.programme("three", 2.0, None, "Weather"),
            home.programme("three", 3.0, Some(4.0), "More news"),
            format!("<programme start=\"{far} EST\" channel=\"three\"><title>Somewhere</title></programme>\n"),
        ].concat()));
        let list = home.keep(
            "#EXTM3U x-tvg-url=\"/guide\"\n#EXTINF:-1 tvg-id=\"one\",One\nhttp://example.com/1\n\
             #EXTINF:-1 tvg-id=\"two\",Two\nhttp://example.com/2\n\
             #EXTINF:-1 tvg-id=\"three\",Three\nhttp://example.com/3\n",
        );
        let told = |channel: usize| {
            let programmes = home.programmes(&list["channels"][channel]);
            let at = |time: &Value| (time.as_i64().unwrap() - home.now) as f64 / HOUR as f64;
            let told = programmes.as_array().unwrap().iter().map(|p| {
                (
                    p["title"].as_str().unwrap().to_string(),
                    at(&p["start"]),
                    at(&p["stop"]),
                )
            });
            told.collect::<Vec<_>>()
        };
        let own = |told: &[(&str, f64, f64)]| {
            told.iter()
                .map(|&(title, from, to)| (title.to_string(), from, to))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            told(0),
            own(&[("Now", -2.0, 1.0), ("Next", 1.0, 2.5), ("Third", 2.5, 4.0)])
        );
        let seconds = (home.now % 60) as f64 / HOUR as f64;
        let two = told(1);
        assert!((two[0].1 - (1.0 - seconds)).abs() < 1e-9, "{two:?}");
        assert_eq!(two[1..], own(&[("Long", 3.0, 4.0), ("Over it", 4.0, 6.0)]));
        assert_eq!(
            told(2),
            own(&[
                ("Evening", -1.0, 1.0),
                ("News", 1.0, 1.5),
                ("Evening", 1.5, 2.0),
                ("Weather", 2.0, 3.0),
                ("More news", 3.0, 4.0),
                ("Evening", 4.0, 5.0),
            ])
        );
        let programmes = home.programmes(&list["channels"][0]);
        let summary = programmes[1]["summary"].as_str().unwrap();
        assert!(
            summary.starts_with("word word") && summary.ends_with("word..."),
            "{summary}"
        );
        assert!(summary.len() <= 303, "{}", summary.len());
        assert_eq!(programmes[2]["summary"], Value::Null);
    }

    #[test]
    fn a_guide_is_opened_by_its_first_bytes_and_read_in_latin_1() {
        let home = Home::new();
        let of = |channel, title| guide(&home.programme(channel, -1.0, Some(1.0), title));
        let latin: Vec<u8> = of("one", "Caf\u{e9}").chars().map(|c| c as u8).collect();
        let reply = |headers: &[(&str, &str)], body: Vec<u8>| Reply {
            status: 200,
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body,
        };
        let packed = |text: String| gzip(&text);
        for (path, file) in [
            // plain under a packed name and type, packed under a plain one, packed on the way, and
            // both
            (
                "/1.xml.gz",
                reply(&[("Content-Type", "application/gzip")], latin),
            ),
            (
                "/2.xml",
                reply(&[("Content-Type", "text/xml")], packed(of("two", "2"))),
            ),
            (
                "/3.xml",
                reply(&[("Content-Encoding", "gzip")], packed(of("three", "3"))),
            ),
            (
                "/4.xml.gz",
                reply(&[("Content-Encoding", "gzip")], {
                    let mut twice = GzEncoder::new(Vec::new(), Compression::fast());
                    twice.write_all(&packed(of("four", "4"))).unwrap();
                    twice.finish().unwrap()
                }),
            ),
        ] {
            home.files.lock().insert(path.to_string(), file);
        }
        let list = home.keep(
            "#EXTM3U x-tvg-url=\"/1.xml.gz,/2.xml,/3.xml,/4.xml.gz\"\n\
             #EXTINF:-1 tvg-id=\"one\",1\nhttp://example.com/1\n#EXTINF:-1 tvg-id=\"two\",2\nhttp://example.com/2\n\
             #EXTINF:-1 tvg-id=\"three\",3\nhttp://example.com/3\n#EXTINF:-1 tvg-id=\"four\",4\nhttp://example.com/4\n",
        );
        let on = |n: usize| {
            list["channels"][n]["now"]["title"]
                .as_str()
                .unwrap_or_default()
        };
        assert_eq!([on(0), on(1), on(2), on(3)], ["Caf\u{e9}", "2", "3", "4"]);
    }

    /// One channel, a guide of `hours`, and how often each was asked for.
    fn followed(hours: f64) -> (Home, usize) {
        let home = Home::new();
        home.serve(
            "/guide",
            guide(&home.programme("one", -1.0, Some(hours), "Now")),
        );
        home.keep(
            "#EXTM3U x-tvg-url=\"/guide\"\n#EXTINF:-1 tvg-id=\"one\",One\nhttp://example.com/1\n",
        );
        let mut before = 0;
        assert_eq!(home.asked(&mut before), ["/tv/list.m3u", "/guide"]);
        (home, before)
    }

    #[test]
    fn what_was_read_is_read_again_only_once_old_and_as_the_list_is_asked() {
        let (mut home, mut before) = followed(30.0);
        home.relaunch();
        assert!(home.core.live.state.lock().is_none());
        assert!(home.core.has_live());
        home.core.live_source().unwrap();
        assert_eq!(home.list(true)["channels"][0]["now"]["title"], "Now");
        assert_eq!(home.asked(&mut before), [""; 0]);

        home.age("guide-0.json", 13 * HOUR);
        home.core.live_source().unwrap();
        assert_eq!(home.asked(&mut before), [""; 0]);
        let list = home.list(false);
        assert_eq!(
            (&list["guide"], &list["channels"][0]["now"]["title"]),
            (&json!("loading"), &json!("Now"))
        );
        assert_eq!(home.list(true)["guide"], "ready");
        home.list(true);
        assert_eq!(home.asked(&mut before), ["/guide"]);

        home.age("list.json", 23 * HOUR);
        home.list(true);
        assert_eq!(home.asked(&mut before), [""; 0]);
        home.serve(
            "/tv/list.m3u",
            "#EXTM3U\n#EXTINF:-1,Other\nhttp://example.com/2\n",
        );
        home.age("list.json", 2 * HOUR);
        assert_eq!(names(&home.list(false)), ["One"]);
        assert_eq!(names(&home.list(true)), ["Other"]);
        assert_eq!(home.asked(&mut before), ["/tv/list.m3u"]);

        // the system took the cache back
        std::fs::remove_dir_all(home.cache.path()).unwrap();
        std::fs::create_dir(home.cache.path()).unwrap();
        home.relaunch();
        assert_eq!(names(&home.list(false)), ["Other"]);
        assert_eq!(home.asked(&mut before), ["/tv/list.m3u"]);
    }

    #[test]
    fn a_guide_that_ends_soon_is_read_again_within_the_hour_and_not_before() {
        // in five hours, or before it was read
        for hours in [5.0, -0.5] {
            let (mut home, mut before) = followed(hours);
            home.age("guide-0.json", HOUR / 2);
            home.list(true);
            assert_eq!(home.asked(&mut before), [""; 0]);
            home.age("guide-0.json", HOUR);
            home.list(true);
            assert_eq!(home.asked(&mut before), ["/guide"]);
        }
    }

    #[test]
    fn a_guide_left_empty_takes_nothing_away_while_the_one_before_goes_on() {
        let (mut home, mut before) = followed(30.0);
        home.serve("/guide", guide(""));
        home.age("guide-0.json", 13 * HOUR);
        for _ in 0..2 {
            let list = home.list(true);
            assert_eq!(list["channels"][0]["now"]["title"], "Now");
            assert_eq!(list["guide"], "ready");
        }
        assert_eq!(home.asked(&mut before), ["/guide"]);
    }

    #[test]
    fn what_drips_hides_no_other_guide_and_is_left_in_the_end() {
        let home = Home::new();
        let every = Duration::from_millis(100);
        home.serve("/a", guide(&home.programme("one", -1.0, Some(30.0), "A")));
        let text = format!(
            "#EXTM3U x-tvg-url=\"/a,{}\"\n#EXTINF:-1 tvg-id=\"one\",One\nhttp://example.com/1\n\
             #EXTINF:-1,Two\nhttp://example.com/2\n",
            dripping("<tv>".to_string(), every)
        );
        home.serve("/list", text.clone());
        let begun = Instant::now();
        home.core.set_live_source(&home.address("/list")).unwrap();
        std::thread::scope(|scope| {
            let late = scope.spawn(|| home.core.set_live_source(&dripping(text, every)).is_err());
            let mut list = home.list(false);
            while list["channels"][0]["now"] == Value::Null {
                list = serde_json::to_value(home.core.live_channels(true).unwrap()).unwrap();
            }
            assert_eq!(
                (&list["guide"], &list["channels"][0]["now"]["title"]),
                (&json!("loading"), &json!("A"))
            );
            assert_eq!(home.list(true)["guide"], "ready");
            assert!(late.join().unwrap());
        });
        assert!((LONGEST..LONGEST + WAIT).contains(&begun.elapsed()));
    }

    #[test]
    fn a_failed_reading_keeps_what_is_held_and_is_not_tried_at_each_look() {
        let (mut home, mut before) = followed(30.0);
        home.take("/guide");
        home.serve("/tv/list.m3u", "<html>Too many connections</html>");
        home.age("guide-0.json", 13 * HOUR);
        home.age("list.json", 25 * HOUR);
        for _ in 0..3 {
            let list = home.list(true);
            assert_eq!(
                (&list["channels"][0]["now"]["title"], &list["guide"]),
                (&json!("Now"), &json!("ready"))
            );
        }
        assert_eq!(home.asked(&mut before), ["/tv/list.m3u", "/guide"]);
        let told = serde_json::to_value(home.core.live_source().unwrap()).unwrap();
        assert_eq!(told["error"], "127.0.0.1 gives no list of channels");

        // nothing is held to be kept: each look tries again
        std::fs::remove_dir_all(home.cache.path().join("live")).unwrap();
        home.relaunch();
        home.take("/tv/list.m3u");
        for _ in 0..2 {
            let failed = home.core.live_channels(false).err().unwrap();
            assert!(
                matches!(&failed, CoreError::SourceUnavailable { msg, .. } if msg == "127.0.0.1 answers 404")
            );
        }
        assert_eq!(home.asked(&mut before), ["/tv/list.m3u"; 2]);
    }

    #[test]
    fn a_guide_among_several_that_fails_is_alone_to_be_read_again() {
        let mut home = Home::new();
        let of =
            |channel: &str, title: &str| guide(&home.programme(channel, -1.0, Some(30.0), title));
        home.serve("/a", of("one", "A"));
        let page =
            "#EXTM3U x-tvg-url=\"/a,/b\"\n#EXTINF:-1 tvg-id=\"one\",One\nhttp://example.com/1\n\
                    #EXTINF:-1 tvg-id=\"two\",Two\nhttp://example.com/2\n";
        let on = |list: Value| [0, 1].map(|n| list["channels"][n]["now"]["title"].clone());
        assert_eq!(on(home.keep(page)), [json!("A"), Value::Null]);
        home.serve("/b", of("two", "B"));
        let mut before = 0;
        home.asked(&mut before);
        home.list(true);
        assert_eq!(home.asked(&mut before), [""; 0]);
        home.core.live.state.lock().as_mut().unwrap().guides[1].failed_at = Some(home.now - PAUSE);
        assert_eq!(on(home.list(true)), [json!("A"), json!("B")]);
        assert_eq!(home.asked(&mut before), ["/b"]);

        // its channels keep what they had
        home.serve("/a", of("one", "A again"));
        home.serve("/b", "<html></html>");
        home.age("guide-0.json", 13 * HOUR);
        home.age("guide-1.json", 13 * HOUR);
        assert_eq!(on(home.list(true)), [json!("A again"), json!("B")]);

        // no guide at all is one that failed
        home.take("/a");
        home.take("/b");
        assert_eq!(home.keep(page)["guide"], "failed");
    }

    #[test]
    fn favourites_come_first_and_stay_until_the_playlist_is_forgotten() {
        let mut home = Home::new();
        let rows = |count: usize| {
            let row = |n| format!("#EXTINF:-1,{n}\nhttp://example.com/{n}\n");
            format!("#EXTM3U\n{}", (1..=count).map(row).collect::<String>())
        };
        let list = home.keep(rows(4));
        let ids: Vec<i64> = (list["channels"].as_array().unwrap().iter())
            .map(|c| c["id"].as_str().unwrap().parse().unwrap())
            .collect();
        home.core.set_live_favourite(ids[3], true).unwrap();
        home.core.set_live_favourite(ids[1], true).unwrap();
        home.core.live_watched(ids[2]);
        let writes = || home.store.writes.load(std::sync::atomic::Ordering::Relaxed);
        let before = writes();
        home.core.set_live_favourite(ids[1], true).unwrap();
        home.core.live_watched(ids[2]);
        assert_eq!(writes(), before);
        assert!(home.core.set_live_favourite(7, true).is_err());
        home.relaunch();
        let list = home.list(false);
        assert_eq!(names(&list), ["2", "4", "1", "3"]);
        assert_eq!(
            (&list["channels"][1]["favourite"], &list["last"]),
            (&json!(true), &json!(ids[2].to_string()))
        );
        home.core.set_live_favourite(ids[1], false).unwrap();
        assert_eq!(names(&home.list(false)), ["4", "1", "2", "3"]);

        // the oldest leaves its place, and the last channel is not told once it is gone
        let list = home.keep(rows(2).replace(",1\n", ",5\n") + &rows(MAX_FAVOURITES + 9)[8..]);
        assert_eq!(
            list["channels"].as_array().unwrap().len(),
            MAX_FAVOURITES + 11
        );
        for channel in list["channels"].as_array().unwrap().iter().skip(1) {
            let id = channel["id"].as_str().unwrap().parse().unwrap();
            home.core.set_live_favourite(id, true).unwrap();
        }
        let list = home.list(false);
        let favourites = list["channels"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["favourite"] == true);
        assert_eq!(favourites.count(), MAX_FAVOURITES);
        assert!(home.store.data.lock()[LIVE_KEY].len() < 5000);

        home.core.forget_live_source();
        assert!(!home.core.has_live() && !home.cache.path().join("live").exists());
        home.relaunch();
        assert!(home.core.live_channels(true).is_err());
        let list = home.keep(rows(4));
        assert_eq!(
            (names(&list), &list["last"]),
            (vec!["1", "2", "3", "4"], &Value::Null)
        );
    }

    #[test]
    fn a_playlist_forgotten_as_its_guide_is_read_leaves_nothing() {
        let home = Home::new();
        let (arrived, goes_on) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let (arrived, goes_on) = (
            (Mutex::new(arrived.0), arrived.1),
            (goes_on.0, Mutex::new(goes_on.1)),
        );
        let slow = FakeServer::start(move |_| {
            arrived.0.lock().send(()).unwrap();
            let _ = goes_on.1.lock().recv();
            Reply {
                body: guide("").into(),
                ..Reply::status(200)
            }
        });
        home.serve(
            "/list",
            format!(
                "#EXTM3U x-tvg-url=\"{}/guide\"\n#EXTINF:-1,One\nhttp://example.com/1\n",
                slow.base_url
            ),
        );
        home.core.set_live_source(&home.address("/list")).unwrap();
        arrived.1.recv().unwrap();
        assert_eq!(home.list(false)["guide"], "loading");
        home.core.forget_live_source();
        goes_on.0.send(()).unwrap();
        let ended = Instant::now() + Duration::from_secs(20);
        while Arc::strong_count(&home.core) > 1 {
            assert!(Instant::now() < ended, "the guide is still read");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(home.core.live_channels(false).is_err());
        assert!(!home.cache.path().join("live").exists());
    }

    #[test]
    fn a_logo_comes_from_the_playlist_or_the_guide_with_no_credential() {
        let home = Home::new();
        home.serve("/own.png", "<html>busy</html>");
        home.serve("/icon.png", "GIF89a icon");
        home.serve(
            "/guide",
            guide(&format!(
                "<channel id=\"two\"><icon src=\"{}\"/></channel>",
                home.address("/icon.png")
            )),
        );
        // the logos of a host that does not answer
        let dead = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let list = home.keep(format!(
            "#EXTM3U x-tvg-url=\"/guide\"\n\
             #EXTINF:-1 tvg-logo=\"/own.png\",One\nhttp://example.com/1\n\
             #EXTINF:-1 tvg-id=\"two\",Two\nhttp://example.com/2\n#EXTINF:-1,Three\nhttp://example.com/3\n\
             #EXTINF:-1 tvg-logo=\"http://localhost:{0}/4.png\",Four\nhttp://example.com/4\n\
             #EXTINF:-1 tvg-logo=\"http://localhost:{0}/5.png\",Five\nhttp://example.com/5\n\
             #EXTINF:-1 tvg-logo=\"{1}/6.png\",Six\nhttp://example.com/6\n\
             #EXTINF:-1 tvg-logo=\"{1}/7.png\",Seven\nhttp://example.com/7\n",
            dead.port(),
            dripping("half".to_string(), Duration::from_secs(60))
        ));
        let logo = |n: usize| {
            let id = list["channels"][n]["id"].as_str().unwrap().parse().unwrap();
            home.core.artwork_file(id, ArtKind::Channel)
        };
        // a page in place of a logo is not kept as one
        assert_eq!(logo(0).unwrap(), None);
        let own = "<?xml version=\"1.0\"?><svg/>";
        home.serve("/own.png", own);
        for (n, bytes) in [(0, own), (1, "GIF89a icon"), (0, own)] {
            let path = logo(n).unwrap().unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bytes);
            assert!(std::path::Path::new(&path).starts_with(home.core.artwork_cache_dir()));
        }
        assert_eq!(logo(2).unwrap(), None);
        // nor one that stops halfway
        for n in [3, 5] {
            assert!(logo(n).is_err());
            assert_eq!(logo(n + 1).unwrap(), None);
        }
        let logos = home.server.requests();
        let logos: Vec<_> = logos
            .iter()
            .filter(|req| req.url.ends_with(".png"))
            .collect();
        assert_eq!(logos.len(), 3);
        for name in ["authorization", "cookie", "x-plex-token", "referer"] {
            assert!(logos.iter().all(|req| req.header(name).is_none()));
        }
    }

    #[test]
    fn a_playlist_and_a_guide_have_an_end() {
        let home = Home::new();
        let rows: String = (0..20_005)
            .map(|n| format!("#EXTINF:-1,{n}\nhttp://example.com/{n}\n"))
            .collect();
        let list = home.keep(format!("#EXTM3U\n{rows}"));
        assert_eq!(list["channels"].as_array().unwrap().len(), 20_000);

        let filler = format!("#EXTINF:-1 a={}\n", "\"".repeat(1 << 20)).repeat(32);
        let list = home.keep(format!(
            "#EXTM3U\n#EXTINF:-1,One\nhttp://example.com/1\n{filler}#EXTINF:-1,Two\nhttp://example.com/2\n"
        ));
        assert_eq!(names(&list), ["One"]);

        let guides: String = (0..30).map(|n| format!("/{n},")).collect();
        let mut before = home.asked(&mut 0).len();
        home.keep(format!(
            "#EXTM3U x-tvg-url=\"{guides}\"\n#EXTINF:-1,One\nhttp://example.com/1\n"
        ));
        assert_eq!(home.asked(&mut before).len(), 1 + 12);

        // more than is held, and tags then a text without an end where a guide should be
        let hours: Vec<String> = (0..700).map(|n| stamp(home.now + n * 60)).collect();
        let (title, summary) = ("t".repeat(150), "s".repeat(280));
        let (mut inside, mut rows) = (String::new(), String::new());
        for channel in 0..100 {
            rows += &format!(
                "#EXTINF:-1 tvg-id=\"{channel}\",{channel}\nhttp://example.com/{channel}\n"
            );
            for start in &hours {
                inside += &format!(
                    "<programme start=\"{start}\" channel=\"{channel}\"><title>{title}</title>\
                     <desc>{summary}</desc></programme>"
                );
            }
        }
        home.serve("/guide", guide(&inside));
        let tags = format!("<a \"{}", ">".repeat(64 << 10)).repeat(32);
        home.serve("/noise", tags + &"x".repeat(8 << 20));
        let list = home.keep(format!("#EXTM3U x-tvg-url=\"/noise,/guide\"\n{rows}"));
        assert_eq!(list["guide"], "ready");
        assert_eq!(list["channels"][0]["now"]["title"], title);
        assert_eq!(list["channels"][99]["now"], Value::Null);
        let held = home.cache.path().join("live/guide-1.json");
        let held = std::fs::metadata(held).unwrap().len();
        assert!(
            (30 << 20..45 << 20).contains(&held),
            "{held} bytes are kept"
        );
    }
}
