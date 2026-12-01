#!/usr/bin/env bash
# Build and package ResinSupport for Linux x86_64:
#
#   $DIST/resinsupport-<version>-linux-x86_64.AppImage        any distro with glibc >= the build host's
#   $DIST/resinsupport-<version>-linux-x86_64.AppImage.zsync  delta updates (needs zsyncmake)
#
# Usage: packaging/linux/package.sh [--skip-build]
#
# Needs: cargo; appimagetool (downloaded into $CARGO_TARGET_DIR if missing). Build on an old
# distro (CI: Ubuntu 22.04, glibc 2.35) so the binary runs on newer ones. Optional:
# desktop-file-validate, appstreamcli, zsyncmake (the zsync package) for the .zsync.
# Adapted from SolidCraft's packaging/linux/package.sh (MIT OR Apache-2.0) at cd1d2449b, itself
# adapted from PhotoCraft's (storytold/photocraft, Apache-2.0); see ATTRIBUTION.md.
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"
HERE="$ROOT/packaging/linux"

SKIP_BUILD=0
while [ $# -gt 0 ]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    -h | --help) sed -n '2,13p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

ARCH="$(uname -m)"
[ "$ARCH" = x86_64 ] || { echo "unsupported architecture $ARCH (x86_64 only)" >&2; exit 2; }
BASENAME="resinsupport-$VERSION-linux-$ARCH"

echo "==> ResinSupport $VERSION for Linux $ARCH"

if [ "$SKIP_BUILD" = 0 ]; then
  (cd "$ROOT" && cargo build --release --locked -p resinsupport)
fi
BIN="$CARGO_TARGET_DIR/release"
WORK="$CARGO_TARGET_DIR/linux-package"
APPDIR="$WORK/ResinSupport.AppDir"
rm -rf "$WORK"

# ---- stage an FHS tree inside the AppDir ---------------------------------------------------------
install -Dm755 "$BIN/resinsupport" "$APPDIR/usr/bin/resinsupport"
strip "$APPDIR/usr/bin/resinsupport" 2>/dev/null || true
install -Dm644 "$ROOT/assets/platforms/linux/$APP_ID.desktop" "$APPDIR/usr/share/applications/$APP_ID.desktop"
mkdir -p "$APPDIR/usr/share/metainfo"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@DATE@/$RESINSUPPORT_BUILD_DATE/g" \
  "$ROOT/assets/platforms/linux/$APP_ID.metainfo.xml.in" >"$APPDIR/usr/share/metainfo/$APP_ID.metainfo.xml"
mkdir -p "$APPDIR/usr/share/icons"
cp -R "$ROOT/assets/icons/app/linux/hicolor" "$APPDIR/usr/share/icons/"
mkdir -p "$APPDIR/usr/share/doc/resinsupport"
copy_docs "$APPDIR/usr/share/doc/resinsupport"

if command -v desktop-file-validate >/dev/null; then
  desktop-file-validate "$APPDIR/usr/share/applications/$APP_ID.desktop"
fi
if command -v appstreamcli >/dev/null; then
  appstreamcli validate --no-net --explain "$APPDIR/usr/share/metainfo/$APP_ID.metainfo.xml"
fi

# AppRun is a script, not a symlink: it installs the .desktop entry and icons into $XDG_DATA_HOME
# before launching, so Wayland compositors can resolve the window's app_id to our icon.
install -Dm755 "$HERE/AppRun" "$APPDIR/AppRun"
cp "$ROOT/assets/platforms/linux/$APP_ID.desktop" "$APPDIR/$APP_ID.desktop"
cp "$ROOT/assets/icons/app/linux/hicolor/256x256/apps/$APP_ID.png" "$APPDIR/$APP_ID.png"
ln -s "$APP_ID.png" "$APPDIR/.DirIcon"

# ---- AppImage -----------------------------------------------------------------------------------
TOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
if [ -z "$TOOL" ]; then
  TOOL="$CARGO_TARGET_DIR/appimagetool-$ARCH.AppImage"
  if [ ! -x "$TOOL" ]; then
    curl -fsSL -o "$TOOL" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
    chmod +x "$TOOL"
  fi
fi
OUT="$DIST/$BASENAME.AppImage"
TOOL="$(cd "$(dirname "$TOOL")" && pwd)/$(basename "$TOOL")"
rm -f "$OUT" "$OUT.zsync"
# Update information: AppImageUpdate and the like fetch only the changed blocks of a newer release
# through the .zsync published next to each AppImage. `latest` is the newest published release
# that is not a pre-release.
REPO="${GITHUB_REPOSITORY:-panzergame/resinsupport}"
UPDATE_INFO="gh-releases-zsync|${REPO%%/*}|${REPO#*/}|latest|resinsupport-*-linux-$ARCH.AppImage.zsync"
# Extract-and-run: works without FUSE (containers, CI). With zsyncmake on the host appimagetool
# also writes the .zsync, into its working directory, hence the cd.
(cd "$DIST" && ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --no-appstream -u "$UPDATE_INFO" "$APPDIR" "$OUT")
echo "wrote $OUT"
if [ -s "$OUT.zsync" ]; then
  echo "wrote $OUT.zsync"
else
  warn "zsyncmake not found, so $OUT.zsync was not written; AppImage delta updates need it"
fi

# The staged binary, not the AppImage: AppRun would install the desktop entry into this home.
"$APPDIR/usr/bin/resinsupport" --version
echo "==> done"
ls -lh "$DIST"
