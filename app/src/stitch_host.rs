//! Pure-Rust native macOS Stitch window host (`stitch-sdk`).
//!
//! Launches a resizable dark window (`1280x720`), initializes `EngineHandle`
//! (honoring `--jitless` / `STITCH_ENGINE_JITLESS`) and `ProfileHandle`, binds
//! the loopback `MediaRegistry` so `POST /api/play` registers opaque Stitch
//! `AppSource` streams directly on the active profile, mounts the `ViewHandle`
//! navigated to the authenticated loopback UI, and drives the native AppKit run
//! loop until close.

use crate::media_bridge::MediaRegistry;
use crate::server::SettingsRequest;
use crate::store::FileHostStore;
use lexis_core::api::HostStore;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use stitch_sdk::window::{
    ActivationPolicy, Rect, TitlebarStyle, Vibrancy, Window, WindowApp, WindowConfig, WindowEvent,
};
use stitch_sdk::{
    ColorScheme, DispatchMode, EngineConfig, EngineHandle, Environment, Navigate, PolicyToggle,
    ProfileConfig, ProfileHandle, ProfileOptions, SitePolicy, SitePolicyUpdate, ViewConfig,
    ViewHandle, ViewState,
};

/// Whether the window was windowed when last left: it opens full screen, as a TV app, until then.
const WINDOWED_KEY: &str = "lexis.windowed";

pub struct StitchLaunchConfig {
    pub launch_url: String,
    pub origin: String,
    pub profile_dir: PathBuf,
    pub stitch_bin_dir: Option<PathBuf>,
    pub jitless: bool,
    pub devtools: bool,
    pub media: Arc<MediaRegistry>,
    pub store: Arc<FileHostStore>,
    pub settings: SettingsRequest,
}

/// The four Stitch sandboxed programs: the helper is this executable (see `main`).
#[derive(Debug, Clone)]
pub struct HelperBinaries {
    pub helper: PathBuf,
    pub media: PathBuf,
    pub rtc: PathBuf,
    pub gpu: PathBuf,
}

/// Resolves `stitch-media`, `stitch-rtc`, and `stitch-gpu`
/// from `--stitch-bin-dir`, `STITCH_BIN_DIR`, beside the current executable, or
/// local Stitch build directories.
pub fn locate_helpers(explicit_dir: Option<&Path>) -> Result<HelperBinaries, String> {
    let helper = std::env::current_exe().map_err(|e| format!("this executable's path: {e}"))?;
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = explicit_dir {
        candidates.push(dir.to_path_buf());
    }
    if let Some(env_dir) = std::env::var_os("STITCH_BIN_DIR") {
        candidates.push(PathBuf::from(env_dir));
    }
    if let Some(parent) = helper.parent() {
        candidates.push(parent.to_path_buf());
    }
    // Check common Stitch developer target directories on PSSD if present.
    if let Ok(entries) = std::fs::read_dir("/Volumes/PSSD/stitch.noindex") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if s.starts_with("target-Stitch-") {
                candidates.push(entry.path().join("release"));
                candidates.push(entry.path().join("debug"));
            }
        }
    }

    for dir in &candidates {
        let media = dir.join("stitch-media");
        let rtc = dir.join("stitch-rtc");
        let gpu = dir.join("stitch-gpu");
        if media.is_file() && rtc.is_file() && gpu.is_file() {
            return Ok(HelperBinaries {
                helper: helper.clone(),
                media,
                rtc,
                gpu,
            });
        }
    }

    Err(format!(
        "could not locate Stitch helpers (stitch-media, stitch-rtc, stitch-gpu); \
         pass --stitch-bin-dir or set STITCH_BIN_DIR (searched {} locations)",
        candidates.len()
    ))
}

/// Returns whether JITless V8 mode is requested via CLI flag or `STITCH_ENGINE_JITLESS`.
pub fn is_jitless_enabled(cli_jitless: bool) -> bool {
    if cli_jitless {
        return true;
    }
    matches!(
        std::env::var("STITCH_ENGINE_JITLESS").as_deref(),
        Ok("1" | "true" | "TRUE" | "yes")
    )
}

/// Runs the native Stitch macOS window on the main thread until the user quits
/// or closes the window.
pub fn run(cfg: StitchLaunchConfig) -> Result<(), String> {
    let helpers = locate_helpers(cfg.stitch_bin_dir.as_deref())?;
    let jitless = is_jitless_enabled(cfg.jitless);

    let app = Rc::new(
        WindowApp::new(ActivationPolicy::Regular)
            .map_err(|e| format!("failed to initialize macOS WindowApp: {e}"))?,
    );

    let fullscreen = cfg.store.get(WINDOWED_KEY.to_string()).is_none();
    let window = Rc::new(
        Window::new(&WindowConfig {
            title: "Lexis".to_string(),
            width: 1280.0,
            height: 720.0,
            min_size: Some((960.0, 540.0)),
            titlebar: TitlebarStyle::Hidden,
            vibrancy: Vibrancy::None,
            resizable: true,
            closable: true,
            miniaturizable: true,
            frame_name: Some("Lexis".to_string()),
            fullscreen,
        })
        .map_err(|e| format!("failed to create Lexis window: {e}"))?,
    );

    let mut engine_cfg =
        EngineConfig::new(&helpers.helper, &helpers.media, &helpers.rtc, &helpers.gpu)
            .dispatch(DispatchMode::MainQueue);
    engine_cfg.jitless = jitless;

    let engine = EngineHandle::create(&engine_cfg)
        .map_err(|e| format!("failed to start Stitch engine: {e}"))?;
    let _ = engine.set_environment(&page_environment(jitless));

    std::fs::create_dir_all(&cfg.profile_dir)
        .map_err(|e| format!("failed to create Stitch profile directory: {e}"))?;
    let cookie_key = load_or_create_cookie_key(&cfg.profile_dir)?;

    let (profile, _profile_rx) = ProfileHandle::create(
        &engine,
        &ProfileConfig {
            directory: Some(cfg.profile_dir.as_path()),
            options: ProfileOptions::default(),
            cookie_key: &cookie_key,
            languages: &["en-US", "fr-FR"],
        },
    )
    .map_err(|e| format!("failed to create Stitch profile: {e}"))?;

    // Allow audible autoplay for Lexis's own loopback UI so pressing Play or
    // auto-advancing to the next episode starts playback immediately after `/api/play`.
    let _ = profile.handle().apply_site_policies([SitePolicyUpdate {
        site: "127.0.0.1",
        policy: SitePolicy {
            autoplay: PolicyToggle::On,
            color_scheme: ColorScheme::Dark,
            ..SitePolicy::default()
        },
    }]);

    // Wire `POST /api/play` -> `stitch_profile_add_media_source` on this live profile.
    cfg.media
        .attach_stitch_profile(profile.handle().raw(), cfg.origin.clone());

    let (cw, ch) = window.content_size();
    let initial_state = ViewState {
        zoom_percent: tv_zoom_percent(cw),
        ..ViewState::new(cw as f32, ch as f32, window.backing_scale() as f32)
    };
    let (view, _) = ViewHandle::create_owned(&ViewConfig::new(
        profile.handle(),
        &cfg.launch_url,
        initial_state,
    ))
    .map_err(|e| format!("failed to create Stitch view: {e}"))?;

    if cfg.devtools {
        // A driven window is never made key (that would take the user's keyboard): Stitch takes
        // it as key, so the page gets focus once its view has the window's keys.
        stitch_embed::key_windows_for_tests(true);
        let mut url = stitch_embed::StitchText {
            text: std::ptr::null(),
            length: 0,
        };
        // SAFETY: no origin (only a client without a web origin is let in), a writable text
        // Stitch lends for the view's lifetime.
        let status = unsafe {
            stitch_embed::stitch_devtools_serve(view.handle().raw(), std::ptr::null(), 0, &mut url)
        };
        if status != stitch_embed::StitchStatus::Ok {
            return Err(format!("failed to serve DevTools: {status:?}"));
        }
        // SAFETY: Stitch filled `url` with a readable UTF-8 text.
        let url = unsafe { std::slice::from_raw_parts(url.text, url.length) };
        println!(
            "{}",
            serde_json::json!({ "devtools": String::from_utf8_lossy(url) })
        );
    }

    let child = window
        .mount_view(&view.handle(), Rect::new(0.0, 0.0, cw, ch))
        .map_err(|e| format!("failed to mount Stitch view in window: {e}"))?;

    let win_weak = Rc::downgrade(&window);
    let app_weak = Rc::downgrade(&app);
    let view_handle = view.handle();
    let store = Arc::clone(&cfg.store);
    window.on_event(move |ev| match ev {
        WindowEvent::Resize { width, height } => {
            if let Some(w) = win_weak.upgrade() {
                let _ = w.set_child_frame(child, Rect::new(0.0, 0.0, width, height));
            }
            let _ = view_handle.set_zoom(tv_zoom_percent(width) as f32 / 100.0);
        }
        WindowEvent::CloseRequested => {
            if let Some(a) = app_weak.upgrade() {
                a.stop();
            }
        }
        WindowEvent::Fullscreen(full) => {
            store.set(
                WINDOWED_KEY.to_string(),
                if full { vec![] } else { vec![1] },
            );
        }
        WindowEvent::Focus(_) => {}
    });

    // Settings opens the page's own, at #settings: a move within the page once it has its
    // document, else the launch's redirect carries it.
    let settings_url = format!("{}/#settings", cfg.origin);
    let settings = cfg.settings.clone();
    app.on_settings(move || {
        if settings.ask() {
            let _ = view_handle.navigate(Navigate::Load {
                url: &settings_url,
                replace: false,
            });
        }
    });

    let app_term = Rc::downgrade(&app);
    app.on_terminate(move || {
        if let Some(a) = app_term.upgrade() {
            a.stop();
        }
    });

    // a window opening full screen shows itself as it enters full screen, after the launch
    if !fullscreen {
        window.focus();
    }
    app.run();

    // Clean teardown order: detach media streams, drop view, profile, engine, window.
    cfg.media.detach_stitch_profile();
    let _ = window.unmount(child);
    drop(view);
    drop(profile);
    drop(engine);
    window.close();
    Ok(())
}

/// The page zoom that lays the UI out in a 1920-point wide TV frame at any window width, so the
/// page's viewport, rects and `vw` stay those of the TV whatever the window's size.
fn tv_zoom_percent(width: f64) -> u32 {
    ((width / 1920.0 * 100.0).round() as u32).clamp(25, 500)
}

/// The pages' environment: dark, and the system time zone a browser gives them.
fn page_environment(low_power: bool) -> Environment<'static> {
    Environment {
        dark: true,
        reduced_motion: false,
        increased_contrast: false,
        low_power,
        accent_rgba: 0,
        highlight_rgba: 0,
        inactive_highlight_rgba: 0,
        time_zone: "",
    }
}

/// Loads or generates the 32-byte key Stitch requires for persistent profile cookie storage.
fn load_or_create_cookie_key(profile_dir: &Path) -> Result<[u8; 32], String> {
    use std::io::Read;
    let path = profile_dir.join(".cookie-key");
    if let Ok(bytes) = std::fs::read(&path)
        && let Ok(key) = <[u8; 32]>::try_from(bytes.as_slice())
    {
        return Ok(key);
    }
    let mut key = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut key))
        .map_err(|e| format!("failed to generate Stitch profile cookie key: {e}"))?;
    std::fs::write(&path, key)
        .map_err(|e| format!("failed to save Stitch profile cookie key: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    #[test]
    fn pages_get_the_system_time_zone() {
        // Stitch reads `TZ` or /etc/localtime for an empty zone, as a browser does.
        assert_eq!(super::page_environment(false).time_zone, "");
    }

    #[test]
    fn the_window_shows_the_tv_frame_at_its_width() {
        assert_eq!(super::tv_zoom_percent(1920.0), 100);
        assert_eq!(super::tv_zoom_percent(1280.0), 67);
        assert_eq!(super::tv_zoom_percent(960.0), 50);
        assert_eq!(super::tv_zoom_percent(3840.0), 200);
        assert_eq!(super::tv_zoom_percent(100.0), 25);
    }
}
