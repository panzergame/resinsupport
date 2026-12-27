//! The label card (L in Object edition): the selected model's label on the raft, to tell prints
//! apart. Opening it on a model without one gives it its number in the model list, following the
//! preset last used on the card while there is one ([`crate::prefs::Prefs::last_label_preset`]), in one step. The
//! card takes the object settings card's place; each edit runs `model.label`, a scene change, so
//! a dragged or typed value is one undo step. Delete runs `model.label.delete` and closes it.
//! It closes with the mode, when another tool opens, or once its model is not the one selected or
//! has no label (an undo).
//!
//! Two sections, as SolidCraft's cards: Preset (its row, then the size, depth and margin it holds)
//! and Options (the side and text, each model's own).
//!
//! Its Preset row ([`ui_kit::PresetRow`], row `"label"`) picks one of the user's label presets
//! (`model.label` with `preset`), duplicates what is shown as a new one (`label.preset.save`),
//! renames the one followed on a double click (`label.preset.rename`) or deletes it, once
//! confirmed (`label.preset.delete`). Editing a followed preset's settings here changes it and
//! every model using it, as `model.label` does. A label following a preset no longer in the list
//! shows its name as such, and Duplicate offers that name, to bring it back with the label's
//! settings. With no label preset at all, Create preset is all the Preset section shows: it gives
//! the label the built-in size, depth and margin, then saves them as the first preset, under the
//! missing name if the label follows one.

use resin_engine::Model;
use resin_engine::geom::{LABEL_DEPTH_RANGE, LABEL_MARGIN_RANGE, LABEL_SIZE_RANGE, Label, LabelSide, missing_chars};
use serde_json::{Map, Value, json};

use crate::theme::Tokens;
use crate::theme::metrics::FORM_CARD_WIDTH;
use crate::ui_kit::Tip as _;
use crate::ui_kit::{self, Action, Buttons, Card, PresetAction, PresetRow};
use crate::{ActiveTool, EditMode, ResinApp, i18n, object_slicing};

pub(crate) const CARD_ID: &str = "object_label";
/// The card's preset row, in [`ResinApp::preset_rows`].
const PRESET_ROW: &str = "label";

/// The sides' names, in [`LabelSide::ALL`]'s order.
const SIDES: [&str; 4] = ["tool.label.front", "tool.label.back", "tool.label.left", "tool.label.right"];

/// The model's name followed by its label's text (its lines joined), when it has one: how the
/// model list and the object slicing card name it.
pub(crate) fn titled(m: &Model) -> String {
    let text = m.label.as_ref().map(|l| l.text.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" / "));
    match text.filter(|t| !t.is_empty()) {
        Some(label) => i18n::format("models.labelled", &[("name", &m.name), ("label", &label)]),
        None => m.name.clone(),
    }
}

/// Open the card on the one selected model, giving it a label first if it has none.
pub fn open(app: &mut ResinApp) {
    if app.mode != EditMode::Object {
        app.status = Some((i18n::format("tool.needs_object_edition", &[("tool", &i18n::tr("tool.label"))]), true));
        return;
    }
    let Some((id, _)) = object_slicing::target(app) else {
        app.status = Some((i18n::tr("reason.select_one_model").into(), true));
        return;
    };
    if app.session.scene.model(id).is_some_and(|m| m.label.is_none()) {
        let mut params = json!({ "id": id });
        if let Some(preset) = app.session.presets().label.find(&app.prefs.last_label_preset) {
            params = json!({ "id": id, "preset": preset.name });
        }
        if app.run("model.label", params).is_none() {
            return;
        }
    }
    app.tool = Some(ActiveTool::Label(id));
}

/// The model whose label card is open.
pub(crate) fn tool(app: &ResinApp) -> Option<u64> {
    match app.tool {
        Some(ActiveTool::Label(id)) => Some(id),
        _ => None,
    }
}

/// Keep the preset model `id`'s label follows as the last used one, after an edit on the card. A
/// label following none, or one not in the list, leaves it as it is.
fn remember_preset(app: &mut ResinApp, id: u64) {
    let followed = app.session.scene.model(id).and_then(|m| m.label.as_ref()).and_then(|l| l.preset.as_deref());
    if let Some(preset) = followed.and_then(|name| app.session.presets().label.find(name)) {
        app.prefs.last_label_preset = preset.name.clone();
    }
}

fn close(app: &mut ResinApp) {
    app.tool = None;
    app.preset_rows.close(PRESET_ROW);
}

pub fn panel(app: &mut ResinApp, ctx: &egui::Context) {
    let Some(id) = tool(app) else {
        // Put away by another tool or the edition: the name being typed goes with it.
        app.preset_rows.close(PRESET_ROW);
        return;
    };
    let target = object_slicing::target(app);
    let label = app.session.scene.model(id).and_then(|m| m.label.clone());
    let (Some(label), true, true, Some((_, index))) = (label, app.mode == EditMode::Object, target.map(|t| t.0) == Some(id), target) else {
        close(app);
        return;
    };
    let name = app.session.scene.model(id).map_or_else(String::new, |m| m.name.clone());
    let title = i18n::format("tool.label.title", &[("name", &name), ("index", &index)]);
    let t = Tokens::for_dark(ctx.global_style().visuals.dark_mode);
    let at = crate::models_card::beside(app);
    let why_not = why_not_printed(app, id, &label.text);
    let (mut side, mut size, mut depth, mut margin, mut text) =
        (LabelSide::ALL.iter().position(|s| *s == label.side).unwrap_or(0), label.size, label.depth, label.margin, label.text.clone());
    let library = &app.session.presets().label;
    let names: Vec<String> = library.presets().iter().map(|p| p.name.clone()).collect();
    let mut rows = std::mem::take(&mut app.preset_rows);
    let mut preset_action = None;
    let mut delete = false;
    let card = Card {
        id: egui::Id::unique(CARD_ID),
        title: &title,
        icon: "",
        at,
        bounds: app.viewport_rect,
        width: FORM_CARD_WIDTH,
        buttons: Buttons::CloseOnly,
    };
    let action = card.show(ctx, &t, |ui| {
        let row = PresetRow {
            row: PRESET_ROW,
            label: i18n::tr("tool.label.preset"),
            tip: i18n::tr("tool.label.preset_tip"),
            names: &names,
            bundled: &[],
            own_caption: "",
            search_hint: i18n::tr("tool.label.preset_search"),
            followed: label.preset.as_deref(),
        };
        preset_action = row.show(ui, &t, rows.state(PRESET_ROW));
        if !names.is_empty() {
            ui_kit::row(ui, &t, i18n::tr("tool.label.size"), |ui| {
                ui_kit::number_field(ui, &mut size, LABEL_SIZE_RANGE, 0.1, " mm", 2).tip(i18n::tr("tool.label.size_tip"));
            });
            ui_kit::row(ui, &t, i18n::tr("tool.label.depth"), |ui| {
                ui_kit::number_field(ui, &mut depth, LABEL_DEPTH_RANGE, 0.05, " mm", 2).tip(i18n::tr("tool.label.depth_tip"));
            });
            ui_kit::row(ui, &t, i18n::tr("tool.label.margin"), |ui| {
                ui_kit::number_field(ui, &mut margin, LABEL_MARGIN_RANGE, 0.05, " mm", 2).tip(i18n::tr("tool.label.margin_tip"));
            });
            ui_kit::section(ui, &t, "label_options", i18n::tr("ui.section.options"), true, |ui| {
                ui_kit::row(ui, &t, i18n::tr("tool.label.side"), |ui| {
                    let names = SIDES.map(i18n::tr);
                    ui_kit::segmented(ui, &t, &mut side, &names);
                });
                ui_kit::multiline_text_field(ui, &t, i18n::tr("tool.label.text"), &mut text);
                if let Some(why) = &why_not {
                    ui_kit::status_line(ui, &t, why, ui_kit::StatusTone::Warning);
                }
            });
        }
        delete = ui_kit::action_row(ui, &t, i18n::tr("tool.label.delete")).tip(i18n::tr("tool.label.delete_tip")).clicked();
    });
    app.preset_rows = rows;
    if action == Action::Cancel {
        close(app);
    }
    if delete {
        app.run("model.label.delete", json!({ "id": id }));
        close(app);
        return;
    }
    match preset_action {
        Some(PresetAction::Pick(preset)) => {
            app.run("model.label", json!({ "id": id, "preset": preset }));
            remember_preset(app, id);
            return;
        }
        Some(PresetAction::Save(name)) => {
            app.run("label.preset.save", json!({ "id": id, "name": name }));
            remember_preset(app, id);
            return;
        }
        Some(PresetAction::Create(name)) => {
            let built_in = Label::default();
            let defaults = json!({ "id": id, "size": built_in.size, "depth": built_in.depth, "margin": built_in.margin });
            if app.run("model.label", defaults).is_some() {
                app.run("label.preset.save", json!({ "id": id, "name": name }));
                remember_preset(app, id);
            }
            return;
        }
        Some(PresetAction::Rename { from, to }) => {
            app.run("label.preset.rename", json!({ "name": from, "to": to }));
            remember_preset(app, id);
            return;
        }
        Some(PresetAction::Delete(name)) => {
            app.run("label.preset.delete", json!({ "name": name }));
            return;
        }
        None => {}
    }
    let mut set = Map::new();
    if let Some(s) = LabelSide::ALL.get(side).filter(|s| **s != label.side) {
        set.insert("side".into(), json!(s.id()));
    }
    if size != label.size {
        set.insert("size".into(), json!(size));
    }
    if depth != label.depth {
        set.insert("depth".into(), json!(depth));
    }
    if margin != label.margin {
        set.insert("margin".into(), json!(margin));
    }
    if text != label.text {
        set.insert("text".into(), json!(text));
    }
    if set.is_empty() {
        return;
    }
    set.insert("id".into(), json!(id));
    // A dragged or typed value is one step: the app closes it once the gesture is over.
    app.session.begin_step();
    app.run("model.label", Value::Object(set));
    remember_preset(app, id);
}

/// Why model `id`'s label is not printed, if it is not: no raft, no support of the model reaching
/// the plate, no letters; or which characters are left out.
fn why_not_printed(app: &ResinApp, id: u64, text: &str) -> Option<String> {
    if !app.session.support_settings().current().raft.enabled {
        return Some(i18n::tr("tool.label.no_raft").into());
    }
    let scene = &app.session.scene;
    if !scene.supports().iter().any(|s| s.model == id && app.routes.route(s.id).is_some_and(|r| r.foot)) {
        return Some(i18n::tr("tool.label.no_feet").into());
    }
    if text.trim().is_empty() {
        return Some(i18n::tr("tool.label.empty").into());
    }
    let missing = missing_chars(text);
    (!missing.is_empty()).then(|| i18n::format("tool.label.missing", &[("chars", &missing.iter().collect::<String>())]))
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, Rect, vec2};

    use super::*;
    use crate::prefs::Prefs;
    use crate::theme::metrics::{CONTROL_HEIGHT, SPACE_4};

    fn frame(ctx: &egui::Context, app: &mut ResinApp) {
        frame_with(ctx, app, Vec::new());
    }

    fn frame_with(ctx: &egui::Context, app: &mut ResinApp, events: Vec<egui::Event>) {
        // A quarter of a second a frame: clicks on following frames make a double click; clicks
        // three or more frames apart are not taken for a triple one.
        let time = Some(ctx.input(|i| i.time) + 0.25);
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))), time, events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| panel(app, ui.ctx()));
        out.textures_delta.clear();
    }

    fn click(at: egui::Pos2) -> Vec<egui::Event> {
        let button =
            |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        vec![egui::Event::PointerMoved(at), button(true), button(false)]
    }

    fn enter() -> egui::Event {
        egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    fn shown(ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.id == egui::Id::unique(CARD_ID)))
    }

    /// The app with two 10 mm cubes, in Object edition.
    fn app_with_two_cubes() -> (ResinApp, [u64; 2]) {
        let dir = std::env::temp_dir().join(format!("resin-ui-label-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cube.stl");
        let v = |i: usize| format!("{} {} {}", (i & 1) * 10, (i >> 1 & 1) * 10, (i >> 2 & 1) * 10);
        let mut text = String::from("solid c\n");
        for [a, b, c, d] in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
            for [p, q, r] in [[a, b, c], [a, c, d]] {
                text += &format!("facet normal 0 0 0\nouter loop\nvertex {}\nvertex {}\nvertex {}\nendloop\nendfacet\n", v(p), v(q), v(r));
            }
        }
        text += "endsolid c\n";
        std::fs::write(&path, text).unwrap();
        let mut app = ResinApp::build(Prefs::default(), &[]);
        app.import(&path);
        app.import(&path);
        std::fs::remove_dir_all(dir).ok();
        let ids = [app.session.scene.models()[0].id, app.session.scene.models()[1].id];
        (app, ids)
    }

    #[test]
    fn opening_numbers_the_one_selected_model_and_the_card_follows_it() {
        let (mut app, [a, b]) = app_with_two_cubes();
        let ctx = egui::Context::default();
        app.run("model.select", json!({ "ids": [a, b] }));
        open(&mut app);
        assert_eq!(tool(&app), None, "two models selected");
        app.run("model.select", json!({ "ids": [b] }));
        let depth = app.session.undo_depth();
        open(&mut app);
        assert_eq!(tool(&app), Some(b));
        assert_eq!(app.session.undo_depth(), depth + 1, "the new label is one step");
        assert_eq!(app.session.scene.model(b).unwrap().label.as_ref().map(|l| l.text.as_str()), Some("2"));
        open(&mut app);
        assert_eq!(app.session.undo_depth(), depth + 1, "opening on a labelled model changes nothing");
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        assert!(shown(&ctx));
        assert_eq!(app.session.undo_depth(), depth + 1, "shown, it makes no edit of its own");

        app.run("model.select", json!({ "ids": [a] }));
        frame(&ctx, &mut app);
        assert_eq!(tool(&app), None, "closed once its model is not the one selected");
        app.run("model.select", json!({ "ids": [b] }));
        open(&mut app);
        app.step_history(false);
        frame(&ctx, &mut app);
        assert_eq!(tool(&app), None, "closed when an undo takes the label away");
        open(&mut app);
        app.mode = EditMode::Support;
        frame(&ctx, &mut app);
        assert_eq!(tool(&app), None, "closed with the mode");
        open(&mut app);
        assert_eq!(tool(&app), None, "Object edition only");
    }

    /// The card's preset row runs the label preset commands: Duplicate saves a preset the label
    /// then follows, kept in the preferences and back at the next start; a double click renames
    /// it; deleted once confirmed, the label keeps its name, which the card shows as missing.
    #[test]
    fn the_preset_row_saves_renames_and_deletes_label_presets() {
        let (mut app, [a, b]) = app_with_two_cubes();
        let ctx = egui::Context::default();
        let preset_of = |app: &ResinApp, id: u64| app.session.scene.model(id).unwrap().label.as_ref().and_then(|l| l.preset.clone());
        let names = |app: &ResinApp| app.prefs.presets.label.presets().iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let row = |app: &ResinApp| app.preset_rows.get(PRESET_ROW).cloned().unwrap_or_default();
        app.run("model.select", json!({ "ids": [a] }));
        open(&mut app);
        // The card's first frame only sizes it.
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        // No preset yet: Create preset alone, in the drop-down's place, names a new one as typed.
        let height = |ctx: &egui::Context| ctx.memory(|m| m.area_rect(egui::Id::unique(CARD_ID))).map_or(0.0, |r| r.height());
        let empty = height(&ctx);
        let create = row(&app).combo.unwrap();
        frame_with(&ctx, &mut app, click(create.center()));
        assert!(row(&app).editing(), "the name field is open");
        frame(&ctx, &mut app);
        frame_with(&ctx, &mut app, vec![egui::Event::Text(" Cal ".into())]);
        frame_with(&ctx, &mut app, vec![enter()]);
        assert!(!row(&app).editing());
        assert_eq!(preset_of(&app, a).as_deref(), Some("Cal"), "trimmed, and followed");
        assert_eq!(app.prefs.last_label_preset, "Cal", "the last one used");
        assert_eq!(names(&app), ["Cal"], "kept in the preferences");
        frame(&ctx, &mut app);
        frame(&ctx, &mut app);
        assert!(height(&ctx) > empty + 4.0 * CONTROL_HEIGHT, "the fields show once there is a preset: {} then {}", empty, height(&ctx));
        let again = ResinApp::build(app.prefs.clone(), &[]);
        assert_eq!(again.session.presets(), &app.prefs.presets, "back at the next start");

        app.run("model.label", json!({ "id": b, "preset": "Cal" }));
        app.run("model.label", json!({ "id": a, "size": 7 }));
        assert_eq!(app.prefs.presets.label.find("Cal").map(|p| p.settings.size), Some(7.0), "the edited preset is kept");
        assert_eq!(app.session.scene.model(b).unwrap().label.as_ref().map(|l| l.size), Some(7.0), "b follows");

        // A double click renames it, and both models follow the new name.
        frame(&ctx, &mut app);
        let combo = row(&app).combo.unwrap();
        frame_with(&ctx, &mut app, click(combo.center()));
        frame_with(&ctx, &mut app, click(combo.center()));
        assert!(row(&app).editing(), "a double click renames");
        frame(&ctx, &mut app);
        frame_with(&ctx, &mut app, vec![egui::Event::Text("Calibration".into())]);
        frame_with(&ctx, &mut app, vec![enter()]);
        assert_eq!(names(&app), ["Calibration"]);
        assert_eq!(app.prefs.last_label_preset, "Calibration", "still the last one used, renamed");
        assert_eq!((preset_of(&app, a), preset_of(&app, b)), (Some("Calibration".into()), Some("Calibration".into())));

        // Delete, once confirmed: no step; the label keeps the name, shown as missing.
        let depth = app.session.undo_depth();
        frame(&ctx, &mut app);
        let delete = egui::pos2(combo.right() + 2.0 * SPACE_4 + 1.5 * CONTROL_HEIGHT, combo.center().y);
        frame_with(&ctx, &mut app, click(delete));
        assert!(row(&app).confirming());
        frame(&ctx, &mut app);
        frame_with(&ctx, &mut app, vec![enter()]);
        assert!(names(&app).is_empty(), "deleted");
        assert_eq!((preset_of(&app, a).as_deref(), app.session.undo_depth()), (Some("Calibration"), depth), "the label keeps its name; no step");
        frame(&ctx, &mut app);
        assert!(shown(&ctx), "the card shows the missing preset");

        // No preset left: Create preset offers the missing name, the preset made from the built-in
        // size, depth and margin rather than the label's.
        frame(&ctx, &mut app);
        let create = row(&app).combo.unwrap();
        frame_with(&ctx, &mut app, click(create.center()));
        assert!(row(&app).editing());
        app.mode = EditMode::Support;
        frame(&ctx, &mut app);
        assert_eq!((tool(&app), app.preset_rows.get(PRESET_ROW).is_some()), (None, false), "closing forgets the name being typed");
    }

    /// A new label follows the preset last used on the card, in one step, at the next start too; a
    /// label already there is left alone, and a preset since deleted is passed over.
    #[test]
    fn a_new_label_follows_the_last_used_preset() {
        let (mut app, [a, b]) = app_with_two_cubes();
        let label = |app: &ResinApp, id: u64| app.session.scene.model(id).unwrap().label.clone().unwrap();
        for (name, size) in [("First", 4.0), ("Second", 7.0)] {
            app.run("model.label", json!({ "id": a, "preset": null, "size": size }));
            app.run("label.preset.save", json!({ "id": a, "name": name }));
        }
        remember_preset(&mut app, a);
        assert_eq!(app.prefs.last_label_preset, "Second");
        let (stored, problems) = crate::prefs::lenient(&serde_json::to_value(&app.prefs).unwrap());
        assert_eq!((stored.last_label_preset.as_str(), problems.len()), ("Second", 0), "kept for the next start");

        app.run("model.select", json!({ "ids": [b] }));
        let depth = app.session.undo_depth();
        open(&mut app);
        let new = label(&app, b);
        assert_eq!((new.preset.as_deref(), new.size, new.text.as_str()), (Some("Second"), 7.0, "2"));
        assert_eq!(app.session.undo_depth(), depth + 1, "one step");

        app.run("model.label", json!({ "id": b, "preset": null }));
        open(&mut app);
        assert_eq!(label(&app, b).preset, None, "a label already there is left alone");

        app.run("model.label.delete", json!({ "id": b }));
        app.run("label.preset.delete", json!({ "name": "Second" }));
        open(&mut app);
        assert_eq!(label(&app, b).preset, None, "a deleted preset is passed over");
    }

    #[test]
    fn a_labelled_model_is_named_with_its_label() {
        let (mut app, [a, _]) = app_with_two_cubes();
        let name = |app: &ResinApp| titled(app.session.scene.model(a).unwrap());
        let plain = app.session.scene.model(a).unwrap().name.clone();
        assert_eq!(name(&app), plain);
        app.run("model.label", json!({ "id": a, "text": " A1 \n\nB2" }));
        assert_eq!(name(&app), i18n::format("models.labelled", &[("name", &plain), ("label", &"A1 / B2")]));
        app.run("model.label", json!({ "id": a, "text": " \n " }));
        assert_eq!(name(&app), plain, "no letters, no label shown");
    }

    #[test]
    fn the_reason_it_is_not_printed_is_shown() {
        let (mut app, [a, _]) = app_with_two_cubes();
        app.run("model.select", json!({ "ids": [a] }));
        open(&mut app);
        assert_eq!(why_not_printed(&app, a, "1"), Some(i18n::tr("tool.label.no_feet").into()));
        app.run("support.configure", json!({ "raft": { "enabled": false } }));
        assert_eq!(why_not_printed(&app, a, "1"), Some(i18n::tr("tool.label.no_raft").into()));
    }

    #[test]
    fn every_card_word_is_in_the_catalog() {
        for id in SIDES.into_iter().chain([
            "tool.label",
            "tool.label.title",
            "tool.label.side",
            "tool.label.size",
            "tool.label.size_tip",
            "tool.label.depth",
            "tool.label.depth_tip",
            "tool.label.margin",
            "tool.label.margin_tip",
            "tool.label.text",
            "tool.label.delete",
            "tool.label.delete_tip",
            "tool.label.no_raft",
            "tool.label.no_feet",
            "tool.label.empty",
            "tool.label.missing",
            "tool.label.preset",
            "tool.label.preset_tip",
            "ui.preset.copy_name",
            "ui.preset.delete_message",
            "ui.preset.delete_ok",
            "ui.preset.delete_tip",
            "ui.preset.delete_title",
            "ui.preset.duplicate_tip",
            "ui.preset.missing",
            "ui.preset.choose",
            "ui.preset.rename_hint",
            "ui.preset.restore_tip",
            "ui.preset.save_tip",
            "ui.preset.taken",
            "models.labelled",
            "tool.needs_object_edition",
            "reason.select_one_model",
        ]) {
            assert!(i18n::has(id), "{id}");
        }
    }
}
