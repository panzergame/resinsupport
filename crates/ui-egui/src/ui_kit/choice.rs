// Ported from SolidCraft (MIT OR Apache-2.0), crates/ui-egui/src/ui_kit/choice.rs (`segmented`) at
// 4bdffef0; see ATTRIBUTION.md. Reduced: text segments only, no preferences search,
// scenario handles, dropdown fallback, icons, mixed states or per-segment disabling.

use egui::{Align2, CornerRadius, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::theme::Tokens;
use crate::theme::metrics::*;

/// The segments' widths in a strip `total` wide, for names `texts` wide: equal while every name
/// fits, otherwise each name's own width and an equal share of what is left. Names too long for the
/// strip together share it in proportion, cut short.
fn segment_widths(total: f32, texts: &[f32]) -> Vec<f32> {
    let equal = total / texts.len().max(1) as f32;
    if texts.iter().all(|text| text + SPACE_4 * 2.0 <= equal) {
        return vec![equal; texts.len()];
    }
    let sum: f32 = texts.iter().sum();
    if sum <= total {
        let share = (total - sum) / texts.len().max(1) as f32;
        texts.iter().map(|text| text + share).collect()
    } else {
        texts.iter().map(|text| total * text / sum).collect()
    }
}

/// A row of segments on the control track, one of them chosen: the in-card choice for a few options
/// (a card's tabs, a preset), equal unless a name needs more ([`segment_widths`]). `options` are
/// shown as given (already translated).
/// Whether a segment was clicked this frame.
pub fn segmented(ui: &mut Ui, t: &Tokens, selected: &mut usize, options: &[&str]) -> bool {
    // Segments are keyed on the strip, so two strips in one card keep apart.
    let (rect, strip) = ui.allocate_exact_size(vec2(ui.available_width(), CONTROL_HEIGHT), Sense::hover());
    super::mark(ui.layer_id(), "segmented", rect, &options.join(" | "));
    ui.painter().rect_filled(rect, CONTROL_RADIUS, t.control_fill);
    let font = FontId::proportional(FONT_LABEL);
    let texts: Vec<f32> = options.iter().map(|text| ui.painter().layout_no_wrap((*text).to_owned(), font.clone(), t.form_ink).size().x).collect();
    let mut left = rect.left();
    let mut clicked = false;
    for (index, (text, width)) in options.iter().zip(segment_widths(rect.width(), &texts)).enumerate() {
        let segment = Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height()));
        left += width;
        let response = ui.interact(segment, strip.id.with(index), Sense::click());
        let on = *selected == index;
        let first = index == 0;
        let last = index + 1 == options.len();
        let rounding = CornerRadius {
            nw: if first { CONTROL_RADIUS } else { 0 },
            sw: if first { CONTROL_RADIUS } else { 0 },
            ne: if last { CONTROL_RADIUS } else { 0 },
            se: if last { CONTROL_RADIUS } else { 0 },
        };
        if on || response.hovered() {
            ui.painter().rect_filled(segment, rounding, if on { t.selected_bg } else { t.hover });
        }
        if !first {
            ui.painter().vline(segment.left(), segment.y_range(), Stroke::new(1.0, t.control_border));
        }
        let ink = if on { t.selected_ink } else { t.form_ink };
        ui.painter().with_clip_rect(segment.shrink2(vec2(SPACE_4, 0.0))).text(segment.center(), Align2::CENTER_CENTER, *text, font.clone(), ink);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, *text));
        if response.on_hover_text(*text).clicked() {
            *selected = index;
            clicked = true;
        }
    }
    ui.painter().rect_stroke(rect, CONTROL_RADIUS, Stroke::new(1.0, t.control_border), egui::StrokeKind::Inside);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strip_is_equal_until_a_name_needs_more_and_always_fills_its_width() {
        assert_eq!(segment_widths(240.0, &[20.0, 30.0, 52.0, 10.0]), [60.0; 4]);
        // 240 - (20 + 30 + 62 + 24) = 104 left: 26 each.
        assert_eq!(segment_widths(240.0, &[20.0, 30.0, 62.0, 24.0]), [46.0, 56.0, 88.0, 50.0]);
        assert_eq!(segment_widths(100.0, &[50.0, 150.0]), [25.0, 75.0]);
        assert!(segment_widths(240.0, &[]).is_empty());
    }
}
