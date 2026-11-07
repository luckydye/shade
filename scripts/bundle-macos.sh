#!/usr/bin/env bash
# Build shade-gpui in release and assemble target/release/bundle/Shade.app.
# Extra arguments go to `cargo build` (e.g. `--features gpui_platform/runtime_shaders`
# when the Metal toolchain is not installed).
set -euo pipefail
cd "$(dirname "$0")/.."

[[ "$(uname)" == "Darwin" ]] || { echo "bundle-macos.sh must run on macOS" >&2; exit 1; }

NAME="Shade"
IDENTIFIER="com.tihav.shade"
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' shade-gpui/Cargo.toml | head -1)"
[[ -n "$VERSION" ]] || { echo "no version in shade-gpui/Cargo.toml" >&2; exit 1; }

cargo build --release -p shade-gpui "$@"

APP="target/release/bundle/$NAME.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/shade-gpui "$APP/Contents/MacOS/shade-gpui"
cp shade-gpui/assets/Shade.icns "$APP/Contents/Resources/Shade.icns"
cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleIdentifier</key><string>$IDENTIFIER</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>shade-gpui</string>
  <key>CFBundleIconFile</key><string>Shade</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>10.15</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
plutil -lint "$APP/Contents/Info.plist" >/dev/null
codesign --force --sign - "$APP"
echo "$APP"
