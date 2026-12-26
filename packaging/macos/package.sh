#!/usr/bin/env bash
# Build and package ResinSupport for macOS:
#
#   $DIST/resinsupport-<version>-macos-<arch>.dmg   ResinSupport.app on a drag-to-Applications disk image
#
# Usage: packaging/macos/package.sh [--arch universal|aarch64|x86_64] [--skip-build]
#        packaging/macos/package.sh --build-only <rust-target>
#
# --build-only builds just that target (aarch64-apple-darwin or x86_64-apple-darwin) and stops, so
# the release workflow can build the two halves of the universal binary on separate runners; a
# later `--arch universal --skip-build` run joins the binaries it finds under
# $CARGO_TARGET_DIR/<target>/release/ and packages them.
#
# The app is ad-hoc signed, not notarized: first launch needs right-click > Open.
# Adapted from SolidCraft's packaging/macos/package.sh (MIT OR Apache-2.0) at cd1d2449b, itself
# adapted from PhotoCraft's (storytold/photocraft, Apache-2.0); see ATTRIBUTION.md.
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"

ARCH=universal
SKIP_BUILD=0
BUILD_ONLY=
while [ $# -gt 0 ]; do
  case "$1" in
    --arch) ARCH="$2"; shift 2 ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    --build-only) BUILD_ONLY="$2"; shift 2 ;;
    -h | --help) sed -n '2,14p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
case "$ARCH" in
  universal) TARGETS=(aarch64-apple-darwin x86_64-apple-darwin) ;;
  aarch64) TARGETS=(aarch64-apple-darwin) ;;
  x86_64) TARGETS=(x86_64-apple-darwin) ;;
  *) echo "unknown --arch $ARCH" >&2; exit 2 ;;
esac
if [ -n "$BUILD_ONLY" ] && [ "$SKIP_BUILD" = 1 ]; then
  echo "--skip-build and --build-only exclude each other" >&2; exit 2
fi

# Keep in sync with LSMinimumSystemVersion in Info.plist.in.
export MACOSX_DEPLOYMENT_TARGET=11.0
SHORT_VERSION="${VERSION%%-*}"
WORK="$CARGO_TARGET_DIR/macos-package"
APP="$WORK/ResinSupport.app"
ICNS="$ROOT/assets/icons/app/macos/resinsupport.icns"
DMG="$DIST/resinsupport-$VERSION-macos-$ARCH.dmg"

if [ -n "$BUILD_ONLY" ]; then
  case "$BUILD_ONLY" in
    aarch64-apple-darwin | x86_64-apple-darwin) ;;
    *) echo "unknown --build-only target $BUILD_ONLY" >&2; exit 2 ;;
  esac
  echo "==> ResinSupport $VERSION for macOS ($BUILD_ONLY, build only)"
  (cd "$ROOT" && cargo build --release --locked -p resinsupport --target "$BUILD_ONLY")
  exit 0
fi

echo "==> ResinSupport $VERSION for macOS ($ARCH)"
if [ "$SKIP_BUILD" = 0 ]; then
  args=()
  for t in "${TARGETS[@]}"; do args+=(--target "$t"); done
  (cd "$ROOT" && cargo build --release --locked -p resinsupport "${args[@]}")
fi

rm -rf "$WORK"
mkdir -p "$WORK/bin"
inputs=()
for t in "${TARGETS[@]}"; do inputs+=("$CARGO_TARGET_DIR/$t/release/resinsupport"); done
lipo -create -output "$WORK/bin/resinsupport" "${inputs[@]}"
lipo -info "$WORK/bin/resinsupport"

# ---- ResinSupport.app --------------------------------------------------------------------------
echo "==> assembling $APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/Licenses"
cp "$WORK/bin/resinsupport" "$APP/Contents/MacOS/ResinSupport"
cp "$ICNS" "$APP/Contents/Resources/ResinSupport.icns"
copy_docs "$APP/Contents/Resources/Licenses"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@SHORT_VERSION@/$SHORT_VERSION/g" "$ROOT/assets/platforms/macos/Info.plist.in" >"$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
printf 'APPL????' >"$APP/Contents/PkgInfo"
# Apple silicon refuses unsigned code, so the bundle gets the ad-hoc signature.
codesign --force --sign - --timestamp=none "$APP"
codesign --verify --strict --deep --verbose=2 "$APP"

# ---- DMG ---------------------------------------------------------------------------------------
echo "==> building $DMG"
# dmgbuild (hash-pinned, packaging/macos/dmg-requirements.txt) writes the window layout and the
# icon positions into the image without a Finder session.
VENV="$WORK/dmg-venv"
python3 -m venv "$VENV"
"$VENV/bin/pip" install --quiet --disable-pip-version-check --require-hashes -r "$ROOT/packaging/macos/dmg-requirements.txt"
rm -f "$DMG"
"$VENV/bin/dmgbuild" -s "$ROOT/assets/platforms/macos/dmg/settings.py" \
  -D "app=$APP" -D "icns=$ICNS" ResinSupport "$DMG"

# Check the image as a user gets it: mount it and look inside.
MNT="$(mktemp -d)"
hdiutil attach -readonly -nobrowse -mountpoint "$MNT" "$DMG"
ls -la "$MNT" "$MNT/ResinSupport.app/Contents" "$MNT/ResinSupport.app/Contents/MacOS" "$MNT/ResinSupport.app/Contents/Resources"
test -L "$MNT/Applications" && test "$(readlink "$MNT/Applications")" = /Applications
test -s "$MNT/.DS_Store" && test -s "$MNT/.VolumeIcon.icns"
PLIST="$MNT/ResinSupport.app/Contents/Info.plist"
plutil -lint "$PLIST"
for key in CFBundleName CFBundleDisplayName CFBundleExecutable CFBundleIconFile; do
  test "$(/usr/libexec/PlistBuddy -c "Print :$key" "$PLIST")" = ResinSupport
done
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$PLIST")" = "$APP_ID"
cmp "$ICNS" "$MNT/ResinSupport.app/Contents/Resources/ResinSupport.icns"
test -s "$MNT/ResinSupport.app/Contents/Resources/Licenses/LICENSE"
test -s "$MNT/ResinSupport.app/Contents/Resources/Licenses/THIRD-PARTY-LICENSES.txt"
case "$ARCH" in universal) WANT=(arm64 x86_64) ;; aarch64) WANT=(arm64) ;; *) WANT=(x86_64) ;; esac
for arch in "${WANT[@]}"; do
  lipo "$MNT/ResinSupport.app/Contents/MacOS/ResinSupport" -verify_arch "$arch"
done
# Not --strict: the mounted HFS volume adds Finder info, which strict verification rejects.
codesign --verify --deep --verbose=2 "$MNT/ResinSupport.app"
"$MNT/ResinSupport.app/Contents/MacOS/ResinSupport" --version
hdiutil detach "$MNT"

echo "==> done"
ls -lh "$DMG"
