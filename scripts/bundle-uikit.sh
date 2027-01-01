#!/bin/bash
# Builds Lexis.app for the Apple TV, or for the iPhone and the iPad, in <out dir>: the release host,
# the built UI and the icon, signed for development with the team's profile. Installs nothing.
# On tvOS its Top Shelf extension is signed with a profile of its own, for <bundle id>.topshelf;
# both profiles hold the app group the two share.
# Usage: scripts/bundle-uikit.sh tvos <out dir> <bundle id> <profile> <Top Shelf profile> [cargo arguments]
#        scripts/bundle-uikit.sh ios <out dir> <bundle id> <profile> [cargo arguments]
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
system=${1:?tvos or ios}
out=$(mkdir -p "${2:?out dir}" && cd "$2" && pwd)
id=${3:?bundle id} profile=${4:?profile}
shift 4
packages=(-p lexis-app)
case $system in
  tvos)
    shelf_profile=${1:?Top Shelf profile} && shift
    packages+=(-p lexis-shelf)
    export TVOS_DEPLOYMENT_TARGET=17.0
    ;;
  ios)
    export IPHONEOS_DEPLOYMENT_TARGET=17.0
    # aws-lc-sys names no SDK to bindgen for iOS.
    BINDGEN_EXTRA_CLANG_ARGS_aarch64_apple_ios="-isysroot $(xcrun --sdk iphoneos --show-sdk-path) --target=arm64-apple-ios17.0"
    export BINDGEN_EXTRA_CLANG_ARGS_aarch64_apple_ios
    ;;
  *) echo "no such system: $system" >&2 && exit 2 ;;
esac
work=$(mktemp -d)
trap '/bin/rm -rf "$work"' EXIT

(cd "$repo/ui" && npm ci --no-audit --no-fund --silent && npm run build --silent)
(cd "$repo" && cargo build --release --locked "${packages[@]}" --bins \
  --target "aarch64-apple-$system" --message-format=json-render-diagnostics "$@") >"$work/built.json"
built() { jq -r --arg name "$1" 'select(.reason == "compiler-artifact" and .target.name == $name) | .executable // empty' "$work/built.json"; }

app=$out/Lexis.app
/bin/rm -rf "$app"
mkdir -p "$app"
strip -S -x -o "$app/Lexis" "$(built lexis)"
/bin/cp -R "$repo/ui/dist" "$app/ui"
/bin/cp -f "$profile" "$app/embedded.mobileprovision"
if [ "$system" = tvos ]; then
  icons=$repo/tv/Sources/Images.xcassets platform=appletvos devices=(--target-device tv)
  shelf=$app/PlugIns/LexisShelf.appex
  mkdir -p "$shelf"
  strip -S -x -o "$shelf/LexisShelf" "$(built lexis-shelf)"
  /bin/cp -f "$shelf_profile" "$shelf/embedded.mobileprovision"
else
  icons=$work/Images.xcassets platform=iphoneos devices=(--target-device iphone --target-device ipad)
  swift "$repo/scripts/app-icon.swift" \
    "$repo/tv/Sources/Images.xcassets/AppIcon.brandassets/App Icon - App Store.imagestack" \
    "$icons/AppIcon.appiconset"
fi
xcrun actool --compile "$app" --platform "$platform" --minimum-deployment-target 17.0 \
  "${devices[@]}" --app-icon AppIcon --output-partial-info-plist "$work/icon.plist" \
  "$icons" >"$work/actool.txt" || { cat "$work/actool.txt"; exit 1; }
security cms -D -i "$profile" >"$work/profile.plist"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/app/Cargo.toml" | head -n 1)
python3 -I - "$work" "$app" "$id" "$version" "$system" <<'E2'
import hashlib, plistlib, sys

work, app, bundle, version, system = sys.argv[1:]
tv = system == "tvos"
profile = plistlib.load(open(f"{work}/profile.plist", "rb"))
team = profile["TeamIdentifier"][0]
def entitlements(name, bundle, more):
    plistlib.dump({
        "application-identifier": f"{team}.{bundle}",
        "com.apple.developer.team-identifier": team,
        "get-task-allow": True,
    } | more, open(f"{work}/{name}.plist", "wb"))

shared = {"com.apple.security.application-groups": ["group.io.github.alexays.lexis"]} if tv else {}
# V8 reserves more address space than an app has by default.
wide = {"com.apple.developer.kernel.extended-virtual-addressing": True} if tv else {}
entitlements("app", bundle, shared | wide)
common = {
    "CFBundleVersion": version,
    "CFBundleShortVersionString": version,
    "CFBundleDevelopmentRegion": "en",
    "CFBundleInfoDictionaryVersion": "6.0",
    "CFBundleSupportedPlatforms": ["AppleTVOS" if tv else "iPhoneOS"],
    "MinimumOSVersion": "17.0",
    "UIDeviceFamily": [3] if tv else [1, 2],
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
    "UIRequiredDeviceCapabilities": ["arm64"],
    "NSLocalNetworkUsageDescription": "Lexis plays the films of the media servers of your home.",
}
info |= {
    "CFBundleURLTypes": [{"CFBundleURLName": bundle, "CFBundleURLSchemes": ["lexis"]}],
    "UIBackgroundModes": ["audio"],
    "NSAppTransportSecurity": {"NSAllowsLocalNetworking": True},
} if tv else {
    "LSRequiresIPhoneOS": True,
    # without it an iPhone holds the application to 60 frames a second
    "CADisableMinimumFrameDurationOnPhone": True,
    "UISupportedInterfaceOrientations": [
        f"UIInterfaceOrientation{side}" for side in ["Portrait", "LandscapeLeft", "LandscapeRight"]
    ],
    "UISupportedInterfaceOrientations~ipad": [
        f"UIInterfaceOrientation{side}"
        for side in ["Portrait", "PortraitUpsideDown", "LandscapeLeft", "LandscapeRight"]
    ],
}
plistlib.dump(info, open(f"{app}/Info.plist", "wb"))
if tv:
    entitlements("shelf", f"{bundle}.topshelf", shared)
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
[ "$system" = ios ] || codesign --force --sign "$identity" --entitlements "$work/shelf.plist" "$shelf"
codesign --force --sign "$identity" --entitlements "$work/app.plist" "$app"
codesign --verify --strict "$app"
echo "$app $(du -sk "$app" | cut -f1) KiB"
