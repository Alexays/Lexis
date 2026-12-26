//! Pure-Rust native macOS Stitch window host (`stitch-sdk`).
//!
//! The standard window gets its UI and API from its own Stitch profile.
//! An explicit development server uses the same media registry.

use crate::api::AppContext;
use crate::server::{LoopbackServer, app_handler};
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
    pub ctx: Arc<AppContext>,
    pub server: Option<LoopbackServer>,
    pub ui_dir: Option<PathBuf>,
    pub profile_dir: PathBuf,
    pub stitch_bin_dir: Option<PathBuf>,
    pub devtools: bool,
}

/// The four Stitch sandboxed programs: the helper is this executable (see `main`).
#[derive(Debug, Clone)]
pub struct HelperBinaries {
    pub helper: PathBuf,
    pub media: PathBuf,
    pub rtc: PathBuf,
    pub gpu: PathBuf,
}

/// Use a single build for all three programs. An incomplete override must fail closed.
pub fn locate_helpers(explicit_dir: Option<&Path>) -> Result<HelperBinaries, String> {
    let helper = std::env::current_exe().map_err(|e| format!("this executable's path: {e}"))?;
    let dir = explicit_dir
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("STITCH_BIN_DIR").map(PathBuf::from))
        .or_else(|| helper.parent().map(Path::to_path_buf))
        .filter(|dir| !dir.as_os_str().is_empty())
        .ok_or("missing executable directory")?;
    let program = |name| {
        let path = dir.join(name);
        path.is_file().then_some(path).ok_or_else(|| {
            format!("missing {name} in the selected Stitch build, check --stitch-bin-dir or STITCH_BIN_DIR")
        })
    };
    Ok(HelperBinaries {
        helper,
        media: program("stitch-media")?,
        rtc: program("stitch-rtc")?,
        gpu: program("stitch-gpu")?,
    })
}

/// Runs the native Stitch macOS window on the main thread until the user quits
/// or closes the window.
pub fn run(cfg: StitchLaunchConfig) -> Result<(), String> {
    let helpers = locate_helpers(cfg.stitch_bin_dir.as_deref())?;
    let jitless = cfg.ctx.jitless;

    let app = Rc::new(
        WindowApp::new(ActivationPolicy::Regular)
            .map_err(|e| format!("failed to initialize macOS WindowApp: {e}"))?,
    );

    let fullscreen = cfg.ctx.store.get(WINDOWED_KEY.to_string()).is_none();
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
            frame: None,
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

    let (origin, launch_url, settings) = if let Some(server) = &cfg.server {
        (
            server.origin.clone(),
            server.launch_url(),
            Some(server.settings.clone()),
        )
    } else {
        let origin = profile
            .handle()
            .serve_app(app_handler(cfg.ctx.clone(), cfg.ui_dir))
            .map_err(|e| format!("failed to serve Lexis on the Stitch profile: {e}"))?;
        let url = format!("{origin}/");
        (origin, url, None)
    };
    let _ = profile.handle().apply_site_policies([SitePolicyUpdate {
        site: origin.strip_prefix("https://").unwrap_or("127.0.0.1"),
        policy: SitePolicy {
            autoplay: PolicyToggle::On,
            color_scheme: ColorScheme::Dark,
            ..SitePolicy::default()
        },
    }]);

    // Wire `POST /api/play` -> `stitch_profile_add_media_source` on this live profile.
    cfg.ctx.media.attach(crate::media_bridge::Host::Profile(
        profile.handle().raw(),
        origin.clone(),
    ));

    let (cw, ch) = window.content_size();
    let initial_state = ViewState {
        zoom_percent: tv_zoom_percent(cw),
        ..ViewState::new(cw as f32, ch as f32, window.backing_scale() as f32)
    };
    let (view, _) = ViewHandle::create_owned(&ViewConfig::new(
        profile.handle(),
        &launch_url,
        initial_state,
    ))
    .map_err(|e| format!("failed to create Stitch view: {e}"))?;

    if cfg.devtools {
        serve_devtools(view.handle().raw())?;
    }

    let child = window
        .mount_view(&view.handle(), Rect::new(0.0, 0.0, cw, ch))
        .map_err(|e| format!("failed to mount Stitch view in window: {e}"))?;

    let win_weak = Rc::downgrade(&window);
    let app_weak = Rc::downgrade(&app);
    let view_handle = view.handle();
    let store = Arc::clone(&cfg.ctx.store);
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

    // Only the development server has a pending cookie exchange to preserve.
    let settings_url = format!("{origin}/#settings");
    app.on_settings(move || {
        if settings.as_ref().is_none_or(|request| request.ask()) {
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
    cfg.ctx.media.detach();
    let _ = window.unmount(child);
    drop(view);
    drop(profile);
    drop(engine);
    window.close();
    Ok(())
}

/// Serves the page or view to a DevTools client, whose URL goes to stdout.
pub(crate) fn serve_devtools(page: u64) -> Result<(), String> {
    // A driven window is never made key (that would take the user's keyboard): Stitch takes
    // it as key, so the page gets focus once its view has the window's keys.
    stitch_embed::key_windows_for_tests(true);
    let mut url = stitch_embed::StitchText {
        text: std::ptr::null(),
        length: 0,
    };
    // SAFETY: no origin (only a client without a web origin is let in), a writable text
    // Stitch lends for the view's lifetime.
    let status =
        unsafe { stitch_embed::stitch_devtools_serve(page, std::ptr::null(), 0, &mut url) };
    if status != stitch_embed::StitchStatus::Ok {
        return Err(format!("failed to serve DevTools: {status:?}"));
    }
    // SAFETY: Stitch filled `url` with a readable UTF-8 text.
    let url = unsafe { std::slice::from_raw_parts(url.text, url.length) };
    println!(
        "{}",
        serde_json::json!({ "devtools": String::from_utf8_lossy(url) })
    );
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
    fn an_incomplete_helper_directory_never_falls_back_to_another_build() {
        assert_eq!(
            super::locate_helpers(Some(std::path::Path::new(""))).unwrap_err(),
            "missing executable directory"
        );
        let dir = tempfile::tempdir().unwrap();
        for name in ["stitch-media", "stitch-rtc"] {
            std::fs::write(dir.path().join(name), []).unwrap();
        }
        let locate = || super::locate_helpers(Some(dir.path()));
        assert!(locate().unwrap_err().contains("missing stitch-gpu"));
        let gpu = dir.path().join("stitch-gpu");
        std::fs::write(&gpu, []).unwrap();
        assert_eq!(locate().unwrap().gpu, gpu);
    }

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
