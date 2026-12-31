//! Lexis in one Stitch page of this process, full window: the host of a system that lets an
//! application start no other, as iOS and tvOS.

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
        insets: window.safe_area(),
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
    if devtools {
        serve_devtools(page.raw())?;
    }
    #[cfg(target_os = "tvos")]
    crate::shelf::attach(&app, &window, page.ui_handle(), ctx);
    window.focus();
    app.run();
    Ok(())
}

/// Serves the page or view to a DevTools client, whose URL goes to stdout.
pub(crate) fn serve_devtools(page: u64) -> Result<(), String> {
    // A driven window is never made key (that would take the user's keyboard): Stitch takes
    // it as key, so the page gets focus once its view has the window's keys.
    #[cfg(target_os = "macos")]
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
    #[cfg(any(target_os = "ios", target_os = "tvos"))]
    relay_devtools(&String::from_utf8_lossy(url))?;
    println!(
        "{}",
        serde_json::json!({ "devtools": String::from_utf8_lossy(url) })
    );
    Ok(())
}

/// Lets the Mac that launched the app with `--devtools` in: the endpoint is on the device's own
/// loopback. Its path still holds a random token.
#[cfg(any(target_os = "ios", target_os = "tvos"))]
fn relay_devtools(url: &str) -> Result<(), String> {
    use std::net::{TcpListener, TcpStream};
    let endpoint = (url
        .split_once("ws=")
        .and_then(|(_, at)| at.split('/').next()))
    .ok_or("no DevTools address")?
    .to_owned();
    let port: u16 = (endpoint
        .rsplit(':')
        .next()
        .and_then(|port| port.parse().ok()))
    .ok_or("no DevTools port")?;
    let outside = TcpListener::bind(("::", port + 1)).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        for client in outside.incoming().flatten() {
            let Ok(served) = TcpStream::connect(&endpoint) else {
                continue;
            };
            let pairs = [
                (client.try_clone(), served.try_clone()),
                (Ok(served), Ok(client)),
            ];
            for (from, to) in pairs {
                if let (Ok(mut from), Ok(mut to)) = (from, to) {
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from, &mut to);
                        let _ = to.shutdown(std::net::Shutdown::Both);
                    });
                }
            }
        }
    });
    Ok(())
}
