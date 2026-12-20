#!/usr/bin/env bash
# Exports pinned Stitch prebuilt archive paths (V8, ICU, ANGLE, WebRTC) so builds
# never recompile C++ engine dependencies. Source this before running cargo.
set -euo pipefail

ARCHIVES_ROOT="${STITCH_ARCHIVES_ROOT:-$HOME/Projects/stitch-build/archives}"
ARCH="$(uname -m)"

if [ "$ARCH" = "x86_64" ]; then
  V8_SHA="1bb661badf2e0dec126e67caea27ce9c7d8c8cd9a8096845f3e10b9bd1d08b4b"
  ANGLE_SHA="deb30b1252e1fd3971120170e2dcc08c6f09f6d35791c4971f36c2440bf2d258"
  WEBRTC_SHA="5a7eb105f192a233d3b8161576bf29843b126ba68266ae2b15d22a86ba6c92c0"
else
  V8_SHA="44b08e9f68cbfe8f7858144f59664d626e0065c069f1c713ce3b5ef5cb65dfb5"
  ANGLE_SHA="55b3c2764e142af667e99b83a135793ab0ebfbc11fb757f97c16f3fecc7f8fe4"
  WEBRTC_SHA="c0e2037827fd4971b4363c69407438e0663a5dc15280b240f2728a1a8580e5ea"
fi
ICU_SHA="e1ed8f674bb8449731b79cae956042da59f9ecbd37c8d3f86586a22b4836e5b2"

export RUSTY_V8_ARCHIVE="${RUSTY_V8_ARCHIVE:-$ARCHIVES_ROOT/v8-archives/librusty_v8-${V8_SHA}.a.gz}"
export RUSTY_V8_ARCHIVE_SHA256="${RUSTY_V8_ARCHIVE_SHA256:-$V8_SHA}"
export STITCH_ICU_DATA="${STITCH_ICU_DATA:-$ARCHIVES_ROOT/v8-archives/icudtl-${ICU_SHA}.dat}"
export STITCH_ANGLE_ARCHIVE="${STITCH_ANGLE_ARCHIVE:-$ARCHIVES_ROOT/angle-archives/angle-${ANGLE_SHA}.tar.gz}"
export STITCH_WEBRTC_ARCHIVE="${STITCH_WEBRTC_ARCHIVE:-$ARCHIVES_ROOT/webrtc-archives/webrtc-${WEBRTC_SHA}.tar.gz}"

CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
V8_BINDING="$(ls "$CARGO_HOME_DIR"/registry/src/*/v8-152.2.0/gen/src_binding_ptrcomp_release_${ARCH/arm64/aarch64}-apple-darwin.rs 2>/dev/null | head -n 1 || true)"
if [ -n "$V8_BINDING" ]; then
  export RUSTY_V8_SRC_BINDING_PATH="${RUSTY_V8_SRC_BINDING_PATH:-$V8_BINDING}"
fi
