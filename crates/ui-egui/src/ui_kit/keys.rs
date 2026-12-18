// A shortcut's key caps, after SolidCraft's `shortcut_binding` (MIT OR Apache-2.0),
// crates/ui-kit/src/shortcuts.rs at a34756830; see ATTRIBUTION.md. Reduced: one cap per binding,
// not one per modifier, and a row of its own for the Shortcuts page.

use egui::{Align2, FontId, Rect, Response, RichText, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

use crate::theme::Tokens;
use crate::theme::metrics::*;

/// How a key cap reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapLook {
    /// A key the action runs from.
    Key,
    /// The action has no key: the cap says so, dimmed.
    Unset,
    /// Waiting for the key to press.
    Recording,
    /// The key pressed is another action's.
    Conflict,
}

/// One binding as a key cap, `CONTROL_HEIGHT` tall: `text` on a small rounded key. `name` is what
/// a screen reader says (the action and its key). A click or a right-click is the caller's.
pub fn key_cap(ui: &mut Ui, t: &Tokens, text: &str, look: CapLook, name: &str) -> Response {
    let (fill, border, ink) = match look {
        CapLook::Key => (t.control_fill, t.control_border, t.form_ink),
        CapLook::Unset => (t.control_fill, t.control_border, t.form_dim),
        CapLook::Recording => (t.accent_soft, t.accent, t.accent),
        CapLook::Conflict => (t.control_fill, t.warning, t.form_ink),
    };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(FONT_LABEL), ink);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + SPACE_14, CONTROL_HEIGHT), Sense::click());
    super::mark(ui.layer_id(), "key_cap", rect, text);
    let cap = rect.shrink2(vec2(0.0, SPACE_3));
    let hot = response.hovered() || response.has_focus();
    ui.painter().rect(
        cap,
        RADIUS_SM,
        if hot && look != CapLook::Recording { t.hover } else { fill },
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(Align2::CENTER_CENTER.anchor_size(cap.center(), galley.size()).min, galley, ink);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    response
}

/// Dim small words beside the key caps (`hold`).
pub fn key_caption(ui: &mut Ui, t: &Tokens, text: &str) {
    let response = ui.label(RichText::new(text).size(FONT_CAPTION).color(t.form_dim));
    super::mark(ui.layer_id(), "hint", response.rect, text);
}

/// A shortcut's row, `CONTROL_HEIGHT` tall: `label` at the left (cut short to fit, whole on
/// hover), and `keys`' caps laid out from the right edge leftwards, so add the last one first.
pub fn shortcut_row<R>(ui: &mut Ui, t: &Tokens, label: &str, keys: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_width().max(0.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, CONTROL_HEIGHT), Sense::hover());
    super::mark(ui.layer_id(), "row", rect, label);
    let mut caps = ui.new_child(UiBuilder::new().id_salt((label, "keys")).max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
    caps.spacing_mut().item_spacing.x = SPACE_4;
    let inner = keys(&mut caps);
    let left_of_caps = caps.min_rect().left().min(rect.right());
    let label_rect = Rect::from_min_max(rect.min, pos2((left_of_caps - SPACE_8).max(rect.left()), rect.bottom()));
    let mut text =
        ui.new_child(UiBuilder::new().id_salt((label, "label")).max_rect(label_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    text.add(egui::Label::new(RichText::new(label).size(FONT_LABEL).color(t.dialog_label)).truncate());
    inner
}
