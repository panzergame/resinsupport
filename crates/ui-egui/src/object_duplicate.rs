//! Duplicate several times (Ctrl+Shift+D in Object edition): a card with how many copies of each
//! selected model to add, and whether to rearrange the whole plate to make room for them. The
//! selection may change while it is open. Enter (OK) runs `model.duplicate.many`, one step; Esc,
//! Cancel or a mode change puts the card away, the scene and the undo history untouched. The
//! settings are kept in the preferences.

use egui::vec2;
use resin_engine::MAX_COPIES;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::theme::Tokens;
use crate::theme::metrics::{FORM_CARD_WIDTH, SPACE_12};
use crate::ui_kit::Tip as _;
use crate::ui_kit::{self, Action, Buttons, Card};
use crate::{ActiveTool, EditMode, ResinApp, i18n};

/// What the card keeps from one use to the next, as the preferences store it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DuplicateSettings {
    /// Copies of each selected model.
    pub count: usize,
    /// Arrange the other models afresh with the copies.
    pub rearrange: bool,
}

impl Default for DuplicateSettings {
    fn default() -> Self {
        DuplicateSettings { count: 2, rearrange: false }
    }
}

impl DuplicateSettings {
    /// Take the stored settings, a count out of range keeping its default; that one, by name.
    pub fn restore(&mut self, s: &DuplicateSettings) -> Vec<&'static str> {
        self.rearrange = s.rearrange;
        if (1..=MAX_COPIES).contains(&s.count) {
            self.count = s.count;
            Vec::new()
        } else {
            vec!["count"]
        }
    }
}

/// Open the card, in Object edition with a model selected.
pub fn open(app: &mut ResinApp) {
    if app.mode != EditMode::Object {
        app.status = Some((i18n::format("tool.needs_object_edition", &[("tool", &i18n::tr("tool.duplicate"))]), true));
        return;
    }
    if app.session.scene.selected_models.is_empty() {
        app.status = Some((i18n::tr("reason.select_model").into(), true));
        return;
    }
    app.status = None;
    app.tool = Some(ActiveTool::Duplicate);
}

/// Whether the card is the tool open.
pub(crate) fn is_open(app: &ResinApp) -> bool {
    matches!(app.tool, Some(ActiveTool::Duplicate))
}

pub fn card(app: &mut ResinApp, ctx: &egui::Context) {
    if !is_open(app) {
        return;
    }
    let t = Tokens::for_dark(ctx.global_style().visuals.dark_mode);
    let selected = app.session.scene.selected_models.len();
    let mut settings = app.duplicate.clone();
    // Enter reads the count after the field took what was typed; the button waits for the next frame.
    let fits = |count: usize| selected > 0 && selected.saturating_mul(count) <= MAX_COPIES;
    let card = Card {
        id: egui::Id::unique("object_duplicate"),
        title: i18n::tr("tool.duplicate"),
        icon: "copy",
        at: egui::Pos2::ZERO,
        bounds: app.viewport_rect,
        width: FORM_CARD_WIDTH,
        buttons: Buttons::OkCancel { ok_enabled: fits(settings.count) },
    };
    let action = card.show_placed(ctx, &t, egui::Align2::RIGHT_TOP, vec2(-SPACE_12, SPACE_12), |ui| {
        ui_kit::row(ui, &t, i18n::tr("tool.duplicate.count"), |ui| {
            ui_kit::number_field(ui, &mut settings.count, 1..=MAX_COPIES, 0.1, "", 0).tip(i18n::tr("tool.duplicate.count_tip"));
        });
        ui_kit::check_row(ui, &t, i18n::tr("tool.duplicate.rearrange"), i18n::tr("tool.duplicate.rearrange_tip"), &mut settings.rearrange);
        let copies = selected.saturating_mul(settings.count);
        if selected == 0 {
            ui_kit::hint(ui, &t, i18n::tr("tool.duplicate.select"));
        } else if fits(settings.count) {
            ui_kit::hint(ui, &t, &i18n::count("tool.duplicate.adds", copies, &[]));
        } else {
            let msg = i18n::format("tool.duplicate.too_many", &[("n", &copies), ("max", &MAX_COPIES)]);
            ui_kit::status_line(ui, &t, &msg, ui_kit::StatusTone::Warning);
        }
    });
    app.duplicate = settings;
    match action {
        Action::Ok if fits(app.duplicate.count) => make(app),
        Action::Cancel => app.tool = None,
        Action::Ok | Action::Reset | Action::Fold | Action::None => {}
    }
}

/// Run `model.duplicate.many` on the selected models, and put the card away.
fn make(app: &mut ResinApp) {
    let params = json!({ "count": app.duplicate.count, "rearrange": app.duplicate.rearrange });
    if let Some(v) = app.run("model.duplicate.many", params) {
        let n = v["ids"].as_array().map_or(0, Vec::len);
        let beside = v["beside"].as_array().map_or(0, Vec::len);
        let id = match (beside, app.duplicate.rearrange) {
            (0, _) => "status.duplicated_models",
            (_, false) => "status.duplicated_models_beside",
            // Not only copies: any model of the plate may have gone beside it.
            (_, true) => "status.duplicated_models_rearranged",
        };
        app.status = Some((i18n::count(id, n, &[("beside", &beside)]), false));
        app.tool = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;
    use egui::{Event, Key, Modifiers, Pos2, Rect};

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    /// The card's keys pressed and let go: held, a second press would only repeat the first.
    fn chord() -> Vec<Event> {
        let modifiers = Modifiers::COMMAND | Modifiers::CTRL | Modifiers::SHIFT;
        vec![key(Key::D, modifiers), Event::Key { key: Key::D, physical_key: None, pressed: false, repeat: false, modifiers }]
    }

    /// The keys open the card, Enter adds the copies in one step and Esc adds none; without a
    /// selection it does not open, and too many copies are not made.
    #[test]
    fn the_card_adds_the_copies_it_says_in_one_step() {
        let dir = std::env::temp_dir().join(format!("resin-ui-duplicate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tile.stl");
        let text = "solid p\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 5\nendloop\nendfacet\nendsolid p\n";
        std::fs::write(&path, text).unwrap();
        let mut app = ResinApp::build(Prefs::default(), &[]);
        let m = app.run("file.import_stl", json!({ "path": path, "fit": false })).unwrap()["id"].as_u64().unwrap();
        std::fs::remove_dir_all(dir).ok();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        app.viewport_rect = Some(rect);
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut frame = |app: &mut ResinApp, events: Vec<Event>| {
            time += 0.5;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), time: Some(time), events, ..Default::default() }, |ui| {
                app.keys(ui.ctx());
                card(app, ui.ctx());
            });
            out.textures_delta.clear();
        };
        let models = |app: &ResinApp| app.session.scene.models().len();

        app.run("model.select", json!({ "ids": [] }));
        frame(&mut app, chord());
        assert!(!is_open(&app), "nothing selected");
        app.run("model.select", json!({ "ids": [m] }));
        let depth = app.session.undo_depth();
        frame(&mut app, chord());
        assert!(is_open(&app));
        assert_eq!(models(&app), 1, "opening copies nothing");
        frame(&mut app, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!is_open(&app));
        assert_eq!((models(&app), app.session.undo_depth()), (1, depth));

        frame(&mut app, chord());
        app.duplicate = DuplicateSettings { count: 3, rearrange: true };
        frame(&mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(!is_open(&app));
        assert_eq!((models(&app), app.session.undo_depth()), (4, depth + 1));

        // The three copies are selected: the most copies of each would be three times too many.
        frame(&mut app, chord());
        app.duplicate.count = MAX_COPIES;
        frame(&mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(is_open(&app));
        assert_eq!(models(&app), 4);
        app.set_mode(EditMode::Support);
        assert!(!is_open(&app));
    }
}
