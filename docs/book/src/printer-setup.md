# Printer setup

ResinSupport needs to know your printer's screen and build volume to slice at the right size,
and which file its firmware reads to export one it accepts. All of this lives on the **Printer**
tab of the **Print Settings** card, in **Slice** edition.

Printer settings are kept with your preferences, not in a project, so they're the same in every
project you open. Changing them is never an undo step.

![The Printer tab of the Print Settings card, on the bundled Elegoo Saturn 2](images/print-settings-printer.png)

## Bundled printers

The Printer tab's preset list opens on your own printers (**My printers**), then the bundled
printers grouped by maker: Anycubic, Creality, Elegoo, EPAX, FlashForge, Nova3D, Phrozen and
more. Type in the search box to filter the list, ignoring case; <kbd>Enter</kbd> picks the first
match.

The bundled printers come from the printer profiles that UVtools ships. Their values are
read-only: to change one, duplicate it first (the copy icon beside the list). The copy is yours
to edit, rename (double-click its name) and delete.

The preset's name is the printer's name: it's written into the print files you export.

## Describe your printer

If your printer isn't bundled, duplicate one close to it and set:

| Setting | What it is |
|---|---|
| **Screen width**, **Screen height** | The size of the LCD's lit area, in mm. This is the build plate you see in the view. |
| **Resolution X**, **Resolution Y** | The LCD's resolution, in pixels. The pixel size is shown below them. |
| **Build height** | How high the printer can build, in mm. |
| **Mirror X**, **Mirror Y** | Flip the layer images on that axis, for printers whose screen shows them flipped. |
| **File format** | The kind of file the printer reads, by its extension. |

Your printer's manual or its maker's slicer profile has these values. A wrong resolution or
screen size makes prints come out at the wrong scale.

## File formats

**File format** lists every format a resin printer reads, by extension (`.ctb`, `.goo`,
`.cxdlp`, `.pwmx`, …). ResinSupport can write these so far:

| Format | Printers |
|---|---|
| CTB, encrypted v5 | Recent printers such as the Saturn 2. The default for `.ctb`. |
| CTB, plain v2 to v5 | Older printers. With `.ctb`, pick the version under **CTB format**. |
| `.gktwo.ctb` (v4) | The UniFormation GKtwo. |
| `.photon` (CBDDLP v2) | The Anycubic Photon. |
| `.goo` (V3.0, or V5.1) | Elegoo printers; V5.1 is the Jupiter 2's. |

With any other format, **Export Print File** is dimmed and its tooltip says why. If you need
one, [ask for it](https://github.com/panzergame/resinsupport/issues).

A bundled printer writes the version its UVtools profile gives it (CTB v3, GOO V5.1, …). If you
change its format, that version is dropped and the format's default is used.

### Which CTB do I need?

Start with the bundled profile for your printer: it already carries the CTB kind and version
UVtools uses for it. If your printer refuses the file or doesn't list it, try the version your
maker's own slicer writes for it.

## Check the result

Before your first print with a new printer:

1. Import a small model, slice it, and look at the first layers in **Slice** edition: the model
   should sit where it does on the plate, the right way round.
2. Export the file, and open it in [UVtools](https://github.com/sn4k3/UVtools) to compare it
   with one from your usual slicer: resolution, layer height, exposure and orientation.
3. If you print it, [tell us](https://github.com/panzergame/resinsupport/issues) which printer
   and format you used, and whether it worked.
