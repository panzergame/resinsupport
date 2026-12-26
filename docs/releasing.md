# Releasing ResinSupport

Releases are deliberate. Development lands on `master`; pushing the chosen commit to the `release`
branch builds every package and creates a **draft** GitHub Release; publishing that verified draft
is a separate step. Pushing to `master` or pushing a tag does not start a release. Adapted from
SolidCraft's `docs/releasing.md` (MIT OR Apache-2.0) at `cd1d2449b`.

## What is built

| Platform | Asset | Script | Runner |
|---|---|---|---|
| Linux x86_64 | `resinsupport-<version>-linux-x86_64.AppImage` (+ `.zsync`) | `packaging/linux/package.sh` | `ubuntu-22.04` (glibc 2.35) |
| Windows x64 | `resinsupport-<version>-windows-x64.exe` | `packaging/windows/package.ps1` | `windows-2025` |
| macOS universal | `resinsupport-<version>-macos-universal.dmg` | `packaging/macos/package.sh` | `macos-15` (one build per arch, joined with `lipo`) |
| Browser | `resinsupport-web-<version>.zip` | `packaging/web/package.sh` | `ubuntu-24.04` |

`.github/workflows/release.yml` runs them and also attaches each but the zip without the version
(`resinsupport-linux-x86_64.AppImage`, `resinsupport-windows-x64.exe`,
`resinsupport-macos-universal.dmg`), plus `SHA256SUMS.txt`. The README links to
`https://github.com/panzergame/resinsupport/releases/latest/download/<name>`, which follows the
release marked latest: keep these names stable. The AppImage's update information names the
versioned `.zsync`, so AppImageUpdate fetches only the changed blocks.

The zip is a static site that runs from any folder of a web server. Every run of
`.github/workflows/pages.yml` unpacks the one of the newest published release (pre-releases aside)
into <https://panzergame.github.io/resinsupport/app/> (`packaging/web/stable.sh`), and publishing a
release starts such a run (`.github/workflows/pages-release.yml`). Until a release has a zip, that
page leads to `app-edge/`, the version of `master`.

Nothing is signed. The release notes (`.github/release-notes.md`) tell macOS users to right-click >
Open the first time and Windows users that SmartScreen may warn. Signing needs an Apple Developer ID
(99 USD/year, then notarization in `packaging/macos/package.sh`, as SolidCraft's does) and a
Windows code-signing service (SignPath Foundation, free for open source, or Azure Artifact
Signing); neither is set up.

The app id `io.github.panzergame.resinsupport` (`packaging/env.sh`) names the desktop entry, the
icons, the macOS bundle and the window's Wayland app_id / X11 class. It never changes: launchers
pin entries by it. eframe's storage stays under the `ResinSupport` name
(`apps/resinsupport/src/main.rs`, `persistence_path`), so preferences survive.

On macOS the app does not register for `.stl` or `.rsup` in Finder: Finder hands documents over as
Apple events, which winit passes on only through a custom app delegate (Objective-C, needing
`unsafe`). Files open by dropping them on the window or from the command line.

The icon master is `assets/icons/app/resinsupport.svg`; `packaging/icons.sh` exports the PNGs, the
`.ico` and the `.icns` (inkscape, ImageMagick, png2icns), which are committed.

## Prepare the version

1. Choose one version for the batch from the user-visible changes: patch for compatible fixes,
   minor for new capabilities (and, while on `0.x`, for breaking ones, explained in the notes),
   `-rc.N` for a release candidate. Moving to `1.0` is the owner's decision.
2. Set `[workspace.package] version` in `Cargo.toml`, then `cargo update --workspace --offline`:
   only our own crates' `version =` lines change in `Cargo.lock`.
3. `cargo xtask ci`. Land the version commit on `master` (CI green, `.github/workflows/ci.yml`).
   Record its SHA.

## Build the draft

```sh
git fetch origin --tags
git switch release            # first time: git switch -c release origin/master
git merge --ff-only origin/master
git push origin release
```

Only fast-forwards; never force-push `release`. Watch the `Release` run for that SHA. When every
job passes it creates the draft `ResinSupport v<version>` with the assets, the checksums, the
install notes and generated changes. Another push with the same unpublished version replaces the
draft's assets. An existing tag or published release is refused: bump the version instead.

## Verify and publish

1. The run succeeded for the recorded SHA and the draft targets it.
2. Download the assets into an empty folder and `sha256sum --check SHA256SUMS.txt`; all three
   platforms are present, versioned and version-less, and so is the web zip.
3. Launch what you can: the AppImage here, the `.exe` in the Windows VM. Nobody can launch the
   `.dmg` without a Mac: the macOS job mounts it and checks the bundle, its architectures, its
   signature and `--version`; say so in the notes when it was not opened by hand.
4. Edit the notes: features, fixes, breaking changes, known limits; keep the install section.
5. Publish; this creates the tag:

   ```sh
   gh release edit v0.2.0 --draft=false --latest
   # a release candidate:
   gh release edit v0.2.0-rc.1 --draft=false --prerelease --latest=false
   ```

6. Check the release is public and `git ls-remote origin refs/tags/v<version>` gives the SHA.
7. Check that the `Pages` run it started passed, and that `app/about.html` on the site names the
   version. After the first release with a web zip, point `README.md`, `docs/book/src/introduction.md`
   and `docs/book/src/getting-started.md` at `app/`.

Never overwrite a published version, tag or asset.

## Dry runs

`gh workflow run release.yml --ref <branch> -f draft=false` builds and checks every package from
the branch and keeps them as the run's `release-assets` artifact, touching no release. GitHub
offers the dispatch only once `release.yml` is on the default branch (`master`).

## Building one package locally

- Linux: `packaging/linux/package.sh` (downloads appimagetool when it is not installed).
- Windows: `pwsh packaging/windows/package.ps1` on Windows with the MSVC toolchain.
- Browser: `packaging/web/package.sh` (needs Trunk; `rustup target add wasm32-unknown-unknown`).
- macOS: `packaging/macos/package.sh` (both targets: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`).

Each writes to `dist/release/`.
