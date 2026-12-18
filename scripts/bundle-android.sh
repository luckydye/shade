#!/usr/bin/env bash
# Build shade-mobile for Android (arm64) and assemble a signed APK at
# target/aarch64-linux-android/<profile>/bundle/Shade.apk, without Gradle:
# the app is a NativeActivity subclass plus a few Java helpers (shade-mobile/android),
# so the SDK build tools compile and package everything directly.
# Usage: bundle-android.sh [--release] [extra cargo build args]
set -euo pipefail
cd "$(dirname "$0")/.."

SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
NDK="$SDK/ndk/$(ls "$SDK/ndk" | sort -V | tail -1)"
BUILD_TOOLS="$SDK/build-tools/$(ls "$SDK/build-tools" | sort -V | tail -1)"
PLATFORM_SDK=36
ANDROID_JAR="$SDK/platforms/android-$PLATFORM_SDK/android.jar"
[[ -f "$ANDROID_JAR" ]] || { echo "missing $ANDROID_JAR (install platform android-$PLATFORM_SDK)" >&2; exit 1; }
# Android 11: the safe area comes from `WindowInsets.getInsets` (API 30).
MIN_SDK=30
API=31

IDENTIFIER="com.tihav.shade"
TARGET="aarch64-linux-android"
ABI="arm64-v8a"
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' shade-mobile/Cargo.toml | head -1)"
[[ -n "$VERSION" ]] || { echo "no version in shade-mobile/Cargo.toml" >&2; exit 1; }

# javac, d8 and apksigner run on Java: the JDK bundled with Android Studio
# unless JAVA_HOME is set.
export JAVA_HOME="${JAVA_HOME:-/Applications/Android Studio.app/Contents/jbr/Contents/Home}"

PROFILE="debug"
[[ "${1:-}" == "--release" ]] && PROFILE="release"

TOOLCHAIN="$NDK/toolchains/llvm/prebuilt/$(ls "$NDK/toolchains/llvm/prebuilt" | head -1)"
export CC_aarch64_linux_android="$TOOLCHAIN/bin/aarch64-linux-android$API-clang"
export CXX_aarch64_linux_android="$TOOLCHAIN/bin/aarch64-linux-android$API-clang++"
export AR_aarch64_linux_android="$TOOLCHAIN/bin/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
cargo build -p shade-mobile --lib --target "$TARGET" "$@"

OUT="target/$TARGET/$PROFILE/bundle"
WORK="$OUT/work"
rm -rf "$OUT"
mkdir -p "$WORK/res/values" "$WORK/res/drawable" "$WORK/res/mipmap-anydpi" "$WORK/apk/lib/$ABI"

# Native libraries: the app (stripped of its debug info) and the C++ runtime it links.
"$TOOLCHAIN/bin/llvm-strip" --strip-debug "target/$TARGET/$PROFILE/libshade_mobile.so" \
  -o "$WORK/apk/lib/$ABI/libshade_mobile.so"
cp "$TOOLCHAIN/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so" "$WORK/apk/lib/$ABI/"

# Adaptive icon: the blue gradient of Shade.icns filling the launcher's own
# shape (a legacy bitmap icon would sit on a white plate).
cat > "$WORK/res/drawable/ic_launcher_background.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<shape xmlns:android="http://schemas.android.com/apk/res/android">
  <gradient android:angle="270" android:startColor="#5A97F7"
      android:centerColor="#3B82F6" android:endColor="#2E6EDF" />
</shape>
EOF
cat > "$WORK/res/mipmap-anydpi/ic_launcher.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
  <background android:drawable="@drawable/ic_launcher_background" />
  <foreground android:drawable="@android:color/transparent" />
</adaptive-icon>
EOF
# Black from launch on (the UI is always dark), light system bar icons.
cat > "$WORK/res/values/styles.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<resources>
  <style name="Shade" parent="@android:style/Theme.Material.NoActionBar">
    <item name="android:windowBackground">@android:color/black</item>
    <item name="android:statusBarColor">@android:color/black</item>
    <item name="android:navigationBarColor">@android:color/black</item>
  </style>
</resources>
EOF
cat > "$WORK/AndroidManifest.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="$IDENTIFIER"
    android:versionCode="1"
    android:versionName="$VERSION">
  <uses-sdk android:minSdkVersion="$MIN_SDK" android:targetSdkVersion="$PLATFORM_SDK" />
  <!-- Peer sync over iroh, and finding peers on the local network (mDNS). -->
  <uses-permission android:name="android.permission.INTERNET" />
  <uses-permission android:name="android.permission.ACCESS_NETWORK_STATE" />
  <uses-permission android:name="android.permission.ACCESS_WIFI_STATE" />
  <uses-permission android:name="android.permission.CHANGE_WIFI_MULTICAST_STATE" />
  <!-- Reading the phone's photos (the pictures library is DCIM/ in shared storage). -->
  <uses-permission android:name="android.permission.READ_MEDIA_IMAGES" />
  <uses-permission android:name="android.permission.READ_EXTERNAL_STORAGE" android:maxSdkVersion="32" />
  <!-- Syncing while the phone is locked, with its progress in a notification
       (PeerSyncService). -->
  <uses-permission android:name="android.permission.FOREGROUND_SERVICE" />
  <uses-permission android:name="android.permission.FOREGROUND_SERVICE_DATA_SYNC" />
  <uses-permission android:name="android.permission.WAKE_LOCK" />
  <uses-permission android:name="android.permission.POST_NOTIFICATIONS" />
  <uses-feature android:glEsVersion="0x00030000" android:required="true" />
  <!-- Back reaches the app as a key event (GPUI's escape) rather than
       predictive back, which would finish the activity. -->
  <application
      android:label="Shade"
      android:icon="@mipmap/ic_launcher"
      android:extractNativeLibs="true"
      android:theme="@style/Shade"
      android:enableOnBackInvokedCallback="false">
    <!-- Every configuration change the app can take without being recreated:
         a recreated activity restarts the app process (see shade-mobile/src/android.rs). -->
    <activity
        android:name="dev.gpui.mobile.GpuiInputActivity"
        android:exported="true"
        android:launchMode="singleTask"
        android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboardHidden|keyboard|navigation|uiMode|density|fontScale|fontWeightAdjustment|locale|layoutDirection|colorMode|mcc|mnc|touchscreen|grammaticalGender"
        android:windowSoftInputMode="adjustResize">
      <meta-data android:name="android.app.lib_name" android:value="shade_mobile" />
      <intent-filter>
        <action android:name="android.intent.action.MAIN" />
        <category android:name="android.intent.category.LAUNCHER" />
      </intent-filter>
    </activity>
    <service
        android:name="com.tihav.shade.PeerSyncService"
        android:exported="false"
        android:foregroundServiceType="dataSync" />
  </application>
</manifest>
EOF

"$BUILD_TOOLS/aapt2" compile --dir "$WORK/res" -o "$WORK/res.zip"
"$BUILD_TOOLS/aapt2" link -I "$ANDROID_JAR" --manifest "$WORK/AndroidManifest.xml" \
  -o "$WORK/unsigned.apk" "$WORK/res.zip"
# Java helpers (native dialogs, the share sheet, the peer sync service) → classes.dex.
mkdir -p "$WORK/classes"
"$JAVA_HOME/bin/javac" --release 11 -classpath "$ANDROID_JAR" -d "$WORK/classes" \
  $(find shade-mobile/android -name '*.java')
"$BUILD_TOOLS/d8" --min-api "$MIN_SDK" --lib "$ANDROID_JAR" --output "$WORK/apk" \
  $(find "$WORK/classes" -name '*.class')
(cd "$WORK/apk" && zip -qr ../unsigned.apk lib classes.dex)
"$BUILD_TOOLS/zipalign" -f -p 4 "$WORK/unsigned.apk" "$WORK/aligned.apk"
# Sign with the configured release keystore, or fall back to the SDK debug key
# (generating one if it does not exist yet).
KEYSTORE="${ANDROID_KEYSTORE:-$HOME/.android/debug.keystore}"
KEYSTORE_PASS="${ANDROID_KEYSTORE_PASS:-android}"
KEY_ALIAS="${ANDROID_KEY_ALIAS:-androiddebugkey}"
KEY_PASS="${ANDROID_KEY_PASS:-$KEYSTORE_PASS}"
if [[ ! -f "$KEYSTORE" ]]; then
  if [[ -n "${ANDROID_KEYSTORE:-}" ]]; then
    echo "missing keystore at $KEYSTORE" >&2
    exit 1
  fi
  mkdir -p "$(dirname "$KEYSTORE")"
  "$JAVA_HOME/bin/keytool" -genkeypair -v -keystore "$KEYSTORE" -storepass "$KEYSTORE_PASS" \
    -alias "$KEY_ALIAS" -keypass "$KEY_PASS" -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=Android Debug,O=Android,C=US"
fi
"$BUILD_TOOLS/apksigner" sign --ks "$KEYSTORE" --ks-pass "pass:$KEYSTORE_PASS" \
  --ks-key-alias "$KEY_ALIAS" --key-pass "pass:$KEY_PASS" --v4-signing-enabled false \
  --out "$OUT/Shade.apk" "$WORK/aligned.apk"
rm -rf "$WORK"
echo "$OUT/Shade.apk"
