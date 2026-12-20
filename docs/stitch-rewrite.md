# Lexis on Stitch (macOS)

This branch adds a cross-cutting native macOS host (`app/`) and Svelte 5 + TypeScript interface (`ui/`) powered by `lexis-core` and the Stitch engine.

## Architecture

- **`core/` (`lexis-core`)**: Rust core owning SQLite indexing, local, Plex and Jellyfin/Emby sources, TMDB metadata, on-device embeddings, Tonight/Duo/Ask recommendations, watch history, and `LexisStream`.
- **`app/` (`lexis-app`)**: Pure-Rust Stitch host binary (`lexis`) hosting:
  - The native window loads its assets and API from a private HTTPS origin on the Stitch profile. It needs no HTTP listener, session token, launch redirect or login cookie.
  - The native origin stays stable for the same absolute profile path and cookie key. Moving the profile or rotating its key gives the UI a new local storage area. Memory profiles get a fresh origin each time.
  - Only a host without a Stitch profile can read playback bytes via the authenticated range endpoint. The native UI uses the opaque media source and retains access to playback statistics.
  - `--headless-api`, `--dev-origin` or an explicit `--port` selects the development server on `127.0.0.1`. It validates `Host` and `Origin` and requires a per-launch 128-bit session token for API access.
  - Static SPA hosting for `ui/dist` (automatically picked up when present, or passed via `--ui-dir`).
  - Zero-leak playback bridge (`StitchMediaSource`): `POST /api/play` opens `LexisStream` inside Rust, registers an opaque `stitch-source:` AppSource on the live Stitch `ProfileHandle`, discovers sibling `.srt`/`.vtt`/`.ass`/`.ssa` sidecar subtitles inside the local media root (bounded to 4 MiB, converted on the fly to WebVTT at `GET /api/subtitles/:session_id/:idx`), reads MKV (SeekHead + Chapters) and MP4 (`chpl`) chapters with a few bounded reads, and pauses background scans/artwork passes until `POST /api/stop`.
- **`ui/` (`lexis-ui`)**: Minimal Svelte 5 + TypeScript + Vite frontend with semantic CSS tokens mirroring `tv/Sources/App/Theme.swift`, full EN/FR catalog matching `tv/Sources/App/Catalog.swift`, 10-foot spatial keyboard navigation, and zero idle timers.

## Screens

- **Home**: Ambient hero banner, evening review prompt, Continue Watching landscape rail with progress & dismiss, My List, and personalized recommendation rows (plus row expansion).
- **Tonight**: Tonight Trio with Solo/Together/time-window/mood controls, This-or-That duel picker, and Duo watch-together voting with guest profiles.
- **Library**: Filter by All / Movies / Series, sort by Title / Year / Recently Added, filter by Genre / Unwatched / 4K, and A-Z letter jump.
- **Search & Ask**: Live search (`/api/search`) and natural-language Ask (`/api/ask`) with quick ideas and interactive removable filter chips.
- **Title Detail & Person**: Backdrop scrim, compressed display title, metadata & codec badges, recommendation evidence, Loved/Liked/Neutral/Not for Me verdicts, file versions, Cast & Crew (navigating to Person credits), Seasons & Episodes, and Related titles.
- **Taste & Stats**: Taste profile facets with mute/unmute, avoided genres, taste ledger, and 7/30/90-day recommendation proposal stats.
- **Settings**: Local folders, Plex PIN link flow & server selection, Jellyfin/Emby sign-in (password, or API key plus username; the token stays in Rust and media plays direct by HTTP Range), manual scan status, TMDB key, on-device embeddings pass, Step-Aside reach & Tonight passes, live EN/FR language switch, and Stitch/codec diagnostics.
- **Player**: Full-viewport `<video>` bound directly to the Stitch `AppSource` URL, external sidecar `.srt`/`.vtt`/`.ass` `<track>` rendering alongside embedded tracks, chapter marks on the seek bar and a chapters menu, live subtitle offset (-10 s to +10 s), subtitle size and style, playback speed 0.5x to 2x, Fit / Fill / Stretch, audio and subtitle language remembered in the host prefs, auto-hiding glass transport HUD with subtle shortcut hints, Skip Intro/Recap/Credits pill, Audio & Subtitle track menus, Up Next episode countdown, and `I` diagnostics overlay (resolution, frames and dropped frames, buffer ahead, stream MB/s sampled only while open, chapter). Focus returns to the exact card when leaving the player or a pushed screen.

## Keyboard Shortcuts

- **Navigation**: `ArrowLeft` / `ArrowRight` / `ArrowUp` / `ArrowDown`, `Enter`, `Escape` or `Backspace` (back)
- **Player**: `Space` / `K` (play/pause), `ArrowLeft` / `ArrowRight` (±10s), `J` / `L` (±30s), `ArrowUp` / `ArrowDown` (volume ±10%), `M` (mute), `F` (fullscreen), `C` (cycle subtitles), `A` (cycle audio), `S` (skip intro/recap/credits when active), `[` / `]` (previous / next chapter), `G` / `H` (subtitles 0.1 s earlier / later), `Z` (Fit / Fill / Stretch), `I` (playback diagnostics HUD), `Escape` / `Backspace` (close menu or stop & return)

## Build & Run

Use a detached Stitch checkout beside the Lexis repository. Both the SDK and
the patched crates come from that checkout. Set `STITCH_ARCHIVES_ROOT` to
the directory containing the pinned archives if it differs from
`$HOME/Projects/stitch-build/archives`. From the Lexis repository root, run

```bash
rev=$(awk -F'"' '/^rev = / {print $2}' app/Cargo.toml)
git -C ../Stitch worktree add --detach "$PWD/../stitch-engine-ref" "$rev"

runtime_tmp=$TMPDIR
build_root="$HOME/Projects/stitch-build/lexis-local"
export CARGO_TARGET_DIR="$build_root/target"
export CARGO_INCREMENTAL=0
export TMPDIR="$build_root/tmp/"
export npm_config_cache="$build_root/npm-cache"
mkdir -p "$TMPDIR"

# 1. Build the Svelte 5 UI
cd ui
npm ci
npm run check && npm test && npm run build

# 2. Build and test the Rust host + core
cd ..
source scripts/stitch-env.sh
cargo test --workspace
cargo build --locked -p lexis-app --bin lexis
(cd ../stitch-engine-ref && cargo build --locked -p stitch-media -p stitch-rtc -p stitch-gpu)

# 3. Launch native Stitch window (supports --jitless for V8 interpreter-only mode).
# Note: keep the default system TMPDIR at runtime so macOS Seatbelt allows Stitch helper IPC;
# keep --data-dir, --media-dir, --ui-dir, and CARGO_TARGET_DIR on your build volume.
TMPDIR="$runtime_tmp" "$CARGO_TARGET_DIR/debug/lexis" \
  --data-dir "$build_root/data" \
  --ui-dir "$PWD/ui/dist" \
  --stitch-bin-dir "$CARGO_TARGET_DIR/debug" \
  --media-dir /path/to/your/media \
  --jitless
```

## Runtime Verification (macOS Apple Silicon, 120Hz Display, Stitch `271a1fe48b`)

100-title synthetic library + 4K HDR MP4 (`hdr24.mp4`) + 4K MKV HEVC (`film23976.mkv`) + sidecar `.srt`/`.vtt` subtitles via `stitch-source:` AppSource:

| Metric | JIT | `--jitless` |
| --- | --- | --- |
| Home ready (scan + hero + cards) | 24.9 ms | 60.3 ms |
| 100-card Library spatial nav (60 keys, 61 distinct cards; p50 / p95 / p99 / max) | 8.9 / 9.2 / 9.3 / 9.3 ms (119.6 FPS) | 8.6 / 11.0 / 14.5 / 17.1 ms (116.3 FPS) |
| 4K HDR MP4 (`3840x2160`) `stitch-source:` ready / 2.5s active playback | 203.9 ms / 100 frames, 0 dropped (`t=2.47s`, unmuted) | 148.2 ms / 110 frames, 0 dropped (`t=2.36s`, unmuted) |
| 4K MKV HEVC (`3840x2160`) `stitch-source:` ready / 2.5s active playback | 20.8 ms / 104 frames, 0 dropped (`t=2.49s`, unmuted) | 21.0 ms / 104 frames, 0 dropped (`t=2.50s`, unmuted) |
| Sidecar `.srt`/`.vtt` tracks (`textTracks` + `C` toggle + live `activeCues`) | 1 (HDR) / 2 (MKV), `showing=1`, `activeCues=1` | 1 (HDR) / 2 (MKV), `showing=1`, `activeCues=1` |
| `POST /api/stop` + JS runtime errors + `?token=` stripped | 200 `{stopped:true}` / 0 / yes | 200 `{stopped:true}` / 0 / yes |
