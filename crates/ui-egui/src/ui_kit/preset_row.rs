//! A card's Preset row, for every kind of preset ([`resin_engine::PresetKind`]): a drop-down of
//! the user's presets (and None, for a kind that can follow none), then the kind's bundled ones
//! under a caption, read-only, then Duplicate (the copy icon) and Delete (the delete icon). The
//! list scrolls to the preset followed as it opens. While the user has no preset of the kind, Create preset (the
//! plus icon) takes the row's place, naming the first one, which the card makes from the kind's
//! built-in settings; a card shows nothing else of the kind's settings until then. A double click on the drop-down renames the preset
//! followed in place; Duplicate and Create preset name a new preset in the same place, from what
//! is shown. Enter or a click elsewhere commits a name that is free, Esc leaves it. Delete asks
//! first.
//!
//! The row knows names only, never settings or commands: it returns a [`PresetAction`] for the
//! card to run as its kind's command (`<area>.preset.save`, …). Its state is per row, not per
//! kind ([`PresetRows`]), so two cards showing one kind's presets at once never share a name
//! being typed or a confirmation.

use std::collections::HashMap;

use egui::{Rect, Ui, vec2};
use resin_engine::geom::{MAX_PRESET_NAME, same_preset_name};

use super::fields::{dropdown_item, dropdown_menu, text_input};
use super::{Action, Confirm, StatusTone, hint, icon_button, icon_label_button, menu_separator, row, status_line};
use crate::i18n;
use crate::theme::Tokens;
use crate::theme::metrics::{CONTROL_HEIGHT, SPACE_4};

/// What the user did with a preset row, for the card to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetAction {
    /// Follow this preset, or none.
    Pick(Option<String>),
    /// A new preset of what is shown, called this, followed from now on.
    Save(String),
    /// The first preset of the kind, called this, of its built-in settings, followed from now on.
    Create(String),
    Rename {
        from: String,
        to: String,
    },
    /// Confirmed.
    Delete(String),
}

/// One row's state between frames: the name being typed, the delete being confirmed.
#[derive(Clone, Debug, Default)]
pub struct PresetRowState {
    editing: Option<Editing>,
    confirm_delete: Option<String>,
    /// Where the drop-down, or Create preset, was last drawn (tests click round it).
    pub(crate) combo: Option<Rect>,
    /// Whether the drop-down's list was open last frame: it scrolls to the preset followed as it
    /// opens.
    list_open: bool,
}

#[derive(Clone, Debug)]
struct Editing {
    /// The preset being renamed; `None` names a new one.
    from: Option<String>,
    /// Named from Create preset: the first of the kind.
    create: bool,
    name: String,
    /// Just opened: focus the field and select its text.
    fresh: bool,
}

impl PresetRowState {
    /// Whether a name is being typed.
    pub fn editing(&self) -> bool {
        self.editing.is_some()
    }

    /// Whether a delete waits for confirmation.
    pub fn confirming(&self) -> bool {
        self.confirm_delete.is_some()
    }
}

/// Every preset row's state, by row (`"label"`, later `"slicing.tab"` and `"slicing.model"`).
#[derive(Debug, Default)]
pub struct PresetRows(HashMap<&'static str, PresetRowState>);

impl PresetRows {
    pub fn state(&mut self, row: &'static str) -> &mut PresetRowState {
        self.0.entry(row).or_default()
    }

    pub fn get(&self, row: &'static str) -> Option<&PresetRowState> {
        self.0.get(row)
    }

    /// Forget a row's name being typed and confirmation: its card closed.
    pub fn close(&mut self, row: &'static str) {
        self.0.remove(row);
    }
}

pub struct PresetRow<'a> {
    /// The row's own id, unique among rows shown together: its state's key and widget ids.
    pub row: &'static str,
    /// The row's label ("Preset").
    pub label: &'a str,
    /// What the kind's presets hold, on hovering the drop-down.
    pub tip: &'a str,
    /// The presets' names, as the library sorts them.
    pub names: &'a [String],
    /// The kind's bundled presets' names, listed after the user's under `bundled_caption`: picked
    /// and duplicated, never renamed or deleted.
    pub bundled: &'a [String],
    pub bundled_caption: &'a str,
    /// The name the card's target follows, whether or not it is in `names`.
    pub followed: Option<&'a str>,
    /// Whether the drop-down offers None: false for a kind something always follows (the
    /// printer, by its name).
    pub none: bool,
}

impl PresetRow<'_> {
    pub fn show(self, ui: &mut Ui, t: &Tokens, state: &mut PresetRowState) -> Option<PresetAction> {
        let own = self.followed.and_then(|f| self.names.iter().find(|n| same_preset_name(n, f)));
        let bundled = self.followed.and_then(|f| self.bundled.iter().find(|n| same_preset_name(n, f))).filter(|_| own.is_none());
        let known = own.or(bundled);
        let mut action = None;
        let mut taken = false;
        let empty = self.names.is_empty() && self.bundled.is_empty();
        row(ui, t, self.label, |ui| {
            ui.spacing_mut().item_spacing.x = SPACE_4;
            let width = if empty { ui.available_width() } else { (ui.available_width() - 2.0 * (CONTROL_HEIGHT + SPACE_4)).max(CONTROL_HEIGHT) };
            if empty && state.editing.is_none() {
                let create = icon_label_button(ui, t, "plus", i18n::tr("ui.preset.create"), width);
                state.combo = Some(create.rect);
                if create.on_hover_text(format!("{}\n{}", self.tip, i18n::tr("ui.preset.create_tip"))).clicked() {
                    state.editing = Some(Editing { from: None, create: true, name: self.followed.unwrap_or_default().to_string(), fresh: true });
                }
                return;
            }
            match state.editing.take() {
                Some(mut editing) => {
                    let (done, is_taken) = self.name_field(ui, t, width, &mut editing, &mut action);
                    taken = is_taken;
                    if !done {
                        state.editing = Some(editing);
                    }
                }
                None => {
                    let combo = self.combo(ui, t, width, known, bundled.is_some(), !state.list_open, &mut action);
                    state.combo = Some(combo.rect);
                    state.list_open = egui::Popup::is_id_open(ui.ctx(), combo.id.with("popup"));
                    if let Some(name) = own.filter(|_| combo.double_clicked()) {
                        egui::Popup::close_id(ui.ctx(), combo.id.with("popup"));
                        state.editing = Some(Editing { from: Some(name.clone()), create: false, name: name.clone(), fresh: true });
                        action = None;
                    }
                }
            }
            let (duplicate_tip, suggested) = match (known, self.followed) {
                (Some(name), _) => (i18n::tr("ui.preset.duplicate_tip"), self.free_copy_name(name)),
                (None, Some(missing)) => (i18n::tr("ui.preset.restore_tip"), missing.to_string()),
                (None, None) => (i18n::tr("ui.preset.save_tip"), String::new()),
            };
            if empty {
                return;
            }
            if icon_button(ui, t, "copy", duplicate_tip, true).clicked() {
                state.editing = Some(Editing { from: None, create: false, name: suggested, fresh: true });
            }
            let delete_tip = if bundled.is_some() { i18n::tr("ui.preset.bundled_delete_tip") } else { i18n::tr("ui.preset.delete_tip") };
            if icon_button(ui, t, "delete", delete_tip, own.is_some()).clicked() {
                state.confirm_delete = own.cloned();
            }
        });
        if taken {
            status_line(ui, t, i18n::tr("ui.preset.taken"), StatusTone::Warning);
        }
        if let Some(name) = state.confirm_delete.clone() {
            let message = i18n::format("ui.preset.delete_message", &[("name", &name)]);
            let confirm = Confirm {
                id: egui::Id::new(("preset_delete", self.row)),
                icon: "delete",
                title: i18n::tr("ui.preset.delete_title"),
                message: &message,
                ok: "ui.preset.delete_ok",
            };
            match confirm.show(ui.ctx(), t) {
                Action::Ok => {
                    state.confirm_delete = None;
                    action = Some(PresetAction::Delete(name));
                }
                Action::Cancel => state.confirm_delete = None,
                Action::Reset | Action::Fold | Action::None => {}
            }
        }
        action
    }

    /// `opening`: the list was shut last frame, so it scrolls to `known` if it opens now.
    #[allow(clippy::too_many_arguments)]
    fn combo(
        &self,
        ui: &mut Ui,
        t: &Tokens,
        width: f32,
        known: Option<&String>,
        known_bundled: bool,
        opening: bool,
        action: &mut Option<PresetAction>,
    ) -> egui::Response {
        let shown = match (known, self.followed) {
            (Some(name), _) => name.clone(),
            (None, Some(missing)) => i18n::format("ui.preset.missing", &[("name", &missing)]),
            (None, None) => i18n::tr("ui.preset.none").into(),
        };
        // Truncated to a child of its width: a long name shortens rather than pushing the icons
        // out of the card.
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let response = ui
            .allocate_ui_with_layout(vec2(width, CONTROL_HEIGHT), layout, |ui| {
                dropdown_menu(ui, t, ("preset_row", self.row), &shown, |ui| {
                    if self.none && dropdown_item(ui, self.followed.is_none(), i18n::tr("ui.preset.none")).clicked() {
                        *action = Some(PresetAction::Pick(None));
                    }
                    let mut item = |ui: &mut Ui, name: &String| {
                        let selected = known == Some(name);
                        let response = dropdown_item(ui, selected, name);
                        if selected && opening {
                            response.scroll_to_me(Some(egui::Align::Center));
                        }
                        if response.clicked() {
                            *action = Some(PresetAction::Pick(Some(name.clone())));
                        }
                    };
                    for name in self.names {
                        item(ui, name);
                    }
                    if !self.bundled.is_empty() {
                        if !self.names.is_empty() || self.none {
                            menu_separator(ui, t);
                        }
                        hint(ui, t, self.bundled_caption);
                        for name in self.bundled {
                            item(ui, name);
                        }
                    }
                })
            })
            .inner;
        let tip = match known {
            Some(_) if known_bundled => format!("{}\n{}", self.tip, i18n::tr("ui.preset.bundled_tip")),
            Some(_) => format!("{}\n{}", self.tip, i18n::tr("ui.preset.rename_hint")),
            None => self.tip.to_string(),
        };
        response.on_hover_text(tip)
    }

    /// The field naming a new preset or renaming one; whether it is done with, and whether the
    /// name is another preset's.
    fn name_field(&self, ui: &mut Ui, t: &Tokens, width: f32, editing: &mut Editing, action: &mut Option<PresetAction>) -> (bool, bool) {
        let id = egui::Id::new(("preset_row_name", self.row));
        let mut output = text_input(egui::TextEdit::singleline(&mut editing.name))
            .id(id)
            .char_limit(MAX_PRESET_NAME)
            .desired_width(width)
            .min_size(vec2(width, CONTROL_HEIGHT))
            .background_color(t.field)
            .show(ui);
        if editing.fresh {
            editing.fresh = false;
            output.response.request_focus();
            output.state.cursor.set_char_range(Some(egui::text::CCursorRange::select_all(&output.galley)));
            output.state.store(ui.ctx(), id);
        }
        let name = editing.name.trim().to_string();
        let taken = self.names.iter().any(|n| same_preset_name(n, &name) && !editing.from.as_deref().is_some_and(|f| same_preset_name(f, n)))
            || self.bundled.iter().any(|n| same_preset_name(n, &name));
        if !output.response.lost_focus() {
            return (false, taken);
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            return (true, false);
        }
        let entered = ui.input(|i| i.key_pressed(egui::Key::Enter));
        if name.is_empty() || taken {
            // Enter on a name that cannot be: keep typing. A click elsewhere: give up.
            if entered {
                output.response.request_focus();
            }
            return (!entered, taken && entered);
        }
        *action = match editing.from.clone() {
            Some(from) if from == name => None,
            Some(from) => Some(PresetAction::Rename { from, to: name }),
            None if editing.create => Some(PresetAction::Create(name)),
            None => Some(PresetAction::Save(name)),
        };
        (true, false)
    }

    /// "`name` copy", or "`name` copy 2" and on when that is taken, short enough to be a name.
    fn free_copy_name(&self, name: &str) -> String {
        let fit = |s: String| s.chars().take(MAX_PRESET_NAME).collect::<String>().trim_end().to_string();
        let base = i18n::format("ui.preset.copy_name", &[("name", &name)]);
        (1..=self.names.len() + self.bundled.len() + 1)
            .map(|i| if i == 1 { fit(base.clone()) } else { fit(format!("{base} {i}")) })
            .find(|c| !self.names.iter().chain(self.bundled).any(|n| same_preset_name(n, c)))
            .unwrap_or_else(|| fit(base))
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput};

    use super::*;

    fn key(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    fn click(at: Pos2) -> Vec<Event> {
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        vec![Event::PointerMoved(at), button(true), button(false)]
    }

    /// Two rows of one kind, drawn in one frame at `time`; what each returned.
    struct Two {
        ctx: egui::Context,
        rows: PresetRows,
        names: Vec<String>,
        bundled: Vec<String>,
        followed: [Option<String>; 2],
        time: f64,
    }

    impl Two {
        fn new() -> Two {
            let names = vec!["Alpha".to_string(), "Beta".to_string(), "Beta copy".to_string()];
            Two {
                ctx: egui::Context::default(),
                rows: PresetRows::default(),
                names,
                bundled: Vec::new(),
                followed: [Some("alpha".into()), None],
                time: 0.0,
            }
        }

        fn frame(&mut self, events: Vec<Event>) -> [Option<PresetAction>; 2] {
            self.time += 0.05;
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut got = [None, None];
            let t = Tokens::for_dark(false);
            let (names, bundled, followed, rows) = (&self.names, &self.bundled, &self.followed, &mut self.rows);
            let mut out = self.ctx.run_ui(raw, |ui| {
                ui.set_max_width(300.0);
                for (i, row) in ["a", "b"].into_iter().enumerate() {
                    let shown = PresetRow {
                        row,
                        label: "Preset",
                        tip: "tip",
                        names,
                        bundled,
                        bundled_caption: "Bundled",
                        followed: followed[i].as_deref(),
                        none: true,
                    };
                    got[i] = shown.show(ui, &t, rows.state(row));
                }
            });
            out.textures_delta.clear();
            got
        }

        fn combo(&self, row: &'static str) -> Pos2 {
            self.rows.get(row).and_then(|s| s.combo).map(|r| r.center()).unwrap()
        }

        fn editing(&self, row: &'static str) -> bool {
            self.rows.get(row).is_some_and(PresetRowState::editing)
        }
    }

    #[test]
    fn a_double_click_renames_in_place_and_enter_commits() {
        let mut two = Two::new();
        two.frame(vec![]);
        let at = two.combo("a");
        two.frame(click(at));
        two.frame(click(at));
        assert!(two.editing("a") && !two.editing("b"), "one row of the kind edits, the other does not");
        two.frame(vec![]);
        two.frame(vec![Event::Text("Gamma".into())]);
        let got = two.frame(vec![key(Key::Enter)]);
        assert_eq!(got[0], Some(PresetAction::Rename { from: "Alpha".into(), to: "Gamma".into() }), "the selected name is replaced");
        assert!(!two.editing("a"));
    }

    #[test]
    fn duplicate_suggests_a_free_name_and_esc_leaves_it() {
        let mut two = Two::new();
        two.followed = [Some("Beta".into()), None];
        two.frame(vec![]);
        two.rows.state("a").editing = Some(Editing {
            from: None,
            create: false,
            name: PresetRow {
                row: "a",
                label: "",
                tip: "",
                names: &two.names,
                bundled: &two.bundled,
                bundled_caption: "",
                followed: None,
                none: true,
            }
            .free_copy_name("Beta"),
            fresh: true,
        });
        assert_eq!(
            two.rows.state("a").editing.as_ref().map(|e| e.name.clone()),
            Some(format!("{} 2", i18n::format("ui.preset.copy_name", &[("name", &"Beta")])))
        );
        two.frame(vec![]);
        let got = two.frame(vec![key(Key::Enter)]);
        assert_eq!(got[0], Some(PresetAction::Save("Beta copy 2".into())));

        two.rows.state("a").editing = Some(Editing { from: None, create: false, name: "x".into(), fresh: true });
        two.frame(vec![]);
        let got = two.frame(vec![key(Key::Escape)]);
        assert_eq!((got[0].clone(), two.editing("a")), (None, false), "Esc: nothing saved");
    }

    /// A bundled preset followed: picked and duplicated, a copy name free of the bundled ones
    /// too, but a double click renames nothing and Delete is off.
    #[test]
    fn a_bundled_preset_is_duplicated_never_renamed() {
        let mut two = Two::new();
        two.bundled = vec!["Gamma".into(), "Gamma copy".into()];
        two.followed = [Some("gamma".into()), None];
        two.frame(vec![]);
        let at = two.combo("a");
        two.frame(click(at));
        two.frame(click(at));
        assert!(!two.editing("a"), "no rename");
        let row =
            PresetRow { row: "a", label: "", tip: "", names: &two.names, bundled: &two.bundled, bundled_caption: "", followed: None, none: true };
        assert_eq!(row.free_copy_name("Gamma"), format!("{} 2", i18n::format("ui.preset.copy_name", &[("name", &"Gamma")])));
        two.rows.state("a").editing = Some(Editing { from: None, create: false, name: "GAMMA".into(), fresh: true });
        two.frame(vec![]);
        let got = two.frame(vec![key(Key::Enter)]);
        assert_eq!((got[0].clone(), two.editing("a")), (None, true), "a bundled name is taken");
    }

    #[test]
    fn a_taken_name_is_not_committed() {
        let mut two = Two::new();
        two.frame(vec![]);
        two.rows.state("a").editing = Some(Editing { from: Some("Alpha".into()), create: false, name: "beta".into(), fresh: true });
        two.frame(vec![]);
        let got = two.frame(vec![key(Key::Enter)]);
        assert_eq!((got[0].clone(), two.editing("a")), (None, true), "still typing");
        two.rows.state("a").editing = Some(Editing { from: Some("Alpha".into()), create: false, name: "ALPHA".into(), fresh: true });
        two.frame(vec![]);
        let got = two.frame(vec![key(Key::Enter)]);
        assert_eq!(got[0], Some(PresetAction::Rename { from: "Alpha".into(), to: "ALPHA".into() }), "its own name in another case");
    }

    #[test]
    fn a_long_name_keeps_the_drop_down_its_width() {
        let mut two = Two::new();
        two.frame(vec![]);
        let before = two.rows.get("b").and_then(|s| s.combo).unwrap();
        two.followed[1] = Some("a name no longer in the presets, long enough to overflow the row".into());
        two.frame(vec![]);
        assert_eq!(two.rows.get("b").and_then(|s| s.combo).map(|r| r.width()), Some(before.width()));
    }

    /// With no preset yet, Create preset stands in for the drop-down and names the first one
    /// (made from the built-in settings, not saved from what is shown), offering a name followed
    /// but not in the presets.
    #[test]
    fn with_no_preset_yet_create_preset_names_the_first() {
        let mut two = Two::new();
        two.names.clear();
        two.followed = [None, Some("ELEGOO SATURN 2".into())];
        two.frame(vec![]);
        let at = two.combo("b");
        two.frame(click(at));
        assert!(two.editing("b") && !two.editing("a"));
        two.frame(vec![]);
        let got = two.frame(vec![key(Key::Enter)]);
        assert_eq!(got[1], Some(PresetAction::Create("ELEGOO SATURN 2".into())), "the name followed, offered");
    }

    #[test]
    fn delete_asks_first_and_none_has_nothing_to_delete() {
        let mut two = Two::new();
        two.frame(vec![]);
        two.rows.state("b").confirm_delete = None;
        assert!(!two.rows.get("b").is_some_and(PresetRowState::confirming));
        two.rows.state("a").confirm_delete = Some("Alpha".into());
        two.frame(vec![]);
        let got = two.frame(vec![key(Key::Enter)]);
        assert_eq!(got[0], Some(PresetAction::Delete("Alpha".into())));
        assert!(!two.rows.get("a").is_some_and(PresetRowState::confirming));
        two.rows.close("a");
        assert!(two.rows.get("a").is_none());
    }
}
