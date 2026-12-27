# Getting started

This page takes you from download to a print file: install ResinSupport, pick your printer,
import a model, support it, slice it and export it. Each step links to the page with the
details.

## In your browser

[Open ResinSupport in your browser](https://panzergame.github.io/resinsupport/app-edge/): there's
nothing to install, and your models stay on your computer. It's the newest development version,
and it differs from the desktop app:

- Saving a project and exporting a print file are downloads.
- An STL can be up to 268 MB.
- Slicing uses one processor core, so a big plate takes longer.
- Once you've opened it, it also works without a connection, and your browser may offer to install
  it as an app. A new version is downloaded when you next open the page online.
- A copy of your unsaved work stays in the browser until you save, and is offered when you open the
  page again. Clearing the browser's data deletes it, so save what matters.

## Install

Download the file for your system from the
[latest release](https://github.com/panzergame/resinsupport/releases/latest).

| System | File | How to run it |
|---|---|---|
| Linux x86_64 | `resinsupport-<version>-linux-x86_64.AppImage` | `chmod +x` it, then run it. |
| Windows x64 | `resinsupport-<version>-windows-x64.exe` | Run it. There's no installer. |
| macOS (Apple silicon and Intel) | `resinsupport-<version>-macos-universal.dmg` | Open it and drag ResinSupport to Applications. |

The packages aren't signed yet, so your system warns you the first time:

- **macOS** refuses the first launch. Close the warning, open **System Settings › Privacy &
  Security**, scroll to **Security** and click **Open Anyway** ([Apple's steps](https://support.apple.com/guide/mac-help/mh40616/mac)). The
  button stays for about an hour after you try to open the app.
- **Windows** SmartScreen may say the publisher is unknown. Click **More info**, then
  **Run anyway**.

Each release also has a `SHA256SUMS.txt` to check your download against:

```sh
sha256sum --check --ignore-missing SHA256SUMS.txt
```

## The window

![The Object tab, with a tilted model above the build plate](images/object-edition.png)

ResinSupport has three **tabs** at the top of the ribbon, one for each stage of preparing a
print. Click one, or press <kbd>Tab</kbd> for the next:

- **Object**: import, place and arrange models.
- **Support**: place supports, braces and the raft.
- **Slice**: set the print settings, slice, check the layers and export.

Each tab has its own ribbon buttons, and a click in the view does what that stage needs.
<kbd>Esc</kbd> puts the current tool away. Every change to the scene can be undone with
<kbd>Ctrl+Z</kbd> and redone with <kbd>Ctrl+Y</kbd>.

To move around the view: drag with the middle button to pan, <kbd>Shift</kbd> + middle drag or
right drag to orbit, and turn the wheel to zoom toward the pointer. <kbd>F</kbd> fits everything
in view. If you're used to Blender, SolidWorks or another tool, pick its mouse mapping in
**Preferences › Navigation**.

## 1. Pick your printer

Go to the **Slice** tab. The **Print Settings** card opens; its **Printer** tab
lists the bundled printers grouped by maker ([printer list](printer-list.md)). Type in the search box to find yours, then pick
it. The default is the Elegoo Saturn 2.

The printer sets the size of the build plate you see, the resolution of the layers, and the
kind of file ResinSupport writes. If your printer isn't listed, or you need to change a value,
see [Printer setup](printer-setup.md).

## 2. Import a model

Back on the **Object** tab, click **Import STL** on the ribbon or press <kbd>Ctrl+I</kbd>. You
can also drop STL files on the window, or name them on the command line:

```sh
resinsupport part.stl other.stl
```

Binary and ASCII STL files are read. The new model is lifted 5 mm above the plate, to leave
room for supports, and moved to a free spot on it. Both can be turned off in
**Preferences › General**.

A file that can't be read is refused with a message; ResinSupport never crashes on a bad file.

## 3. Place it

Click a model to select it (<kbd>Shift</kbd> adds to the selection; <kbd>Ctrl+A</kbd> selects
all). Then:

- <kbd>T</kbd> moves, <kbd>R</kbd> rotates and <kbd>S</kbd> scales, with a gizmo in the view
  and the values on a card.
- With a tool open, type an axis and an amount, such as `X 30`. <kbd>Enter</kbd> applies it.
- **Object Settings** sets how high models are lifted off the plate.

Every model is listed on the **Models** card, where you can rename it (<kbd>F2</kbd>), hide it
(<kbd>H</kbd>), duplicate it (<kbd>Ctrl+D</kbd>) or delete it. **Duplicate** on the ribbon adds
[several copies at once](object-edition.md#several-copies-at-once), and **Label** puts
[a text on the raft](object-edition.md#label-prints).

## 4. Support it

![Supports under a tilted model, standing on one raft](images/support-edition.png)

Go to the **Support** tab. Pick a strength in **Support Settings**: **Light**, **Medium** or
**Heavy**. Each preset sets the size of the tip, the pillar and the pillar base.

Then click the model wherever it needs holding up. Each click places a tip, and ResinSupport
routes a pillar from it down to the plate, clear of your models. A support drawn in the warning
colour couldn't find a path: move the tip or the model. The status bar counts how many
supports are in error.

A few things that save time:

- <kbd>L</kbd> lays a line of evenly spaced tips between two points, along an edge.
- Double-press a tip, then click other spots to branch several tips from one support.
- <kbd>Z</kbd> braces the selected supports together, so tall ones don't sway.
- Hold <kbd>X</kbd> to hide the supports around the pointer and see what's behind them.

By default, each model's supports stand on a raft of their own. Change it, or turn it off with
**Add a raft**, on the **Raft** tab of Support Settings.

## 5. Slice and check

Go to the **Slice** tab. ResinSupport slices the plate in the background as soon as you get
there, and again a moment after you change a model or a setting. Set the layer height and
exposures on the **Print Settings** card. **Cancel**, at the right of
the status bar, stops it.

When it's done, step through the layers with <kbd>Up</kbd> and <kbd>Down</kbd> (add
<kbd>Shift</kbd> for ten at a time), or <kbd>Home</kbd> and <kbd>End</kbd>. The **Layer** card
shows the current layer's exposure and lit area. The **Cross-section** card charts the lit
area of every layer: click it to jump to a layer.

![The 3D view from above, cut at layer 371, with the Layer and Cross-section cards](images/slice-3d.png)

## 6. Export

Click **Export Print File** on the ribbon or press <kbd>Ctrl+E</kbd>. ResinSupport slices
first if needed, then asks where to save the file, in the format your printer reads. The
summary that follows gives the print time, the layer count and the resin used.

Copy the file to your printer's USB stick and print.

> **Check before you print.** None of the exported files has been printed yet. You can inspect
> yours first with [UVtools](https://github.com/sn4k3/UVtools), a free tool that opens printer
> files and shows their layers and settings. If you print one, please
> [tell us how it went](https://github.com/panzergame/resinsupport/issues), good or bad.

## Save your work

<kbd>Ctrl+S</kbd> saves a `.rsup` project with your models, their placement, supports, braces,
labels and per-model settings. <kbd>Ctrl+O</kbd> opens it again exactly as it was. The previous
file is kept next to it as a `.bak`. After a crash, the next start offers your
[unsaved work](projects.md#get-unsaved-work-back).

## Next steps

- [Printer setup](printer-setup.md): your own printer, file formats and mirroring.
- [Object tab](object-edition.md), [Support tab](support-edition.md) and
  [Slice tab](slice-edition.md): each stage in detail.
- [Glossary](glossary.md): the words of resin printing.
- [Keyboard shortcuts](keyboard-shortcuts.md): every key, and how to change them.
