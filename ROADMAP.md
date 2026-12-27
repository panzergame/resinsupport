# Roadmap

## 1. Viewer (done)
- [x] Workspace layering and `cargo xtask ci` (layers, crash guards, fmt, clippy, tests)
- [x] Camera ported from SolidCraft: orbit, pan, zoom to the cursor, standard views, perspective/orthographic, animated view changes
- [x] Mouse mappings ported from SolidCraft (Fusion default, Blender, SolidWorks, …), trackpad pan/orbit/pinch
- [x] Origin: ground grid with adaptive spacing, X/Y/Z axes, axis gizmo
- [x] STL import, binary and ASCII, hostile-input safe; file dialog, drag and drop, command line

Left from SolidCraft's navigation for later: navigation cube and clickable gizmo, continuous orbit, orbit snapping, 3D mouse, macOS inertia handling, held-arrow continuous turning.

## 2. Printer and placement
- [x] Printer profile (build volume, resolution, pixel size, mirroring), in the print settings
- [x] The grid becomes the build plate: an opaque surface with a 10 mm grid and a front arrow, see-through from below (`build_plate` preference)
- [x] Object edition and Support edition (Tab); model selection by click (through each model's BVH, or on its supports and braces: a model and its supports are one object) or the Models card (one row per model: hide and show, H and Alt+H, rename in place, Duplicate, Rename and Delete in its menu)
- [x] Move / Rotate / Scale tools (T, R, S): a gizmo ported from SolidCraft and a live panel, measured from the model as imported; supports follow their model
- [x] Typed transforms: with Move, Rotate or Scale open, X/Y/Z and an amount (`T X 50`, `R 90`, `S X 2`), shown live; Enter applies and closes the tool, Esc puts back
- [x] SolidCraft's chrome: application bar, ribbon (workspace card, a tab per edit mode, icon buttons), tool dialog cards, theme
- [x] SolidCraft's UI kit in every card, menu and list (from `a34756830`): shared label column, kit controls, scrolling card bodies, a guard against egui's own controls
- [x] UI text in catalogs (English), a Preferences window from SolidCraft's settings table, agent skills
- [x] Undo and redo (Ctrl+Z, Ctrl+Y): every scene change is a step, a drag or a typed field one step, Cancel leaves the undo history alone
- [x] Lift: models kept a global height (5 mm) above the plate through import, rotation and scaling, until moved up or down; an object settings card in Object edition
- [x] Arrange (`model.arrange`, and on import unless the `arrange_on_import` preference is off): each model at the free spot nearest the plate's centre, moved and turned a quarter about Z, never scaled
- [x] Duplicate several times (`model.duplicate.many`, Ctrl+Shift+D or the ribbon): a count of copies around the other models, or with the whole plate rearranged
- Lay flat, an Arrange button, mirroring
- Mesh checks: open edges, inverted normals, self-intersections

## 3. Hollowing and drain holes

## 4. Supports
- [x] Manual tips, first step: preview under the pointer, left click places a 0.5 mm tip, click on a tip selects (Shift toggles), Delete removes
- [x] Support settings card: Light, Medium and Heavy presets of tip, pillar, pillar base and raft sizes, validated, kept in the preferences, never undo steps
- [x] Supports from tip to plate: straight down or with one knee within the max tilt, clear of every model by `pillar.clearance`; unreachable tips kept and flagged
- [x] Support parts selectable: pillar segments and joints (a handle drawn over everything at the head and each knee)
- [x] Move arrows on selected joints and segments; an edited support keeps its placed corners (only its tip follows the model), checked and flagged, never routed again
- [x] Manual branches: a double press on a tip, then each press on a surface until Esc, places a straight tip to that support's head, sharing its pillar; any tip deletable, the pillar going with the last
- [x] Moving a tip: a press on a selected support's contact handle hides the tip, the next press on a surface puts it there (`support.move_tip`), any other press or Esc puts it back
- [x] Tip lines: L with two tips selected (or one, or none for the newest, then a press on a surface for the other end, so lines chain on) lays evenly spaced tips between them, cast onto the surface; Shift+wheel or the card sets the spacing, Enter adds them in one step (`support.add_line`)
- [x] Braces: Z with supports selected (a selected segment standing for its support) pairs them by chain, spanning tree or every pair within a reach, and lays struts between their pillars, zig-zag or crossed, at an angle from horizontal measured in the plane of the two pillars, section by section between their knees (only ever steeper, so whole bays fill each section), a share of the pillar's diameter, clear of the head and the pillar bases by set gaps; struts near a model are left out; editing a braced support removes its braces (`support.add_braces`)
- [x] A ribbon button for the tip line (L) and braces (Z)
- A button for `support.reset_route`
- [x] Raft: one plate under every pillar base, the bases' outline widened by a margin with gaps up to a merge distance filled, a straight, undercut or chamfered edge, an optional rim; bases stand on it; drawn and printed
- [x] Labels: L in Object edition, the selected model's text (its number to start with, several lines) standing out of the raft, widened past its supports' farthest disc on a side (front, back, left, right), its edge and rim going round, read from that side; size and depth set on the card, Delete takes it away (`model.label`, `model.label.delete`); in project files (`resinsupport/4`) and copies
- [x] Label presets: named size, depth and margin (the side and text stay the model's) kept in the preferences, picked, duplicated, renamed (double click) and deleted on the label card; changing a preset through a model changes every model using it (`label.preset.save`, `label.preset.list`, `label.preset.rename`, `label.preset.delete`, `model.label` `preset`); in project files (`resinsupport/5`). Generic for other cards (`docs/architecture.md`, Presets)
- [x] Print settings presets: printer (named by the printer's name), slicing (the Bottom Layers, Regular Layers and Slicing tabs) and resin (the estimates), a Preset row on each tab of the print settings card, only Create preset (from the built-in settings, in place of Restore defaults) while there is none (`printer.preset.*`, `slicing.preset.*`, `resin.preset.*`, `print.configure` `presets`); kept in the preferences
- Presets for the support settings (Light, Medium and Heavy as built-in ones beside the user's), a model's slicing overrides and other cards
- Overhang and island detection, automatic generation

## 5. Slicing
- [x] Print settings: crate `resin-slice` (printer profile, print settings, the sliced job's types), `print.configure`, `print.settings`, a print settings card, kept in the preferences, never undo steps
- [x] Slice edition and the slicer: a rasterizer ported from mslicer (nonzero fill, anti-aliasing, clipping), supports printed as drawn, `print.slice`, a background job with progress and cancel, the plate's outline
- [x] Bottom layer height: the bottom layers' own height on the Bottom Layers tab, the transition layers stepping to the regular one (`layers.bottom_height`); settings stored before keep one height
- [x] Two-phase lift and retract (UVtools' model): lift distance and speed, slow then fast; retract speed fast then slow and the slow retract distance, the fast one the rest of the lift; for the bottom and the regular layers, each phase side by side on the card; print time per phase; single-phase settings stored before read as one phase each way
- [x] Dynamic lift (after UVtools' Dynamic lifts, over absolute areas): the regular layers' slow lift and its speed go from small-area values to the regular ones as the area a lift peels (the layer before's lit area) grows from `lift_area_small` to `lift_area_large`; a third column on the Regular Layers tab under the peeled areas, the job's range of areas under it; per-layer lifts in the encrypted CTB, CTB v3 to v5 and GOO, print time per layer. Later: the largest island instead of the total area, the part's distance to the vat's edge
- [x] Layer preview: the layer slider, the 3D view cut at the shown layer and capped with its image, the 2D layer view (tiles and mipmaps under the device's texture limit), the layer's card (exposure, lit area, lit regions)
- [x] Edge dithering: greys under a floor (the lowest the resin cures) lit at it or left dark, across layers by a golden-ratio step and along edges by interleaved gradient noise, each a switch, no state between layers; against the bands a wall leaning a fraction of a pixel per layer shows where its edge reaches the next pixel. only where the surface leans less than a limit from vertical (default 20°), read from the change of grey across the Z cuts. Later: a sequential Z error-diffusion pass after the parallel slice, if prints show the difference
- [x] Per-model slicing settings, for calibration: `model.slicing`, any of the Slicing tab's settings set for one model and its supports (each Slicing row's model icon, the model's value beside the preset's on a highlighted row), sliced apart and combined by the brightest grey; models selectable in Slice edition, in the 3D view and the 2D layer view; kept in project files (`resinsupport/3`) and copies; the resin estimates on a Resin tab of their own
- Layer checks, later (UVtools `LayerIssueConfiguration`): islands, overhangs, resin traps, touching bounds, print height, empty layers; a cap under a raised bottom handle; decoding on the GPU where compute shaders exist (mslicer `slice_preview/decompress.rs`), once measured against the CPU decode
- Printer profile, later: portrait orientation (PrusaSlicer `display_orientation`), gamma or exposure remap (PrusaSlicer `gamma_correction`, mslicer `ExposureRemap`), XY absolute and XYZ scale correction (PrusaSlicer `absolute_correction`, `relative_correction`)
- Print settings, later: waits before cure, after cure and after lift (CTB v4 and up); elephant-foot compensation and minimum width (PrusaSlicer `elefant_foot_compensation`, mslicer `elephant_foot_fixer.rs`); hollowing, Z bleed correction (PrusaSlicer `hollowing_*`, `zcorrection_layers`)

## 6. Export
- [x] CTB v2 writer and bounded reader (`io::ctb`): the layer RLE, cipher and previews ported from mslicer, the layout from UVtools' field definitions
- [x] Cross-check: UVtools 7.1.2 (`UVtoolsCmd print-properties`, `extract`, `compare`) reads the three printer test files as CTB v2, with the header, settings, layers and previews as written
- Not confirmed: that the Saturn 2 (firmware 4.5.0) reads CTB v2. The earlier check of the three v2 test files was wrong, and a v2 export (`siege-no-belt.ctb`) was refused with "unknown file format"; the image's orientation (no mirror) is unconfirmed with it
- [x] Encrypted CTB v5 writer and bounded reader (`io::ctb::encrypted`), ported from UVtools (AGPL-3.0, its section order and fields; first ported from mslicer): AES-256-CBC settings and signature, per-layer definitions carrying both lift and retract phases; the default (`printer.ctb_format`, Printer tab: CTB format), v2 kept behind it; the AES key and signature checked against UVtools 7.1.2's
- [ ] Saturn 2: an encrypted cube and letter F exported from the app, listed with their previews, the F at the plate's +X +Y corner, readable, the cube printed
- [x] `file.export_ctb`; Export CTB… in the File menu and Slice edition's ribbon (Ctrl+E): previews drawn off screen by the renderer, the window showing only the layer being written until the file is done
- [x] Bundled printer presets: the 154 PrusaSlicer printer profiles of UVtools 7.1.2 (`cargo xtask printer-catalog`), read-only beside the user's (`PresetKind::bundled`), each with the file format it reads (`printer.file_format`, Printer tab: File format); the default printer is the bundled Elegoo Saturn 2; Export CTB only for CTB printers, the 21 encrypted ones as v5, the 28 UVtools gives CTB v3 or v4 as v2 (in their own version since the plain CTB v3 to v5 writer)
- [ ] The bundled printers' mirroring as UVtools gives it (most mirror in X, the Saturn 2 among them, and so the default printer since it is the bundled one; before, it did not): checked on a printer with the F test above
- [x] One table of printer files (`io::printer_file`): each format's writer, reader, preview sizes and versions; `file.export_print` writes the printer's format (`file.export_ctb` through it), Export Print File… (Ctrl+E) names it in the save dialog and is dimmed for a format nothing writes yet; the bundled printers carry the version UVtools gives their file (`printer.file_version`)
- [x] Plain CTB v3 to v5, GKtwo's CTB and CBDDLP (`.photon`), ported from UVtools (`io::ctb::chitubox`); the bundled plain-CTB printers in their UVtools version; read back by UVtools 7.1.2 as written
- [ ] Plain CTB v3, v4 and v5 printed on a printer that reads each (an Elegoo Mars 2 or Saturn: v3 or v4)
- [ ] The UniFormation GKtwo prints a `.gktwo.ctb`
- [ ] The Anycubic Photon prints a `.photon`
- [x] GOO V3.0 and V5 (`io::goo`, ported from UVtools' `GooFile.cs` and `GooV5File.cs`): the 9 bundled Elegoo and Phrozen GOO printers in V3.0, the Jupiter 2 in V5.1 (two panels, 8 grey levels, the MD5 at the end); read back by UVtools 7.1.2 as written
- [ ] An Elegoo printer prints a `.goo` V3.0 (a Saturn 3, Saturn 4 or Mars 4)
- [ ] The Jupiter 2 prints a `.goo` V5.1, its panels joined where they should be
- Unconfirmed: V5's panel count. Every machine gets 2, as UVtools gives every one (`PartitionCount`); a printer setting comes once a machine needs another
- Unconfirmed: the Phrozen Sonic Mini 8K S. Its profile says `goo`, written as V3.0; UVtools also knows `.prz` for it, GOO without the difference chunks
- [ ] The printer formats UVtools writes, one change each (the plan: CTB v3 to v5, Photon and GKtwo; GOO; Anycubic; the zip containers; CXDLP; SVGX and CWS; the rest; then the tilting vat), each round-tripped, read back bounded and checked with UVtools
- Unconfirmed: the magic of plain v4 and v5 files. Written as Chitubox writes them (`0x12FD0106`); UVtools' converter keeps `0x12FD0086` for the two printers it gives v4 (Elegoo Mars 2, Mars 2 Pro), and reads both
- Later: the tilting-vat motion UVtools writes for the Saturn 4 Ultra and Mars 5 Ultra (a printer profile flag); the waits before cure, after cure and after lift in the encrypted format's fields; layer images in a zip; per-layer settings; importing CTB files into the scene

## Languages
- French, then others: one catalog each (`.agents/skills/resinsupport-ui-text/SKILL.md`)

## Platforms
- Web app (`apps/resinsupport-web`; `app-edge/` next to the user guide, and `app/` from the latest release): placing supports and rafts without stopping the page
