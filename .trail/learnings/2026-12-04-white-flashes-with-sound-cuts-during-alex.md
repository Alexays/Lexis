---
title: "White flashes with sound cuts during playback: what was ruled out, and two playback rules now enforced"
author: Alex
date: 2026-12-04
branch: main
cost: { minutes: 25, tokens: 344994 }
id: l-309aa541
scope: repo
status: active
src: agent
touches:
  - player/Sources/LexisPlayer/ToneMapper.swift
  - player/Sources/LexisPlayer/ToneMappedVideo.swift
  - player/Sources/LexisPlayer/PictureEnhancer.swift
  - player/Sources/LexisPlayer/Upscaler.swift
  - player/Tests/LexisPlayerTests/ToneMapAdaptationTests.swift
  - player/Sources/LexisPlayer/FrameSink.swift
  - player/Tests/LexisPlayerTests/DisplayLayerSinkTests.swift
---

## Decided
- After any video renderer flush, compressed samples are handed over only from the next sync sample. A renderer taking its decoder back mid-film (requiresFlushToResumeDecoding) used to be fed the rest of the GOP, which decodes against missing references and shows a corrupted picture until the next keyframe.
- The tone mapper takes a climbing peak at once and smooths only a falling one. Under a lagging peak, a flash's highlights clip to flat white for about a second. This reverses the earlier "a flash never raises the peak at once" rule and its test.
- The tone mapper's reading is reset on the first frame mapped after a flush (seek).
- A GPU pass that fails drops its one picture (slot given back), rather than showing a pool buffer's stale contents or skipping to the next keyframe.

## Tried and ruled out
- File corruption: the flicker does not recur at the same spot.
- Rebuffering: the in-player "Coupures" line showed 0 waits for loading during flickers, 1 missing picture.
- App upscaling: turning it off does not stop the flicker. Note tvOS outputs 4K either way, so that test says nothing about HDMI bandwidth.
- With AC3 passed through to an amplifier, the app cannot misplace channels: voice on one side is the amplifier's or the track's.

## Watch out
- A simultaneous picture flash and sound cut in passthrough, with no rebuffer counted, points below the app: HDMI chain or the system renderer. The trace line "[lexis.render] the renderer took its decoder back" tells whether tvOS reclaimed the decoder at that moment.

In the code: FrameSink.startsAfterFlush and resumeDecoding; ToneMapper lexis_settle (Adaptation.forgets); ToneMappedVideo.deliver(nil).
