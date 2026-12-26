#!/usr/bin/env bash
# Put the released web app into a folder:  packaging/web/stable.sh <folder>
#
# It is the zip packaging/web/package.sh made, as attached to the newest published release that is
# not a pre-release and has one: released once, never rebuilt. Until there is one, the folder gets a
# page that leads to the development version. Anything else that goes wrong fails, as a deployment
# replaces the whole site and would take the app away.
# Needs gh and GH_TOKEN; GITHUB_REPOSITORY names the repository.
# Adapted from SolidCraft's packaging/web-channels.sh (MIT OR Apache-2.0) at dd80203d8e; see ATTRIBUTION.md.
set -euo pipefail

OUT="${1:?usage: packaging/web/stable.sh <folder>}"
repo="${GITHUB_REPOSITORY:?}"
if [ -e "$OUT" ] && [ -n "$(ls -A "$OUT")" ]; then
  echo "error: $OUT is not empty" >&2
  exit 1
fi
mkdir -p "$OUT"

# By version, not date: a fix to an old version doesn't replace a newer one.
tags="$(gh api --paginate "repos/$repo/releases?per_page=100" \
  --jq '.[] | select((.draft or .prerelease | not) and any(.assets[]; .name | test("^resinsupport-web-.*\\.zip$"))) | .tag_name')"
tag="$(printf '%s\n' "$tags" | sort -V | tail -n1)"

if [ -z "$tag" ]; then
  echo "no release has a web app yet: a page leads to the development version"
  cat >"$OUT/index.html" <<'HTML'
<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="robots" content="noindex">
  <meta name="color-scheme" content="light dark">
  <title>ResinSupport</title>
  <style>body { max-width: 40rem; margin: 3rem auto; padding: 0 1rem; font: 16px/1.5 system-ui, sans-serif; }</style>
</head>
<body>
  <h1>Not released yet</h1>
  <p>The next release of ResinSupport will open here. Until then, <a href="../app-edge/">open the
    development version</a>, or read the <a href="../">user guide</a>.</p>
</body>
</html>
HTML
  exit 0
fi

work="$(mktemp -d)"
trap 'rm -rf "${work:?}"' EXIT
zip="resinsupport-web-${tag#v}.zip"
gh release download "$tag" --repo "$repo" --pattern "$zip" --pattern SHA256SUMS.txt --dir "$work"
(cd "$work" && awk -v file="$zip" '$2 == file || $2 == "*" file { print; found = 1 } END { exit !found }' SHA256SUMS.txt | sha256sum --check -)
unzip -q "$work/$zip" -d "$work/site"
cp -R "$work/site/resinsupport-web-${tag#v}/." "$OUT/"
for f in index.html sw.js build.json about.html; do
  test -s "$OUT/$f" || { echo "error: $zip has no $f" >&2; exit 1; }
done
echo "$tag -> $OUT"
