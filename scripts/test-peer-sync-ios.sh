#!/usr/bin/env bash
# End-to-end library sync against the app in the iOS simulator: builds and
# installs a fresh app, then runs shade-app/tests/peer_library_sync_ios.rs.
# Usage: test-peer-sync-ios.sh [simulator name, default "iPhone 17"]
set -euo pipefail
cd "$(dirname "$0")/.."

DEVICE_NAME="${1:-iPhone 17}"
SIMULATOR="$(xcrun simctl list devices available -j \
  | jq -r --arg name "$DEVICE_NAME" '[.devices[][] | select(.name == $name)][0].udid')"
[[ "$SIMULATOR" != "null" ]] || { echo "no simulator named $DEVICE_NAME" >&2; exit 1; }

APP="$(scripts/bundle-ios.sh | tail -1)"
xcrun simctl bootstatus "$SIMULATOR" -b >/dev/null
xcrun simctl uninstall "$SIMULATOR" com.tihav.shade
xcrun simctl install "$SIMULATOR" "$APP"

SHADE_IOS_SIMULATOR="$SIMULATOR" cargo test -p shade-app --test peer_library_sync_ios \
  -- --ignored --nocapture
