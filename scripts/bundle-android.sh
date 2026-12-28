#!/bin/bash
# Builds Lexis.apk for Android (arm64) in <out dir>: the release library, its ICU data and the
# built UI, signed with the machine's debug key. Installs nothing.
# Usage: scripts/bundle-android.sh <out dir> [cargo arguments]
# ANDROID_HOME and ANDROID_NDK_HOME name the SDK and the NDK, RUSTY_V8_ARCHIVE and STITCH_ICU_DATA
# a V8 built for Android and its data.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
out=$(mkdir -p "${1:?out dir}" && cd "$1" && pwd)
shift
tools=$(ls -d "${ANDROID_HOME:?}"/build-tools/* | sort -V | tail -n 1)
platform=$ANDROID_HOME/platforms/android-36
clang=$(ls -d "${ANDROID_NDK_HOME:?}"/toolchains/llvm/prebuilt/*/bin | head -n 1)
export CC_aarch64_linux_android=$clang/aarch64-linux-android30-clang
export CXX_aarch64_linux_android=$clang/aarch64-linux-android30-clang++
export AR_aarch64_linux_android=$clang/llvm-ar
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$clang/aarch64-linux-android30-clang
work=$(mktemp -d)
trap '/bin/rm -rf "$work"' EXIT

(cd "$repo/ui" && npm ci --no-audit --no-fund --silent && npm run build --silent)
library=$(cd "$repo" && cargo build --release --locked -p lexis-android \
  --target aarch64-linux-android --message-format=json-render-diagnostics "$@" |
  jq -r 'select(.reason == "compiler-artifact" and .target.name == "lexis") | .filenames[0]')

mkdir -p "$work/assets" "$work/lib/arm64-v8a"
"$clang/llvm-strip" --strip-all -o "$work/lib/arm64-v8a/liblexis.so" "$library"
/bin/cp -f "$STITCH_ICU_DATA" "$work/assets/icudtl.dat"
/bin/cp -R "$repo/ui/dist" "$work/assets/ui"
(cd "$work/assets" && find . -type f | sed 's|^\./||' | sort >"$work/list" &&
  { xargs shasum -a 256 <"$work/list" | shasum -a 256 | cut -c1-64; cat "$work/list"; } >files)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/app/Cargo.toml" | head -n 1)
"$tools/aapt2" compile --dir "$repo/android/res" -o "$work/res.zip"
"$tools/aapt2" link -o "$work/unaligned.apk" -I "$platform/android.jar" \
  --manifest "$repo/android/AndroidManifest.xml" -A "$work/assets" \
  --min-sdk-version 30 --target-sdk-version 36 \
  --version-code 1 --version-name "$version" "$work/res.zip"
# The library stays as it is, for the system to map it from the package.
(cd "$work" && zip -q -0 unaligned.apk lib/arm64-v8a/liblexis.so)
"$tools/zipalign" -f -P 16 4 "$work/unaligned.apk" "$work/aligned.apk"
key=$HOME/.android/debug.keystore
"$tools/apksigner" sign --ks "$key" --ks-pass pass:android --out "$out/Lexis.apk" "$work/aligned.apk"
/bin/rm -f "$out/Lexis.apk.idsig"
echo "$out/Lexis.apk $(du -k "$out/Lexis.apk" | cut -f1) KiB"
