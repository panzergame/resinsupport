//! The selected model's own slicing settings, to calibrate one model against the others: any
//! Slicing tab setting set for it and its supports alone. The Slicing tab shows them row by row
//! beside its own ([`crate::print_settings::Overrides`]) while exactly one model is selected; every
//! edit runs `model.slicing`, a scene change, so it is an undo step.

use resin_engine::slice::{SLICING_KEYS, Slicing};
use serde_json::{Map, Value};

use crate::ResinApp;

/// The one selected model, and its place in the model list from 1.
pub(crate) fn target(app: &ResinApp) -> Option<(u64, usize)> {
    let scene = &app.session.scene;
    let [id] = scene.selected_models.iter().copied().collect::<Vec<_>>()[..] else { return None };
    scene.models().iter().position(|m| m.id == id).map(|i| (id, i + 1))
}

/// `model.slicing`'s `set` for what differs from `before` to `after`.
pub(crate) fn changes(before: &Slicing, after: &Slicing) -> Map<String, Value> {
    let (Ok(Value::Object(a)), Ok(Value::Object(b))) = (serde_json::to_value(before), serde_json::to_value(after)) else { return Map::new() };
    SLICING_KEYS.iter().filter_map(|k| b.get(*k).filter(|v| a.get(*k) != Some(*v)).map(|v| ((*k).to_owned(), v.clone()))).collect()
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, Rect, vec2};
    use resin_engine::slice::SlicingOverride;
    use serde_json::json;

    use super::*;
    use crate::prefs::Prefs;
    use crate::print_settings::{self, Overrides};
    use crate::{EditMode, i18n};

    /// A frame of the print settings card with `events`; the kit's marks of what it drew.
    fn frame(ctx: &egui::Context, app: &mut ResinApp, events: Vec<egui::Event>) -> Vec<Value> {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))), events, ..Default::default() };
        let mut marks = Vec::new();
        let mut out = ctx.run_ui(raw, |ui| {
            marks = crate::design_capture::recording(|| print_settings::panel(app, ui.ctx()));
            // As `ResinApp::frame`: a click's step ends with the click.
            if app.session.step_open() && !ui.ctx().input(|i| i.pointer.any_down()) {
                app.session.end_step();
            }
        });
        out.textures_delta.clear();
        marks
    }

    /// The centres of the icon buttons whose tooltip is `tip`, in the card's order.
    fn icons(marks: &[Value], tip: &str) -> Vec<Pos2> {
        marks
            .iter()
            .filter(|m| m["kind"] == "icon_button" && m["label"] == tip)
            .filter_map(|m| {
                let r: Vec<f32> = m["rect"].as_array()?.iter().filter_map(Value::as_f64).map(|v| v as f32).collect();
                Some(Pos2::new((r.first()? + r.get(2)?) / 2.0, (r.get(1)? + r.get(3)?) / 2.0))
            })
            .collect()
    }

    fn click(ctx: &egui::Context, app: &mut ResinApp, at: Pos2) {
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(ctx, app, vec![egui::Event::PointerMoved(at), press(true)]);
        frame(ctx, app, vec![press(false)]);
    }

    /// The app with two 10 mm cubes, in Slice edition (set directly: `set_mode` would slice), on
    /// the Slicing tab.
    fn app_with_two_cubes() -> (ResinApp, [u64; 2]) {
        let dir = std::env::temp_dir().join(format!("resin-ui-object-slicing-{}-{:?}", std::process::id(), std::thread::current().id()));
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
        app.mode = EditMode::Slice;
        app.print_tab = print_settings::SLICING;
        // Without a slicing preset the tab shows only its Create preset.
        app.run("slicing.preset.save", json!({ "name": "Grey resin" })).unwrap();
        let ids = [app.session.scene.models()[0].id, app.session.scene.models()[1].id];
        (app, ids)
    }

    /// The model icon's tooltip for the `index`th model.
    fn override_tip(app: &ResinApp, id: u64, index: usize) -> String {
        let name = crate::object_label::titled(app.session.scene.model(id).unwrap());
        let title = i18n::format("printing.object.title", &[("name", &name), ("index", &index)]);
        i18n::format("printing.object.override", &[("name", &title)])
    }

    /// The Slicing tab's rows: anti-aliasing XY and Z, the blur passes and radius, the two dither
    /// switches, the dither floor and angle, the gamma.
    const ROWS: usize = 9;

    #[test]
    fn a_model_icon_gives_the_model_the_tabs_value_and_the_arrow_gives_it_back_each_one_step() {
        let (mut app, [a, _]) = app_with_two_cubes();
        app.run("model.select", json!({ "ids": [a] }));
        let ctx = egui::Context::default();
        frame(&ctx, &mut app, vec![]);
        let marks = frame(&ctx, &mut app, vec![]);
        let tip = override_tip(&app, a, 1);
        let rows = icons(&marks, &tip);
        assert_eq!(rows.len(), ROWS);
        let plate = app.session.print_config().settings.slicing;
        let depth = app.session.undo_depth();
        // The third row: the blur passes.
        click(&ctx, &mut app, rows[2]);
        let own = app.session.scene.model(a).unwrap().slicing;
        assert_eq!(own, SlicingOverride { blur_passes: Some(plate.blur_passes), ..SlicingOverride::default() });
        assert_eq!(app.session.undo_depth(), depth + 1);
        assert_eq!(app.session.print_config().settings.slicing, plate, "the Slicing tab keeps its value");
        let marks = frame(&ctx, &mut app, vec![]);
        assert_eq!(icons(&marks, &tip).len(), ROWS - 1);
        let back = icons(&marks, i18n::tr("printing.object.use_plate"));
        assert_eq!(back.len(), 1);
        click(&ctx, &mut app, back[0]);
        assert!(app.session.scene.model(a).unwrap().slicing.is_empty());
        assert_eq!(app.session.undo_depth(), depth + 2);
    }

    #[test]
    fn the_anti_aliasing_icon_takes_both_its_settings() {
        let (mut app, [a, _]) = app_with_two_cubes();
        app.run("model.select", json!({ "ids": [a] }));
        let ctx = egui::Context::default();
        frame(&ctx, &mut app, vec![]);
        let marks = frame(&ctx, &mut app, vec![]);
        let first = icons(&marks, &override_tip(&app, a, 1))[0];
        click(&ctx, &mut app, first);
        assert_eq!(app.session.scene.model(a).unwrap().slicing.keys().collect::<Vec<_>>(), ["anti_aliasing", "exact"]);
    }

    #[test]
    fn the_model_icons_are_dimmed_without_one_selected_model() {
        let (mut app, [a, b]) = app_with_two_cubes();
        let ctx = egui::Context::default();
        for selected in [json!([]), json!([a, b])] {
            app.run("model.select", json!({ "ids": selected }));
            frame(&ctx, &mut app, vec![]);
            let marks = frame(&ctx, &mut app, vec![]);
            let dimmed = icons(&marks, i18n::tr("reason.select_one_model"));
            assert_eq!(dimmed.len(), ROWS, "{selected}");
            let depth = app.session.undo_depth();
            click(&ctx, &mut app, dimmed[2]);
            assert_eq!(app.session.undo_depth(), depth);
            assert!(app.session.scene.models().iter().all(|m| m.slicing.is_empty()));
        }
    }

    #[test]
    fn the_models_column_sets_only_what_it_changed() {
        let (app, _) = app_with_two_cubes();
        let plate = app.session.print_config().clone();
        let own = SlicingOverride { blur_passes: Some(3), ..SlicingOverride::default() };
        let mut overrides = Overrides::new(&plate, Some((own, "cube (#1)".into())));
        assert_eq!(overrides.edits(&plate.settings.slicing), None);
        assert_eq!(overrides.object.settings.slicing.blur_passes, 3);
        overrides.object.settings.slicing.blur_passes = 5;
        assert_eq!(overrides.edits(&plate.settings.slicing), Some(json!({ "set": { "blur_passes": 5 }, "clear": [] })));
        overrides.object.settings.slicing.blur_passes = 3;
        overrides.cleared = SLICING_KEYS.to_vec();
        assert_eq!(overrides.edits(&plate.settings.slicing), Some(json!({ "set": {}, "clear": SLICING_KEYS })));
        // Without one selected model there is no model to edit.
        assert_eq!(Overrides::new(&plate, None).edits(&plate.settings.slicing), None);
    }

    #[test]
    fn an_edit_sets_only_what_changed_as_one_step_and_clearing_gives_the_tabs_back() {
        let (mut app, [a, _]) = app_with_two_cubes();
        app.run("model.select", json!({ "ids": [a] }));
        let plate = app.session.print_config().settings.slicing;
        let mut after = plate;
        after.blur_passes = 3;
        after.exact = true;
        let set = changes(&plate, &after);
        assert_eq!(Value::Object(set.clone()), json!({ "blur_passes": 3, "exact": true }));
        let depth = app.session.undo_depth();
        app.run("model.slicing", json!({ "ids": [a], "set": set, "clear": [] }));
        assert_eq!(app.session.undo_depth(), depth + 1);
        let own = app.session.scene.model(a).unwrap().slicing;
        assert_eq!(own, SlicingOverride { blur_passes: Some(3), exact: Some(true), ..SlicingOverride::default() });
        assert!(changes(&after, &after).is_empty());
        app.run("model.slicing", json!({ "ids": [a], "clear": ["blur_passes"] }));
        assert_eq!(app.session.scene.model(a).unwrap().slicing.keys().collect::<Vec<_>>(), ["exact"]);
        // Shown with the model's own settings, every tab makes no edit of its own.
        let ctx = egui::Context::default();
        let depth = app.session.undo_depth();
        for tab in 0..print_settings::TABS.len() {
            app.print_tab = tab;
            frame(&ctx, &mut app, vec![]);
            frame(&ctx, &mut app, vec![]);
        }
        assert_eq!(app.session.undo_depth(), depth);
    }

    #[test]
    fn every_word_is_in_the_catalog() {
        for id in [
            "printing.object.title",
            "printing.object.override",
            "printing.object.clear_all",
            "printing.object.clear_all.help",
            "printing.object.hint",
            "printing.object.use_plate",
            "printing.state.on",
            "printing.state.off",
            "reason.select_one_model",
        ] {
            assert!(i18n::has(id), "{id}");
        }
    }
}
