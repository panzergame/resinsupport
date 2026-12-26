# Object tab

The **Object** tab is where you bring models in and put them where they'll print. Click it, or
press <kbd>Tab</kbd> to go from one tab to the next.

![The Object tab: the Models card, Object Settings and a tilted model above the plate](images/object-edition.png)

## Import models

**Import STL** on the ribbon or <kbd>Ctrl+I</kbd> opens a file picker. You can also drop STL
files on the window. Binary and ASCII STL are read; a file that can't be read is refused with a
message.

A new model is lifted 5 mm above the plate, to leave room for supports, and moved to the free
spot nearest the plate's centre. Turn either off on the **Object Settings** card or in
**Preferences › General**.

## Select

- Click a model, its supports or its raft to select it. <kbd>Shift</kbd>+click adds or removes.
- <kbd>Ctrl+A</kbd> selects every model.
- Drag a box on empty space: dragged to the right, it takes what lies wholly inside; dragged to
  the left, what it touches. <kbd>Shift</kbd> adds to the selection.
- Click a row on the **Models** card.

A model, its supports and its raft are one object: they're selected, moved and deleted
together.

## Move, rotate and scale

<kbd>T</kbd> moves, <kbd>R</kbd> rotates and <kbd>S</kbd> scales the selection. Each opens a
gizmo in the view and a card with the values.

- Drag the gizmo's handles. Hold <kbd>Ctrl</kbd> or <kbd>Alt</kbd> to drag without snapping.
- Or type the values on the card.
- Or, with the tool open, type an axis and an amount: `X 30` with Move open moves the model to
  30 mm on X. The view follows as you type. <kbd>Enter</kbd> applies, <kbd>Esc</kbd> puts the
  model back.

![Typing X 30 with the Move tool open](images/object-move-typed.png)

Values are measured from the model as it was imported. **Reset** on the card puts it back. A
whole drag is one undo step. While you move a model, its supports and raft hide, and they show
again where they ended up once you let go.

## Lift

Here, *lift* is a model's height above the plate, not the plate's movement between layers (that one
is on the [Slice tab](slice-edition.md#lift-and-retract)).

Models are held at the **Lift** height on the **Object Settings** card (5 mm by default), through
rotations and scaling, so there's always room for supports underneath. Moving a model up or down
yourself stops it following the lift.

## The Models card

Every model on the plate has a row on the **Models** card. Drag the card by its header to move
it; click the arrow to fold it.

- The eye hides a model, with its supports and raft. A hidden model isn't sliced or exported.
  <kbd>H</kbd> hides the selection; <kbd>Alt+H</kbd> shows everything again.
- Double-click a name, or press <kbd>F2</kbd>, to rename it.
- Right-click a row for its menu. On a selected model, it acts on the whole selection.

![A model's menu on the Models card](images/models-card-menu.png)

**Duplicate** (<kbd>Ctrl+D</kbd>) adds a copy with its supports, label and settings. So do
<kbd>Ctrl+C</kbd> and <kbd>Ctrl+V</kbd>.

## Several copies at once

**Duplicate** on the ribbon, or <kbd>Ctrl+Shift+D</kbd>, opens a card to add many copies of the
selected models in one step:

- **Copies** is how many to add of each selected model.
- **Rearrange the plate** moves the other models too, to make the most of the plate. Off, they
  stay where they are and the copies go around them.

<kbd>Enter</kbd> adds the copies, with their supports, label and settings. Copies with no room
left go beside the plate, and the status bar says how many.

## Label prints

**Label** on the ribbon, or <kbd>L</kbd>, puts the model's name, or any text, on its raft, so you can tell prints apart once
they're off the plate. The label card sets the text (several lines are fine), which side it's
on, and its size, depth and margin. Save those three as a **preset** to reuse them on other
models. **Delete** on the card removes the label.

A label needs a raft: it isn't printed when the model's supports have none.

## Delete and clear

<kbd>Delete</kbd>, or **Delete** on the ribbon, removes the selected models with their supports.
**Clear Scene** removes everything. Both can be undone.
