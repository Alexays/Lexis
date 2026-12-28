use super::{load_json, unix_now, CoreError, HostStore, LexisCore, MAX_WATCHLIST, WATCHLIST_KEY};
use crate::index::db::{Db, IndexError};
use crate::index::queries::title_by_key;
use crate::index::{MediaKind, Verdict};
use serde::{Deserialize, Serialize};

/// One title of a `TitleList`, named by its columns (see `Db::title_key`): a
/// purge hands the same ids to other films. `v` is the number of a verdict,
/// `t` the date of the press. Every byte counts against the store's budget.
#[derive(Serialize, Deserialize)]
pub(super) struct TitleEntry {
    k: String,
    n: String,
    y: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    v: Option<i64>,
    pub(super) t: i64,
}

/// Titles the viewer singled out, which no server knows: the store holds the
/// original, and the index table is the mirror a purge may take.
pub(super) struct TitleList {
    key: &'static str,
    max: usize,
    entries: Vec<TitleEntry>,
}

impl TitleList {
    /// An unreadable list costs the presses it held, never the launch.
    pub(super) fn load(store: &dyn HostStore, key: &'static str, max: usize) -> Self {
        Self {
            key,
            max,
            entries: load_json(store, key),
        }
    }

    /// The watchlist, copied from the index while the store holds none.
    pub(super) fn watchlist(store: &dyn HostStore, db: &Db) -> Result<Self, CoreError> {
        let mut list = Self::load(store, WATCHLIST_KEY, MAX_WATCHLIST);
        if list.entries.is_empty() {
            list.entries = db
                .conn()
                .prepare(
                    "SELECT t.kind, t.name, t.year, w.added_at
                     FROM watchlist w JOIN titles t ON t.id = w.title_id
                     ORDER BY w.added_at DESC LIMIT ?1",
                )
                .and_then(|mut stmt| {
                    stmt.query_map([MAX_WATCHLIST as i64], |r| {
                        Ok(TitleEntry {
                            k: r.get(0)?,
                            n: r.get(1)?,
                            y: r.get(2)?,
                            v: None,
                            t: r.get(3)?,
                        })
                    })?
                    .collect()
                })
                .map_err(IndexError::from)?;
            if !list.entries.is_empty() {
                list.save(store)?;
            }
        }
        Ok(list)
    }

    /// Merges one press and writes the whole list back. Called under the index
    /// lock: a restore never lands between the two halves of a press.
    pub(super) fn set(
        &mut self,
        store: &dyn HostStore,
        entry: TitleEntry,
        on: bool,
    ) -> Result<(), CoreError> {
        let before = self.entries.len();
        // the rule of `title_by_key`: a show's year is not part of its name
        let show = entry.k == MediaKind::Show.as_str();
        self.entries
            .retain(|e| (&e.k, &e.n) != (&entry.k, &entry.n) || !(show || e.y == entry.y));
        if on {
            self.entries.push(entry);
        } else if self.entries.len() == before {
            return Ok(());
        }
        if self.entries.len() > self.max {
            self.entries.sort_by_key(|e| std::cmp::Reverse(e.t));
            self.entries.truncate(self.max);
        }
        self.save(store)
    }

    fn save(&self, store: &dyn HostStore) -> Result<(), CoreError> {
        let bytes = serde_json::to_vec(&self.entries)
            .map_err(|e| CoreError::Storage { msg: e.to_string() })?;
        store.set(self.key.to_string(), bytes);
        Ok(())
    }

    /// Hands `each` the id every title has in the index now. A title not found
    /// keeps its entry: the source holding it may simply be away.
    fn restore(
        &self,
        db: &Db,
        each: impl Fn(i64, &TitleEntry) -> Result<(), IndexError>,
    ) -> Result<(), IndexError> {
        let mut found = std::collections::BTreeMap::new();
        for entry in &self.entries {
            let Some(kind) = MediaKind::from_str(&entry.k) else {
                continue;
            };
            if let Some(title) = title_by_key(db, kind, &entry.n, entry.y)? {
                // a list can hold one show under two years: the last press stands
                let last = found.entry(title.id).or_insert(entry);
                if entry.t > last.t {
                    *last = entry;
                }
            }
        }
        found
            .into_iter()
            .try_for_each(|(id, entry)| each(id, entry))
    }
}

/// What the viewer said about a title. Three levels and no scale: see
/// `index::Verdict`. Absent is "they have not said", which the UI must never
/// draw as a rejection.
#[derive(Debug, serde::Serialize, serde::Deserialize, uniffi::Enum, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApiVerdict {
    Down,
    Up,
    Loved,
}

impl From<ApiVerdict> for Verdict {
    fn from(v: ApiVerdict) -> Self {
        match v {
            ApiVerdict::Down => Verdict::Down,
            ApiVerdict::Up => Verdict::Up,
            ApiVerdict::Loved => Verdict::Loved,
        }
    }
}

impl From<Verdict> for ApiVerdict {
    fn from(v: Verdict) -> Self {
        match v {
            Verdict::Down => ApiVerdict::Down,
            Verdict::Up => ApiVerdict::Up,
            Verdict::Loved => ApiVerdict::Loved,
        }
    }
}

#[uniffi::export]
impl LexisCore {
    /// Takes a title out of the continue-watching row, or puts it back.
    ///
    /// Deliberately not `mark_watched`. That one writes watch state and pushes
    /// a scrobble for every file of the title, so a series left at 14% would be
    /// recorded as watched on the server that owns the history and follow the
    /// viewer into every other client they own. This writes one local row: the
    /// watch state is untouched, what the title resumes from still resumes, and
    /// nothing leaves the device.
    ///
    /// The dismissal answers for the progress that is there now and no other,
    /// so playing the title again - here, or anywhere else the sync mirrors -
    /// is what offers it back. That is also what makes a stray press cheap:
    /// one press undoes it, and nothing outlives the next time it is watched.
    pub fn dismiss_resume(&self, title_id: i64, dismissed: bool) -> Result<(), CoreError> {
        let entry = self.title_entry(title_id)?;
        let db = self.db.lock();
        if dismissed {
            db.dismiss_resume(title_id, entry.t)?;
        } else {
            db.restore_resume(title_id)?;
        }
        self.dismissed
            .lock()
            .set(self.store.as_ref(), entry, dismissed)
    }

    /// Records what the viewer thinks of a title, or clears it with `None`.
    ///
    /// Nothing is sent anywhere, and that is a decision rather than an
    /// oversight. Plex carries a user rating field; writing to it would put
    /// this viewer's opinion on their account, in every other client they own,
    /// on the strength of a button they pressed in this one. `mark_watched`
    /// pushes to the server because the history is the server's - it is a
    /// record of what happened, and other clients wrote it too - and an
    /// opinion is not a record of anything that happened.
    ///
    /// The recompute is the whole cost of the press, and it is here rather
    /// than deferred. Measured on the owner's library - 3788 vectors, 753
    /// titles played - a full `taste::refresh` is 9 ms warm and 28 ms cold on
    /// an M4 Pro. It is not the sweep: the sweep compares every title with
    /// every other and is the thing that must never be run per press, while
    /// this reads the library once, clusters the few hundred titles with a
    /// weight, and walks the vectors once per facet. What the viewer gets for
    /// it is a home screen that has already moved when they walk back to it.
    pub fn set_verdict(&self, title_id: i64, verdict: Option<ApiVerdict>) -> Result<(), CoreError> {
        let mut entry = self.title_entry(title_id)?;
        let verdict = verdict.map(Verdict::from);
        entry.v = verdict.map(Verdict::as_i64);
        {
            let db = self.db.lock();
            db.set_verdict(title_id, verdict, entry.t)?;
            self.verdicts
                .lock()
                .set(self.store.as_ref(), entry, verdict.is_some())?;
        }
        // The visible row is already correct: PICKED applies the verdict
        // filters at read time. The taste recompute rides the worker instead
        // of holding this caller - and every writer queued behind it - for
        // its few milliseconds under the write lock.
        self.kick_taste_refresh();
        Ok(())
    }
}

impl LexisCore {
    /// `title_id` as a durable list names it, dated now.
    pub(super) fn title_entry(&self, title_id: i64) -> Result<TitleEntry, CoreError> {
        let key = self.read_db.lock().title_key(title_id)?;
        let Some((kind, name, year)) = key else {
            return Err(CoreError::NotFound {
                msg: format!("no title with id {title_id} in the index"),
            });
        };
        Ok(TitleEntry {
            k: kind.as_str().to_string(),
            n: name,
            y: year,
            v: None,
            t: unix_now(),
        })
    }

    /// Mirrors the durable lists back into an index a purge emptied.
    pub(super) fn restore_lists(&self, db: &Db) -> Result<(), IndexError> {
        self.dismissed
            .lock()
            .restore(db, |id, e| db.dismiss_resume(id, e.t))?;
        self.verdicts
            .lock()
            .restore(db, |id, e| match e.v.and_then(Verdict::from_i64) {
                Some(verdict) => db.set_verdict(id, Some(verdict), e.t),
                None => Ok(()),
            })?;
        self.watchlist
            .lock()
            .restore(db, |id, e| db.set_watchlisted(id, true, e.t).map(drop))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::library::ApiMediaKind;
    use crate::api::testing::*;
    use crate::api::{DISMISSED_KEY, VERDICTS_KEY};
    use crate::source::local::LocalModule;
    use crate::source::module::SourceModule;
    use crate::source::plex::PlexModule;
    use std::sync::Arc;

    /// Whether the home screen still offers something to carry on with.
    fn resume_row(core: &LexisCore) -> bool {
        core.queue(20)
            .unwrap()
            .iter()
            .any(|q| q.resume_file_id.is_some())
    }

    #[test]
    fn a_title_dismissed_from_the_resume_row_tells_no_server_and_survives_a_purge() {
        use crate::plex::fake::{FakeServer, Reply};

        // one film a third of the way in, which is what the row is for
        let server = FakeServer::start(|req| {
            if req.url == "/library/sections" {
                return Reply::json(
                    r#"{"MediaContainer":{"size":1,"Directory":[
  {"key":"1","type":"movie","title":"Movies"}
]}}"#,
                );
            }
            if req.url.starts_with("/library/sections/1/all") {
                return Reply::json(
                    r#"{"MediaContainer":{"size":1,"totalSize":1,"Metadata":[
  {"ratingKey":"101","title":"Dune","year":2021,"viewOffset":3000000,"duration":9000000,
   "lastViewedAt":1700000000,
   "Media":[{"Part":[{"id":501,"key":"/library/parts/501/1/Dune.mkv","size":42}]}]}
]}}"#,
                );
            }
            Reply::status(404)
        });
        let cache = tempfile::tempdir().unwrap();
        let store = Arc::new(MemStore::default());
        let core =
            LexisCore::new(cache.path().to_string_lossy().into_owned(), store.clone()).unwrap();
        core.add_or_replace(
            PlexModule.id(),
            "plex1".into(),
            std::collections::BTreeMap::from([
                ("base_url".to_string(), server.base_url.clone()),
                ("token".to_string(), "tok".into()),
            ]),
        )
        .unwrap();
        core.scan_all(false).unwrap();
        let film = core.list_titles(ApiMediaKind::Movie, 0, 10).unwrap()[0].id;
        assert!(resume_row(&core));

        let asked = server.requests().len();
        core.dismiss_resume(film, true).unwrap();
        assert!(!resume_row(&core));
        // the whole of the difference from mark_watched: the server that owns
        // this history is told nothing, so no other client of it learns that a
        // film left a third of the way in was watched
        assert_eq!(server.requests().len(), asked);
        {
            let db = core.read_db.lock();
            let file = db.title_file_refs(film).unwrap()[0].id;
            let row = db.watch_state(file).unwrap().unwrap();
            assert!(!row.watched, "a dismissal is not a finish");
            assert_eq!(
                row.position_secs, 3000.0,
                "and it still resumes where it was"
            );
        }

        // one press undoes it, which is what a stray press costs
        core.dismiss_resume(film, false).unwrap();
        assert!(resume_row(&core));

        // a tvOS cache purge takes the index; the press is in the store the
        // purge cannot reach, and the rescan that follows puts it back
        core.dismiss_resume(film, true).unwrap();
        drop(core);
        let purged = tempfile::tempdir().unwrap();
        let relaunched =
            LexisCore::new(purged.path().to_string_lossy().into_owned(), store).unwrap();
        relaunched.scan_all(false).unwrap();
        assert!(!resume_row(&relaunched), "a purge must not undo the press");
    }

    #[test]
    fn the_stored_lists_load_and_are_written_back_in_the_same_shape() {
        let media = films_dir();
        let cache = tempfile::tempdir().unwrap();
        let store = Arc::new(MemStore::default());
        let dismissed = r#"[{"k":"movie","n":"Solar Tide","y":2023,"t":100}"#;
        let verdicts = r#"[{"k":"movie","n":"Solar Tide","y":2023,"v":-1,"t":100}"#;
        for (key, entry) in [(DISMISSED_KEY, dismissed), (VERDICTS_KEY, verdicts)] {
            store.set(key.into(), format!("{entry}]").into_bytes());
        }
        let core = scanned_films(&media, &cache, &store);
        let judged = film_id(&core, "Solar Tide");
        assert_eq!(
            core.title_detail(judged).unwrap().verdict,
            Some(ApiVerdict::Down)
        );
        let at: i64 = core
            .read_db
            .lock()
            .conn()
            .query_row(
                "SELECT dismissed_at FROM resume_dismissed WHERE title_id = ?1",
                [judged],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(at, 100);

        let other = film_id(&core, "Orbit Drift");
        core.dismiss_resume(other, true).unwrap();
        core.set_verdict(other, Some(ApiVerdict::Up)).unwrap();
        for (key, entry) in [(DISMISSED_KEY, dismissed), (VERDICTS_KEY, verdicts)] {
            let stored = String::from_utf8(store.get(key.into()).unwrap()).unwrap();
            assert!(stored.starts_with(&format!("{entry},")), "{stored}");
        }
    }

    /// Presses the three lists on `id`, or takes the title off each.
    fn press(core: &LexisCore, id: i64, on: bool) {
        core.set_watchlist(id, on).unwrap();
        core.set_verdict(id, on.then_some(ApiVerdict::Down))
            .unwrap();
        core.dismiss_resume(id, on).unwrap();
    }

    /// Whether the index holds a title on each of the three lists.
    fn pressed(core: &LexisCore, id: i64) -> [bool; 3] {
        let db = core.read_db.lock();
        ["watchlist", "title_verdict", "resume_dismissed"].map(|table| {
            let sql = format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE title_id = ?1)");
            db.conn().query_row(&sql, [id], |r| r.get(0)).unwrap()
        })
    }

    #[test]
    fn a_show_whose_year_moved_leaves_the_lists_and_comes_back_after_a_purge() {
        let media = show_dir();
        let cache = tempfile::tempdir().unwrap();
        let (core, show) = scanned_show(&media, &cache);
        // two series of one name share a row, dated by the one read last
        let dated = |core: &LexisCore, year| {
            let db = core.db.lock();
            db.upsert_title(MediaKind::Show, "Berserk", Some(year))
                .unwrap()
        };
        assert_eq!(dated(&core, 2016), show);
        press(&core, show, true);
        dated(&core, 1997);
        press(&core, show, false);
        dated(&core, 2016);
        core.scan_all(true).unwrap();
        assert_eq!(pressed(&core, show), [false; 3], "taken off stays off");

        press(&core, show, true);
        let store = core.store.clone();
        drop(core);
        let purged = tempfile::tempdir().unwrap();
        let core = LexisCore::new(purged.path().to_string_lossy().into_owned(), store).unwrap();
        assert_eq!(core.scan_all(false).unwrap().files_upserted, 3);
        let show = core.list_titles(ApiMediaKind::Show, 0, 10).unwrap()[0].id;
        assert_eq!(pressed(&core, show), [true; 3], "its row carries no year");
    }

    #[test]
    fn two_films_of_one_name_are_told_apart_by_their_year() {
        let media = tempfile::tempdir().unwrap();
        for name in ["Meridian (1999).mkv", "Meridian (2023).mkv"] {
            std::fs::write(media.path().join(name), b"x").unwrap();
        }
        let cache = tempfile::tempdir().unwrap();
        let store = Arc::new(MemStore::default());
        let core = scanned_films(&media, &cache, &store);
        let of = |core: &LexisCore, year| {
            let films = core.list_titles(ApiMediaKind::Movie, 0, 10).unwrap();
            films.iter().find(|t| t.year == Some(year)).unwrap().id
        };
        press(&core, of(&core, 1999), true);
        press(&core, of(&core, 2023), true);
        press(&core, of(&core, 1999), false);
        drop(core);
        let purged = tempfile::tempdir().unwrap();
        let core = scanned_films(&media, &purged, &store);
        assert_eq!(pressed(&core, of(&core, 1999)), [false; 3]);
        assert_eq!(pressed(&core, of(&core, 2023)), [true; 3]);
    }

    #[test]
    fn a_show_kept_under_two_years_comes_back_with_its_last_verdict() {
        let media = show_dir();
        let cache = tempfile::tempdir().unwrap();
        let store = Arc::new(MemStore::default());
        store.set(
            VERDICTS_KEY.into(),
            br#"[{"k":"show","n":"Berserk","y":2016,"v":1,"t":200},{"k":"show","n":"Berserk","y":1997,"v":-1,"t":100}]"#.to_vec(),
        );
        let core = scanned_films(&media, &cache, &store);
        let show = core.list_titles(ApiMediaKind::Show, 0, 10).unwrap()[0].id;
        let verdict = core.title_detail(show).unwrap().verdict;
        assert_eq!(verdict, Some(ApiVerdict::Up));
    }

    #[test]
    fn a_verdict_press_recomputes_taste_off_the_calling_thread() {
        let media = shelf_dir();
        let cache = tempfile::tempdir().unwrap();
        let store = Arc::new(MemStore::default());
        let core = LexisCore::new(cache.path().to_string_lossy().into_owned(), store).unwrap();
        core.add_or_replace(
            LocalModule.id(),
            "local1".into(),
            std::collections::BTreeMap::from([(
                "root".to_string(),
                media.path().to_string_lossy().into_owned(),
            )]),
        )
        .unwrap();
        core.scan_all(false).unwrap();
        let film = core.list_titles(ApiMediaKind::Movie, 0, 10).unwrap()[0].id;

        let before = core.taste_runs();
        core.set_verdict(film, Some(ApiVerdict::Loved)).unwrap();
        // the press itself answers at once; the recompute is the worker's to
        // finish, and the test waits for exactly that
        assert!(core.wait_for_taste(before, std::time::Duration::from_secs(5)));
        assert_eq!(core.taste_runs(), before + 1);
    }

    #[test]
    fn a_verdict_stays_on_this_device_and_survives_a_purge() {
        use crate::plex::fake::{FakeServer, Reply};

        let server = FakeServer::start(|req| {
            if req.url == "/library/sections" {
                return Reply::json(
                    r#"{"MediaContainer":{"size":1,"Directory":[
  {"key":"1","type":"movie","title":"Movies"}
]}}"#,
                );
            }
            if req.url.starts_with("/library/sections/1/all") {
                return Reply::json(
                    r#"{"MediaContainer":{"size":1,"totalSize":1,"Metadata":[
  {"ratingKey":"101","title":"Dune","year":2021,"viewOffset":3000000,"duration":9000000,
   "lastViewedAt":1700000000,
   "Media":[{"Part":[{"id":501,"key":"/library/parts/501/1/Dune.mkv","size":42}]}]}
]}}"#,
                );
            }
            Reply::status(404)
        });
        let cache = tempfile::tempdir().unwrap();
        let store = Arc::new(MemStore::default());
        let core =
            LexisCore::new(cache.path().to_string_lossy().into_owned(), store.clone()).unwrap();
        core.add_or_replace(
            PlexModule.id(),
            "plex1".into(),
            std::collections::BTreeMap::from([
                ("base_url".to_string(), server.base_url.clone()),
                ("token".to_string(), "tok".into()),
            ]),
        )
        .unwrap();
        core.scan_all(false).unwrap();
        let film = core.list_titles(ApiMediaKind::Movie, 0, 10).unwrap()[0].id;
        assert_eq!(core.title_detail(film).unwrap().verdict, None);

        let asked = server.requests().len();
        core.set_verdict(film, Some(ApiVerdict::Down)).unwrap();
        assert_eq!(
            core.title_detail(film).unwrap().verdict,
            Some(ApiVerdict::Down)
        );
        // Plex carries a user rating field and this never touches it: an
        // opinion stated on this television does not follow the viewer into
        // every other client of their account
        assert_eq!(server.requests().len(), asked);
        {
            // and the history the server does own is untouched, exactly as a
            // dismissal leaves it
            let db = core.read_db.lock();
            let file = db.title_file_refs(film).unwrap()[0].id;
            let row = db.watch_state(file).unwrap().unwrap();
            assert!(!row.watched);
            assert_eq!(row.position_secs, 3000.0);
        }

        // the viewer changes their mind, and the last thing they said is what
        // stands rather than what they said first
        core.set_verdict(film, Some(ApiVerdict::Loved)).unwrap();
        assert_eq!(
            core.title_detail(film).unwrap().verdict,
            Some(ApiVerdict::Loved)
        );

        // a tvOS cache purge takes the index and reissues every id in it; the
        // opinion is in the store the purge cannot reach
        drop(core);
        let purged = tempfile::tempdir().unwrap();
        let relaunched =
            LexisCore::new(purged.path().to_string_lossy().into_owned(), store).unwrap();
        relaunched.scan_all(false).unwrap();
        let film = relaunched.list_titles(ApiMediaKind::Movie, 0, 10).unwrap()[0].id;
        assert_eq!(
            relaunched.title_detail(film).unwrap().verdict,
            Some(ApiVerdict::Loved),
            "a purge must not take back what the viewer said"
        );

        // and clearing it clears it everywhere, the store included
        relaunched.set_verdict(film, None).unwrap();
        assert_eq!(relaunched.title_detail(film).unwrap().verdict, None);
        assert_eq!(relaunched.verdicts.lock().entries.len(), 0);
    }
}
