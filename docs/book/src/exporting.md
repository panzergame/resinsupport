# Exporting a print file

When the layers look right, write the file your printer reads:

1. On the **Slice** tab, click **Export Print File** on the ribbon, or press <kbd>Ctrl+E</kbd> in
   any tab.
2. ResinSupport slices first if needed, then asks where to save. The dialog names your printer's
   format and adds its extension.
3. A summary follows: layers, height, print time, resin used and cost, and the file's size.

Copy the file to the USB stick your printer reads and print it.

The file also carries preview images of the plate, drawn in the sizes the format holds, which
the printer shows in its file list.

## Formats

The format comes from the printer set on the **Printer** tab: CTB (plain v2 to v5, or encrypted
v5), the GKtwo's CTB, the Anycubic Photon's file and Elegoo's GOO. With any other format,
**Export Print File** is dimmed and its tooltip says why. See
[Printer setup](printer-setup.md#file-formats).

> **Check before you print.** None of these files has been printed yet. To inspect yours first, open it
> in [UVtools](https://github.com/sn4k3/UVtools), a free tool that shows a printer file's layers
> and settings. If you print one,
> [tell us how it went](https://github.com/panzergame/resinsupport/issues).
