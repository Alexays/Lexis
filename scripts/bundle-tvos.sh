#!/bin/bash
# Builds Lexis.app for the Apple TV in <out dir>: the release host, its ICU data, the built UI and
# the tvOS icon, signed for development with the team's profile. Installs nothing.
# Usage: scripts/bundle-tvos.sh <out dir> <profile.mobileprovision> <bundle id> [cargo arguments]
# RUSTY_V8_ARCHIVE names a V8 built for tvOS, which rusty_v8 does not publish.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
out=$(mkdir -p "${1:?out dir}" && cd "$1" && pwd)
profile=${2:?profile} id=${3:?bundle id}
shift 3
export TVOS_DEPLOYMENT_TARGET=17.0
work=$(mktemp -d)
trap '/bin/rm -rf "$work"' EXIT

(cd "$repo/ui" && npm ci --no-audit --no-fund --silent && npm run build --silent)
lexis=$(cd "$repo" && cargo build --locked -p lexis-app --bin lexis \
  --target aarch64-apple-tvos --message-format=json-render-diagnostics "$@" |
  jq -r 'select(.reason == "compiler-artifact" and .target.name == "lexis") | .executable // empty')

app=$out/Lexis.app
/bin/rm -rf "$app"
mkdir -p "$app"
strip -S -x -o "$app/Lexis" "$lexis"
/bin/cp -f "$STITCH_ICU_DATA" "$app/icudtl.dat"
/bin/cp -R "$repo/ui/dist" "$app/ui"
xcrun actool --compile "$app" --platform appletvos --minimum-deployment-target 17.0 \
  --target-device tv --app-icon AppIcon --output-partial-info-plist "$work/icon.plist" \
  "$repo/tv/Sources/Images.xcassets" >"$work/actool.txt" || { cat "$work/actool.txt"; exit 1; }
/bin/cp -f "$profile" "$app/embedded.mobileprovision"
security cms -D -i "$profile" >"$work/profile.plist"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/app/Cargo.toml" | head -n 1)
python3 -I - "$work" "$app" "$id" "$version" <<'E2'
import hashlib, plistlib, sys

work, app, bundle, version = sys.argv[1:]
profile = plistlib.load(open(f"{work}/profile.plist", "rb"))
team = profile["TeamIdentifier"][0]
entitlements = {
    "application-identifier": f"{team}.{bundle}",
    "com.apple.developer.team-identifier": team,
    "get-task-allow": True,
    # V8 reserves more address space than an app has by default.
    "com.apple.developer.kernel.extended-virtual-addressing": True,
}
plistlib.dump(entitlements, open(f"{work}/entitlements.plist", "wb"))
info = plistlib.load(open(f"{work}/icon.plist", "rb")) | {
    "CFBundleIdentifier": bundle,
    "CFBundleExecutable": "Lexis",
    "CFBundleName": "Lexis",
    "CFBundleDisplayName": "Lexis",
    "CFBundlePackageType": "APPL",
    "CFBundleVersion": version,
    "CFBundleShortVersionString": version,
    "CFBundleDevelopmentRegion": "en",
    "CFBundleLocalizations": ["en", "fr"],
    "CFBundleSupportedPlatforms": ["AppleTVOS"],
    "MinimumOSVersion": "17.0",
    "UIDeviceFamily": [3],
    "UILaunchScreen": {},
    "UIApplicationSceneManifest": {"UIApplicationSupportsMultipleScenes": False},
    "UIUserInterfaceStyle": "Dark",
    "UIRequiredDeviceCapabilities": ["arm64"],
    "UIBackgroundModes": ["audio"],
    "NSAppTransportSecurity": {"NSAllowsLocalNetworking": True},
    "NSLocalNetworkUsageDescription": "Lexis plays the films of the media servers of your home.",
}
plistlib.dump(info, open(f"{app}/Info.plist", "wb"))
with open(f"{work}/certificates", "w") as out:
    out.writelines(hashlib.sha1(c).hexdigest().upper() + "\n" for c in profile["DeveloperCertificates"])
E2
identity=$(security find-identity -v -p codesigning | awk '{print $2}' |
  /usr/bin/grep -F -m 1 -f "$work/certificates")
codesign --force --sign "$identity" --entitlements "$work/entitlements.plist" "$app"
codesign --verify --strict "$app"
echo "$app $(du -sk "$app" | cut -f1) KiB"
