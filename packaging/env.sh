# shellcheck shell=bash
# Shared setup for the packaging scripts. Source it: `. "$(dirname "$0")/../env.sh"`.
# Adapted from SolidCraft's packaging/env.sh (MIT OR Apache-2.0) at cd1d2449b, itself adapted from
# PhotoCraft's (storytold/photocraft, Apache-2.0); see ATTRIBUTION.md.
#
# Exports:
#   ROOT                       workspace root
#   VERSION                    [workspace.package] version from Cargo.toml (override: RESINSUPPORT_VERSION)
#   DIST                       output directory for release artifacts (default: $ROOT/dist/release)
#   RESINSUPPORT_BUILD_DATE    UTC build date, YYYY-MM-DD
#   CARGO_TARGET_DIR           cargo's target dir (default: $ROOT/target)
#   APP_ID                     the reverse-DNS id

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export ROOT

# The version lives in one place: `[workspace.package] version` in the root Cargo.toml.
workspace_version() {
  awk '
    /^\[/ { in_pkg = ($0 == "[workspace.package]") ; next }
    in_pkg && $1 == "version" { gsub(/[" ]/, "", $3); print $3; exit }
  ' "$ROOT/Cargo.toml"
}

VERSION="${RESINSUPPORT_VERSION:-$(workspace_version)}"
if [ -z "$VERSION" ]; then
  echo "error: could not read [workspace.package] version from $ROOT/Cargo.toml" >&2
  exit 1
fi
export VERSION

DIST="${DIST:-$ROOT/dist/release}"
mkdir -p "$DIST"
DIST="$(cd "$DIST" && pwd)"
export DIST

export RESINSUPPORT_BUILD_DATE="${RESINSUPPORT_BUILD_DATE:-$(date -u +%Y-%m-%d)}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
# The desktop entry, metainfo and icon names, the macOS bundle id and the window's Wayland app_id /
# X11 class (apps/resinsupport/src/main.rs). Fixed once released: launchers pin entries by it.
APP_ID=io.github.panzergame.resinsupport
export APP_ID

# Emit a GitHub Actions warning (plain stderr outside Actions).
warn() {
  if [ -n "${GITHUB_ACTIONS:-}" ]; then echo "::warning::$*"; else echo "warning: $*" >&2; fi
}

# Copy the readme, the licence and the attributions (with the ported projects' licence texts).
copy_docs() {
  local dest="$1" f
  for f in README.md LICENSE ATTRIBUTION.md THIRD-PARTY-LICENSES.txt; do
    if [ -f "$ROOT/$f" ]; then cp "$ROOT/$f" "$dest/"; fi
  done
  if [ -d "$ROOT/licenses" ]; then cp -R "$ROOT/licenses" "$dest/"; fi
}
