// Ported from SolidCraft (MIT OR Apache-2.0), crates/ui-egui/src/ui_kit/panel.rs (`header`,
// `Panel::feature`) and ui_kit/actions.rs (`footer`, `action_button`, `icon_button_at`) at
// 4bdffef0; the card's scrolling body (`Panel::feature_impl`), its placement (`Window::placed`)
// and `page_list` from crates/ui-kit/src/panel.rs, and `icon_label_button` from
// crates/ui-kit/src/actions.rs, at a34756830; see ATTRIBUTION.md. Reduced: no docking, top buttons,
// compute status, page groups or scenario handles.

//! SolidCraft's UI kit, ported reduced: the card every dialog uses (a 40 pt header with icon,
//! title and close, a padded body of form rows that scrolls when the viewport is too short, and a
//! 48 pt footer with OK and Cancel, or with Restore defaults and Close; a permanent panel has
//! neither footer nor close), and every control a card, a menu or a list holds. Feature modules
//! draw their controls with these, never with egui's own (`raw_widgets_stay_in_the_kit`).
//! Colours and sizes come from [`crate::theme`], words from [`crate::i18n`].

mod checks;
mod choice;
mod confirm;
mod fields;
mod figure;
mod keys;
mod layout;
mod list;
mod menu;
mod preset_row;
mod search;
mod section;
mod status;
mod tip;

pub use checks::{check_row, checkbox, checkbox_indeterminate, mixed_check_row, state_checkbox};
pub use choice::segmented;
pub use confirm::Confirm;
pub use fields::{
    choice_row, choice_row_help, dropdown, dropdown_item, dropdown_menu, multiline_text_field, number_field, number_fields, parse_number,
    search_field, slider, text_field,
};
pub use figure::{FigureField, FigureSlot, MARKER_RADIUS, figure_grid, figure_marker};
pub use keys::{CapLook, key_cap, key_caption, shortcut_row};
pub use layout::{
    StatusTone, action_row, caption, cell, column_width, hint, row, scope, scroll_list, separator, sized_row, status_line, value_row,
    warning_caption, wide_button,
};
pub use list::{BrowserRow, BrowserRowResponse, RenameEnd, RowAction, browser_row, rename_row};
pub use menu::{MenuItem, menu_list, menu_separator};
pub use preset_row::{PresetAction, PresetRow, PresetRowState, PresetRows};
pub use search::{SearchChoice, SearchList, search_dropdown};
pub use section::{section, section_unfolded};
pub use status::progress;
pub use tip::Tip;

use egui::{Align2, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};

use crate::theme::Tokens;
use crate::theme::metrics::*;
use crate::{i18n, icons};

/// Names a control for the design capture (`crate::design_capture`), which builds the design
/// file's components from what each control painted. Nothing outside tests.
#[cfg(not(test))]
#[inline(always)]
pub(crate) fn mark(_layer: egui::LayerId, _kind: &'static str, _rect: Rect, _label: &str) {}
#[cfg(test)]
pub(crate) use crate::design_capture::mark;

/// What the user did with a card this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Ok,
    Cancel,
    /// The button at the footer's left: Restore defaults, or a choice's other answer.
    Reset,
    /// The header's chevron: fold the card to its header, or unfold it.
    Fold,
}

/// The footer's buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buttons {
    /// OK (primary, `enabled` when the inputs make sense) and Cancel. Enter is OK.
    OkCancel { ok_enabled: bool },
    /// Restore defaults on the left, Close (primary, [`Action::Ok`]) on the right, for settings
    /// that apply as they change.
    ResetClose,
    /// A permanent panel, shown while its mode lasts: no footer, no close button, and Esc leaves
    /// it alone. Its edits apply as they are made.
    None,
    /// A panel the user opens and closes: no footer, the header's close button
    /// ([`Action::Cancel`]), and Esc leaves it alone, as for [`Buttons::None`].
    CloseOnly,
    /// A confirmation: the action (primary, a catalog id, [`Action::Ok`]) and Cancel.
    Confirm { ok: &'static str },
    /// A question with two answers, `ok` (primary, [`Action::Ok`]) and, at the left, `other`
    /// ([`Action::Reset`]), or `later` ([`Action::Cancel`]). All catalog ids.
    Choice { ok: &'static str, other: &'static str, later: &'static str },
    /// A report: Close alone (primary, [`Action::Ok`]); Enter is Close too, Esc and the header's
    /// close button Cancel.
    Close,
    /// A card that stays open, as [`Buttons::None`], and the user moves: a grip in place of the
    /// icon, a chevron in place of the close button ([`Action::Fold`]). A `folded` card is its
    /// header alone. A `list`'s rows run `SPACE_4` from the edges, so a selected row's fill spans
    /// the card; other bodies keep the usual `SPACE_12`.
    Fold { folded: bool, list: bool },
}

pub struct Card<'a> {
    pub id: egui::Id,
    pub title: &'a str,
    /// An icon from [`crate::icons`]; empty for the accent dot.
    pub icon: &'a str,
    /// Where the card first opens (its top left).
    pub at: Pos2,
    /// What it stays inside (the viewport), so it never covers the ribbon.
    pub bounds: Option<Rect>,
    /// The card's width ([`FORM_CARD_WIDTH`] for a tool).
    pub width: f32,
    pub buttons: Buttons,
}

impl Card<'_> {
    /// Show the card; Enter is OK, Esc (outside a field being typed in) and the close button are
    /// Cancel.
    pub fn show(self, ctx: &egui::Context, t: &Tokens, body: impl FnOnce(&mut Ui)) -> Action {
        self.show_window(ctx, t, Placement::At, body)
    }

    /// [`Card::show`], pinned by its `corner` to the same corner of `bounds` (else the screen)
    /// moved by `offset`:
    /// a panel that stays put, such as one at the viewport's bottom left, whatever its height.
    pub fn show_anchored(self, ctx: &egui::Context, t: &Tokens, corner: Align2, offset: egui::Vec2, body: impl FnOnce(&mut Ui)) -> Action {
        self.show_window(ctx, t, Placement::Anchored(corner, offset), body)
    }

    /// [`Card::show`], first opened with its `corner` at the same corner of `bounds` (else the
    /// screen) moved by `offset`; the user can then move it. The corner holds while egui sizes the
    /// card, where a card placed by its top left would shift as its width settles.
    pub fn show_placed(self, ctx: &egui::Context, t: &Tokens, corner: Align2, offset: egui::Vec2, body: impl FnOnce(&mut Ui)) -> Action {
        self.show_window(ctx, t, Placement::Placed(corner, offset), body)
    }

    fn show_window(self, ctx: &egui::Context, t: &Tokens, placement: Placement, body: impl FnOnce(&mut Ui)) -> Action {
        let typing = ctx.text_edit_focused();
        let frame = card_frame(t);
        let permanent = matches!(self.buttons, Buttons::None | Buttons::CloseOnly | Buttons::Fold { .. });
        let folded = matches!(self.buttons, Buttons::Fold { folded: true, .. });
        let inset = if matches!(self.buttons, Buttons::Fold { list: true, .. }) { SPACE_4 } else { SPACE_12 };
        let mut action = Action::None;
        let room = self.bounds.unwrap_or_else(|| ctx.content_rect());
        // A window that does not resize offers its content its last height: as tall as the room,
        // the body's scroll area can grow, while the card is still drawn at its content's height.
        let mut window = egui::Window::new(self.title).min_height(room.height());
        if let Some(b) = self.bounds {
            window = window.constrain_to(b);
        }
        window = match placement {
            Placement::At => window.default_pos(self.at),
            Placement::Anchored(corner, offset) => window.anchor(corner, offset),
            Placement::Placed(corner, offset) => {
                // Once it folds, the card is held by its top instead, so the header stays where it
                // was and the body folds up into it. egui keeps the pivot's position, not the
                // card's, so the switch moves that position to the top edge.
                let top = Align2([corner.x(), egui::Align::Min]);
                match egui::AreaState::load(ctx, self.id) {
                    Some(s) if s.pivot == top => window.pivot(top),
                    Some(s) if folded && s.size.is_some() => {
                        let x = s.pivot_pos.map_or(s.left_top_pos().x, |p| p.x);
                        window.pivot(top).current_pos(pos2(x, s.left_top_pos().y))
                    }
                    _ => window.pivot(corner).default_pos(corner.pos_in_rect(&room) + offset),
                }
            }
        };
        let shown = window.id(self.id).title_bar(false).resizable(false).collapsible(false).frame(frame).show(ctx, |ui| {
            // The window's own node is egui's area widget, `<id>.with("move")`.
            ui.ctx().accesskit_node_builder(self.id.with("move"), |node| {
                node.set_role(egui::accesskit::Role::Dialog);
                node.set_label(self.title);
            });
            ui.set_width(self.width);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            action = header(ui, t, self.icon, self.title, self.buttons);
            if folded {
                return;
            }
            // The body scrolls rather than push the footer past the viewport's bottom. A card held
            // by its bottom grows upwards instead: the room's height bounds it, not the space under
            // its top, which is near the bottom while it is folded.
            let footer_height = if permanent { 0.0 } else { FORM_FOOTER_HEIGHT };
            let held_by_bottom = match placement {
                Placement::At => false,
                Placement::Anchored(corner, _) | Placement::Placed(corner, _) => corner.y() == egui::Align::Max,
            };
            let room_below = if held_by_bottom {
                room.height() - 2.0 * SPACE_12 - 1.0 - (ui.cursor().top() - ui.min_rect().top())
            } else {
                room.bottom() - SPACE_12 - 1.0 - ui.cursor().top()
            };
            let body_height = (room_below - footer_height).max(CONTROL_HEIGHT * 2.0);
            // egui rounds the scroll content to device pixels, so what it measures depends on where
            // the card sits; an anchored card placed by that width would move on every repaint.
            // The body is a child, which does not grow the card, and the card takes its own width.
            let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(ui.available_rect_before_wrap()));
            let scroll = egui::ScrollArea::vertical()
                .id_salt("card_body")
                .min_scrolled_height(0.0)
                .max_height(body_height)
                .auto_shrink([false, true])
                .show(&mut body_ui, |ui| egui::Frame::NONE.inner_margin(inset).show(ui, |ui| scope(ui, t, body)));
            // egui gives the body's scroll bar a role and no name: it reads as the card's.
            let bar = scroll.id.with(1);
            if ui.ctx().viewport(|v| v.this_pass.widgets.get(bar).is_some()) {
                ui.ctx().accesskit_node_builder(bar, |node| {
                    if node.label().is_none_or(str::is_empty) {
                        node.set_label(self.title);
                    }
                });
            }
            ui.allocate_exact_size(vec2(ui.available_width(), body_ui.min_rect().height()), Sense::hover());
            if !permanent {
                let clicked = footer(ui, t, self.buttons);
                if clicked != Action::None {
                    action = clicked;
                }
            }
        });
        if let Some(shown) = &shown {
            mark(shown.response.layer_id, "card", shown.response.rect, self.title);
        }
        // Read after the body: an Enter that ends typing in a field has already set its value.
        let enter_ok = matches!(self.buttons, Buttons::OkCancel { ok_enabled: true } | Buttons::Close);
        ctx.input(|i| {
            if i.key_pressed(egui::Key::Enter) && enter_ok {
                action = Action::Ok;
            }
            if i.key_pressed(egui::Key::Escape) && !typing && !permanent {
                action = Action::Cancel;
            }
        });
        action
    }
}

/// Where a card sits: see [`Card::show`], [`Card::show_anchored`] and [`Card::show_placed`].
#[derive(Clone, Copy)]
enum Placement {
    At,
    Anchored(Align2, egui::Vec2),
    Placed(Align2, egui::Vec2),
}

/// A card's frame: the dialog fill, border, corners and shadow.
fn card_frame(t: &Tokens) -> egui::Frame {
    egui::Frame::NONE
        .fill(t.dialog_body)
        .stroke(Stroke::new(1.0, t.dialog_border))
        .corner_radius(RADIUS_XL)
        .shadow(t.shell_shadow())
        .inner_margin(0.0)
}

/// The 40 pt header: 12 pt inset, 19 pt icon, 8 pt gap, the title (cut short to fit, whole in a
/// tooltip), a 26 pt close target (or a fold chevron, see [`Buttons::Fold`]) and a rule under it
/// (none under a folded card's). [`Action::Cancel`] for close, [`Action::Fold`] for the chevron.
fn header(ui: &mut Ui, t: &Tokens, icon: &str, title: &str, buttons: Buttons) -> Action {
    let closable = !matches!(buttons, Buttons::None | Buttons::Fold { .. });
    let fold = match buttons {
        Buttons::Fold { folded, .. } => Some(folded),
        _ => None,
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), FORM_HEADER_HEIGHT), Sense::hover());
    mark(ui.layer_id(), if fold.is_some() { "browser_header" } else { "card_header" }, rect, title);
    let icon_rect =
        Rect::from_center_size(pos2(rect.left() + SPACE_12 + FORM_ICON_SIZE / 2.0, rect.center().y), vec2(FORM_ICON_SIZE, FORM_ICON_SIZE));
    if fold.is_some() {
        paint_grip(ui.painter(), icon_rect.center(), t);
    } else if icon.is_empty() {
        ui.painter().circle_filled(icon_rect.center(), SPACE_3, t.accent);
    } else {
        icons::paint(ui.painter(), icon_rect, icon, t.dark, 1.0);
    }
    let title_left = icon_rect.right() + SPACE_8;
    let title_right = if closable || fold.is_some() { rect.right() - SPACE_8 - FORM_CLOSE_SIZE - SPACE_8 } else { rect.right() - SPACE_12 };
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_owned(), FontId::proportional(FONT_HEADING), t.form_ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width((title_right - title_left).max(0.0));
    let galley = ui.painter().layout_job(job);
    let title_rect = Rect::from_min_size(pos2(title_left, rect.center().y - galley.size().y / 2.0), galley.size());
    let elided = galley.elided;
    ui.painter().galley(title_rect.min, galley, t.form_ink);
    if elided {
        ui.interact(title_rect, ui.scope_id().with("title"), Sense::hover()).on_hover_text(title);
    }
    if fold != Some(true) {
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, t.dialog_rule));
    }
    let corner = pos2(rect.right() - SPACE_8 - FORM_CLOSE_SIZE / 2.0, rect.center().y);
    match fold {
        Some(folded) if fold_button(ui, t, corner, folded) => Action::Fold,
        None if closable && close_button(ui, t, corner) => Action::Cancel,
        _ => Action::None,
    }
}

/// A card's grip, the 2 × 3 dots that say it can be moved, centred on `at`.
fn paint_grip(painter: &egui::Painter, at: Pos2, t: &Tokens) {
    for col in [-1.0, 1.0] {
        for row in [-1.0, 0.0, 1.0] {
            painter.circle_filled(at + vec2(col * 2.5, row * 5.0), 1.25, t.form_dim);
        }
    }
}

/// The 26 pt fold target centred on `at`: a chevron up while the card is open, down while it is
/// `folded`. Whether it was clicked.
fn fold_button(ui: &mut Ui, t: &Tokens, at: Pos2, folded: bool) -> bool {
    let rect = Rect::from_center_size(at, vec2(FORM_CLOSE_SIZE, FORM_CLOSE_SIZE));
    let fold = ui.interact(rect, ui.scope_id().with("fold"), Sense::click());
    mark(ui.layer_id(), "fold_button", rect, "");
    if fold.hovered() {
        ui.painter().rect_filled(rect, RADIUS_SM, t.hover);
    }
    icons::paint_turned(ui.painter(), rect.shrink(5.0), "chevron", t.dark, 0.85, !folded);
    let name = i18n::tr(if folded { "ui.unfold" } else { "ui.fold" });
    fold.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    fold.tip(name).clicked()
}

/// The 26 pt close target centred on `at`. Whether it was clicked.
fn close_button(ui: &mut Ui, t: &Tokens, at: Pos2) -> bool {
    let close_rect = Rect::from_center_size(at, vec2(FORM_CLOSE_SIZE, FORM_CLOSE_SIZE));
    let close = ui.interact(close_rect, ui.scope_id().with("close"), Sense::click());
    mark(ui.layer_id(), "close_button", close_rect, "");
    if close.hovered() {
        ui.painter().rect_filled(close_rect, RADIUS_SM, t.hover);
    }
    icons::paint(ui.painter(), close_rect.shrink(6.0), "close", t.dark, 1.0);
    close.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::tr("ui.close")));
    close.tip(i18n::tr("ui.close")).clicked()
}

/// The 48 pt footer band: its own fill, a rule on top, the primary action and Cancel
/// right-aligned with 10 pt above and below and 12 pt at the sides; Restore defaults on the left.
fn footer(ui: &mut Ui, t: &Tokens, buttons: Buttons) -> Action {
    let (band, _) = ui.allocate_exact_size(vec2(ui.available_width(), FORM_FOOTER_HEIGHT), Sense::hover());
    mark(ui.layer_id(), "card_footer", band, "");
    let r = RADIUS_XL.saturating_sub(1);
    ui.painter().rect_filled(band, CornerRadius { nw: 0, ne: 0, sw: r, se: r }, t.dialog_footer);
    ui.painter().hline(band.x_range(), band.top() + 0.5, Stroke::new(1.0, t.dialog_rule));
    let inner = band.shrink2(vec2(SPACE_12, SPACE_10));
    let mut right = inner.right();
    let mut action = Action::None;
    let (row, ok_enabled): (Vec<(&'static str, Action, bool)>, bool) = match buttons {
        Buttons::OkCancel { ok_enabled } => (vec![("ui.ok", Action::Ok, true), ("ui.cancel", Action::Cancel, false)], ok_enabled),
        Buttons::ResetClose | Buttons::Close => (vec![("ui.close", Action::Ok, true)], true),
        Buttons::Confirm { ok } => (vec![(ok, Action::Ok, true), ("ui.cancel", Action::Cancel, false)], true),
        Buttons::Choice { ok, later, .. } => (vec![(ok, Action::Ok, true), (later, Action::Cancel, false)], true),
        Buttons::None | Buttons::CloseOnly | Buttons::Fold { .. } => (Vec::new(), true),
    };
    let width_of = |ui: &Ui, label: &str, primary: bool| {
        let text = ui.painter().layout_no_wrap(label.into(), FontId::proportional(FONT_LABEL), t.form_ink).size().x;
        (text + 2.0 * if primary { SPACE_16 } else { SPACE_12 }).max(if primary { SPACE_24 * 3.0 } else { 0.0 })
    };
    let button_rect = |left: f32, right: f32| {
        Rect::from_min_max(pos2(left, inner.center().y - FORM_BUTTON_HEIGHT / 2.0), pos2(right, inner.center().y + FORM_BUTTON_HEIGHT / 2.0))
    };
    for &(id, kind, primary) in &row {
        let label = i18n::tr(id);
        let rect = button_rect(right - width_of(ui, label, primary), right);
        right = rect.left() - SPACE_6;
        let enabled = !primary || ok_enabled;
        if action_button(ui, t, rect, label, primary, enabled).clicked() && enabled {
            action = kind;
        }
    }
    let left = match buttons {
        Buttons::ResetClose => Some("ui.restore_defaults"),
        Buttons::Choice { other, .. } => Some(other),
        _ => None,
    };
    if let Some(id) = left {
        let label = i18n::tr(id);
        let rect = button_rect(inner.left(), inner.left() + width_of(ui, label, false));
        if action_button(ui, t, rect, label, false, true).clicked() {
            action = Action::Reset;
        }
    }
    action
}

/// One OK or Cancel button: OK filled with the accent, Cancel outlined.
fn action_button(ui: &mut Ui, t: &Tokens, rect: Rect, label: &str, primary: bool, enabled: bool) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(("action", label)), if enabled { Sense::click() } else { Sense::hover() });
    mark(ui.layer_id(), if primary { "primary_button" } else { "secondary_button" }, rect, label);
    let hot = enabled && response.hovered();
    let (fill, stroke, ink) = if primary && enabled {
        // The fill, not `form_primary`: that is an ink on the card, too light under white text.
        (if hot { t.form_primary_fill.gamma_multiply(0.85) } else { t.form_primary_fill }, Stroke::NONE, t.on_accent)
    } else {
        (if hot { t.hover } else { t.control_fill }, Stroke::new(1.0, t.control_border), if enabled { t.form_ink } else { t.form_dim })
    };
    ui.painter().rect(rect, CONTROL_RADIUS, fill, stroke, egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(FONT_LABEL), ink);
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response
}

/// The button that stops running work, at the right end of a bar's row: a red stop square, then
/// `label`. It covers whatever text reaches it and is as tall as the row, so that the bar keeps its
/// height when the button comes and goes.
pub fn bar_stop_button(ui: &mut Ui, t: &Tokens, label: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(label.into(), FontId::proportional(FONT_LABEL), t.form_ink);
    let (right, row) = (ui.max_rect().right(), ui.min_rect());
    let width = SPACE_10 + SPACE_8 + SPACE_6 + galley.size().x + SPACE_10;
    let rect = Rect::from_min_max(pos2(right - width, row.top()), pos2(right, row.bottom()));
    let response = ui.interact(rect, ui.scope_id().with("bar_stop"), Sense::click());
    mark(ui.layer_id(), "bar_stop_button", rect, label);
    let painter = ui.painter();
    painter.rect(rect, CONTROL_RADIUS, t.control_fill, Stroke::new(1.0, t.control_border), egui::StrokeKind::Inside);
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect.shrink(1.0), CONTROL_RADIUS, t.hover);
    }
    let square = Rect::from_center_size(pos2(rect.left() + SPACE_10 + SPACE_8 / 2.0, rect.center().y), vec2(SPACE_8, SPACE_8));
    painter.rect_filled(square, 1.5, t.error);
    painter.galley(pos2(square.right() + SPACE_6, rect.center().y - galley.size().y / 2.0), galley, t.form_ink);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

/// A text button in the form's style, `CONTROL_HEIGHT` tall.
pub fn button(ui: &mut Ui, label: &str) -> Response {
    let response = ui.add(egui::Button::new(label).min_size(vec2(0.0, CONTROL_HEIGHT)));
    mark(ui.layer_id(), "button", response.rect, label);
    response
}

/// An icon then its label, centred on a button `width` wide and `CONTROL_HEIGHT` tall, in the
/// form's secondary look: an action that makes something (Create preset). SolidCraft's
/// `icon_label_button`, reduced: the icon `SPACE_14` square, `SPACE_6` before the label.
pub fn icon_label_button(ui: &mut Ui, t: &Tokens, icon: &str, label: &str, width: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, CONTROL_HEIGHT), Sense::click());
    mark(ui.layer_id(), "icon_label_button", rect, label);
    let hot = response.hovered() || response.has_focus();
    let painter = ui.painter();
    painter.rect(rect, CONTROL_RADIUS, if hot { t.hover } else { t.control_fill }, Stroke::new(1.0, t.control_border), egui::StrokeKind::Inside);
    let galley = painter.layout_no_wrap(label.into(), FontId::proportional(FONT_LABEL), t.form_ink);
    let left = rect.center().x - (SPACE_14 + SPACE_6 + galley.size().x) / 2.0;
    let icon_rect = Rect::from_min_size(pos2(left, rect.center().y - SPACE_14 / 2.0), vec2(SPACE_14, SPACE_14));
    icons::paint(painter, icon_rect, icon, t.dark, 1.0);
    painter.galley(pos2(icon_rect.right() + SPACE_6, rect.center().y - galley.size().y / 2.0), galley, t.form_ink);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

/// An icon action, `CONTROL_HEIGHT` square, beside a row's control: filled when hovered, `tip` on
/// hover, dimmed and inert when not `enabled`.
pub fn icon_button(ui: &mut Ui, t: &Tokens, icon: &str, tip: &str, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(CONTROL_HEIGHT, CONTROL_HEIGHT), sense);
    mark(ui.layer_id(), "icon_button", rect, tip);
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, CONTROL_RADIUS, t.hover);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    icons::paint(ui.painter(), rect.shrink(SPACE_6), icon, t.dark, if enabled { 1.0 } else { 0.35 });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    response.on_hover_text(tip)
}

/// A settings window's page list: one `CONTROL_HEIGHT + SPACE_4` row per page (title, icon),
/// filled when selected or hovered, `selected` the page shown. Whether a page was clicked.
pub fn page_list(ui: &mut Ui, t: &Tokens, selected: &mut usize, pages: &[(&str, &str)]) -> bool {
    let mut clicked = false;
    ui.spacing_mut().item_spacing.y = SPACE_2;
    for (index, (title, icon)) in pages.iter().enumerate() {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), CONTROL_HEIGHT + SPACE_4), Sense::click());
        mark(ui.layer_id(), "page", rect, title);
        if response.clicked() {
            *selected = index;
            clicked = true;
        }
        let on = *selected == index;
        if on || response.hovered() || response.has_focus() {
            ui.painter().rect_filled(rect, CONTROL_RADIUS, if on { t.selected_bg } else { t.hover });
        }
        let icon_rect = Rect::from_center_size(pos2(rect.left() + SPACE_10 + SPACE_8, rect.center().y), vec2(SPACE_16, SPACE_16));
        icons::paint(ui.painter(), icon_rect, icon, t.dark, 1.0);
        let ink = if on { t.form_primary } else { t.form_ink };
        let text = Rect::from_min_max(pos2(icon_rect.right() + SPACE_10, rect.top()), rect.right_bottom());
        layout::paint_text(ui, text, title, FontId::proportional(FONT_LABEL), ink);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, *title));
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, Rect};

    use super::*;

    /// The card's height after a few frames, its body `rows` rows tall, in a `room` points tall viewport.
    fn card_height(rows: usize, room: f32) -> f32 {
        let ctx = egui::Context::default();
        let t = Tokens::for_dark(false);
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(800.0, room));
        for _ in 0..4 {
            let raw = egui::RawInput { screen_rect: Some(bounds), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                let card = Card {
                    id: egui::Id::unique("tall"),
                    title: "",
                    icon: "",
                    at: Pos2::ZERO,
                    bounds: Some(bounds),
                    width: 240.0,
                    buttons: Buttons::None,
                };
                card.show(ui.ctx(), &t, |ui| {
                    for _ in 0..rows {
                        row(ui, &t, "Row", |_| {});
                    }
                });
            });
            out.textures_delta.clear();
        }
        ctx.memory(|m| m.area_rect(egui::Id::unique("tall"))).map_or(0.0, |r| r.height())
    }

    #[test]
    fn a_tall_body_shows_whole_when_there_is_room_and_scrolls_when_there_is_not() {
        let rows = 20;
        let whole = FORM_HEADER_HEIGHT + 2.0 * SPACE_12 + rows as f32 * CONTROL_HEIGHT + (rows - 1) as f32 * FORM_GAP_Y;
        let roomy = card_height(rows, 1000.0);
        assert!((roomy - whole).abs() < 4.0, "whole, past egui's first 420 pt: {roomy} vs {whole}");
        let short = card_height(rows, 400.0);
        assert!(short <= 400.0 - SPACE_12 + 1.0, "within the viewport: {short}");
    }

    /// The card the tests below draw: four rows, OK and Cancel, its top right corner at the top
    /// right of `bounds`, anchored or `placed`.
    fn top_right_card(ui: &mut Ui, t: &Tokens, bounds: Rect, placed: bool) {
        let card = Card {
            id: egui::Id::unique("pinned"),
            title: "",
            icon: "",
            at: Pos2::ZERO,
            bounds: Some(bounds),
            width: FORM_CARD_WIDTH,
            buttons: Buttons::OkCancel { ok_enabled: true },
        };
        let body = |ui: &mut Ui| {
            for _ in 0..4 {
                row(ui, t, "Row", |ui| ui.allocate_space(vec2(ui.available_width(), CONTROL_HEIGHT)));
            }
        };
        let (corner, offset) = (Align2::RIGHT_TOP, vec2(-SPACE_12, SPACE_12));
        if placed {
            card.show_placed(ui.ctx(), t, corner, offset, body);
        } else {
            card.show_anchored(ui.ctx(), t, corner, offset, body);
        }
    }

    /// Where [`top_right_card`] is drawn after each frame of `events`, at `ppp` pixels per point.
    fn card_rects(bounds: Rect, ppp: f32, placed: bool, events: Vec<Vec<egui::Event>>) -> Vec<Option<Rect>> {
        let ctx = egui::Context::default();
        let t = Tokens::for_dark(false);
        ctx.set_pixels_per_point(ppp);
        events
            .into_iter()
            .enumerate()
            .map(|(frame, events)| {
                let mut raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(2000.0, 1100.0))),
                    time: Some(frame as f64 * 0.016),
                    events,
                    ..Default::default()
                };
                raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
                let mut out = ctx.run_ui(raw, |ui| top_right_card(ui, &t, bounds, placed));
                out.textures_delta.clear();
                ctx.memory(|m| m.area_rect(egui::Id::unique("pinned")))
            })
            .collect()
    }

    /// A card by its top right corner stays put from one repaint to the next at a fractional
    /// scale, wherever the view's right edge falls between device pixels: the body's scroll area,
    /// rounded to pixels, must not change its width (the brace card shook by a pixel as the
    /// pointer moved).
    #[test]
    fn a_card_held_by_its_right_edge_holds_still_at_a_fractional_scale() {
        for placed in [false, true] {
            for ppp in [0.9, 1.1, 1.25, 1.33, 1.5, 1.75] {
                for step in 0..40 {
                    let right = 1777.0 + step as f32 * 0.025;
                    let bounds = Rect::from_min_max(Pos2::new(228.3, 151.0), Pos2::new(right, 977.0));
                    let moves = (0..8).map(|i| vec![egui::Event::PointerMoved(Pos2::new(600.0 + 7.0 * i as f32, 400.0))]).collect();
                    let rects = card_rects(bounds, ppp, placed, moves);
                    // The first frames size the card; from then on it must not move.
                    let settled = &rects[2..];
                    assert!(settled.windows(2).all(|w| w[0] == w[1]), "placed {placed}, at {ppp} ppx, right edge {right}: {settled:?}");
                }
            }
        }
    }

    /// A placed card opens with its corner where asked, follows its header when dragged, and
    /// stays where it was dropped; an anchored one stays put.
    #[test]
    fn a_placed_card_opens_at_its_corner_and_moves_with_its_header() {
        use egui::{Event, PointerButton};
        let bounds = Rect::from_min_max(Pos2::new(200.0, 100.0), Pos2::new(1800.0, 1000.0));
        let header = Pos2::new(bounds.right() - SPACE_12 - FORM_CARD_WIDTH / 2.0, bounds.top() + SPACE_12 + FORM_HEADER_HEIGHT / 2.0);
        let drag = |to: Pos2| {
            let press = |pressed| Event::PointerButton { pos: header, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            let release = Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Default::default() };
            let mut frames: Vec<Vec<Event>> = vec![vec![], vec![], vec![Event::PointerMoved(header)], vec![press(true)]];
            frames.extend((1..=10).map(|i| vec![Event::PointerMoved(header + (to - header) * i as f32 / 10.0)]));
            frames.extend([vec![release], vec![], vec![]]);
            frames
        };
        let to = header + vec2(-300.0, 200.0);
        for placed in [true, false] {
            let rects = card_rects(bounds, 1.0, placed, drag(to));
            let (Some(first), Some(last)) = (rects[2], rects[rects.len() - 1]) else { panic!("no card: {rects:?}") };
            let corner = bounds.right_top() + vec2(-SPACE_12, SPACE_12);
            assert!((first.right_top() - corner).length() < 1.0, "placed {placed}: opens at {first:?}, not by {corner:?}");
            let moved = last.right_top() - first.right_top();
            let expected = if placed { to - header } else { vec2(0.0, 0.0) };
            assert!((moved - expected).length() < 1.0, "placed {placed}: moved by {moved:?}, not {expected:?}");
        }
    }
}
