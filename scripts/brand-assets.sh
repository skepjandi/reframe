#!/usr/bin/env bash
# Regenerates every raster brand asset from the SVG masters in crates/app/assets/brand:
# the PNG icon and favicon sizes, Reframe.icns, the Android launcher resources and the iOS app icon.
# The Windows icon (reframe.ico, embedded in reframe-app.exe) and the installer's wizard images come from
# the same masters. Needs rsvg-convert (librsvg), ImageMagick and, for the .icns, macOS `iconutil`.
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

# The Windows icon: the favicon at every size Explorer, the taskbar, Alt+Tab and the shell ask for.
for s in 16 24 32 48 64 128 256; do png "$B/reframe-favicon.svg" "$s" "$TMP/ico-$s.png"; done
magick "$TMP"/ico-16.png "$TMP"/ico-24.png "$TMP"/ico-32.png "$TMP"/ico-48.png "$TMP"/ico-64.png \
  "$TMP"/ico-128.png "$TMP"/ico-256.png "$B/reframe.ico"

# The installer's wizard images (Inno Setup wants BMP): the large welcome/finish image at 100% and
# 200% scaling, and the small header tile at 100% and 200%. Flat graphite ground, the mark, the wordmark
# and a three-lane timeline cut by a playhead.
INSTALLER=crates/app/assets/brand/installer
FONT=crates/app/assets/fonts/InstrumentSans-SemiBold.ttf
FONT_BODY=crates/app/assets/fonts/InstrumentSans-Regular.ttf
mkdir -p "$INSTALLER"
cat > "$TMP/wizard.svg" <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 164 314"><rect width="164" height="314" fill="#0f1012"/><g transform="translate(26 44) scale(.4375)"><rect x="24" y="48" width="136" height="40" rx="8" fill="#ecebe7"/><rect x="88" y="108" width="144" height="40" rx="8" fill="#ecebe7"/><rect x="24" y="168" width="104" height="40" rx="8" fill="#ecebe7"/><rect x="152" y="168" width="80" height="40" rx="8" fill="#ecebe7"/><rect x="176" y="24" width="24" height="208" rx="12" fill="#c8f046"/></g><rect x="16" y="254" width="72" height="8" rx="3" fill="#3a4766"/><rect x="94" y="254" width="54" height="8" rx="3" fill="#3a4766"/><rect x="16" y="268" width="40" height="8" rx="3" fill="#5b3f66"/><rect x="62" y="268" width="86" height="8" rx="3" fill="#5b3f66"/><rect x="16" y="282" width="100" height="8" rx="3" fill="#2c5a52"/><rect x="122" y="282" width="26" height="8" rx="3" fill="#2c5a52"/><rect x="90" y="246" width="3" height="52" rx="1.5" fill="#ff5d4a"/></svg>
SVG
for scale in 1:164 2:328; do
  IFS=: read -r f w <<<"$scale"
  h=$(( w * 314 / 164 ))
  rsvg-convert -w "$w" -h "$h" "$TMP/wizard.svg" -o "$TMP/wizard-$w.png"
  magick "$TMP/wizard-$w.png" -font "$FONT" -fill '#ecebe7' -pointsize "$(awk "BEGIN{print 25*$f}")" \
    -gravity NorthWest -annotate "+$(awk "BEGIN{print int(18*$f)}")+$(awk "BEGIN{print int(176*$f)}")" 'reframe' \
    -font "$FONT_BODY" -fill '#8a8a90' -pointsize "$(awk "BEGIN{print 10.5*$f}")" \
    -annotate "+$(awk "BEGIN{print int(19*$f)}")+$(awk "BEGIN{print int(212*$f)}")" 'Local-first video editor' \
    -background '#0f1012' -alpha remove -alpha off "BMP3:$INSTALLER/wizard-$w.bmp"
done
for w in 55 110; do
  png "$B/reframe-favicon.svg" "$w" "$TMP/small-$w.png"
  magick "$TMP/small-$w.png" -background white -alpha remove -alpha off "BMP3:$INSTALLER/wizard-small-$w.bmp"
done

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
