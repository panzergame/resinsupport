# Support edition

Support edition is where you hold your models up. Switch to it with the **Support** tab or
<kbd>Tab</kbd>.

ResinSupport doesn't place supports automatically yet: you choose each point a support
touches, and it routes the rest down to the plate.

![Support edition: supports under a tilted model, the Support Settings card on the left](images/support-edition.png)

## Place tips

Click the model where it needs holding. Each click places a tip, and a body is routed from it
down to the plate, keeping clear of every model. A preview follows the pointer.

To reach the undersides, orbit the view so you look slightly up at them. Seen from below, the
bodies fade and clicks go through them to the surface.

- Click a tip to select it; <kbd>Shift</kbd>+click adds or removes.
- Drag a box on empty space to select several.
- <kbd>Delete</kbd> removes the selection.
- Hold <kbd>X</kbd> to hide the supports around the pointer and see what's behind them.

A support drawn in the warning colour has no valid path to the plate: it's kept, so you can
move the tip or the model, but it isn't sliced. The status bar counts the supports in error.
See [Troubleshooting](troubleshooting.md#a-support-is-in-error).

## Strength: Light, Medium, Heavy

The **Support Settings** card has a preset for each strength. Each support follows the preset
picked when you placed it.

![The Support Settings card on its Tip tab](images/support-settings.png)

- The **Tip**, **Body** and **Base** tabs set the sizes, drawn on a figure with numbers that match
  the fields. **Placement** sets how far a tip may lean.
- Editing a preset resizes every support following it.
- **Assign** makes the selected supports follow the picked preset.
- **Restore Defaults** puts the preset back.

Settings are kept with your preferences, not in the undo history.

## Lines of tips

<kbd>L</kbd> lays evenly spaced tips between two points, along an edge. Select two tips first,
or one, or none (the newest is used), then click the surface for the other end. Lines chain on
from each other. <kbd>Shift</kbd> + wheel, or the card, sets the spacing. <kbd>Enter</kbd> adds
them as one step.

## Branches

To give several tips one body, double-press a tip, then click each spot you want branched from
it. <kbd>Esc</kbd> stops. Fewer bodies use less resin and leave fewer marks.

## Move a tip or a path

- To move a tip: select its support, press its contact handle, then press the new spot.
- To reroute a support by hand: select its joints or segments and drag them with the arrows.
  An edited support keeps its shape; only its tip follows the model.
- <kbd>Delete</kbd> on a selected joint or segment removes the whole support, branches included.

## Braces

Tall supports sway while the print peels off the film. <kbd>Z</kbd> braces the selected
supports together:

![The Braces card previewing struts between the tall supports](images/support-braces.png)

- **Pattern**: zig-zag or crossed struts.
- **Pairing**: **Chain**, **Nearest neighbours**, or **Every pair in reach**.
- **Reach**, **Angle**, **Diameter**, **Head gap** and **Foot gap** shape the struts.

The card previews the braces; <kbd>Enter</kbd> adds them. Struts that would come near a model
are left out. Editing a braced support removes its braces.

## Raft

Every model stands on its own raft, under its supports' bases. Set it on the **Raft** tab of
Support Settings: thickness, margin, how wide a gap to fill (**Merge gaps**), the edge's shape and
an optional rim. One raft setting serves every preset.
