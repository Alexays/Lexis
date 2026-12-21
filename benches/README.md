# Lexis playback measurements

## Frame accuracy after a seek on macOS

Build [the app and UI](../docs/stitch-rewrite.md#build--run) with the matching
Stitch helper programs. Use Node 22.4+ and FFmpeg with libx264. Run from the
repository root with a visible window, the system runtime temporary directory
and a fresh output directory for each run. Keep the playback window
visible from the Play click through the final sample. Hidden pages can
advance without frame callbacks. The driver invalidates the run and
records `visibleThroughout: false` in `partial.json` if it detects that
the window was hidden, even if it becomes visible again.

```sh
bin="$CARGO_TARGET_DIR/debug/lexis"
out=/Volumes/PSSD/stitch.noindex/scratch
node benches/seek.mjs "$bin" ui/dist "$out/paused-01" paused
node benches/seek.mjs "$bin" ui/dist "$out/playing-01" playing
node benches/seek.mjs "$bin" ui/dist "$out/canvas-01" canvas
```

The driver generates a silent 8 s H.264 MP4 (1080p30, 60-frame GOP, B-frames)
and opens it through the Home card and Play button in a new local library.
It checks that the video uses Stitch AppSource. Each frame encodes its index
plus one in eight stripes, least significant bit on the left. An all-black
capture decodes to −1. The 200 seeks visit distinct frames in a reproducible
order, including forward and backward jumps. Each request lands 8.33 ms
into the frame, leaving 25 ms before the next frame at normal speed.

Run each mode in a fresh process. Both drawImage and the DevTools screenshot
can cause Stitch to switch decoders for pixel readback. Only the playing
run avoids that change throughout.

- **Playing** seeks from pause and calls play in the same task. Record
  elapsed time and mediaTime at the first video frame callback. Pause once
  both the callback and the play promise have completed, in either order.
  Run `node --test benches/play-frame.test.mjs` to check both orders and
  rejection handling.
- **Canvas** repeats the same sequence, reading the video into an 8 × 1
  canvas inside each callback before pausing. The read happens after the
  timing sample and the video can advance in between.
- **Paused** times currentTime assignment to seeked, then checks the page
  screenshot after both seek completion and a minimum 250 ms delay from
  command return.

Each run saves the generated media, isolated database and report.json
with per-request observations, median and nearest-rank p95. Paused runs
also save numbered PNGs. The driver exits unsuccessfully on any mismatch.
Count a request once per column, even if it missed by multiple frames.
Do not sum the columns.

### Local comparison on 2026-12-20

Apple Silicon, debug Lexis, Svelte 93c08e65, matching engine and helper
builds, normal speed, concurrent builds. One completed run per mode and
engine. One canvas launch on 555352e99a timed out before the first seek
and was retried. Timings are local diagnostics.

| Engine | Mode | Median / p95 (ms) | Wrong time | Wrong pixels |
| --- | --- | ---: | ---: | ---: |
| 434274efd8 | Playing | 34.30 / 45.8 | 0/200 | — |
| 555352e99a | Playing | 30.95 / 42.3 | 0/200 | — |
| 434274efd8 | Canvas | 35.10 / 58.0 | 49/200 | 92/200 |
| 555352e99a | Canvas | 29.55 / 46.6 | 20/200 | 68/200 |
| 434274efd8 | Paused | 29.85 / 46.5 | 0/200 | 0/200 |
| 555352e99a | Paused | 24.50 / 44.7 | 0/200 | 0/200 |

The callback time comes from the playback clock. None of these probes
establishes which frame the display scanned out first, how many frames
were dropped, audio sync or Apple TV performance.

### Silent Matroska playback

Use a fresh output directory on the same volume as the input. The runner
hard-links the clip. Keep one video stream, optional subtitles and no audio.

```sh
ffmpeg -i "$REMUX" -map 0:v:0 -map '0:s?' -c copy -an -map_metadata -1 "$PSSD/probe.mkv"
node benches/seek.mjs "$LEXIS" "$UI" "$PSSD/run-1" playing 100 "$PSSD/probe.mkv"
```

The seeded sequence (12345) spans 5–95% of the measured container duration.
For each target the expected frame is the last presentation timestamp at or
before it, sorted from ffprobe packet timestamps. An absolute callback error
of 0.5 ms or more fails the run. A timeout saves the pending target and
completed observations in partial.json. Keep incomplete runs separate.

#### Avoiding a full file scan before each launch

By default, Matroska seek and Jellyfin runs save the sorted video PTS
in `timestamps.json`. Set `LEXIS_PTS` to that file on later runs of the
same immutable clip. The short stream probe still checks the tracks
and duration. A missing, stale or damaged reference fails the run.
The file identity check uses device, inode, size, birth time and
modification time. The checksum covers the saved data. It does not
verify the media bytes. Regenerate after editing or replacing media.

```sh
unset LEXIS_PTS
node benches/seek.mjs "$LEXIS" "$UI" "$PSSD/reference" playing 100 "$PSSD/probe.mkv"
LEXIS_PTS="$PSSD/reference/timestamps.json" node benches/seek.mjs \
  "$LEXIS" "$UI" "$PSSD/repeat" playing 100 "$PSSD/probe.mkv"
```

Group results by `summary.source.ptsSource` (Jellyfin: `ptsSource`).
`ffprobe` reads all packets and can prime the OS cache. `saved` skips
that scan but cannot guarantee cold storage. Prepare one reference
per clip before comparing builds. Neither steady nor idle scans PTS.

On the shared M4 Pro, preparing the 4,051,941,657-byte DTS-HD MA
remux took 392.8 ms with the original driver and 30.5 ms with saved
timestamps (medians of three warm runs, AB BA AB, Node 26.15.0).
Time the `remux()` call with `performance.now()` in one Node process,
including the metadata probe and hard link into each fresh directory.
The initial reference took 3.81 s separately. Every run reproduced
all 100 target, frame and PTS triples. This measures setup only.

With the saved JSON reference and no native observer, the pinned
release below matched 100/100 local muted callback timestamps
(median 66.65 ms, p95 95.1 ms). The loopback Jellyfin episode fixture
matched 9/9 across three fresh launches, pooled median 87.2 ms.
Play to first callback took 204.2 ms in the median. No fixture token
appeared in request URLs. This uses a local test server.

#### Earlier silent fixture

On 2026-12-20 the synthetic 4K HDR HEVC + PGS clip had 14,386 timestamps
over 600.016 s. Debug Lexis on Apple Silicon with concurrent builds stalled
on request 82 in all three trials (Stitch 0bba029363 with the a18589b16f
cue fix). An experimental display-interval scan completed three runs with
a median of run medians of 97.55 ms, but returned the next timestamp on
requests 79 and 82 in every run (294/300 correct). The latter target was
only 19 microseconds before the next frame. Preserve the measured duration
when reproducing this boundary.

### First callback after a seek, 2026-12-20

Using the same 600.016 s file and command above, compare three fresh
processes per helper, 100 seeks per process. Check that the ordered
`(frame, target, pts)` triples match across all six reports. The first
callback was late on 40 requests before the change. It matched the
expected PTS on every request after the change, including the 19 µs
boundary. Each block below represents one late callback.

```text
Run    Previous helper          With first-frame delivery
 1     ███████████████  15       0
 2     █████████         9       0
 3     ████████████████ 16       0
```

| First callback | Matching PTS | Median (ms) | p95 (ms) |
| --- | ---: | ---: | ---: |
| Previous | 260/300 | 69.7 | 99.0 |
| First-frame delivery | 300/300 | 71.6 | 105.3 |

Each latency column gives the median of the three run statistics. The runs
were sequential on an M4 Pro under concurrent builds. The host, demuxer,
UI and source were unchanged. The host used an experimental seek renderer
(Stitch `stitch-embed/src/media.rs` blob `ed6ad57e9c`). The helper switched
from `stitch-webapi/src/media.rs` blob `c71698e804` to `03e4c8c255`.
This mode measures the callback timestamp only. It cannot verify the
displayed pixels or audio sync.

### Matroska with audio tracks

Build a separate player with `muted` before the video source. The audio
drivers require this build's marker before launch and verify the element
during playback. Use a fresh output path on the same volume as the file.

```sh
node ui/bench.mjs
MUTED_UI="$PWD/ui/dist-muted"
node --test benches/*.test.mjs
node benches/seek.mjs "$LEXIS" "$MUTED_UI" "$PSSD/seek-1" muted 100 "$REMUX"
```

This mode uses the same packet timestamps and seeded targets as the silent
run. It requires the player to expose every audio track counted by ffprobe.
The report records the initial selection by zero-based index. After timing
each callback, the driver checks that the player is still muted, the track
count is unchanged and the same track alone remains enabled. These checks
cover the video callback and track selection. Audio decoding and output
synchronization need separate measurements.

#### Replacing a seek in progress

```sh
node benches/seek.mjs "$LEXIS" "$MUTED_UI" "$PSSD/scrub-1" scrub 30 "$REMUX"
```

Each series consumes four seeded targets. Assign three preview positions
while paused, waiting at least 12 ms after each DevTools response. Seek to
the fourth target and play. Time only that last seek through its first video
callback. The three flags in `interrupted` sample `video.seeking` immediately
before assignments two through four. `replaced` counts all true flags and
`finalReplaced` counts only the last flag in each series. The run fails
if none of the timed seeks replaced a pending preview. The reported median
and p95 include all final seeks. Filter on `row.interrupted[2]` to isolate
replacements. The flags describe the video element, so they cannot tell
how many native reads were cancelled.

#### Paired macOS runs, 2026-12-20

On an M4 Pro with concurrent builds, use the release Lexis host at
`4dba4a80` and the same muted UI for both engine revisions. Run three
pairs per file, reversing the order in pair two. Each fresh profile runs
100 seeks. Both 600.021 s Matroska files contain 3840 × 2160 HEVC Main 10
PQ video, PGS and three audio tracks. Track zero is TrueHD or DTS-HD MA,
followed by E-AC-3 and AAC. All 12 runs retained track zero. Values below
are medians of the three run medians and the three run p95s, in ms.

| First track | Stitch | Correct first PTS | Median | p95 |
| --- | --- | ---: | ---: | ---: |
| TrueHD | `6391888277` | 299/300 | 73.90 | 99.60 |
| TrueHD | `1bbad2f642` | 300/300 | 75.55 | 103.60 |
| DTS-HD MA | `6391888277` | 300/300 | 71.30 | 104.60 |
| DTS-HD MA | `1bbad2f642` | 300/300 | 70.35 | 101.30 |

The missed target was 133.798125 s. The callback reported 133.800 s
instead of 133.759 s. Across the six separate profile relaunches per
revision described below, the first callback reported PTS zero and frame
one in 5/6 runs before and 6/6 after. All 18 audio changes and all six
language restores succeeded per revision. These runs show a correctness
improvement with mixed timing changes. They cannot establish zero
display drops or physical A/V sync.

#### First native surface after seek

In a separate instrumented run on the same M4 Pro under concurrent load,
both revisions returned 600/600 correct callback timestamps. The first
observed picture sometimes showed the following frame.

| Track | Stitch | First picture exact | Median to picture (ms) | Exact after pause |
| --- | --- | ---: | ---: | ---: |
| TrueHD | `6391888277` | 278/300 | 53.94 | 189/300 |
| TrueHD | `1bbad2f642` | 273/300 | 54.06 | 187/300 |
| DTS-HD MA | `6391888277` | 285/300 | 53.87 | 193/300 |
| DTS-HD MA | `1bbad2f642` | 284/300 | 54.83 | 195/300 |

For each track, run the same 100 seeded seeks three times per revision,
starting with the newer revision in pairs one and three. Measure from
observer readiness to the first change of IOSurface ID or seed reported
by `copyDisplayedPixelBuffer`. Report the median of three run medians.
The test observer sleeps 300 µs between samples. Compare the central
512 × 256 block of 10-bit luma byte for byte with sequential VideoToolbox
decoding through FFmpeg. All 583 reference crops are distinct. Sample
again after the callback and pause, which allows time for playback to
advance.

First-picture miss rate by time left until the next video PTS. Each bar
represents the number of misses divided by attempts in that bin. Each of
the 100 targets occurs six times per revision. Bins include their upper
bound. One block represents about two percentage points.

```text
Time left    6391888277                  1bbad2f642
 0–5 ms      ██████████████  18/66   27%  ███████████████  20/66   30%
 5–10 ms     ████████████    13/54   24%  ███████████      12/54   22%
10–15 ms     ████             6/84    7%  ███████          11/84   13%
  >15 ms                      0/396   0%                    0/396   0%
```

All 80 misses were one frame ahead and within 14.82 ms of the next PTS.
Sampling can miss an intervening surface. These readbacks measure neither
physical scanout nor production CPU use. The difference of six misses
between revisions is inconclusive.

In exploratory runs before the paired comparison, the earlier build
missed two DTS-HD MA targets in 300 seeks. One TrueHD launch timed out
before any seek and three completed TrueHD runs returned 300/300 correct
timestamps. Those trials used a separate diagnostic driver.

#### Holding the first picture for a refresh, 2026-12-20

Repeat the native surface comparison above on an M4 Pro under concurrent
builds. Use `1bbad2f642` and the media change from `2a08d52ba9` applied
to that base. Both arms use the same release dependencies, Rust 1.95.0,
ThinLTO, optimization level 1 for relinked libraries and 0 at final link.
After the initial pause, wait 100 ms once before arming the observer.
Without this delay the observer caught an opening frame on the first
seek once per arm. The delay is outside the measurement. Run DTS-HD MA
then TrueHD, swapping build order in pair two. Include all 100 targets.

| First track | First picture exact | Median to picture (ms) | Median to callback (ms) |
| --- | ---: | ---: | ---: |
| DTS-HD MA | 281 → 300 of 300 | 62.25 → 60.77 | 76.00 → 75.35 |
| TrueHD | 287 → 300 of 300 | 59.88 → 64.74 | 76.60 → 75.65 |

First-picture misses by time to next PTS, one block per two percentage
points, rounded. Both arms returned 600/600 correct callback timestamps.

```text
Time left    Before                        After
 0–5 ms      ██████████████  18/66   27%   0/66    0%
 5–10 ms     ███████          8/54   15%   0/54    0%
10–15 ms     ████             6/84    7%   0/84    0%
  >15 ms                      0/396   0%   0/396   0%
```

All first surfaces carried PQ and BT.2020. In the later sample after
pausing, 276/600 had already advanced with the change. The observed
surface timing is mixed, with a 4.86 ms increase for TrueHD. In three
paired runs the playback slopes between 1 and 6 s were 1.000226× and
1.000179×. Drop counters were stable in those intervals but already
showed one or two drops at the first reading. Optical presentation and
physical A/V sync remain unmeasured.

#### Native seek check on the pinned engine, 2026-12-21

Repeat the first-surface method above with the unmodified release host
at Lexis `c04f85bf`, Stitch `b5948fc102`, muted UI `fb60aaa4` and the
same 100 targets (99 distinct frames). Use a fresh profile and cached
model per run. App and UI on internal SSD, files and profiles on a
shared USB SSD, M4 Pro, macOS 27.2.1, one-minute load 8.08–14.99.
Alternate DTS-HD MA then TrueHD three times. For each file, run a
full packet scan for launch 1. For launches 2 and 3 the diagnostic
driver reused a common text file of verified video timestamps. These two files
have identical HEVC packet payloads and matching target triples.

| Track | Launch | First surface median / p95 (ms) | Callback median / p95 (ms) |
| --- | ---: | ---: | ---: |
| DTS-HD MA | 1 | 54.83 / 81.37 | 67.70 / 94.80 |
| TrueHD | 1 | 51.29 / 82.68 | 67.10 / 93.80 |
| DTS-HD MA | 2 | 507.19 / 1524.20 | 507.40 / 1535.30 |
| TrueHD | 2 | 111.11 / 675.34 | 114.95 / 673.20 |
| DTS-HD MA | 3 | 466.12 / 1306.64 | 467.55 / 1308.90 |
| TrueHD | 3 | 80.35 / 141.21 | 85.60 / 140.50 |

All 600 first observed surfaces matched the expected luma and carried
PQ and BT.2020. All 600 first callback PTS matched within 0.5 ms,
including 204 seeks within 15 ms of the next PTS. Track zero of three
remained selected. After pausing, 491/600 still matched and the other
109 showed the next frame. Six individual
reads returned no surface before a change. The largest sampling gap
was 8.91 ms. Native timing starts before the DevTools round trip,
callback timing at the seek in the page. These are separate clocks.
The slowest first surface took 2.19 s. Storage contention and cache
state varied. These timings cannot isolate the effect of codec or
pre-reading. Audio was muted and physical presentation was not measured.

#### Where the drop counter changes

On the same instrumented candidate, open the 600.021 s DTS-HD MA clip
in nine fresh profiles. Record the native renderer counters directly
after the initial pause request, 180 ms later, on seek completion,
after another 180 ms, at one second of playback, after pausing at six
seconds and 180 ms later. Identify the changed surfaces
against 10-bit luma references as above. Use three arms, resuming in
place (A), seeking to a sync sample at 428.428 s (B), and seeking to
429.301469 s with expected PTS 429.262 s (C). Run ABC, CAB, BCA.

Across all nine runs, the renderer reported 11 cumulative drops at the
first pause request and 14 after settling. The six seeks and nine resumes
added zero. Before the pause settled, 38 source indices were absent from
the observations. Afterward all 1,305 sampled surfaces were consecutive
within each run. These counters and missing indices measure different
things. Sampling gaps reached 11.07 ms at startup and 12.10 ms later.
High load, readback and the initial pause could all affect the result.
Three further launches without pausing or seeking reported 1, 1 and 2
drops in six seconds. All occurred within the first 402 ms, with 2, 1
and 3 missing source indices respectively. The probe was interrupted
for 56–66 ms before the first surface, limiting precision at startup.

#### First six seconds without seeking

Two diagnostic experiments use the same release dependencies and muted
4K HEVC PQ remux with DTS-HD MA. In each, run three pairs, alternating
which build runs first. Sample for eight seconds and match changed
surfaces by luma for six seconds from the first observed picture. Count
indices from zero through the last match in that window. Record the
renderer drop counter separately at 6.5 s. A missing observation can
also result from sampling. The timer starts at renderer access.

In A, compare the seek fix above with a local variant that holds the
clock until the renderer consumes the first picture. In B, use that
variant as the control and advance native decode timestamps by 84 ms
for this clip only, leaving presentation timestamps unchanged.

```text
                               Missing indices     Native drops   Median first
A  Seek fix                    ██████████ 10/438   ██ █ ██         179.95 ms
   Hold for first picture      ████        4/433   ██ · ·          831.89 ms
B  Hold for first picture      ███████     7/433   █ █ █           185.28 ms
   Earlier decode timestamps   ████████    8/435   · ██ ██         200.12 ms
```

Two earlier sets in A were incomplete and excluded before extending
the recording from 6.5 to 8 seconds. One launch reached only 5.368 s
of playback. The other failed a validity check whose cause was not
recorded. The longer runs kept the same six-second analysis window.

Each block represents one missing index or one reported drop. A dot
means zero drops in a run. One-minute load averages ranged from 15.36
to 21.33. Two launches in A took 832 and 1,725 ms to show the first
surface. In another, callbacks reported the intervening timestamps
while the observed surface jumped from frame 0 to 5 in 207 ms. The
longest gap between samples during the jump was 7.28 ms. In B, one
incomplete read at 7.8 s fell outside the window. Neither experiment
establishes lossless startup or a latency improvement.

#### Isolating startup losses

Repeat A's clock-hold variant with the same muted UI and clip. Query
native playback metrics at 6.5 and 8 seconds only. In three pairs,
enable surface sampling for just one arm, reversing order in pair two.
The drop and corruption counts stayed constant between readings.
Total frame counts increased in every run.

| Surface sampling | Drops by run | Median | Sum |
| --- | --- | ---: | ---: |
| Off | 0, 1, 2 | 1 | 3 |
| On | 1, 1, 1 | 1 | 3 |

This rules out readback as a necessary condition for a drop. It does
not establish that sampling has no cost. In a separate trace of three
launches, five missing source pictures had entered the renderer 55–154 ms
before their scheduled presentation. In another three pairs, moving the
start anchor 83 ms into the future still produced two native drops in
one run. One additional launch timed out without a native trace.

For a separate three-pair test, route the clear video through the
player's VideoToolbox decoder and submit decoded images in presentation
order. Keep surface sampling on in both arms. Record the first ten
submitted timestamps and check PQ and BT.2020 attachments on observed
surfaces 0, 24 and 144. Use the same six-second window and sample
Lexis process memory at eight seconds, including the probe and excluding
helpers. One-minute load averages ranged from 20.27 to 26.73.

| Measurement | Direct renderer | Decoded in presentation order |
| --- | ---: | ---: |
| First observed PTS by run (ms) | 0, 0, 0 | 0, 42, 83 |
| Median to first surface (ms) | 180.23 | 238.45 |
| Missing indices | 4/434 | 3/437 |
| Native drops | 2 | 1 |
| Median peak RSS (MiB) | 328.28 | 365.44 |
| Median physical footprint (MiB) | 256.00 | 247.61 |

All 18 attachment checks passed. These checks cover metadata only.
The renderer cannot count frames lost before submission. Both paths submitted PTS zero in all runs. The opening picture was
unobserved twice on the ordered path, which remains experimental.

#### When the first picture reaches VideoToolbox

On macOS arm64, use the signed Lexis 6932b900 release with Stitch
6832f21406 and a diagnostic build that routes the first clear video
samples through Stitch's existing `Reads::Decoded` path. Compare the
two muted 3840 × 2160 HEVC Main 10 remuxes with DTS-HD MA and TrueHD.
Each comparison uses three pairs per file, alternating the starting arm
and reversing it for pair two. Use a fresh process for every run and
keep the window visible from Play. Check that the enabled track stays
at index zero. Exclude setup pilots, including a run rejected by a
visibility check armed before the window appeared.

For the diagnostic build, verify a single hardware session with
`kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder`.
Timestamp decode entry, output callback, return, reorder drain and
renderer submission against the Core Media host clock. Join by PTS.
For a positive rate, compute each deadline as the host anchor plus
(PTS − media anchor) / rate. Apply the latest applicable anchor after
a stall. Check against the running native timebase. Require successful
callbacks with images and a matching enqueue for each of the first
120 source pictures. Compare observed luma hashes against the same
source indices. Check PQ and BT.2020 metadata on surfaces 0, 24 and 144.

The first comparison used the usual playback clock. The direct renderer
missed 5 of 720 observations and reported 3 drops. The explicit decoder
missed 8 of 720 and reported zero drops. All 15 late image submissions
on the explicit path were already late at decode entry. The first call
started a median 52.89 ms after its deadline and reached the callback
in 10.99 ms. The direct renderer's internal decode times remain unknown.
These surface observations can miss brief frames and do not measure
screen scanout.

For the next comparisons, signal the driver on return from the first
decoded image enqueue in both arms. In the experimental UI only, start
at playback rate zero and release to 1× via JavaScript on that signal.
The host can process the release later than the enqueue. Record the
actual rate anchor. Keep the same decoder, observer and visible window
checks. The repeat also times session creation and the hardware query.

| Six launches per row | Missing / 720 | Late enqueues / 720 | Native drops | First observed surface (ms) | First interval (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Usual clock | 13 | 18 | 2 | 220.91 | 16.21 |
| Release via JS | 0 | 0 | 0 | 251.26 | 41.60 |
| Repeat, usual clock | 12 | 27 | 5 | 342.01 | 29.29 |
| Repeat, release via JS | 4 | 6 | 4 | 225.03 | 49.73 |

Times are medians from renderer acquisition to first observation and
between the first two distinct observations, which can be different
pictures in each run. Count native drops separately about eight seconds
after the first metric. One-minute load averages ranged from 15.00 to
57.14 across the clock comparisons. Each block below is one missing
source index, grouped by run. A dot means all 120 were observed.

```text
                       DTS-HD MA      TrueHD
Usual clock            ██ ███ ██      ██ ██ ██
Release via JS         ·  ·   ·       ·  ·  ·
Repeat, usual clock    ████ · ██      ██ ██ ██
Repeat, release via JS · ████ ·       ·  ·  ·
```

Session creation took a median 63.55 ms across the 12 repeat launches.
The hardware query took 0.11 ms. Two to four images had already been
submitted at the experimental clock anchor. The paired median delay
to picture 119 from the end of renderer attachment rose by 114.38 ms and 107.60 ms
in the two comparisons. A clock hold alone does not establish a faster
start or guarantee complete presentation.

In two repeat launches, one in each arm, the decoded renderer received
PTS 0, 209, 375, then 42 ms. The reorder drain used an unbounded limit
at the end of the available sample prefix. Both launches missed indices
1–4. Preserve these runs in the totals. A complete stream and a partial
index need different drain conditions. This diagnostic does not establish
physical scanout, audible sync or behavior on Apple TV.

#### Matroska pictures at a partial index

Use the same two remuxes and explicit VideoToolbox diagnostic above.
Compare Stitch 6832f21406 against that build with a partial-index
boundary in both the media process and player. For each clock, start
three fresh processes per build and file. Alternate builds within each
pair, reversing their order on the second pair and between files.
Keep the window visible, sound muted and audio track zero selected.
Hash the sampled luma against the first 120 source pictures per run.
Count decreasing timestamps at native renderer submission separately
from missing hashes and renderer drops at about eight seconds.

| Clock | Index | Inversions | Missing / 720 | Native drops | Median first surface (ms) |
| --- | --- | ---: | ---: | ---: | ---: |
| Usual | Original | 3 | 21 | 11 | 559.23 |
| Usual | Bounded | 0 | 8 | 1 | 522.62 |
| JS release | Original | 1 | 4 | 4 | 242.15 |
| JS release | Bounded | 0 | 2 | 0 | 242.33 |

Missing source indices per launch, one block per index, dot for zero.

```text
                         DTS-HD MA       TrueHD
Usual, original          ████ ███ ████   ██ ████ ████
Usual, bounded           ██   ███ ██     ·  █    ·
JS release, original     ████ ·   ·      ·  ·    ·
JS release, bounded      ·    ·   ·      ██ ·    ·
```

All four inversions went from 375 to 42 ms. The two missing hashes
under JS release coincide with a 124.9 ms sampling gap on TrueHD.
Retain both as unobserved. Zero renderer drops cannot establish
complete scanout. First surface starts at the renderer probe. One-minute
load ranged from 8.46 to 20.37 with the usual clock and 27.46 to 38.44
with JS release, so timings do not establish a speedup. One earlier
control timed out before playback and was excluded before starting
the paired series.

The diagnostic binary used the initial rank comparison. Replay the
14,386 timestamps of the clip in decode order, growing the index one
picture at a time and draining at each step. The final matching algorithm
and diagnostic agreed on every boundary, including 12,587 with a pending
picture. At most two decoded pictures remained after a drain and all
14,386 came out in order. This checks the timestamp logic separately
from native presentation.

#### Native clock release on explicit VideoToolbox output

Repeat the six alternating remux pairs above with the final index
matching code from Stitch 9274ff1c7d applied to 6832f21406. Use the same
instrumented binary in both arms. Keep the Svelte player at rate one.
In the experimental arm only, hold the native clock on the first
nonempty sync sample at presentation time zero until the renderer
reports consumption. Exclude seeks. Record the end of each enqueue
against its deadline from the native synchronizer. In all six held
runs the first notification fell between submissions of pictures
zero and one. Count each picture once even if notified twice.

```text
First 720 pictures per arm        ordinary           held
Late submissions                  ############## 14  0
Missing from surface samples      ########        8  0
Native drops at ~8 s per run                      0  0
Submission inversions                             0  0
```

| Milliseconds from adding the video renderer | Ordinary median | Held median | Median paired change |
| --- | ---: | ---: | ---: |
| First submission | 87.09 | 84.17 | −7.03 |
| Clock start | 14.24 | 118.97 | +102.94 |
| First observed surface | 138.69 | 133.89 | −14.88 |
| Surface for picture 119 | 4974.79 | 5080.51 | +107.67 |

Subtract the ordinary time from the held time within each pair before
taking the median. Picture 119 arrived later in five of six pairs.
One-minute load ranged from 18.63 to 21.78. The first observed surface
can represent different pictures, and missing observations do not prove
native drops. These results cover forced explicit decoding. They do
not establish a faster start, direct HEVC behavior or audible sync.

#### Native clock release on direct HEVC output

Repeat the same six pairs with the direct renderer. Disable window
restoration in the probe process and require a visible player throughout
playback. Verify that every submitted sample is compressed and compare
its PTS with the source in **decode order**. All 12 launches matched
the first 120 source timestamps, including 30 expected backward steps
per launch. Use the same decoded luma hashes for surface observations.

```text
Six launches per arm              Ordinary    Held
Late submissions / 720            ##### 5     0
Missing from samples / 720        ####  4     0
Native drops at ~8 s per run      ##    2     0
```

| Milliseconds from adding the video renderer | Ordinary median | Held median | Median paired change |
| --- | ---: | ---: | ---: |
| First submission | 12.85 | 13.48 | −0.19 |
| Clock start | 9.85 | 86.61 | +77.14 |
| First observed surface | 80.60 | 87.50 | +2.50 |
| Surface for picture 119 | 4972.10 | 5045.65 | +72.68 |

The held clock eliminated observed drops in this sample. Picture 119
arrived later in five of six pairs. One-minute load ranged from 13.88
to 24.30. Report the cost alongside the drop counts. The muted probe
does not measure audible sync or compare against Infuse.

Eight preliminary launches failed before the paired series. The probe
initially asserted that compressed samples contained decoded images.
Six launches timed out waiting for a visible library card and one
diagnostic expression failed. AppKit exposed an alert panel while
the player window was hidden. No visibility check was relaxed.

#### Reusing the seek mechanism for file startup

Repeat the direct HEVC comparison above using the media files from
Stitch 65331a8bbf on the pinned 6832f21406 engine. Use one signed
release build with a diagnostic switch at the first direct sync sample
to enable the new call to `Feed::start`. Keep the same landing logic
in both arms. Leave the switch off for the ordinary arm. This isolates
the initial hold. The switch is absent from production code.

```text
Six launches per arm              Ordinary    Held
Late submissions / 720            #### 4      0
Missing from samples / 720        #### 4      0
Native drops at ~8 s per run      ##   2      0
```

| Milliseconds from adding the video renderer | Ordinary median | Held median | Median paired change |
| --- | ---: | ---: | ---: |
| Clock start | 19.15 | 92.33 | +64.89 |
| First observed surface | 102.10 | 96.12 | −11.27 |
| Surface for picture 119 | 4979.73 | 5053.98 | +63.38 |

One-minute load ranged from 24.27 to 32.97. The initial hold preserved
the first pictures while delaying clock progression. The separate
loopback test below measures the effect on the page callback.

#### First picture and clock release

Compare the muted Svelte UI with a minimal page that calls the same
library and play APIs and sets muted before assigning the source.
Use A's clock hold and read native counters at 6.5 and 8 seconds.
In four alternating pairs without surface sampling, the minimal page
lost 0, 1, 1, 1 frames and Svelte lost 3, 1, 3, 1. One additional
Svelte launch timed out before renderer creation.

In three more pairs, log layer attachment, first nonempty bounds,
transaction flush and clock anchor. Sample layer visibility at 120 Hz
and match luma for six seconds from the first surface. One-minute
load ranged from 15.00 to 17.09. All six flushes finished 17.74–69.61 ms
before the anchor. The minimal page missed 12 of 435 expected pictures
with five native drops. Svelte missed 3 of 433 with one native drop.
The ordering reversed between experiments. Neither Svelte nor late
layer attachment is required for a loss.

On the decoded path, rotate three release conditions over three
rounds. For the two experimental conditions, tag samples by index
and forward the original consumption notification once. Measure
medians from renderer acquisition, including short runs. Check the
first surface against the reference and require six seconds of media
progress at eight seconds.

| Release condition | First surface (ms) | Clock anchor (ms) | First indices | Native drops | Progress passed |
| --- | ---: | ---: | --- | ---: | ---: |
| Original notification | 230.99 | 200.32 | 0, 1, 0 | 2 | 3/3 |
| Sample zero consumed | 249.69 | 229.04 | 0, 0, 0 | 2 | 3/3 |
| Also require a readable surface | 3317.51 | 3317.59 | 0, 0, 0 | 0 | 1/3 |

Waiting for readback guarantees an observation by construction. Two
starts stalled for over three seconds after the ready notification.
The shorter playback window makes the zero drops incomparable.
In a separate 11-second control with this condition, shorten the UI
controls timeout from 3200 to 800 ms in a diagnostic bundle. The first surface preceded the controls disappearing in all five
completed launches. Neither setting reproduced the stall. Unpaired
median first surface was 254.42 ms
(three original) and 308.76 ms (two shortened, one more timed out
before renderer creation). Each setting still lost frames. No timing
change was adopted.

#### Requests that stall before video creation

Use Lexis `a1813e7b`, Stitch `9b3db6aac2` and the debug profile on
the M4 Pro. In a separate build of tiny_http 0.12.0, change only the
pool growth condition from zero waiting threads to waiting threads
less than or equal to queued tasks, under the queue lock. A reader
woken for an earlier connection still counts as waiting until it
reacquires that lock. This is a diagnostic build.

First isolate the HTTP server. Keep two, three or four previously
answered connections open, then release two POST clients together
at a barrier. After 200 ms without the second request, close one
older socket. Run three sets of 30 trials per starting count per
build, reversing build order in the middle set. All 58 stalls cleared
after closing one socket (median 200.5 µs from close to receipt).
The candidate had zero stalls in 270 trials. With three held sockets
the median for both requests was 205.37 ms including the intervention,
then 0.595 ms.

For each app test alternate launch order over ten pairs, with a fresh
library and cached model. Instrument the muted UI to record click times,
media events and HTTP status codes. Use a new process per arm.
One-minute load ranged from 19.92 to 25.78.

| Completion criterion | Stock | Diagnostic |
| --- | ---: | ---: |
| 30 rounds of six concurrent JSON POSTs with `{}` to `/api/play`, all 180 returning 400 | 2/10 | 10/10 |
| Four concurrent uncached bootstrap reads and playback of the 4K PQ DTS-HD MA remux | 5/10 | 10/10 |

For the first test stop after five 100 ms samples without progress.
For the second, issue the four reads just before clicking Play in the
same task. Sample up to 40 times at 50 ms intervals. Require all four
reads, status 200 for launch and play, a resolved play promise, a
playing event, muted unpaused video with readyState at least 3 and
position above 100 ms. Median click to playing among completed trials
was 192.3 and 160.75 ms respectively. The five failed launches had
all four reads but neither POST response and no video element. In
each failed launch, a one-second process sample showed four HTTP
connection readers waiting for another request and eight idle API
workers. These are induced bursts. They do not explain a separate stall after a
successful play response or establish a startup speedup.

#### Private Stitch origin

Repeat the four-read burst above on the M4 Pro with a single debug build
of the native origin prototype (Lexis base `cce365e7`, Stitch base
`9b3db6aac2`). Alternate the order of ten fresh launch pairs, with
`--port 0` for HTTP and no port option for native dispatch. Use the same
instrumented UI, cached model and muted 3840x2160 HEVC PQ remux with
DTS-HD MA. Require all four reads, both POSTs returning 200, and a
playing video with readyState >= 3 and currentTime > 0.1 s. Sample up
to 40 times at 50 ms intervals. One-minute load was 110.98 to 118.59.

| Transport | Successful launches | Median click to playing, 9 complete pairs | TCP listeners without debugging |
| --- | ---: | ---: | ---: |
| HTTP | 9/10 | 169.3 ms | 1 |
| Native | 10/10 | 133.1 ms | 0 |

Pair 7 had four reads and neither POST response over HTTP. Its native
launch took 591 ms, bringing the median over all ten native launches
to 135.1 ms. The small sample under heavy build load cannot establish
a speedup. Count listeners separately with lsof across all four app
processes without DevTools. This measures transport and player startup,
not frame drops or audio sync.

Run `seek.mjs` with the same muted clip, the uninstrumented muted UI
and the native debug host. In three fresh `steady 2` runs (one-minute
load 29.24 to 43.05), each first fresh snapshot at media time
1.995 to 2.010 s already reported one dropped frame. The next two
five-second waits added 276, 280 and 277 frames respectively, with
zero further drops and zero corrupt frames. All three runs failed
the zero-drop requirement. A separate `muted 100` run hit all 100
target timestamps, median 72.25 ms and p95 98.7 ms. This checks the
video callback timestamp without comparing displayed pixels.

#### Clock restart after buffering

Use Lexis `9da20c73` with local engine changes corresponding to
Stitch `e4c84357aa` and `2ec397287e`. Alternate
three pairs in the same debug setup as above with fresh profiles,
the muted 4K HDR remux and `steady 2`. Keep both binaries beside the
same helpers and ICU data. One preliminary baseline launch outside
that directory timed out before the first reading. The six paired
launches produced all three readings each. Load ranged from 18.10
to 25.92.

| Clock restart | Initial drops by run | Median | Later drops | Median media progress (ms) |
| --- | --- | ---: | ---: | ---: |
| Previous | 0, 2, 3 | 2 | 0 | 11356.95 |
| Single anchor | 0, 2, 2 | 2 | 0 | 11373.07 |

No corruption was reported. Both builds had a median 278 additional
frames between the first and last readings. The deterministic unit
test delayed readiness by 100 ms and found two anchors and a 100 ms
early start before the fix, then one anchor at or after readiness.
This fixes a clock error without a demonstrated reduction in initial
frame loss. A separate muted 100-seek check with the single anchor
matched all timestamps (median 73.05 ms, p95 101.6 ms). It did not
test pixels or physical audio sync.

#### Synchronizer startup on the private app origin

On the M4 Pro, use the same muted 4K HEVC PQ remux with DTS-HD MA,
a fresh profile and the optimized dev host built from the source
later committed as Stitch `2ec397287e`.
Trace the AVFoundation synchronizer calls in the host and sample
changed surfaces as in “First six seconds without seeking”. Time the
first surface from renderer access. Compare source indices by luma
over the next six seconds and read cumulative native drops separately
at the first valid measurement at or after six seconds from renderer
access. The measurements include concurrent builds.

Rotate ABC, BCA, CAB under concurrent builds.
A uses the standard explicit host-time anchor. B skips redundant
zero-time stops and sets just the rate when the clock is still at
zero and the requested anchor is due. C enables AVFoundation's
automatic wait for sufficient data before zero-position rate requests.

| Variant | Median first surface | Missing indices | Native drops by run |
| --- | ---: | ---: | --- |
| A · Explicit anchor | 167.46 ms | 8/439 | 0, 2, 2 |
| B · Rate only | 191.13 ms | 9/440 | 1, 1, 3 |
| C · Automatic wait | 157.26 ms | 1/436 | 0, 0, 1 |

B removed all time jumps and still lost frames. C started the clock
in its third run before any enqueue completed. The first enqueue
finished 59 ms after the request. Sampling gaps before the first
surface reached 75 ms, so a missing index alone cannot establish
a presentation loss. These diagnostic variants do not measure
physical display output or audio sync.

Repeat with six alternating pairs at one-minute loads of 23.66–36.45.
Keep automatic waiting enabled for both arms. Exclude internal setter
calls with invalid media or host times when reconstructing the requested
clock. Compare the effective rate notification with the request.

| Automatic wait | Median first surface | Missing indices | Native drops by run |
| --- | ---: | ---: | --- |
| Explicit anchor | 201.01 ms | 16/877 | 2, 1, 1, 0, 0, 2 |
| Rate only | 210.73 ms | 11/877 | 0, 0, 2, 1, 2, 2 |

All twelve effective rate notifications arrived within 0.1 ms of
the request, including five requests with zero completed enqueues.
Neither setting reliably waits for the first picture. Keep the
existing synchronizer policy.

In six more alternating pairs, compare A with an experimental host
that holds the file clock until the renderer accepts the first
compressed video sample due at zero. Use the same helper binaries,
host code and sampling window, with the enqueue patch applied to
Stitch `2ec397287e` for the experimental arm. One-minute loads ranged from 25.02 to 34.32.

| Clock policy | Median first surface | Missing indices | Native drops by run |
| --- | ---: | ---: | --- |
| Standard | 164.65 ms | 5/875 | 0, 0, 1, 0, 0, 2 |
| Wait for enqueue | 172.52 ms | 11/873 | 0, 1, 0, 2, 0, 2 |

Two control starts requested playback with no completed enqueue.
All six experimental starts had 49 completed enqueues at that point.
The prototype passed a single-picture test that failed on the
control, yet the renderer still reported drops in three runs.
Keep this experiment out of the production player.

#### Library behind the video

On the M4 Pro with Stitch `9b3db6aac2` (debug), compare Lexis
`41fa43eb` with the same app hiding the covered main element. Use
the muted 3840×2160 HEVC PQ remux with DTS-HD MA, two five-second
waits in steady mode and the process sampler below. Alternate order
for four pairs with fresh libraries. One-minute load was 16.99–22.56.
After each resource sample, read the main element's client rect count,
descendant count and video bounding box.

| Median over three completed runs per build | Inert | Hidden |
| --- | ---: | ---: |
| Main client rects | 1 | 0 |
| CPU (%) | 3.66 | 3.64 |
| Power (mW) | 128.35 | 125.66 |
| Max sampled (MiB) | 383.72 | 421.83 |
| Startup drops by run | 1, 2, 2 | 3, 1, 1 |

One launch per build timed out before video appeared (pairs one and
two respectively), leaving two complete pairs. All 18 samples kept
94 descendants and a 1920×1080 CSS pixel video box. No later drops
were recorded. Only the disappearance of the covered layout box was
consistent. Resource savings remain unproven.

### Continuous playback on macOS, 2026-12-20

Use the same muted UI and a fresh output directory for each run. The count
sets the number of five-second waits. This mode skips the packet scan and
plays uninterrupted from the start.

```sh
node benches/seek.mjs "$LEXIS" "$MUTED_UI" "$PSSD/steady-1" steady 6 "$REMUX"
```

Stitch reads AVSampleBufferVideoRenderer counters asynchronously through
`getVideoPlaybackQuality()`. At each boundary, sample every 100 ms until
the frame count advances twice. The first advance may answer a request
already in flight. Reject missing, frozen or decreasing counters. The
window spans the first and last accepted readings, including sampling
time. Report initial losses separately and fail the run on any dropped
or corrupted frame, including those before the first reading.

M4 Pro, macOS 27.2.1, Lexis `4dba4a80`, Stitch `1bbad2f642`, concurrent
builds on the same USB SSD. The 600.021 s 4K HDR remux had TrueHD selected
and the video element muted. The first reading was at about 2 s of media
time and reported 99 frames in all three runs.

| Run | Initial drops | Window (s) | Renderer frame count increase | Further drops |
| --- | ---: | ---: | ---: | ---: |
| 1 | 1 | 34.579 | 828 | 0 |
| 2 | 0 | 34.476 | 826 | 0 |
| 3 | 3 | 34.473 | 825 | 0 |

One of three runs passed. The median was one initial drop and zero further
drops. No corrupted frames were reported. The counters cover the renderer
through its last sample. They cannot establish physical display timing,
audio sync or sustained performance over the entire film.

#### Process CPU, energy and footprint

The optional macOS probe runs outside Lexis. It takes one snapshot of
the host and its descendants at each accepted renderer reading. Build
it once with the system SDK. Use a fresh output directory and keep
the model cache and output on the same APFS volume.

```sh
xcrun clang -O2 -Wall -Wextra -Werror benches/usage-macos.c -o "$OUT/usage"
LEXIS_USAGE="$OUT/usage" LEXIS_MODEL="$MODEL" node benches/seek.mjs \
  "$LEXIS" "$MUTED_UI" "$OUT/steady-1" steady 6 "$REMUX"
```

Each row stores PID, process start ticks, monotonic ns, user plus system
CPU ns, energy nJ, physical footprint bytes and package idle wakeups.
New probes append retired instructions and interrupt wakeups. Use one
format throughout a run. Seven-field recordings still work and omit
the two new totals. For each new counter, sum the per-process deltas
over the full window. Do not add interrupt wakeups to package idle
wakeups or infer their cause from the counters alone.
Use the first and last readings per process, dividing each delta by
that process's elapsed time before summing rates. CPU is percent of a
single core. Power is the kernel's process energy estimate per second
in mW. A zero total energy delta yields null. Memory is the largest
sampled sum of footprints, which may miss peaks. Reject a changed
process tree or decreasing counters. Short-lived processes between
samples can escape observation. These figures exclude display power
and work assigned to system services. Zero package wakes cannot prove
that a process is idle.

On an M4 Pro, use the muted DTS-HD MA remux, optimized dev builds,
internal SSD, fresh profiles and a cloned model cache. Compare
`946fd98d3c` with `2a08d52ba9`, candidate first for pairs one and
three. All 12 runs included five processes. The short series used
a prototype with the same counter reader and three intervals.
The longer series used the command above. Each row gives medians
of three runs, except drops which sum all three runs. A nonzero
drop count failed the playback check and stayed in the table.

| Intervals | Stitch | Window (s) | CPU (%) | Power (mW) | Max sampled (MiB) | End (MiB) | Initial + later drops |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 3 | 946fd98d3c | 17.03 | 4.43 | 115.82 | 460.21 | 413.96 | 3 + 1 |
| 3 | 2a08d52ba9 | 16.74 | 5.21 | 136.90 | 547.15 | 417.47 | 3 + 0 |
| 6 | 946fd98d3c | 33.37 | 2.25 | 66.83 | 397.33 | 377.99 | 7 + 0 |
| 6 | 2a08d52ba9 | 33.09 | 2.28 | 65.89 | 432.94 | 411.19 | 4 + 4 |

The first long candidate run accounted for all four later drops.
Its playback overlapped another instrumented player. Builds ran
concurrently during both series. These figures exercise the probe
under load and do not establish an efficiency gain or a memory bound.

## Audio selection and language on relaunch (macOS)

On an M4 Pro with concurrent builds, use Lexis host `bcbf483d`, Svelte UI
`50bba154` and Stitch host and helpers `c40c2ef9e1` in the dev profile.
Build a disposable UI copy with the boolean `muted` attribute before
`src={mediaSrc}` on the PlayerScreen video. Keep the system temporary
directory for runtime IPC. No speaker or microphone is needed.

For each row, start three fresh profiles with a single local Matroska film.
The first audio track has no language tag. Follow it with English E-AC-3
and English AAC labelled Stereo, in that order. Open the Home card and
Play button. Check that the source uses `stitch-source:`, playback has
advanced past 150 ms, the video is muted and three tracks are exposed.

Use DevTools Runtime.evaluate to open the Audio button and click the
menu radio items at zero-based indices 1, 2 and 0, reopening the menu
each time. Measure page performance.now() from before opening the menu
until only the requested track is enabled, including the DevTools round
trips. Check that the video is unpaused and error-free at that point.
Require another 250 ms of clock advance after each choice. Quit and reopen with the same profile.
Check again after one second of playback.

| First track in file | Successful changes | Median over 9 changes | English E-AC-3 on relaunch |
| --- | ---: | ---: | ---: |
| TrueHD | 9/9 | 9.2 ms | 3/3 |
| DTS-HD MA | 9/9 | 8.3 ms | 3/3 |

All six profiles stored `en`. The untagged choice left the language
unchanged. Relaunch selected the first matching language even though
the last tagged choice was Stereo. These timings end at the track list
update. This muted test cannot establish audible switch latency, lossless
DTS-HD decoding, lip sync or device output quality.

### From Play to the first video callback

Reuse each of the six profiles above for two fresh processes. Run the
default engine first for TrueHD and pass `--jitless` first for DTS-HD MA.
Alternate the two films for three pairs each. Keep the same muted UI and
host builds. Home and the detail page load before the timer starts.

From DevTools, run this in the page once the Play button is ready. Read
`window.first` after the callback. Require zero frames at registration,
one frame at callback, PTS zero, an AppSource URL and a muted video.

```js
const play = document.querySelector('button[data-focus-key="detail:play"]');
const observer = new MutationObserver(() => {
  const video = document.querySelector('video');
  if (!video) return;
  observer.disconnect();
  const mount = performance.now() - start;
  const before = video.getVideoPlaybackQuality().totalVideoFrames;
  video.requestVideoFrameCallback((_, meta) => {
    window.first = {
      ms: performance.now() - start, mount, before,
      pts: meta.mediaTime, count: meta.presentedFrames,
      src: video.currentSrc.startsWith('stitch-source:'), muted: video.muted
    };
  });
});
observer.observe(document.body, { childList: true, subtree: true });
const start = performance.now();
play.click();
```

All 12 callbacks met the checks. The chart shows median milliseconds for
each interval and the independently measured total, with concurrent builds
on the same Mac. Each block represents about 5 ms.

```text
             Video added      From insertion to callback    Total
Default      ███       14.3   ████████████████████████ 118.0   131.7
Without JIT  ███████████ 53.6 ████████████████████████ 118.6   175.6
```

The observer records when the video element becomes discoverable. The
callback reports a frame to JavaScript. Neither measures display scanout.
These are macOS runs. The same sequence still needs a device measurement.

## Audio immediately after a seek on macOS

On 2026-12-20 the local Stitch integration build on an M4 Pro recovered
two missing TrueHD clicks by decoding earlier packets before rendering the
target packet. The input was the synthetic four-second Matroska clip from
`scripts/video-clips.sh "$dir" remux`. The table shows the median of three
paired runs, reversing order for the middle pair. A pass requires a click
with an absolute offset below 20 ms. Silence counts as failure.

```text
Time before flash (ms)  500 100 60 40 32 25 20 16 12  8  6  4  2  1
TrueHD before             +   +  +  +  +  +  +  +  +  +  +  +  x  x
TrueHD after              +   +  +  +  +  +  +  +  +  +  +  +  +  +
DTS core, E-AC-3, AAC     +   +  +  +  +  +  +  +  +  +  +  +  +  +
```

The four tracks passed 54/56 then 56/56 positions per run. Both recovered
clicks measured −0.177 ms. The largest absolute offset was 10.657 ms on
DTS core. The local probe used Stitch's avsync test helpers. For each
track in `remux-av.mkv`, call `audio` at 3.003 s minus each interval above.
Reject first-channel peaks at or below 0.01 full scale. Use `click` from
that seek time to 3.8 s and subtract the second flash PTS (3.003 s).
These offsets measure decoded data before output. Display latency, HDMI,
speaker timing and Apple TV performance remain unmeasured.

The full probe took 6.019 then 6.095 billion retired instructions
(+1.3%, macOS `/usr/bin/time -l`, single test thread, unoptimized harness
with concurrent builds). This includes test setup and PCM reconstruction.
The decoder looks back up to 32 TrueHD packets, two DTS packets and zero
FLAC packets. To verify the PCM independently, run the following in Stitch
with its pinned build environment. The test compares timestamps and every
remaining PCM byte with continuous decoding at each distinct packet time
in the DTS core, DTS-HD MA and TrueHD fixtures.

```sh
cargo test -p stitch-embed --lib a_decoded_track_feeds_its_renderer_the_reference_pcm
```

## Seeking past a stalled HTTP range on macOS, 2026-12-21

Run `cargo test --locked -p lexis-core --lib a_distant_seek_never_reads_the_abandoned_response`.
This replaces the final byte of a response with a reader that fails the
test if touched. It covers the shared Plex and Jellyfin range reader.

For timing, compare the test profile at `f9fccdf4` and this change on the
same Mac. Use a fresh default ureq agent per trial and an HTTP/1.1 server
on loopback serving 8 MiB with Content-Length and Content-Range. Read
256 KiB + 2 MiB − 1 byte sequentially. In the second response send all
but the last byte together, then send that byte immediately or after
350 ms. Time the seek to 6 MiB through reading one correct byte there.
Check three GETs starting at 0, 262144 and 6291456 and that the first two
use the same client port. Six pairs per condition, reversing order on
each pair. One-minute load average 23.58. Times are medians.

| Final byte | Before | Drop incomplete response | Trials opening a second connection before → after |
| --- | ---: | ---: | ---: |
| Immediate | 0.336 ms | 0.288 ms | 0/6 → 1/6 |
| Delayed | 352.614 ms | 0.375 ms | 0/6 → 6/6 |

With no delay the reader can already have buffered the last byte. The
small timing difference under load does not establish a speedup there.
A new connection can cost more over TLS or a distant network. This
measures the reader only. A read already blocked in the socket and short
forward skips within the current response still depend on that response.

## Delayed Jellyfin catalogue and episode playback on macOS

Use Node 22.4+, ffprobe, the host and matching helpers from the same
engine revision, and a cached Lexis embedding model. Keep the system
runtime temporary directory for helper IPC. The local Matroska clip
must contain audio and live on the same volume as the output.
Build the muted UI as above. Each run needs a fresh profile.

```sh
for i in 1 2 3; do
  node benches/jellyfin.mjs "$LEXIS" "$MUTED_UI" "$OUT/jellyfin-$i" "$REMUX" "$MODEL"
done
```

A loopback fixture serves one series with one episode. It withholds the
catalogue until Series displays an empty grid. The driver visits the tab
once. `catalogueMs` runs from releasing the response to clicking the first
card, including a 50 ms polling interval. The server requires its synthetic
access token in a header. The driver checks the request URLs and the first
video source for that token. Reports omit URLs and credentials.

`first.ms` measures Play to the first callback. It must report PTS zero
and one presented frame, with zero before registration. The video must
stay muted and retain the same selected track. Each seek compares the
first callback with the preceding or equal ffprobe packet PTS within
0.5 ms. `ranges` lists the offsets served with HTTP 206. A seek can hit
cached data, so `rangeIndex` only marks where its observation began.
These measurements cover local HTTP playback and callback timing.
They exclude hardware scanout, speaker output and real server latency.

### Synchronous range reads during Jellyfin seeks, 2026-12-21

Use the same muted UI, model and host setup. Extend the synthetic 4.021 s
`remux-av.mkv` fixture by stream copy (FFmpeg 9.1). The resulting file
here was 443,181,698 bytes, 1,448.996 s, 34,560 distinct 4K HDR video
timestamps, with TrueHD, DTS, E-AC-3 and AAC tracks. Reuse that file
across runs. Run each mode in three pairs, alternating AB, BA, AB with
a new output directory per invocation.

```sh
ffmpeg -stream_loop 359 -i remux-av.mkv -map 0 -c copy "$OUT/long.mkv"
node benches/jellyfin.mjs "$LEXIS" "$MUTED_UI" "$OUT/$RUN" "$OUT/long.mkv" "$MODEL" "$MODE"
```

Both modes wait 10 ms before each video response. In `stall`, when
two consecutive 2 MiB ranges are adjacent, the server holds the final
byte of the second for 350 ms. The report lists the zero-based range
indices where the server reached this delay. At least one such range
must have been requested during the seek sequence. The delay can
overlap playback or a discarded request. `connections` counts distinct
media sockets. Omitting the mode preserves the three-seek smoke test.

A was the archived pre-change release (host SHA-256
`91c293949b32f5c230bb221bd352fc86097f1a5d23801ffc1d2a91dc7bd6f778`).
B was Lexis `9589d2c5`, built with Stitch `b5948fc102`, reusing A's helpers.
Neither run includes the subsequent Stitch index scheduling change.
The Mac was compiling in parallel (one-minute load 45.89–49.63).
The 12 targets matched in all 12 runs and all 144 first callback PTS
matched ffprobe exactly. Pool 36 seeks per cell for the median and
nearest-rank p95. Socket counts are medians per run.

| Mode | Host | Median ms | p95 ms | Over 300 ms | Sockets |
| --- | --- | ---: | ---: | ---: | ---: |
| steady | A | 57.15 | 78.2 | 0/36 | 2 |
| steady | B | 53.0 | 77.4 | 0/36 | 12 |
| stall | A | 383.9 | 408.4 | 33/36 | 1 |
| stall | B | 62.0 | 395.8 | 12/36 | 9 |

```text
Seeks over 300 ms under stall (one block per seek)
A  █████████████████████████████████  33/36
B  ████████████                       12/36
```

Two exploratory A runs with an earlier delay injector timed out
waiting for callbacks on seeks 1 and 9. Their cause remains unresolved.
The table covers the complete paired series with the final driver.
The server reached the delay on 36 responses with A and 28 with B,
including startup. The request sequences determine which responses
qualify, so individual seeks did not all face the same delay.
The steady difference is too small to interpret under this load.
The delayed p95 remains near 400 ms and the extra sockets may cost
more on a remote TLS connection. This fixture measures a loopback
Jellyfin simulation, with no evidence about physical output or Infuse.

#### Sampling a stalled Jellyfin seek

To distinguish time spent reading a socket from time spent idle in the
media worker, repeat B once with `-stream_loop 99` and change the
350 ms sleep to 1,600 ms in a diagnostic copy of the driver. Use a fresh
ffprobe scan. With the Node process's monotonic clock, log each video GET,
the start and end of the sleep, and the return of the DevTools evaluation
that sets `currentTime`. At that return, arm a 200 ms timer and cancel it
when the frame arrives. The first time it fires, run
`sample "$LEXIS_PID" 1 5 -file worker.txt` on the spawned host. Keep this
run separate from the paired timings above.

All 12 first callback timestamps matched. On the first seek the
`lexis.media.io` thread was in `__recvfrom` for 147 of 150 samples.
The first GET after the server resumed continued at byte 4,456,448,
followed by the index and then the target. On the seven seeks over one
second (median 1,643.1 ms), the first GET after DevTools acknowledged
the seek arrived 0.29–2.21 ms after the server's sleep ended (median
0.61 ms). The other five seeks took 44.2 ms in the median. Two needed
no new GET and two completed while an older response was still held.

The server logged its wakeup before yielding the byte. This does not
measure when the client received it. The stripped host's stack identifies
neither the socket nor the Rust caller. Only the first seek was sampled.

### First range after a remote seek, 2026-12-21

On an M4 Pro running macOS 27.2.1, compare release Lexis `0d4f4b29`
(A) with the same host requesting the first read size after a jump,
bounded to 256–512 KiB (B). Both used Stitch `b5948fc102`, the same
muted UI, fresh profiles, a cached model and saved timestamps for the
600.021 s DTS-HD MA remux. One-minute load was 8.19–15.87. Run six
pairs in AB BA AB BA AB BA order. A1 preceded the candidate build.

For this diagnostic, modify the loopback fixture before launch. Serve
the first 96 MiB, the last 2 MiB and 96 MiB from each target range
start (2589436211, 1312678207, 2508452900) out of memory. Reject reads
outside these windows. Record the start and length of each requested
range. Delay each video response by 10 ms before sending its headers.
Find each target start between its observation index and the next
one, skipping outstanding reads and the Matroska index. Count the
contiguous requests covering the first 512 KiB there.

| Metric | A | B |
| --- | ---: | ---: |
| Requests for first 512 KiB across 18 jumps | 36 | 18 |
| Median total range requests per launch | 49 | 49.5 |
| Correct first callback PTS | 18/18 | 18/18 |
| Median of six run median seek times (ms) | 125.95 | 115.85 |
| Median play to first callback (ms) | 1279.25 | 991.00 |

Seek time by pair in ms, one block per 5 ms saved (rounded).

```text
Pair      A       B      A minus B
 1      126.3   116.0    ██  10.3
 2      127.8   119.0    ██   8.8
 3      127.8   107.1    ████ 20.7
 4      125.6   116.4    ██   9.2
 5      123.8   115.7    ██   8.1
 6      118.6   112.2    █    6.4
```

The median paired difference of run medians was 9.0 ms. Comparing
each corresponding target instead, 14 of 18 improved with a median
difference of 5.7 ms. Only the first buffer consistently required fewer
requests. The initial 18 ranges were identical within every pair.
Startup varied widely, with no established gain. A short read abandoned
after a jump can now leave up to 256 KiB more in flight. Opening still
requests 256 KiB and sequential growth still stops at 4 MiB.

Three additional B launches using the ordinary file-backed fixture
without added delay matched 9/9 callback PTS, pooled median 88.4 ms.
No fixture token appeared in the request URLs. Neither setup measures
a remote server, physical presentation or audible synchronization.

### Private app origin, 2026-12-21

Run the loopback Jellyfin fixture on an M4 Pro with the optimized
dev host built from the source later committed as Lexis `21327641`
and Stitch `2ec397287e`. The app UI
uses the private origin. Alternate the two 600.021 s remuxes below,
TrueHD first, for three pairs with fresh profiles. Concurrent builds
put one-minute loads at 28.64–31.18. Times are medians in ms, using
the median of three per-run medians for seek.

| First track | Catalogue to card | Play to first callback | Seek | Correct PTS |
| --- | ---: | ---: | ---: | ---: |
| TrueHD | 476.4 | 121.3 | 104.6 | 9/9 |
| DTS-HD MA | 490.0 | 192.1 | 99.3 | 9/9 |

All six first callbacks reported frame one at PTS zero. Each run
served 36–47 ranges. The synthetic token never appeared in the
checked URLs. These runs exercise the native integration with a
local fixture. Comparing them with the earlier loopback measurements
cannot isolate the cost of switching origins.

### Loopback results, 2026-12-20

Lexis `9784024e`, Stitch `946fd98d3c`, optimized dev profile on an M4 Pro
under concurrent builds. Use the same 600.021 s HEVC Main 10 PQ remuxes
with PGS and three audio tracks. Alternate TrueHD first, then DTS-HD MA
for three pairs. Times in ms are medians of three runs. Seek time is
the median of the three per-run medians.

| First track | Catalogue to card | Play to first callback | Seek | Correct PTS |
| --- | ---: | ---: | ---: | ---: |
| TrueHD | 466.7 | 98.1 | 86.1 | 9/9 |
| DTS-HD MA | 470.2 | 96.6 | 88.9 | 9/9 |

All six profiles reached frame one at PTS zero. Each served 59–66 range
responses. The control host with Stitch `434274efd8` reached the first
frame but lacked `audioTracks` in all six runs, preventing a paired seek
comparison. On a separate 4.021 s four-track clip, the first run reported
frame 96 at 3.962 s after 5,489.9 ms. Three repeats reached frame one.
This failure remains unresolved.

### Paired loopback runs on the seek candidate

Compare `946fd98d3c` with `2a08d52ba9` using the same Lexis build recipe,
UI and inputs above, adding the short clip before each pair of remuxes.
Run the candidate first in rounds one and three. Each arm returned the
first callback at PTS zero in 9/9 runs and matched 27/27 seek timestamps.
The separate short-clip failure above did not recur on either arm.
Median times in ms under concurrent builds follow the same method.

| Clip | Play to first callback | Seek |
| --- | ---: | ---: |
| 4.021 s | 109.6 → 126.4 | 39.1 → 35.5 |
| TrueHD | 107.1 → 108.6 | 87.2 → 87.2 |
| DTS-HD MA | 112.0 → 101.0 | 90.5 → 86.0 |

### Published Stitch revision on loopback

Repeat the same three pairs against `946fd98d3c` with the published
`9b3db6aac2` and matching helper programs on the internal SSD. Both
builds returned frame one at PTS zero in 9/9 launches and matched
27/27 seek timestamps. The table gives medians in ms under concurrent builds.

| Clip | Play to first callback | Seek |
| --- | ---: | ---: |
| 4.021 s | 108.5 → 177.9 | 43.0 → 38.7 |
| TrueHD | 116.3 → 115.1 | 84.6 → 84.8 |
| DTS-HD MA | 130.7 → 109.0 | 85.4 → 86.3 |

The slowest first callbacks took 1,664.7 ms on the control and 443 ms
on the published revision. The short clip took longer to start in all
three pairs. These runs test callback accuracy on a loopback fixture.
They cannot establish startup parity or measure the first visible frame.

#### Short clip with balanced launch order

Repeat just the 4.021 s fixture in six fresh pairs. Start with the control
in odd pairs and the published build in even pairs. Leave
`STITCH_ENGINE_JITLESS` unset. Before Play, sample the page clock seven
times via DevTools. In the existing observer, record elapsed time on video
insertion as well as on the first callback. One-minute load averages
ranged from 19.65 to 22.08 on the M4 Pro.

| Median (ms) | Control | Published | Paired difference |
| --- | ---: | ---: | ---: |
| Play to video insertion | 6.35 | 7.20 | +0.85 |
| Play to first callback | 117.60 | 111.75 | −3.30 |
| Seek | 42.55 | 38.40 | −3.80 |

All 12 starts and 36 seeks returned the expected timestamps. Each
build had the faster first callback in three pairs. The earlier startup
slowdown did not recur consistently. Keep both series separate because
the order, scope and instrumentation changed.

### First direct picture with the delayed episode fixture

Use the signed startup diagnostic described above with `jellyfin.mjs`,
the muted Svelte UI and window restoration disabled for the probe
process. Require a visible document before releasing the catalogue
and reject any visibility loss through the last seek. Alternate three
pairs per input, reversing the starting arm for round two and again
for TrueHD. No surface sampler ran here. One-minute load was 25.06
to 30.37. Each seek entry is the median of three per-run medians.

| Episode input | Play to first callback, ordinary → held (ms) | Seek, ordinary → held (ms) |
| --- | ---: | ---: |
| Short clip | 125.5 → 165.3 | 40.1 → 41.9 |
| DTS-HD MA | 127.3 → 182.1 | 86.0 → 87.0 |
| TrueHD | 112.6 → 171.8 | 93.7 → 87.6 |

All 18 first callbacks reported picture one at PTS zero. All 54 seek
callbacks matched the reference within 0.5 ms. No fixture token appeared
in a request URL or the tested media source URL. Across the nine pairs
the median additional delay was 53.5 ms for the first callback and
1.8 ms for seek. Callbacks do not establish which pixels reached the
display. This loopback fixture does not test a live Jellyfin server.

### Signed engine update on macOS, 2026-12-21

On an M4 Pro running macOS 27.2.1, compare signed arm64 releases with
Stitch 6832f21406 (A) and b5948fc102 (B) on the same USB SSD. Run
`scripts/smoke-app.mjs` with a cached model and five seconds at idle.
All eight launches exited without residual processes. Three warm launches
per build gave a median 83 MiB footprint each and zero median idle wakes/s.
Three warm runs lacked viewport samples, so launch times are inconclusive.

For playback, use the signed executables with the muted benchmark UI,
fresh profiles and the two 600.021 s 4K HDR remuxes. Run `steady 2` in
ABBAAB order per file, alternating files. Wait for a visible Play button
before starting and keep the visibility check throughout playback.
A process-local library disabled macOS window restoration in both arms.
Before obtaining usable A runs, two windows were hidden, one timed out
waiting for visible Play and one failed to start DevTools. After the first
six valid runs, increase the DevTools launch timeout from 20 to 60 seconds
and retain stderr. No playback thresholds changed.

Medians of three runs per row, with total drops including startup.
CPU and estimated power cover the process tree. Memory is the median
of the largest of three footprint samples per run.

| Audio | Build | First callback ms | Drops | CPU % | mW | MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| DTS-HD MA | A | 225.7 | 1 | 3.39 | 95 | 585 |
| DTS-HD MA | B | 424.1 | 0 | 3.49 | 97 | 603 |
| TrueHD | A | 681.4 | 0 | 3.04 | 91 | 579 |
| TrueHD | B | 1098.4 | 0 | 3.74 | 107 | 521 |

All 12 first callbacks reported PTS zero and one presented frame. The
single drop preceded the first snapshot. No further drops or corrupt
frames were reported over the following 10–12 seconds. Concurrent builds
shared the SSD. The slowest B callback took 5883.5 ms. Both B medians
were slower and this run cannot establish the cause.

Run `muted 100` in the same order within each file, TrueHD first.
Reuse ffprobe packet timestamps keyed by device, inode, size and
modification time after the first TrueHD run to avoid repeated 4 GB
scans. Verify the same 100 target PTS values in each report for a file.
All 1,200 first callback timestamps were within 0.5 ms of the expected
PTS. This checks neither displayed pixels nor audible sync.

| Audio | Median seek ms A → B | Median of run p95 ms A → B |
| --- | ---: | ---: |
| DTS-HD MA | 70.20 → 69.35 | 103.3 → 104.6 |
| TrueHD | 80.30 → 72.15 | 380.1 → 107.8 |

The first TrueHD A run had a p95 of 2599.6 ms. Treat these timings
as observations under variable load, without attributing gains to B.

#### First callback versus the first native image

Repeat with `steady 1` on the same Mac, one file at a time in ABBAAB
order. Read the first 32 MiB and last 8 MiB immediately before each
launch. This primes only part of each file. One-minute load averages
were 22.06–27.66. Record metadata delivery in the video insertion
observer. Medians in ms across three launches per row, drops summed.

| Audio | Build | Play to metadata | Metadata to callback | Play to callback | Drops |
| --- | --- | ---: | ---: | ---: | ---: |
| DTS-HD MA | A | 164.9 | 19.1 | 183.2 | 3 |
| DTS-HD MA | B | 192.8 | 87.3 | 285.0 | 0 |
| TrueHD | A | 153.9 | 16.9 | 166.7 | 1 |
| TrueHD | B | 159.9 | 83.0 | 242.9 | 0 |

For a separate native trace, copy the same signed programs and muted UI
to the internal SSD, verify signatures and keep media and profiles on
USB. Alternate tracks, three pairs each, reversing arm order for TrueHD
and again for pair two. Use the diagnostic surface sampler described
above. Match the central 512 × 256 luma crop against decoded references
for the first 120 pictures and check PQ and BT.2020 tags at observed
indices 0, 24 and 144. Reject hidden windows. Bracket seven page clock
readings with host timestamps, allowing 0.1 ms per side for page clock
rounding. Use the midpoint of the intersection, at most 0.39 ms wide.
Sampling and pixel copies add overhead. These times describe the first
observed renderer buffer, including cases where picture zero was missed.
They cannot establish when the panel lit up.

```text
First observed surface minus first callback (ms, positive means callback came first)
                 DTS-HD MA                 TrueHD
A          +91.8  +59.4  +66.2       +57.9  +59.9  +48.6
B           -2.6  +13.2   -2.2        -0.3   +0.4   -0.4

Median absolute gap (each block represents about 2 ms)
A  ██████████████████████████████  59.65
B  █                                1.28
```

All 12 callbacks claimed frame one at PTS zero. A missed six of 720
picture observations and reported three native drops. B missed none
and reported zero drops. All 36 HDR checks passed. Median Play to first
surface was 369.68 ms for A and 345.45 ms for B, but the median within-pair
difference was **+37.58 ms** for B. The corresponding callback difference
was +87.20 ms. The callback tracked the renderer more closely in B.
These measurements do not establish faster startup.

#### Preparing the synchronizer after Play

Use only the signed B build above. In both arms signal a diagnostic
worker immediately after the Play click returns to the driver. In the
prepared arm, create a temporary render synchronizer on that worker,
set its rate to zero at the current host time and release it. Leave the
real display layer, clock and sample marks alone. Repeat the six native
pairs above and reverse every pair in a second series. One-minute load
averages ranged from 12.39 to 26.37. The worker started a median 1.40 ms
after Play in the prepared arm. Timing includes the preparation.

| Median paired difference, prepared minus control (ms) | First series | Reversed | All 12 pairs |
| --- | ---: | ---: | ---: |
| Time inside video addRenderer | −76.08 | −33.35 | −46.35 |
| Play to layer readiness notification | −80.00 | −34.41 | −49.49 |
| Play to first observed surface | −80.02 | −31.87 | −49.36 |
| Play to picture 119 | −80.52 | −35.94 | −53.44 |

The first surface arrived earlier in 11 pairs and 185.4 ms later in
one. The prepared runs had all 1,440 observations in order and zero
native drops. One DTS-HD MA control reported one native drop and
missed observations 0–6. Its first surface arrived 301 ms after layer
readiness. A TrueHD control produced an extra observation of picture
15 before 7, with the same surface ID and seed again at 15. The strict
ordering check failed. Retain both runs in the timing table. Sampling
a reused surface cannot establish that the panel showed the extra
picture. The driver does not measure when the engine opens the file,
so this experiment alone cannot justify shipping preparation.

#### Moving the trigger into Rust

Repeat both orders with a single signed diagnostic executable using
the same pin. Keep the driver worker inactive in both arms. Switch on
one asynchronous initialization per process in the candidate at
`Player::open`, immediately after the initial file pump for a video
element. The dispatch queue owns and releases the temporary clock.
One-minute load averages ranged from 9.37 to 39.89.

| Paired median in ms | First six pairs | Reversed six | All 12 |
| --- | ---: | ---: | ---: |
| Play to first surface | −2.53 | +5.70 | −2.53 |
| Play to picture 119 | −2.91 | −28.58 | −2.91 |

Both arms had one native drop, both in the reversed series on DTS-HD MA.
The control missed eight observations and the candidate missed 15.
Both failed the zero-drop target. The measured difference fell short of
the experimental 20 ms startup savings target. A video element can
open for preload without play intent. Discard this trigger. In Lexis, waiting for the engine Play
command would also be late because the player requests playback on
metadata delivery, after renderer attachment.

#### Explicit playback request in Lexis

Build a second signed Rust diagnostic. Move the same one-time dispatch
to the Lexis play handler after resolving the requested file ID and
before opening the stream. Leave the driver signal inactive. Compare
off and on in that binary only, using both orders and the same two
remuxes. One-minute load averages ranged from 12.25 to 22.04. The
largest page-to-host clock intersection was 0.94 ms wide.

| Paired median in ms | First six pairs | Reversed six | All 12 |
| --- | ---: | ---: | ---: |
| Play to first surface | −28.93 | −52.45 | −34.04 |
| Play to picture 119 | −29.79 | −57.67 | −37.35 |

```text
Play to first observed surface, median ms (each block ~10 ms)
DTS-HD MA  off  ████████████████████████    236.6
            on  ██████████████████████      215.1
TrueHD     off  ██████████████████████████  262.8
            on  ███████████████████████     225.3
```

Ten of 12 pairs were faster. The two slower starts cost 9.9 and 79.9 ms.
All 2,880 expected picture observations were present and ordered across
the 24 starts. Both arms reported zero native drops and zero corruption.
The first 120 pictures cover about five seconds of each file.

This is a candidate for an idle-machine comparison. A failed stream open
could consume the single preparation. No timing here covers audio output,
a second play in the same process, or an Apple TV. None of the three
diagnostic triggers is enabled in the shipping builds.

#### After successful Stitch source registration

Repeat both orders in another signed diagnostic. Dispatch from the
Stitch branch of the Lexis media bridge immediately after source
registration succeeds. This excludes failed stream opens, registration
errors and the HTTP fallback. Use the same binary for both arms and
disable the earlier triggers. One-minute load averages were 8.79–26.15.

| Median Play to first surface (ms) | Off | On |
| --- | ---: | ---: |
| DTS-HD MA | 240.59 | 206.14 |
| TrueHD | 248.45 | 217.66 |

The paired median difference was −23.03 ms in the first order and
−44.85 ms in reverse. Across the 12 pairs it was −39.95 ms for the
first surface and −35.01 ms for picture 119. All measured first-surface
differences favored preparation, but the smallest (0.4 ms) was within
sampling uncertainty. The largest clock intersection was 0.61 ms wide.
Both arms returned all 1,440 expected picture observations in order
and reported no drops or corruption. This result under load warrants
an idle-machine check before shipping. Compare only within this binary.

#### Signed candidate without the diagnostic switch

Compare two separate arm64 binaries built from the same pin. Keep the
original signed B executable as control. In the candidate call the
one-time preparation directly after successful source registration.
Repeat the first six pairs above with the same external surface probe
and muted UI. One-minute load averages ranged from 9.46 to 20.13.

| Time from Play (ms) | Control median | Candidate median | Paired median change |
| --- | ---: | ---: | ---: |
| First callback | 256.95 | 193.90 | −52.05 |
| First observed surface | 255.52 | 197.42 | −47.37 |
| Picture 119 | 5211.96 | 5152.51 | −50.32 |

All 12 starts returned the expected first 120 pictures in order, with
zero native drops or corruption. The signed candidate remained
152,506,809 bytes. One control took 539.0 ms to reach the first surface.
Keep these loaded-machine results separate from an idle release gate.
Cancellation after registration can still start the one-time setup.

#### After closing the player

Use the same signed builds and muted 600 s HDR Matroska clip with DTS-HD
MA. Disable window restoration for the process and keep the window visible.
Start six processes in ABBAAB order (A control, B candidate). In each,
open the title, play twice from PTS zero and close with the player button
each time. Check track selection and read cumulative renderer counters
after two frame-count advances past the first nonzero sample taken at or
after 1.5 s. These counters end before close and do not date a drop.

On the title page before Play and after each close, settle for 3.5 s,
then sample the same process tree twice, 5 s apart. Sum user and system
CPU deltas per process relative to elapsed time (100% is one core).
Sum physical footprints at the second sample, including the additional
media process after playback. Report medians of three launches per arm.
The system was busy throughout. These are diagnostic observations only.

With a fresh profile and locally cached model per process, indexing
reached the end of the semantic pass in only two of six logs. After the
second close, one control still used 13.72% CPU despite zero package idle
wakeups. The candidate reported two dropped frames on its first process's
second play. The other eleven plays reported none. No corruption was
reported. Do not treat fresh-profile numbers as steady-state idle cost.

Repeat with the same already indexed profile across all six launches.
This allows order effects. All 12 plays reported zero drops and zero
corruption through the final snapshot (2.13–3.16 s of media time).

| Indexed profile | Control CPU | Candidate CPU | Control MiB | Candidate MiB |
| --- | ---: | ---: | ---: | ---: |
| Before Play | 0.865% | 0.867% | 89.3 | 89.8 |
| After first close | 0.029% | 0.008% | 292.3 | 325.1 |
| After second close | 0.024% | 0.130% | 303.0 | 335.7 |

After the second close, the median sum of instruction deltas across the
tree was 5.58 million for the control and 20.29 million for the candidate
over 5 s. Both had zero package idle wakeups. The extra footprint and
work need isolation before integration. Two closes cannot establish a leak.

To isolate preparation, repeat on the indexed profile with the earlier
single diagnostic executable (SHA-256 prefix `f40396c81cc2`). Leave
`DIAG_CLOCK` unset for A and set it to 1 for B. Run BAABABBA, pairing
adjacent launches. Take a host VM map only after the final sample.
All 16 plays reported zero drops and corruption. After the second close
the median tree footprints were 307.29 and 314.53 MiB. The four paired
changes ranged from −46.61 to +22.39 MiB with a median of +2.20 MiB.
Median instruction counts over the second post-close window were 11.39
and 7.22 million respectively. This run did not reproduce the earlier
32.7 MiB difference or consistently higher instruction count. Both arms
still retained over 200 MiB above their initial median footprints.

#### Explicit release on player teardown

Keep the signed candidate and indexed profile fixed. Compare the old
muted UI (A) with the same build after replacing pause on exit with
source removal and `load()` on teardown (B). Repeat ABBAAB as above,
pairing adjacent launches. Hold a reference to the video until the
detail page returns, record its state, then release the reference before
the settling interval. This checks teardown independently of GC.

All six control closes left the disconnected video with a source,
`NETWORK_LOADING` and `HAVE_ENOUGH_DATA`. All six changed closes had no
source, `NETWORK_EMPTY` and `HAVE_NOTHING`. The browser regression test
also checks the saved position after retrying from a 60 s resume point.

| Process tree footprint (MiB) | A median | B median | Paired median change |
| --- | ---: | ---: | ---: |
| Before Play | 91.8 | 92.0 | +0.2 |
| After first close | 324.2 | 231.6 | −94.0 |
| After second close | 379.7 | 238.6 | −153.2 |

All three pairs used less memory after the second close. Median tree
instructions over 5 s went from 4.55 to 14.66 million after the first
close and from 28.43 to 3.10 million after the second. Idle work remains.
All 12 short plays reported zero drops and corruption. The first Play
callback medians were 170.8 and 290.4 ms, and replay medians were 23.5
and 30.0 ms. One-minute load averages ranged from 20.31 to 24.24.
Repeat on an idle machine before drawing latency conclusions.

#### Measuring the minute after playback

Use the same probe and cached model as for steady playback. Build
the muted UI with `node ui/bench.mjs` and keep its window visible.

```sh
LEXIS_USAGE="$OUT/usage" LEXIS_MODEL="$MODEL" node benches/seek.mjs \
  "$LEXIS" ui/dist-muted "$OUT/idle-1" idle 1 "$REMUX"
```

The count selects playback intervals, as in `steady`. After the last
reading the driver clicks Back, waits for the title page, checks that
the detached video has no source or media state and releases its
references. It checks indexing via bootstrap, allowing up to 120 s for
the scan and background pass to finish. It disconnects DevTools since
an idle connection triggers a ping after 30 s. Settling targets 30 s or
longer and includes a quiet second after the connection closes. The
measured interval starts after `summary.source.settleMs`. Four
process-tree snapshots spaced 20 s apart populate `afterClose`. The
aggregate is `summary.afterClose`. The driver reconnects to check
indexing and the page after the last sample. A pass that starts and
finishes between checks can escape detection. The driver checks the
video element but does not confirm the response to the stop request.

An earlier run with DevTools connected on an M4 Pro with macOS
27.2.1 used release host 9474e6fe and Stitch b5948fc102 with clock
preparation enabled (since discarded), the muted UI at fb60aaa4 and
the 600.021 s HEVC 4K HDR BT.2020 PQ Matroska with DTS-HD MA. The app
and UI ran from internal storage, media and a fresh profile with a
cached model from external storage. Window restoration was disabled
for this process. Other builds were active.

After 30.001 s of settling, the five processes used 0.0173% of one
core over 60.022 s and ended at 185.50 MiB of combined physical
footprint. All 24 interrupt wakeups and 27,976,560 instructions came
from the host. The four children recorded zero of each. No package
idle wakeups were recorded, which alone cannot establish inactivity
on a busy machine. This single window cannot measure a performance
change or establish the behavior of the shipping build.

The follow-up used the same setup with the release host rebuilt
from c04f85bf and unmodified Stitch b5948fc102, without clock
preparation. Three pairs used fresh profiles in connected/disconnected,
disconnected/connected, connected/disconnected order. Each run used
one muted playback interval. Settling took 30.0–42.7 s, followed by
60.01–60.52 s of observation. The machine was shared with other work.

| Median over three runs | Connected | Disconnected |
| --- | ---: | ---: |
| DevTools session threads per snapshot | 2 | 0 |
| Interrupt wakeups (range) | 12 (7–20) | 25 (2–76) |
| Instructions | 12,246,661 | 28,236,826 |
| CPU (% of one core) | 0.00735 | 0.01594 |
| End footprint (MiB) | 223.91 | 230.38 |

For this check a diagnostic probe also enumerated the host threads
with `PROC_PIDLISTTHREADS` and `PROC_PIDTHREADINFO` before each process
sample. Both `stitch-devtools-connect` and `stitch-devtools-write` were
present in all 12 connected snapshots and absent in all 12 disconnected
ones. The listener remains. The named `stitch` thread accrued no
measurable CPU time. All four child processes recorded zero additional
instructions and interrupt wakeups in all six windows. In the busiest
disconnected window, the main thread used 31.034 ms of CPU and
`com.apple.NSEventThread` used 5.065 ms. These counters cannot assign
wakeups to individual threads. Disconnecting removes inspection traffic
from the measurement. The results show no overall CPU or wakeup gain.

#### Twelve closes in one process

Repeat the changed UI above (Lexis `fb60aaa4`, same signed candidate,
already indexed profile) without relaunching between plays. Use the same
muted 4K HDR clip, close after the fresh quality reading (3.05–3.13 s
of media time), then wait 3.5 s and measure for 5 s as above. After
cycle twelve wait another 22 s and repeat that 3.5 + 5 s procedure
without playing. The initial one-minute load average was 25.91.

![Lexis host and child footprints after twelve closes](close-macos.svg)

All 12 starts returned PTS zero on the first callback. All 12 closes
cleared the source, network and ready states. The renderer reported no
drops or corruption through the final snapshot of each play. Median
tree footprint was 196.3 MiB over closes 1–3 and 206.4 MiB over 10–12.
The last reading fell to 157.6 MiB, still above the initial 90.0 MiB.
About 74,000 host instructions ran in the last 5 s despite zero package
idle wakeups. This single run establishes neither a memory bound nor
complete inactivity.

#### Rechecking clock preparation with the updated UI

Repeat the single-executable diagnostic with the release-on-close UI
and one shared indexed profile. Run four adjacent pairs (AB BA BA AB)
of muted DTS-HD MA starts, with no explicit file pre-read. One control
timed out before playback during setup. Restart the entire series with
the UI on the internal SSD, a longer DevTools timeout and the same
media and profile on the external SSD. One-minute load averages at
launch ranged from 10.16 to 10.84.

| Timing (ms) | Off median | On median | Paired median change |
| --- | ---: | ---: | ---: |
| Renderer attachment duration | 308.09 | 420.24 | +44.54 |
| First callback | 429.25 | 544.00 | +43.25 |
| First observed surface | 429.96 | 546.36 | +45.30 |
| Picture 119 | 5388.63 | 5504.64 | +43.03 |

All 960 expected pictures were observed in order with PQ and BT.2020
checks and no reported drops or corruption. Only one of four pairs
reached the first surface sooner with preparation. Attachment alone
ranged from 41 to 506 ms. Keep preparation out of the release until the
gain reproduces under controlled load. These measurements cannot isolate
a UI effect from changes in load, profile state or storage.

## Cancelled playback reads on macOS, 2026-12-21

Run `cargo test --release --locked -p lexis-app --lib cancelled_ranges_leave_only_live_reads`.
The test drives the Rust callbacks directly with a one-byte source. Complete
4,096 distinct ranges and then deliver each close after completion. Count
remaining stream IDs. Next, leave one read at the head, open and cancel
4,096 more ranges without letting the reader advance, and count queued jobs.
Finally cancel the head and check that completing it again cannot remove its
successor.

| Retained items | Before | Live queue |
| --- | ---: | ---: |
| IDs after late closes | 4,096 | 0 |
| Jobs including the live read | 4,097 | 1 |

Counts are medians of three runs per revision in an isolated callback harness
with a stand-in stream and text descriptor. The harness also exercised 512
requests across a waiting reader and a producer, alternating matching and
invalid paths, then checked for exit after release. These are counts of
retained items under forced event ordering. They do not measure process
memory, network latency or how often this ordering occurs during playback.

The release test reproduced the same counts in three runs per revision.
For the app check use the muted `scrub` command above with the ten-minute
4K HEVC DTS-HD Matroska fixture on the shared external SSD, cached PTS,
fresh profiles and identical Stitch b5948fc102 helpers. Compare Lexis
89a510f5 (A) to the live queue (B). Alternate AB and BA for six pairs
of 16 series, then BA and AB for two longer pairs of 64. One-minute load
averages ranged from 6.54 to 25.68. Pool the final callbacks per version
within each set. All 448 timestamps matched the requested frames.

| Series per process | Version | Final replacements | Median ms | p95 ms |
| ---: | --- | ---: | ---: | ---: |
| 16 | A | 93/96 | 85.35 | 119.8 |
| 16 | B | 94/96 | 88.40 | 154.6 |
| 64 | A | 119/128 | 96.00 | 141.9 |
| 64 | B | 123/128 | 95.25 | 139.0 |

The short runs had a higher p95 with B. This did not repeat in the longer
runs. For targets where both versions replaced a pending preview, median
paired differences were +3.0 ms (91 pairs) and −0.35 ms (116 pairs).
No latency improvement is established. Keep the initial unpaired 30-series
runs separate. A reached 474.2 ms p95, B reached 5,775.2 ms during competing
builds, and both had 30 correct timestamps. The cause of the long delays
remains unverified. Three additional file-backed loopback Jellyfin runs on
B returned all nine expected timestamps. None of these checks measures
displayed pixels or sound.

## Apple TV comparison protocol

No paired device results are available yet. Keep the simulator and macOS
figures above separate from this comparison. Use the same physical Apple TV,
tvOS build, display, refresh rate, HDR mode, wired network and server for both
players. Record app versions, the Lexis and Stitch revisions, output settings,
temperature at the start, and the measurement tool and sampling interval for
each metric. Identify media by an opaque sample ID. Retain no server URL,
user name, title, access token or session cookie in the report.

Run the 4K HDR film, the Blu-ray remux with DTS-HD MA, the same remux with
TrueHD, and a Jellyfin episode as separate cases. Record container, codec,
frame rate, dynamic range, audio and subtitle selections, file size and
duration. Confirm direct play at the server. Separate transcoding, cold
launch, warm launch and cached playback. Compare only matching conditions.
Keep the audio path active with the output muted downstream and no microphone.

For each case collect at least five valid pairs per metric, alternating which app runs first.
Use the same starting position and the same list of 20 forward and backward
seeks for each pair. Include keyframe and between-keyframe targets. Save raw
measurements outside the repository. Publish the median of per-run values,
the number of valid pairs, failures and the worst run. Compute the median
of the paired differences (Lexis minus Infuse), using absolute values for
offset and drift. Keep failures even when the pair lacks other metrics. Plot both apps side by
side with a zero baseline and units. Do not rank missing measurements.

| Metric | Measurement |
| --- | --- |
| Startup (ms) | Play input to the first visible frame of the requested film, excluding posters and spinners. |
| Seek (ms) | Time the first new visible frame after input. Require PTS ≤ target < following PTS. Fail an incorrect first frame even if corrected later, or a wait over 10 s. Report median and p95 per run. |
| Dropped frames | Compare source and presented frame sequences over the same uninterrupted ten minutes. Exclude refresh repeats and decoder preroll. |
| A/V offset (ms) | Compare matched audio and video events on a common presentation clock. Record clock precision and subtract the source offset for each event. Report maximum absolute offset and signed drift. Require every measured offset below 20 ms. |
| CPU (core-seconds/min) | Sum CPU time across the app and its helpers for the same playback window, divided by elapsed minutes. |
| Energy (J/min) | Integrate measured device power for the same window and report the idle baseline separately. Keep relative energy scores separate from joules. |
| Memory (MiB) | Record peak and steady physical footprint with the same accounting for shared buffers and helpers. |

Use the same observation point for both players. When a device trace cannot
expose a metric for either app, mark the pair unavailable. In particular,
a decoded click or a callback alone cannot establish output sync or visible
seek accuracy. A case passes only with all metrics measured, no playback
failure, no wrong frame, zero drops, the A/V bound met, and Lexis matching or
beating Infuse on every metric (median paired difference ≤ 0).

### Hardware decoder probe, 2026-12-21

A separate UIKit probe used Stitch media b5948fc102 on AppleTV14,1 with
tvOS 27.3. The four-second synthetic HEVC Matroska clip had SHA-256
`ac57b3f4364e1a7f359c6681ea5c11e172925e39a22853be2bac88db082528a5`.
Each seek opened a fresh VideoToolbox decoder at the indexed sync sample.
All three sessions reported hardware acceleration and produced 3840 × 2160
10-bit video-range IOSurfaces tagged BT.2020 PQ. Metal wrote a PTS marker
and its complement to the luma plane before enqueue. The paused renderer
returned these markers after the probe waited two seconds.

| Target (ms) | Sync (ms) | Renderer PTS (ms) | Following PTS (ms) | Decoded / submitted |
| ---: | ---: | ---: | ---: | ---: |
| 3200 | 3003 | 3170 | 3212 | 24 / 24 |
| 1800 | 1001 | 1793 | 1835 | 72 / 77 |
| 200 | 0 | 167 | 209 | 96 / 96 |

No buffer-consumption notification arrived before the deadline. The probe
then had no time left to observe refreshes. All three visible seek timings
are unavailable. TrueHD and DTS each produced 192,000 six-channel PCM frames
at 48 kHz in memory. Audio output and A/V offset remain unmeasured.

On Mac16,8 with macOS 27.2.1 the same five missing-reference errors occurred
at 876, 792, 834, 918 and 959 ms. These HEVC leading pictures depend on a
group before the 1001 ms clean random access point. In the revised probe,
skip only clear samples containing exclusively RASL slices (types 8 and 9)
before that initial point in presentation order. Compare SHA-256 over active
Y and UV rows before marking, by target and PTS. All 192 decoded outputs
matched across both runs, covering 96 timestamps and three distinct images.

With the consumption notification deliberately disabled, run three pairs
in AB, BA, AB order, three seeks per run. Starting the display link on
readiness independently of consumption gave two refresh callbacks in 9/9
seeks versus 0/9. Median time from enqueue to the end of the observation
fell from 2004.28 to 18.84 ms. The offscreen Mac renderer returned no
displayed buffer. These results validate probe scheduling only. The revised
probe still needs a device run.

## Standalone macOS launch and idle, 2026-12-20

Release bundle built from the integrated Lexis sources (helper selection
in `fbc64493`) and Stitch `434274efd8` on an M4 Pro with other builds
running. The ad-hoc signed app occupied 148,836 KiB. Three pairs of
windowed launches using the smoke script gave median times of **311 ms**
with fresh data and **249 ms** on relaunch to detect a Home card. The
first fresh launch took 1,919 ms. All six runs checked Settings, the
session and shutdown. A fresh data directory does not clear OS caches.

The previous three-second delay sampled indexing in all three trials
with a cached search model and a fresh database. Use the script's
scan and pass completion checks before taking the idle sample. With
the same five mock media files and a copy of the same model cache per
trial, the median wait for indexing after the navigation checks was
36.377 s (range 34.717–43.261 s). The app and helpers then measured
0.0%, 0.0% and 0.1% CPU across five-second windows, zero idle wakeups
and 193 MiB median physical footprint. The earlier 403 MiB median
included indexing. The difference reflects the measurement window.
No process survived shutdown in either series.

From the Lexis root with the pinned build environment, use a new
directory for each pair and repeat the same command for the warm run.
Keep the system temporary directory for the running app.

```sh
scripts/bundle-macos.sh "$out"
node scripts/smoke-app.mjs "$out/Lexis.app" "$out/pair-1" 5
```

### First launch with a cached model, 2026-12-20

To separate the network transfer from indexing, copy only the model
directory from a completed run into each new profile before its first
launch. A cold run here means the library database does not exist.
On APFS, use the same volume for both directories.

```sh
mkdir -p "$pair/data/cache"
cp -cR "$completed/data/cache/model" "$pair/data/cache/"
node scripts/smoke-app.mjs "$app" "$pair" 5
node scripts/smoke-app.mjs "$app" "$pair" 5
```

With only the model cache present, the old driver skipped fixture creation
and timed out on the home screen in all three trials. The revised driver
completed all three pairs. Release Lexis `4dba4a80`, Stitch `1bbad2f642`,
M4 Pro under concurrent load. Each row gives the median of three launches.

| Library | First card | Index wait | Idle CPU | Idle footprint |
| --- | ---: | ---: | ---: | ---: |
| New | 166 ms | 1,007 ms | 0.1% | 194 MiB |
| Reopened | 159 ms | 1 ms | 0.1% | 92 MiB |

The slowest first card took 952 ms. All six five-second idle samples
reported zero wakeups per second and no processes remained after exit.
Separate runs without a cached model waited 95.983 s for indexing once
and exceeded the 120 s limit once while fetching weights. Keep these
outcomes separate when measuring a first install.

### Signed macOS reference bundle

Apply the build changes from `d67498b8` to Lexis `054357ba` to use
Stitch `946fd98d3c`. The app occupies 149,524 KiB on APFS.
The main executable accounts for 117,832 KiB. The bundle passed
`codesign --verify --deep --strict`. Repeat the cached-model procedure
above on the internal SSD under concurrent builds, three pairs with
a five-second idle sample per launch.

| Library | First card | Index wait | Idle CPU | Idle footprint |
| --- | ---: | ---: | ---: | ---: |
| New | 383 ms | 2,012 ms | 0.1% | 191 MiB |
| Reopened | 247 ms | 2 ms | 0.0% | 69 MiB |

All six launches reported zero wakeups per second and no remaining
processes after exit. The slowest first card took 1,780 ms. These
measurements cover the home screen with synthetic library entries.

### Private-origin macOS release, 2026-12-21

Lexis `c1d07db7` with Stitch `b782db8ad2`, M4 Pro. The release executable
and helpers were built offline. The UI was rebuilt before packaging
and compared byte for byte with the packaged assets. The ad-hoc signed
app passed `codesign --verify --deep --strict`. Its installed size on
the internal SSD was 150,364 KiB, including 118,672 KiB for the host.

Repeat the cached-model procedure above on three fresh profiles,
reopening each once. One-minute load averages at the start of the
pairs were 19.79–21.90. Medians include the first launch, which took
1,719 ms to reach the first card.

| Library | First card | Index wait | Idle CPU | Idle footprint |
| --- | ---: | ---: | ---: | ---: |
| New | 289 ms | 1,511 ms | 0.1% | 191 MiB |
| Reopened | 285 ms | 3 ms | 0.1% | 68 MiB |

All six five-second samples measured zero idle wakeups. No helper
survived shutdown. The measured CPU use rules out a claim of zero
idle work.

For playback, keep the packaged host and helpers and override the UI
with the muted build from the same source. Set `LEXIS_MODEL` to the
cached model and use the 600.021 s HEVC Main 10 PQ remuxes with three
audio tracks. Use a fresh directory per run on the media volume.

```sh
unset STITCH_BIN_DIR STITCH_ENGINE_JITLESS
node ui/bench.mjs
for track in dtshd truehd; do
  node benches/seek.mjs "$app/Contents/MacOS/Lexis" ui/dist-muted \
    "$out/seek-$track" muted 100 "$clips/remux-$track.mkv"
done
```

| First track | Median seek | p95 | First callback within 0.5 ms of expected PTS |
| --- | ---: | ---: | ---: |
| DTS-HD MA | 64.60 ms | 100.2 ms | 100/100 |
| TrueHD | 63.95 ms | 93.1 ms | 100/100 |

These timings measure the callback. Pixel identity and physical A/V
sync remain unverified.

Run three alternating pairs in the same setup, replacing `muted 100`
with `steady 2` and using new directories. One-minute load averages
were 24.91–34.80. The player ran through two five-second waits. All
six runs failed the zero-loss check. Include the failed runs using
their saved reports.

| First track | Drops at first reading | Additional drops | Corrupt | Median media progress after first reading |
| --- | ---: | ---: | ---: | ---: |
| DTS-HD MA | 1, 1, 1 | 0 | 0 | 11,403 ms |
| TrueHD | 2, 2, 1 | 0 | 0 | 11,411 ms |

The renderer counted eight drops by the first readings. Later samples
showed no additional drops in these short windows. This leaves startup
loss and sustained playback over a full episode open.

### First 140 source frames on macOS

Use the same signed executable and muted DTS-HD MA fixture as above.
These are local instrumented diagnostics. The probe runs outside the
shipping code and changes only the AVFoundation start, leaving the Rust
clock running. Each row covers three fresh launches. Alternate the two
conditions within each pair. Compare within each series only. One-minute
load averages ranged from 22.33 to 46.96. Timings are medians from first renderer
access. Compare the same source frame (index 139) across starts, since
the second distinct surface can already be frame 4.

Sample `copyDisplayedPixelBuffer` in a worker with a 1.7 ms sleep.
Match luma hashes from distinct IOSurface ID/seed pairs against unique
reference samples in PTS order. Count missing indices 0 through 139
across the three launches. Separately sum the raw renderer drop counts
at the first valid reading at or after six seconds per launch. Sampling
can miss a surface. Neither measurement establishes physical scanout
or identifies the exact stage of a lost frame.

| Pair | Start condition | Missing / 420 | Renderer drops | First surface (ms) | Frame 139 (ms) |
| --- | --- | ---: | ---: | ---: | ---: |
| A | Current | 9 | 4 | 169.4 | 5889.5 |
| A | Display ready | 9 | 5 | 187.0 | 5979.4 |
| B | Current | 7 | 4 | 172.9 | 5892.9 |
| B | Omit minimum upcoming PTS hints | 138 | 74 | 178.4 | 5890.1 |
| C | Display ready | 6 | 3 | 179.0 | 5970.3 |
| C | Hold rate zero another 167 ms | 0 | 0 | 172.5 | 6143.8 |
| D | Display ready, tagged samples | 5 | 3 | 187.4 | 5979.1 |
| D | Same tags, extra 167 ms | 0 | 0 | 180.3 | 6135.0 |
| E | Display ready, tagged samples | 4 | 3 | 210.2 | 6002.2 |
| E | Also wait for consumption of the 42 ms sample | 3 | 2 | 203.8 | 6017.8 |

For D and E request buffer-consumed notifications for the first 14
packets, preserving any existing attachments. In E use the first
notification for the immediate successor in presentation order. The
notification alone does not guarantee a continuous start. Keep the PTS
hints. The fixed hold in C moved frame 139 later by 173.5 ms and left
the native clock up to 269 ms behind Rust. This is a diagnostic only.
Audio output was muted and physical A/V sync was not measured.

### Extended muted playback on macOS

Use the process probe above with the signed release, muted UI and
DTS-HD MA remux from the private-origin test. Unset the two engine
overrides as above. Keep the report even when the loss check exits 1.

```sh
LEXIS_USAGE="$OUT/usage" LEXIS_MODEL="$MODEL" node benches/seek.mjs \
  "$LEXIS" "$MUTED_UI" "$OUT/long" steady 90 "$REMUX"
node benches/plot.mjs "$OUT/long/report.json" > "$OUT/long.svg"
```

One launch, 91 readings, 90 five-second waits plus counter refreshes.
The one-minute load average was 15.48 at launch. The machine was shared
and external disk maintenance overlapped part of the run. The first
reading at 2.008 s already showed two drops, so the run **failed**.
From there to 508.880 s, the renderer counted 12,154 more frames,
zero additional drops and zero corrupt frames in 506.923 s of wall time.
This covers part of one file. It does not measure audible sync.

![Process use and additional drops over 507 seconds](remux-macos.svg)

The chart uses elapsed wall time and a separate zero-based scale per
panel. Power and CPU are interval averages for the five processes.
Footprint is the larger of the two endpoint sums in each interval.
The median is across intervals within this single run.

| Measure | Interval median | Interval maximum | Whole run |
| --- | ---: | ---: | ---: |
| CPU, one core | 1.36% | 4.16% | 1.39% mean |
| Process power estimate | 31.27 mW | 130.75 mW | 32.77 mW mean |
| Sampled footprint | 328.68 MiB | 413.55 MiB | 329.38 MiB at end |

### Click to first video callback

In `steady` mode, observe video insertion before clicking Play on the
detail page. Start the page timer immediately before the click and stop
it inside the first delivered `requestVideoFrameCallback`. The report
stores elapsed milliseconds, media PTS in seconds and the presented
frame counter in `summary.source.startup`. Check the PTS and counter
alongside latency. A first callback at PTS zero can still be followed
by dropped frames. This measures application delivery, including player
setup, without checking pixel identity, scanout or audible playback.

Use the same signed release, cached model and muted UI as above. Run
`steady 1` with fresh profile directories, alternating the order of the
two remuxes across three pairs. Keep reports from failed loss checks.

Read the stored callback after all quality samples, so waiting for it
cannot delay the first quality reading. Stitch computes callback data
from its clock and video index. All six callbacks reported PTS 0 and
`presentedFrames = 1`. One-minute load averages ranged from 8.52 to
15.35, with concurrent disk activity and high audio daemon CPU use.

| First track | Click to callback (ms) | Median (ms) | Initial drops | Later drops |
| --- | --- | ---: | --- | ---: |
| DTS-HD MA | 1949.6, 767.4, 1410.9 | 1410.9 | 1, 0, 0 | 0 |
| TrueHD | 428.8, 1694.8, 1264.4 | 1264.4 | 0, 0, 0 | 0 |

An earlier pilot read the callback before measuring playback quality.
It yielded medians of 192.6 and 337.2 ms respectively and ten initial
drops in six launches. Variability between runs is substantial. These
are baseline observations and cannot establish a codec advantage.

### Renderer startup under load

While the macOS audio daemon was using more than two CPU cores,
adding a video renderer to a synchronizer could take seconds even in
a standalone video-only process. This is a correlation. No audio
renderer or actual playback was required to reproduce the stall.

Repeat the local surface probe on the muted DTS-HD MA file with three
alternating pairs per series. One-minute load averages were 5.77 to
9.94. Limit the comparison to source indices 0 through 119 so the
slowest launch still covers the full window. Times are medians in ms.
Attachment and first surface are measured from first renderer access.
The first rate call sets rate zero. Renderer drops are summed at the
six-second reading, so the amount of media played at that point varies.

| Series | Clock setup | Attached | First rate call | First surface | Missing / 360 | Renderer drops |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| F | Current | 622.01 | 0.03 | 701.52 | 2 | 0 |
| F | Layer follows synchronizer timebase directly | 0.11 | 1905.13 | 1986.05 | 2 | 2 |
| G | Current | 506.80 | 0.02 | 598.00 | 9 | 4 |
| G | Layer follows separate host timebase | 0.11 | 0.01 | 136.25 | 21 | 8 |

Reject both changes. F moves the wait to the first rate call. G uses
a separate Core Media timebase anchored to the same host times as the
player, loses more frames and has no verified audio handoff.

The first valid reading after six seconds came at 6.501 s in one
control and near 6.001 s in the other eleven launches. The counts
remained stable through eight seconds. Initial sampling gaps reached
58.88 ms, so the two loss measures are deliberately kept separate.

### First synchronizer use and video readiness

On this Mac the first call to add a video renderer entered Core Audio
through the shared audio session's property listeners. A stack sample
inside a standalone video-only process showed the thread waiting for a
HAL property query. No audio renderer was attached. In each of three
fresh processes, create four independent synchronizers and display
layers. Use a monotonic timer around each `addRenderer` with the layer's
sample buffer renderer. First calls took 1740.5, 1986.5 and 2026.1 ms.
The median of the nine subsequent calls was 0.027 ms.

In local diagnostic builds, signal a worker just after the card click.
In the prepared arm it creates a temporary synchronizer, sets rate zero
at media time zero and current host time, then releases it. The control
worker receives the same signal without creating a synchronizer. Leave
the real player's clock and renderer unchanged. Use six fresh process
pairs per series with the signed executable, muted UI, cached model and
`steady 1`. Alternate DTS-HD MA and TrueHD, reversing the order of the
arms for pair two of each track. Compare within each series only.

| Series | Preparation | Click to JS callback (ms) | Play command to ready (ms) | Estimated card to ready (ms) | Drops / 6 launches |
| --- | --- | ---: | ---: | ---: | ---: |
| 2200 ms | Off | 1804.1 | unavailable | unavailable | 2 |
| 2200 ms | On card | 47.9 | unavailable | unavailable | 2 |
| Immediate | Off | 205.3 | 260.9 | 272.6 | 12 |
| Immediate | On card | 109.3 | 180.5 | 223.8 | 12 |
| 500 ms | Off | 166.8 | 228.8 | 730.0 | 2 |
| 500 ms | On Play button detection | 61.2 | 118.7 | 619.0 | 4 |

Each duration is a median. Wait until the detail Play button is detected
and the indicated time since the card click has elapsed. Polling every
50 ms makes detection an upper bound on DOM availability. In the 500 ms
series, send the worker signal only after detection. One-minute load
averages ranged from 3.37 to 22.76. All drops occurred by the first
quality reading. No corrupt frames were reported.

For the last two series, use the same local diagnostic observer in both
arms. Timestamp the Play command marker and the first
`AVSampleBufferDisplayLayerReadyForDisplayDidChangeNotification` on
the same monotonic clock. Acknowledge the marker before issuing the JS
click command (round trip at most 0.91 ms). Require a single notification
and confirm the layer is ready on the main queue. Add the driver interval from the return of the card click
to just before sending the marker, then take the median of those sums. Layer readiness does not establish physical presentation.

The immediate series detected the button after 9.2 ms in the control
and 61.3 ms with preparation. Some of the apparent gain after Play moved
earlier in navigation. In the 500 ms series, button detection already
differed before preparation (21.6 vs 62.6 ms), indicating substantial
variation between runs. This series saw more losses with preparation.
Keep this experiment outside the shipping app.

### Startup timing and the first eight pictures

Repeat the muted DTS-HD MA surface probe above on the signed release
with Stitch b782db8ad2. Use fresh processes and three alternating pairs
per comparison. Sample the same central 512 × 256 luma region, matching
it byte for byte against unique FFmpeg reference hashes. Count missing
indices 0 through 139 per launch. Separately total the renderer's drop
counter at the first valid reading at or after six seconds from renderer
access. First surface is the median time from that access in ms. The
machine was shared (one-minute load 5.81 to 10.64 for H through K,
13.79 to 21.12 for L). Timings are
diagnostic and the runs cannot establish a speed advantage.

| Comparison | Start and sample timing | First surface (ms) | Missing / 420 | Renderer drops |
| --- | --- | ---: | ---: | ---: |
| H | Start on layer readiness | 205.87 | 4 | 1 |
| H | Same, host anchor two frame periods ahead | 280.97 | 6 | 4 |
| I | Current | 231.79 | 9 | 4 |
| I | Advance decode times by 84 ms | 627.57 | 3 | 0 |
| J | Start on layer readiness | 263.33 | 8 | 4 |
| J | Same, advance decode times by 84 ms | 241.27 | 4 | 2 |
| K | Start on layer readiness | 244.29 | 5 | 3 |
| K | Same, omit decode times | 172.79 | 6 | 3 |
| L | Start at time zero with an explicit host anchor on readiness | 181.95 | 5 | 5 |
| L | Same, set only the synchronizer rate | 174.17 | 4 | 4 |

H tags the first packets as in D and uses a future host anchor of
2002/24000 s. For I through K keep presentation timestamps unchanged.
The file's early presentation timestamps precede the synthetic decode
timestamps by up to 84 ms. I replaces sample timing in the experimental
arm only. J and K use the same timing-copy operation on both sides.
K passes an invalid Core Media decode time in the experimental arm.
L starts at layer readiness in both arms. With only the rate set, the probe
missed pictures 2 and 3 twice in three launches. Both arms had a median
of two renderer drops per launch.
The readiness variants change only the native clock in the probe, so
Rust can run ahead. None is a production change.

All missing samples in the 30 completed launches were among indices
0 through 7. In I the renderer counted no drops with adjusted timing,
but the probe missed frame zero three times. Sampling gaps can hide a
picture. A separate K control launch timed out before the first sample
and was retained as a failure outside the table. The interval from first renderer
access to the return of `addRenderer` was 2.316 s. At eight seconds
the player was still at zero with no selected track, no callback and
no sampled surface. A replacement pair supplied the third comparison.

### Slow renderer attachment and the demux timeout

Reproduce the failed launch above with a test probe in the macOS host.
Time the native call to add the video renderer, then hold its return
until at least 2316 ms have elapsed. Apply the same delay on both arms.
Keep the original playback clock, frame timestamps and two-second media
answer timeout. Use the same signed release configuration, muted UI and
cached model, three alternating pairs per file. Compare Stitch b782db8ad2
with that revision plus the dispatch clock change from f8eb854c71.
The patched deadline starts at the later of session time and monotonic
time at dispatch. The host can advance session time independently.
One-minute load ranged from 15.16 to 19.20 across these launches.

| First track | Control timeouts | Patched timeouts | Patched Play to callback, median (ms) | Patched startup drops, total |
| --- | ---: | ---: | ---: | ---: |
| DTS-HD MA | 3/3 | 0/3 | 2408.4 | 3 |
| TrueHD | 3/3 | 0/3 | 2377.9 | 2 |

Median attachment time was 2317.0 ms in both arms. All six controls
logged a media timeout before playback. All six patched launches
reported PTS zero and count one, with no later drops or corruption in
the short sampling window. This test measures resilience to a forced
stall. It cannot establish normal startup latency or audible sync.

### Packet delivery during the first reordered pictures

Use the signed b782db8ad2 build and the same muted DTS-HD MA probe as
L. For each comparison, alternate three fresh launches per arm. Start
the native clock at layer readiness with an explicit host anchor in
the control. Keep the same tags on compressed samples in both arms.
The one-minute load ranged from 23.63 to 29.46. Only compare within
a pair of rows, as the controls themselves varied by four drops.

| Series | Change | First surface (ms) | Missing / 420 | Renderer drops |
| --- | --- | ---: | ---: | ---: |
| M | Control | 183.04 | 6 | 4 |
| M | Pause the feed after eight samples | 180.08 | 4 | 3 |
| N | Control | 188.98 | 0 | 0 |
| N | Wait for consumption of samples 1 through 7 | 189.04 | 2 | 2 |

M stops requesting video at eight enqueues and resumes at a one-shot
125 ms media-time boundary. All three callbacks ran between 125.05
and 125.10 ms. The probe still missed pictures 2 and 3 twice in
three launches. None of the sampled indices 4 through 139 was
missing in either arm.

N delays the native start until both layer readiness and the consumption
notifications for decode indices 1 through 7, counting each index once.
The effective rate changed 62 to 66 ms after the layer signaled
readiness. Both missed pictures were index 1. In a separate diagnostic, waiting through index 9 reached
the 250 ms fallback. Indices 8 and 9 were consumed only after playback
started. A wait for the whole reordered group could stall startup.
Neither change eliminates early losses. A consumption notification
cannot confirm display.

### Integrated macOS build with Stitch 9c021a8b15

Compare the ad-hoc signed bundles built with b782db8ad2 and 9c021a8b15.
Rebuild all bundled helpers at the matching engine revision. The packaged
UI files match byte for byte. Leave STITCH_BIN_DIR unset and use the same
muted player, cached model and fresh data directories for both revisions
in the remux tests. For each file alternate three pairs, reversing the
order in pair two. This Mac was shared with other builds. The one-minute
load ranged from 18.77 to 29.46 in normal playback and 34.22 to 41.15
with the forced stall. The timings are diagnostic.

| File and condition | Engine | Timeouts | Median Play to callback (ms) | Initial drops, total |
| --- | --- | ---: | ---: | ---: |
| DTS-HD MA, forced stall | b782db8ad2 | 3/3 | — | — |
| DTS-HD MA, forced stall | 9c021a8b15 | 0/3 | 2385.8 | 3 |
| TrueHD, forced stall | b782db8ad2 | 3/3 | — | — |
| TrueHD, forced stall | 9c021a8b15 | 0/3 | 2415.1 | 2 |
| DTS-HD MA, normal | b782db8ad2 | 0/3 | 249.9 | 9 |
| DTS-HD MA, normal | 9c021a8b15 | 0/3 | 187.5 | 6 |
| TrueHD, normal | b782db8ad2 | 0/3 | 174.3 | 8 |
| TrueHD, normal | 9c021a8b15 | 0/3 | 233.7 | 5 |

Use the same renderer delay described above for forced stalls and
`steady 1` for normal runs. Every normal run failed the zero-loss check.
The five-second wait plus counter refresh took 6.016 to 6.425 seconds
with no further drops or corruption. The two files moved in opposite directions
on latency. These samples do not establish a general speedup.

On 9c021a8b15, `muted 100` returned all 200 expected timestamps, with
median seek times of 67.05 ms for DTS-HD MA and 66.40 ms for TrueHD.
The loopback Jellyfin fixture with the TrueHD file returned all nine
expected timestamps in three launches, median 92.5 ms. Its token did
not appear in any request URL. These checks cover neither real-server
latency nor pixel accuracy or audible sync.

On the synthetic stripes, `paused 100` on 9c021a8b15 returned 100 correct
screenshots. In three alternating pairs of `canvas 100`, each revision
returned the correct timestamp 300 times but read the next picture
three times. The one-minute load ranged from 26.33 to 28.19.

### Reading the seek picture inside the video callback on macOS

Use the signed release bundles with matching helpers and the same UI,
cached model and bench driver. Unset STITCH_BIN_DIR. Run both commands
below with fresh output paths per launch. For each mode, run three pairs
of old and new builds, reversing the second pair. One-minute load on
the shared Mac ranged from 9.95 to 14.72 at launch.

```sh
node benches/seek.mjs "$binary" ui/dist "$out/immediate" canvas 100
node benches/seek.mjs "$binary" ui/dist "$out/delayed" canvas-delayed 100
```

The silent 1080p stripes encode a frame number at 30 fps. After each
playing seek, sample the first video callback's timestamp and read the
stripes synchronously. The delayed case spends at least 40 ms inside
that callback before reading, longer than one frame period. It stresses
picture retention. The seek timer stops before that delay and pixel read.

| Read | Stitch | Wrong pictures | Median seek (ms) | p95 (ms) |
| --- | --- | ---: | ---: | ---: |
| Immediate | 9c021a8b15 | 0/300 | 27.35 | 41.9 |
| Immediate | 6832f21406 | 0/300 | 27.85 | 40.7 |
| Delayed | 9c021a8b15 | 300/300 | 28.40 | 42.3 |
| Delayed | 6832f21406 | 0/300 | 27.70 | 41.5 |

Each latency column reports the median of three run statistics. All
1,200 timestamps matched. The intermittent immediate failure above did
not recur in this comparison. Only the delayed check distinguished the
builds. This measures callback pixels, not screen presentation or speedup.

On 6832f21406, muted remux seeks matched 200/200 timestamps (100 each,
median 69.9 ms DTS-HD MA and 65.8 ms TrueHD). The TrueHD loopback
Jellyfin fixture matched 9/9 across three launches, pooled median 85.7 ms,
with no fixture token in request URLs.

All six separate muted `steady 1` runs failed the zero-loss check.
Alternate DTS-HD MA and TrueHD three times on the same release, with
fresh output directories. One-minute load was 21.61 to 23.81.
The first counters already included the losses below. No further drops
or corruption appeared over the next 6.02 to 6.04 seconds per run.

```text
Initial drops per launch (# = one dropped frame)
              1      2      3     Median Play to callback
DTS-HD MA     #      ####   ####  203.9 ms
TrueHD        ###    ##     ##    146.3 ms
```

## Installed size on macOS

Compare the signed Lexis app against the Electron framework inside each
reference app. Pass local bundles built for the same single architecture.

```sh
node benches/size.mjs /path/to/Lexis.app /path/to/Electron.app
```

Sum logical bytes of regular files, skipping symlinks so framework
aliases do not duplicate resources. The check verifies the Lexis
signature and checks its programs against the Electron framework
executable with lipo. It fails on universal or mismatched builds and
when the entire Lexis app is at least as large as any reference
framework. It does not check the architectures of nested Electron
resources. The comparison excludes downloaded models, caches, user
data and the reference apps' own code outside their frameworks.
It measures neither RAM nor compressed download size.

On Apple silicon, the signed arm64 release at 4561f6f6 with Stitch
6832f21406 occupied 154,010,761 bytes (146.88 MiB). Five installed
arm64 Electron frameworks measured as follows. A universal sixth
reference was rejected. Packaging varies across distributions.

| Electron | Framework bytes | Lexis smaller by |
| --- | ---: | ---: |
| 43.8.3 | 289,619,520 | 46.8% |
| 44.10.1 | 249,209,650 | 38.2% |
| 45.3.1 | 255,759,194 | 39.8% |
| 45.6.0 | 262,304,231 | 41.3% |
| 45.7.0 | 261,498,367 | 41.1% |

Using the same four arm64 release binaries, we packaged three copies
per strip option and ad-hoc signed each copy. Median logical size
fell from 154,010,761 bytes with Apple strip `-x` to 152,473,225 bytes
with `-ur` (145.41 MiB, down 1.47 MiB). The resulting app was
38.8–47.4% smaller than the five frameworks above. All four Mach-O
UUIDs, imports and fixups matched across options. Keep the unstripped
Cargo outputs for crash symbolication.

With Stitch b5948fc102, the signed arm64 bundle measured 152,506,809
bytes (145.44 MiB), 38.8–47.3% below those same five frameworks.
The four executables accounted for 140,570,096 bytes, including the
host that also runs the page helper. Their combined size increased by
33,584 bytes over the stripped 6832f21406 build. The Svelte UI stayed
at 271,462 bytes. These figures describe Lexis with its embedded engine.
They do not isolate the size of V8.
