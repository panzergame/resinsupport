#!/usr/bin/env bash
# Build the web app and zip it for a release:  $DIST/resinsupport-web-<version>.zip
#
# Usage: packaging/web/package.sh [--skip-build]
#
# The zip holds packaging/web/site.sh's folder as resinsupport-web-<version>/: a static site that
# works from any URL path. packaging/web/stable.sh puts the latest release's at /app/.
# Adapted from SolidCraft's packaging/web/package.sh (MIT OR Apache-2.0) at dd80203d8e, itself adapted
# from PhotoCraft's (storytold/photocraft, Apache-2.0); see ATTRIBUTION.md.
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"

NAME="resinsupport-web-$VERSION"
WORK="$(mktemp -d)"
trap 'rm -rf "${WORK:?}"' EXIT
"$ROOT/packaging/web/site.sh" "$WORK/$NAME" "$@"
rm -f "${DIST:?}/${NAME:?}.zip"
(cd "$WORK" && zip -qr9 "$DIST/$NAME.zip" "$NAME")
echo "wrote $DIST/$NAME.zip"
