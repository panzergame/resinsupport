#!/usr/bin/env bash
# Build the web app into a folder ready to publish:  packaging/web/site.sh <folder> [--skip-build]
#
# The folder is a static site that works from any URL path, with the licence, the attributions and
# about.html, which links to the source it was built from (the GPL and the AGPL ask for it).
# Needs trunk and the wasm32-unknown-unknown target. RESINSUPPORT_COMMIT overrides the commit named.
# Adapted from SolidCraft's packaging/web/package.sh (MIT OR Apache-2.0) at dd80203d8e, itself adapted
# from PhotoCraft's (storytold/photocraft, Apache-2.0); see ATTRIBUTION.md.
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"

OUT="${1:?usage: packaging/web/site.sh <folder> [--skip-build]}"
if [ -e "$OUT" ] && [ -n "$(ls -A "$OUT")" ]; then
  echo "error: $OUT is not empty" >&2
  exit 1
fi

COMMIT="${RESINSUPPORT_COMMIT:-$(git -C "$ROOT" rev-parse HEAD)}"
[[ "$COMMIT" =~ ^[0-9a-f]{40}$ ]] || { echo "error: not a full commit id: $COMMIT" >&2; exit 1; }
if [ -n "$(git -C "$ROOT" status --porcelain)" ]; then
  warn "the work tree has changes that commit $COMMIT does not hold: do not publish this build"
fi

if [ "${2:-}" != "--skip-build" ]; then
  command -v trunk >/dev/null || { echo "error: trunk not found (cargo install trunk --locked)" >&2; exit 1; }
  (cd "$ROOT/apps/resinsupport-web" && trunk build --release --locked)
fi
SITE="$ROOT/dist/web"
[ -f "$SITE/index.html" ] || { echo "error: $SITE/index.html missing; run without --skip-build" >&2; exit 1; }
if grep -Eq "(src|href|from) *=? *[\"']/[^/]" "$SITE/index.html"; then
  echo "error: $SITE/index.html has URLs from the root; it would break in a folder" >&2
  exit 1
fi

mkdir -p "$OUT/licenses"
OUT="$(cd "$OUT" && pwd)"
cp -R "$SITE/." "$OUT/"
# As .txt, which browsers show rather than download.
cp "$ROOT/LICENSE" "$OUT/LICENSE.txt"
cp "$ROOT/ATTRIBUTION.md" "$OUT/ATTRIBUTION.txt"
cp "$ROOT/THIRD-PARTY-LICENSES.txt" "$OUT/"
for f in "$ROOT"/licenses/*; do cp "$f" "$OUT/licenses/$(basename "$f").txt"; done
sed -e "s/@VERSION@/$VERSION/g" -e "s/@DATE@/$RESINSUPPORT_BUILD_DATE/g" -e "s/@COMMIT@/$COMMIT/g" -e "s/@SHORT@/${COMMIT:0:9}/g" \
  "$ROOT/packaging/web/about.html.in" >"$OUT/about.html"
# Last: it lists every file, for the app to keep for offline use.
(cd "$ROOT" && cargo xtask web-offline "$OUT")
echo "wrote $OUT"
