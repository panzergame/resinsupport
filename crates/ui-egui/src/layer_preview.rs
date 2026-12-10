//! Browsing a sliced job's layers in Slice edition: which layers are shown (the slider at the
//! viewport's right edge, Page Up and Page Down, Up and Down in the 2D view, Home and End), the
//! shown layer decoded for the GPU, and the card that describes it. What is shown is the UI's
//! choice, as the camera is: no command, no undo step.

use std::sync::Arc;

use egui::{Align2, FontId, Pos2, Rect, Sense, Stroke, pos2, vec2};
use resin_engine::Job;
use resin_engine::slice::{ExposureKind, Stamp};

use crate::layer_image::LayerImage;
use crate::slice_runner::SliceRunner;
use crate::theme::Tokens;
use crate::theme::metrics::*;
use crate::ui_kit::Tip as _;
use crate::ui_kit::{self, Action, Buttons, Card};
use crate::{EditMode, ResinApp, i18n};

/// The slider's column, from the viewport's right edge, and its handles.
const SLIDER_WIDTH: f32 = 28.0;
const TRACK_WIDTH: f32 = 4.0;
const HANDLE_SIZE: egui::Vec2 = vec2(18.0, 10.0);
/// Clear of the view caption in the viewport's bottom-right corner.
const SLIDER_BOTTOM_GAP: f32 = 40.0;
/// Page Up and Page Down (Up and Down in the 2D view) with Shift.
const BIG_STEP: isize = 10;
/// Clear of the axis gizmo in the viewport's bottom-left corner.
const CARD_LEFT: f32 = 108.0;
const CARD_WIDTH: f32 = 240.0;
/// The cross-section card, right of the layer card.
const SECTION_WIDTH: f32 = 470.0;
const CHART_HEIGHT: f32 = 118.0;
/// The chart's gutters: the area labels on the left, the unit and the peak's label above, the
/// layer numbers below.
const CHART_LEFT: f32 = 34.0;
const CHART_TOP: f32 = 22.0;
const CHART_BOTTOM: f32 = 18.0;
const CHART_DASH: f32 = 3.0;

/// A slider handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handle {
    Top,
    Bottom,
}

/// The 2D layer view's framing: the image point at the view's centre, in millimetres from the
/// image's top-left corner, and points on screen per millimetre (0 until first fitted).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View2d {
    pub center: [f64; 2],
    pub scale: f64,
}

/// The pixel under the pointer in the layer view: its column and row, where it is on the plate
/// (mm) and its grey level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelProbe {
    pub x: u32,
    pub y: u32,
    pub plate: (f64, f64),
    pub grey: u8,
}

pub struct LayerPreview {
    /// The highest layer shown (the one the 2D view and the cut show), and the lowest.
    pub(crate) top: usize,
    pub(crate) bottom: usize,
    /// The job's layer count and stamp when it was adopted.
    len: usize,
    stamp: Option<Stamp>,
    /// The 2D layer view instead of the 3D one.
    pub(crate) flat: bool,
    image: Option<Arc<LayerImage>>,
    pub(crate) view: View2d,
    /// The 2D view asked to be fitted on its next frame.
    pub(crate) fit: bool,
    pub(crate) probe: Option<PixelProbe>,
    /// Wheel motion over the slider not yet a whole layer, points.
    wheel: f32,
    grabbed: Option<Handle>,
    /// The layer and cross-section cards folded to their headers.
    pub(crate) layer_folded: bool,
    pub(crate) section_folded: bool,
}

impl Default for LayerPreview {
    fn default() -> Self {
        // Past any job's end: the first job adopted shows its top layer.
        LayerPreview {
            top: usize::MAX,
            bottom: 0,
            len: 0,
            stamp: None,
            flat: false,
            image: None,
            view: View2d::default(),
            fit: true,
            probe: None,
            wheel: 0.0,
            grabbed: None,
            layer_folded: false,
            section_folded: false,
        }
    }
}

impl LayerPreview {
    /// Follow the session's job: a job newly adopted sets the range.
    pub fn sync(&mut self, job: Option<&Job>) {
        let stamp = job.map(|j| j.sliced.stamp);
        if stamp != self.stamp {
            self.stamp = stamp;
            self.adopt(job.map_or(0, |j| j.sliced.layers.len()));
        }
    }

    /// A job of `len` layers: the shown layer stays if it is still in range, otherwise the top
    /// one is shown.
    pub fn adopt(&mut self, len: usize) {
        if len != self.len && self.len == 0 {
            self.fit = true;
        }
        self.len = len;
        if self.top >= len {
            self.top = len.saturating_sub(1);
        }
        self.bottom = self.bottom.min(self.top);
    }

    pub fn set_top(&mut self, layer: usize) {
        self.top = layer.min(self.len.saturating_sub(1)).max(self.bottom);
    }

    pub fn set_bottom(&mut self, layer: usize) {
        self.bottom = layer.min(self.top);
    }

    /// Show `layer`, as a click on the cross-section chart does: under the bottom handle, the
    /// bottom handle comes down with it, so the layer clicked is always the one shown.
    pub fn show_layer(&mut self, layer: usize) {
        let layer = layer.min(self.len.saturating_sub(1));
        self.bottom = self.bottom.min(layer);
        self.set_top(layer);
    }

    /// Move the shown layer by `by` layers, staying in range.
    pub fn step(&mut self, by: isize) {
        self.set_top(self.top.saturating_add_signed(by));
    }

    /// The shown layer decoded, decoding it only when it changed: dragging through many layers
    /// decodes one per frame, the one under the handle. The running job's layer replaces the kept
    /// `job`'s as soon as it is sliced.
    pub fn image(&mut self, job: &Job, slicer: &SliceRunner, limit: u32) -> Option<Arc<LayerImage>> {
        if let Some(key) = slicer.layer_key(self.top) {
            if self.image.as_ref().is_some_and(|i| i.key == key) {
                return self.image.clone();
            }
            if let Some((layer, profile)) = slicer.layer(key.1) {
                self.image = Some(Arc::new(LayerImage::decode(key, &layer, profile, limit)));
                return self.image.clone();
            }
        }
        let key = (job.sliced.stamp, self.top);
        if self.image.as_ref().is_none_or(|i| i.key != key) {
            let layer = job.sliced.layers.get(self.top)?;
            self.image = Some(Arc::new(LayerImage::decode(key, layer, &job.sliced.profile, limit)));
        }
        self.image.clone()
    }

    /// Drop the decoded layer (out of Slice edition, it only holds memory).
    pub fn release(&mut self) {
        self.image = None;
        self.probe = None;
    }

    fn handle_layer(&self, h: Handle) -> usize {
        match h {
            Handle::Top => self.top,
            Handle::Bottom => self.bottom,
        }
    }
}

/// Whether the layers are shown: in Slice edition, once a job was kept.
pub fn active(app: &ResinApp) -> bool {
    app.mode == EditMode::Slice && app.session.job().is_some_and(|j| !j.sliced.layers.is_empty())
}

/// Whether what is shown is an older job than the scene and settings: a slice is running, or the
/// scene changed since.
pub fn dimmed(app: &ResinApp) -> bool {
    !app.session.job_is_current() || app.slicer.is_running()
}

/// Whether a layer image is older than the scene and settings: it is not from what they are now,
/// or another job is running.
pub fn image_dimmed(app: &ResinApp, image: &LayerImage) -> bool {
    let stamp = image.key.0;
    stamp != app.session.slice_stamp() || app.slicer.running_stamp().is_some_and(|s| s != stamp)
}

/// Page Up and Page Down step one layer (Shift: ten), as Up and Down do in the 2D view, where
/// they would only turn the hidden 3D view; Home and End jump to the ends. Whether the key was
/// used.
pub fn key(app: &mut ResinApp, key: egui::Key, mods: egui::Modifiers) -> bool {
    if !active(app) || mods.ctrl || mods.command || mods.alt {
        return false;
    }
    let step = if mods.shift { BIG_STEP } else { 1 };
    let p = &mut app.preview;
    match key {
        egui::Key::PageUp => p.step(step),
        egui::Key::PageDown => p.step(-step),
        egui::Key::ArrowUp if p.flat => p.step(step),
        egui::Key::ArrowDown if p.flat => p.step(-step),
        egui::Key::Home => p.set_top(0),
        egui::Key::End => p.set_top(usize::MAX),
        _ => return false,
    }
    true
}

/// The slider's column inside the viewport `rect`.
fn column(rect: Rect) -> Rect {
    Rect::from_min_max(
        pos2(rect.right() - SPACE_8 - SLIDER_WIDTH, rect.top() + SPACE_24),
        pos2(rect.right() - SPACE_8, rect.bottom() - SLIDER_BOTTOM_GAP),
    )
}

/// The layer slider over the viewport `rect`. It is its own area above the viewport, so the
/// camera never takes a press or the wheel over it.
pub fn slider(app: &mut ResinApp, ctx: &egui::Context, rect: Rect, t: &Tokens) {
    if !active(app) {
        app.preview.grabbed = None;
        return;
    }
    let Some(job) = app.session.job() else { return };
    let layers = &job.sliced.layers;
    let settings = job.sliced.settings;
    let dim = dimmed(app);
    let col = column(rect);
    if col.height() < SPACE_24 * 2.0 {
        return;
    }
    let p = &mut app.preview;
    let track = Rect::from_center_size(col.center(), vec2(TRACK_WIDTH, col.height() - HANDLE_SIZE.y));
    let last = p.len.saturating_sub(1);
    let y_of = |i: usize| if last == 0 { track.bottom() } else { track.bottom() - track.height() * i as f32 / last as f32 };
    let layer_at = |y: f32| {
        let f = ((track.bottom() - y) / track.height().max(1.0)).clamp(0.0, 1.0);
        (f * last as f32).round() as usize
    };
    let line_scroll = ctx.options(|o| o.input_options.line_scroll_speed).max(1.0);
    egui::Area::new(egui::Id::unique("layer_slider")).order(egui::Order::Middle).fixed_pos(col.min).constrain(false).show(ctx, |ui| {
        let (r, resp) = ui.allocate_exact_size(col.size(), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::slider(true, p.top as f64, i18n::tr("preview.row.layer")));
        let resp = resp.tip(i18n::tr("preview.slider.tip"));
        let nearer = |y: f32, p: &LayerPreview| if (y - y_of(p.top)).abs() <= (y - y_of(p.bottom)).abs() { Handle::Top } else { Handle::Bottom };
        if let Some(at) = resp.interact_pointer_pos() {
            if p.grabbed.is_none() {
                p.grabbed = Some(nearer(at.y, p));
            }
            match p.grabbed {
                Some(Handle::Top) => p.set_top(layer_at(at.y)),
                Some(Handle::Bottom) => p.set_bottom(layer_at(at.y)),
                None => {}
            }
        }
        if !resp.is_pointer_button_down_on() {
            p.grabbed = None;
        }
        if resp.hovered() {
            let dy = ui.input(|i| wheel_points(i, line_scroll));
            p.wheel += dy;
            let steps = (p.wheel / line_scroll).trunc();
            if steps != 0.0 {
                p.wheel -= steps * line_scroll;
                p.step(steps as isize);
            }
        } else {
            p.wheel = 0.0;
        }

        let painter = ui.painter().with_clip_rect(rect);
        let fade = |c: egui::Color32| if dim { c.gamma_multiply(0.5) } else { c };
        painter.rect_filled(track, RADIUS_SM, t.border);
        let range = Rect::from_x_y_ranges(track.x_range(), y_of(p.top)..=y_of(p.bottom));
        painter.rect_filled(range, RADIUS_SM, fade(t.accent));
        let hot = resp.hovered() || p.grabbed.is_some();
        for h in [Handle::Bottom, Handle::Top] {
            let at = pos2(track.center().x, y_of(p.handle_layer(h)));
            let rect = Rect::from_center_size(at, HANDLE_SIZE);
            let ring = if hot && p.grabbed.is_none_or(|g| g == h) { t.form_primary } else { t.control_border };
            painter.rect(rect, RADIUS_SM, t.control_fill, Stroke::new(1.5, fade(ring)), egui::StrokeKind::Inside);
        }
        let Some(top) = layers.get(p.top) else { return };
        let label = i18n::format("preview.slider_label", &[("n", &(p.top + 1)), ("z", &format!("{:.2}", top.z))]);
        let anchor = pos2(r.left() - SPACE_6, y_of(p.top));
        let shown = pill(&painter, anchor, &label, Align2::RIGHT_CENTER, t.panel, fade(t.text), t);
        let kind = kind_label(settings.exposure_kind(p.top as u32));
        pill_tag(&painter, pos2(shown.right(), shown.bottom() + SPACE_3), kind, t, dim);
        if p.bottom > 0
            && let Some(bottom) = layers.get(p.bottom)
        {
            let label = i18n::format("preview.slider_label", &[("n", &(p.bottom + 1)), ("z", &format!("{:.2}", bottom.z))]);
            pill(&painter, pos2(r.left() - SPACE_6, y_of(p.bottom)), &label, Align2::RIGHT_CENTER, t.panel, fade(t.form_dim), t);
        }
    });
}

/// This frame's vertical wheel and trackpad scroll, points (up is positive).
fn wheel_points(i: &egui::InputState, line: f32) -> f32 {
    let page = i.content_rect().height();
    i.events
        .iter()
        .filter_map(|e| match e {
            egui::Event::MouseWheel { unit, delta, phase: egui::TouchPhase::Move, .. } => Some(match unit {
                egui::MouseWheelUnit::Point => delta.y,
                egui::MouseWheelUnit::Line => delta.y * line,
                egui::MouseWheelUnit::Page => delta.y * page,
            }),
            _ => None,
        })
        .filter(|d| d.is_finite())
        .sum()
}

/// A rounded label against `at`, aligned by `align`; its rectangle.
fn pill(painter: &egui::Painter, at: Pos2, text: &str, align: Align2, fill: egui::Color32, ink: egui::Color32, t: &Tokens) -> Rect {
    let galley = painter.layout_no_wrap(text.to_string(), FontId::proportional(FONT_SMALL), ink);
    let size = galley.size() + vec2(SPACE_6 * 2.0, SPACE_3 * 2.0);
    let rect = align.anchor_size(at, size);
    painter.rect(rect, RADIUS_SM, fill, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    painter.galley(rect.min + vec2(SPACE_6, SPACE_3), galley, ink);
    rect
}

/// The exposure kind's tag under the shown layer's label, right-aligned to `at`.
fn pill_tag(painter: &egui::Painter, at: Pos2, text: &str, t: &Tokens, dim: bool) {
    let ink = if dim { t.selected_ink.gamma_multiply(0.6) } else { t.selected_ink };
    pill(painter, at, text, Align2::RIGHT_TOP, t.accent_soft, ink, t);
}

fn kind_label(kind: ExposureKind) -> &'static str {
    match kind {
        ExposureKind::Bottom => i18n::tr("preview.kind.bottom"),
        ExposureKind::Transition => i18n::tr("preview.kind.transition"),
        ExposureKind::Normal => i18n::tr("preview.kind.normal"),
    }
}

/// The shown layer's card, first at the viewport's bottom left: its number and height, exposure, lit
/// area and lit regions.
pub fn card(app: &mut ResinApp, ctx: &egui::Context) {
    if !active(app) {
        return;
    }
    let Some(rect) = app.viewport_rect else { return };
    let Some(job) = app.session.job() else { return };
    let Some(layer) = job.sliced.layers.get(app.preview.top) else { return };
    let t = Tokens::for_dark(ctx.global_style().visuals.dark_mode);
    let profile = &job.sliced.profile;
    let (px, py) = profile.pixel_pitch();
    let pixels = f64::from(profile.resolution_x) * f64::from(profile.resolution_y);
    let lit = layer.lit as f64;
    let regions = app.preview.image.as_ref().filter(|i| i.key == (job.sliced.stamp, app.preview.top)).map(|i| i.regions);
    let kind = kind_label(job.sliced.settings.exposure_kind(app.preview.top as u32));
    let rows = [
        (
            "preview.row.layer",
            i18n::format(
                "preview.layer_value",
                &[("n", &(app.preview.top + 1)), ("total", &job.sliced.layers.len()), ("z", &format!("{:.2}", layer.z))],
            ),
        ),
        ("preview.row.exposure", i18n::format("preview.exposure_value", &[("s", &format!("{:.1}", layer.exposure)), ("kind", &kind)])),
        (
            "preview.row.area",
            i18n::format(
                "preview.area_value",
                &[("area", &format!("{:.1}", lit * px * py)), ("share", &format!("{:.1}", 100.0 * lit / pixels.max(1.0)))],
            ),
        ),
        ("preview.row.regions", regions.map_or_else(|| "…".to_string(), |n| n.to_string())),
    ];
    // Placed within `bounds`, the viewport; its header holds as it folds.
    let offset = vec2(CARD_LEFT, -SPACE_12);
    let folded = app.preview.layer_folded;
    let card = Card {
        id: egui::Id::unique("layer_card"),
        title: i18n::tr("preview.title"),
        icon: "",
        at: rect.left_bottom(),
        bounds: Some(rect),
        width: CARD_WIDTH,
        buttons: Buttons::Fold { folded, list: false },
    };
    let action = card.show_placed(ctx, &t, Align2::LEFT_BOTTOM, offset, |ui| {
        for (label, value) in &rows {
            ui_kit::value_row(ui, &t, i18n::tr(label), value);
        }
    });
    if action == Action::Fold {
        app.preview.layer_folded = !folded;
    }
}

/// The layer under `x` on a chart of `n` layers across `left..left + width`, clamped to the ends.
fn layer_at_x(x: f32, left: f32, width: f32, n: usize) -> usize {
    let f = ((x - left) / width.max(1.0)).clamp(0.0, 1.0);
    ((f * n as f32) as usize).min(n.saturating_sub(1))
}

/// The middle of layer `i`'s step on the same chart.
fn layer_x(i: usize, left: f32, width: f32, n: usize) -> f32 {
    left + width * (i as f32 + 0.5) / n.max(1) as f32
}

/// The area axis for a largest area of `peak` mm²: its top and its step, three round steps.
fn area_scale(peak: f64) -> (f64, f64) {
    if !peak.is_finite() || peak <= 0.0 {
        return (3.0, 1.0);
    }
    let raw = peak / 3.0;
    let magnitude = 10f64.powf(raw.log10().floor());
    let step = [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 10.0].iter().map(|m| m * magnitude).find(|s| *s >= raw).unwrap_or(10.0 * magnitude);
    (3.0 * step, step)
}

/// A tick's value, without trailing zeros.
fn tick_label(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The largest lit count in each of `cols` columns over `lits`, as a chart of `cols` columns
/// shows them: a column of many layers keeps its peak, where the peel is.
fn column_peaks(lits: impl ExactSizeIterator<Item = u64>, cols: usize) -> Vec<u64> {
    let n = lits.len();
    let cols = cols.clamp(1, n.max(1));
    let mut peaks = vec![0u64; cols];
    for (i, lit) in lits.enumerate() {
        if let Some(p) = peaks.get_mut(i * cols / n.max(1)) {
            *p = (*p).max(lit);
        }
    }
    peaks
}

/// The cross-section card, first right of the layer card: each layer's lit area over the job, its peak,
/// and the shown layer. A click or drag on the chart shows the layer under the pointer.
pub fn section_card(app: &mut ResinApp, ctx: &egui::Context) {
    if !active(app) {
        return;
    }
    let Some(rect) = app.viewport_rect else { return };
    let dim = dimmed(app);
    let session = &app.session;
    let preview = &mut app.preview;
    let Some(job) = session.job() else { return };
    let layers = &job.sliced.layers;
    let n = layers.len();
    let t = Tokens::for_dark(ctx.global_style().visuals.dark_mode);
    let (px, py) = job.sliced.profile.pixel_pitch();
    let mm2 = px * py;
    let Some((peak, peak_lit)) = layers.iter().map(|l| l.lit).enumerate().max_by_key(|&(i, lit)| (lit, std::cmp::Reverse(i))) else { return };
    let peak_area = peak_lit as f64 * mm2;
    let bottoms = (0..n).take_while(|&i| job.sliced.settings.exposure_kind(i as u32) == ExposureKind::Bottom).count();
    let peak_text = i18n::format("preview.peak_value", &[("area", &format!("{peak_area:.1}")), ("n", &(peak + 1)), ("total", &n)]);
    let fade = |c: egui::Color32| if dim { c.gamma_multiply(0.5) } else { c };
    let card = Card {
        id: egui::Id::unique("cross_section_card"),
        title: i18n::tr("preview.cross_section.title"),
        icon: "",
        at: rect.left_bottom(),
        bounds: Some(rect),
        width: SECTION_WIDTH,
        buttons: Buttons::Fold { folded: preview.section_folded, list: false },
    };
    let offset = vec2(CARD_LEFT + CARD_WIDTH + SPACE_12, -SPACE_12);
    let action = card.show_placed(ctx, &t, Align2::LEFT_BOTTOM, offset, |ui| {
        ui_kit::value_row(ui, &t, i18n::tr("preview.row.peak"), &peak_text);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), CHART_HEIGHT), Sense::click_and_drag());
        let plot = Rect::from_min_max(pos2(r.left() + CHART_LEFT, r.top() + CHART_TOP), pos2(r.right() - SPACE_4, r.bottom() - CHART_BOTTOM));
        let (left, width) = (plot.left(), plot.width());
        resp.widget_info(|| egui::WidgetInfo::slider(true, (preview.top + 1) as f64, i18n::tr("preview.cross_section.title")));
        if let Some(at) = resp.interact_pointer_pos() {
            preview.show_layer(layer_at_x(at.x, left, width, n));
        }
        let hovered = resp.hover_pos().map(|at| layer_at_x(at.x, left, width, n));
        let area_of = |i: usize| layers.get(i).map_or(0.0, |l| l.lit as f64 * mm2);
        let shown = hovered.unwrap_or(preview.top);
        let tip = i18n::format("preview.cross_section.tip", &[("n", &(shown + 1)), ("area", &format!("{:.1}", area_of(shown)))]);
        let resp = resp.tip(tip);

        let painter = ui.painter_at(r);
        let font = FontId::proportional(FONT_SMALL);
        let (top_area, step) = area_scale(peak_area);
        let y_of = |a: f64| plot.bottom() - plot.height() * (a / top_area).clamp(0.0, 1.0) as f32;
        let edge_x = |i: usize| left + width * i as f32 / n.max(1) as f32;
        if bottoms > 0 {
            painter.rect_filled(Rect::from_x_y_ranges(left..=edge_x(bottoms), plot.y_range()), 0, t.dialog_footer);
        }
        for k in 0..=3 {
            let v = step * f64::from(k);
            let y = y_of(v);
            if k > 0 {
                let rule = Stroke::new(1.0, t.dialog_rule);
                painter.extend(egui::Shape::dashed_line(&[pos2(left, y), pos2(plot.right(), y)], rule, CHART_DASH, CHART_DASH));
            }
            painter.text(pos2(left - SPACE_6, y), Align2::RIGHT_CENTER, tick_label(v), font.clone(), t.form_dim);
        }
        painter.text(
            pos2(left - SPACE_6, plot.top() - SPACE_10),
            Align2::RIGHT_BOTTOM,
            i18n::tr("preview.cross_section.unit"),
            font.clone(),
            t.form_dim,
        );

        // One step per column, at the column's peak; a column is a layer until there are more
        // layers than points across.
        let peaks = column_peaks(layers.iter().map(|l| l.lit), width.floor().max(1.0) as usize);
        let cols = peaks.len();
        let mut line = Vec::with_capacity(cols * 2);
        for (c, lit) in peaks.iter().enumerate() {
            let x0 = left + width * c as f32 / cols as f32;
            let x1 = left + width * (c + 1) as f32 / cols as f32;
            let y = y_of(*lit as f64 * mm2);
            painter.rect_filled(Rect::from_min_max(pos2(x0, y), pos2(x1, plot.bottom())), 0, fade(t.accent_soft));
            line.extend([pos2(x0, y), pos2(x1, y)]);
        }
        painter.add(egui::Shape::line(line, Stroke::new(1.5, fade(t.form_primary))));
        painter.line_segment([plot.left_bottom(), plot.right_bottom()], Stroke::new(1.0, t.border));

        let below = plot.bottom() + SPACE_4;
        painter.text(pos2(left, below), Align2::LEFT_TOP, "1", font.clone(), t.form_dim);
        if n >= 3 {
            let mid = n.div_ceil(2);
            painter.text(pos2(layer_x(mid - 1, left, width, n), below), Align2::CENTER_TOP, mid.to_string(), font.clone(), t.form_dim);
        }
        if n >= 2 {
            painter.text(pos2(plot.right(), below), Align2::RIGHT_TOP, n.to_string(), font.clone(), t.form_dim);
        }
        if bottoms > 0 {
            // At the top, clear of the curve, which starts low on a model printed without a raft.
            let at = pos2(edge_x(bottoms) + SPACE_4, plot.top() + SPACE_2);
            painter.text(at, Align2::LEFT_TOP, i18n::tr("preview.cross_section.bottom"), font.clone(), t.form_dim);
        }

        let peak_at = pos2(layer_x(peak, left, width, n), y_of(peak_area));
        painter.circle(peak_at, 3.5, t.dialog_body, Stroke::new(1.5, fade(t.form_primary)));
        painter.text(peak_at - vec2(0.0, SPACE_6), Align2::CENTER_BOTTOM, i18n::tr("preview.cross_section.peak"), font.clone(), t.form_primary);

        if let Some(h) = hovered.filter(|_| !resp.is_pointer_button_down_on()) {
            let x = layer_x(h, left, width, n);
            painter.extend(egui::Shape::dashed_line(
                &[pos2(x, plot.top()), pos2(x, plot.bottom())],
                Stroke::new(1.0, t.form_dim),
                CHART_DASH,
                CHART_DASH,
            ));
        }
        let x = layer_x(preview.top, left, width, n);
        let area = area_of(preview.top);
        let at = pos2(x, y_of(area));
        painter.line_segment([pos2(x, plot.top() - SPACE_6), pos2(x, plot.bottom())], Stroke::new(1.25, t.form_ink));
        painter.circle_filled(at, 4.0, t.form_ink);
        let value = i18n::format("preview.cross_section.value", &[("area", &format!("{area:.1}"))]);
        // Under the dot, inside the filled area, unless that would run into the layer numbers.
        let under = at.y + SPACE_3 + FONT_SMALL * 1.3 < plot.bottom();
        let dy = if under { SPACE_3 } else { -SPACE_3 };
        let (dx, h) = if x - left > width / 2.0 { (-SPACE_6, egui::Align::RIGHT) } else { (SPACE_6, egui::Align::LEFT) };
        let (anchor, align) = (at + vec2(dx, dy), Align2([h, if under { egui::Align::TOP } else { egui::Align::BOTTOM }]));
        painter.text(anchor, align, value, font, t.form_ink);
    });
    if action == Action::Fold {
        preview.section_folded = !preview.section_folded;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_on_the_chart_shows_the_layer_under_it() {
        let n = 300;
        assert_eq!(layer_at_x(-50.0, 0.0, 300.0, n), 0, "left of the chart: the first layer");
        assert_eq!(layer_at_x(0.0, 0.0, 300.0, n), 0);
        assert_eq!(layer_at_x(150.2, 0.0, 300.0, n), 150);
        assert_eq!(layer_at_x(300.0, 0.0, 300.0, n), 299, "the right edge: the last layer");
        assert_eq!(layer_at_x(900.0, 0.0, 300.0, n), 299);
        assert_eq!(layer_at_x(10.0, 0.0, 300.0, 1), 0, "one layer");
        assert_eq!(layer_at_x(10.0, 0.0, 0.0, 10), 9, "no width: no division by zero");
        for i in [0, 1, 150, 299] {
            assert_eq!(layer_at_x(layer_x(i, 20.0, 410.0, n), 20.0, 410.0, n), i, "a layer's step maps back to it");
        }
    }

    #[test]
    fn a_click_under_the_bottom_handle_brings_it_down() {
        let mut p = LayerPreview::default();
        p.adopt(100);
        p.set_top(80);
        p.set_bottom(50);
        p.show_layer(20);
        assert_eq!((p.top, p.bottom), (20, 20));
        p.show_layer(90);
        assert_eq!((p.top, p.bottom), (90, 20), "above it: the bottom handle stays");
        p.show_layer(1000);
        assert_eq!(p.top, 99);
    }

    #[test]
    fn the_area_axis_takes_three_round_steps() {
        assert_eq!(area_scale(436.2), (450.0, 150.0));
        assert_eq!(area_scale(893.2), (900.0, 300.0));
        assert_eq!(area_scale(99.5), (120.0, 40.0));
        assert_eq!(area_scale(7.0), (7.5, 2.5));
        assert_eq!(area_scale(0.0), (3.0, 1.0));
        assert_eq!(area_scale(f64::NAN), (3.0, 1.0));
        assert_eq!(tick_label(7.5), "7.5");
        assert_eq!(tick_label(450.0), "450");
    }

    #[test]
    fn many_layers_keep_each_columns_peak() {
        assert_eq!(column_peaks([1, 5, 2, 9, 3, 3].into_iter(), 3), vec![5, 9, 3]);
        assert_eq!(column_peaks([4, 2].into_iter(), 10), vec![4, 2], "fewer layers than columns: a column each");
        assert_eq!(column_peaks(std::iter::empty(), 10), vec![0]);
    }

    #[test]
    fn the_slider_stays_in_the_jobs_range() {
        let mut p = LayerPreview::default();
        p.adopt(100);
        assert_eq!((p.top, p.bottom), (99, 0), "a first job shows its top layer");
        p.set_top(40);
        p.set_bottom(10);
        p.step(-BIG_STEP * 10);
        assert_eq!(p.top, 10, "not under the bottom handle");
        p.set_bottom(50);
        assert_eq!(p.bottom, 10, "nor the bottom over the top");
        p.set_top(1000);
        assert_eq!(p.top, 99);
        p.set_top(40);
        p.adopt(60);
        assert_eq!((p.top, p.bottom), (40, 10), "still in range: kept");
        p.adopt(30);
        assert_eq!((p.top, p.bottom), (29, 10), "a shorter job: its top layer");
        p.adopt(0);
        assert_eq!((p.top, p.bottom), (0, 0));
        p.step(5);
        assert_eq!(p.top, 0);
    }
}
