//! The object settings card, shown in Object edition while no Move, Rotate or Scale tool or label
//! card is open (that card takes its place): the lift height every lifted model sits at, whether the
//! selected models are lifted, and whether imports are. The height is scene state, so changing
//! it is an undo step; `ResinApp::run` keeps it in the preferences.

use resin_engine::LIFT_RANGE;
use serde_json::json;

use crate::theme::Tokens;
use crate::theme::metrics::FORM_CARD_WIDTH;
use crate::ui_kit::Tip as _;
use crate::ui_kit::{self, Buttons, Card};
use crate::{EditMode, ResinApp, i18n};

pub(crate) const CARD_ID: &str = "object_settings";

pub fn panel(app: &mut ResinApp, ctx: &egui::Context) {
    if app.mode != EditMode::Object || app.tool.is_some() {
        return;
    }
    let t = Tokens::for_dark(ctx.global_style().visuals.dark_mode);
    let at = crate::models_card::beside(app);
    let scene = &app.session.scene;
    let before = scene.lift_height();
    let mut height = before;
    let (selected, lifted) =
        scene.models().iter().filter(|m| scene.selected_models.contains(&m.id)).fold((0, 0), |(n, l), m| (n + 1, l + usize::from(m.lifted)));
    let mixed = lifted > 0 && lifted < selected;
    let mut lift_selection = selected > 0 && lifted == selected;
    let mut toggled = false;
    let mut on_import = app.prefs.lift_on_import;
    let mut arrange_on_import = app.prefs.arrange_on_import;
    let card = Card {
        id: egui::Id::unique(CARD_ID),
        title: i18n::tr("models.settings.title"),
        icon: "move",
        at,
        bounds: app.viewport_rect,
        width: FORM_CARD_WIDTH,
        buttons: Buttons::None,
    };
    card.show(ctx, &t, |ui| {
        ui_kit::row(ui, &t, i18n::tr("models.lift_height"), |ui| {
            ui_kit::number_field(ui, &mut height, LIFT_RANGE, 0.1, " mm", 2).tip(i18n::tr("models.lift_height.help"));
        });
        ui.add_enabled_ui(selected > 0, |ui| {
            let help = if selected > 0 { i18n::tr("models.lift_selection.help") } else { i18n::tr("reason.select_model") };
            toggled = ui_kit::mixed_check_row(ui, &t, i18n::tr("models.lift_selection"), help, &mut lift_selection, mixed).clicked();
        });
        ui_kit::check_row(ui, &t, i18n::tr("prefs.lift_on_import"), i18n::tr("prefs.lift_on_import.help"), &mut on_import);
        ui_kit::check_row(ui, &t, i18n::tr("prefs.arrange_on_import"), i18n::tr("prefs.arrange_on_import.help"), &mut arrange_on_import);
        ui_kit::hint(ui, &t, i18n::tr("models.lift_hint"));
    });
    app.prefs.lift_on_import = on_import;
    app.prefs.arrange_on_import = arrange_on_import;
    if height != before {
        // A dragged or typed height is one step: the app closes it once the gesture is over.
        app.session.begin_step();
        app.run("scene.lift_height", json!({ "height": height }));
    }
    if toggled {
        // A mixed box shows clear underneath, so a click ticks it: every selected model gets lifted.
        app.run("model.lift", json!({ "lifted": lift_selection }));
    }
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, Rect, vec2};
    use serde_json::json;

    use super::{CARD_ID, panel};
    use crate::prefs::Prefs;
    use crate::{EditMode, ResinApp, transform};

    /// The app on `prefs` with a 10 mm cube imported as the app imports, from 0 to 10 in Z.
    fn app_with_a_cube(prefs: Prefs) -> (ResinApp, u64) {
        let dir = std::env::temp_dir().join(format!("resin-ui-lift-{}-{:?}", std::process::id(), std::thread::current().id()));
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
        let mut app = ResinApp::build(prefs, &[]);
        app.import(&path);
        std::fs::remove_dir_all(dir).ok();
        let id = app.session.scene.models()[0].id;
        (app, id)
    }

    fn bottom(app: &ResinApp) -> f64 {
        app.session.scene.models()[0].bounds.min.z
    }

    fn frame(ctx: &egui::Context, app: &mut ResinApp) {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| panel(app, ui.ctx()));
        out.textures_delta.clear();
    }

    fn shown(ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.id == egui::Id::unique(CARD_ID)))
    }

    #[test]
    fn imports_are_lifted_unless_the_preference_is_off() {
        let (app, _) = app_with_a_cube(Prefs::default());
        assert_eq!(bottom(&app), resin_engine::DEFAULT_LIFT_HEIGHT);
        let (app, _) = app_with_a_cube(Prefs { lift_on_import: false, ..Prefs::default() });
        assert_eq!(bottom(&app), 0.0, "off, a model stays where the file puts it, as before lifting");
    }

    #[test]
    fn imports_are_arranged_unless_the_preference_is_off() {
        let (app, _) = app_with_a_cube(Prefs::default());
        let c = app.session.scene.models()[0].bounds.center();
        assert!(c.x.abs() < 1e-6 && c.y.abs() < 1e-6, "on the plate's centre: {c:?}");
        let (app, _) = app_with_a_cube(Prefs { arrange_on_import: false, ..Prefs::default() });
        let b = app.session.scene.models()[0].bounds;
        assert_eq!((b.min.x, b.min.y, b.max.x, b.max.y), (0.0, 0.0, 10.0, 10.0), "off, it stays where the file puts it");
    }

    #[test]
    fn the_stored_height_is_used_and_kept() {
        let (mut app, _) = app_with_a_cube(Prefs { lift_height: 2.0, ..Prefs::default() });
        assert_eq!(bottom(&app), 2.0);
        app.run("scene.lift_height", json!({ "height": 7.5 }));
        assert_eq!((bottom(&app), app.prefs.lift_height), (7.5, 7.5));
        app.step_history(false);
        assert_eq!((bottom(&app), app.prefs.lift_height), (2.0, 2.0));
    }

    #[test]
    fn cancelling_a_move_gives_the_lift_back() {
        let (mut app, id) = app_with_a_cube(Prefs::default());
        app.run("model.select", json!({ "ids": [id] }));
        transform::open(&mut app, transform::Op::Move);
        let z = app.session.scene.models()[0].placement.position.z;
        app.run("model.place", json!({ "models": [{ "id": id, "position": [0, 0, z + 3.0] }] }));
        assert!(!app.session.scene.models()[0].lifted);
        transform::cancel(&mut app);
        assert!(app.session.scene.models()[0].lifted);
        assert_eq!(bottom(&app), resin_engine::DEFAULT_LIFT_HEIGHT);
    }

    /// A gizmo drag rebuilds from where it began every frame: a turn or a scale held on a snap
    /// must not read as a move in Z and let the model go.
    #[test]
    fn a_gizmo_drag_keeps_the_lift() {
        use crate::gizmo::{Change, Drag, Handle};
        let (mut app, id) = app_with_a_cube(Prefs::default());
        app.run("model.select", json!({ "ids": [id] }));
        let changes = [
            (transform::Op::Rotate, Handle::Ring(0), Change::Rotate { axis: 0, angle: std::f64::consts::FRAC_PI_4 }),
            (transform::Op::Scale, Handle::Ball, Change::Scale { axis: None, factor: 2.0 }),
        ];
        for (op, handle, change) in changes {
            transform::open(&mut app, op);
            for (started, done) in [(true, false), (false, false), (false, true)] {
                transform::drag(&mut app, Drag { handle, change, started, done });
                assert!(app.session.scene.models()[0].lifted, "{op:?}");
                assert!((bottom(&app) - resin_engine::DEFAULT_LIFT_HEIGHT).abs() < 1e-9, "{op:?}: {}", bottom(&app));
            }
        }
        transform::open(&mut app, transform::Op::Move);
        let up = Change::Translate(resin_engine::geom::Vec3::new(0.0, 0.0, 3.0));
        transform::drag(&mut app, Drag { handle: Handle::Axis(2), change: up, started: true, done: true });
        assert!(!app.session.scene.models()[0].lifted);
    }

    /// One frame of the app's keys, the keys pressed and `text` typed.
    fn type_in(ctx: &egui::Context, app: &mut ResinApp, keys: &[egui::Key], text: &str) {
        // Released too: egui reads a second press of a key still down as a repeat.
        let mut events: Vec<egui::Event> = [true, false]
            .into_iter()
            .flat_map(|pressed| {
                keys.iter().map(move |&key| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE })
            })
            .collect();
        if !text.is_empty() {
            events.push(egui::Event::Text(text.into()));
        }
        let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| app.keys(ui.ctx()));
        out.textures_delta.clear();
    }

    fn placement(app: &ResinApp) -> resin_engine::geom::Placement {
        app.session.scene.models()[0].placement
    }

    #[test]
    fn a_typed_move_is_one_step_and_enter_puts_the_tool_away() {
        use egui::Key;
        let (mut app, id) = app_with_a_cube(Prefs::default());
        app.run("model.select", json!({ "ids": [id] }));
        let (p0, depth) = (placement(&app), app.session.undo_depth());
        let ctx = egui::Context::default();
        type_in(&ctx, &mut app, &[Key::T], "t");
        type_in(&ctx, &mut app, &[], "5");
        assert_eq!(placement(&app), p0, "no axis yet: nothing moves");
        type_in(&ctx, &mut app, &[Key::X], "x");
        assert!((placement(&app).position.x - p0.position.x - 5.0).abs() < 1e-9, "live");
        type_in(&ctx, &mut app, &[], "0");
        type_in(&ctx, &mut app, &[Key::Enter], "");
        assert!(app.tool.is_none());
        assert!(!app.session.step_open());
        let p = placement(&app);
        assert!((p.position.x - p0.position.x - 50.0).abs() < 1e-9 && p.position.y == p0.position.y, "{p:?}");
        assert!(app.session.scene.models()[0].lifted, "a move across the plate keeps the lift");
        assert_eq!(app.session.undo_depth(), depth + 1);
        app.step_history(false);
        assert_eq!(placement(&app), p0);
    }

    #[test]
    fn escape_puts_a_typed_amount_back_and_keeps_the_tool() {
        use egui::Key;
        let (mut app, id) = app_with_a_cube(Prefs::default());
        app.run("model.select", json!({ "ids": [id] }));
        let (p0, depth) = (placement(&app), app.session.undo_depth());
        let ctx = egui::Context::default();
        type_in(&ctx, &mut app, &[Key::T], "t");
        type_in(&ctx, &mut app, &[Key::Z], "z");
        type_in(&ctx, &mut app, &[], "12");
        assert_ne!(placement(&app), p0);
        type_in(&ctx, &mut app, &[Key::Escape], "");
        assert_eq!(placement(&app), p0);
        assert!(app.session.scene.models()[0].lifted);
        assert!(app.tool.is_some() && !transform::typing(&app));
        assert_eq!(app.session.undo_depth(), depth);
    }

    #[test]
    fn typed_turns_and_scales() {
        use egui::Key;
        let (mut app, id) = app_with_a_cube(Prefs::default());
        app.run("model.select", json!({ "ids": [id] }));
        let ctx = egui::Context::default();
        type_in(&ctx, &mut app, &[Key::R], "r");
        type_in(&ctx, &mut app, &[], "90");
        type_in(&ctx, &mut app, &[Key::Enter], "");
        let r = placement(&app).rotation;
        assert!(r.x.abs() < 1e-6 && r.y.abs() < 1e-6 && (r.z - 90.0).abs() < 1e-6, "about Z without an axis: {r:?}");
        // The Uniform box is ticked by default: a typed axis scales that axis alone all the same.
        type_in(&ctx, &mut app, &[Key::S], "s");
        type_in(&ctx, &mut app, &[Key::X], "x");
        type_in(&ctx, &mut app, &[], "2");
        type_in(&ctx, &mut app, &[Key::Enter], "");
        let k = placement(&app).scale;
        assert_eq!((k.x, k.y, k.z), (2.0, 1.0, 1.0));
        type_in(&ctx, &mut app, &[Key::S], "s");
        type_in(&ctx, &mut app, &[], "0,5");
        type_in(&ctx, &mut app, &[Key::Enter], "");
        let k = placement(&app).scale;
        assert_eq!((k.x, k.y, k.z), (1.0, 0.5, 0.5), "a decimal comma reads as a point");
    }

    #[test]
    fn typed_negative_turns() {
        use egui::Key;
        let ctx = egui::Context::default();
        for (axis, dir) in [(None, 2), (Some(Key::X), 0), (Some(Key::Y), 1), (Some(Key::Z), 2)] {
            for start in [[0.0, 0.0, 0.0], [30.0, 20.0, 10.0], [90.0, 0.0, 0.0], [0.0, 90.0, 0.0]] {
                let (mut app, id) = app_with_a_cube(Prefs::default());
                app.run("model.select", json!({ "ids": [id] }));
                app.run("model.place", json!({ "models": [{ "id": id, "rotation": start }] }));
                type_in(&ctx, &mut app, &[Key::R], "r");
                if let Some(axis) = axis {
                    type_in(&ctx, &mut app, &[axis], "");
                }
                // Shift and the keypad's minus type U+2212 on the French "oss" layout.
                let minus = if start[0] == 0.0 { "\u{2212}" } else { "-" };
                for (key, text) in [(Key::Minus, minus), (Key::Num9, "9"), (Key::Num0, "0")] {
                    type_in(&ctx, &mut app, &[key], text);
                }
                type_in(&ctx, &mut app, &[Key::Enter], "");
                let axes = [resin_engine::geom::Vec3::X, resin_engine::geom::Vec3::Y, resin_engine::geom::Vec3::Z];
                let turn = resin_engine::geom::Affine3::rotation_about(axes[dir], -std::f64::consts::FRAC_PI_2);
                let want = resin_engine::geom::Affine3::rotation_xyz(start.into()).then(&turn);
                let got = resin_engine::geom::Affine3::rotation_xyz(placement(&app).rotation);
                for v in axes {
                    let (w, g) = (want.vector(v), got.vector(v));
                    assert!((w - g).len() < 1e-6, "{axis:?} from {start:?}: {w:?}, got {g:?} ({:?})", placement(&app).rotation);
                }
            }
        }
    }

    /// Keys struck during one slow frame arrive together: each is read in the order it was struck.
    #[test]
    fn typing_faster_than_the_frames_keeps_the_order() {
        use egui::Key;
        let typed = |strokes: &[(Key, &str)]| {
            let (mut app, id) = app_with_a_cube(Prefs::default());
            app.run("model.select", json!({ "ids": [id] }));
            let mut events = Vec::new();
            for &(key, text) in strokes {
                events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
                if !text.is_empty() {
                    events.push(egui::Event::Text(text.into()));
                }
                events.push(egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE });
            }
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| app.keys(ui.ctx()));
            out.textures_delta.clear();
            assert!(app.tool.is_none(), "Enter puts the tool away: {strokes:?}");
            placement(&app).rotation.z
        };
        let (r, minus, nine, zero, enter) = ((Key::R, "r"), (Key::Minus, "-"), (Key::Num9, "9"), (Key::Num0, "0"), (Key::Enter, ""));
        let z = typed(&[r, minus, nine, zero, enter]);
        assert!((z + 90.0).abs() < 1e-6, "R - 9 0: {z}");
        let z = typed(&[r, minus, nine, nine, (Key::Backspace, ""), zero, enter]);
        assert!((z + 90.0).abs() < 1e-6, "a digit taken back: {z}");
    }

    /// A stroke's text is read before its key: the digit that opens a tool is not its amount.
    #[test]
    fn a_digit_bound_to_a_tool_is_not_typed_in_it() {
        let (mut app, id) = app_with_a_cube(Prefs::default());
        app.run("model.select", json!({ "ids": [id] }));
        app.prefs.shortcuts.0.insert("object.rotate".into(), vec!["1".into()]);
        let key = egui::Event::Key { key: egui::Key::Num1, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        let events = vec![key, egui::Event::Text("1".into())];
        let mut out = egui::Context::default().run_ui(egui::RawInput { events, ..Default::default() }, |ui| app.keys(ui.ctx()));
        out.textures_delta.clear();
        assert!(app.tool.is_some() && !transform::typing(&app));
    }

    #[test]
    fn hostile_typing_never_panics_or_moves_wildly() {
        use egui::Key;
        let (mut app, id) = app_with_a_cube(Prefs::default());
        app.run("model.select", json!({ "ids": [id] }));
        let ctx = egui::Context::default();
        for (op, text) in [(Key::T, "--1..2.-é9999999999999999999"), (Key::R, "1e999"), (Key::S, "-0"), (Key::S, "...")] {
            let p0 = placement(&app);
            type_in(&ctx, &mut app, &[op], "");
            type_in(&ctx, &mut app, &[Key::Y], "y");
            type_in(&ctx, &mut app, &[Key::Backspace, Key::Backspace], text);
            let p = placement(&app);
            assert!(p.position.x.is_finite() && p.rotation.z.is_finite() && p.scale.y > 0.0, "{text}: {p:?}");
            type_in(&ctx, &mut app, &[Key::Escape], "");
            assert_eq!(placement(&app), p0, "{text}");
        }
    }

    #[test]
    fn the_card_shows_in_object_edition_without_a_tool() {
        let (mut app, id) = app_with_a_cube(Prefs::default());
        let ctx = egui::Context::default();
        frame(&ctx, &mut app);
        assert!(shown(&ctx));
        app.run("model.select", json!({ "ids": [id] }));
        transform::open(&mut app, transform::Op::Rotate);
        frame(&ctx, &mut app);
        assert!(!shown(&ctx), "the tool's card takes its place");
        app.tool = None;
        app.set_mode(EditMode::Support);
        frame(&ctx, &mut app);
        assert!(!shown(&ctx));
    }
}
