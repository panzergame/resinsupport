# ResinSupport

ResinSupport prepares 3D models for resin (MSLA) printers. Import an STL, place it on the
build plate, give it supports and a raft, slice it, and write the file your printer reads.

It's free software (GPL-3.0-or-later), written in Rust, and runs on Linux, Windows and macOS.

## What it does today

- **Place**: import STL files, move, rotate and scale them with a gizmo or typed values, and
  arrange the plate automatically.
- **Support**: place tips by hand or in lines, branch several tips from one support, brace
  supports together, stand everything on a raft, and label prints on it.
- **Slice**: slice in the background, step through the layers in 3D and 2D, and give each
  model its own exposure for calibration prints.
- **Export**: CTB (plain v2 to v5 and encrypted v5), Elegoo's GOO, the Anycubic Photon's file,
  and the UniFormation GKtwo's CTB. The [printer list](printer-list.md) says which bundled
  printers that covers.
- **Undo anything**: every change to the scene can be undone.

Still missing: automatic supports, hollowing, OBJ and 3MF import, and island and overhang
checks. The [roadmap](https://github.com/panzergame/resinsupport/blob/master/ROADMAP.md)
tracks them.

> **Early days.** The exported files read back correctly in UVtools, but none of them has
> been printed yet. Please check the layers before you print, and
> [tell us how it went](https://github.com/panzergame/resinsupport/issues).

## Where to start

- New here? Read [Getting started](getting-started.md).
- Setting up a printer? See [Printer setup](printer-setup.md).
- Looking for a key? See [Keyboard shortcuts](keyboard-shortcuts.md).
- Found a bug or have an idea?
  [Open an issue](https://github.com/panzergame/resinsupport/issues/new).
