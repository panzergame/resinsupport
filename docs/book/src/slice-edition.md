# Slice edition

Slice edition turns the plate into layers and lets you check them before you print. Switch to
it with the **Slice** tab or <kbd>Tab</kbd>.

![Slice edition: the 3D view from above, cut at a layer, with the Print Settings, Layer and Cross-section cards](images/slice-3d.png)

## Slicing

ResinSupport slices in the background as soon as you open Slice edition, and again a moment
after you change a model or a setting. The window stays usable meanwhile.

- **Slice Now** slices again straight away.
- **Cancel** stops the slice; nothing starts again until something changes.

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
projects, so you can switch printer or resin in one click. Settings are never undo steps.

### Lift and retract

Each lift has a slow phase then a fast one, and each retract a fast phase then a slow one, set
separately for bottom and regular layers. The card shows the print time each phase takes.

**Dynamic lift**, on the Regular Layers tab, shortens the slow lift after layers that leave
little on the film. Once sliced, the card shows the range of areas your print's lifts peel, so
you can set the small and large areas within it. It's off by default.

### Smoothing

Edge dithering lights grey pixels on nearly vertical walls so layer lines show less. Set the
lowest grey your resin cures as the dither floor.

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
