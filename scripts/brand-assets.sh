#!/usr/bin/env bash
# Regenerates every raster brand asset from the SVG masters in crates/app/assets/brand:
# the PNG icon and favicon sizes, Reframe.icns, the Android launcher resources and the iOS app icon.
# Needs rsvg-convert (librsvg), ImageMagick and, for the .icns, macOS `iconutil`.
set -euo pipefail
cd "$(dirname "$0")/.."

B=crates/app/assets/brand
RES=android/package/res
IOS=ios/Assets.xcassets/AppIcon.appiconset
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
png() { rsvg-convert -w "$2" -h "$2" "$1" -o "$3"; }

# The two icon sizes Android launchers draw: a rounded legacy icon, and the adaptive foreground (the
# small-size cut scaled into the 66/108 safe zone).
sed 's|<rect width="256" height="256" fill="#0f1012"/>|<rect width="256" height="256" rx="56" fill="#0f1012"/>|' \
  "$B/reframe-app-icon.svg" > "$TMP/legacy.svg"
cat > "$TMP/foreground.svg" <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256"><g transform="translate(128 128) scale(.48) translate(-128 -128)"><rect x="16" y="40" width="136" height="48" rx="8" fill="#ecebe7"/><rect x="80" y="104" width="160" height="48" rx="8" fill="#ecebe7"/><rect x="16" y="168" width="104" height="48" rx="8" fill="#ecebe7"/><rect x="144" y="168" width="96" height="48" rx="8" fill="#ecebe7"/><rect x="168" y="16" width="32" height="224" rx="16" fill="#c8f046"/></g></svg>
SVG

# Opaque app icons: the App Store rejects an alpha channel.
for s in 1024 512 256 180 167 152 120; do
  png "$B/reframe-app-icon.svg" "$s" "$B/icon-$s.png"
  magick "$B/icon-$s.png" -background '#0f1012' -alpha remove -alpha off "PNG24:$B/icon-$s.png"
done
# The favicon is drawn on a 16 px grid, so these four sizes have no blurred edges.
for s in 16 32 48 64; do png "$B/reframe-favicon.svg" "$s" "$B/favicon-$s.png"; done

mkdir "$TMP/Reframe.iconset"
IS="$TMP/Reframe.iconset"
cp "$B/favicon-16.png" "$IS/icon_16x16.png"
cp "$B/favicon-32.png" "$IS/icon_16x16@2x.png"
cp "$B/favicon-32.png" "$IS/icon_32x32.png"
cp "$B/favicon-64.png" "$IS/icon_32x32@2x.png"
png "$B/reframe-app-icon.svg" 128 "$IS/icon_128x128.png"
png "$B/reframe-app-icon.svg" 256 "$IS/icon_128x128@2x.png"
cp "$IS/icon_128x128@2x.png" "$IS/icon_256x256.png"
png "$B/reframe-app-icon.svg" 512 "$IS/icon_256x256@2x.png"
cp "$IS/icon_256x256@2x.png" "$IS/icon_512x512.png"
png "$B/reframe-app-icon.svg" 1024 "$IS/icon_512x512@2x.png"
iconutil -c icns "$IS" -o "$B/Reframe.icns"

for density in mdpi:48:108 hdpi:72:162 xhdpi:96:216 xxhdpi:144:324 xxxhdpi:192:432; do
  IFS=: read -r name legacy foreground <<<"$density"
  mkdir -p "$RES/mipmap-$name"
  png "$TMP/legacy.svg" "$legacy" "$RES/mipmap-$name/ic_launcher.png"
  png "$TMP/foreground.svg" "$foreground" "$RES/mipmap-$name/ic_launcher_foreground.png"
done

mkdir -p "$IOS"
cp "$B/icon-1024.png" "$IOS/icon-1024.png"
echo "brand-assets: done"
