# Printer setup

ResinSupport needs to know your printer's screen and build volume to slice at the right size,
and which file its firmware reads to export one it accepts. All of this lives on the **Printer**
tab of the **Print Settings** card, on the **Slice** tab.

Printer settings are kept with your preferences, not in a project, so they're the same in every
project you open. **Undo** doesn't affect them.

![The Printer tab of the Print Settings card, on the bundled Elegoo Saturn 2](images/print-settings-printer.png)

## Bundled printers

The Printer tab's preset list opens on your own printers (**My printers**), then the bundled
printers grouped by maker: Anycubic, Creality, Elegoo, EPAX, FlashForge, Nova3D, Phrozen and
more. Type in the search box to filter the list, ignoring case; <kbd>Enter</kbd> picks the first
match.

The bundled printers come from the profiles of
[UVtools](https://github.com/sn4k3/UVtools), a free tool to inspect printer files. Their values are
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

If your printer is bundled, pick it and leave the format alone: it's already set.

Otherwise, **File format** lists every format a resin printer reads, by extension (`.ctb`, `.goo`,
`.cxdlp`, `.pwmx`, …). ResinSupport can write these so far:

| Format | Printers |
|---|---|
| CTB, encrypted v5 | Recent printers such as the Saturn 2. The default for `.ctb`. |
| CTB, plain (not encrypted) v2 to v5 | Older printers. With `.ctb`, pick the version under **CTB format**. |
| `.gktwo.ctb` (v4) | The UniFormation GKtwo. |
| `.photon` | The Anycubic Photon. |
| `.goo` (V3.0, or V5.1) | Elegoo printers; V5.1 is the Jupiter 2's. |

With any other format, **Export Print File** is dimmed and its tooltip says why. If you need
one, [ask for it](https://github.com/panzergame/resinsupport/issues).

If you change the format of a copied printer, check the version too: it goes back to that format's
default.

### Which CTB do I need?

Start with the bundled profile for your printer: it already has the right kind and
version of CTB. If your printer refuses the file or doesn't list it, try the version your
maker's own slicer writes for it.

## Check the result

Before your first print with a new printer:

1. Import a small model, slice it, and look at the first layers on the **Slice** tab: the model
   should sit where it does on the plate, the right way round.
2. Export the file, and open it in [UVtools](https://github.com/sn4k3/UVtools) to compare it
   with one from your usual slicer: resolution, layer height, exposure and orientation.
3. If you print it, [tell us](https://github.com/panzergame/resinsupport/issues) which printer
   and format you used, and whether it worked.
