#!/usr/bin/env bash
# Export the app icon master (assets/icons/app/resinsupport.svg) to the files the packages use:
#
#   assets/icons/app/linux/hicolor/<n>x<n>/apps/<APP_ID>.png   16 to 512 (AppImage, window icon)
#   assets/icons/app/windows/resinsupport.ico                  16 to 256 (embedded in the .exe)
#   assets/icons/app/macos/resinsupport.icns                   16 to 512 (the .app bundle)
#
# The exports are committed, so building a package needs none of these tools.
# Needs: inkscape, ImageMagick (convert or magick), png2icns (libicns).
set -euo pipefail
# shellcheck source=env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

SVG="$ROOT/assets/icons/app/resinsupport.svg"
OUT="$ROOT/assets/icons/app"
MAGICK="$(command -v magick || command -v convert || true)"
for tool in inkscape png2icns; do
  command -v "$tool" >/dev/null || { echo "error: $tool not found" >&2; exit 1; }
done
[ -n "$MAGICK" ] || { echo "error: ImageMagick (magick or convert) not found" >&2; exit 1; }

for s in 16 24 32 48 64 128 256 512; do
  dir="$OUT/linux/hicolor/${s}x${s}/apps"
  mkdir -p "$dir"
  inkscape -w "$s" -h "$s" -o "$dir/$APP_ID.png" "$SVG" 2>/dev/null
done

png() { echo "$OUT/linux/hicolor/$1x$1/apps/$APP_ID.png"; }
mkdir -p "$OUT/windows" "$OUT/macos"
"$MAGICK" "$(png 16)" "$(png 24)" "$(png 32)" "$(png 48)" "$(png 64)" "$(png 128)" "$(png 256)" "$OUT/windows/resinsupport.ico"
png2icns "$OUT/macos/resinsupport.icns" "$(png 16)" "$(png 32)" "$(png 48)" "$(png 128)" "$(png 256)" "$(png 512)" >/dev/null
echo "wrote $OUT/linux/hicolor, $OUT/windows/resinsupport.ico, $OUT/macos/resinsupport.icns"
