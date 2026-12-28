#!/usr/bin/env bash
# Exports pinned Stitch prebuilt archive paths (ANGLE, WebRTC) so builds
# never recompile C++ engine dependencies. Source this before running cargo.
set -euo pipefail

ARCHIVES_ROOT="${STITCH_ARCHIVES_ROOT:-$HOME/Projects/stitch-build/archives}"
ARCH="$(uname -m)"

if [ "$ARCH" = "x86_64" ]; then
  ANGLE_SHA="deb30b1252e1fd3971120170e2dcc08c6f09f6d35791c4971f36c2440bf2d258"
  WEBRTC_SHA="5a7eb105f192a233d3b8161576bf29843b126ba68266ae2b15d22a86ba6c92c0"
else
  ANGLE_SHA="55b3c2764e142af667e99b83a135793ab0ebfbc11fb757f97c16f3fecc7f8fe4"
  WEBRTC_SHA="c0e2037827fd4971b4363c69407438e0663a5dc15280b240f2728a1a8580e5ea"
fi

export STITCH_ANGLE_ARCHIVE="${STITCH_ANGLE_ARCHIVE:-$ARCHIVES_ROOT/angle-archives/angle-${ANGLE_SHA}.tar.gz}"
export STITCH_WEBRTC_ARCHIVE="${STITCH_WEBRTC_ARCHIVE:-$ARCHIVES_ROOT/webrtc-archives/webrtc-${WEBRTC_SHA}.tar.gz}"
