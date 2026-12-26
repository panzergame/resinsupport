---
name: resinsupport-packaging
description: "Use when preparing or shipping a ResinSupport release, or changing the packages (AppImage, Windows exe, macOS dmg), the app icon, the app id, release asset names or the GitHub workflows."
---

# Packaging and releases

Development pushes are not releases. Pushing to `master` or pushing a tag starts no release; the procedure is `docs/releasing.md`. Ported from SolidCraft's packaging at `cd1d2449b`, reduced to three packages.

## Releasing
- Pick one version for the batch from the actual changes; set `[workspace.package] version` in `Cargo.toml`, then `cargo update --workspace --offline`, then `cargo xtask ci`.
- Advance `release` with fast-forwards only (`git merge --ff-only`); never force-push. `.github/workflows/release.yml` builds the packages and creates a draft.
- A request to prepare a release is not a request to publish. Publish (`gh release edit`) only when told to, after checking the draft: the run's SHA, all three platforms, `sha256sum --check SHA256SUMS.txt`, a launch where possible.
- Never overwrite a published version, tag or asset; never push the version tag yourself. Packages are unsigned: never claim otherwise.

## Names that stay
- Assets are `resinsupport-<version>-<os>-<arch>.<ext>` and also attached without the version; README links and the AppImage's update information pick them by name.
- The app id `io.github.panzergame.resinsupport` is in `packaging/env.sh`, `apps/resinsupport/src/main.rs`, `assets/platforms/linux` and `assets/platforms/macos/Info.plist.in`; `.github/workflows/packaging-lint.yml` checks they agree. It never changes.
- eframe's storage stays keyed on `ResinSupport` (`persistence_path` in `apps/resinsupport/src/main.rs`), so preferences survive.

## Where things live
- `packaging/` holds the scripts (`packaging/linux`, `packaging/windows`, `packaging/macos`) and the shared `packaging/env.sh`; they write to `dist/release/`.
- The web app: `packaging/web/site.sh <folder>` builds it with the licences and `about.html` (the link to its exact source, which the GPL and AGPL need). `.github/workflows/pages.yml` publishes it with the user guide on every push to `master` that changes either: unlike a release, that is live at once. The latest release's zip (`packaging/web/package.sh`) goes to `app/` there (`packaging/web/stable.sh`).
- The app icon: master `assets/icons/app/resinsupport.svg`, exported by `packaging/icons.sh`; commit the exports with the master.
- Windows: the release `.exe` is a GUI-subsystem program (no console, so `--help` prints nothing in a terminal; attaching a console needs `unsafe`, which is banned). `apps/resinsupport/build.rs` embeds the icon and version resource; `packaging/windows/package.ps1` checks them and the PE header.
- Licence texts: `copy_docs` puts them in each package, `packaging/web/site.sh` in the site, and the program prints them (`--licences`): the Windows `.exe` is a lone file.
- A ported packaging file keeps its header and an `ATTRIBUTION.md` row (`.agents/skills/resinsupport-ground-rules/SKILL.md`).
