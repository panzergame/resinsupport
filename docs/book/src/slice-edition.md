# Slice tab

The **Slice** tab turns the plate into layers and lets you check them before you print. Click it, or
press <kbd>Tab</kbd> to go from one tab to the next.

![The Slice tab: the 3D view from above, cut at a layer, with the Print Settings, Layer and Cross-section cards](images/slice-3d.png)

## Slicing

ResinSupport slices in the background as soon as you open the Slice tab, and again a moment
after you change a model or a setting. The window stays usable meanwhile.

While it slices, the status bar shows the progress, with **Cancel** at its right end. After a
cancel, nothing starts again until you change something or export.

When it's done, the status bar gives the layer count, the height, the resin used and the print
time. Supports in error are left out of the slice, and the status bar says how many.

## Print settings

The **Print Settings** card has five tabs:

| Tab | What's on it |
|---|---|
| **Printer** | The printer's screen, build height, mirroring and file format. See [Printer setup](printer-setup.md). |
| **Bottom Layers** | Layer height, exposure, count, and lift and retract for the first layers. |
| **Regular Layers** | The same for the rest of the print, plus dynamic lift. |
| **Slicing** | Anti-aliasing (XY and Z) and edge dithering. |
| **Resin** | Bottle cost, bottle volume and resin density, for the cost and weight estimates. |

Each tab starts with its **Preset** row. Printer, slicing and resin presets are kept across
projects, so you can switch printer or resin in one click. **Undo** doesn't affect these settings.

### Lift and retract

After each layer, the printer lifts the plate to peel the layer off the film at the bottom of the
tank, then retracts: it lowers the plate again for the next one.

Each lift has a slow phase then a fast one, and each retract a fast phase then a slow one, set
separately for bottom and regular layers. The card shows the print time each phase takes.

**Dynamic lift**, on the Regular Layers tab, saves time on small layers. A large layer sticks
harder to the film, so it needs a longer, slower lift; a small one comes off with a shorter,
faster lift. It's off by default. To use it:

1. Turn on **Dynamic lift** and slice.
2. Read the smallest and largest layer areas of your print, which the card now shows.
3. Set the small and large **Peeled area** within that range, and the lift for each.

Layers at or below the small area get the small-area lift, layers at or above the large area get
the regular one, and those in between get a mix. Bottom layers aren't affected. It needs a file
format that stores a lift for each layer: plain CTB v2 and `.photon` files don't.

### Smoothing

A layer is an image made of square pixels, so slopes and curves come out as small steps.
The **Slicing** tab of the card has two ways to soften them, both off by default.

- **Anti-aliasing** gives the pixels on an edge a grey that matches how much of them the model
  covers. A grey pixel gets less light, so it cures less, which softens the step. **XY** smooths
  the outline within a layer, **Z** the steps from one layer to the next. More samples follow the
  model more closely.
- **Dithering** needs anti-aliasing, and helps on nearly vertical walls. Resin doesn't cure below
  a certain grey, so the darkest greys would be lost. Dithering lights those pixels a little
  brighter, but only on some of the layers.
- **Dither floor** is the darkest grey your resin still cures reliably. It depends on the resin
  and the exposure, so find it with a test print. Keep the default if you don't know it.

### Per-model settings

To calibrate a resin, give each model its own exposure (or any Slicing tab setting): select the
model, then click the model icon on a row. The model's value shows beside the preset's, and an
arrow puts it back.

## Check the layers

The slider on the right of the view, and the keys, step through the layers:

| Key | Does |
|---|---|
| <kbd>Up</kbd>, <kbd>Page Up</kbd> | Next layer |
| <kbd>Down</kbd>, <kbd>Page Down</kbd> | Previous layer |
| <kbd>Shift</kbd> + any of those | Ten layers at a time |
| <kbd>Home</kbd>, <kbd>End</kbd> | First, last layer |

Hold a key to run through the layers.

**3D** shows the plate cut at the current layer. **Layer** shows the layer as the printer's
screen will light it, mirrored if your printer is set to mirror.

![The Layer and Cross-section cards](images/slice-cards.png)

- The **Layer** card shows the layer's number and height, exposure, lit area and how many
  separate regions it has.
- The **Cross-section** card charts every layer's lit area, with the bottom layers and the peak.
  Click or drag on the chart to jump to a layer.

Both cards fold into their headers and move by them.

![The Layer view of layer 371, zoomed in, as the printer's screen will show it](images/slice-layer-2d.png)
