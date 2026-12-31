//! Live television: the viewer's playlist, its guide, and what is kept of them. Channels are not
//! titles: none of this is in the index.

use super::artwork::{artwork_name, sized, tmdb_size, CHANNEL_SIZE};
use super::{load_json, source_error, unix_now, CoreError, LexisCore, LIVE_KEY, MAX_FAVOURITES};
use crate::ffi::LexisStream;
use crate::index::MediaKind;
use crate::live::m3u::{self, Channel, List};
use crate::live::xmltv::{Genre, Guide, Programme};
use crate::metadata::artwork::{artwork_file, ArtworkError, CacheName, TMDB_THUMB_BASE};
use crate::metadata::client::{TmdbClient, API_BASE};
use crate::metadata::enrich::{normalize, pick};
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
const LONGEST: Duration = Duration::from_secs(if cfg!(test) { 12 } else { 5 * 60 });
/// How long a logo or a programme's picture may.
const LOGO: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 5 });
/// How long a host that did not answer for one is left alone.
const SILENCE: Duration = Duration::from_secs(60);
/// How many of them are asked for at once, and how long another waits for its turn: each holds one of
/// the 8 threads that answer the page.
const MOST_ASKED: usize = 4;
const TURN: Duration = Duration::from_secs(1);
/// Hosts that give many logos turn away a program that does not say what it is.
const NAME: &str = concat!(
    "Lexis/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/Alexays/Lexis)"
);
/// How many bytes of all the guides are held: about 90,000 programmes with their words and icons.
const MOST_HELD: usize = 44 << 20;
/// How far ahead a search looks, in seconds, and how much it tells.
const FIND_AHEAD: i64 = 24 * 3600;
const MOST_CHANNELS: usize = 12;
const MOST_PROGRAMMES: usize = 24;
/// How many channels are told of at once, and how many programmes of each.
const MOST_ROWS: usize = 60;
const MOST_SLOTS: usize = 256;
/// How many of TMDB's answers are held.
const MOST_PICTURES: usize = 4096;

/// A film or a series as a guide names it, a film with its year.
type Named = (Genre, String, Option<u16>);

#[derive(Default)]
pub(super) struct LiveTv {
    state: Mutex<Option<State>>,
    /// Something was read, or could not be.
    read: Condvar,
    /// Counts the playlists given or forgotten: one read since the last of them is not kept.
    asked: AtomicUsize,
    logos: OnceLock<ureq::Agent>,
    tmdb: OnceLock<ureq::Agent>,
    hosts: Mutex<Hosts>,
    /// A host was asked, and its place is free.
    answered: Condvar,
    /// TMDB's own number and wide picture of what a guide names, none when it knows of none.
    pictures: Mutex<HashMap<Named, Option<(i64, String)>>>,
}

/// Those asked for pictures.
#[derive(Default)]
struct Hosts {
    /// How many requests are under way.
    asked: usize,
    /// Those that did not answer, and when.
    silent: HashMap<String, Instant>,
}

/// One of the `MOST_ASKED` places, free again once dropped.
struct Place<'a>(&'a LiveTv);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.hosts.lock().asked -= 1;
        self.0.answered.notify_all();
    }
}

impl LiveTv {
    /// A place to ask `host` from: none while it is silent, or when no place is free in time.
    fn place(&self, host: &str) -> Result<Place<'_>, CoreError> {
        let silent =
            |hosts: &Hosts| (hosts.silent.get(host)).is_some_and(|at| at.elapsed() < SILENCE);
        let mut hosts = self.hosts.lock();
        let full = |hosts: &mut Hosts| hosts.asked >= MOST_ASKED && !silent(hosts);
        let late = self.answered.wait_while_for(&mut hosts, full, TURN);
        if late.timed_out() || silent(&hosts) {
            return Err(unavailable("the host is left alone for a while"));
        }
        hosts.asked += 1;
        Ok(Place(self))
    }

    fn silence(&self, host: &str) {
        let silent = &mut self.hosts.lock().silent;
        silent.insert(host.to_string(), Instant::now());
    }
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
    genre: Option<Genre>,
    /// Whether one may be had.
    picture: bool,
}

#[derive(Serialize)]
pub struct LiveProgramme {
    #[serde(flatten)]
    slot: LiveSlot,
    summary: Option<String>,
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

#[derive(Default, Serialize)]
pub struct LiveFound {
    channels: Vec<LiveChannel>,
    programmes: Vec<LiveHit>,
}

#[derive(Serialize)]
struct LiveHit {
    channel: LiveChannel,
    programme: LiveSlot,
}

/// A programme as it is told, `tmdb` when that can be asked for its picture.
fn slot(programme: &Programme, tmdb: bool) -> LiveSlot {
    let known = tmdb && programme.genre.and_then(Genre::kind).is_some();
    LiveSlot {
        title: programme.title.clone(),
        start: programme.start,
        stop: programme.stop,
        genre: programme.genre,
        picture: known || programme.icon.is_some(),
    }
}

fn guide_file(nth: usize) -> String {
    format!("guide-{nth}.json")
}

fn no_playlist() -> CoreError {
    CoreError::NotFound {
        msg: "no playlist is kept".to_string(),
    }
}

/// A failure that may be over the next time.
fn unavailable(msg: impl Into<String>) -> CoreError {
    CoreError::SourceUnavailable {
        source_id: "live".to_string(),
        msg: msg.into(),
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

    /// The channels by their numbers, those of one number as the list has them.
    fn ordered(&self) -> Vec<&Channel> {
        let list = self.list.iter();
        let mut channels: Vec<_> = list.flat_map(|list| &list.channels).collect();
        channels.sort_by_key(|channel| channel.number);
        channels
    }

    fn shown(&self, channel: &Channel, now: i64, tmdb: bool) -> LiveChannel {
        let mut coming = self.coming(channel.id, now);
        let (on, next) = match coming.next() {
            Some(first) if first.start <= now => (Some(first), coming.next()),
            first => (None, first),
        };
        LiveChannel {
            id: channel.id.to_string(),
            number: channel.number,
            name: channel.name.clone(),
            group: channel.group.clone(),
            favourite: self.kept.favourites.contains(&channel.id),
            logo: self.logo(channel).is_some(),
            now: on.map(|on| slot(on, tmdb)),
            next: next.map(|next| slot(next, tmdb)),
        }
    }

    fn logo<'a>(&'a self, channel: &'a Channel) -> Option<&'a String> {
        let icon = || self.guides.iter().find_map(|guide| guide.icon(channel.id));
        channel.logo.as_ref().or_else(icon)
    }

    /// The programmes of a channel that are not over at `from`: those of the first guide that has some
    /// left at this time, then of the next from where that one ends.
    fn coming(&self, id: i64, from: i64) -> impl Iterator<Item = &Programme> {
        let (now, mut until) = (unix_now(), 0);
        self.guides.iter().flat_map(move |guide| {
            let Some(last) = guide.coming(id, now).last() else {
                return &[][..];
            };
            let coming = guide.coming(id, from);
            let after = coming.partition_point(|programme| programme.start < until);
            until = until.max(last.stop);
            &coming[after..]
        })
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

    /// The channels by their numbers, from what is held, and has what is due read again
    /// meanwhile. Only a playlist never read is waited for, and the next guide to come when `wait`.
    pub fn live_channels(&self, mut wait: bool) -> Result<LiveList, CoreError> {
        let until = Instant::now() + WAIT;
        let tmdb = self.tmdb_key().is_some();
        let mut held = self.live_state();
        self.refresh_live(held.as_mut().ok_or_else(no_playlist)?);
        while (held.as_ref()).is_some_and(|s| s.is_reading() && (wait || s.list.is_none())) {
            if self.live.read.wait_until(&mut held, until).timed_out() {
                break;
            }
            wait = false;
        }
        let state = held.as_ref().ok_or_else(no_playlist)?;
        if state.list.is_none() {
            let why = state.list_failed.as_ref().map(|(_, why)| why.clone());
            let why = why.unwrap_or_else(|| "the playlist takes long to come".to_string());
            return Err(unavailable(why));
        }
        let now = unix_now();
        let channels = state.ordered().into_iter();
        let channels: Vec<_> = channels
            .map(|channel| state.shown(channel, now, tmdb))
            .collect();
        let changes = channels.iter().flat_map(|LiveChannel { now, next, .. }| {
            [
                now.as_ref().map(|on| on.stop),
                next.as_ref().map(|next| next.start),
            ]
        });
        let until = changes.flatten().min();
        let last = state.kept.last.filter(|&last| state.channel(last).is_ok());
        Ok(LiveList {
            channels,
            last: last.map(|last| last.to_string()),
            until,
            guide: state.guide_state(now),
        })
    }

    /// The programmes of a channel, from the one on now.
    pub fn live_programmes(&self, id: i64) -> Result<Vec<LiveProgramme>, CoreError> {
        let tmdb = self.tmdb_key().is_some();
        let state = self.live_state();
        let state = state.as_ref().ok_or_else(no_playlist)?;
        state.channel(id)?;
        let coming = state.coming(id, unix_now());
        let told = coming.map(|programme| LiveProgramme {
            slot: slot(programme, tmdb),
            summary: programme.summary.clone(),
        });
        Ok(told.collect())
    }

    /// The programmes of the first `MOST_ROWS` of `ids` that run between two times, from what is held.
    pub fn live_guide(
        &self,
        ids: impl Iterator<Item = i64>,
        from: i64,
        to: i64,
    ) -> Result<HashMap<String, Vec<LiveSlot>>, CoreError> {
        let tmdb = self.tmdb_key().is_some();
        let state = self.live_state();
        let state = state.as_ref().ok_or_else(no_playlist)?;
        let rows = ids.take(MOST_ROWS).map(|id| {
            let coming = state.coming(id, from).take(MOST_SLOTS);
            let within = coming.take_while(|programme| programme.start < to);
            let slots = within.map(|programme| slot(programme, tmdb));
            (id.to_string(), slots.collect())
        });
        Ok(rows.collect())
    }

    /// The channels and the programmes whose names have each of the words of `query`, or one it
    /// begins, from what is held: what is on now, then by start.
    pub fn find_live(&self, query: &str) -> LiveFound {
        let query = normalize(query);
        let words: Vec<_> = query.split_whitespace().collect();
        let tmdb = self.tmdb_key().is_some();
        let state = self.live_state();
        let Some(state) = state.as_ref().filter(|_| !words.is_empty()) else {
            return LiveFound::default();
        };
        let has = |name: &str| {
            let name = normalize(name);
            (words.iter()).all(|word| name.split(' ').any(|own| own.starts_with(word)))
        };
        let now = unix_now();
        let ordered = state.ordered();
        let mut found = Vec::new();
        for &channel in &ordered {
            let coming = state.coming(channel.id, now);
            let soon = coming.take_while(|programme| programme.start < now + FIND_AHEAD);
            let named = soon.filter(|programme| has(&programme.title));
            found.extend(named.map(|programme| (channel, programme)));
        }
        found.sort_by_key(|(_, programme)| programme.start.max(now));
        let channels = ordered.into_iter().filter(|channel| has(&channel.name));
        LiveFound {
            channels: channels
                .take(MOST_CHANNELS)
                .map(|channel| state.shown(channel, now, tmdb))
                .collect(),
            programmes: (found.into_iter().take(MOST_PROGRAMMES))
                .map(|(channel, programme)| LiveHit {
                    channel: state.shown(channel, now, tmdb),
                    programme: slot(programme, tmdb),
                })
                .collect(),
        }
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
    pub fn live_watched(&self, id: i64) -> Result<(), CoreError> {
        let mut state = self.live_state();
        let state = state.as_mut().ok_or_else(no_playlist)?;
        state.channel(id)?;
        if state.kept.last.replace(id) != Some(id) {
            self.keep_live(&state.kept);
        }
        Ok(())
    }

    pub(super) fn channel_artwork(&self, id: i64) -> Result<Option<String>, CoreError> {
        let logo = match &*self.live_state() {
            Some(state) => state.logo(state.channel(id)?).cloned(),
            None => None,
        };
        logo.map_or(Ok(None), |logo| {
            self.live_image(&artwork_name(id, ArtKind::Channel), CHANNEL_SIZE, &logo)
        })
    }

    /// The picture of the programme of a channel that begins at `start`: the guide's, else TMDB's of a
    /// film or a series. None when there is none, a failure when there may be one later.
    pub fn programme_artwork(&self, channel: i64, start: i64) -> Result<Option<String>, CoreError> {
        let programme = (self.live_state().as_ref())
            .and_then(|state| state.coming(channel, start).next().cloned())
            .filter(|programme| programme.start == start);
        let Some(programme) = programme else {
            return Ok(None);
        };
        let mut found = programme.icon.map_or(Ok(None), |icon| {
            self.live_image(&format!("{channel}-programme"), CHANNEL_SIZE, &icon)
        });
        if let (Ok(None) | Err(_), Some(genre)) = (&found, programme.genre) {
            // an episode is dated by its own year
            let year = programme.year.filter(|_| genre == Genre::Film);
            match self.tmdb_picture((genre, programme.title, year)) {
                Ok(Some((id, path))) => {
                    let address = format!("{TMDB_THUMB_BASE}{path}");
                    let size = tmdb_size(TMDB_THUMB_BASE);
                    found = self.live_image(&format!("{id}-programme"), size, &address);
                }
                Ok(None) => {}
                Err(e) => found = Err(e),
            }
        }
        let found = found?;
        self.artwork_served(found.as_deref());
        Ok(found)
    }

    /// TMDB's number and wide picture of a film or a series it is sure of, asked once.
    fn tmdb_picture(&self, named: Named) -> Result<Option<(i64, String)>, CoreError> {
        let (genre, title, year) = &named;
        let (Some(kind), Some(key)) = (genre.kind(), self.tmdb_key()) else {
            return Ok(None);
        };
        if let Some(known) = self.live.pictures.lock().get(&named) {
            return Ok(known.clone());
        }
        let _place = self.live.place(API_BASE)?;
        let agent = self.live.tmdb.get_or_init(|| {
            // the key must not follow a redirect
            ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(3))
                .timeout(LOGO)
                .redirects(0)
                .build()
        });
        let client = TmdbClient::with_agent(agent.clone(), &self.tmdb_base.lock(), &key);
        let results = match kind {
            MediaKind::Movie => client.search_movies(title, None),
            MediaKind::Show => client.search_shows(title),
        };
        let results = results.map_err(|e| {
            self.live.silence(API_BASE);
            unavailable(e.to_string())
        })?;
        let picture = pick(title, *year, kind, &results)
            .and_then(|found| Some((found.id, found.backdrop_path.clone()?)));
        let mut pictures = self.live.pictures.lock();
        if pictures.len() >= MOST_PICTURES {
            pictures.clear();
        }
        pictures.insert(named, picture.clone());
        Ok(picture)
    }

    /// The picture at an address, fetched when it is not on the disk. A host that does not answer is
    /// left alone for a while: a whole list may name it.
    fn live_image(
        &self,
        name: &str,
        size: &str,
        address: &str,
    ) -> Result<Option<String>, CoreError> {
        let size = sized(size, address);
        let (path, host) = (
            self.artwork_cache_dir().join(format!("{name}-{size}.png")),
            host(address),
        );
        if is_image(&path) {
            return Ok(Some(path.to_string_lossy().into_owned()));
        }
        // a host in trouble may have answered with a page
        let _ = std::fs::remove_file(&path);
        let _place = self.live.place(&host)?;
        let agent = self.live.logos.get_or_init(|| {
            ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(3))
                .timeout(LOGO)
                .user_agent(NAME)
                .build()
        });
        let file = CacheName {
            name,
            size: &size,
            ext: "png",
        };
        let begun = Instant::now();
        match artwork_file(agent, &self.cache_dir, file, address, None, None) {
            Ok(path) => {
                self.artwork_brought(&path);
                Ok(is_image(&path).then(|| path.to_string_lossy().into_owned()))
            }
            // too many requests is no word on the picture
            Err(ArtworkError::Status(400..=428 | 430..=499)) => Ok(None),
            Err(e) => {
                // one that answers may still stop halfway
                if matches!(e, ArtworkError::Transport(_)) || begun.elapsed() >= LOGO {
                    self.live.silence(&host);
                }
                Err(unavailable(e.to_string()))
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
                [2, "Two", "Films", false],
                [3, "Three \"3\" again, live", null, false],
                [4, "4", null, false],
                [5, "T\u{e9}l\u{e9}", "G\u{e9}n\u{e9}ral", false],
                [12, "Channel \"One\", the first", "News, talk", true],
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
            json!({ "title": "Now", "start": at(-1.0), "stop": at(1.0), "genre": null, "picture": false })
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
    fn favourites_are_marked_and_stay_until_the_playlist_is_forgotten() {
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
        home.core.live_watched(ids[2]).unwrap();
        let writes = || home.store.writes.load(std::sync::atomic::Ordering::Relaxed);
        let before = writes();
        home.core.set_live_favourite(ids[1], true).unwrap();
        home.core.live_watched(ids[2]).unwrap();
        assert_eq!(writes(), before);
        assert!(home.core.set_live_favourite(7, true).is_err());
        assert!(home.core.live_watched(7).is_err());
        home.relaunch();
        let list = home.list(false);
        assert_eq!(names(&list), ["1", "2", "3", "4"]);
        let marked =
            |list: &Value| [0, 1, 2, 3].map(|n| list["channels"][n]["favourite"] == json!(true));
        assert_eq!(marked(&list), [false, true, false, true]);
        assert_eq!(list["last"], json!(ids[2].to_string()));
        home.core.set_live_favourite(ids[1], false).unwrap();
        assert_eq!(marked(&home.list(false)), [false, false, false, true]);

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

    /// A programme on for an hour around now, with more told of it.
    fn on_now(home: &Home, channel: &str, title: &str, more: &str) -> String {
        let programme = home.programme(channel, -0.5, Some(0.5), title);
        programme.replace("</programme>", &format!("{more}</programme>"))
    }

    fn id_of(channel: &Value) -> i64 {
        channel["id"].as_str().unwrap().parse().unwrap()
    }

    #[test]
    fn channels_come_by_their_numbers_then_as_the_playlist_has_them() {
        let home = Home::new();
        let row = |number: u32, name: &str| {
            format!("#EXTINF:-1 tvg-chno=\"{number}\",{name}\nhttp://example.com/{name}\n")
        };
        let rows = [row(20, "D"), row(3, "B"), row(3, "C"), row(1, "A")].concat();
        let list = home.keep(format!("#EXTM3U\n{rows}"));
        assert_eq!(names(&list), ["A", "B", "C", "D"]);
    }

    #[test]
    fn a_programme_has_the_genre_its_guide_tells_and_says_whether_it_has_a_picture() {
        let home = Home::new();
        let of = |categories: &[&str]| {
            let category = |name| format!("<category lang=\"fr\">{name}</category>");
            categories.iter().map(category).collect::<String>()
        };
        let long = format!("<icon src=\"http://example.com/{}\"/>", "a".repeat(2048));
        let icon = "<icon src=\"http://example.com/p.jpg?password=sesame\"/>";
        let rated = "<rating><value>12</value><icon src=\"http://example.com/12.png\"/></rating>";
        let told = [
            (
                of(&["Divertissement", "T\u{e9}l\u{e9}film dramatique"]),
                json!("film"),
            ),
            (of(&["MOVIE", "Kids"]), json!("film")),
            (of(&["S\u{c9}RIE polici\u{e8}re"]), json!("series")),
            (of(&["Sports event"]), json!("sport")),
            (of(&["Dessin anim\u{e9}"]), json!("kids")),
            (of(&["Actualit\u{e9}s"]), json!("news")),
            (of(&["Filmed talk", ""]) + rated, Value::Null),
            (icon.to_string() + rated, Value::Null),
            (long, Value::Null),
            ("<icon src=\"file:///p.jpg\"/>".to_string(), Value::Null),
        ];
        let programmes = told.iter().enumerate();
        let programmes: String = programmes
            .map(|(n, (more, _))| on_now(&home, &n.to_string(), "Now", more))
            .collect();
        home.serve("/guide", guide(&programmes));
        let rows: String = (0..told.len())
            .map(|n| format!("#EXTINF:-1 tvg-id=\"{n}\",{n}\nhttp://example.com/{n}\n"))
            .collect();
        let list = home.keep(format!("#EXTM3U x-tvg-url=\"/guide\"\n{rows}"));
        let on = |list: &Value, key: &str| -> Vec<Value> {
            (0..told.len())
                .map(|n| list["channels"][n]["now"][key].clone())
                .collect()
        };
        let genres: Vec<_> = told.iter().map(|(_, genre)| genre.clone()).collect();
        assert_eq!(on(&list, "genre"), genres);
        let pictures =
            |of: &[usize]| -> Vec<_> { (0..told.len()).map(|n| json!(of.contains(&n))).collect() };
        assert_eq!(on(&list, "picture"), pictures(&[7]));
        home.core.set_tmdb_key("key".into()).unwrap();
        let list = home.list(false);
        assert_eq!(on(&list, "picture"), pictures(&[0, 1, 2, 7]));
        let all = [list.clone(), home.programmes(&list["channels"][7])];
        assert!(!json!(all).to_string().contains("sesame"));
        assert_eq!(all[1][0]["picture"], json!(true));
    }

    #[test]
    fn a_guide_kept_without_genres_is_read_again() {
        let (mut home, mut before) = followed(30.0);
        let path = home.cache.path().join("live/guide-0.json");
        let mut held: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let programme = held["lists"][0][0].as_object_mut().unwrap();
        assert!(programme.remove("genre").is_some());
        std::fs::write(path, held.to_string()).unwrap();
        home.relaunch();
        assert_eq!(home.list(true)["channels"][0]["now"]["title"], "Now");
        assert_eq!(home.asked(&mut before), ["/guide"]);
    }

    /// Two channels of one guide, and what it has on them.
    fn guided(home: &Home) -> Value {
        let p = |channel, from, to, title| home.programme(channel, from, Some(to), title);
        home.serve(
            "/guide",
            guide(
                &[
                    p("one", -1.0, 1.0, "L'\u{c9}t\u{e9} des loups"),
                    p("one", 1.0, 2.0, "News"),
                    p("one", 2.0, 3.0, "Loup y es-tu"),
                    p("one", 25.0, 26.0, "Loups encore"),
                    p("two", -2.0, 1.5, "Les loups"),
                    p("two", 1.5, 2.5, "Aloupe"),
                ]
                .concat(),
            ),
        );
        home.keep(
            "#EXTM3U x-tvg-url=\"/guide\"\n\
             #EXTINF:-1 tvg-id=\"one\",Cha\u{ee}ne Une\nhttp://example.com/1\n\
             #EXTINF:-1 tvg-id=\"two\",Loup TV\nhttp://example.com/2\n",
        )
    }

    #[test]
    fn the_guide_tells_what_runs_between_two_times() {
        let home = Home::new();
        let none = [1].into_iter();
        assert!(matches!(
            home.core.live_guide(none, 0, 1),
            Err(CoreError::NotFound { .. })
        ));
        let list = guided(&home);
        let ids = [0, 1].map(|n| id_of(&list["channels"][n]));
        let told = |ids: Vec<i64>, from: f64, to: f64| {
            let at = |hours: f64| home.now + (hours * HOUR as f64) as i64;
            let guide = home.core.live_guide(ids.into_iter(), at(from), at(to));
            serde_json::to_value(guide.unwrap()).unwrap()
        };
        let titles = |told: &Value, id: i64| -> Vec<String> {
            let row = told[id.to_string()].as_array().unwrap().iter();
            row.map(|p| p["title"].as_str().unwrap().to_string())
                .collect()
        };
        // one that ends as the window begins, or begins as it ends, is not in it
        let within = told(ids.to_vec(), 1.0, 2.0);
        assert_eq!(titles(&within, ids[0]), ["News"]);
        assert_eq!(titles(&within, ids[1]), ["Les loups", "Aloupe"]);
        assert_eq!(
            told(vec![ids[0]], 5.0, 6.0),
            json!({ ids[0].to_string(): [] })
        );
        let many = told((0..60).chain(ids).collect(), 0.0, 1.0);
        assert_eq!(many.as_object().unwrap().len(), 60);

        // a guide of programmes of a second each
        let second = |n: i64| {
            let from = 1.0 + (n as f64 + 0.5) / HOUR as f64;
            home.programme("one", from, None, "Brief")
        };
        home.serve("/guide", guide(&(0..300).map(second).collect::<String>()));
        let list = home.keep(
            "#EXTM3U x-tvg-url=\"/guide\"\n#EXTINF:-1 tvg-id=\"one\",One\nhttp://example.com/1\n",
        );
        let id = id_of(&list["channels"][0]);
        assert_eq!(titles(&told(vec![id], 0.0, 3.0), id).len(), MOST_SLOTS);
    }

    #[test]
    fn a_channel_two_guides_have_goes_on_in_the_second_where_the_first_ends() {
        let mut home = Home::new();
        let p = |from, to, title| home.programme("one", from, Some(to), title);
        let second = [p(-2.0, 2.0, "B"), p(2.0, 3.0, "B later")].concat();
        let first = p(-1.0, 1.0, "A");
        home.serve("/b", guide(&second));
        let list = home.keep(
            "#EXTM3U x-tvg-url=\"/a,/b\"\n#EXTINF:-1 tvg-id=\"one\",One\nhttp://example.com/1\n",
        );
        let id = id_of(&list["channels"][0]);
        home.serve("/a", guide(&first));
        home.core.live.state.lock().as_mut().unwrap().guides[0].failed_at = Some(home.now - PAUSE);
        home.list(true);
        // the hours a page draws begin before this time
        let told = |home: &Home| {
            let (from, to) = (home.now - HOUR / 2, home.now + 6 * HOUR);
            let guide = home.core.live_guide([id].into_iter(), from, to).unwrap();
            let shown = home.list(false)["channels"][0].clone();
            let row = guide[&id.to_string()].iter().map(|p| p.title.clone());
            (
                row.collect::<Vec<_>>(),
                [
                    shown["now"]["title"].clone(),
                    shown["next"]["title"].clone(),
                ],
            )
        };
        let of = |titles: [&str; 2]| {
            (
                titles.map(str::to_string).to_vec(),
                titles.map(|t| json!(t)),
            )
        };
        assert_eq!(told(&home), of(["A", "B later"]));

        // the first has nothing left
        let path = home.cache.path().join("live/guide-0.json");
        let mut held: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        held["lists"][0][0]["stop"] = json!(home.now - 60);
        std::fs::write(path, held.to_string()).unwrap();
        home.relaunch();
        assert_eq!(told(&home), of(["B", "B later"]));
    }

    #[test]
    fn a_search_finds_channels_and_programmes_by_the_words_they_begin() {
        let home = Home::new();
        let found = |query: &str| serde_json::to_value(home.core.find_live(query)).unwrap();
        let nothing = json!({ "channels": [], "programmes": [] });
        assert_eq!(found("loup"), nothing);
        guided(&home);
        let titles = |found: &Value| -> Vec<String> {
            let hits = found["programmes"].as_array().unwrap().iter();
            hits.map(|hit| {
                format!(
                    "{}: {}",
                    hit["channel"]["number"], hit["programme"]["title"]
                )
                .replace('"', "")
            })
            .collect()
        };
        let wolves = found("LOUP");
        assert_eq!(names(&wolves), ["Loup TV"]);
        assert_eq!(
            titles(&wolves),
            [
                "1: L'\u{c9}t\u{e9} des loups",
                "2: Les loups",
                "1: Loup y es-tu"
            ]
        );
        assert_eq!(wolves["programmes"][1]["channel"], wolves["channels"][0]);
        assert_eq!(titles(&found("lou ete")), ["1: L'\u{c9}t\u{e9} des loups"]);
        assert_eq!(names(&found("chaine u")), ["Cha\u{ee}ne Une"]);
        for query in ["", " - ", "loup absent"] {
            assert_eq!(found(query), nothing);
        }
    }

    #[test]
    fn a_programme_s_picture_is_the_guide_s_else_that_of_a_title_tmdb_is_sure_of() {
        let home = Home::new();
        let film = "<category>Film</category>";
        let (icon, page) = (home.address("/icon.jpg"), home.address("/page.jpg"));
        home.serve("/icon.jpg", "GIF89a picture");
        home.serve("/page.jpg", "<html>busy</html>");
        let told = [
            ("Pictured", format!("{film}<icon src=\"{icon}\"/>")),
            (
                "Alpha",
                format!("{film}<date>2021</date><icon src=\"{page}\"/>"),
            ),
            // two of a name and no year, none of its year, nearly its name, no picture
            ("Alpha", film.to_string()),
            ("Alpha", format!("{film}<date>1950</date>")),
            ("Alph", film.to_string()),
            ("Bare", film.to_string()),
            (
                "Beta",
                "<category>S\u{e9}rie</category><date>2024</date>".to_string(),
            ),
            (
                "Alpha",
                "<category>Magazine</category><date>2021</date>".to_string(),
            ),
            (
                "News",
                format!("<icon src=\"{}\"/>", home.address("/gone.jpg")),
            ),
        ];
        let programmes = told.iter().enumerate();
        let programmes: String = programmes
            .map(|(n, (title, more))| on_now(&home, &n.to_string(), title, more))
            .collect();
        home.serve("/guide", guide(&programmes));
        let rows: String = (0..told.len())
            .map(|n| format!("#EXTINF:-1 tvg-id=\"{n}\",{n}\nhttp://example.com/{n}\n"))
            .collect();
        let list = home.keep(format!("#EXTM3U x-tvg-url=\"/guide\"\n{rows}"));
        let picture = |n: usize| {
            let channel = &list["channels"][n];
            let start = channel["now"]["start"].as_i64().unwrap();
            let path = home
                .core
                .programme_artwork(id_of(channel), start)
                .unwrap()?;
            Some(std::fs::read_to_string(path).unwrap())
        };
        // an old picture goes as a new one comes
        let art = home.core.artwork_cache_dir();
        std::fs::create_dir_all(&art).unwrap();
        let old = art.join("7-programme-own_1a2b3c4d.png");
        let days = Duration::from_secs(5 * 24 * 3600);
        (std::fs::File::create(&old).unwrap())
            .set_modified(std::time::SystemTime::now() - days)
            .unwrap();
        assert_eq!(picture(0).as_deref(), Some("GIF89a picture"));
        let ended = Instant::now() + Duration::from_secs(20);
        while old.exists() {
            assert!(Instant::now() < ended, "the cache was not swept");
            std::thread::sleep(Duration::from_millis(5));
        }
        // no key: nobody is asked
        assert_eq!(picture(1), None);

        let tmdb = FakeServer::start(|req| {
            let (path, query) = req.url.split_once('?').unwrap();
            Reply::json(match path {
                "/search/tv" => {
                    r#"{"results":[{"id":3,"name":"Beta","first_air_date":"2015-01-01","backdrop_path":"/b.jpg"}]}"#
                }
                _ if query.contains("Bare") => r#"{"results":[{"id":4,"title":"Bare"}]}"#,
                _ => {
                    r#"{"results":[
                        {"id":1,"title":"Alpha","release_date":"1984-12-14","backdrop_path":"/old.jpg"},
                        {"id":2,"title":"\u00c1lpha","release_date":"2021-09-15","backdrop_path":"/a.jpg"}]}"#
                }
            })
        });
        tmdb.base_url.clone_into(&mut home.core.tmdb_base.lock());
        home.core.set_tmdb_key("key".into()).unwrap();
        // what TMDB's own server of pictures would have given
        for (id, path) in [(2, "/a.jpg"), (3, "/b.jpg")] {
            let size = sized("w780", &format!("https://image.tmdb.org/t/p/w780{path}"));
            let name = format!("{id}-programme-{size}.png");
            std::fs::write(art.join(name), format!("GIF89a {id}")).unwrap();
        }
        for _ in 0..2 {
            let pictures = [1, 2, 3, 4, 5, 6, 7, 8].map(picture);
            let pictures = pictures.each_ref().map(|picture| picture.as_deref());
            assert_eq!(
                pictures,
                [
                    Some("GIF89a 2"),
                    None,
                    None,
                    None,
                    None,
                    Some("GIF89a 3"),
                    None,
                    None
                ]
            );
        }
        // each title once
        assert_eq!(tmdb.requests().len(), 6);
        let channel = &list["channels"][0];
        let start = channel["now"]["start"].as_i64().unwrap();
        for (channel, start) in [(id_of(channel), start + 1), (7, start)] {
            assert_eq!(home.core.programme_artwork(channel, start).unwrap(), None);
        }
    }

    #[test]
    fn tmdb_is_left_alone_for_a_while_once_it_does_not_answer() {
        let home = Home::new();
        let told = ["Alpha", "Beta"].iter().enumerate();
        let film = "<category>Film</category>";
        let told: String = told
            .map(|(n, title)| on_now(&home, &n.to_string(), title, film))
            .collect();
        home.serve("/guide", guide(&told));
        let list = home.keep(
            "#EXTM3U x-tvg-url=\"/guide\"\n#EXTINF:-1 tvg-id=\"0\",0\nhttp://example.com/0\n\
             #EXTINF:-1 tvg-id=\"1\",1\nhttp://example.com/1\n",
        );
        home.core.set_tmdb_key("key".into()).unwrap();
        let slow = dripping("{".to_string(), Duration::from_millis(100));
        slow.clone_into(&mut home.core.tmdb_base.lock());
        let begun = Instant::now();
        for n in [0, 1, 0] {
            let channel = &list["channels"][n];
            let start = channel["now"]["start"].as_i64().unwrap();
            // no word on the picture, which is asked for again later
            let found = home.core.programme_artwork(id_of(channel), start);
            assert!(matches!(found, Err(CoreError::SourceUnavailable { .. })));
        }
        assert!(begun.elapsed() < 2 * LOGO, "{:?}", begun.elapsed());
    }

    #[test]
    fn pictures_leave_threads_to_the_page_however_slow_their_host() {
        let home = Home::new();
        let slow = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        slow.set_nonblocking(true).unwrap();
        let logo = |host: String, n: usize| {
            home.serve(&format!("/{n}.png"), "GIF89a logo");
            format!("#EXTINF:-1 tvg-logo=\"{host}/{n}.png\",{n}\nhttp://example.com/{n}\n")
        };
        let slow_host = || format!("http://{}", slow.local_addr().unwrap());
        let rows = (0..8).map(|n| logo(slow_host(), n));
        let rows: String = rows
            .chain((8..24).map(|n| logo(home.address(""), n)))
            .collect();
        let list = home.keep(format!("#EXTM3U\n{rows}"));
        let at_once = |of: std::ops::Range<usize>| -> Vec<(bool, Duration)> {
            std::thread::scope(|scope| {
                let asks = of.map(|n| {
                    let id = id_of(&list["channels"][n]);
                    let core = &home.core;
                    scope.spawn(move || {
                        let begun = Instant::now();
                        let found = core.artwork_file(id, ArtKind::Channel);
                        (matches!(found, Ok(Some(_))), begun.elapsed())
                    })
                });
                let asks: Vec<_> = asks.collect();
                asks.into_iter().map(|ask| ask.join().unwrap()).collect()
            })
        };
        assert!(at_once(8..24).iter().all(|(found, _)| *found));
        let asks = at_once(0..8);
        assert!(asks.iter().all(|(found, _)| !found));
        assert_eq!(
            std::iter::from_fn(|| slow.accept().ok()).count(),
            MOST_ASKED
        );
        let soon = asks.iter().filter(|(_, took)| *took < LOGO);
        assert_eq!(soon.count(), 8 - MOST_ASKED);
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
            assert!(logo(n + 1).is_err());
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
        let (title, summary, icon) = ("t".repeat(25), "s".repeat(280), "i".repeat(80));
        let (mut inside, mut rows) = (String::new(), String::new());
        for channel in 0..140 {
            rows += &format!(
                "#EXTINF:-1 tvg-id=\"{channel}\",{channel}\nhttp://example.com/{channel}\n"
            );
            for start in &hours {
                inside += &format!(
                    "<programme start=\"{start}\" channel=\"{channel}\"><title>{title}</title>\
                     <desc>{summary}</desc><icon src=\"http://example.com/{icon}\"/></programme>"
                );
            }
        }
        home.serve("/guide", guide(&inside));
        let tags = format!("<a \"{}", ">".repeat(64 << 10)).repeat(32);
        home.serve("/noise", tags + &"x".repeat(8 << 20));
        let list = home.keep(format!("#EXTM3U x-tvg-url=\"/noise,/guide\"\n{rows}"));
        assert_eq!(list["guide"], "ready");
        assert_eq!(list["channels"][0]["now"]["title"], title);
        assert_eq!(list["channels"][120]["now"]["title"], title);
        assert_eq!(list["channels"][139]["now"], Value::Null);
        let held = home.cache.path().join("live/guide-1.json");
        let held = std::fs::metadata(held).unwrap().len();
        assert!(
            (40 << 20..55 << 20).contains(&held),
            "{held} bytes are kept"
        );
    }
}
