<h1 align="center">ResinSupport</h1>

<p align="center">
  <strong>Prepare 3D models for resin printers: place, support, slice, print.</strong><br>
  Free and open source, for Linux, Windows, macOS and the browser.
</p>

<p align="center">
  <a href="https://github.com/panzergame/resinsupport/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/panzergame/resinsupport?include_prereleases&sort=semver"></a>
  <a href="https://github.com/panzergame/resinsupport/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/panzergame/resinsupport/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="Licence: GPL-3.0-or-later" src="https://img.shields.io/badge/licence-GPL--3.0--or--later-blue"></a>
</p>

<p align="center">
  <a href="https://panzergame.github.io/resinsupport/"><strong>User guide</strong></a> ·
  <a href="https://panzergame.github.io/resinsupport/app-edge/"><strong>Try it in your browser</strong></a> ·
  <a href="#download"><strong>Download</strong></a> ·
  <a href="#feedback"><strong>Feedback</strong></a>
</p>

![A tilted tower held by supports of different heights, standing on one raft](docs/book/src/images/support-edition.png)

## What it does

- **Place**: import STL files, move, rotate and scale them with a gizmo or typed values, and
  arrange the plate automatically.
- **Support**: place tips by hand or in evenly spaced lines, branch several tips from one
  support, brace tall supports together, stand each model on a raft, and label prints on it.
- **Slice**: slice in the background, step through the layers in 3D and 2D, and give each model
  its own exposure for calibration prints.
- **Export**: CTB (plain v2 to v5, encrypted v5), Elegoo's GOO, the Anycubic Photon's file and
  the UniFormation GKtwo's CTB, with bundled profiles for many printers from Anycubic, Creality,
  Elegoo, Phrozen and more ([printer list](https://panzergame.github.io/resinsupport/printer-list.html)).
- **Undo anything**, and change any keyboard shortcut.

Not there yet: automatic supports, hollowing, OBJ and 3MF import, and island checks. See the
[roadmap](https://panzergame.github.io/resinsupport/roadmap.html).

> **Early days.** None of the exported files has been printed by the developers yet. Check
> the layers before printing ([UVtools](https://github.com/sn4k3/UVtools), a free tool to inspect
> printer files, opens them), and
> [tell us how it went](https://github.com/panzergame/resinsupport/issues/new?template=print_report.yml).

<table>
  <tr>
    <td><img alt="Typing a move of 30 mm with the Move tool open" src="docs/book/src/images/object-move-typed.png"></td>
    <td><img alt="The 3D view from above, cut at a layer to show its cross-section, with the Layer and Cross-section cards" src="docs/book/src/images/slice-3d.png"></td>
  </tr>
  <tr>
    <td align="center">Place models with a gizmo or typed values</td>
    <td align="center">Check every layer before printing</td>
  </tr>
  <tr>
    <td><img alt="The label card, and a two-line label standing out of the tower's raft" src="docs/book/src/images/label-card.png"></td>
    <td><img alt="The Braces card previewing struts between the selected supports" src="docs/book/src/images/support-braces.png"></td>
  </tr>
  <tr>
    <td align="center">Label prints on their raft</td>
    <td align="center">Brace tall supports together</td>
  </tr>
</table>

## Download

| System | Download |
|---|---|
| Linux x86_64 | [resinsupport-linux-x86_64.AppImage](https://github.com/panzergame/resinsupport/releases/latest/download/resinsupport-linux-x86_64.AppImage) |
| Windows x64 | [resinsupport-windows-x64.exe](https://github.com/panzergame/resinsupport/releases/latest/download/resinsupport-windows-x64.exe) |
| macOS (Apple silicon and Intel) | [resinsupport-macos-universal.dmg](https://github.com/panzergame/resinsupport/releases/latest/download/resinsupport-macos-universal.dmg) |

The packages aren't signed yet. On **macOS**, try to open it once, then click **Open Anyway** in
**System Settings › Privacy & Security**. On **Windows**, if SmartScreen warns, click **More info**, then
**Run anyway**. On **Linux**, `chmod +x` the AppImage, then run it.

Then follow [Getting started](https://panzergame.github.io/resinsupport/getting-started.html):
from download to a print file in six steps.

## Feedback

Every report helps, and print reports most of all:

- [**Report a bug**](https://github.com/panzergame/resinsupport/issues/new?template=bug_report.yml):
  what you did, what happened, and the files if you can share them.
- [**Share a print report**](https://github.com/panzergame/resinsupport/issues/new?template=print_report.yml):
  your printer, the file format, and how it printed, even if it just worked.
- [**Suggest an idea**](https://github.com/panzergame/resinsupport/issues/new?template=feature_request.yml):
  a feature, a printer format, a change.

See [Feedback and bug reports](https://panzergame.github.io/resinsupport/feedback.html) for what
makes a report easy to act on.

## Build from source

```sh
cargo run -p resinsupport -- part.stl   # Rust 1.95 or later
cargo xtask ci                           # what every change must pass
```

[Contributing](https://panzergame.github.io/resinsupport/contributing.html) explains how the code
is organised and the project's rules; [`docs/architecture.md`](docs/architecture.md) goes deeper.

## Licence

ResinSupport is free software under the [GNU General Public License v3.0 or later](LICENSE). It
builds on [SolidCraft](https://github.com/bherbruck/solidcraft), [UVtools](https://github.com/sn4k3/UVtools)
and [mslicer](https://github.com/connorslade/mslicer), among others: see
[`ATTRIBUTION.md`](ATTRIBUTION.md).
