#!/usr/bin/env bash
# Store packages into the gitignored releases/<version>-<build>/ folder:
#   scripts/release.sh [macos|ios|android ...]     (default: all three)
#     releases/<version>-<build>/macos/Reframe.pkg      Mac App Store installer
#     releases/<version>-<build>/ios/Reframe.ipa        App Store (local build only until the iOS licensing decision)
#     releases/<version>-<build>/android/Reframe.aab    Play bundle
# Packages stay on this machine: nothing is uploaded, and none is ever attached to a GitHub Release.
# <version> is crates/app/Cargo.toml's version. <build> comes from scripts/build-number.sh on every run: a
# persistent, locked allocator (max(clock, last + 1), state in $REFRAME_STATE_DIR, default ~/.reframe), so it
# never repeats or decreases for everything sharing that state directory, even within one second, across
# worktrees, or after a clock step back. Machines with separate state directories are NOT coordinated: share
# the directory (or one allocator) to guarantee uniqueness across machines or CI. It is used as
# CFBundleVersion and Android versionCode. An ambient BUILD_NUMBER is ignored on purpose (a stale one in a
# shell once stamped a build wrongly); REFRAME_BUILD_NUMBER is a deliberate override, still validated
# against the allocator's floor. A number is consumed even if the build fails.
# Inputs come from the environment, never from the repo: DEVELOPMENT_TEAM (Apple team ID, macos and ios),
# REFRAME_KEYSTORE, REFRAME_KEY_ALIAS, REFRAME_KEYSTORE_PASS (android). Apple signing uses the distribution
# certificates in the login keychain and Xcode's automatic provisioning (-allowProvisioningUpdates).
set -euo pipefail
umask 022   # the .pkg must be readable by non-root users (ITMS-90255); see scripts/package-macos.sh
cd "$(dirname "$0")/.."

VERSION="$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name=="reframe-app") | .version')"
BUILD_NUMBER="$(scripts/build-number.sh)"   # a failed allocation must stop the release: no `export VAR=$(...)`
export BUILD_NUMBER
echo "release: version $VERSION build $BUILD_NUMBER"
OUT="releases/$VERSION-$BUILD_NUMBER"
platforms=("$@")
[ "${#platforms[@]}" -gt 0 ] || platforms=(macos ios android)

need() { for v in "$@"; do [ -n "${!v:-}" ] || { echo "release: $v is not set" >&2; exit 1; }; done; }

release_macos() {
  need DEVELOPMENT_TEAM
  scripts/package-macos.sh
  local auth=(); [ -z "${ASC_KEY_PATH:-}" ] || auth=(-authenticationKeyPath "$ASC_KEY_PATH" -authenticationKeyID "$ASC_KEY_ID" -authenticationKeyIssuerID "$ASC_ISSUER_ID")
  local app=dist/Reframe.app work=dist/macos-export
  # The App Sandbox entitlements go on the archived app; Xcode adds the application and team
  # identifiers from the profile and re-signs everything with the distribution certificate on export.
  cat > dist/Reframe.entitlements <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>com.apple.security.app-sandbox</key><true/>
  <key>com.apple.security.files.user-selected.read-write</key><true/>
  <key>com.apple.security.files.bookmarks.app-scope</key><true/>
  <key>com.apple.security.device.audio-input</key><true/>
  <key>com.apple.security.network.client</key><true/>
  <key>com.apple.security.network.server</key><true/>
</dict></plist>
PLIST
  codesign --force --deep --sign - --entitlements dist/Reframe.entitlements "$app"
  # Outgoing: the AI provider the user sets up. Incoming, on 127.0.0.1 only: signing in to a provider
  # in the browser, and the switch for other programs of this computer (docs/wiki/security.md).
  # Bookmarks: projects and library folders open again after a restart (crates/session/src/kept_folders.rs).
  local signed; signed="$(codesign -d --entitlements - --xml "$app" 2>/dev/null)"
  local need; for need in client server; do
    grep -q "com.apple.security.network.$need" <<<"$signed" || { echo "release: the app lacks network.$need" >&2; exit 1; }
  done
  grep -q com.apple.security.files.bookmarks.app-scope <<<"$signed" || { echo "release: the app lacks bookmarks" >&2; exit 1; }
  rm -rf "$work"; mkdir -p "$work/Reframe.xcarchive/Products/Applications"
  cp -RX "$app" "$work/Reframe.xcarchive/Products/Applications/"
  cat > "$work/Reframe.xcarchive/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>ArchiveVersion</key><integer>2</integer>
  <key>Name</key><string>Reframe</string>
  <key>SchemeName</key><string>Reframe</string>
  <key>ApplicationProperties</key><dict>
    <key>ApplicationPath</key><string>Applications/Reframe.app</string>
    <key>CFBundleIdentifier</key><string>surf.reframe</string>
    <key>CFBundleShortVersionString</key><string>${VERSION}</string>
    <key>CFBundleVersion</key><string>${BUILD_NUMBER}</string>
    <key>Team</key><string>${DEVELOPMENT_TEAM}</string>
  </dict>
</dict></plist>
PLIST
  local signing_xml='<key>signingStyle</key><string>automatic</string>'
  if [ -n "${MAS_PROFILE_NAME:-}" ]; then
    # Manual signing with a Mac App Store profile for surf.reframe installed from the developer portal.
    signing_xml="<key>signingStyle</key><string>manual</string><key>signingCertificate</key><string>Mac App Distribution</string><key>installerSigningCertificate</key><string>Mac Installer Distribution</string><key>provisioningProfiles</key><dict><key>surf.reframe</key><string>${MAS_PROFILE_NAME}</string></dict>"
  fi
  cat > "$work/ExportOptions.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>method</key><string>app-store-connect</string>
  <key>teamID</key><string>${DEVELOPMENT_TEAM}</string>
  ${signing_xml}
  <key>destination</key><string>export</string>
</dict></plist>
PLIST
  xcodebuild -exportArchive -archivePath "$work/Reframe.xcarchive" -exportOptionsPlist "$work/ExportOptions.plist" \
    -exportPath "$work/out" -allowProvisioningUpdates ${auth[@]+"${auth[@]}"}
  mkdir -p "$OUT/macos"
  cp "$(find "$work/out" -name '*.pkg' | head -n 1)" "$OUT/macos/Reframe.pkg"
}

release_android() {
  need REFRAME_KEYSTORE REFRAME_KEY_ALIAS REFRAME_KEYSTORE_PASS
  AAB=1 PROFILE=release VERSION_NAME="$VERSION" VERSION_CODE="$BUILD_NUMBER" scripts/android-build.sh
  mkdir -p "$OUT/android"
  cp "$(find android/build/apk/build/outputs/bundle/release -name '*.aab' | head -n 1)" "$OUT/android/Reframe.aab"
}

release_ios() {
  need DEVELOPMENT_TEAM
  TARGET=device ARCHIVE=1 scripts/ios-build.sh
  mkdir -p "$OUT/ios"
  cp "$(find ios/build/ipa -name '*.ipa' | head -n 1)" "$OUT/ios/Reframe.ipa"
}

for p in "${platforms[@]}"; do
  case "$p" in
    macos) release_macos ;;
    android) release_android ;;
    ios) release_ios ;;
    *) echo "release: unknown platform $p (macos, android, ios)" >&2; exit 2 ;;
  esac
done
find "$OUT" -type f -print 2>/dev/null | sed 's/^/release: /'
