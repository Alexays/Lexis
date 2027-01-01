use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

pub mod jellyfin;
pub mod local;
pub mod module;
pub mod plex;
#[cfg(test)]
pub mod testkit;

use module::SourceModule;

/// The playback brake a scan parks on: a flag with a condvar beside it, so a
/// parked scan sleeps until the brake is released rather than polling it.
#[derive(Default)]
pub struct Pause {
    paused: parking_lot::Mutex<bool>,
    released: parking_lot::Condvar,
    /// Who waits for the brake to come on.
    watching: parking_lot::Mutex<Vec<std::task::Waker>>,
}

impl Pause {
    pub const fn new() -> Pause {
        Pause {
            paused: parking_lot::Mutex::new(false),
            released: parking_lot::Condvar::new(),
            watching: parking_lot::Mutex::new(Vec::new()),
        }
    }

    pub fn set(&self, paused: bool) {
        *self.paused.lock() = paused;
        self.released.notify_all();
        if paused {
            for waker in std::mem::take(&mut *self.watching.lock()) {
                waker.wake();
            }
        }
    }

    /// Returns once the brake is off: at once when it already is.
    pub fn wait(&self) {
        let mut paused = self.paused.lock();
        self.released.wait_while(&mut paused, |paused| *paused);
    }

    /// Ready while the brake is on, and wakes the task once it comes on.
    pub fn poll_paused(&self, cx: &std::task::Context) -> std::task::Poll<()> {
        let paused = self.paused.lock();
        if *paused {
            return std::task::Poll::Ready(());
        }
        // a host thread asks again and again with the one waker it has
        let mut watching = self.watching.lock();
        if !watching.iter().any(|w| w.will_wake(cx.waker())) {
            watching.push(cx.waker().clone());
        }
        std::task::Poll::Pending
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid path: {0}")]
    InvalidPath(String),
    #[error("the credentials were rejected")]
    Unauthorized,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// The source understood the request and refused it for a reason a
    /// retry cannot fix: an item it no longer has, a malformed request.
    #[error("{0}")]
    Refused(String),
}

/// Read and Seek only speak io::Error, and the kind is what a caller can act on.
impl From<SourceError> for std::io::Error {
    fn from(e: SourceError) -> std::io::Error {
        use std::io::{Error, ErrorKind};
        match e {
            SourceError::NotFound(p) => Error::new(ErrorKind::NotFound, p),
            SourceError::InvalidPath(p) => Error::new(ErrorKind::InvalidInput, p),
            SourceError::Unauthorized => {
                Error::new(ErrorKind::PermissionDenied, "the credentials were rejected")
            }
            SourceError::Refused(msg) => Error::other(msg),
            SourceError::Io(e) => e,
        }
    }
}

/// What may come of asking a source again after a failed read. The error holds
/// it, never its `io::ErrorKind`: the system produces those too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outlook {
    /// Out of reach: back whenever the network is, so waited for without limit.
    Away,
    /// Reached, and failing: worth asking again for a while.
    Passing,
    /// Asking again gets the same answer. Any error that says nothing else.
    Definite,
}

#[derive(Debug, thiserror::Error)]
#[error("{why}")]
struct Failure {
    outlook: Outlook,
    why: io::Error,
}

impl Outlook {
    pub fn of(e: &io::Error) -> Outlook {
        e.get_ref()
            .and_then(|e| e.downcast_ref::<Failure>())
            .map_or(Outlook::Definite, |failure| failure.outlook)
    }

    /// That of a request that failed.
    pub(crate) fn asked(e: &ureq::Error) -> Outlook {
        match e {
            ureq::Error::Status(408 | 425 | 429 | 500.., _) => Outlook::Passing,
            ureq::Error::Status(..) => Outlook::Definite,
            ureq::Error::Transport(t) => match t.kind() {
                ureq::ErrorKind::Dns | ureq::ErrorKind::Io => Outlook::Away,
                ureq::ErrorKind::ConnectionFailed if !refused(t) => Outlook::Away,
                _ => Outlook::Definite,
            },
        }
    }

    /// That of a body that stopped coming: a reset, a socket silent past the read timeout or one
    /// cut short.
    pub(crate) fn cut(e: &io::Error) -> Outlook {
        match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Outlook::Away,
            _ => Outlook::Passing,
        }
    }

    /// `why`, with this outlook.
    pub fn error(self, why: io::Error) -> io::Error {
        io::Error::new(why.kind(), Failure { outlook: self, why })
    }
}

/// Whether a connection failed on what the server said in its handshake, its
/// certificate first: rustls gives that alone as `InvalidData`.
fn refused(t: &ureq::Transport) -> bool {
    std::error::Error::source(t)
        .and_then(|e| e.downcast_ref::<io::Error>())
        .is_some_and(|e| e.kind() == io::ErrorKind::InvalidData)
}

/// Where a seek lands in a stream of `len` bytes read at `pos`. Past the end is
/// legal, the next read returns 0. Before the start or off the end of u64 is
/// not: this runs under a C callback, where a panic would be undefined behaviour.
pub(crate) fn sought(to: SeekFrom, pos: u64, len: u64) -> io::Result<u64> {
    match to {
        SeekFrom::Start(n) => Some(n),
        SeekFrom::Current(d) => pos.checked_add_signed(d),
        SeekFrom::End(d) => len.checked_add_signed(d),
    }
    .ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "seek outside the range of the stream",
        )
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Path relative to the source root, "/"-separated, no leading slash.
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Unix seconds.
    pub mtime: i64,
}

pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

/// A sized request for an image, and the plain path it falls back to when the
/// server cannot honour the size. `fallback` always fetches: it is the same
/// path `art_url` returned before a source could shrink its own images.
/// `width` names the size in the cache key, so that changing it here misses
/// the file the old one left behind rather than serving it forever.
pub struct ArtUrl {
    pub url: String,
    pub fallback: String,
    pub width: u32,
}

/// Which of a title's images is wanted. `Thumb` and `Backdrop` are the same
/// picture at two sizes, and they are two sizes because they are drawn at two:
/// a backdrop fills a 3840x2160 hero, a thumb a 400x225pt card in a rail.
/// Serving the hero's file to the card costs twenty times the bytes and a 4K
/// resize on the server for a twentieth of the pixels ever drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtKind {
    Poster,
    Thumb,
    Backdrop,
    /// The title's own lettering. The one kind no catalogue serves: it is
    /// TMDB's whatever described the title, so it never reaches `art_url`.
    Logo,
    /// A performer's photograph. Like the logo it is always TMDB's and never
    /// a catalogue's, and unlike every other kind the number beside it is a
    /// person's rather than a title's - `people.id`, which is why that table
    /// carries a rowid at all.
    Face,
    /// One episode's own frame. The number beside it is a file's, the way a
    /// face's is a person's, because a file row is the only thing in this
    /// index an episode is. It comes from the catalogue that enumerated the
    /// file and never from TMDB: the path is one the source stored, and a
    /// per-episode still from anywhere else would be a request per season of
    /// every show for a picture the server already holds.
    Still,
    /// The logo of a live channel, whose id is the number beside it. Never a catalogue's nor TMDB's:
    /// the viewer's playlist or its guide gives its whole address.
    Channel,
}

impl ArtKind {
    /// Whether this is the wide image. The two wide sizes share a cache name
    /// and a stored path; only the size segment tells them apart.
    pub fn wide(self) -> bool {
        matches!(self, ArtKind::Thumb | ArtKind::Backdrop)
    }
}

/// A source that enumerates its own titles, and serves the poster or
/// backdrop it stored a path to for one of them: the source that knows a
/// title's images is the one that enumerated it. None is the default, and a
/// source without one is walked as a directory tree instead, its titles'
/// images from Tmdb.
pub trait Catalogue: Send + Sync {
    /// Pulls the source's own catalogue into the index. The write connection
    /// arrives behind its mutex: the implementation takes the guard per
    /// transaction, never across its network calls. `paused` is the playback
    /// brake: a pull asked to stand aside parks between pages. `full` asks the
    /// server for everything it holds, whatever its own stamps say a pull
    /// would find - what a viewer pressing Scan gets.
    fn pull(
        &self,
        db: &crate::index::db::Writer,
        paused: &Pause,
        full: bool,
    ) -> Result<crate::index::scan::ScanStats, crate::index::scan::ScanError>;
    fn art_url(&self, art_path: &str, kind: ArtKind) -> ArtUrl;
    /// The width `art_url` asks for, without a title to ask about: what the
    /// cache sweep needs to tell a file this build would still serve from one
    /// an older build left behind.
    fn art_width(&self, kind: ArtKind) -> u32;
    fn agent(&self) -> ureq::Agent;
    fn token(&self) -> &str;
    /// The header `token()` travels in: Plex's, unless the catalogue says otherwise.
    fn token_header(&self) -> &'static str {
        "X-Plex-Token"
    }
    /// The people credited on the item a file's `rating_key` names, each
    /// with the address of a photograph of them, for a title nothing else
    /// has faces for. Empty where the catalogue keeps none.
    fn cast_faces(&self, _rating_key: &str) -> Result<Vec<(String, String)>, SourceError> {
        Ok(Vec::new())
    }
    /// Every rating the title a file's `rating_key` belongs to carries, one per
    /// source and kind. Empty where the catalogue keeps none.
    fn scores(&self, _rating_key: &str) -> Result<Vec<KindScore>, SourceError> {
        Ok(Vec::new())
    }
    /// Where the item a file's `rating_key` names has its intro and its
    /// credits: as the catalogue's own analysis found them, then as its
    /// chapters are named. Empty where it keeps none.
    fn markers(&self, _rating_key: &str) -> Result<Vec<SkipMark>, SourceError> {
        Ok(Vec::new())
    }
    /// What TMDB knows the film, or the show of the episode, a file's
    /// `rating_key` names as. None where the catalogue does not say.
    fn tmdb_id(&self, _rating_key: &str) -> Result<Option<i64>, SourceError> {
        Ok(None)
    }
    /// The path `Source::open` reads a trailer at, from the key the pull stored for it.
    fn trailer(&self, key: &str) -> Result<String, SourceError> {
        Err(SourceError::NotFound(key.to_string()))
    }
}

/// Whose opinion a rating is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum ScoreKind {
    Critic,
    Audience,
}

/// One rating among all of a title's, on the terms of `TitleScore`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, uniffi::Record)]
pub struct KindScore {
    pub value: f32,
    pub source: String,
    pub kind: ScoreKind,
}

/// What a stretch of a file is, for the player to offer passing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SkipKind {
    Intro,
    Recap,
    Credits,
}

/// One stretch of a file, in seconds from its start. Credits nobody timed the
/// end of run to the file's own end.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, uniffi::Record)]
pub struct SkipMark {
    pub kind: SkipKind,
    pub start_secs: f64,
    pub end_secs: f64,
}

/// `marks`, then those of `more` that are of a kind it has none of.
pub(crate) fn completed(mut marks: Vec<SkipMark>, more: Vec<SkipMark>) -> Vec<SkipMark> {
    let known: Vec<SkipKind> = marks.iter().map(|m| m.kind).collect();
    marks.extend(more.into_iter().filter(|m| !known.contains(&m.kind)));
    marks
}

/// The stretches the names of a file's chapters give, each a name and where it
/// runs, in order. A name has to say so and nothing else: a film's scenes have
/// names of their own.
pub(crate) fn chapter_marks(chapters: Vec<(String, f64, f64)>) -> Vec<SkipMark> {
    let middle = chapters.last().map_or(0.0, |last| last.2) / 2.0;
    chapters
        .into_iter()
        .filter_map(|(name, start_secs, end_secs)| {
            let name = crate::metadata::enrich::normalize(&name);
            let words = name
                .split(|c: char| !c.is_alphabetic())
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let kind = match words.as_str() {
                "recap" | "previously" | "previously on" | "precedemment" => SkipKind::Recap,
                "intro" | "op" | "opening" | "opening credits" | "opening theme"
                | "opening titles" | "main title" | "main titles" | "title sequence"
                | "generique de debut" => SkipKind::Intro,
                "outro" | "ed" | "ending" | "ending credits" | "ending theme" | "end credits"
                | "end titles" | "closing credits" | "generique de fin" => SkipKind::Credits,
                "credits" | "titles" | "generique" if start_secs < middle => SkipKind::Intro,
                "credits" | "titles" | "generique" => SkipKind::Credits,
                _ => return None,
            };
            Some(SkipMark {
                kind,
                start_secs,
                end_secs,
            })
        })
        .collect()
}

/// What a timeline report says the player is doing.
///
/// A server keeps two different things from these: the resume point, which
/// any of the three carries, and the session on its own dashboard, which only
/// `Playing` and `Paused` open and only `Stopped` closes. A player that only
/// ever reported `Stopped` writes history correctly and never appears to be
/// watching anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackState {
    Playing,
    Paused,
    /// The last report of a playback. Closes the session rather than leaving
    /// the server to time it out, which is what leaves a stale row on the
    /// dashboard for a quarter of an hour.
    Stopped,
}

/// A server that holds watch state of its own: playback position, scrobbles.
/// None is the default, and a source without one keeps no state past what
/// `list`/`open` already answer.
pub trait WatchSync: Send + Sync {
    fn timeline(
        &self,
        rating_key: &str,
        state: PlaybackState,
        position_secs: f64,
        duration_secs: f64,
    ) -> Result<(), SourceError>;
    fn scrobble(&self, rating_key: &str) -> Result<(), SourceError>;
    fn unscrobble(&self, rating_key: &str) -> Result<(), SourceError>;
}

pub trait Source: Send + Sync {
    fn id(&self) -> &str;
    fn list(&self, dir_path: &str) -> Result<Vec<Entry>, SourceError>;
    fn open(&self, file_path: &str) -> Result<Box<dyn ReadSeek>, SourceError>;
    /// Kept separate from `watch_sync`: a source can enumerate its own
    /// catalogue without holding any watch state, and vice versa.
    fn catalogue(&self) -> Option<&dyn Catalogue> {
        None
    }
    fn watch_sync(&self) -> Option<&dyn WatchSync> {
        None
    }
    /// Puts a live connection to this source in the pool `open` draws from,
    /// so that a press on play pays for no name lookup and no handshake.
    /// Nothing for a source whose files are already on this device.
    fn warm(&self) {}
    /// Existing connection pools are renewed even after a failed first attempt.
    fn needs_renewal(&self) -> bool {
        true
    }
    /// Returns `(root_dir, resolved_file_path)` when this source is backed by
    /// local files on disk; `None` for remote sources.
    fn local_file_location(
        &self,
        _file_path: &str,
    ) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        None
    }
}

/// Every module this build has. Adding a kind means adding one entry here.
/// The order here is the order the viewer sees on the add-source screen: Plex
/// comes first because a family watching through the app links a Plex server,
/// not a local path.
pub fn modules() -> Vec<Arc<dyn SourceModule>> {
    #[allow(unused_mut)]
    let mut m: Vec<Arc<dyn SourceModule>> = vec![
        Arc::new(plex::PlexModule),
        Arc::new(local::LocalModule),
        Arc::new(jellyfin::JellyfinModule),
    ];
    #[cfg(test)]
    m.extend(testkit::fixtures());
    m
}

pub fn module(id: &str) -> Option<Arc<dyn SourceModule>> {
    modules().into_iter().find(|m| m.id() == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_and_plex_resolve_by_id_through_the_registry() {
        assert!(module("local").is_some());
        assert!(module("plex").is_some());
        assert!(module("jellyfin").is_some());
    }

    /// The add-source screen draws its pills in this order, undecided by the
    /// app: Plex is the path the owner's family uses, so it comes first.
    #[test]
    fn plex_is_offered_ahead_of_local_files() {
        let ids: Vec<&str> = modules().iter().map(|m| m.id()).collect();
        assert_eq!(&ids[..2], &["plex", "local"]);
    }
}
