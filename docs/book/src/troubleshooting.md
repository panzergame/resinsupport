# Troubleshooting

If your problem isn't here, please
[open an issue](https://github.com/panzergame/resinsupport/issues/new). Say which system and
graphics card you use, and attach the `.rsup` project and the STL if you can share them.

## The app won't open

**macOS says it can't be opened.** The packages aren't signed yet. Try to open it once, then go to
**System Settings › Privacy & Security**, scroll to **Security** and click **Open Anyway**
([Apple's steps](https://support.apple.com/guide/mac-help/mh40616/mac)). The button stays for about an hour after you try to open the app.
If it isn't there, run this in Terminal:

```sh
xattr -dr com.apple.quarantine /Applications/ResinSupport.app
```

**Windows SmartScreen warns about an unknown publisher.** Click **More info**, then
**Run anyway**.

**Linux: the AppImage doesn't start.** Make it executable first: `chmod +x` it.

## The view is slow

ResinSupport draws with your graphics card. Without a working graphics driver, drawing may
fall back to the processor, which is much slower. Update your graphics driver. On Linux, check
that `vulkaninfo` lists your card rather than only `llvmpipe`.

## A file is refused

A file that can't be read as STL is refused with a message, and nothing else changes. Check
that it opens in another program. Only STL can be imported for now: OBJ and 3MF are planned.

## A support is in error

A support drawn in the warning colour is in error, and the status bar counts them:

![The status bar counting one support in error](images/status-supports-in-error.png)

It's kept, but left out of the slice. There are three reasons:

- **It can't reach the plate.** No path down keeps clear of your models within the preset's
  tilt limits. Move the tip, raise or turn the model, or lower **Tip clearance** on the Support
  Settings card.
- **It's detached.** After a [reload](working-with-cad.md), its tip found no surface. Move it
  onto the model or delete it.
- **Its edited path breaks a rule.** You moved its joints by hand, and now a tip leans past its
  limits, the pillar leans too far or climbs, or it comes too close to a model. Drag the joints
  again, or delete the support and place it again.

**Every tip I place is in error.** The model may be inside out: its faces point inward, so
undersides read as facing up. Repair it in your CAD or mesh tool and import it again.

## The print came out wrong

- **Mirrored or rotated**: check **Mirror X** and **Mirror Y** on the Printer tab, then look at
  the **Layer** view, which shows the layer as the printer's screen lights it.
- **Wrong size**: check the screen size and resolution on the Printer tab against your
  printer's specifications.
- **The printer doesn't list the file**: try another CTB version. See
  [Which CTB do I need?](printer-setup.md#which-ctb-do-i-need)

In every case, please [tell us](https://github.com/panzergame/resinsupport/issues) which printer
and format you used: no export has been printed yet, so your report helps everyone.
