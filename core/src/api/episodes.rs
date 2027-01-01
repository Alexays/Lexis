use super::{CoreError, LexisCore, LANGUAGES_KEY};
use crate::index::db::{in_progress, EpisodeRow};
use crate::index::MediaKind;
use crate::metadata::introdb;
use crate::source::{completed, SkipKind, SkipMark};

/// One episode as the continuity queries answer it. `name` is the show's and
/// `title` is this episode's own; a screen draws both, and neither stands in
/// for the other.
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize, uniffi::Record)]
pub struct EpisodeRef {
    pub file_id: i64,
    pub title_id: i64,
    pub name: String,
    /// What this episode is called, empty when no source named it. Empty is
    /// the ordinary answer on a library nothing has described, so a screen
    /// falls back to the numbers rather than drawing a gap.
    pub title: String,
    /// The episode's own sentence, empty under the same rule as `title`.
    pub summary: String,
    pub season: Option<u16>,
    pub episode: Option<u16>,
    /// The year it first aired, None when no source said.
    pub year: Option<u16>,
    /// Sticky: an episode seen once stays seen. This says what the past holds,
    /// it is never a reason to skip the episode.
    pub watched: bool,
    /// Where to start it, under the same rule as `TitleDetail`: 0.0 when it was
    /// never played, when it ran past the finish mark, or when it was left in
    /// its last seconds.
    pub resume_position_secs: f64,
    /// The runtime `resume_position_secs` was measured against. Always paired
    /// with it from this same row, so a screen drawing a fraction of the two
    /// never divides one episode's position by another's duration. 0 on an
    /// episode never played, which is what `runtime_secs` is beside it for.
    pub resume_duration_secs: f64,
    /// How long the episode runs, whatever has been watched of it. This is the
    /// one to label a row with: the pair above is a fraction and nothing else,
    /// and it is empty for exactly the episodes nobody has started. 0 when no
    /// source answered for the file at all.
    pub runtime_secs: f64,
}

fn to_episode(r: EpisodeRow) -> EpisodeRef {
    // the same rule title_watch applies: an episode already finished, or left
    // in its last seconds, starts over rather than resuming into the credits
    let resume = if in_progress(r.position_secs, r.duration_secs) {
        r.position_secs
    } else {
        0.0
    };
    EpisodeRef {
        file_id: r.file_id,
        title_id: r.title_id,
        name: r.name,
        title: r.title,
        summary: r.summary,
        season: r.season,
        episode: r.episode,
        year: r.air_year,
        watched: r.watched,
        resume_position_secs: resume,
        resume_duration_secs: r.duration_secs,
        runtime_secs: r.runtime_secs,
    }
}

/// What was chosen to hear and read for one title, over the general choice: none until its viewer
/// chose.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TitleLanguage {
    pub audio: Option<String>,
    /// The track as the player names it, its language first; `off` for no subtitles.
    pub subtitle: Option<String>,
}

/// What a title's choice is kept by. One show alone has its name in the index, and its year may be
/// learned later; two films may share a name.
fn language_key((kind, name, year): (MediaKind, String, u16)) -> String {
    match kind {
        MediaKind::Show => name,
        MediaKind::Movie => format!("{name} ({year})"),
    }
}

impl LexisCore {
    /// Where the player saw a file's credits begin, when nothing had them.
    pub fn credits_seen(&self, file_id: i64, start_secs: f64, end_secs: f64) {
        let mut marks = self.skip_marks.lock();
        marks.entry(file_id).or_default().push(SkipMark {
            kind: SkipKind::Credits,
            start_secs,
            end_secs,
        });
    }

    pub fn title_language(&self, title_id: i64) -> Result<TitleLanguage, CoreError> {
        let db = self.read_db.lock();
        let Some(key) = db.title_key(title_id)?.map(language_key) else {
            return Ok(TitleLanguage::default());
        };
        let mut chosen = (self.languages.lock().get(&key).cloned()).unwrap_or_default();
        for (part, value) in [
            ("audio", &mut chosen.audio),
            ("subtitle", &mut chosen.subtitle),
        ] {
            // a choice older than the durable copy is in the index alone
            if value.is_none() {
                *value = db.setting(&format!("series.{title_id}.{part}"))?;
            }
        }
        Ok(chosen)
    }

    /// Remembers what `choice` holds; what it leaves out stays as it was.
    pub fn set_title_language(
        &self,
        title_id: i64,
        choice: &TitleLanguage,
    ) -> Result<(), CoreError> {
        let key = self.read_db.lock().title_key(title_id)?;
        let Some(key) = key.map(language_key) else {
            return Err(CoreError::NotFound {
                msg: format!("no title with id {title_id} in the index"),
            });
        };
        let mut all = self.languages.lock();
        let kept = all.entry(key).or_default();
        for (kept, new) in [
            (&mut kept.audio, &choice.audio),
            (&mut kept.subtitle, &choice.subtitle),
        ] {
            if new.is_some() {
                kept.clone_from(new);
            }
        }
        let bytes =
            serde_json::to_vec(&*all).map_err(|e| CoreError::Storage { msg: e.to_string() })?;
        self.store.set(LANGUAGES_KEY.to_string(), bytes);
        Ok(())
    }
}

#[uniffi::export]
impl LexisCore {
    /// Every episode of a show, in air order, for its own detail screen. A
    /// movie has one file and no reason to call this.
    pub fn episodes(&self, title_id: i64) -> Result<Vec<EpisodeRef>, CoreError> {
        let db = self.read_db.lock();
        Ok(db.episodes(title_id)?.into_iter().map(to_episode).collect())
    }

    /// Where a file's intro, recap and credits run: as its own catalogue has
    /// them, detected by the server or named by the file's chapters, and what
    /// that lacks as TheIntroDB has it timed, perhaps on another cut. Empty
    /// where nobody has. The first ask about a file goes to the network, so a
    /// caller runs it off the main thread; the answer is kept for the process,
    /// an empty one included, unless one of the two did not answer.
    pub fn skip_marks(&self, file_id: i64) -> Result<Vec<SkipMark>, CoreError> {
        if let Some(known) = self.skip_marks.lock().get(&file_id) {
            return Ok(known.clone());
        }
        let (lookup, file) = {
            let db = self.read_db.lock();
            (db.skip_lookup(file_id)?, db.file_ref(file_id)?)
        };
        let (Some(lookup), Some(file)) = (lookup, file) else {
            return Ok(Vec::new());
        };
        let source = self.built_source(&file.source_id);
        let catalogue = (source.as_ref().and_then(|s| s.catalogue())).zip(file.rating_key.as_ref());
        let own = catalogue.map_or(Ok(Vec::new()), |(c, key)| c.markers(key));
        let tmdb_id = match (lookup.tmdb_id, catalogue) {
            (None, Some((c, key))) => c.tmdb_id(key).unwrap_or_default(),
            (known, _) => known,
        };
        let timed = tmdb_id.map_or(Ok(Vec::new()), |tmdb_id| {
            let agent = (self.tmdb_api_agent)
                .get_or_init(crate::metadata::client::TmdbClient::api_agent)
                .clone();
            let base = self.introdb_base.lock().clone();
            introdb::segments(
                &agent,
                &base,
                tmdb_id,
                lookup.kind,
                lookup.season_episode,
                lookup.duration_secs,
            )
        });
        let answered = own.is_ok() && timed.is_ok();
        let mut marks = completed(own.unwrap_or_default(), timed.unwrap_or_default());
        // credits before the last third are an opening's, or those of another cut
        marks.retain(|m| {
            m.kind != SkipKind::Credits || m.start_secs >= lookup.duration_secs * 2.0 / 3.0
        });
        if answered {
            self.skip_marks.lock().insert(file_id, marks.clone());
        }
        Ok(marks)
    }

    /// The episode that follows this file in its show, for the player to offer
    /// when one ends. None for a movie, for the last episode of a show, and for
    /// a file the index no longer holds.
    ///
    /// This is continuity, not a recommendation: it never reaches the home
    /// rows, and the watched flag it carries describes the episode rather than
    /// filtering it out.
    pub fn next_episode(&self, file_id: i64) -> Result<Option<EpisodeRef>, CoreError> {
        let db = self.read_db.lock();
        Ok(db.next_episode(file_id)?.map(to_episode))
    }

    /// The file a title's play button opens, and where it starts: the episode
    /// left running most recently, else the first one never seen, else the
    /// first one at all. A movie answers with its own file.
    pub fn up_next(&self, title_id: i64) -> Result<Option<EpisodeRef>, CoreError> {
        let db = self.read_db.lock();
        Ok(db.up_next(title_id)?.map(to_episode))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::artwork::ArtworkState;
    use crate::api::library::ApiMediaKind;
    use crate::api::testing::*;
    use crate::index::db::MetadataSource;
    use crate::source::local::LocalModule;
    use crate::source::module::SourceModule;
    use crate::source::PlaybackState;
    use parking_lot::Mutex;
    use std::sync::Arc;

    /// The list is the viewer's: newest first, a second press idempotent, a
    /// title whose files have all gone left out, and the detail screen
    /// answering for it.
    /// An episode's marks come from TheIntroDB, asked by the show's TMDB id,
    /// the file's season and episode and its length; credits with no end run
    /// to the file's own, and a second ask is answered from memory.
    #[test]
    fn an_episodes_marks_are_asked_once_by_show_season_episode() {
        use crate::index::db::{Db, FileMedia, FileRecord, MetadataRecord};
        use crate::index::MediaKind;

        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = asked.clone();
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                seen.lock().push(request.url().to_string());
                let body = r#"{"intro":[{"start_ms":30000,"end_ms":90000}],"recap":[],"credits":[{"start_ms":2580000,"end_ms":null}]}"#;
                let _ = request.respond(tiny_http::Response::from_string(body));
            }
        });

        let cache = tempfile::tempdir().unwrap();
        let store = Arc::new(MemStore::default());
        let core = LexisCore::new(cache.path().to_string_lossy().into_owned(), store).unwrap();
        base.clone_into(&mut core.introdb_base.lock());
        let db = Db::open(&cache.path().join("index.sqlite")).unwrap();
        let show = db.upsert_title(MediaKind::Show, "Le Bureau", None).unwrap();
        db.upsert_file(&FileRecord {
            source_id: "s1".into(),
            dir: "Shows".into(),
            path: "Shows/Le Bureau/S02E03.mkv".into(),
            size: 1,
            mtime: 0,
            seen_gen: 1,
            title_id: show,
            season: Some(2),
            episode: Some(3),
            rating_key: None,
            media: FileMedia {
                duration_secs: 2640.0,
                ..FileMedia::default()
            },
        })
        .unwrap();
        db.upsert_metadata(&MetadataRecord {
            title_id: show,
            tmdb_id: Some(62852),
            overview_fr: None,
            overview_en: None,
            poster_path: None,
            backdrop_path: None,
            genres: String::new(),
            cast_names: String::new(),
            collections: String::new(),
            director_names: String::new(),
            writer_names: String::new(),
            composer_names: String::new(),
            source: MetadataSource::Tmdb,
            fetched_at: 100,
            critics: None,
            audience: None,
            release_date: None,
        })
        .unwrap();
        let file = db.title_file_refs(show).unwrap()[0].id;
        drop(db);

        let marks = core.skip_marks(file).unwrap();
        assert_eq!(
            marks,
            [
                SkipMark {
                    kind: SkipKind::Intro,
                    start_secs: 30.0,
                    end_secs: 90.0
                },
                SkipMark {
                    kind: SkipKind::Credits,
                    start_secs: 2580.0,
                    end_secs: 2640.0
                },
            ]
        );
        assert_eq!(core.skip_marks(file).unwrap(), marks);
        let asked = asked.lock();
        assert_eq!(asked.len(), 1);
        for part in [
            "tmdb_id=62852",
            "season=2",
            "episode=3",
            "duration_ms=2640000",
        ] {
            assert!(asked[0].contains(part), "{} lacks {part}", asked[0]);
        }
    }

    /// The server's own detection comes first, its chapters next, and
    /// TheIntroDB for the rest: asked by the id the server knows the show by,
    /// for one TMDB never matched. Until all answered they are asked again.
    #[test]
    fn a_files_own_marks_come_first_and_theintrodb_completes_them() {
        use crate::plex::fake::{library_reply, FakeServer, Reply};
        use crate::source::plex::PlexModule;
        use std::sync::atomic::{AtomicBool, Ordering};

        let away = Arc::new(AtomicBool::new(true));
        let refuses = away.clone();
        let server = FakeServer::start(move |req| {
            if req.url.starts_with("/library/metadata/201") {
                return Reply::json(
                    r#"{"MediaContainer":{"Metadata":[{"type":"episode","grandparentRatingKey":"200",
                        "Guid":[{"id":"tmdb://7"}],
                        "Marker":[
                        {"type":"intro","startTimeOffset":12000,"endTimeOffset":71500},
                        {"type":"commercial","startTimeOffset":500000,"endTimeOffset":530000}],
                        "Chapter":[
                        {"tag":"Opening","startTimeOffset":0,"endTimeOffset":80000},
                        {"tag":"The End Credits Job","startTimeOffset":80000,"endTimeOffset":2540000},
                        {"tag":"G\u00e9n\u00e9rique","startTimeOffset":2540000,"endTimeOffset":2600000}]}]}}"#,
                );
            }
            if req.url.starts_with("/library/metadata/200") {
                return Reply::json(
                    r#"{"MediaContainer":{"Metadata":[{"type":"show",
                        "Guid":[{"id":"imdb://tt7"},{"id":"tmdb://63639"}]}]}}"#,
                );
            }
            if req.url.starts_with("/media?") {
                if refuses.load(Ordering::Relaxed) {
                    return Reply::status(503);
                }
                assert!(req.url.contains("tmdb_id=63639"), "{}", req.url);
                return Reply::json(
                    r#"{"recap":[{"start_ms":0,"end_ms":11000}],
                        "intro":[{"start_ms":1000,"end_ms":2000}],
                        "credits":[{"start_ms":2500000,"end_ms":null}]}"#,
                );
            }
            library_reply(req, false)
        });
        let cache = tempfile::tempdir().unwrap();
        let core = LexisCore::new(
            cache.path().to_string_lossy().into_owned(),
            Arc::new(MemStore::default()),
        )
        .unwrap();
        server.base_url.clone_into(&mut core.introdb_base.lock());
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
        let show = &core.list_titles(ApiMediaKind::Show, 0, 10).unwrap()[0];
        let file = core
            .episodes(show.id)
            .unwrap()
            .into_iter()
            .find(|e| e.title == "Dulcinea")
            .unwrap()
            .file_id;

        let mark = |kind, start_secs, end_secs| SkipMark {
            kind,
            start_secs,
            end_secs,
        };
        let own = [
            mark(SkipKind::Intro, 12.0, 71.5),
            mark(SkipKind::Credits, 2540.0, 2600.0),
        ];
        assert_eq!(core.skip_marks(file).unwrap(), own);
        away.store(false, Ordering::Relaxed);
        let recap = mark(SkipKind::Recap, 0.0, 11.0);
        assert_eq!(
            core.skip_marks(file).unwrap(),
            [own.as_slice(), &[recap]].concat()
        );
    }

    #[test]
    fn the_next_episode_is_what_the_player_advances_to() {
        let media = show_dir();
        let cache = tempfile::tempdir().unwrap();
        let (core, show) = scanned_show(&media, &cache);

        let first = core.up_next(show).unwrap().expect("a show with files");
        assert_eq!(first.name, "Berserk");
        assert_eq!((first.season, first.episode), (Some(1), Some(1)));
        assert_eq!(first.resume_position_secs, 0.0);

        let second = core.next_episode(first.file_id).unwrap().unwrap();
        assert_eq!((second.season, second.episode), (Some(1), Some(2)));
        let third = core.next_episode(second.file_id).unwrap().unwrap();
        assert_eq!((third.season, third.episode), (Some(2), Some(1)));
        // the last episode ends the show, and a file no row has ends nothing
        assert_eq!(core.next_episode(third.file_id).unwrap(), None);
        assert_eq!(core.next_episode(9999).unwrap(), None);
    }

    #[test]
    fn episodes_lists_a_shows_files_in_air_order() {
        let media = show_dir();
        let cache = tempfile::tempdir().unwrap();
        let (core, show) = scanned_show(&media, &cache);

        let all = core.episodes(show).unwrap();
        assert_eq!(
            all.iter()
                .map(|e| (e.season, e.episode))
                .collect::<Vec<_>>(),
            [(Some(1), Some(1)), (Some(1), Some(2)), (Some(2), Some(1))]
        );
        assert!(all.iter().all(|e| e.name == "Berserk"));

        // a movie has one file and nothing here to answer with either way
        let media = shelf_dir();
        let cache = tempfile::tempdir().unwrap();
        let core = LexisCore::new(
            cache.path().to_string_lossy().into_owned(),
            Arc::new(MemStore::default()),
        )
        .unwrap();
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
        let dune = core
            .list_titles(ApiMediaKind::Movie, 0, 10)
            .unwrap()
            .into_iter()
            .find(|t| t.name == "Dune")
            .unwrap();
        assert_eq!(core.episodes(dune.id).unwrap().len(), 1);
    }

    #[test]
    fn the_languages_of_a_title_are_its_own_and_survive_a_purge() {
        let media = show_dir();
        std::fs::write(media.path().join("Berserk (1997).mkv"), b"x").unwrap();
        let cache = tempfile::tempdir().unwrap();
        let (core, show) = scanned_show(&media, &cache);
        let voice = |code: &str| TitleLanguage {
            audio: Some(code.into()),
            subtitle: None,
        };
        let earlier = format!("series.{show}.audio");
        core.db.lock().set_setting(&earlier, "en").unwrap();
        assert_eq!(core.title_language(show).unwrap(), voice("en"));

        core.set_title_language(show, &voice("ja")).unwrap();
        let read = TitleLanguage {
            audio: None,
            subtitle: Some("fr sdh".into()),
        };
        core.set_title_language(show, &read).unwrap();
        let chosen = TitleLanguage {
            subtitle: read.subtitle,
            ..voice("ja")
        };
        assert_eq!(core.title_language(show).unwrap(), chosen);
        let film = &core.list_titles(ApiMediaKind::Movie, 0, 10).unwrap()[0];
        assert_eq!(film.name, "Berserk", "the show's own name");
        assert_eq!(
            core.title_language(film.id).unwrap(),
            TitleLanguage::default()
        );

        // a tvOS cache purge takes the index, not the store
        let store = core.store.clone();
        drop(core);
        let purged = tempfile::tempdir().unwrap();
        let relaunched =
            LexisCore::new(purged.path().to_string_lossy().into_owned(), store).unwrap();
        relaunched.scan_all(false).unwrap();
        let show = relaunched.list_titles(ApiMediaKind::Show, 0, 10).unwrap()[0].id;
        assert_eq!(relaunched.title_language(show).unwrap(), chosen);
    }

    #[test]
    fn an_episode_nothing_described_carries_no_words_and_asks_for_no_still() {
        let media = show_dir();
        let cache = tempfile::tempdir().unwrap();
        let (core, show) = scanned_show(&media, &cache);

        // a directory scanner opens nothing and names nothing, which is the
        // ordinary state of this library: the screen composes a label from the
        // numbers and draws its own plate rather than waiting on a fetch
        let all = core.episodes(show).unwrap();
        assert!(all
            .iter()
            .all(|e| e.title.is_empty() && e.summary.is_empty()));
        for episode in &all {
            assert!(matches!(
                core.still_now(episode.file_id).unwrap(),
                ArtworkState::Missing
            ));
        }
        assert!(core.artwork.work.lock().wanted.is_empty());
    }

    #[test]
    fn up_next_follows_the_watch_state_and_never_skips_forward() {
        let media = show_dir();
        let cache = tempfile::tempdir().unwrap();
        let (core, show) = scanned_show(&media, &cache);
        let first = core.up_next(show).unwrap().unwrap();
        let second = core.next_episode(first.file_id).unwrap().unwrap();
        assert_eq!(core.last_watched(show).unwrap(), None);

        // the 90 percent rule finishes the first episode
        core.report_playback(first.file_id, 950.0, 1000.0, PlaybackState::Playing)
            .unwrap();
        assert!(core.last_watched(show).unwrap().is_some());
        assert_eq!(core.up_next(show).unwrap().unwrap().file_id, second.file_id);
        // and the episode list offers no resume into what it finished: the
        // position outlives the report that crossed the mark
        let listed = core.episodes(show).unwrap();
        let done = listed
            .iter()
            .find(|e| e.file_id == first.file_id)
            .expect("the first episode is listed");
        assert_eq!(done.resume_position_secs, 0.0);
        assert!(done.watched);

        // and one left running is what a play button opens, where it stopped
        core.report_playback(second.file_id, 300.0, 1000.0, PlaybackState::Playing)
            .unwrap();
        let running = core.up_next(show).unwrap().unwrap();
        assert_eq!(running.file_id, second.file_id);
        assert_eq!(running.resume_position_secs, 300.0);
        assert_eq!(running.resume_duration_secs, 1000.0);

        // an episode left in its last seconds starts over rather than resuming
        // into the credits, the same rule title_detail applies
        core.report_playback(second.file_id, 980.0, 1000.0, PlaybackState::Playing)
            .unwrap();
        let tail = core.up_next(show).unwrap().unwrap();
        assert_eq!(tail.resume_position_secs, 0.0);

        // marked through by hand, the show offers its first episode again
        core.mark_watched(show, true).unwrap();
        let again = core.up_next(show).unwrap().unwrap();
        assert_eq!(again.file_id, first.file_id);
        assert!(again.watched);
        // and continuity is unchanged by any of it
        assert_eq!(
            core.next_episode(first.file_id).unwrap().unwrap().file_id,
            second.file_id
        );
    }

    #[test]
    fn a_near_finish_resume_is_clamped_to_zero_without_being_marked_watched() {
        // a duration short enough that the last 30 seconds fall below the 90
        // percent mark: the tail clamp and the watched threshold are two
        // different rules, and this is the only place they disagree
        let media = show_dir();
        let cache = tempfile::tempdir().unwrap();
        let (core, show) = scanned_show(&media, &cache);
        let first = core.up_next(show).unwrap().unwrap();

        core.report_playback(first.file_id, 80.0, 100.0, PlaybackState::Playing)
            .unwrap();
        let running = core.up_next(show).unwrap().unwrap();
        assert_eq!(running.file_id, first.file_id);
        assert!(!running.watched);
        assert_eq!(running.resume_position_secs, 0.0);
    }

    #[test]
    fn a_movie_is_its_own_up_next_and_has_nothing_after_it() {
        let media = media_dir();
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
        let dune = core.list_titles(ApiMediaKind::Movie, 0, 10).unwrap();
        let up = core.up_next(dune[0].id).unwrap().unwrap();
        assert_eq!(up.name, "Dune");
        assert_eq!((up.season, up.episode), (None, None));
        assert_eq!(core.next_episode(up.file_id).unwrap(), None);
    }
}
