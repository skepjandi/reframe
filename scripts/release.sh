#!/usr/bin/env bash
# Store packages into the gitignored releases/<version>-<build>/ folder:
#   scripts/release.sh [macos|android|ios ...]     (default: macos android)
#     releases/<version>-<build>/macos/Reframe-MacAppStore.pkg
#     releases/<version>-<build>/android/Reframe.aab
#     releases/<version>-<build>/ios/Reframe.ipa     (not implemented: see docs/wiki/store-release.md#blockers)
# Packages stay on this machine: nothing is uploaded, and none is ever attached to a GitHub Release.
# <version> is crates/app/Cargo.toml's version; <build> is BUILD_NUMBER, default the commit count of HEAD
# (strictly increasing on main), used as CFBundleVersion and Android versionCode.
# Signing inputs come from the environment, never from the repo: see docs/wiki/store-release.md#environment.
# UNVERIFIED end to end: needs the owner's certificates, profile and keystore.
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name=="reframe-app") | .version')"
export BUILD_NUMBER="${BUILD_NUMBER:-$(git rev-list --count HEAD)}"
OUT="releases/$VERSION-$BUILD_NUMBER"
platforms=("$@")
[ "${#platforms[@]}" -gt 0 ] || platforms=(macos android)

need() { for v in "$@"; do [ -n "${!v:-}" ] || { echo "release: $v is not set" >&2; exit 1; }; done; }

release_macos() {
  need APP_SIGN_IDENTITY PKG_SIGN_IDENTITY MAS_PROFILE
  [ -f "$MAS_PROFILE" ] || { echo "release: MAS_PROFILE is not a file: $MAS_PROFILE" >&2; exit 1; }
  scripts/package-macos.sh
  local app=dist/Reframe.app ent
  ent="$(mktemp)"; trap 'rm -f "$ent"' RETURN
  cat > "$ent" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>com.apple.security.app-sandbox</key><true/>
  <key>com.apple.security.files.user-selected.read-write</key><true/>
  <key>com.apple.application-identifier</key><string>${DEVELOPMENT_TEAM:?DEVELOPMENT_TEAM is not set}.surf.reframe</string>
  <key>com.apple.developer.team-identifier</key><string>${DEVELOPMENT_TEAM}</string>
</dict></plist>
PLIST
  cp "$MAS_PROFILE" "$app/Contents/embedded.provisionprofile"
  find "$app" -type f \( -name '*.dylib' -o -perm -111 \) -not -path '*/Contents/MacOS/*' \
    -exec codesign --force --options runtime --timestamp --sign "$APP_SIGN_IDENTITY" {} +
  codesign --force --options runtime --timestamp --entitlements "$ent" --sign "$APP_SIGN_IDENTITY" "$app"
  codesign --verify --deep --strict "$app"
  mkdir -p "$OUT/macos"
  productbuild --component "$app" /Applications --sign "$PKG_SIGN_IDENTITY" "$OUT/macos/Reframe-MacAppStore.pkg"
}

release_android() {
  need REFRAME_KEYSTORE REFRAME_KEY_ALIAS REFRAME_KEYSTORE_PASS
  AAB=1 PROFILE=release VERSION_NAME="$VERSION" VERSION_CODE="$BUILD_NUMBER" scripts/android-build.sh
  mkdir -p "$OUT/android"
  cp "$(find android/build/apk/build/outputs/bundle/release -name '*.aab' | head -n 1)" "$OUT/android/Reframe.aab"
}

release_ios() {
  echo "release: ios is not implemented: App Store licensing decision, Release device build and signed FFmpeg embedding are open (docs/wiki/store-release.md#blockers)" >&2
  exit 1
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
