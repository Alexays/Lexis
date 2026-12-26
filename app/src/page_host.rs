//! Lexis in one Stitch page of this process, full window: the host of a system that lets an
//! application start no other, as tvOS.

use crate::api::AppContext;
use crate::media_bridge::Host;
use crate::server::app_handler;
use std::path::PathBuf;
use std::sync::Arc;
use stitch_sdk::window::{ActivationPolicy, Rect, Window, WindowApp, WindowConfig};
use stitch_sdk::{Context, Size};

/// Runs the window until the user leaves it.
pub fn run(ctx: Arc<AppContext>, ui_dir: Option<PathBuf>, devtools: bool) -> Result<(), String> {
    let failed = |what: &'static str| move |e: stitch_sdk::Error| format!("{what}: {e}");
    let app = WindowApp::new(ActivationPolicy::Regular).map_err(failed("no application"))?;
    let window = Window::new(&WindowConfig {
        title: "Lexis".to_string(),
        width: 1920.0,
        height: 1080.0,
        ..WindowConfig::default()
    })
    .map_err(failed("no window"))?;
    let (width, height) = window.content_size();
    let size = Size {
        width: width as u32,
        height: height as u32,
        scale: window.backing_scale() as f32,
    };
    let languages = WindowApp::languages();
    let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
    let engine = Context::new().map_err(failed("no Stitch context"))?;
    let page = engine
        .load_app(&[], &languages, size, app_handler(ctx.clone(), ui_dir))
        .map_err(failed("the page did not load"))?;
    window
        .mount_ui_page(&page.ui_handle(), Rect::new(0.0, 0.0, width, height))
        .map_err(failed("the page did not show"))?;
    ctx.media.attach(Host::Page(page.raw()));
    #[cfg(not(target_os = "tvos"))]
    if devtools {
        crate::stitch_host::serve_devtools(page.raw())?;
    }
    #[cfg(target_os = "tvos")]
    let _ = devtools;
    window.focus();
    app.run();
    Ok(())
}
