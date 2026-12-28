#!/bin/bash
# Builds Lexis.app for the Apple TV in <out dir>: the release host, its ICU data, the built UI and
# the tvOS icon, signed for development with the team's profile. Installs nothing.
# Its Top Shelf extension is signed with a profile of its own, for <bundle id>.topshelf; both
# profiles hold the app group the two share.
# Usage: scripts/bundle-tvos.sh <out dir> <profile> <Top Shelf profile> <bundle id> [cargo arguments]
# RUSTY_V8_ARCHIVE names a V8 built for tvOS, which rusty_v8 does not publish.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
out=$(mkdir -p "${1:?out dir}" && cd "$1" && pwd)
profile=${2:?profile} shelf_profile=${3:?Top Shelf profile} id=${4:?bundle id}
shift 4
export TVOS_DEPLOYMENT_TARGET=17.0
work=$(mktemp -d)
trap '/bin/rm -rf "$work"' EXIT

(cd "$repo/ui" && npm ci --no-audit --no-fund --silent && npm run build --silent)
(cd "$repo" && cargo build --release --locked -p lexis-app -p lexis-shelf --bins \
  --target aarch64-apple-tvos --message-format=json-render-diagnostics "$@") >"$work/built.json"
built() { jq -r --arg name "$1" 'select(.reason == "compiler-artifact" and .target.name == $name) | .executable // empty' "$work/built.json"; }

app=$out/Lexis.app
/bin/rm -rf "$app"
shelf=$app/PlugIns/LexisShelf.appex
mkdir -p "$shelf"
strip -S -x -o "$app/Lexis" "$(built lexis)"
strip -S -x -o "$shelf/LexisShelf" "$(built lexis-shelf)"
/bin/cp -f "$STITCH_ICU_DATA" "$app/icudtl.dat"
/bin/cp -R "$repo/ui/dist" "$app/ui"
xcrun actool --compile "$app" --platform appletvos --minimum-deployment-target 17.0 \
  --target-device tv --app-icon AppIcon --output-partial-info-plist "$work/icon.plist" \
  "$repo/tv/Sources/Images.xcassets" >"$work/actool.txt" || { cat "$work/actool.txt"; exit 1; }
/bin/cp -f "$profile" "$app/embedded.mobileprovision"
/bin/cp -f "$shelf_profile" "$shelf/embedded.mobileprovision"
security cms -D -i "$profile" >"$work/profile.plist"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/app/Cargo.toml" | head -n 1)
python3 -I - "$work" "$app" "$id" "$version" <<'E2'
import hashlib, plistlib, sys

work, app, bundle, version = sys.argv[1:]
profile = plistlib.load(open(f"{work}/profile.plist", "rb"))
team = profile["TeamIdentifier"][0]
def entitlements(name, bundle, more):
    plistlib.dump({
        "application-identifier": f"{team}.{bundle}",
        "com.apple.developer.team-identifier": team,
        "com.apple.security.application-groups": ["group.io.github.alexays.lexis"],
        "get-task-allow": True,
    } | more, open(f"{work}/{name}.plist", "wb"))

# V8 reserves more address space than an app has by default.
entitlements("app", bundle, {"com.apple.developer.kernel.extended-virtual-addressing": True})
entitlements("shelf", f"{bundle}.topshelf", {})
common = {
    "CFBundleVersion": version,
    "CFBundleShortVersionString": version,
    "CFBundleDevelopmentRegion": "en",
    "CFBundleInfoDictionaryVersion": "6.0",
    "CFBundleSupportedPlatforms": ["AppleTVOS"],
    "MinimumOSVersion": "17.0",
    "UIDeviceFamily": [3],
}
info = plistlib.load(open(f"{work}/icon.plist", "rb")) | common | {
    "CFBundleIdentifier": bundle,
    "CFBundleExecutable": "Lexis",
    "CFBundleName": "Lexis",
    "CFBundleDisplayName": "Lexis",
    "CFBundlePackageType": "APPL",
    "CFBundleLocalizations": ["en", "fr"],
    "UILaunchScreen": {},
    "UIApplicationSceneManifest": {"UIApplicationSupportsMultipleScenes": False},
    "UIUserInterfaceStyle": "Dark",
    "CFBundleURLTypes": [{"CFBundleURLName": bundle, "CFBundleURLSchemes": ["lexis"]}],
    "UIRequiredDeviceCapabilities": ["arm64"],
    "UIBackgroundModes": ["audio"],
    "NSAppTransportSecurity": {"NSAllowsLocalNetworking": True},
    "NSLocalNetworkUsageDescription": "Lexis plays the films of the media servers of your home.",
}
plistlib.dump(info, open(f"{app}/Info.plist", "wb"))
plistlib.dump(common | {
    "CFBundleIdentifier": f"{bundle}.topshelf",
    "CFBundleExecutable": "LexisShelf",
    "CFBundleName": "Lexis",
    "CFBundleDisplayName": "Lexis",
    "CFBundlePackageType": "XPC!",
    "NSExtension": {
        "NSExtensionPointIdentifier": "com.apple.tv-top-shelf",
        "NSExtensionPrincipalClass": "LexisShelf",
    },
}, open(f"{app}/PlugIns/LexisShelf.appex/Info.plist", "wb"))
with open(f"{work}/certificates", "w") as out:
    out.writelines(hashlib.sha1(c).hexdigest().upper() + "\n" for c in profile["DeveloperCertificates"])
E2
identity=$(security find-identity -v -p codesigning | awk '{print $2}' |
  /usr/bin/grep -F -m 1 -f "$work/certificates")
codesign --force --sign "$identity" --entitlements "$work/shelf.plist" "$shelf"
codesign --force --sign "$identity" --entitlements "$work/app.plist" "$app"
codesign --verify --strict "$app"
echo "$app $(du -sk "$app" | cut -f1) KiB"
