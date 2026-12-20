#!/bin/bash
# Builds Lexis.app in <out dir>: the release host (also the page helper), the other Stitch programs
# and ICU data of the Stitch tree cargo resolves for it, and the built UI, ad-hoc signed. Prints the bundle's path and size.
# Usage: scripts/bundle-macos.sh <out dir> [cargo arguments for the host build...]
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
out=$(mkdir -p "${1:?out dir}" && cd "$1" && pwd)
shift
source "$repo/scripts/stitch-env.sh"
target=${CARGO_TARGET_DIR:-$repo/target}

(cd "$repo/ui" && npm ci --no-audit --no-fund --silent && npm run build --silent)
(cd "$repo" && cargo build --release --locked -p lexis-app --bin lexis "$@")
stitch=$(cd "$repo" && cargo metadata --format-version 1 "$@" | python3 -I -c '
import json, os, sys
embed = next(p for p in json.load(sys.stdin)["packages"] if p["name"] == "stitch-embed")
print(os.path.dirname(os.path.dirname(os.path.dirname(embed["manifest_path"]))))')
(cd "$stitch" && CARGO_TARGET_DIR=$target cargo build --release --locked \
  -p stitch-media -p stitch-rtc -p stitch-gpu)

app=$out/Lexis.app
/bin/rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
/bin/cp -f "$target/release/lexis" "$app/Contents/MacOS/Lexis"
for program in stitch-media stitch-rtc stitch-gpu; do
  /bin/cp -f "$target/release/$program" "$app/Contents/MacOS/$program"
done
/bin/cp -f "$STITCH_ICU_DATA" "$app/Contents/Resources/icudtl.dat"
/bin/cp -R "$repo/ui/dist" "$app/Contents/Resources/ui"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/app/Cargo.toml" | head -n 1)
cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>Lexis</string>
  <key>CFBundleExecutable</key><string>Lexis</string>
  <key>CFBundleIdentifier</key><string>io.github.alexays.lexis</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>Lexis</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleLocalizations</key><array><string>en</string><string>fr</string></array>
  <key>LSApplicationCategoryType</key><string>public.app-category.entertainment</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
EOF
plutil -lint -s "$app/Contents/Info.plist"
# Apple's strip, not rustc's: rustc's misaligns a chained fixups image (.cargo/config.toml).
strip -x "$app/Contents/MacOS/"*
for program in stitch-media stitch-rtc stitch-gpu; do
  codesign --force --sign - "$app/Contents/MacOS/$program"
done
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app $(du -sk "$app" | cut -f1) KiB"
