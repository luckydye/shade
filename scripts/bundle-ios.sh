#!/usr/bin/env bash
# Build shade-mobile for the iOS simulator and assemble
# target/aarch64-apple-ios-sim/<profile>/bundle/Shade.app.
# Usage: bundle-ios.sh [--release] [extra cargo build args]
set -euo pipefail
cd "$(dirname "$0")/.."

[[ "$(uname)" == "Darwin" ]] || { echo "bundle-ios.sh must run on macOS" >&2; exit 1; }

NAME="Shade"
IDENTIFIER="com.tihav.shade"
TARGET="aarch64-apple-ios-sim"
MIN_IOS="16.0"
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' shade-mobile/Cargo.toml | head -1)"
[[ -n "$VERSION" ]] || { echo "no version in shade-mobile/Cargo.toml" >&2; exit 1; }

PROFILE="debug"
[[ "${1:-}" == "--release" ]] && PROFILE="release"

IPHONEOS_DEPLOYMENT_TARGET="$MIN_IOS" cargo build -p shade-mobile --target "$TARGET" "$@"

APP="target/$TARGET/$PROFILE/bundle/$NAME.app"
rm -rf "$APP"
mkdir -p "$APP"
cp "target/$TARGET/$PROFILE/Shade" "$APP/Shade"
# iOS icons are full-bleed and opaque (it masks them itself and fills
# transparency with black): use the middle of the macOS icon's blue square,
# without its padding and rounded corners.
sips -s format png -z 512 512 shade-gpui/assets/Shade.icns --out "$APP/icon.png" >/dev/null
sips -c 300 300 "$APP/icon.png" >/dev/null
sips -z 120 120 "$APP/icon.png" --out "$APP/AppIcon60x60@2x.png" >/dev/null
sips -z 180 180 "$APP/icon.png" --out "$APP/AppIcon60x60@3x.png" >/dev/null
rm "$APP/icon.png"
cat > "$APP/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleIdentifier</key><string>$IDENTIFIER</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>Shade</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleIcons</key>
  <dict>
    <key>CFBundlePrimaryIcon</key>
    <dict>
      <key>CFBundleIconFiles</key><array><string>AppIcon60x60</string></array>
    </dict>
  </dict>
  <key>MinimumOSVersion</key><string>$MIN_IOS</string>
  <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
  <key>UILaunchScreen</key><dict/>
  <!-- Always dark like the UI: the launch screen (system background) is black, not white. -->
  <key>UIUserInterfaceStyle</key><string>Dark</string>
  <key>UIRequiresFullScreen</key><true/>
  <!-- The pictures library is Documents/: expose it in the Files app. -->
  <key>UIFileSharingEnabled</key><true/>
  <key>LSSupportsOpeningDocumentsInPlace</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>Shade syncs your library with your other devices on the local network.</string>
  <key>UIApplicationSceneManifest</key>
  <dict>
    <key>UIApplicationSupportsMultipleScenes</key><false/>
    <key>UISceneConfigurations</key>
    <dict>
      <key>UIWindowSceneSessionRoleApplication</key>
      <array>
        <dict>
          <key>UISceneConfigurationName</key><string>Default Configuration</string>
          <key>UISceneDelegateClassName</key><string>GPUIIosSceneDelegate</string>
        </dict>
      </array>
    </dict>
  </dict>
  <key>UISupportedInterfaceOrientations</key>
  <array>
    <string>UIInterfaceOrientationPortrait</string>
    <string>UIInterfaceOrientationLandscapeLeft</string>
    <string>UIInterfaceOrientationLandscapeRight</string>
  </array>
  <key>UISupportedInterfaceOrientations~ipad</key>
  <array>
    <string>UIInterfaceOrientationPortrait</string>
    <string>UIInterfaceOrientationPortraitUpsideDown</string>
    <string>UIInterfaceOrientationLandscapeLeft</string>
    <string>UIInterfaceOrientationLandscapeRight</string>
  </array>
</dict>
</plist>
EOF
plutil -lint "$APP/Info.plist" >/dev/null
codesign --force --sign - "$APP"
echo "$APP"
