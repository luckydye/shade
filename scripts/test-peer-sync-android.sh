#!/usr/bin/env bash
# End-to-end library sync on the connected Android device (or emulator):
# installs a fresh release app, then runs
# shade-app/tests/peer_library_sync_android.rs on the device itself.
# Release: the emulator's Vulkan driver crashes on wgpu's debug labels. On an
# emulator, start it with `-gpu swiftshader_indirect`: with the host GPU, the
# app loses its wgpu device.
set -euo pipefail
cd "$(dirname "$0")/.."

SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
ADB="$SDK/platform-tools/adb"
NDK="$SDK/ndk/$(ls "$SDK/ndk" | sort -V | tail -1)"
TOOLCHAIN="$NDK/toolchains/llvm/prebuilt/$(ls "$NDK/toolchains/llvm/prebuilt" | head -1)"
TARGET="aarch64-linux-android"
PACKAGE="com.tihav.shade"

APK="$(scripts/bundle-android.sh --release | tail -1)"
"$ADB" uninstall "$PACKAGE" >/dev/null || true
"$ADB" install "$APK"
"$ADB" shell pm grant "$PACKAGE" android.permission.READ_MEDIA_IMAGES
"$ADB" shell settings put global device_name "'Sync Test Phone'"

export CC_aarch64_linux_android="$TOOLCHAIN/bin/aarch64-linux-android31-clang"
export CXX_aarch64_linux_android="$TOOLCHAIN/bin/aarch64-linux-android31-clang++"
export AR_aarch64_linux_android="$TOOLCHAIN/bin/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
TEST="$(cargo test --release -p shade-app --test peer_library_sync_android --target "$TARGET" \
  --no-run --message-format=json \
  | jq -r 'select(.profile.test == true and .target.name == "peer_library_sync_android") | .executable')"
"$ADB" push "$TEST" /data/local/tmp/peer_library_sync_android >/dev/null
"$ADB" push "$TOOLCHAIN/sysroot/usr/lib/$TARGET/libc++_shared.so" /data/local/tmp/ >/dev/null
"$ADB" shell "cd /data/local/tmp && LD_LIBRARY_PATH=/data/local/tmp ./peer_library_sync_android --ignored --nocapture"
