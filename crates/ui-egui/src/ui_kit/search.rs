// Ported from SolidCraft (MIT OR Apache-2.0), crates/ui-kit/src/fields.rs (`search_picker`,
// `search_picker_popup`, `search_groups`, `search_rows`, `search_group_row`) at a34756830; see
// ATTRIBUTION.md. Reduced: no custom value, note, scenario handles, preferences search or bevelled
// themes; the list scrolls to the current choice as it opens, and says so when nothing matches.

//! A drop-down whose list opens on a focused search box: typing filters the choices, which fold
//! under their groups' headers when there are several groups.

use std::collections::HashMap;

use egui::{Response, Sense, Ui, vec2};

use super::fields::{dropdown_menu_with, text_input};
use super::section::paint_chevron;
use crate::i18n;
use crate::theme::Tokens;
use crate::theme::metrics::*;

/// Longest search text.
const SEARCH_TEXT_CAP: usize = 256;
/// A row's height, its gap aside: rows of one height, so only those in view are laid out.
const ROW_HEIGHT: f32 = SPACE_24 - SPACE_4;
/// Rows the list shows at most before it scrolls.
const ROWS_SHOWN: usize = 12;

/// One entry of a [`search_dropdown`]. Its label is what is searched; a change of `group` between
/// entries starts a group.
pub struct SearchChoice<'a> {
    pub value: &'a str,
    pub label: &'a str,
    pub group: Option<&'a str>,
}

/// What a [`search_dropdown`]'s list holds.
pub struct SearchList<'a> {
    /// The search box's empty-text hint.
    pub hint: &'a str,
    pub choices: &'a [SearchChoice<'a>],
    /// The choice highlighted, scrolled to as the list opens.
    pub current: Option<&'a str>,
    /// With two or more groups, each folds under its header. Before anything is typed, only the
    /// current choice's group and this one are open (every group, when neither names one); a
    /// group with a match opens once something is typed; a fold made by hand stays until the list
    /// closes.
    pub open_group: Option<&'a str>,
}

/// A drop-down across the control column showing `shown`, whose list opens on a focused search
/// box over `list`'s choices, filtered as the box is typed in, ignoring case. Enter picks the
/// first match; Esc closes the list. The control's response, and the value picked this frame.
pub fn search_dropdown(
    ui: &mut Ui,
    t: &Tokens,
    id: impl std::hash::Hash + std::fmt::Debug,
    shown: &str,
    list: &SearchList<'_>,
) -> (Response, Option<String>) {
    let state = ui.make_persistent_id(("search_dropdown", &id));
    let mut picked = None;
    let response = dropdown_menu_with(ui, t, id, shown, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        picked = popup(ui, t, list, state);
    });
    // Closed: the next opening starts with an empty box that has the focus.
    if !egui::Popup::is_id_open(ui.ctx(), response.id.with("popup")) {
        ui.data_mut(|data| {
            data.remove::<String>(state.with("filter"));
            data.remove::<bool>(state.with("focused"));
            data.remove::<Folds>(state.with("folds"));
        });
    }
    (response, picked)
}

/// The folds made by hand in one opening: group name to open.
type Folds = HashMap<String, bool>;

enum Row<'a> {
    /// One of several groups: its header, with how many of its choices are listed, folded or open.
    Group {
        name: &'a str,
        count: usize,
        open: bool,
    },
    Choice(&'a SearchChoice<'a>),
}

/// The list while it is open; the value picked this frame.
fn popup(ui: &mut Ui, t: &Tokens, list: &SearchList<'_>, state: egui::Id) -> Option<String> {
    let (filter_id, focused_id, folds_id) = (state.with("filter"), state.with("focused"), state.with("folds"));
    // Esc closes this list only: left in the box, it would also cancel the card around it.
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        ui.close();
    }
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    let mut filter: String = ui.data(|data| data.get_temp(filter_id)).unwrap_or_default();
    let search = ui.add(
        text_input(egui::TextEdit::singleline(&mut filter))
            .id(state.with("search"))
            .char_limit(SEARCH_TEXT_CAP)
            .hint_text(list.hint)
            .background_color(t.field)
            .desired_width(f32::INFINITY),
    );
    super::mark(ui.layer_id(), "search_field", search.rect, list.hint);
    super::layout::named(&search, list.hint);
    // The first frame of an opening: the box asks for the keyboard, the list scrolls to the
    // current choice. Asked until it has it, as egui can drop the request of a popup's first frame.
    let opening = !ui.data(|data| data.get_temp::<bool>(focused_id)).unwrap_or(false);
    if opening {
        if search.has_focus() {
            ui.data_mut(|data| data.insert_temp(focused_id, true));
        } else {
            search.request_focus();
            ui.ctx().request_repaint();
        }
    }
    if search.changed() {
        ui.data_mut(|data| data.insert_temp(filter_id, filter.clone()));
    }
    let query: String = filter.trim().chars().flat_map(char::to_lowercase).collect();
    let mut searched = String::new();
    let mut hit = |choice: &SearchChoice<'_>| {
        searched.clear();
        searched.extend(choice.label.chars().take(SEARCH_TEXT_CAP).flat_map(char::to_lowercase));
        searched.contains(&query)
    };
    let visible: Vec<&SearchChoice<'_>> = list.choices.iter().filter(|c| query.is_empty() || hit(c)).collect();
    let grouped = groups(list.choices).iter().filter(|(group, _)| group.is_some()).count() >= 2;
    let folds: Folds = ui.data(|data| data.get_temp(folds_id)).unwrap_or_default();
    let current_group = list.current.and_then(|v| list.choices.iter().find(|c| c.value == v)).and_then(|c| c.group);
    let nothing_preferred = list.open_group.is_none() && current_group.is_none();
    let is_open = |group: &str| {
        folds.get(group).copied().unwrap_or(!query.is_empty() || nothing_preferred || Some(group) == list.open_group || Some(group) == current_group)
    };
    let rows = rows(&visible, grouped, &is_open);
    let mut picked = None;
    if search.lost_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
        let first = rows.iter().find_map(|r| if let Row::Choice(c) = r { Some(c.value) } else { None });
        match (query.is_empty(), first) {
            // Nothing asked for: the choice stands.
            (true, _) => ui.close(),
            (false, Some(value)) => picked = Some(value.to_owned()),
            (false, None) => search.request_focus(),
        }
    }
    let gap = ui.spacing().item_spacing.y;
    let pitch = ROW_HEIGHT + gap;
    // A popup can't grow once open: the list takes the height of all its rows, at most
    // `ROWS_SHOWN`, whatever is typed.
    let all = list.choices.len() + groups(list.choices).iter().filter(|(g, _)| g.is_some() && grouped).count();
    let height = all.clamp(2, ROWS_SHOWN) as f32 * pitch;
    let mut toggled: Option<(String, bool)> = None;
    let width = ui.available_width();
    ui.allocate_ui(vec2(width, height), |ui| {
        ui.set_min_height(height);
        if rows.is_empty() {
            let message = i18n::format("ui.search.no_match", &[("query", &filter.trim())]);
            ui.add_space(SPACE_4);
            super::hint(ui, t, &message);
            return;
        }
        let mut scroll = egui::ScrollArea::vertical().id_salt(state.with("list")).max_height(height).auto_shrink([false, false]);
        if opening && let Some(at) = list.current.and_then(|v| rows.iter().position(|r| matches!(r, Row::Choice(c) if c.value == v))) {
            scroll = scroll.vertical_scroll_offset((at as f32 * pitch - (height - pitch) / 2.0).max(0.0));
        }
        scroll.show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
            for row in rows.get(range).unwrap_or_default() {
                match row {
                    Row::Group { name, count, open } => {
                        if group_row(ui, t, name, *count, *open).clicked() {
                            toggled = Some(((*name).to_owned(), !*open));
                        }
                    }
                    Row::Choice(choice) => {
                        let selected = list.current == Some(choice.value);
                        let response = ui.add_sized(
                            vec2(ui.available_width(), ROW_HEIGHT),
                            egui::Button::selectable(selected, (choice.label, egui::Atom::grow())),
                        );
                        super::mark(ui.layer_id(), "dropdown_item", response.rect, choice.label);
                        if response.clicked() {
                            picked = Some(choice.value.to_owned());
                        }
                    }
                }
            }
        });
    });
    if let Some((group, open)) = toggled {
        let mut folds = folds;
        folds.insert(group, open);
        ui.data_mut(|data| data.insert_temp(folds_id, folds));
        // The click took the keyboard from the box; typing goes on filtering.
        search.request_focus();
    }
    if picked.is_some() {
        ui.close();
    }
    picked
}

/// The groups among `choices` in order of first appearance, each with its choices; `None` is the
/// choices with no group.
fn groups<'a, 'c, I>(choices: I) -> Vec<(Option<&'a str>, Vec<&'c SearchChoice<'a>>)>
where
    'a: 'c,
    I: IntoIterator<Item = &'c SearchChoice<'a>>,
{
    let mut groups: Vec<(Option<&'a str>, Vec<&'c SearchChoice<'a>>)> = Vec::new();
    for choice in choices {
        let group = choice.group.filter(|g| !g.is_empty());
        match groups.iter_mut().find(|(name, _)| *name == group) {
            Some((_, members)) => members.push(choice),
            None => groups.push((group, vec![choice])),
        }
    }
    groups
}

/// The list's rows: each group's choices under its header when there are several groups, which
/// folds them; choices with no group, or of a lone group, as they are.
fn rows<'a>(visible: &[&'a SearchChoice<'a>], grouped: bool, is_open: &dyn Fn(&str) -> bool) -> Vec<Row<'a>> {
    let mut rows = Vec::with_capacity(visible.len());
    for (group, members) in groups(visible.iter().copied()) {
        match group {
            Some(name) if grouped => {
                let open = is_open(name);
                rows.push(Row::Group { name, count: members.len(), open });
                if open {
                    rows.extend(members.into_iter().map(Row::Choice));
                }
            }
            _ => rows.extend(members.into_iter().map(Row::Choice)),
        }
    }
    rows
}

/// The header of one of several groups: a chevron, the name, how many of its choices are listed,
/// and a rule. A click folds or opens the group.
fn group_row(ui: &mut Ui, t: &Tokens, name: &str, count: usize, open: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} ({count})")));
    super::mark(ui.layer_id(), "search_group", rect, name);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, RADIUS_SM, t.hover);
    }
    let y = rect.center().y;
    let chevron = egui::Rect::from_center_size(egui::pos2(rect.left() + FORM_INSET + SPACE_4, y), vec2(SPACE_12, SPACE_12));
    paint_chevron(painter, chevron, open, t.form_dim);
    let small = egui::FontId::proportional(FONT_SMALL);
    let title = painter.layout_no_wrap(name.to_uppercase(), small.clone(), t.form_ink);
    let title_pos = egui::pos2(rect.left() + FORM_INSET + SPACE_16, y - title.size().y / 2.0);
    let title_width = title.size().x;
    painter.galley(title_pos, title, t.form_ink);
    let number = painter.layout_no_wrap(count.to_string(), small, t.form_dim);
    let pad = SPACE_6 * 0.75;
    let badge_height = (number.size().y + pad).min(rect.height());
    let badge = egui::Rect::from_min_size(
        egui::pos2(title_pos.x + title_width + SPACE_8, y - badge_height / 2.0),
        vec2(number.size().x + pad * 2.0, badge_height),
    );
    painter.rect_filled(badge, RADIUS_SM, t.hover);
    painter.galley(egui::pos2(badge.left() + pad, y - number.size().y / 2.0), number, t.form_dim);
    let (rule_from, rule_to) = (badge.right() + SPACE_8, rect.right() - FORM_INSET);
    if rule_from < rule_to {
        painter.hline(rule_from..=rule_to, y, egui::Stroke::new(1.0, t.border));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice<'a>(label: &'a str, group: Option<&'a str>) -> SearchChoice<'a> {
        SearchChoice { value: label, label, group }
    }

    fn shown<'a>(rows: &[Row<'a>]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Group { name, count, open } => format!("{}{name} {count}", if *open { "v " } else { "> " }),
                Row::Choice(c) => c.label.to_string(),
            })
            .collect()
    }

    /// A list opened, typed in and picked from with Enter, frame by frame.
    #[test]
    fn typing_filters_and_enter_picks_the_first_match() {
        use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
        let ctx = egui::Context::default();
        let names = ["Elegoo Mars", "Elegoo Saturn", "Phrozen Sonic", "Mine"];
        let choices: Vec<SearchChoice<'_>> = names
            .iter()
            .map(|n| SearchChoice { value: n, label: n, group: Some(if *n == "Mine" { "My" } else { n.split(' ').next().unwrap_or("") }) })
            .collect();
        let list = SearchList { hint: "Search", choices: &choices, current: Some("Elegoo Mars"), open_group: Some("My") };
        let mut time = 0.0;
        let mut frame = |events: Vec<Event>| {
            time += 0.05;
            let raw =
                RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))), time: Some(time), events, ..Default::default() };
            let mut got = (Rect::NOTHING, None);
            let t = Tokens::for_dark(false);
            let mut out = ctx.run_ui(raw, |ui| {
                ui.set_max_width(300.0);
                let (response, picked) = search_dropdown(ui, &t, "test", "Elegoo Mars", &list);
                got = (response.rect, picked);
            });
            out.textures_delta.clear();
            got
        };
        let (at, _) = frame(vec![]);
        let press = |pressed| Event::PointerButton { pos: at.center(), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        frame(vec![Event::PointerMoved(at.center()), press(true), press(false)]);
        frame(vec![]);
        frame(vec![]);
        frame(vec![Event::Text("SATURN".into())]);
        let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let (_, picked) = frame(vec![enter]);
        assert_eq!(picked.as_deref(), Some("Elegoo Saturn"), "ignoring case, the first match");
    }

    /// Hovering a row moves neither its text nor the rows under it: a row that grew on hover
    /// pushed the next ones down under the pointer, and the list flickered.
    #[test]
    fn hovering_a_row_moves_nothing() {
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let names = ["Mine", "Elegoo Mars", "Elegoo Saturn", "Phrozen Sonic"];
        let choices: Vec<SearchChoice<'_>> = names
            .iter()
            .map(|n| SearchChoice { value: n, label: n, group: Some(if *n == "Mine" { "My" } else { n.split(' ').next().unwrap_or("") }) })
            .collect();
        let list = SearchList { hint: "Search", choices: &choices, current: Some("Elegoo Mars"), open_group: Some("My") };
        let mut time = 0.0;
        // The control's rect, each row's rect, and where "Mine" is written.
        let mut frame = |events: Vec<Event>| {
            time += 0.05;
            let raw =
                RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))), time: Some(time), events, ..Default::default() };
            let t = Tokens::for_dark(false);
            let mut control = Rect::NOTHING;
            let mut out = None;
            let marks = crate::design_capture::recording(|| {
                out = Some(ctx.run_ui(raw, |ui| {
                    ui.set_max_width(300.0);
                    control = search_dropdown(ui, &t, "test", "Elegoo Mars", &list).0.rect;
                }));
            });
            let rows: Vec<(String, Vec<f64>)> = marks
                .iter()
                .filter(|m| m["kind"] == "dropdown_item")
                .map(|m| {
                    let rect = m["rect"].as_array().map(|r| r.iter().filter_map(|v| v.as_f64()).collect()).unwrap_or_default();
                    (m["label"].as_str().unwrap_or_default().to_owned(), rect)
                })
                .collect();
            let shapes = out.map_or_else(Vec::new, |mut o| {
                o.textures_delta.clear();
                o.shapes
            });
            let text = shapes.into_iter().find_map(|c| match c.shape {
                Shape::Text(t) if t.galley.text() == "Mine" => Some(t.pos),
                _ => None,
            });
            (control, rows, text)
        };
        let (at, _, _) = frame(vec![]);
        let press = |pressed| Event::PointerButton { pos: at.center(), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        frame(vec![Event::PointerMoved(at.center()), press(true), press(false)]);
        frame(vec![Event::PointerMoved(Pos2::new(790.0, 590.0))]);
        let (_, before, text_before) = frame(vec![]);
        let mine =
            before.iter().find(|(label, _)| label == "Mine").map(|(_, r)| Pos2::new(((r[0] + r[2]) / 2.0) as f32, ((r[1] + r[3]) / 2.0) as f32));
        let mine = mine.expect("the list is open on the 'Mine' row");
        frame(vec![Event::PointerMoved(mine)]);
        let (_, after, text_after) = frame(vec![]);
        assert_eq!(before.len(), 3, "My and the current choice's group are open: {before:?}");
        assert_eq!(after, before, "the rows keep their place");
        assert!(text_before.is_some());
        assert_eq!(text_after, text_before, "the hovered row's text stays put");
    }

    #[test]
    fn several_groups_fold_and_a_lone_group_or_none_lists_as_is() {
        let all = [choice("Mine", Some("My")), choice("A1", Some("A")), choice("A2", Some("A")), choice("B1", Some("B"))];
        let visible: Vec<&SearchChoice<'_>> = all.iter().collect();
        let open = |g: &str| g != "A";
        assert_eq!(shown(&rows(&visible, true, &open)), ["v My 1", "Mine", "> A 2", "v B 1", "B1"]);
        let plain = [choice("x", None), choice("y", None)];
        let visible: Vec<&SearchChoice<'_>> = plain.iter().collect();
        assert_eq!(shown(&rows(&visible, false, &|_| false)), ["x", "y"]);
    }
}
