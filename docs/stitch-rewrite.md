# Lexis on Stitch (macOS)

This branch adds a cross-cutting native macOS host (`app/`) and Svelte 5 + TypeScript interface (`ui/`) powered by `lexis-core` and the Stitch engine.

## Architecture

- **`core/` (`lexis-core`)**: Unchanged Rust core owning SQLite indexing, local & Plex sources, TMDB metadata, on-device embeddings, Tonight/Duo/Ask recommendations, watch history, and `LexisStream`.
- **`app/` (`lexis-app`)**: Pure-Rust Stitch host binary (`lexis`) hosting:
  - Authenticated loopback HTTP/1.1 API (`127.0.0.1:<port>`) with strict `Host`/`Origin` validation and a per-launch 128-bit session token (`Authorization: Bearer <token>`).
  - Static SPA hosting for `ui/dist` (automatically picked up when present, or passed via `--ui-dir`).
  - Zero-leak playback bridge (`StitchMediaSource`): `POST /api/play` opens `LexisStream` inside Rust, registers an opaque `stitch-source:` AppSource on the live Stitch `ProfileHandle`, and pauses background scans/artwork passes until `POST /api/stop`.
- **`ui/` (`lexis-ui`)**: Minimal Svelte 5 + TypeScript + Vite frontend with semantic CSS tokens mirroring `tv/Sources/App/Theme.swift`, full EN/FR catalog matching `tv/Sources/App/Catalog.swift`, 10-foot spatial keyboard navigation, and zero idle timers.

## Screens

- **Home**: Ambient hero banner, evening review prompt, Continue Watching landscape rail with progress & dismiss, My List, and personalized recommendation rows (plus row expansion).
- **Tonight**: Tonight Trio with Solo/Together/time-window/mood controls, This-or-That duel picker, and Duo watch-together voting with guest profiles.
- **Library**: Filter by All / Movies / Series, sort by Title / Year / Recently Added, filter by Genre / Unwatched / 4K, and A-Z letter jump.
- **Search & Ask**: Live search (`/api/search`) and natural-language Ask (`/api/ask`) with quick ideas and interactive removable filter chips.
- **Title Detail & Person**: Backdrop scrim, compressed display title, metadata & codec badges, recommendation evidence, Loved/Liked/Neutral/Not for Me verdicts, file versions, Cast & Crew (navigating to Person credits), Seasons & Episodes, and Related titles.
- **Taste & Stats**: Taste profile facets with mute/unmute, avoided genres, taste ledger, and 7/30/90-day recommendation proposal stats.
- **Settings**: Local folders, Plex PIN link flow & server selection, manual scan status, TMDB key, on-device embeddings pass, Step-Aside reach & Tonight passes, live EN/FR language switch, and Stitch/codec diagnostics.
- **Player**: Full-viewport `<video>` bound directly to the Stitch `AppSource` URL, auto-hiding glass transport HUD, Skip Intro/Recap/Credits pill, Audio & Subtitle track menus, Up Next episode countdown, and `I` diagnostics overlay (`getVideoPlaybackQuality()`).

## Keyboard Shortcuts

- **Navigation**: `ArrowLeft` / `ArrowRight` / `ArrowUp` / `ArrowDown`, `Enter`, `Escape` or `Backspace` (back)
- **Player**: `Space` / `K` (play/pause), `ArrowLeft` / `ArrowRight` (±10s), `F` (fullscreen), `M` (mute), `I` (playback diagnostics HUD), `Escape` (exit player)

## Build & Run

Keep build outputs and caches on your build volume:

```bash
export CARGO_TARGET_DIR=/Volumes/PSSD/stitch.noindex/target-Lexis-stitch
export TMPDIR=/Volumes/PSSD/stitch.noindex/tmp/Lexis-stitch
export npm_config_cache=/Volumes/PSSD/stitch.noindex/scratch/lexis-npm-cache

# 1. Build the Svelte 5 UI
cd ui
npm install
npm run check && npm test && npm run build

# 2. Build and test the Rust host + core
cd ..
source scripts/stitch-env.sh
cargo test --workspace
cargo build -p lexis-app --bin lexis

# 3. Launch native Stitch window (supports --jitless for V8 interpreter-only mode)
"$CARGO_TARGET_DIR/debug/lexis" \
  --ui-dir "$PWD/ui/dist" \
  --stitch-bin-dir /Volumes/PSSD/stitch.noindex/target-Stitch-extland/debug \
  --media-dir /path/to/your/media \
  --jitless
```

## Runtime Verification (macOS Apple Silicon, 120Hz Display, 4K60 MP4 via Stitch AppSource)

| Metric | JIT | `--jitless` |
| --- | --- | --- |
| Home ready (scan + hero + cards) | 62.1 ms | 61.1 ms |
| UI `rAF` 60-frame cadence (median / p95 / max) | 8.40 / 8.90 / 11.60 ms | 8.40 / 8.70 / 8.80 ms |
| 4K60 (`3840x2160`) `stitch-source:` time to ready | 122.2 ms | 122.2 ms |
| Dropped video frames (3s active 4K60 playback) | 0 | 0 |
| JS runtime errors / session token stripped | 0 / yes | 0 / yes |
