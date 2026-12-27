# Support tab

The **Support** tab is where you hold your models up. Click it, or press <kbd>Tab</kbd> to go from
one tab to the next.

ResinSupport doesn't place supports automatically yet: you choose each point a support
touches, and it routes the rest down to the plate.

![The Support tab: supports under a tilted model, the Support Settings card on the left](images/support-edition.png)

## The parts of a support

```text
  ═══════ model ═══════
          \ /             tip: thin, touches the model and breaks off
           O              joint: a ball where tip and pillar meet
           ║
           ║              pillar: one or more straight segments
           O              joint: also where the pillar bends
            \\
             \\
             /  \         pillar base: a cone that widens the foot
  ══════════════════      raft: a plate shared by the model's supports
```

A **support** is everything that holds one or more points of the model: its tips, joints, pillar
segments and pillar base.

| Part | What it is | PrusaSlicer calls it |
|---|---|---|
| **Tip** | The thin cone that touches the model. Its end sinks slightly into the surface (**Penetration**). With **Contact shape** set to **Sphere**, it also has a small ball at the contact. | Pinhead |
| **Joint** | The ball that links a tip to the pillar, or two pillar segments at a bend. | Junction |
| **Pillar** | The column that carries the load down, in one or more **segments**. | Pillar |
| **Pillar base** | The cone at the foot of the pillar. | Pillar base |
| **Raft** | The plate under all of a model's supports. It isn't part of any one support. | Pad |

Several tips can share one pillar: see [Branches](#branches).

## Place tips

Click the model where it needs holding. Each click places a tip, and a pillar is routed from it
down to the plate, keeping clear of every model. A preview follows the pointer.

To reach the undersides, orbit the view so you look slightly up at them. Seen from below, the
pillars fade and clicks go through them to the surface.

- Click a tip to select it; <kbd>Shift</kbd>+click adds or removes. To place a tip very close to
  another, zoom in: a click just beside the drawn tip lands on the model.
- Drag a box on empty space to select several.
- <kbd>Delete</kbd> removes the selection. **Clear Supports** on the ribbon removes every support
  and brace, and keeps the models. Both can be undone.
- Hold <kbd>X</kbd> to hide the supports around the pointer and see what's behind them.
- Hold <kbd>Shift</kbd>+<kbd>X</kbd> to select supports only: clicks add or remove supports and
  braces, a click on the model places no tip, and you can drag a box from anywhere but a support.

A support drawn in the warning colour has no valid path to the plate: it's kept, so you can
move the tip or the model, but it isn't sliced. The status bar counts the supports in error.
See [Troubleshooting](troubleshooting.md#a-support-is-in-error).

## Strength: Light, Medium, Heavy

The **Support Settings** card has a preset for each strength. Each support follows the preset
picked when you placed it.

![The Support Settings card on its Tip tab](images/support-settings.png)

- The **Tip**, **Pillar** and **Pillar base** tabs set the sizes, drawn on a figure with numbers that match
  the fields. **Placement** sets how far a tip may lean.
- Editing a preset resizes every support following it.
- **Assign** makes the selected supports follow the picked preset.
- **Restore Defaults** puts the preset back.

These settings are kept with your preferences: **Undo** doesn't affect them.

## Lines of tips

**Tip Line** on the ribbon, or <kbd>L</kbd>, lays evenly spaced tips between two points, along an edge. Select two tips first,
or one, or none (the newest is used), then click the surface for the other end. Lines chain on
from each other. <kbd>Shift</kbd> + wheel, or the card, sets the spacing. <kbd>Enter</kbd> adds
them as one step.

## Branches

To give several tips one pillar, double-press a tip, then click each spot you want branched from
it. <kbd>Esc</kbd> stops. Fewer pillars use less resin and leave fewer marks.

## Move a tip or a path

- To move a tip: select its support, press the handle where the tip
  touches the model, then press the new spot.
- To reroute a support by hand: select its joints or segments and drag them with the arrows.
  An edited support keeps its shape; only its tip follows the model.
- <kbd>Delete</kbd> on a selected joint or segment removes the whole support, branches included.

## Braces

Tall supports sway while the print peels off the film. **Brace** on
the ribbon, or <kbd>Z</kbd>, joins the selected supports together:

![The Braces card previewing struts between the selected supports](images/support-braces.png)

- **Pattern**: zig-zag or crossed struts.
- **Pairing**: **Chain**, **Nearest neighbours**, or **Every pair in reach**.
- **Reach**, **Angle**, **Diameter**, **Head gap** and **Foot gap** shape the struts. The
  gaps are the space left free below the tips' joints and above the pillar bases.

While the card is open, clicks only select supports: a click on a tip or a pillar
selects the whole support, <kbd>Shift</kbd>+click adds or removes one, and a click on the model
places no tip. The card previews the braces; <kbd>Enter</kbd> adds them. Struts that would come near a model
are left out. Editing a braced support removes its braces.

## Raft

By default, each model has a raft of its own under its supports' pillar bases. Turn it off with **Add a
raft** on the **Raft** tab of Support Settings, or set its thickness, margin, how wide a gap to
fill (**Merge gaps**), its edge angle and an optional rim. One raft setting serves every preset.

![The Support Settings card on its Raft tab](images/support-settings-raft.png)

**Edge angle** is measured from vertical. At 0° the raft's side is straight. Above 0° the raft is
smaller on the plate than at its top, so a scraper gets under it; below 0° it is larger on the plate.
However large the angle, the raft's foot never shrinks under the pillar bases.
