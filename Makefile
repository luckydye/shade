SHELL := /usr/bin/env bash
.DEFAULT_GOAL := help

APP_NAME := Shade
IDENTIFIER := com.tihav.shade
DESKTOP_VERSION := $(shell sed -n 's/^version = "\(.*\)"$$/\1/p' shade-desktop/Cargo.toml | head -1)
MOBILE_VERSION := $(shell sed -n 's/^version = "\(.*\)"$$/\1/p' shade-mobile/Cargo.toml | head -1)

DATA_DIR ?= target/mobile-data
DEVICE ?= iPhone 17
NPM_SCOPE ?=
ARGS ?=
CARGO_ARGS ?=
IOS_PROFILE ?= debug
ANDROID_PROFILE ?= release

MIN_IOS := 16.0
ANDROID_MIN_SDK := 30
ANDROID_API := 31
ANDROID_PLATFORM_SDK := 36

.PHONY: help dev build install \
	lib-api lib-package npm-build \
	web-wasm web-wasm-dev web-dev web-build \
	website-dev website-build \
	mobile-dev ios-build ios-sim android-build android-run

help: ## Show available targets
	@awk 'BEGIN {FS = ":.*## "} /^[a-zA-Z0-9_-]+:.*## / {printf "  %-16s %s\n", $$1, $$2}' $(MAKEFILE_LIST)

## Desktop

dev: ## Run the desktop app (shade-desktop)
	cargo run -p shade-desktop

define MACOS_INFO_PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$(APP_NAME)</string>
  <key>CFBundleDisplayName</key><string>$(APP_NAME)</string>
  <key>CFBundleIdentifier</key><string>$(IDENTIFIER)</string>
  <key>CFBundleVersion</key><string>$(DESKTOP_VERSION)</string>
  <key>CFBundleShortVersionString</key><string>$(DESKTOP_VERSION)</string>
  <key>CFBundleExecutable</key><string>$(APP_NAME)</string>
  <key>CFBundleIconFile</key><string>$(APP_NAME)</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>10.15</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
endef
export MACOS_INFO_PLIST

build: ## Build the macOS desktop bundle (target/release/bundle/Shade.app)
	@set -euo pipefail; \
	[[ "$$(uname)" == "Darwin" ]] || { echo "make build must run on macOS" >&2; exit 1; }; \
	[[ -n "$(DESKTOP_VERSION)" ]] || { echo "no version in shade-desktop/Cargo.toml" >&2; exit 1; }; \
	cargo build --release -p shade-desktop $(CARGO_ARGS); \
	APP="target/release/bundle/$(APP_NAME).app"; \
	rm -rf "$$APP"; \
	mkdir -p "$$APP/Contents/MacOS" "$$APP/Contents/Resources"; \
	cp target/release/$(APP_NAME) "$$APP/Contents/MacOS/$(APP_NAME)"; \
	cp shade-gpui/assets/$(APP_NAME).icns "$$APP/Contents/Resources/$(APP_NAME).icns"; \
	printf '%s\n' "$$MACOS_INFO_PLIST" > "$$APP/Contents/Info.plist"; \
	plutil -lint "$$APP/Contents/Info.plist" >/dev/null; \
	codesign --force --sign - "$$APP"; \
	echo "$$APP"

install: build ## Build and install Shade.app into /Applications
	rm -rf "/Applications/$(APP_NAME).app"
	cp -R target/release/bundle/$(APP_NAME).app /Applications/

## Library & Packaging

lib-api: ## Check libshade's public API (ARGS=--update to refresh public-api.txt)
	bash scripts/check-public-api.sh $(ARGS)

lib-package: ## Verify libshade crates.io packaging (dry-run tarball check)
	cargo package -p libshade --allow-dirty

npm-build: ## Build publishable npm package `libshade` (optional: NPM_SCOPE=...)
	@set -euo pipefail; \
	wasm-pack build shade-wasm \
		--target web \
		--out-dir ../target/npm-pkg \
		--out-name libshade \
		--release \
		$(if $(NPM_SCOPE),--scope $(NPM_SCOPE),); \
	PKG_NAME="$(if $(NPM_SCOPE),@$(NPM_SCOPE)/,)libshade"; \
	python3 -c 'import json, sys; p="target/npm-pkg/package.json"; d=json.load(open(p)); d["name"]=sys.argv[1]; json.dump(d, open(p, "w"), indent=2)' "$$PKG_NAME"; \
	cp LICENSE target/npm-pkg/LICENSE; \
	echo "npm package $$PKG_NAME ready at target/npm-pkg/"

## Web & Website

web-wasm: ## Build release WASM bundle for shade-web
	wasm-pack build shade-wasm \
		--target web \
		--out-dir ../shade-web/src/wasm \
		--no-pack \
		--release
	@echo "WASM build complete -> shade-web/src/wasm/"

web-wasm-dev: ## Build dev WASM bundle for shade-web
	wasm-pack build shade-wasm \
		--target web \
		--out-dir ../shade-web/src/wasm \
		--no-pack \
		--dev
	@echo "WASM dev build complete -> shade-web/src/wasm/"

web-dev: ## Start the web-only WASM UI
	cd shade-web && bun run dev

web-build: ## Build the web-only WASM UI
	cd shade-web && bun run build

website-dev: ## Start the website dev server
	cd website && bun run dev

website-build: web-wasm web-build ## Build the website with embedded web app
	cd website && bun run build && mv ../shade-web/dist/shade dist/app

## Mobile

mobile-dev: ## Run the touch UI (shade-mobile) in a desktop window
	cargo run -p shade-mobile -- --data-dir "$(DATA_DIR)"

define IOS_INFO_PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$(APP_NAME)</string>
  <key>CFBundleDisplayName</key><string>$(APP_NAME)</string>
  <key>CFBundleIdentifier</key><string>$(IDENTIFIER)</string>
  <key>CFBundleVersion</key><string>$(MOBILE_VERSION)</string>
  <key>CFBundleShortVersionString</key><string>$(MOBILE_VERSION)</string>
  <key>CFBundleExecutable</key><string>$(APP_NAME)</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleIcons</key>
  <dict>
    <key>CFBundlePrimaryIcon</key>
    <dict>
      <key>CFBundleIconFiles</key><array><string>AppIcon60x60</string></array>
    </dict>
  </dict>
  <key>MinimumOSVersion</key><string>$(MIN_IOS)</string>
  <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
  <key>UILaunchScreen</key><dict/>
  <key>UIUserInterfaceStyle</key><string>Dark</string>
  <key>UIRequiresFullScreen</key><true/>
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
endef
export IOS_INFO_PLIST

ios-build: ## Build the iOS simulator bundle (optional: IOS_PROFILE=release)
	@set -euo pipefail; \
	[[ "$$(uname)" == "Darwin" ]] || { echo "make ios-build must run on macOS" >&2; exit 1; }; \
	[[ -n "$(MOBILE_VERSION)" ]] || { echo "no version in shade-mobile/Cargo.toml" >&2; exit 1; }; \
	TARGET="aarch64-apple-ios-sim"; \
	RELEASE_FLAG=""; [[ "$(IOS_PROFILE)" == "release" ]] && RELEASE_FLAG="--release"; \
	IPHONEOS_DEPLOYMENT_TARGET="$(MIN_IOS)" cargo build -p shade-mobile --target "$$TARGET" $$RELEASE_FLAG $(CARGO_ARGS); \
	APP="target/$$TARGET/$(IOS_PROFILE)/bundle/$(APP_NAME).app"; \
	rm -rf "$$APP"; \
	mkdir -p "$$APP"; \
	cp "target/$$TARGET/$(IOS_PROFILE)/$(APP_NAME)" "$$APP/$(APP_NAME)"; \
	sips -s format png -z 512 512 shade-gpui/assets/$(APP_NAME).icns --out "$$APP/icon.png" >/dev/null; \
	sips -c 300 300 "$$APP/icon.png" >/dev/null; \
	sips -z 120 120 "$$APP/icon.png" --out "$$APP/AppIcon60x60@2x.png" >/dev/null; \
	sips -z 180 180 "$$APP/icon.png" --out "$$APP/AppIcon60x60@3x.png" >/dev/null; \
	rm "$$APP/icon.png"; \
	printf '%s\n' "$$IOS_INFO_PLIST" > "$$APP/Info.plist"; \
	plutil -lint "$$APP/Info.plist" >/dev/null; \
	codesign --force --sign - "$$APP"; \
	echo "$$APP"

ios-sim: ios-build ## Build, install, and launch on an iOS simulator
	xcrun simctl bootstatus "$(DEVICE)" -b
	open "$$(xcode-select -p)/../Applications/DeviceHub.app"
	xcrun simctl install "$(DEVICE)" target/aarch64-apple-ios-sim/$(IOS_PROFILE)/bundle/$(APP_NAME).app
	xcrun simctl launch --console-pty --terminate-running-process "$(DEVICE)" $(IDENTIFIER)

define ANDROID_IC_BG_XML
<?xml version="1.0" encoding="utf-8"?>
<shape xmlns:android="http://schemas.android.com/apk/res/android">
  <gradient android:angle="270" android:startColor="#5A97F7"
      android:centerColor="#3B82F6" android:endColor="#2E6EDF" />
</shape>
endef
export ANDROID_IC_BG_XML

define ANDROID_IC_LAUNCHER_XML
<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
  <background android:drawable="@drawable/ic_launcher_background" />
  <foreground android:drawable="@android:color/transparent" />
</adaptive-icon>
endef
export ANDROID_IC_LAUNCHER_XML

define ANDROID_STYLES_XML
<?xml version="1.0" encoding="utf-8"?>
<resources>
  <style name="Shade" parent="@android:style/Theme.Material.NoActionBar">
    <item name="android:windowBackground">@android:color/black</item>
    <item name="android:statusBarColor">@android:color/black</item>
    <item name="android:navigationBarColor">@android:color/black</item>
  </style>
</resources>
endef
export ANDROID_STYLES_XML

define ANDROID_MANIFEST_XML
<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="$(IDENTIFIER)"
    android:versionCode="1"
    android:versionName="$(MOBILE_VERSION)">
  <uses-sdk android:minSdkVersion="$(ANDROID_MIN_SDK)" android:targetSdkVersion="$(ANDROID_PLATFORM_SDK)" />
  <uses-permission android:name="android.permission.INTERNET" />
  <uses-permission android:name="android.permission.ACCESS_NETWORK_STATE" />
  <uses-permission android:name="android.permission.ACCESS_WIFI_STATE" />
  <uses-permission android:name="android.permission.CHANGE_WIFI_MULTICAST_STATE" />
  <uses-permission android:name="android.permission.READ_MEDIA_IMAGES" />
  <uses-permission android:name="android.permission.READ_EXTERNAL_STORAGE" android:maxSdkVersion="32" />
  <uses-permission android:name="android.permission.FOREGROUND_SERVICE" />
  <uses-permission android:name="android.permission.FOREGROUND_SERVICE_DATA_SYNC" />
  <uses-permission android:name="android.permission.WAKE_LOCK" />
  <uses-permission android:name="android.permission.POST_NOTIFICATIONS" />
  <uses-feature android:glEsVersion="0x00030000" android:required="true" />
  <application
      android:label="$(APP_NAME)"
      android:icon="@mipmap/ic_launcher"
      android:extractNativeLibs="true"
      android:theme="@style/Shade"
      android:enableOnBackInvokedCallback="false">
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
endef
export ANDROID_MANIFEST_XML

android-build: ## Build the Android APK (optional: ANDROID_PROFILE=debug)
	@set -euo pipefail; \
	SDK="$${ANDROID_HOME:-$$HOME/Library/Android/sdk}"; \
	NDK="$$SDK/ndk/$$(ls "$$SDK/ndk" | sort -V | tail -1)"; \
	BUILD_TOOLS="$$SDK/build-tools/$$(ls "$$SDK/build-tools" | sort -V | tail -1)"; \
	ANDROID_JAR="$$SDK/platforms/android-$(ANDROID_PLATFORM_SDK)/android.jar"; \
	[[ -f "$$ANDROID_JAR" ]] || { echo "missing $$ANDROID_JAR (install platform android-$(ANDROID_PLATFORM_SDK))" >&2; exit 1; }; \
	[[ -n "$(MOBILE_VERSION)" ]] || { echo "no version in shade-mobile/Cargo.toml" >&2; exit 1; }; \
	export JAVA_HOME="$${JAVA_HOME:-/Applications/Android Studio.app/Contents/jbr/Contents/Home}"; \
	TARGET="aarch64-linux-android"; \
	ABI="arm64-v8a"; \
	RELEASE_FLAG=""; [[ "$(ANDROID_PROFILE)" == "release" ]] && RELEASE_FLAG="--release"; \
	TOOLCHAIN="$$NDK/toolchains/llvm/prebuilt/$$(ls "$$NDK/toolchains/llvm/prebuilt" | head -1)"; \
	export CC_aarch64_linux_android="$$TOOLCHAIN/bin/aarch64-linux-android$(ANDROID_API)-clang"; \
	export CXX_aarch64_linux_android="$$TOOLCHAIN/bin/aarch64-linux-android$(ANDROID_API)-clang++"; \
	export AR_aarch64_linux_android="$$TOOLCHAIN/bin/llvm-ar"; \
	export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$$CC_aarch64_linux_android"; \
	cargo build -p shade-mobile --lib --target "$$TARGET" $$RELEASE_FLAG $(CARGO_ARGS); \
	OUT="target/$$TARGET/$(ANDROID_PROFILE)/bundle"; \
	WORK="$$OUT/work"; \
	rm -rf "$$OUT"; \
	mkdir -p "$$WORK/res/values" "$$WORK/res/drawable" "$$WORK/res/mipmap-anydpi" "$$WORK/apk/lib/$$ABI" "$$WORK/classes"; \
	"$$TOOLCHAIN/bin/llvm-strip" --strip-debug "target/$$TARGET/$(ANDROID_PROFILE)/libshade_mobile.so" \
		-o "$$WORK/apk/lib/$$ABI/libshade_mobile.so"; \
	cp "$$TOOLCHAIN/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so" "$$WORK/apk/lib/$$ABI/"; \
	printf '%s\n' "$$ANDROID_IC_BG_XML" > "$$WORK/res/drawable/ic_launcher_background.xml"; \
	printf '%s\n' "$$ANDROID_IC_LAUNCHER_XML" > "$$WORK/res/mipmap-anydpi/ic_launcher.xml"; \
	printf '%s\n' "$$ANDROID_STYLES_XML" > "$$WORK/res/values/styles.xml"; \
	printf '%s\n' "$$ANDROID_MANIFEST_XML" > "$$WORK/AndroidManifest.xml"; \
	"$$BUILD_TOOLS/aapt2" compile --dir "$$WORK/res" -o "$$WORK/res.zip"; \
	"$$BUILD_TOOLS/aapt2" link -I "$$ANDROID_JAR" --manifest "$$WORK/AndroidManifest.xml" \
		-o "$$WORK/unsigned.apk" "$$WORK/res.zip"; \
	"$$JAVA_HOME/bin/javac" --release 11 -classpath "$$ANDROID_JAR" -d "$$WORK/classes" \
		$$(find shade-mobile/android -name '*.java'); \
	"$$BUILD_TOOLS/d8" --min-api "$(ANDROID_MIN_SDK)" --lib "$$ANDROID_JAR" --output "$$WORK/apk" \
		$$(find "$$WORK/classes" -name '*.class'); \
	(cd "$$WORK/apk" && zip -qr ../unsigned.apk lib classes.dex); \
	"$$BUILD_TOOLS/zipalign" -f -p 4 "$$WORK/unsigned.apk" "$$WORK/aligned.apk"; \
	KEYSTORE="$${ANDROID_KEYSTORE:-$$HOME/.android/debug.keystore}"; \
	KEYSTORE_PASS="$${ANDROID_KEYSTORE_PASS:-android}"; \
	KEY_ALIAS="$${ANDROID_KEY_ALIAS:-androiddebugkey}"; \
	KEY_PASS="$${ANDROID_KEY_PASS:-$$KEYSTORE_PASS}"; \
	if [[ ! -f "$$KEYSTORE" ]]; then \
		if [[ -n "$${ANDROID_KEYSTORE:-}" ]]; then echo "missing keystore at $$KEYSTORE" >&2; exit 1; fi; \
		mkdir -p "$$(dirname "$$KEYSTORE")"; \
		"$$JAVA_HOME/bin/keytool" -genkeypair -v -keystore "$$KEYSTORE" -storepass "$$KEYSTORE_PASS" \
			-alias "$$KEY_ALIAS" -keypass "$$KEY_PASS" -keyalg RSA -keysize 2048 -validity 10000 \
			-dname "CN=Android Debug,O=Android,C=US"; \
	fi; \
	"$$BUILD_TOOLS/apksigner" sign --ks "$$KEYSTORE" --ks-pass "pass:$$KEYSTORE_PASS" \
		--ks-key-alias "$$KEY_ALIAS" --key-pass "pass:$$KEY_PASS" --v4-signing-enabled false \
		--out "$$OUT/$(APP_NAME).apk" "$$WORK/aligned.apk"; \
	rm -rf "$$WORK"; \
	echo "$$OUT/$(APP_NAME).apk"

android-run: android-build ## Build, install, and launch on connected Android device/emulator
	adb install -r target/aarch64-linux-android/$(ANDROID_PROFILE)/bundle/$(APP_NAME).apk
	adb shell am start -S -n $(IDENTIFIER)/dev.gpui.mobile.GpuiInputActivity
	adb logcat -v brief -s shade:I
