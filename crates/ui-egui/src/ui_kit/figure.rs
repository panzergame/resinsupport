// Ported from SolidCraft (MIT OR Apache-2.0), crates/ui-egui/src/ui_kit/layout.rs (`figure_rows`,
// `FigureSlot`) at 4bdffef0; see ATTRIBUTION.md. Adapted: the kit's number fields instead of
// expression fields; no scenario handles; the figure spans the form, its fields in a numbered
// grid under it.

use std::ops::RangeInclusive;

use egui::{Align2, FontId, Painter, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::{checks::checkbox, fields::number_field};

use crate::theme::Tokens;
use crate::theme::metrics::*;

/// One number a [`figure_grid`] picture dimensions.
pub struct FigureField<'a> {
    /// The caption over the field (translated).
    pub label: &'a str,
    pub value: &'a mut f64,
    pub range: RangeInclusive<f64>,
    /// `" mm"` or `"°"`.
    pub suffix: &'a str,
    pub decimals: usize,
    pub speed: f64,
    /// Off: the field shows its value dimmed and takes no input.
    pub enabled: bool,
}

/// A checkbox between a [`figure_grid`]'s picture and its fields: a part the picture shows or not.
pub struct FigureCheck<'a> {
    pub label: &'a str,
    pub help: &'a str,
    pub value: &'a mut bool,
}

/// Where a [`figure_grid`] field went (in the order given): its control's rect, and whether it is
/// hovered, dragged or has the keyboard (its number and dimension light up).
pub struct FigureSlot {
    pub rect: Rect,
    pub hot: bool,
}

/// A number marker's radius: the figure's and the caption's.
pub const MARKER_RADIUS: f32 = 7.0;
const CAPTION: f32 = 2.0 * MARKER_RADIUS;
const CELL: f32 = CAPTION + SPACE_2 + CONTROL_HEIGHT;

/// Field `n`'s number (from 1) at `center`: grey, filled with the accent while its field is hot.
pub fn figure_marker(painter: &Painter, t: &Tokens, n: usize, center: Pos2, hot: bool) {
    let (fill, stroke, ink) =
        if hot { (t.form_primary_fill, Stroke::NONE, t.on_accent) } else { (t.dialog_body, Stroke::new(1.2, t.form_dim), t.form_dim) };
    painter.circle(center, MARKER_RADIUS, fill, stroke);
    painter.text(center + vec2(0.0, 0.5), Align2::CENTER_CENTER, n.to_string(), FontId::proportional(FONT_SMALL - 1.0), ink);
}

/// A figure `height` tall across the form, then `check` if any, then `fields` two to a row, each
/// under its number and caption: the caller paints the figure, numbering each field's dimension
/// with [`figure_marker`] in the order given. Whether a field or the check changed.
pub fn figure_grid(
    ui: &mut Ui,
    t: &Tokens,
    id: &str,
    height: f32,
    check: Option<FigureCheck<'_>>,
    fields: &mut [FigureField<'_>],
    paint: impl FnOnce(&Painter, Rect, &[FigureSlot]),
) -> bool {
    let width = ui.available_width();
    let rows = fields.len().div_ceil(2);
    let check_height = if check.is_some() { CONTROL_HEIGHT + SPACE_6 } else { 0.0 };
    let grid = rows as f32 * CELL + rows.saturating_sub(1) as f32 * SPACE_8;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height + SPACE_8 + check_height + grid), Sense::hover());
    super::mark(ui.layer_id(), "figure", rect, id);
    let figure = Rect::from_min_size(rect.min, vec2(width, height));
    let mut top = figure.bottom() + SPACE_8;
    let mut changed = false;
    if let Some(FigureCheck { label, help, value }) = check {
        let at = Rect::from_min_size(pos2(rect.left(), top), vec2(width, CONTROL_HEIGHT));
        let mut child =
            ui.new_child(egui::UiBuilder::new().id_salt((id, "check")).max_rect(at).layout(egui::Layout::left_to_right(egui::Align::Center)));
        changed |= checkbox(&mut child, t, label, value).on_hover_text(help).changed();
        top += check_height;
    }
    let column = (width - SPACE_8) / 2.0;
    let mut slots = Vec::with_capacity(fields.len());
    for (i, f) in fields.iter_mut().enumerate() {
        let left = rect.left() + (i % 2) as f32 * (column + SPACE_8);
        let cell_top = top + (i / 2) as f32 * (CELL + SPACE_8);
        let control = Rect::from_min_size(pos2(left, cell_top + CAPTION + SPACE_2), vec2(column, CONTROL_HEIGHT));
        // A child, not a scope: a scope would move this Ui's cursor back up to the field.
        let mut child =
            ui.new_child(egui::UiBuilder::new().id_salt((id, i)).max_rect(control).layout(egui::Layout::left_to_right(egui::Align::Center)));
        if !f.enabled {
            child.disable();
        }
        let response = number_field(&mut child, f.value, f.range.clone(), f.speed, f.suffix, f.decimals);
        super::layout::named(&response, f.label);
        changed |= response.changed();
        let hot = response.hovered() || response.has_focus() || response.dragged();
        let marker = pos2(left + MARKER_RADIUS, cell_top + MARKER_RADIUS);
        figure_marker(ui.painter(), t, i + 1, marker, hot);
        let ink = if hot { t.form_primary } else { t.form_dim };
        ui.painter().text(marker + vec2(MARKER_RADIUS + SPACE_4, 0.0), Align2::LEFT_CENTER, f.label, FontId::proportional(FONT_SMALL), ink);
        slots.push(FigureSlot { rect: control, hot });
    }
    paint(&ui.painter().with_clip_rect(figure), figure, &slots);
    changed
}
