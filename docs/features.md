# Features

What ResinSupport does today, as user stories by category. Read it before writing a prompt: it says what already exists, what to build on, and what is still missing. `ROADMAP.md` tracks the work; `docs/architecture.md` explains how each feature is built.

Each story reads:

> **As a** maker, **I want** … **so that** …
> - what the user sees and can do, including the edge cases
> - Command: `id` · Keys: …

Each category ends with **Not yet**: what nobody has built, taken from `ROADMAP.md`. The user guide's roadmap page shows these lines as they are: plain words, no command ids.

## Viewing

### Navigate the model
**As a** maker, **I want** to orbit, pan and zoom around the plate with the mouse I'm used to, **so that** I can inspect a model from any side without thinking about the controls.
- Mouse mappings ported from SolidCraft: Fusion (default), Blender, SolidWorks and more, chosen in Preferences.
- The wheel zooms toward the point under the cursor; Ctrl+left drag orbits and Space+left drag pans in every mapping; a middle double-click goes home.
- Trackpad: two fingers pan, Shift+two fingers orbit, pinch zooms.

### Standard views
**As a** maker, **I want** to jump to a front, top or iso view and fit everything on screen, **so that** I can get back to a known framing after wandering off.
- Front, back, left, right, top, bottom and iso, animated; F fits all; P toggles perspective and orthographic.
- Commands: `view.standard`, `view.fit`, `view.projection`

### Know where the plate is
**As a** maker, **I want** the printer's build plate drawn under my models with X/Y/Z axes, **so that** I can see what fits and tell the model's orientation and size at a glance.
- The plate is an opaque surface the size of the printer's display, with a grid every 10 mm from its centre; an axis gizmo shows the orientation.
- An arrow outside the plate's front edge (−Y) points into it, so the printing direction of the models reads at a glance.
- Seen from below, the plate turns see-through, so the models and their supports stay in view while editing supports.
- The `build_plate` preference (General) off brings back the ground grid whose spacing follows the zoom, with the plate's outline.

**Not yet**
- A navigation cube to click, to change view without the keyboard.
- Support for 3D mice.

## Files

### Import a model
**As a** maker, **I want** to bring in an STL file however it reaches me, **so that** I can start preparing it right away.
- Binary and ASCII STL; from the File menu (Ctrl+I), by drag and drop, or on the command line.
- A broken or hostile file is refused with a message, never a crash.
- The view fits the new model; it is lifted and arranged on the plate (unless the `arrange_on_import` preference is off).
- In a browser, an STL can be up to 268 MB.
- Command: `file.import_stl`

### Save and reopen a project
**As a** maker, **I want** to save my models with their supports and reopen them later, **so that** I can split preparation over several sessions.
- `.rsup` project: models, their names, placements, supports (with any hand-edited corners), braces, labels, per-model slicing settings and which models are hidden; each mesh stored once.
- Ctrl+S saves, Ctrl+Shift+S saves as, Ctrl+O opens. The old file is kept as `.bak`, and a write never leaves a half-written file.
- A project opens exactly where it was saved, under my own support and print settings. A project from a newer version is refused with a message.
- In a browser, saving downloads the project, and closing the tab on unsaved work asks first.
- Commands: `file.save`, `file.open`

### Get unsaved work back
**As a** maker, **I want** ResinSupport to keep my unsaved work by itself, **so that** a crash, a power cut or a window closed too soon costs me nothing.
- A second after I stop changing the scene (20 seconds into a long edit), a copy is kept: in the app's data folder, or in the browser's own storage. Saving deletes it; my own file is never written.
- At the next start, a card offers the copy: Recover opens it, still unsaved, and Save writes the file it came from; Discard deletes it; Not Now asks again next time.
- A window or tab still open keeps its copy to itself. Settings aren't part of the copy: they are saved as they change.
- Command: `file.recover`

### Copy models
**As a** maker, **I want** to copy a supported model and paste it, **so that** I can print several of the same part without supporting each one.
- Ctrl+C / Ctrl+V on the Object tab; supports, braces, label and slicing settings come along.
- Commands: `edit.copy`, `edit.paste`

### Start over
**As a** maker, **I want** to clear the scene in one go (File › Clear Scene), **so that** I can start a new plate. It can be undone.
- Command: `scene.clear`

**Not yet**
- Import OBJ and 3MF files.
- Open a sliced CTB file, to inspect its layers.

## Printer

### Describe my printer
**As a** maker, **I want** to enter my printer's build volume, resolution, pixel size and mirroring, **so that** the slices match its screen.
- Lives in the print settings card's Printer tab; kept in the preferences, never an undo step.
- Command: `print.configure`

### Choose the file format the printer reads
**As a** maker, **I want** to pick encrypted CTB v5 or plain CTB v2 to v5, **so that** my printer's firmware accepts the file.
- Printer tab › File format, by extension (`.ctb`, `.goo`, `.cxdlp`, `.pwmx`, …); with `.ctb`, CTB format: encrypted v5 is the default.
- The bundled printers carry the version of their file UVtools gives them (`printer.file_version`: CTB v3, GOO V5.1, Anycubic 516, …); a format changed drops it.
- With `.ctb`, CTB format: Encrypted (v5), or Plain in v2 to v5. The bundled plain-CTB printers write the version UVtools gives them (v3 or v4; v2 for the Elegoo Mars, which has none).
- Exported yet: CTB, GKtwo's CTB, the Photon's `.photon` and Elegoo's `.goo`; with another file format, Export Print File is dimmed and says why, and `file.export_print` refuses.

**Not yet**
- Printers whose screen is in portrait.
- Exposure correction for grey pixels.
- Scale correction in XY and Z, so that dimensions come out right on your printer.

## Placing models

### Select models
**As a** maker, **I want** to select a model by clicking it, its supports, its raft, or its row on the Models card, **so that** I can act on it.
- Shift toggles; Ctrl+A selects all; a model, its supports and its raft are one object, lit together.
- Box selection: dragged right takes what lies wholly inside, dragged left what it touches; Shift adds to the selection.
- Command: `model.select`

### Move, rotate, scale
**As a** maker, **I want** a gizmo and a live panel for moving, rotating and scaling, **so that** I can orient a part for printing.
- T, R, S open the tools; the gizmo is ported from SolidCraft; values are measured from the model as imported.
- Supports follow their model: while a drag, a dragged field or a typed amount moves it, its supports and raft are out of sight, and they show again where it left them once the gesture is over.
- A whole drag is one undo step.
- Commands: `model.move`, `model.rotate`, `model.scale`, `model.place`

### Type an exact transform
**As a** maker, **I want** to type `R 90` or `T X 50` with a tool open, **so that** I can get exact values without aiming with the mouse.
- Shown live; Enter applies and closes; Esc puts it back.
- `-` turns the sign over (`R - 90`); keys typed faster than the window draws are read in order.

### Keep models lifted off the plate
**As a** maker, **I want** models held at a set height above the plate (5 mm by default), **so that** there is room for supports underneath.
- Kept through import, rotation and scaling, until I move the model up or down; set on the object settings card.
- Commands: `model.lift`, `scene.lift_height`

### Arrange the plate
**As a** maker, **I want** models spread out on the plate automatically, **so that** they don't overlap.
- Each goes to the free spot nearest the plate's centre, moved and turned by quarter turns about Z, never scaled.
- Command: `model.arrange`

### Duplicate a model several times
**As a** maker, **I want** to add many copies of a part at once, **so that** I can fill the plate without repeating Duplicate.
- The ribbon's Duplicate or Ctrl+Shift+D, with models selected, opens a card: how many copies of each to add, and whether to rearrange the plate. Enter adds them as one undo step and selects them; Esc adds none.
- The copies come with their supports, label and slicing settings, and go around the other models, which stay put. With Rearrange the plate, the other models move too, to make the most of the plate; every model keeps its height.
- Copies with no room go beside the plate, and the status bar says how many. At most 500 copies at once.
- The card keeps its settings for the next time.
- Command: `model.duplicate.many`

### Delete a model
**As a** maker, **I want** Delete to remove the selected models with their supports.
- Del, the ribbon's Delete, or Delete in a model's menu on the Models card.
- Command: `model.delete`

### The Models card
**As a** maker, **I want** every model listed on a card I can fold or move, **so that** I can find, name and put aside the parts on my plate.
- A row per model; its eye hides the model, its supports and its raft, which are then neither drawn, picked, selected, sliced nor exported, and kept hidden in the project. Hiding and showing are instant: nothing is rebuilt.
- H hides the selected models, on any tab; Alt+H shows every hidden model again. Each is one undo step.
- A double click or F2 renames a model in its row: Enter keeps the name, Esc puts it back.
- A right click opens its menu: Duplicate (Ctrl+D) adds a copy with its supports beside the others, Rename, Hide or Show, Delete; on a selected model it acts on the whole selection.
- Commands: `model.visibility`, `model.rename`, `model.duplicate`

### Reload a model whose file changed
**As a** maker, **I want** to read a model again after editing it in my CAD tool, **so that** I keep its place and its supports instead of starting over.
- On the Object tab, a model whose STL file changed since it was read (its bytes hash differently; a file saved again unchanged does not count) shows a round arrow before its eye on the Models card, and Reload in its menu. The files are checked every few seconds and when the window takes the focus.
- A click reads the file again: the model keeps its place (a lifted one goes back to the lift height, its supports with it), its slicing settings and its label. Each support's tip goes to the nearest point of the new surface that faces the same way (within 45°), at most twice its contact's diameter away.
- A tip that finds no surface stays where it was, in the air. It is drawn in error with no pillar, left out of the slice, and the status bar says how many there are. Moving it onto the model brings it back.
- On the Support tab the status bar counts every support in error: detached, unable to reach the plate, or breaking a rule.
- One undo step. A project keeps which file each model came from, and which supports are detached.
- Command: `model.reload`

**Not yet**
- Lay a chosen face flat on the plate in one click.
- An Arrange button.
- Mirror a model.
- Warnings about broken models: holes, faces that point the wrong way, and surfaces that cross.

## Hollowing

**Not yet**
- Hollow a model and add drain holes, to save resin and avoid suction.

## Supports

### Place tips by hand
**As a** maker, **I want** to click the model to place a support tip, with a preview under the pointer, **so that** I can support exactly the points I care about.
- On the Support tab (Tab); a 0.5 mm tip; a click on a tip selects it (Shift toggles); Delete removes it.
- While a tool is open (Tip Line, Brace, a branch, a tip being moved), a click never places a separate tip: it does what that tool needs. Under the Brace card it only selects.
- A click just beside a tip places another one: a tip takes the click only where it is drawn, or within 4 points of the pointer when it is drawn smaller than that, so zooming in gives room and zooming out keeps tips easy to select. Hold X to place tips through supports.
- Hold Shift+X to pick supports and braces only: a click on the model places no tip, clicks add to the selection or take out of it, and a drag from the model draws a selection box.
- Box selection works on supports too.
- Delete takes only what is selected; Clear Supports on the ribbon removes every support and brace, and keeps the models. Both can be undone.
- Commands: `support.add`, `support.select`, `support.delete`, `support.clear`

### Choose how strong supports are
**As a** maker, **I want** Light, Medium and Heavy presets for tip, pillar and pillar base sizes, **so that** I can match supports to the part's weight.
- Edited on the support settings card, checked against each other (a tip never wider than its pillar), kept in the preferences; never an undo step.
- Each support follows a preset: the one picked on the card when I place it (a branch its parent's). Editing a preset resizes every support following it, and no other.
- Assign, under the preset strip, makes the selected supports (and the tips sharing their pillars) follow the picked preset: it says how many will change, is dimmed when none would, and is one undo step. Saved in projects; one saved before follows the preset picked when it opens.
- The raft is one for every preset, on the Raft tab; there Restore defaults puts back the raft alone.
- Commands: `support.configure`, `support.reset_preset`, `support.reset_raft`, `support.assign_preset`

### Get a support down to the plate
**As a** maker, **I want** every tip to get a pillar down to the plate that keeps clear of my models, **so that** I only have to choose where to touch the model.
- Straight down, or with one knee no steeper than the preset's max tilt, keeping `pillar.clearance` from every model.
- The tip leans at most the preset's vertical max tilt from straight up (85°) and its normal max tilt from the surface's normal (60°); a branch's tip too, so none prints downwards from its joint. A spot where no tip keeps both gets no path.
- Just below the head the pillar keeps the tip's own clearance (`tip.clearance`), so a tip beside a lip or a step still gets a pillar: lower it on the card instead of the pillar's.
- A tip with no valid path is kept and shown in a warning colour, never refused: I may still move the model.

### Edit a support's path
**As a** maker, **I want** to select a support's joints and segments and drag them, **so that** I can route around a feature by hand.
- Handles at the head and each knee, drawn over everything; move arrows on the selection.
- Del on a selected joint or segment deletes its whole pillar: every tip on it, branches included, with its base and braces.
- An edited support keeps its corners (only its tip follows the model); it is checked and flagged but never routed again.
- Commands: `support.place_joints`, `support.reset_route`

### Branch from a support
**As a** maker, **I want** several tips to share one pillar, **so that** a cluster of points uses less resin and leaves fewer marks.
- Double-press a tip, then each press on a surface adds a tip to that support's head, until Esc.
- While branching, only the models' surface is picked: a press over an existing support places the branch on the model behind it.
- Any tip can be deleted; the pillar goes with the last one.

### Move a tip
**As a** maker, **I want** to move a placed tip to a better spot, **so that** I don't have to delete it and route it again.
- Press the contact handle of a selected support, then press the new spot; any other press or Esc puts it back.
- Command: `support.move_tip`

### Lay a line of tips
**As a** maker, **I want** to lay evenly spaced tips between two points, **so that** a long edge gets supported without clicking each tip.
- The ribbon's Tip Line, or L, with two tips selected (or one, or none for the newest, then a press on a surface for the other end); lines chain on.
- Both ends on the same model; the tips land on that model only.
- Shift+wheel or the card sets the spacing; tips are cast onto the surface; Enter adds them as one undo step.
- A tip that can't reach its shared head within the tip tilts (on a wall, below the head) gets a pillar of its own.
- Command: `support.add_line`

### Brace supports together
**As a** maker, **I want** struts between neighbouring supports, **so that** tall supports don't sway or snap during peeling.
- The ribbon's Brace, or Z, with supports selected; pairs them by chain, spanning tree, or every pair within a reach.
- While the card is open, a click on any part of a support (tip, joint or pillar) selects it whole, with every tip on its pillar, and it is highlighted whole; Shift adds or removes.
- Zig-zag or crossed struts at a set angle, section by section between knees, a share of the pillar's diameter, clear of heads and bases; struts that would come near a model are left out.
- Editing a braced support removes its braces.
- Command: `support.add_braces`

### Stand everything on a raft
**As a** maker, **I want** a raft under each model's pillar bases, **so that** the print sticks to the plate and comes off in one piece.
- The bases' outline widened by a margin, with gaps up to a merge distance filled; edge at a signed angle from vertical: undercut (narrower on the plate, the default) above 0°, straight at 0°, chamfered below; optional rim. Drawn and printed.
- Each model has its own raft, never joined with another model's; where two overlap they print as one. One set of raft settings for every preset; a model whose supports follow several presets gets the raft of its widest base.

### Label prints on the raft
**As a** maker, **I want** a model's name or number standing out of its raft, **so that** I can tell calibration prints apart once they're off the plate.
- The ribbon's Label, or L on the Object tab; it starts as the model's number; several lines; on the front, back, left or right, read from that side; the raft widens to hold it.
- On the card, a Preset section (the preset, size, depth, margin) then an Options section (side, text), which show once a preset exists; Delete removes it; saved in projects and copies.
- Commands: `model.label`, `model.label.delete`

### Reuse label settings as presets
**As a** maker, **I want** named presets of a label's size, depth and margin, **so that** every print I label looks the same without setting it up again.
- On the label card: pick a preset in the drop-down (Choose a preset while the label follows none; it cannot go back to none); with none saved yet, only Create preset shows, which gives the label the built-in size, depth and margin and saves them as the first preset; the copy icon beside the drop-down saves what is shown as a new preset (a copy of the one used, named in place); a double click on the drop-down renames the preset in place; the delete icon deletes it once confirmed; kept with my preferences across projects.
- A new label follows the preset last used on the card (picked, saved or edited there), at the next start too; with none used yet, or once it is deleted, it follows none. Opening the card on a model already labelled changes nothing.
- Changing a preset's settings on a model using it changes the preset and every model in the scene using it; the text and side stay each model's own.
- Saving, renaming and deleting a preset are not undone by Undo, nor is what they did to my labels (a renamed preset stays renamed on every model using it); projects not open keep the old name, shown as not in my presets.
- A deleted preset's labels keep their settings and its name, shown as not in my presets; while another preset is left, the copy icon offers that name, taking them back with the label's settings; once none is left, Create preset offers it, making the preset from the built-in size, depth and margin, which the other labels following it take at their next edit.
- Commands: `label.preset.save`, `label.preset.list`, `label.preset.rename`, `label.preset.delete`, `model.label` (`preset`)

**Not yet**
- Find overhangs and islands, and support them automatically.
- A button to reset a support's path.
- Supports that stand on the model instead of the plate.
- Supports that bend more than once, to reach difficult spots.

## Slicing

### Set print settings
**As a** maker, **I want** layer heights, exposures and bottom layers on one card, **so that** I can tune a print to my resin.
- The bottom layers have a height of their own on the Bottom Layers tab, the regular ones on the Regular Layers tab; the transition layers step from one to the other, as their exposure does.
- Kept in the preferences, never an undo step.
- Commands: `print.configure`, `print.settings`

### Reuse printers, slicing settings and resins as presets
**As a** maker, **I want** named presets of my printers, slicing settings and resins, **so that** I can switch printer or resin without typing every value again.
- Each tab of the print settings card starts with its preset row: Printer on the Printer tab (the preset's name is the printer's, written into print files), Slicing on the Bottom Layers, Regular Layers and Slicing tabs (one preset for the three), Resin on the Resin tab (the estimates).
- Each row is labelled Preset. Picked, duplicated, renamed (double click) and deleted as label presets are; with none saved yet, the Bottom Layers, Regular Layers, Slicing and Resin tabs show only Create preset, which makes the first preset from the built-in settings: that is how settings go back to their defaults (the Printer tab always has the bundled printers).
- Every preset list, the label card's too, opens on a search box: typing filters the names, ignoring case, and Enter picks the first match. The Printer tab's list groups the bundled printers by maker after my own (My printers), each folded under its header with its count until something is typed or it holds the printer followed.
- The Printer tab's list also offers 154 bundled printers, from UVtools' printer profiles (Anycubic, Creality, Elegoo, EPAX, FlashForge, Nova3D, Phrozen, …), after my own under Bundled printers; the default printer is the bundled Elegoo Saturn 2. A bundled printer's values are read-only, and it is never renamed or deleted: Duplicate makes my own copy, which I can change. The list opens scrolled to the printer followed.
- Editing a setting changes the preset followed.
- Kept with my preferences across projects; never an undo step.
- Commands: `printer.preset.*`, `slicing.preset.*`, `resin.preset.*`, `print.configure` (`presets`)

### Tune lift and retract
**As a** maker, **I want** a slow then fast lift and a fast then slow retract, set separately for bottom and regular layers, **so that** peeling is gentle without slowing the whole print.
- UVtools' two-phase model; each phase side by side on the card; print time shown per phase.

### Lift less after small layers
**As a** maker, **I want** the slow lift to be shorter after a layer that leaves little on the film, **so that** prints with small cross-sections take less time without risking the large ones.
- Dynamic lift on the Regular Layers tab: the slow lift's distance and speed go from their small-area values to the regular ones as the area a lift peels (the layer before's lit area) grows from the small area to the large one; each value has its own column (Slow, small area; Slow, large area; Fast), the slow retract spans both slow columns.
- Once sliced, the card says the range of areas the print's lifts peel, to set the two areas from.
- Bottom layers keep their own lift; files without a lift per layer (plain CTB v2, CBDDLP) keep the regular one. Off by default.
- Command: `print.configure` (`motion.dynamic_lift`, `lift_area_small`, `lift_area_large`, `lift_distance_slow_small`, `lift_speed_slow_small`)

### Slice the plate
**As a** maker, **I want** to slice in the background with progress and Cancel, **so that** the window stays usable on big plates.
- Slice tab (Tab); anti-aliased rasterizer ported from mslicer; supports, braces, raft and labels printed as drawn.
- A slice starts by itself: on opening the tab, half a second after a change there, and before an export when the last one is out of date. Cancel, at the right of the status bar while it runs, stops it until something changes or I export.
- Command: `print.slice`

### Smooth layer lines
**As a** maker, **I want** edge dithering on nearly vertical walls, **so that** the layer steps are less visible.
- Greys below what the resin cures are lit at that floor or left dark, spread across layers and along edges; each part has its own switch.
- Only where the surface leans less than a limit from vertical (20° by default).

### Calibrate with per-model settings
**As a** maker tuning a new resin, **I want** each model on the plate to have its own exposure and other slicing settings, **so that** I can compare several settings in one print.
- Any Slicing tab setting can be overridden for one selected model and its supports: each row's model icon gives the model its own value, shown beside the preset's (dimmed) on a highlighted row, with an arrow back to the preset's value.
- Each model is sliced on its own and the layers combined by the brightest grey; saved in projects and copies.
- Resin estimates on a tab of their own.
- Command: `model.slicing`

### Check the layers
**As a** maker, **I want** to step through the layers in 3D and 2D, **so that** I can catch a problem before I spend resin.
- The layer slider; the 3D view cut at the layer and capped with its image; a 2D layer view; the layer's card shows exposure, lit area and lit regions.
- The cross-section card beside it charts each layer's lit area over the job, with its peak and the bottom layers; a click or drag on the chart shows that layer.
- Both cards fold up into their headers, which stay put, and move by their headers, as the Models card does.
- Page Up / Page Down and Up / Down (Shift: ten), Home / End.
- Models can be selected in the 3D view and in the 2D layer view.

**Not yet**
- Warnings about islands, overhangs, trapped resin and empty layers before you print.
- Waiting times before and after curing, and after the lift.
- Correction for bottom layers that spread too wide (elephant foot).
- A minimum width for thin details.

## Export

### Write a file for the printer
**As a** maker, **I want** to export the sliced plate as the file my printer reads, with previews, **so that** I can put it on a USB stick and print.
- Ctrl+E, the File menu, or the Slice tab's ribbon (Export Print File); the save dialog names the printer's format and adds its extension; previews drawn by the renderer in the sizes the format holds.
- Written yet: CTB (plain v2 to v5, encrypted v5), the UniFormation GKtwo's `.gktwo.ctb` (v4) and the Anycubic Photon's `.photon` (CBDDLP v2, one bit plane per anti-aliasing level), and Elegoo's `.goo`: V3.0, or V5 (the Jupiter 2's V5.1: two panels side by side, 8 grey levels). Every other format is dimmed with its reason.
- Checked against UVtools 7.1.2: plain v3 to v5, GKtwo, Photon and GOO (V3.0, V5.1) files read back with their settings, motion phases, waits and layers as written. None of them has been printed yet.
- Checked against UVtools 7.1.2, which reads the files back with the same settings and layers.
- In a browser, the file is a download. It is sliced and written in the background, on one processor core, so it takes longer than in the desktop app.
- Commands: `file.export_print` (the printer's format, or one named), `file.export_ctb` (a CTB with its key)

**Not yet**
- Confirmation that the Saturn 2 lists, shows and prints the exported files.
- Anycubic's other file formats.
- Layer images in a zip file.
- Different settings for each layer in the exported file.

## Working

### Undo anything
**As a** maker, **I want** to undo and redo every change to the scene, **so that** I can experiment without fear.
- Ctrl+Z, Ctrl+Y (or Ctrl+Shift+Z); a drag or a typed field is one step; a tool's Cancel leaves the history alone; the last 200 steps.
- Settings changes are never steps, so undoing an edit never changes a setting.
- Commands: `edit.undo`, `edit.redo`

### Switch between object, support and slice work
**As a** maker, **I want** a mode for each stage of preparation, **so that** a click does what the stage needs.
- Tab or the ribbon's tabs: Object, Support and Slice, each with its own buttons; Esc puts the current tool away; Delete removes what is selected in the current mode.

### Use it without installing it
**As a** maker, **I want** to open ResinSupport on a web page, **so that** I can try it, or prepare a print on a computer that isn't mine.
- The latest release at `app/` and the newest development version at `app-edge/`, beside the user guide; in browsers with WebGPU or WebGL2.
- Everything the desktop app does, but files come in through the browser and go out as downloads, a model can't be reloaded from its file, and slicing uses one processor core.
- Once opened, it works without a connection, and the browser can install it as an app. A new version is taken in when it is opened with a connection.
- Models stay on the computer; File › Source Code and Licences links to the exact source.

### Set my preferences
**As a** maker, **I want** a Preferences window for the mouse mapping, zoom and orbit behaviour, language and import defaults (lift, arrange), **so that** the app works the way I do.
- Saved within a second of a change; a setting that doesn't read falls back to its default alone and the status bar says which.

### Change my keyboard shortcuts
**As a** maker, **I want** to give any action the keys I'm used to, **so that** ResinSupport works like the other tools on my desk.
- Preferences › Shortcuts lists every action a key can run, folded by tab (All tabs, Object, Support, Slice) with how many each holds; a search finds an action by its name or its key, and opens the folds it finds them in.
- A click on a key waits for the new one: press it with its modifiers, in any order, and let go; it is kept a second after every key is up. Esc stops waiting and keeps the old key. A right-click adds a second key, removes one or puts the action's own keys back.
- A key another action of the same tab already uses (or any action, for one working on every tab) is reported, and taken from it only with Use anyway. Keys of different tabs may be shared: L is the label card on the Object tab and the tip line on the Support tab.
- Esc, Delete, Backspace, Enter, Space, Ctrl+C and Ctrl+V stay the app's own. A tool's own keys (X, Y, Z and the digits while typing a Move, Enter and Esc on a card) still come first while it is open.
- Held actions say `hold`: Hide supports around the pointer (X) works while its key is down.
- Menus, the ribbon's tooltips and the undo buttons show the keys in use; only the changed keys are saved, so a new default still reaches actions left alone. Restore defaults on the page puts every key back.
- Keys: `crates/ui-egui/src/keymap.rs` (`ACTIONS`)

**Not yet**
- The app in French.
