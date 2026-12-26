//! The support settings card, shown for as long as Support edition lasts: a tab per part of a
//! support (Tip, Pillar, Pillar base, Raft) drawing its part close up, its dimensions numbered as the
//! fields under it and lit with the field in use, the part's geometry and its placement limits
//! in two sections, Restore defaults, the strip that picks the preset in use (the one edited, and the one new
//! supports follow) and Assign, which makes the selected supports follow it. Every edit runs
//! `support.configure` at once and resizes every support following the preset (the Raft tab:
//! the one raft); settings are not undo steps, and `ResinApp::run` keeps them in the
//! preferences. Assign is an undo step.

use egui::{Painter, Pos2, Rect, Stroke, pos2, vec2};
use resin_engine::{ContactShape, GROUPS, PillarShape, PresetId, RaftEdge, SEGMENTS, SupportPreset, range};
use serde_json::{Value, json};

use crate::theme::Tokens;
use crate::theme::metrics::*;
use crate::ui_kit::Tip as _;
use crate::ui_kit::{self, Action, Buttons, Card, Confirm, FigureField, FigureSlot};
use crate::{EditMode, ResinApp, i18n};

/// The card's tabs: the catalog ids of their names, in order.
pub const TABS: [&str; 4] = ["supports.tab.tip", "supports.tab.pillar", "supports.tab.pillar_base", "supports.tab.raft"];
const TIP: usize = 0;
const PILLAR: usize = 1;
const PILLAR_BASE: usize = 2;
const RAFT: usize = 3;

pub fn preset_label(id: PresetId) -> &'static str {
    match id {
        PresetId::Light => "supports.preset.light",
        PresetId::Medium => "supports.preset.medium",
        PresetId::Heavy => "supports.preset.heavy",
    }
}

pub(crate) const CARD_ID: &str = "support_settings";
const CONFIRM_ID: &str = "support_settings_reset";

/// Run `support.configure` with `params`: what every field of the card does.
pub(crate) fn configure(app: &mut ResinApp, params: Value) {
    app.run("support.configure", params);
}

/// The card, in Support edition only, and Restore defaults' confirmation while it is open.
pub fn panel(app: &mut ResinApp, ctx: &egui::Context) {
    if app.mode != EditMode::Support {
        app.confirm_reset = false;
        return;
    }
    let t = Tokens::for_dark(ctx.global_style().visuals.dark_mode);
    let at = crate::models_card::beside(app);
    let settings = *app.session.support_settings();
    let active = settings.active;
    let before = settings.current();
    let mut p = before;
    let mut tab = app.settings_tab.min(TABS.len() - 1);
    let mut preset = PresetId::ALL.iter().position(|id| *id == active).unwrap_or(0);
    let mut reset = false;
    let mut new_active = None;
    let mut assign = false;
    let preset_name = i18n::tr(preset_label(active));
    let to_assign = assignable(app, active);
    let assign_label = if to_assign == 0 {
        i18n::format("supports.assign_selection", &[("preset", &preset_name)])
    } else {
        i18n::count("supports.assign", to_assign, &[("preset", &preset_name)])
    };
    let card = Card {
        id: egui::Id::unique(CARD_ID),
        title: i18n::tr("supports.title"),
        icon: "cone",
        at,
        bounds: app.viewport_rect,
        width: FORM_CARD_WIDTH,
        buttons: Buttons::None,
    };
    card.show(ctx, &t, |ui| {
        let tabs = TABS.map(i18n::tr);
        ui_kit::segmented(ui, &t, &mut tab, &tabs);
        match tab {
            TIP => tip_rows(ui, &t, &mut p),
            PILLAR => pillar_rows(ui, &t, &mut p),
            PILLAR_BASE => pillar_base_rows(ui, &t, &mut p),
            _ => raft_rows(ui, &t, &mut p),
        }
        ui_kit::separator(ui, &t);
        if ui_kit::wide_button(ui, i18n::tr("ui.restore_defaults"), true).clicked() {
            reset = true;
        }
        ui_kit::hint(ui, &t, i18n::tr("supports.preset"));
        let presets = PresetId::ALL.map(|id| i18n::tr(preset_label(id)));
        if ui_kit::segmented(ui, &t, &mut preset, &presets) {
            new_active = PresetId::ALL.get(preset).copied().filter(|id| *id != active);
        }
        assign = ui_kit::wide_button(ui, &assign_label, to_assign > 0).clicked();
    });
    app.settings_tab = tab;
    if let Some(edit) = changes(&before, &p) {
        configure(app, edit);
    }
    if let Some(id) = new_active {
        configure(app, json!({ "active": id.id() }));
    }
    if assign {
        app.run("support.assign_preset", json!({ "preset": active.id() }));
    }
    if reset {
        app.confirm_reset = true;
    }
    // The raft is every preset's: on its tab, Restore puts back the raft alone.
    let raft = tab == RAFT;
    if app.confirm_reset {
        let message = if raft {
            i18n::tr("supports.reset_raft_confirm").to_string()
        } else {
            i18n::format("supports.reset_confirm", &[("preset", &preset_name)])
        };
        let confirm = Confirm {
            id: egui::Id::unique(CONFIRM_ID),
            icon: "undo",
            title: i18n::tr("supports.reset_title"),
            message: &message,
            ok: "supports.reset_ok",
            choice: None,
        };
        match confirm.show(ctx, &t) {
            Action::Ok => {
                app.confirm_reset = false;
                if raft {
                    app.run("support.reset_raft", json!({}));
                } else {
                    app.run("support.reset_preset", json!({ "preset": active.id() }));
                }
            }
            Action::Cancel => app.confirm_reset = false,
            Action::Reset | Action::Fold | Action::None => {}
        }
    }
}

/// `support.configure`'s parameters for what differs from `before` to `after`.
/// How many supports Assign would make follow `preset`: the selected ones and those with selected
/// parts, with every support sharing their pillars, that follow another.
fn assignable(app: &ResinApp, preset: PresetId) -> usize {
    let scene = &app.session.scene;
    let roots: std::collections::BTreeSet<u64> =
        scene.selected.iter().chain(scene.selected_parts.iter().map(|(id, _)| id)).filter_map(|id| scene.root_of(*id)).collect();
    scene.supports().iter().filter(|s| roots.contains(&s.parent.unwrap_or(s.id)) && s.preset != preset).count()
}

fn changes(before: &SupportPreset, after: &SupportPreset) -> Option<Value> {
    let (Ok(a), Ok(b)) = (serde_json::to_value(before), serde_json::to_value(after)) else { return None };
    let mut out = serde_json::Map::new();
    for group in GROUPS {
        let (Some(ga), Some(gb)) = (a.get(group).and_then(Value::as_object), b.get(group).and_then(Value::as_object)) else { continue };
        let changed: serde_json::Map<String, Value> =
            gb.iter().filter(|(k, v)| ga.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), v.clone())).collect();
        if !changed.is_empty() {
            out.insert(group.into(), Value::Object(changed));
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

fn field<'a>(label: &'static str, value: &'a mut f64, group: &str, key: &str, suffix: &'a str) -> FigureField<'a> {
    let degrees = suffix == "°";
    FigureField {
        label: i18n::tr(label),
        value,
        range: range(group, key).unwrap_or(0.0..=0.0),
        suffix,
        decimals: if degrees { 1 } else { 2 },
        speed: if degrees { 0.5 } else { 0.01 },
        enabled: true,
    }
}

/// A number row without a dimension in the figure.
fn number_row(ui: &mut egui::Ui, t: &Tokens, label: &'static str, value: &mut f64, group: &str, key: &str, suffix: &str) -> egui::Response {
    let r = range(group, key).unwrap_or(0.0..=0.0);
    ui_kit::row(ui, t, i18n::tr(label), |ui| ui_kit::number_field(ui, value, r, 0.5, suffix, 1))
}

fn shape_row<S: Copy + PartialEq>(
    ui: &mut egui::Ui,
    t: &Tokens,
    label: &'static str,
    id: &str,
    value: &mut S,
    all: &[S],
    name: impl Fn(S) -> (&'static str, &'static str),
) {
    let mut chosen = name(*value).0.to_string();
    let options: Vec<(&str, &'static str)> = all.iter().map(|s| name(*s)).collect();
    ui_kit::choice_row(ui, t, i18n::tr(label), id, &mut chosen, &options);
    if let Some(s) = all.iter().find(|s| name(**s).0 == chosen) {
        *value = *s;
    }
}

fn contact_name(s: ContactShape) -> (&'static str, &'static str) {
    match s {
        ContactShape::Cone => (s.id(), "supports.shape.cone"),
        ContactShape::Sphere => (s.id(), "supports.shape.sphere"),
    }
}

fn edge_name(e: RaftEdge) -> (&'static str, &'static str) {
    match e {
        RaftEdge::Straight => (e.id(), "supports.raft.edge.straight"),
        RaftEdge::Undercut => (e.id(), "supports.raft.edge.undercut"),
        RaftEdge::Chamfer => (e.id(), "supports.raft.edge.chamfer"),
    }
}

fn pillar_name(s: PillarShape) -> (&'static str, &'static str) {
    match s {
        PillarShape::Cylinder => (s.id(), "supports.shape.cylinder"),
        PillarShape::Prism => (s.id(), "supports.shape.prism"),
    }
}

/// The figures' heights: each tab draws its part close up, as tall as it needs.
const TIP_FIGURE: f32 = 136.0;
const PILLAR_FIGURE: f32 = 124.0;
const PILLAR_BASE_FIGURE: f32 = 137.0;
const RAFT_FIGURE: f32 = 128.0;

/// The section of each tab that shapes its part, and the one that limits where it goes.
fn geometry<R>(ui: &mut egui::Ui, t: &Tokens, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    ui_kit::section(ui, t, "supports_geometry", i18n::tr("supports.section.geometry"), true, add)
}

fn placement<R>(ui: &mut egui::Ui, t: &Tokens, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    ui_kit::section(ui, t, "supports_placement", i18n::tr("supports.section.placement"), true, add)
}

fn tip_rows(ui: &mut egui::Ui, t: &Tokens, p: &mut SupportPreset) {
    let shown = *p;
    geometry(ui, t, |ui| {
        let tip = &mut p.tip;
        // In the figure's order, top down.
        ui_kit::figure_grid(
            ui,
            t,
            "tip",
            TIP_FIGURE,
            &mut [
                field("supports.tip.contact", &mut tip.contact_diameter, "tip", "contact_diameter", " mm"),
                field("supports.tip.penetration", &mut tip.penetration, "tip", "penetration", " mm"),
                field("supports.tip.length", &mut tip.length, "tip", "length", " mm"),
                field("supports.tip.upper", &mut tip.upper_diameter, "tip", "upper_diameter", " mm"),
            ],
            |painter, rect, slots| tip_figure(&Fig { p: painter, t, rect, slots }, &shown),
        );
        shape_row(ui, t, "supports.tip.shape", "contact_shape", &mut tip.contact_shape, &ContactShape::ALL, contact_name);
    });
    placement(ui, t, |ui| {
        let tip = &mut p.tip;
        number_row(ui, t, "supports.tip.max_angle", &mut tip.max_angle, "tip", "max_angle", "°").tip(i18n::tr("supports.tip.max_angle.help"));
        number_row(ui, t, "supports.tip.max_normal_angle", &mut tip.max_normal_angle, "tip", "max_normal_angle", "°")
            .tip(i18n::tr("supports.tip.max_normal_angle.help"));
        number_row(ui, t, "supports.tip.clearance", &mut tip.clearance, "tip", "clearance", " mm");
    });
}

fn pillar_rows(ui: &mut egui::Ui, t: &Tokens, p: &mut SupportPreset) {
    let shown = *p;
    geometry(ui, t, |ui| {
        let pillar = &mut p.pillar;
        ui_kit::figure_grid(
            ui,
            t,
            "pillar",
            PILLAR_FIGURE,
            &mut [field("supports.pillar.diameter", &mut pillar.diameter, "pillar", "diameter", " mm")],
            |painter, rect, slots| pillar_figure(&Fig { p: painter, t, rect, slots }, &shown),
        );
        shape_row(ui, t, "supports.pillar.shape", "pillar_shape", &mut pillar.shape, &PillarShape::ALL, pillar_name);
        ui_kit::row(ui, t, i18n::tr("supports.pillar.segments"), |ui| ui_kit::number_field(ui, &mut pillar.segments, SEGMENTS, 0.1, "", 0));
    });
    placement(ui, t, |ui| {
        number_row(ui, t, "supports.pillar.max_angle", &mut p.pillar.max_angle, "pillar", "max_angle", "°");
        number_row(ui, t, "supports.pillar.clearance", &mut p.pillar.clearance, "pillar", "clearance", " mm");
    });
}

fn pillar_base_rows(ui: &mut egui::Ui, t: &Tokens, p: &mut SupportPreset) {
    let shown = *p;
    // A base has nothing that limits where it goes: no placement section.
    geometry(ui, t, |ui| {
        let base = &mut p.pillar_base;
        ui_kit::figure_grid(
            ui,
            t,
            "pillar_base",
            PILLAR_BASE_FIGURE,
            &mut [
                field("supports.pillar_base.height", &mut base.height, "pillar_base", "height", " mm"),
                field("supports.pillar_base.diameter", &mut base.diameter, "pillar_base", "diameter", " mm"),
            ],
            |painter, rect, slots| pillar_base_figure(&Fig { p: painter, t, rect, slots }, &shown),
        );
    });
}

fn raft_rows(ui: &mut egui::Ui, t: &Tokens, p: &mut SupportPreset) {
    // Above the sections: it turns the whole tab on or off.
    ui_kit::check_row(ui, t, i18n::tr("supports.raft.enabled"), i18n::tr("supports.raft.enabled.help"), &mut p.raft.enabled);
    let shown = *p;
    // Off, the raft's sizes stay in view with the values it gets back when turned on again.
    let on = p.raft.enabled;
    let sloped = on && p.raft.edge != RaftEdge::Straight;
    let rim = on && p.raft.rim_height > 0.0;
    geometry(ui, t, |ui| {
        let raft = &mut p.raft;
        ui_kit::figure_grid(
            ui,
            t,
            "raft",
            RAFT_FIGURE,
            &mut [
                FigureField { enabled: rim, ..field("supports.raft.rim_width", &mut raft.rim_width, "raft", "rim_width", " mm") },
                FigureField { enabled: on, ..field("supports.raft.rim_height", &mut raft.rim_height, "raft", "rim_height", " mm") },
                FigureField { enabled: on, ..field("supports.raft.thickness", &mut raft.thickness, "raft", "thickness", " mm") },
                FigureField { enabled: sloped, ..field("supports.raft.edge_angle", &mut raft.edge_angle, "raft", "edge_angle", "°") },
                FigureField { enabled: on, ..field("supports.raft.margin", &mut raft.margin, "raft", "margin", " mm") },
            ],
            |painter, rect, slots| raft_figure(&Fig { p: painter, t, rect, slots }, &shown),
        );
        shape_row(ui, t, "supports.raft.edge", "raft_edge", &mut raft.edge, &RaftEdge::ALL, edge_name);
    });
    placement(ui, t, |ui| {
        number_row(ui, t, "supports.raft.merge_distance", &mut p.raft.merge_distance, "raft", "merge_distance", " mm");
    });
}

/// Millimetres to points, clamped so a part stays visible and inside the figure.
fn px(mm: f64, k: f32, min: f32, max: f32) -> f32 {
    (mm as f32 * k).max(min).min(max)
}

/// The tip close up, sunk into the model: its contact, penetration, length and upper diameter.
fn tip_figure(f: &Fig, p: &SupportPreset) {
    let (k, cx, surface) = (45.0, 104.0, 26.0);
    let top = surface - px(p.tip.penetration, k, 4.0, 14.0);
    let bottom = top + px(p.tip.length, k, 24.0, 92.0);
    let c = px(p.tip.contact_diameter, k / 2.0, 1.5, 30.0);
    let u = px(p.tip.upper_diameter, k / 2.0, 1.5, 40.0);
    let b = px(p.pillar.diameter, k / 2.0, u, 60.0_f32.max(u));
    let cut = 128.0;
    f.hatch(surface);
    f.part(&[(cx - b, bottom), (cx + b, bottom), (cx + b, cut), (cx - b, cut)], false);
    f.cut(cx - b - 3.0, cx + b + 3.0, cut);
    f.part(&[(cx - c, top), (cx + c, top), (cx + u, bottom), (cx - u, bottom)], true);
    if p.tip.contact_shape == ContactShape::Sphere {
        f.p.circle(f.at(cx, top), c, f.t.accent_soft, Fig::lit(f.t));
    }
    f.line((cx - c, surface), (cx + c, surface), Fig::lit(f.t));
    f.hdim(1, (cx - c, cx + c), 8.0, Some((top, top)), (cx + c + 13.0, 8.0));
    let x = cx - c - 26.0;
    f.vdim(2, x, (top, surface), Some((cx - c, cx - c - 12.0)), (x - 13.0, (top + surface) / 2.0));
    let x = cx + u.max(c) + 30.0;
    f.vdim(3, x, (top, bottom), Some((cx + c, cx + u)), (x + 13.0, (top + bottom) / 2.0));
    f.hdim(4, (cx - u, cx + u), bottom + 9.0, Some((bottom, bottom)), (cx - u - 13.0, bottom + 9.0));
}

/// The column between the tip and the base, both faded: its diameter.
fn pillar_figure(f: &Fig, p: &SupportPreset) {
    let (k, cx, top, bottom) = (40.0, 120.0, 18.0, 104.0);
    let b = px(p.pillar.diameter, k / 2.0, 3.0, 80.0);
    let u = px(p.tip.upper_diameter, k / 2.0, 1.5, b);
    let c = px(p.tip.contact_diameter, k / 2.0, 1.0, u);
    let base = px(p.pillar_base.diameter, k / 2.0, b, b + 42.0);
    f.part(&[(cx - c, 0.0), (cx + c, 0.0), (cx + u, top), (cx - u, top)], false);
    f.part(&[(cx - b, top), (cx + b, top), (cx + b, bottom), (cx - b, bottom)], true);
    if p.pillar.shape == PillarShape::Prism {
        // A prism shows its front edge.
        f.line((cx, top), (cx, bottom), Stroke::new(1.0, f.t.form_primary.gamma_multiply(0.6)));
    }
    f.part(&[(cx - b, bottom), (cx + b, bottom), (cx + base, PILLAR_FIGURE), (cx - base, PILLAR_FIGURE)], false);
    f.hdim(1, (cx - b, cx + b), 60.0, None, (cx + b + 13.0, 60.0));
}

/// The base under the faded column, on the faded raft: its height and diameter.
fn pillar_base_figure(f: &Fig, p: &SupportPreset) {
    let (k, cx, plate) = (36.0, 104.0, 115.0);
    let bottom = if p.raft.enabled { plate - 14.0 } else { plate };
    let top = bottom - px(p.pillar_base.height, k, 6.0, 50.0);
    let rb = px(p.pillar_base.diameter, k / 2.0, 8.0, 100.0);
    let rt = px(p.pillar.diameter, k / 2.0, 2.0, rb);
    f.part(&[(cx - rt, 10.0), (cx + rt, 10.0), (cx + rt, top), (cx - rt, top)], false);
    f.cut(cx - rt - 3.0, cx + rt + 3.0, 10.0);
    if p.raft.enabled {
        f.part(&[(0.0, bottom), (f.rect.width(), bottom), (f.rect.width(), plate), (0.0, plate)], false);
    }
    f.part(&[(cx - rb, bottom), (cx + rb, bottom), (cx + rt, top), (cx - rt, top)], true);
    f.plate(plate);
    let x = cx + rb + 8.0;
    f.vdim(1, x, (top, bottom), Some((cx + rt, cx + rb)), (x + 13.0, (top + bottom) / 2.0));
    f.hdim(2, (cx - rb, cx + rb), plate + 12.0, Some((bottom, bottom)), (cx + rb + 13.0, plate + 12.0));
}

/// Half the raft in section, right of the support's axis: the rim, the thickness, the edge's
/// angle and the margin. Without a rim, one is drawn dashed where it would stand, so its two
/// numbers still point somewhere.
fn raft_figure(f: &Fig, p: &SupportPreset) {
    let (k, cx, plate) = (30.0, 8.0, RAFT_FIGURE - 20.0);
    let r = &p.raft;
    let slope = (r.slope() as f32).clamp(-1.5, 1.5);
    let thick = px(r.thickness, k, 4.0, 36.0);
    let raft_top = plate - thick;
    let base_top = raft_top - px(p.pillar_base.height, k, 6.0, 40.0);
    let base_r = cx + px(p.pillar_base.diameter, k / 2.0, 8.0, 70.0);
    let pillar_r = cx + px(p.pillar.diameter, k / 2.0, 2.0, base_r - cx);
    let edge_top = base_r + px(r.margin, k, 4.0, 70.0);
    let foot = edge_top + thick * slope;
    let rim = r.rim_height > 0.0;
    let rim_h = if rim { px(r.rim_height, k, 4.0, 36.0) } else { 16.0 };
    let rim_top = raft_top - rim_h;
    let rim_out = edge_top - rim_h * slope;
    let rim_in = (rim_out.min(edge_top) - px(r.rim_width, k, 3.0, 50.0)).max(base_r);
    f.part(&[(0.0, 6.0), (pillar_r, 6.0), (pillar_r, base_top), (0.0, base_top)], false);
    f.cut(-2.0, pillar_r + 3.0, 6.0);
    f.part(&[(0.0, raft_top), (base_r, raft_top), (pillar_r, base_top), (0.0, base_top)], false);
    f.part(&[(0.0, plate), (foot, plate), (edge_top, raft_top), (0.0, raft_top)], r.enabled);
    let rim_shape = [(rim_in, raft_top), (edge_top, raft_top), (rim_out, rim_top), (rim_in, rim_top)];
    if rim {
        f.part(&rim_shape, r.enabled);
    } else {
        let mut outline: Vec<Pos2> = rim_shape.iter().map(|&(x, y)| f.at(x, y)).collect();
        outline.extend(outline.first().copied());
        f.p.extend(egui::Shape::dashed_line(&outline, Stroke::new(1.0, f.t.form_dim), 3.0, 2.0));
    }
    let axis = [f.at(cx, 0.0), f.at(cx, plate + 6.0)];
    f.p.extend(egui::Shape::dashed_line_with_offset(&axis, Stroke::new(0.75, f.t.form_dim), &[6.0, 1.0], &[2.0, 2.0], 0.0));
    f.plate(plate);
    let right = foot.max(edge_top).max(rim_out) + 6.0;
    f.hdim(1, (rim_in, rim_out), rim_top - 9.0, Some((rim_top, rim_top)), (rim_out + 13.0, rim_top - 9.0));
    f.vdim(2, right, (rim_top, raft_top), Some((rim_out, edge_top)), (right + 13.0, (rim_top + raft_top) / 2.0));
    f.vdim(3, right, (raft_top, plate), Some((edge_top, foot)), (right + 13.0, (raft_top + plate) / 2.0));
    // The edge's angle with the plate: a chamfer's opens inwards, an undercut's outwards.
    let radius = 20.0;
    let towards = if edge_top <= foot { -1.0 } else { 1.0 };
    if r.edge != RaftEdge::Straight {
        let angle = thick.atan2((foot - edge_top).abs().max(0.01));
        let arc: Vec<Pos2> =
            (0..=8).map(|i| angle * i as f32 / 8.0).map(|a| f.at(foot + towards * radius * a.cos(), plate - radius * a.sin())).collect();
        f.p.add(egui::Shape::line(arc, f.ink(4)));
    }
    let marker = if towards < 0.0 { foot - radius - 20.0 } else { foot - 20.0 };
    ui_kit::figure_marker(f.p, f.t, 4, f.at(marker, plate - 11.0), f.hot(4));
    f.hdim(5, (base_r, edge_top), plate + 10.0, Some((raft_top, raft_top)), (edge_top + 13.0, plate + 10.0));
}

/// A tab's figure, in points from its top left; dimensions are numbered as the fields under it.
struct Fig<'a> {
    p: &'a Painter,
    t: &'a Tokens,
    rect: Rect,
    slots: &'a [FigureSlot],
}

impl Fig<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.rect.min + vec2(x, y)
    }

    /// Whether field `n` (from 1) is hovered, dragged or edited.
    fn hot(&self, n: usize) -> bool {
        n.checked_sub(1).and_then(|i| self.slots.get(i)).is_some_and(|s| s.hot)
    }

    fn ink(&self, n: usize) -> Stroke {
        if self.hot(n) { Stroke::new(1.6, self.t.form_primary) } else { Stroke::new(1.0, self.t.form_dim) }
    }

    fn lit(t: &Tokens) -> Stroke {
        Stroke::new(1.2, t.form_primary)
    }

    fn line(&self, a: (f32, f32), b: (f32, f32), stroke: Stroke) {
        self.p.line_segment([self.at(a.0, a.1), self.at(b.0, b.1)], stroke);
    }

    /// A convex part: lit, the tab's own; faded, a neighbour drawn for where it sits.
    fn part(&self, points: &[(f32, f32)], lit: bool) {
        let points = points.iter().map(|&(x, y)| self.at(x, y)).collect();
        let (fill, stroke) = if lit {
            (self.t.accent_soft, Self::lit(self.t))
        } else {
            (self.t.selected_bg.gamma_multiply(0.5), Stroke::new(1.0, self.t.form_dim.gamma_multiply(0.5)))
        };
        self.p.add(egui::Shape::convex_polygon(points, fill, stroke));
    }

    /// A break across a part at `y`: it goes on past the figure.
    fn cut(&self, x0: f32, x1: f32, y: f32) {
        let points = (0..=5).map(|i| self.at(x0 + (x1 - x0) * i as f32 / 5.0, y + if i % 2 == 1 { 2.5 } else { -2.5 })).collect();
        self.p.add(egui::Shape::line(points, Stroke::new(1.0, self.t.form_dim)));
    }

    /// The model above `surface`, hatched, across the figure.
    fn hatch(&self, surface: f32) {
        let model = Rect::from_min_max(self.at(0.0, 0.0), self.at(self.rect.width(), surface));
        self.p.rect_filled(model, 0.0, self.t.dialog_rule);
        let hatch = self.p.with_clip_rect(model);
        let mut x = model.left() - model.height();
        while x < model.right() {
            hatch.line_segment([pos2(x, model.bottom()), pos2(x + model.height(), model.top())], Stroke::new(0.75, self.t.border));
            x += 6.0;
        }
        self.line((0.0, surface), (self.rect.width(), surface), Stroke::new(1.0, self.t.form_ink));
    }

    fn plate(&self, y: f32) {
        self.line((0.0, y), (self.rect.width(), y), Stroke::new(1.5, self.t.form_ink));
    }

    fn extension(&self, a: (f32, f32), b: (f32, f32)) {
        self.p.extend(egui::Shape::dashed_line(&[self.at(a.0, a.1), self.at(b.0, b.1)], Stroke::new(0.75, self.t.form_dim), 2.0, 2.0));
    }

    /// Field `n`'s width from `x.0` to `x.1` at `y`, its extension lines down or up from `from`,
    /// its number at `marker`.
    fn hdim(&self, n: usize, x: (f32, f32), y: f32, from: Option<(f32, f32)>, marker: (f32, f32)) {
        let ink = self.ink(n);
        if let Some(from) = from {
            for (ex, ey) in [(x.0, from.0), (x.1, from.1)] {
                self.extension((ex, ey), (ex, y + if y > ey { 3.0 } else { -3.0 }));
            }
        }
        self.line((x.0, y), (x.1, y), ink);
        for ex in [x.0, x.1] {
            self.line((ex, y - 3.5), (ex, y + 3.5), ink);
        }
        ui_kit::figure_marker(self.p, self.t, n, self.at(marker.0, marker.1), self.hot(n));
    }

    /// Field `n`'s height at `x` from `y.0` to `y.1`, its extension lines across from `from`, its
    /// number at `marker`.
    fn vdim(&self, n: usize, x: f32, y: (f32, f32), from: Option<(f32, f32)>, marker: (f32, f32)) {
        let ink = self.ink(n);
        if let Some(from) = from {
            for (ex, ey) in [(from.0, y.0), (from.1, y.1)] {
                self.extension((ex, ey), (x + if x > ex { 3.0 } else { -3.0 }, ey));
            }
        }
        self.line((x, y.0), (x, y.1), ink);
        for ey in [y.0, y.1] {
            self.line((x - 3.5, ey), (x + 3.5, ey), ink);
        }
        ui_kit::figure_marker(self.p, self.t, n, self.at(marker.0, marker.1), self.hot(n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;
    use crate::transform;

    fn app_with_a_model() -> (ResinApp, u64) {
        let dir = std::env::temp_dir().join(format!("resin-ui-settings-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tetra.stl");
        let tri = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| {
            format!(
                "facet normal 0 0 0\nouter loop\nvertex {:?} {:?} {:?}\nvertex {:?} {:?} {:?}\nvertex {:?} {:?} {:?}\nendloop\nendfacet\n",
                a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]
            )
        };
        let (o, x, y, z) = ([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0]);
        let text = format!("solid t\n{}{}{}{}endsolid t\n", tri(o, y, x), tri(o, x, z), tri(o, z, y), tri(x, y, z));
        std::fs::write(&path, text).unwrap();
        let mut app = ResinApp::build(Prefs::default(), &[]);
        let id = app.run("file.import_stl", json!({ "path": path, "fit": false })).unwrap()["id"].as_u64().unwrap();
        std::fs::remove_dir_all(dir).ok();
        (app, id)
    }

    fn key(k: egui::Key) -> egui::Event {
        egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    /// One frame of the card and its confirmation, with these events, on a screen tall enough
    /// that the card does not scroll: its last row (Assign) stays where a click can reach it.
    fn frame(ctx: &egui::Context, app: &mut ResinApp, events: Vec<egui::Event>) {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 1000.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| panel(app, ui.ctx()));
        out.textures_delta.clear();
    }

    fn shown(ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.id == egui::Id::unique(CARD_ID)))
    }

    #[test]
    fn support_edition_shows_the_card_and_cancels_an_open_tool() {
        let (mut app, id) = app_with_a_model();
        app.run("model.select", json!({ "ids": [id] }));
        let (depth, start) = (app.session.undo_depth(), app.session.scene.models()[0].placement);
        transform::open(&mut app, transform::Op::Move);
        app.session.begin_step();
        app.run("model.place", json!({ "models": [{ "id": id, "position": [40, 0, 0] }] }));
        app.session.end_step();
        assert_eq!(app.session.undo_depth(), depth + 1);

        app.set_mode(EditMode::Support);
        assert!(app.tool.is_none(), "the tool is put away");
        assert_eq!(app.session.scene.models()[0].placement, start, "as its Cancel does");
        assert_eq!(app.session.undo_depth(), depth, "and its steps go");
        let ctx = egui::Context::default();
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        assert!(shown(&ctx));

        app.set_mode(EditMode::Object);
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        assert!(!shown(&ctx));
    }

    #[test]
    fn the_card_has_no_footer_and_esc_leaves_it() {
        let ctx = egui::Context::default();
        let t = Tokens::for_dark(false);
        let height = |buttons| {
            let mut action = Action::None;
            let mut out = ctx.run_ui(egui::RawInput { events: vec![key(egui::Key::Escape)], ..Default::default() }, |ui| {
                let card = Card {
                    id: egui::Id::unique(("card", format!("{buttons:?}"))),
                    title: "",
                    icon: "",
                    at: Pos2::ZERO,
                    bounds: None,
                    width: 200.0,
                    buttons,
                };
                action = card.show(ui.ctx(), &t, |ui| {
                    ui.label("x");
                });
            });
            out.textures_delta.clear();
            let rect = ctx.memory(|m| m.area_rect(egui::Id::unique(("card", format!("{buttons:?}"))))).unwrap();
            (rect.height(), action)
        };
        let (permanent, action) = height(Buttons::None);
        let (tool, cancel) = height(Buttons::OkCancel { ok_enabled: true });
        assert_eq!((action, cancel), (Action::None, Action::Cancel), "Esc cancels a tool, not a permanent panel");
        assert!((tool - permanent - FORM_FOOTER_HEIGHT).abs() < 1.0, "{tool} {permanent}");

        let (mut app, _) = app_with_a_model();
        app.set_mode(EditMode::Support);
        let ctx = egui::Context::default();
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![key(egui::Key::Escape)]);
        frame(&ctx, &mut app, vec![]);
        assert!(shown(&ctx) && app.mode == EditMode::Support);
    }

    #[test]
    fn switching_tabs_changes_no_setting() {
        let (mut app, _) = app_with_a_model();
        app.set_mode(EditMode::Support);
        let ctx = egui::Context::default();
        // A window's first frame only sizes it.
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        let card = ctx.memory(|m| m.area_rect(egui::Id::unique(CARD_ID))).unwrap();
        // The tab strip is the body's first row: under the header, inside the 12 pt margin.
        let width = (card.width() - 2.0 * SPACE_12) / TABS.len() as f32;
        let at = pos2(card.left() + SPACE_12 + width * 2.5, card.top() + FORM_HEADER_HEIGHT + SPACE_12 + CONTROL_HEIGHT / 2.0);
        let (settings, depth) = (*app.session.support_settings(), app.session.undo_depth());
        let button =
            |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]);
        frame(&ctx, &mut app, vec![button(true)]);
        frame(&ctx, &mut app, vec![button(false)]);
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.settings_tab, PILLAR_BASE);
        assert_eq!((*app.session.support_settings(), app.session.undo_depth()), (settings, depth));
        assert_eq!(app.prefs.support_settings, settings);
    }

    #[test]
    fn a_field_edit_makes_no_undo_step_and_is_kept_in_the_preferences() {
        let (mut app, id) = app_with_a_model();
        app.run("support.add", json!({ "model": id, "point": [1, 1, 0] }));
        let (undo, redo) = (app.session.undo_depth(), app.session.redo_depth());
        let mut p = app.session.support_settings().current();
        let before = p;
        p.tip.length = 2.9;
        p.pillar.shape = PillarShape::Prism;
        configure(&mut app, changes(&before, &p).unwrap());
        assert_eq!((app.session.undo_depth(), app.session.redo_depth()), (undo, redo));
        assert_eq!(app.prefs.support_settings.medium.tip.length, 2.9);
        assert_eq!(app.prefs.support_settings.medium.pillar.shape, PillarShape::Prism);
        assert_eq!(app.prefs.support_settings, *app.session.support_settings());
        // So does one run from elsewhere (a script).
        app.run("support.configure", json!({ "preset": "light", "pillar_base": { "height": 0.9 } }));
        assert_eq!(app.prefs.support_settings.light.pillar_base.height, 0.9);
        assert_eq!(changes(&p, &p), None);
    }

    #[test]
    fn restore_defaults_waits_for_its_confirmation_and_resets_the_active_preset_only() {
        let (mut app, _) = app_with_a_model();
        app.set_mode(EditMode::Support);
        app.run("support.configure", json!({ "tip": { "length": 2.9 } }));
        app.run("support.configure", json!({ "preset": "light", "tip": { "length": 2.8 } }));
        let edited = *app.session.support_settings();
        let ctx = egui::Context::default();

        // Restore defaults opens the question; Esc answers Cancel.
        app.confirm_reset = true;
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        assert_eq!(*app.session.support_settings(), edited, "nothing until confirmed");
        assert!(app.confirm_reset);
        frame(&ctx, &mut app, vec![key(egui::Key::Escape)]);
        assert!(!app.confirm_reset);
        assert_eq!(*app.session.support_settings(), edited);

        // Asked again and confirmed (Enter, as the Restore button): the active preset only.
        app.confirm_reset = true;
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![key(egui::Key::Enter)]);
        assert!(!app.confirm_reset);
        let s = *app.session.support_settings();
        assert_eq!(s.medium, PresetId::Medium.defaults().sizes());
        assert_eq!(s.light, edited.light);
        assert_eq!(app.prefs.support_settings, s);
    }

    /// Assign, the card's last row, makes the selected supports follow the preset in use: one
    /// step, then dimmed with nothing left to change.
    #[test]
    fn assign_makes_the_selected_supports_follow_the_preset_in_use() {
        let (mut app, id) = app_with_a_model();
        let add = |app: &mut ResinApp, x: f64| app.run("support.add", json!({ "model": id, "point": [x, 1, 0] })).unwrap()["id"].as_u64().unwrap();
        let (a, b) = (add(&mut app, 1.0), add(&mut app, 2.0));
        app.set_mode(EditMode::Support);
        app.run("support.configure", json!({ "active": "light" }));
        assert_eq!(assignable(&app, PresetId::Light), 0, "nothing selected");
        app.run("support.select", json!({ "ids": [a] }));
        assert_eq!(assignable(&app, PresetId::Light), 1);
        assert_eq!(assignable(&app, PresetId::Medium), 0, "it follows Medium already");

        let ctx = egui::Context::default();
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        let card = ctx.memory(|m| m.area_rect(egui::Id::unique(CARD_ID))).unwrap();
        let at = pos2(card.center().x, card.bottom() - SPACE_12 - CONTROL_HEIGHT / 2.0);
        let button =
            |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let click = |ctx: &egui::Context, app: &mut ResinApp| {
            frame(ctx, app, vec![egui::Event::PointerMoved(at)]);
            frame(ctx, app, vec![button(true)]);
            frame(ctx, app, vec![button(false)]);
            frame(ctx, app, vec![]);
        };
        let depth = app.session.undo_depth();
        click(&ctx, &mut app);
        let presets = |app: &ResinApp| app.session.scene.supports().iter().map(|s| (s.id, s.preset)).collect::<Vec<_>>();
        assert_eq!(presets(&app), [(a, PresetId::Light), (b, PresetId::Medium)]);
        assert_eq!((app.session.undo_depth(), app.session.undo_command()), (depth + 1, Some("support.assign_preset")));
        assert_eq!(app.session.support_settings().active, PresetId::Light, "the strip is left alone");
        // Dimmed now: a click does nothing.
        click(&ctx, &mut app);
        assert_eq!(app.session.undo_depth(), depth + 1);
    }

    /// On the Raft tab, Restore defaults puts back the raft, which is every preset's, and no preset.
    #[test]
    fn restore_on_the_raft_tab_restores_the_raft_alone() {
        let (mut app, _) = app_with_a_model();
        app.set_mode(EditMode::Support);
        app.run("support.configure", json!({ "tip": { "length": 2.9 }, "raft": { "thickness": 2.0 } }));
        app.settings_tab = RAFT;
        let ctx = egui::Context::default();
        app.confirm_reset = true;
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![key(egui::Key::Enter)]);
        let s = *app.session.support_settings();
        assert_eq!((s.raft, s.medium.tip.length), (resin_engine::Raft::default(), 2.9));
    }

    #[test]
    fn every_card_word_is_in_the_catalog() {
        for id in TABS.into_iter().chain(PresetId::ALL.map(preset_label)).chain(["supports.assign_selection", "supports.reset_raft_confirm"]) {
            assert!(i18n::has(id), "{id}");
        }
        for form in ["supports.assign.one", "supports.assign.other"] {
            assert!(i18n::has(form), "{form}");
        }
        for s in ContactShape::ALL {
            assert!(i18n::has(contact_name(s).1));
        }
        for s in PillarShape::ALL {
            assert!(i18n::has(pillar_name(s).1));
        }
        for e in RaftEdge::ALL {
            assert!(i18n::has(edge_name(e).1));
        }
    }
}
