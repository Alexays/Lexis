use lexis_app::api::{AppContext, spawn_background_scan};
use lexis_app::media_bridge::MediaRegistry;
use lexis_app::server::{LoopbackServer, ServerConfig};
use lexis_app::store::{FileHostStore, default_data_dir};
use lexis_core::api::LexisCore;
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

struct CliArgs {
    data_dir: PathBuf,
    ui_dir: Option<PathBuf>,
    media_dir: Option<PathBuf>,
    stitch_bin_dir: Option<PathBuf>,
    dev_origin: Option<String>,
    port: u16,
    jitless: bool,
    headless_api: bool,
    devtools: bool,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut data_dir = default_data_dir();
    let mut ui_dir: Option<PathBuf> = None;
    let mut media_dir: Option<PathBuf> = None;
    let mut stitch_bin_dir: Option<PathBuf> = None;
    let mut dev_origin: Option<String> = None;
    let mut port: u16 = 0;
    let mut jitless = matches!(
        std::env::var("STITCH_ENGINE_JITLESS").as_deref(),
        Ok("1" | "true" | "TRUE" | "yes")
    );
    let mut headless_api = false;
    let mut devtools = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                let v = args.next().ok_or("--data-dir requires a path")?;
                data_dir = PathBuf::from(v);
            }
            "--ui-dir" => {
                let v = args.next().ok_or("--ui-dir requires a path")?;
                ui_dir = Some(PathBuf::from(v));
            }
            "--media-dir" => {
                let v = args.next().ok_or("--media-dir requires a path")?;
                media_dir = Some(PathBuf::from(v));
            }
            "--stitch-bin-dir" => {
                let v = args.next().ok_or("--stitch-bin-dir requires a path")?;
                stitch_bin_dir = Some(PathBuf::from(v));
            }
            "--dev-origin" => {
                let v = args.next().ok_or("--dev-origin requires a URL")?;
                dev_origin = Some(v);
            }
            "--port" => {
                let v = args.next().ok_or("--port requires a port number")?;
                port = v
                    .parse::<u16>()
                    .map_err(|_| format!("invalid --port value: {v}"))?;
            }
            "--jitless" => jitless = true,
            "--headless-api" => headless_api = true,
            "--devtools" => devtools = true,
            "--help" | "-h" => {
                println!(
                    "Usage: lexis [OPTIONS]\n\
                     \n\
                     Options:\n\
                       --data-dir <dir>        Application data & index directory\n\
                       --ui-dir <dir>          Built UI dist directory (default: ./ui/dist if present)\n\
                       --media-dir <dir>       Auto-register a local media folder on startup\n\
                       --stitch-bin-dir <dir>  Directory holding stitch-{{helper,media,rtc,gpu}}\n\
                       --port <port>           Loopback HTTP port (0 = ephemeral)\n\
                       --dev-origin <origin>   Extra allowed CORS origin for UI dev server\n\
                       --jitless               Run Stitch V8 in interpreter-only mode\n\
                       --headless-api          Run loopback API only without opening a window\n\
                       --devtools              Serve the page to a DevTools client (URL on stdout), window taken as key\n"
                );
                std::process::exit(0);
            }
            // the process serial number an older Finder passes to an app it launches
            other if other.starts_with("-psn_") => {}
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    if ui_dir.is_none() {
        // the app bundle's Contents/Resources/ui, then a source tree's build
        let bundled = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.parent()?.join("Resources/ui")));
        ui_dir = bundled
            .into_iter()
            .chain([PathBuf::from("ui/dist")])
            .find(|dir| dir.is_dir());
    }

    Ok(CliArgs {
        data_dir,
        ui_dir,
        media_dir,
        stitch_bin_dir,
        dev_origin,
        port,
        jitless,
        headless_api,
        devtools,
    })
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

#[cfg(feature = "stitch")]
#[global_allocator]
static ALLOCATOR: stitch_sys::allocator::Allocator = stitch_sys::allocator::Allocator;

fn main() -> std::process::ExitCode {
    // This executable is also its engine's page helper, started under that name.
    #[cfg(feature = "stitch")]
    if let Some(code) = stitch_helper::main() {
        return code;
    }
    if let Err(err) = run_main() {
        eprintln!("lexis: {err}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

fn run_main() -> Result<(), String> {
    let cli = parse_args()?;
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
        spawn_background_scan(Arc::clone(&core), false);
    }

    let media = Arc::new(MediaRegistry::new());
    let ctx = Arc::new(AppContext {
        core: Arc::clone(&core),
        store: Arc::clone(&store),
        media: Arc::clone(&media),
        jitless: cli.jitless,
    });

    let server = LoopbackServer::start(
        ctx,
        ServerConfig {
            port: cli.port,
            ui_dir: cli.ui_dir,
            dev_origin: cli.dev_origin,
        },
    )?;

    if cli.headless_api {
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

    #[cfg(feature = "stitch")]
    {
        let res = lexis_app::stitch_host::run(lexis_app::stitch_host::StitchLaunchConfig {
            launch_url: server.launch_url(),
            origin: server.origin.clone(),
            profile_dir: cli.data_dir.join("stitch-profile"),
            stitch_bin_dir: cli.stitch_bin_dir,
            jitless: cli.jitless,
            devtools: cli.devtools,
            media,
            store,
            settings: server.settings.clone(),
        });
        server.stop();
        res
    }

    #[cfg(not(feature = "stitch"))]
    {
        server.stop();
        Err(
            "built without `stitch` feature; pass --headless-api or rebuild with default features"
                .to_string(),
        )
    }
}
