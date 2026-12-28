//! The command line, and what it starts.

use crate::api::AppContext;
use crate::media_bridge::MediaRegistry;
use crate::server::{LoopbackServer, ServerConfig};
use crate::store::{FileHostStore, default_data_dir};
use lexis_core::api::LexisCore;
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Default)]
struct CliArgs {
    data_dir: PathBuf,
    ui_dir: Option<PathBuf>,
    media_dir: Option<PathBuf>,
    stitch_bin_dir: Option<PathBuf>,
    dev_origin: Option<String>,
    port: Option<u16>,
    jitless: bool,
    headless_api: bool,
    devtools: bool,
    in_process: bool,
}

#[cfg(not(target_os = "android"))]
fn arguments() -> Vec<String> {
    std::env::args().skip(1).collect()
}

/// An Android application has no arguments: `adb shell setprop debug.lexis.args` gives some.
#[cfg(target_os = "android")]
fn arguments() -> Vec<String> {
    let mut value = [0_u8; 92];
    // SAFETY: a name that ends and the room the system asks for.
    unsafe { libc::__system_property_get(c"debug.lexis.args".as_ptr(), value.as_mut_ptr().cast()) };
    let text = String::from_utf8_lossy(&value);
    let text = text.split('\0').next().unwrap_or_default();
    text.split_whitespace().map(str::to_owned).collect()
}

fn parse_args() -> Result<CliArgs, String> {
    let mut cli = CliArgs {
        data_dir: default_data_dir(),
        jitless: matches!(
            std::env::var("STITCH_ENGINE_JITLESS").as_deref(),
            Ok("1" | "true" | "TRUE" | "yes")
        ),
        ..Default::default()
    };

    let mut args = arguments().into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                let v = args.next().ok_or("--data-dir requires a path")?;
                cli.data_dir = PathBuf::from(v);
            }
            "--ui-dir" => {
                let v = args.next().ok_or("--ui-dir requires a path")?;
                cli.ui_dir = Some(PathBuf::from(v));
            }
            "--media-dir" => {
                let v = args.next().ok_or("--media-dir requires a path")?;
                cli.media_dir = Some(PathBuf::from(v));
            }
            "--stitch-bin-dir" => {
                let v = args.next().ok_or("--stitch-bin-dir requires a path")?;
                cli.stitch_bin_dir = Some(PathBuf::from(v));
            }
            "--dev-origin" => {
                let v = args.next().ok_or("--dev-origin requires a URL")?;
                cli.dev_origin = Some(v);
            }
            "--port" => {
                let v = args.next().ok_or("--port requires a port number")?;
                cli.port = Some(
                    v.parse::<u16>()
                        .map_err(|_| format!("invalid --port value: {v}"))?,
                );
            }
            "--jitless" => cli.jitless = true,
            "--headless-api" => cli.headless_api = true,
            "--devtools" => cli.devtools = true,
            "--in-process" => cli.in_process = true,
            "--help" | "-h" => {
                println!(
                    "Usage: lexis [OPTIONS]\n\
                     \n\
                     Options:\n\
                       --data-dir <dir>        Application data & index directory\n\
                       --ui-dir <dir>          Built UI dist directory (default: ./ui/dist if present)\n\
                       --media-dir <dir>       Auto-register a local media folder on startup\n\
                       --stitch-bin-dir <dir>  Directory holding stitch-{{media,rtc,gpu}}\n\
                       --port <port>           Use loopback HTTP on this port (0 = ephemeral)\n\
                       --dev-origin <origin>   Extra allowed CORS origin for UI dev server\n\
                       --jitless               Interpret the page's scripts only, making no machine code\n\
                       --headless-api          Run loopback API only without opening a window\n\
                       --devtools              Serve the page to a DevTools client (URL on stdout), window taken as key\n\
                       --in-process            Run the page in this process, as on tvOS\n"
                );
                std::process::exit(0);
            }
            // the process serial number an older Finder passes to an app it launches
            other if other.starts_with("-psn_") => {}
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    if cli.ui_dir.is_none() {
        // the app bundle's Contents/Resources/ui, its ui on tvOS and Android, then a source tree's build
        #[cfg(target_os = "android")]
        let bundled = Some(stitch_sdk::window::resources().join("ui"));
        #[cfg(not(target_os = "android"))]
        let bundled = std::env::current_exe().ok().and_then(|exe| {
            Some(if cfg!(target_os = "tvos") {
                exe.parent()?.join("ui")
            } else {
                exe.parent()?.parent()?.join("Resources/ui")
            })
        });
        cli.ui_dir = bundled
            .into_iter()
            .chain([PathBuf::from("ui/dist")])
            .find(|dir| dir.is_dir());
    }

    Ok(cli)
}

fn ensure_media_dir_source(core: &LexisCore, media_dir: &PathBuf) -> Result<(), String> {
    let canonical = std::fs::canonicalize(media_dir)
        .unwrap_or_else(|_| media_dir.clone())
        .to_string_lossy()
        .into_owned();
    let already_exists = core
        .list_sources()
        .iter()
        .any(|s| s.module == "local" && s.detail == canonical);
    if !already_exists {
        let mut values = HashMap::new();
        values.insert("root".to_string(), canonical);
        core.add_source("local".to_string(), values)
            .map_err(|e| format!("failed to register --media-dir: {e}"))?;
    }
    Ok(())
}

/// Runs the application its arguments ask for.
pub fn run() -> Result<(), String> {
    let mut cli = parse_args()?;
    std::fs::create_dir_all(&cli.data_dir)
        .map_err(|e| format!("failed to create data dir: {e}"))?;

    let store = Arc::new(
        FileHostStore::open(&cli.data_dir)
            .map_err(|e| format!("failed to open host store: {e}"))?,
    );
    let cache_dir = cli.data_dir.join("cache");
    let core = LexisCore::new(cache_dir.to_string_lossy().into_owned(), store.clone())
        .map_err(|e| format!("failed to initialize LexisCore: {e}"))?;

    if let Some(media_dir) = &cli.media_dir {
        ensure_media_dir_source(&core, media_dir)?;
    }

    // Warm remote sources and refresh library index off the UI thread.
    core.keep_sources_warm();
    if !core.list_sources().is_empty() {
        core.scan_and_start_pass(false);
    }

    let ctx = Arc::new(AppContext {
        core,
        store,
        media: Arc::new(MediaRegistry::new()),
        jitless: cli.jitless,
        asked: Default::default(),
    });
    let server = if cli.headless_api || cli.port.is_some() || cli.dev_origin.is_some() {
        Some(LoopbackServer::start(
            ctx.clone(),
            ServerConfig {
                port: cli.port.unwrap_or_default(),
                ui_dir: cli.ui_dir.take(),
                dev_origin: cli.dev_origin,
            },
        )?)
    } else {
        None
    };

    if cli.headless_api {
        let server = server.expect("headless API has a loopback server");
        println!(
            "{}",
            json!({
                "mode": "headless_api",
                "port": server.port,
                "origin": server.origin,
                "token": server.token,
                "url": server.launch_url(),
                "jitless": cli.jitless,
            })
        );
        // Park cleanly without polling until the process is terminated.
        loop {
            std::thread::park();
        }
    }

    // tvOS and Android start no process.
    #[cfg(feature = "stitch")]
    if cli.in_process || cfg!(one_process) {
        return crate::page_host::run(ctx, cli.ui_dir, cli.devtools);
    }

    #[cfg(all(feature = "stitch", not(one_process)))]
    {
        crate::stitch_host::run(crate::stitch_host::StitchLaunchConfig {
            ctx,
            server,
            ui_dir: cli.ui_dir,
            profile_dir: cli.data_dir.join("stitch-profile"),
            stitch_bin_dir: cli.stitch_bin_dir,
            devtools: cli.devtools,
        })
    }

    #[cfg(not(all(feature = "stitch", not(one_process))))]
    {
        Err(
            "built without `stitch` feature; pass --headless-api or rebuild with default features"
                .to_string(),
        )
    }
}
