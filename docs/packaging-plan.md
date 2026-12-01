# Packaging and release plan

Status (2026-12-01): implemented. The procedure is `docs/releasing.md`. Verified locally: the
AppImage builds, starts under Xvfb and installs its desktop entry and icons; `cargo check` passes
for `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`. Not yet run: the workflows on GitHub
(the Windows `.exe` and the macOS `.dmg` are first built there), and a launch of the `.exe` and the
`.dmg`; `actionlint` on the workflows. Deviations: the app icon master is an SVG beside its
exports (`assets/icons/app/resinsupport.svg`, `packaging/icons.sh`), not a component of the design
file; the macOS bundle declares no document types (Finder's open-file events need an Objective-C
app delegate, so `unsafe`).

Ports SolidCraft's release pipeline (`packaging/`, `.github/workflows/release.yml`,
`docs/releasing.md` at the SolidCraft checkout), cut down to three deliverables:

| Platform | Asset | Built on |
|---|---|---|
| Linux x86_64 | `resinsupport-<version>-linux-x86_64.AppImage` | `ubuntu-22.04` (glibc 2.35, so it runs on newer distros) |
| Windows x64 | `resinsupport-<version>-windows-x64.exe` (the app alone, static CRT, no installer) | `windows-2025` |
| macOS (Apple Silicon + Intel) | `resinsupport-<version>-macos-universal.dmg` | `macos-15` |

Each asset is also uploaded without the version (`resinsupport-linux-x86_64.AppImage`, …) so
`https://github.com/panzergame/resinsupport/releases/latest/download/<name>` links stay valid, and
every release carries `SHA256SUMS.txt`.

## External services

None beyond GitHub. The repository is public, so GitHub-hosted runners (Linux, Windows, macOS) and
release storage cost nothing; the workflow needs only the built-in `GITHUB_TOKEN` with
`contents: write` in its release job. `appimagetool` is downloaded from its GitHub releases and
`dmgbuild` from PyPI during the build.

Optional, and not part of this plan (packages ship unsigned, and the release notes say so):

| Without it | Service | Cost |
|---|---|---|
| macOS Gatekeeper blocks the first launch (right-click > Open, or `xattr -d com.apple.quarantine`) | Apple Developer Program (Developer ID certificate + notarization; secrets `APPLE_CERTIFICATE_P12`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_API_KEY_P8`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER`) | 99 USD/year |
| Windows SmartScreen warns "unknown publisher" | SignPath Foundation (free for open source, on application) or Azure Artifact Signing | free / paid |

SolidCraft's other services (Snap Store, WinGet, Homebrew tap, Flatpak on Pages, Blacksmith
runners, minisign update signing) are out of scope.

## Release flow (to document in `docs/releasing.md`)

1. Pick the version; set `[workspace.package] version` in `Cargo.toml`, run
   `cargo update --workspace --offline` (only our crates' `version =` lines change in `Cargo.lock`),
   `cargo xtask ci`, land on `master`.
2. `git switch release && git merge --ff-only origin/master && git push origin release`. Only this
   push (or a manual dispatch) runs `release.yml`; pushes to `master` and tags do not.
3. The workflow builds the three assets, writes `SHA256SUMS.txt` and creates a **draft** release
   `v<version>` targeting the pushed SHA. A second push with the same unpublished version replaces
   the draft's assets.
4. Verify: download the draft, `sha256sum --check SHA256SUMS.txt`, launch each asset that can be
   launched (`--version` at least).
5. `gh release edit v<version> --draft=false --latest`. Publishing creates the tag. A published
   version, tag or asset is never overwritten; fix with a new version.

`gh workflow run release.yml --ref <branch> -f draft=false` is a dry run: it builds and keeps the
assets as a workflow artifact without touching releases.

## Work

### 0. The app builds and starts on each OS
- Windows: `cargo xwin build --release --target x86_64-pc-windows-msvc -p resinsupport`, then run it
  in the Windows VM (`just start-windows`, `just docker-shell-windows ...`, or a plain VM session
  since the container has no GPU). Check `crates/io/src/safe_write.rs:34`'s non-unix path.
- macOS: no local machine, so the first CI run is the test; keep the job runnable on any branch
  (`workflow_dispatch`).
- wgpu is declared with `default-features = false` (`Cargo.toml:36`); confirm the backends that
  eframe's `wgpu` feature pulls in include Vulkan/GL (Linux), DX12 (Windows) and Metal (macOS),
  and add the missing ones to `apps/resinsupport` only (L5 and apps may name wgpu).
- `apps/resinsupport/src/main.rs`: add
  `#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]`
  so the release `.exe` opens no console, as SolidCraft's `apps/solidcraft/src/main.rs:17`. Like
  SolidCraft, the app does not attach to the parent console (that needs `AttachConsole` through
  FFI, and `unsafe` is banned): on Windows, `--help` and `--version` print nothing in a terminal.
  Terminal output on Windows waits for a separate console binary, if one is ever wanted (SolidCraft
  ships `solidcraft-cli.exe` for that).
- `packaging/windows/package.ps1` checks the `.exe`'s PE header: machine `0x8664` (x64) and
  subsystem 2 (GUI), as SolidCraft's script does for its app.

### 1. Platform assets
- App icon: artwork in the design file (`design/resinsupport.figcraft`), exported as
  `assets/icons/app/linux/hicolor/<size>x<size>/apps/<APP_ID>.png` (16 to 512),
  `assets/icons/app/windows/resinsupport.ico` and `assets/icons/app/macos/resinsupport.icns`, with a
  `cargo xtask` export step if the design file drives it. Row in `ATTRIBUTION.md` if any artwork
  is taken in.
- `APP_ID`: `io.github.panzergame.resinsupport` (decided; reverse-DNS; also the window's Wayland app_id /
  X11 class via `ViewportBuilder::with_app_id` in `apps/resinsupport/src/main.rs:91`).
- `assets/platforms/linux/<APP_ID>.desktop` (with `MimeType=model/stl;`) and
  `<APP_ID>.metainfo.xml.in` (`@VERSION@`, `@DATE@`), from SolidCraft's.
- `assets/platforms/macos/Info.plist.in` (bundle id, version, icon, `.stl`/`.rsup` document types)
  and `assets/platforms/macos/dmg/` (`settings.py`, `layout.json`; a background image is optional).
- Windows: embed the icon and version info in the `.exe` with `embed-resource` from an
  `apps/resinsupport/build.rs` + `.rc` file, as SolidCraft's app does (a build dependency, under
  the ground-rules licence check).

### 2. Scripts in `packaging/`
Every file ported from SolidCraft keeps its header ("Adapted from SolidCraft's packaging, itself
adapted from PhotoCraft's (Apache-2.0)") and gets an `ATTRIBUTION.md` row naming both upstreams
and the SolidCraft commit.

- `packaging/env.sh`: `ROOT`, `VERSION` (from `[workspace.package]`, override
  `RESINSUPPORT_VERSION`), `DIST` (default `dist/release`), `CARGO_TARGET_DIR`, `APP_ID`,
  `copy_docs` (`README.md`, `LICENSE`, `ATTRIBUTION.md`, `licenses/`).
- `packaging/linux/package.sh` + `packaging/linux/AppRun`: SolidCraft's script reduced to the
  AppImage (no CLI, deb, rpm or tar; no nfpm). `cargo build --release --locked -p resinsupport`,
  stage the FHS tree, validate the desktop and metainfo files when the tools exist,
  `appimagetool --no-appstream -u "gh-releases-zsync|panzergame|resinsupport|latest|resinsupport-*-linux-x86_64.AppImage.zsync"`
  with `APPIMAGE_EXTRACT_AND_RUN=1` (no FUSE on runners), plus the `.zsync` when `zsyncmake`
  exists.
- `packaging/windows/package.ps1`: SolidCraft's reduced to one phase: build with
  `+crt-static` for `x86_64-pc-windows-msvc`, check the imports (no VC++ runtime DLLs), copy to
  `$DIST/resinsupport-<version>-windows-x64.exe`. No WiX, MSI, SignPath or policy templates.
- `packaging/macos/package.sh`: build `aarch64-apple-darwin` and `x86_64-apple-darwin`, `lipo`
  them into one binary, assemble `ResinSupport.app` (`Info.plist` from the template, `.icns`),
  ad-hoc sign (`codesign --sign - --deep`), make the `.dmg` with `dmgbuild` (hash-pinned
  `packaging/macos/dmg-requirements.txt`, throwaway venv under `target/`), mount it and check the
  bundle. The Developer ID/notarization branch of SolidCraft's script is left out until signing
  is wanted.

### 3. Workflows in `.github/workflows/`
- `release.yml` (from SolidCraft's, GitHub-hosted runners, actions pinned by SHA):
  triggers `push: branches: [release]` and `workflow_dispatch` (input `draft`, default true);
  jobs `version` → `linux`, `windows`, `macos` (parallel, each uploads `release-<platform>`) →
  `release` (download, add the unversioned copies, `sha256sum`, then `gh release create --draft`
  or update the existing draft; refuses to touch a published tag; a dry run uploads
  `release-assets` instead). `concurrency` per ref so two pushes don't race on the draft.
- `ci.yml` (separate, optional but cheap): `cargo xtask ci` on pull requests and `master`, so a
  release never starts from a red commit.
- `packaging-lint.yml`: `shellcheck packaging/**/*.sh`, `actionlint`, PSScriptAnalyzer on
  `package.ps1`.

Not ported: nightlies (`packaging/nightly.sh` and the cron), `test-build.yml`; add them when the
release workflow has run a few times.

### 4. Docs and checks
- `docs/releasing.md`: the release flow above, the asset names that must stay stable, how to dry
  run, and that packages are unsigned.
- `README.md`: a Download section with the `releases/latest/download/` links.
- `AGENTS.md`: one router row ("A release, a package, the release workflow") pointing to a new
  `.agents/skills/resinsupport-packaging/SKILL.md`, kept short like SolidCraft's
  `solidcraft-packaging`; `cargo xtask skills` must pass.
- `.gitignore`: `dist/`.

### 5. Proving it
- Locally: `packaging/linux/package.sh`, then run the AppImage on this machine;
  `packaging/windows/package.ps1` in the Windows VM.
- CI: `gh workflow run release.yml --ref <branch> -f draft=false`, download `release-assets`,
  launch the AppImage, the `.exe` in the VM, and check the macOS job's mount-and-verify step
  (no Mac to launch it on: report that).
- Then the first real `0.1.0` draft through the `release` branch.

## Decisions
- `APP_ID`: `io.github.panzergame.resinsupport`, fixed once released, since it names the desktop
  entry and the stored window class.
- macOS: one universal `.dmg` (Apple Silicon and Intel).
- Windows: GUI subsystem in release builds, no console attach (SolidCraft's choice).
