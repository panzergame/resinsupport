//! The print settings card: the printer profile and how the resin is exposed and the plate moves,
//! on five tabs (Printer; Bottom Layers and Regular Layers, each with its layers' height; Slicing,
//! with the gamma's curve and, row by row, the selected model's own value ([`Overrides`]); Resin,
//! for the estimates). Each tab starts with its Preset row ([`ui_kit::PresetRow`]): the Printer tab's
//! printer presets (the printer's name is the preset's, so it has no None), the three layer and
//! slicing tabs' one slicing preset row, the Resin tab's resin presets. While the user has no
//! preset of the tab's kind, the row's Create preset is all the tab shows: the first preset is
//! made from the kind's built-in settings, which is how a kind goes back to them. The plate's
//! travel shows each phase's value side by side, slow then fast; with dynamic lift, the regular
//! layers' slow phase shows its small-area and large-area values, under the areas they hold
//! for, and the sliced job's range of peeled areas. Every edit runs
//! `print.configure` at once; the configuration is not an undo step, and `ResinApp::run` keeps it
//! in the preferences. Shown for as long as the Slice edit mode lasts, and only then: nothing
//! else opens or closes it.

use std::sync::OnceLock;

use egui::{Rect, Sense, Stroke, pos2, vec2};
use resin_engine::slice::{ANTI_ALIASING, CtbFormat, Field, FileFormat, GROUPS, Motion, SlicedJob, Slicing, SlicingOverride, field};
use resin_engine::{PresetKind, PrintConfig, PrinterPresetKind};
use serde_json::{Value, json};

use crate::theme::Tokens;
use crate::theme::metrics::*;
use crate::ui_kit::Tip as _;
use crate::ui_kit::{self, Buttons, Card, PresetAction, PresetRow};
use crate::{EditMode, ResinApp, i18n};

/// The card's tabs: the catalog ids of their names, in order.
pub const TABS: [&str; 5] = ["printing.tab.printer", "printing.tab.bottom", "printing.tab.regular", "printing.tab.slicing", "printing.tab.resin"];
const PRINTER: usize = 0;
const BOTTOM: usize = 1;
const REGULAR: usize = 2;
pub(crate) const SLICING: usize = 3;

/// The anti-aliasing choices' names: the levels, as [`ANTI_ALIASING`], then exact coverage.
const ANTI_ALIASING_NAMES: [(&str, &str); 5] = [
    ("1", "printing.anti_aliasing.off"),
    ("2", "printing.anti_aliasing.2"),
    ("4", "printing.anti_aliasing.4"),
    ("8", "printing.anti_aliasing.8"),
    (EXACT, "printing.anti_aliasing.exact"),
];

/// The Z anti-aliasing choices' names, as [`ANTI_ALIASING`].
const ANTI_ALIASING_Z_NAMES: [(&str, &str); 4] = [
    ("1", "printing.anti_aliasing.off"),
    ("2", "printing.anti_aliasing_z.2"),
    ("4", "printing.anti_aliasing_z.4"),
    ("8", "printing.anti_aliasing_z.8"),
];

/// The anti-aliasing choice that sets `slicing.exact`.
const EXACT: &str = "exact";

/// The CTB row's choices: encrypted, or plain in one of the versions written.
const CTB_FORMAT_NAMES: [(&str, &str); 5] = [
    ("encrypted", "printing.printer.ctb_format.encrypted"),
    ("v2", "printing.printer.ctb_format.v2"),
    ("v3", "printing.printer.ctb_format.v3"),
    ("v4", "printing.printer.ctb_format.v4"),
    ("v5", "printing.printer.ctb_format.v5"),
];

/// The CTB row's choice for `p`: `encrypted`, or `v` and the plain CTB's version (2 without one).
fn ctb_choice(p: &resin_engine::slice::PrinterProfile) -> String {
    match p.ctb_format {
        CtbFormat::Encrypted => "encrypted".into(),
        CtbFormat::V2 => format!("v{}", p.file_version.unwrap_or(2)),
    }
}

pub(crate) const CARD_ID: &str = "print_settings";

/// A preset row of the card: its row id, which is also its kind's command area
/// (`slicing.preset.save`), its tooltip, and the groups of the print configuration its presets
/// hold. The slicing row is one row on three tabs.
struct PresetKindRow {
    row: &'static str,
    tip: &'static str,
    search_hint: &'static str,
    groups: &'static [&'static str],
}

const PRINTER_PRESETS: PresetKindRow =
    PresetKindRow { row: "printer", tip: "printing.preset.printer_tip", search_hint: "printing.preset.search_printer", groups: &["printer"] };
const SLICING_PRESETS: PresetKindRow = PresetKindRow {
    row: "slicing",
    tip: "printing.preset.slicing_tip",
    search_hint: "printing.preset.search_slicing",
    groups: &["layers", "exposure", "motion", "slicing"],
};
const RESIN_PRESETS: PresetKindRow =
    PresetKindRow { row: "resin", tip: "printing.preset.resin_tip", search_hint: "printing.preset.search_resin", groups: &["estimates"] };
const PRESET_ROWS: [&PresetKindRow; 3] = [&PRINTER_PRESETS, &SLICING_PRESETS, &RESIN_PRESETS];

impl PresetKindRow {
    /// The names of the user's presets of this kind, and the one `c` follows.
    fn names<'a>(&self, libraries: &resin_engine::PresetLibraries, c: &'a PrintConfig) -> (Vec<String>, Option<&'a str>) {
        match self.row {
            "printer" => (libraries.printer.presets().iter().map(|p| p.name.clone()).collect(), Some(c.printer.name.as_str())),
            "slicing" => (libraries.slicing.presets().iter().map(|p| p.name.clone()).collect(), c.presets.slicing.as_deref()),
            _ => (libraries.resin.presets().iter().map(|p| p.name.clone()).collect(), c.presets.resin.as_deref()),
        }
    }

    /// The row for `c`'s presets of this kind; what the user did with it.
    /// The names of the kind's bundled presets: the printers ResinSupport comes with.
    fn bundled(&self) -> &'static [String] {
        static PRINTERS: OnceLock<Vec<String>> = OnceLock::new();
        match self.row {
            "printer" => PRINTERS.get_or_init(|| PrinterPresetKind::bundled().iter().map(|p| p.name.clone()).collect()),
            _ => &[],
        }
    }

    fn show(&self, ui: &mut egui::Ui, t: &Tokens, names: &[String], followed: Option<&str>, rows: &mut ui_kit::PresetRows) -> Option<PresetAction> {
        let row = PresetRow {
            row: self.row,
            label: i18n::tr("printing.preset"),
            tip: i18n::tr(self.tip),
            names,
            bundled: self.bundled(),
            own_caption: i18n::tr("printing.preset.own"),
            search_hint: i18n::tr(self.search_hint),
            followed,
        };
        row.show(ui, t, rows.state(self.row))
    }

    /// `print.configure`'s parameters putting this kind's groups back to their built-in values,
    /// the printer's name aside (the first preset gives it).
    fn defaults(&self) -> Value {
        let built_in = serde_json::to_value(PrintConfig::default()).unwrap_or_default();
        let mut out = serde_json::Map::new();
        for group in self.groups {
            let mut fields = built_in.get(*group).cloned().unwrap_or_default();
            if let Some(o) = fields.as_object_mut() {
                o.remove("name");
            }
            out.insert((*group).into(), fields);
        }
        Value::Object(out)
    }

    /// Run `action` as this kind's command: a pick through `print.configure`, the rest through
    /// `<kind>.preset.*`.
    fn run(&self, app: &mut ResinApp, action: PresetAction) {
        let kind = self.row;
        match action {
            PresetAction::Pick(name) => configure(app, json!({ "presets": { kind: name } })),
            PresetAction::Save(name) => {
                app.run(&format!("{kind}.preset.save"), json!({ "name": name }));
            }
            PresetAction::Create(name) => {
                if app.run("print.configure", self.defaults()).is_some() {
                    app.run(&format!("{kind}.preset.save"), json!({ "name": name }));
                }
            }
            PresetAction::Rename { from, to } => {
                app.run(&format!("{kind}.preset.rename"), json!({ "name": from, "to": to }));
            }
            PresetAction::Delete(name) => {
                app.run(&format!("{kind}.preset.delete"), json!({ "name": name }));
            }
        }
    }
}

/// Run `print.configure` with `params`: what every field of the card does.
pub(crate) fn configure(app: &mut ResinApp, params: Value) {
    app.run("print.configure", params);
}

/// The card while it is open.
pub fn panel(app: &mut ResinApp, ctx: &egui::Context) {
    if app.mode != EditMode::Slice {
        for r in PRESET_ROWS {
            app.preset_rows.close(r.row);
        }
        return;
    }
    let t = Tokens::for_dark(ctx.global_style().visuals.dark_mode);
    let at = crate::models_card::beside(app);
    let before = app.session.print_config().clone();
    let mut c = before.clone();
    let mut tab = app.print_tab.min(TABS.len() - 1);
    let target = crate::object_slicing::target(app);
    let model = target.and_then(|(id, index)| {
        let m = app.session.scene.model(id)?;
        Some((m.slicing, i18n::format("printing.object.title", &[("name", &crate::object_label::titled(m)), ("index", &index)])))
    });
    let mut overrides = Overrides::new(&before, model);
    let peeled = app.session.job().and_then(|j| peeled_range(&j.sliced));
    let mut preset_rows = std::mem::take(&mut app.preset_rows);
    let mut preset = None;
    let libraries = app.session.presets().clone();
    let card = Card {
        id: egui::Id::unique(CARD_ID),
        title: i18n::tr("printing.title"),
        icon: "settings",
        at,
        bounds: app.viewport_rect,
        width: FORM_TABBED_CARD_WIDTH,
        buttons: Buttons::None,
    };
    card.show(ctx, &t, |ui| {
        let tabs = TABS.map(i18n::tr);
        ui_kit::segmented(ui, &t, &mut tab, &tabs);
        let kind = match tab {
            PRINTER => &PRINTER_PRESETS,
            BOTTOM | REGULAR | SLICING => &SLICING_PRESETS,
            _ => &RESIN_PRESETS,
        };
        let (names, followed) = kind.names(&libraries, &before);
        preset = kind.show(ui, &t, &names, followed, &mut preset_rows).map(|a| (kind, a));
        if names.is_empty() && kind.bundled().is_empty() {
            return;
        }
        match tab {
            PRINTER => printer_rows(ui, &t, &mut c),
            BOTTOM => {
                rows(ui, &t, &mut c, BOTTOM_ROWS);
                pairs(ui, &t, &mut c, BOTTOM_MOTION, false);
            }
            REGULAR => {
                rows(ui, &t, &mut c, REGULAR_ROWS);
                let m = &mut c.settings.motion;
                ui_kit::check_row(
                    ui,
                    &t,
                    i18n::tr("printing.motion.dynamic_lift"),
                    i18n::tr("printing.motion.dynamic_lift.help"),
                    &mut m.dynamic_lift,
                );
                let dynamic = m.dynamic_lift;
                pairs(ui, &t, &mut c, REGULAR_MOTION, dynamic);
                if let (true, Some((min, max))) = (dynamic, peeled) {
                    let (min, max) = (format!("{min:.1}"), format!("{max:.1}"));
                    ui_kit::hint(ui, &t, &i18n::format("printing.motion.peeled_range", &[("min", &min), ("max", &max)]));
                }
            }
            SLICING => {
                slicing_rows(ui, &t, &mut c, &mut overrides);
                if let Some(name) = overrides.name_with_own() {
                    let clear = ui_kit::action_row(ui, &t, &i18n::format("printing.object.clear_all", &[("name", &name)]));
                    if clear.tip(i18n::format("printing.object.clear_all.help", &[("name", &name)])).clicked() {
                        overrides.cleared = resin_engine::slice::SLICING_KEYS.to_vec();
                    }
                    ui_kit::hint(ui, &t, &i18n::format("printing.object.hint", &[("name", &name)]));
                }
            }
            _ => rows(ui, &t, &mut c, RESIN_ROWS),
        }
        if !(tab == PRINTER && c.bundled_printer().is_some()) {
            ui_kit::hint(ui, &t, i18n::tr("printing.hint"));
        }
    });
    app.print_tab = tab;
    app.preset_rows = preset_rows;
    if let Some(edit) = changes(&before, &c) {
        configure(app, edit);
    }
    if let (Some((id, _)), Some(mut edit)) = (target, overrides.edits(&before.settings.slicing)) {
        edit["ids"] = json!([id]);
        // A dragged or typed value is one step: the app closes it once the gesture is over.
        app.session.begin_step();
        app.run("model.slicing", edit);
    }
    if let Some((kind, action)) = preset {
        kind.run(app, action);
    }
}

/// `print.configure`'s parameters for what differs from `before` to `after`.
fn changes(before: &PrintConfig, after: &PrintConfig) -> Option<Value> {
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

/// A number field: which setting, how it shows and drags.
struct Num {
    label: &'static str,
    help: Option<&'static str>,
    /// Whether the field can be edited, from the other settings; always when `None`.
    when: Option<fn(&PrintConfig) -> bool>,
    group: &'static str,
    key: &'static str,
    suffix: &'static str,
    decimals: usize,
    speed: f64,
}

const fn num(label: &'static str, group: &'static str, key: &'static str, suffix: &'static str, decimals: usize, speed: f64) -> Num {
    Num { label, help: None, when: None, group, key, suffix, decimals, speed }
}

impl Num {
    const fn help(self, help: &'static str) -> Num {
        Num { help: Some(help), ..self }
    }

    const fn when(self, when: fn(&PrintConfig) -> bool) -> Num {
        Num { when: Some(when), ..self }
    }

    /// A row with the setting's drag field, in its range.
    fn row(&self, ui: &mut egui::Ui, t: &Tokens, c: &mut PrintConfig) {
        let Some(f) = field(self.group, self.key) else { return };
        ui_kit::row(ui, t, i18n::tr(self.label), |ui| self.field(ui, f, c));
    }

    /// [`Num::row`] on the Slicing tab, beside the selected model's own value.
    fn slicing_row(&self, ui: &mut egui::Ui, t: &Tokens, c: &mut PrintConfig, overrides: &mut Overrides) {
        let Some(f) = field(self.group, self.key) else { return };
        overrides.row(ui, t, i18n::tr(self.label), &[f.key], c, |ui, c, _| self.field(ui, f, c));
    }

    /// The drag field of `f` in `c`, editable while `when` says so.
    fn field(&self, ui: &mut egui::Ui, f: &Field, c: &mut PrintConfig) {
        let Some(mut v) = f.get(&c.printer, &c.settings) else { return };
        let enabled = self.when.is_none_or(|when| when(c));
        let decimals = if f.integer { 0 } else { self.decimals };
        let response = ui.add_enabled_ui(enabled, |ui| ui_kit::number_field(ui, &mut v, f.min..=f.max, self.speed, self.suffix, decimals)).inner;
        let changed = response.changed();
        if let Some(help) = self.help {
            response.tip_always(i18n::tr(help));
        }
        if changed {
            f.set(&mut c.printer, &mut c.settings, if f.integer { v.round() } else { v });
        }
    }
}

const PRINTER_ROWS: &[Num] = &[
    num("printing.printer.resolution_x", "printer", "resolution_x", " px", 0, 1.0),
    num("printing.printer.resolution_y", "printer", "resolution_y", " px", 0, 1.0),
    num("printing.printer.display_x", "printer", "display_x", " mm", 3, 0.1),
    num("printing.printer.display_y", "printer", "display_y", " mm", 3, 0.1),
    num("printing.printer.build_height", "printer", "build_height", " mm", 2, 0.5),
];

/// The bottom layers' values; a row's name is its regular twin's, the tab says which.
const BOTTOM_ROWS: &[Num] = &[
    num("printing.layers.height", "layers", "bottom_height", " mm", 3, 0.001).help("printing.layers.bottom_height.help"),
    num("printing.layers.bottom_count", "layers", "bottom_count", "", 0, 0.1).help("printing.layers.bottom_count.help"),
    num("printing.layers.transition_count", "layers", "transition_count", "", 0, 0.1).help("printing.layers.transition_count.help"),
    num("printing.exposure.normal", "exposure", "bottom", " s", 2, 0.1),
    num("printing.exposure.light_off", "exposure", "bottom_light_off", " s", 2, 0.05).help("printing.exposure.light_off.help"),
    num("printing.exposure.power", "exposure", "bottom_power", "", 0, 1.0).help("printing.exposure.power.help"),
];

const REGULAR_ROWS: &[Num] = &[
    num("printing.layers.height", "layers", "height", " mm", 3, 0.001).help("printing.layers.height.help"),
    num("printing.exposure.normal", "exposure", "normal", " s", 2, 0.05),
    num("printing.exposure.light_off", "exposure", "light_off", " s", 2, 0.05).help("printing.exposure.light_off.help"),
    num("printing.exposure.power", "exposure", "power", "", 0, 1.0).help("printing.exposure.power.help"),
];

/// One phase's value in a [`Pair`]: a `motion` setting, or one worked out from the others and
/// shown read-only.
#[derive(Clone, Copy)]
enum Phase {
    Setting(&'static str),
    Derived(fn(&Motion) -> f64),
}

/// A travel row: its slow phase's value and its fast phase's, under the Slow and Fast heading.
/// With dynamic lift, the slow phase's small-area setting comes first, or the slow value spans
/// both slow columns when the row has none.
struct Pair {
    label: &'static str,
    help: Option<&'static str>,
    fast: Phase,
    slow: Phase,
    small: Option<&'static str>,
    /// Below the setting's own maximum, from the others.
    slow_max: Option<fn(&Motion) -> f64>,
    suffix: &'static str,
    decimals: usize,
    speed: f64,
}

const fn pair(label: &'static str, fast: Phase, slow: Phase, suffix: &'static str, decimals: usize, speed: f64) -> Pair {
    Pair { label, help: None, fast, slow, small: None, slow_max: None, suffix, decimals, speed }
}

impl Pair {
    const fn help(self, help: &'static str) -> Pair {
        Pair { help: Some(help), ..self }
    }

    const fn slow_max(self, max: fn(&Motion) -> f64) -> Pair {
        Pair { slow_max: Some(max), ..self }
    }

    const fn small(self, key: &'static str) -> Pair {
        Pair { small: Some(key), ..self }
    }

    fn row(&self, ui: &mut egui::Ui, t: &Tokens, c: &mut PrintConfig, dynamic: bool) {
        ui_kit::row(ui, t, i18n::tr(self.label), |ui| {
            if !dynamic {
                let width = column_width(ui, 2);
                self.phase(ui, width, c, self.slow, self.slow_max);
                self.phase(ui, width, c, self.fast, None);
                return;
            }
            let width = column_width(ui, 3);
            match self.small {
                Some(key) => {
                    self.phase(ui, width, c, Phase::Setting(key), None);
                    self.phase(ui, width, c, self.slow, self.slow_max);
                }
                None => self.phase(ui, 2.0 * width + ui.spacing().item_spacing.x, c, self.slow, self.slow_max),
            }
            self.phase(ui, width, c, self.fast, None);
        });
    }

    fn phase(&self, ui: &mut egui::Ui, width: f32, c: &mut PrintConfig, phase: Phase, max: Option<fn(&Motion) -> f64>) {
        let help = |r: egui::Response| match self.help {
            Some(help) => r.tip_always(i18n::tr(help)),
            None => r,
        };
        match phase {
            Phase::Derived(get) => {
                let mut v = get(&c.settings.motion);
                let only = v..=v;
                help(cell(ui, width, |ui| {
                    ui.add_enabled_ui(false, |ui| ui_kit::number_field(ui, &mut v, only, 0.0, self.suffix, self.decimals)).inner
                }));
            }
            Phase::Setting(key) => {
                let Some(f) = field("motion", key) else { return };
                let Some(mut v) = f.get(&c.printer, &c.settings) else { return };
                let max = max.map_or(f.max, |m| m(&c.settings.motion).clamp(f.min, f.max));
                if help(cell(ui, width, |ui| ui_kit::number_field(ui, &mut v, f.min..=max, self.speed, self.suffix, self.decimals))).changed() {
                    f.set(&mut c.printer, &mut c.settings, v);
                }
            }
        }
    }
}

/// One of `n` equal columns of a row's control column.
fn column_width(ui: &egui::Ui, n: u8) -> f32 {
    let n = f32::from(n.max(1));
    ((ui.available_width() - ui.spacing().item_spacing.x * (n - 1.0)) / n).max(0.0)
}

/// `add`'s control in a phase's share of the row.
fn cell(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> egui::Response) -> egui::Response {
    ui.allocate_ui_with_layout(vec2(width, CONTROL_HEIGHT), egui::Layout::left_to_right(egui::Align::Center), add).inner
}

fn regular_retract_fast(m: &Motion) -> f64 {
    m.regular().retract_distance_fast()
}

fn regular_lift(m: &Motion) -> f64 {
    m.regular().lift_distance()
}

fn bottom_retract_fast(m: &Motion) -> f64 {
    m.bottom().retract_distance_fast()
}

fn bottom_lift(m: &Motion) -> f64 {
    m.bottom().lift_distance()
}

const BOTTOM_MOTION: &[Pair] = &[
    pair("printing.motion.lift_distance", Phase::Setting("bottom_lift_distance_fast"), Phase::Setting("bottom_lift_distance_slow"), " mm", 2, 0.1)
        .help("printing.motion.lift_distance.help"),
    pair("printing.motion.lift_speed", Phase::Setting("bottom_lift_speed_fast"), Phase::Setting("bottom_lift_speed_slow"), " mm/min", 0, 5.0),
    pair("printing.motion.retract_distance", Phase::Derived(bottom_retract_fast), Phase::Setting("bottom_retract_distance_slow"), " mm", 2, 0.1)
        .help("printing.motion.retract_distance.help")
        .slow_max(bottom_lift),
    pair(
        "printing.motion.retract_speed",
        Phase::Setting("bottom_retract_speed_fast"),
        Phase::Setting("bottom_retract_speed_slow"),
        " mm/min",
        0,
        5.0,
    ),
];

const REGULAR_MOTION: &[Pair] = &[
    pair("printing.motion.lift_distance", Phase::Setting("lift_distance_fast"), Phase::Setting("lift_distance_slow"), " mm", 2, 0.1)
        .help("printing.motion.lift_distance.help")
        .small("lift_distance_slow_small"),
    pair("printing.motion.lift_speed", Phase::Setting("lift_speed_fast"), Phase::Setting("lift_speed_slow"), " mm/min", 0, 5.0)
        .small("lift_speed_slow_small"),
    pair("printing.motion.retract_distance", Phase::Derived(regular_retract_fast), Phase::Setting("retract_distance_slow"), " mm", 2, 0.1)
        .help("printing.motion.retract_distance.help")
        .slow_max(regular_lift),
    pair("printing.motion.retract_speed", Phase::Setting("retract_speed_fast"), Phase::Setting("retract_speed_slow"), " mm/min", 0, 5.0),
];

/// The phases' heading, in the order a [`Pair`] shows them.
const PHASES: [&str; 2] = ["printing.motion.slow", "printing.motion.fast"];

/// [`PHASES`] with dynamic lift: the slow phase at a small area, at a large one, then fast.
const DYNAMIC_PHASES: [&str; 3] = ["printing.motion.slow_small", "printing.motion.slow_large", "printing.motion.fast"];

/// The travel rows under their heading; with `dynamic` lift, the areas the slow columns hold for
/// first.
fn pairs(ui: &mut egui::Ui, t: &Tokens, c: &mut PrintConfig, pairs: &[Pair], dynamic: bool) {
    let heading: &[&str] = if dynamic { &DYNAMIC_PHASES } else { &PHASES };
    ui_kit::row(ui, t, "", |ui| {
        let width = column_width(ui, heading.len() as u8);
        for id in heading {
            let text = egui::RichText::new(i18n::tr(id)).size(FONT_CAPTION).color(t.form_dim);
            ui.add_sized([width, CONTROL_HEIGHT], egui::Label::new(text));
        }
    });
    if dynamic {
        peeled_area_row(ui, t, c);
    }
    for p in pairs {
        p.row(ui, t, c, dynamic);
    }
}

/// The areas dynamic lift goes between, small then large.
const PEELED_AREAS: [&str; 2] = ["lift_area_small", "lift_area_large"];

/// [`PEELED_AREAS`] under the slow columns: the small one at most the large.
fn peeled_area_row(ui: &mut egui::Ui, t: &Tokens, c: &mut PrintConfig) {
    ui_kit::row(ui, t, i18n::tr("printing.motion.peeled_area"), |ui| {
        let width = column_width(ui, 3);
        let m = c.settings.motion;
        let [small, large] = PEELED_AREAS;
        for (key, low, high) in [(small, f64::MIN, m.lift_area_large), (large, m.lift_area_small, f64::MAX)] {
            let Some(f) = field("motion", key) else { continue };
            let Some(mut v) = f.get(&c.printer, &c.settings) else { continue };
            let range = low.max(f.min)..=high.min(f.max);
            let response = cell(ui, width, |ui| ui_kit::number_field(ui, &mut v, range, 2.0, " mm²", 0));
            if response.tip_always(i18n::tr("printing.motion.peeled_area.help")).changed() {
                f.set(&mut c.printer, &mut c.settings, v);
            }
        }
    });
}

/// The smallest and largest area a regular layer's lift peels in `job`, mm²; none without a
/// regular layer.
fn peeled_range(job: &SlicedJob) -> Option<(f64, f64)> {
    let count = u32::try_from(job.layers.len()).unwrap_or(u32::MAX);
    (job.settings.layers.bottom_count..count)
        .map(|i| job.peeled_area(i))
        .fold(None, |range, a| Some(range.map_or((a, a), |(min, max): (f64, f64)| (min.min(a), max.max(a)))))
}

/// After the anti-aliasing choices, in the order the slicer applies them.
const SLICING_ROWS: &[Num] = &[
    num("printing.blur_passes", "slicing", "blur_passes", "", 0, 0.05).help("printing.blur_passes.help"),
    num("printing.blur_radius", "slicing", "blur_radius", " px", 0, 0.05).help("printing.blur_radius.help").when(blurs),
    num("printing.dither_floor", "slicing", "dither_floor", " %", 0, 0.2).help("printing.dither_floor.help").when(dithers),
    num("printing.dither_max_angle", "slicing", "dither_max_angle", "°", 1, 0.2).help("printing.dither_max_angle.help").when(dithers),
    num("printing.gamma", "slicing", "gamma", "", 2, 0.01).help("printing.gamma.help"),
];

/// The resin, for the volume and cost estimates: no slicing setting, so a model never has its own.
const RESIN_ROWS: &[Num] = &[
    num("printing.estimates.resin_density", "estimates", "resin_density", " g/ml", 2, 0.01),
    num("printing.estimates.bottle_volume", "estimates", "bottle_volume", " ml", 0, 10.0),
    num("printing.estimates.bottle_cost", "estimates", "bottle_cost", "", 2, 0.5),
];

fn blurs(c: &PrintConfig) -> bool {
    c.settings.slicing.blur_passes > 0
}

fn dithers(c: &PrintConfig) -> bool {
    c.settings.slicing.dither_z || c.settings.slicing.dither_xy
}

fn rows(ui: &mut egui::Ui, t: &Tokens, c: &mut PrintConfig, rows: &[Num]) {
    for r in rows {
        r.row(ui, t, c);
    }
}

/// The dither switches, before the dither rows: setting key, label, tooltip.
const DITHER_SWITCHES: [(&str, &str, &str); 2] =
    [("dither_z", "printing.dither_z", "printing.dither_z.help"), ("dither_xy", "printing.dither_xy", "printing.dither_xy.help")];

/// A dither switch of `c`: its box, captioned with its state.
fn dither_switch(ui: &mut egui::Ui, t: &Tokens, c: &mut PrintConfig, key: &str, help: &'static str) {
    let s = &mut c.settings.slicing;
    let value = if key == "dither_z" { &mut s.dither_z } else { &mut s.dither_xy };
    ui_kit::state_checkbox(ui, t, value, i18n::tr("printing.state.on"), i18n::tr("printing.state.off")).tip_always(i18n::tr(help));
}

/// The plot's height, px.
const CURVE_HEIGHT: f32 = 88.0;

/// Under the gamma row, in step with its fields (the model icon's column left free): each grey in
/// (along) and what it becomes (up), over the diagonal that leaves them as they are.
fn gamma_curve(ui: &mut egui::Ui, t: &Tokens, table: &[u8; 256]) {
    ui_kit::sized_row(ui, t, "", CURVE_HEIGHT, |ui| {
        let width = (ui.available_width() - CONTROL_HEIGHT - ui.spacing().item_spacing.x).max(0.0);
        let (plot, response) = ui.allocate_exact_size(vec2(width, CURVE_HEIGHT), Sense::hover());
        plot_gamma(ui, t, plot, table);
        response.tip(i18n::tr("printing.gamma.curve.help"));
    });
}

fn plot_gamma(ui: &egui::Ui, t: &Tokens, plot: Rect, table: &[u8; 256]) {
    let painter = ui.painter_at(plot);
    painter.rect(plot, RADIUS_SM, t.field, Stroke::new(1.0, t.control_border), egui::StrokeKind::Inside);
    let inner = plot.shrink(SPACE_3);
    let at = |i: usize, g: u8| pos2(inner.left() + inner.width() * i as f32 / 255.0, inner.bottom() - inner.height() * f32::from(g) / 255.0);
    painter.line_segment([at(0, 0), at(255, 255)], Stroke::new(1.0, t.form_dim));
    let points = table.iter().enumerate().map(|(i, &g)| at(i, g)).collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.5, t.accent)));
}

/// The Printer tab: read-only while the printer is a bundled one, which is changed by
/// duplicating it.
fn printer_rows(ui: &mut egui::Ui, t: &Tokens, c: &mut PrintConfig) {
    let bundled = c.bundled_printer().map(|p| p.name.clone());
    ui.add_enabled_ui(bundled.is_none(), |ui| printer_fields(ui, t, c));
    let (x, y) = c.printer.pixel_pitch();
    let microns = |mm: f64| format!("{:.1}", mm * 1000.0);
    ui_kit::hint(ui, t, &i18n::format("printing.printer.pixel", &[("x", &microns(x)), ("y", &microns(y))]));
    if let Some(name) = bundled {
        ui_kit::hint(ui, t, &i18n::format("printing.printer.bundled_hint", &[("name", &name)]));
    }
}

fn printer_fields(ui: &mut egui::Ui, t: &Tokens, c: &mut PrintConfig) {
    rows(ui, t, c, PRINTER_ROWS);
    let p = &mut c.printer;
    ui_kit::check_row(ui, t, i18n::tr("printing.printer.mirror_x"), i18n::tr("printing.printer.mirror.help"), &mut p.mirror_x);
    ui_kit::check_row(ui, t, i18n::tr("printing.printer.mirror_y"), i18n::tr("printing.printer.mirror.help"), &mut p.mirror_y);
    let formats: Vec<FileFormat> = FileFormat::all().collect();
    let names: Vec<String> = formats.iter().map(|f| f.name()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut index = formats.iter().position(|f| *f == p.file_format).unwrap_or(usize::MAX);
    ui_kit::row(ui, t, i18n::tr("printing.printer.file_format"), |ui| {
        ui_kit::dropdown(ui, t, "file_format", &mut index, &names).tip(i18n::tr("printing.printer.file_format.help"));
    });
    if let Some(f) = formats.get(index)
        && *f != p.file_format
    {
        p.file_format = *f;
        // Another format's version would mean nothing to it.
        p.file_version = None;
    }
    if p.file_format == FileFormat::CTB {
        let before = ctb_choice(p);
        let mut format = before.clone();
        let help = i18n::tr("printing.printer.ctb_format.help");
        ui_kit::choice_row_help(ui, t, i18n::tr("printing.printer.ctb_format"), Some(help), "ctb_format", &mut format, &CTB_FORMAT_NAMES);
        if format != before {
            match format.strip_prefix('v').and_then(|v| v.parse::<u32>().ok()) {
                Some(v) => (p.ctb_format, p.file_version) = (CtbFormat::V2, Some(v)),
                None => (p.ctb_format, p.file_version) = (CtbFormat::Encrypted, None),
            }
        }
    }
}

/// The Slicing tab's settings, each beside the selected model's own value.
fn slicing_rows(ui: &mut egui::Ui, t: &Tokens, c: &mut PrintConfig, overrides: &mut Overrides) {
    overrides.row(ui, t, i18n::tr("printing.anti_aliasing"), &["anti_aliasing", "exact"], c, |ui, c, column| {
        let s = &mut c.settings.slicing;
        let current = if s.exact { EXACT.to_owned() } else { s.anti_aliasing.to_string() };
        match choice(ui, t, ("anti_aliasing", column), &current, &ANTI_ALIASING_NAMES).1 {
            Some(EXACT) => s.exact = true,
            Some(picked) => {
                if let Some(level) = ANTI_ALIASING.iter().find(|a| a.to_string() == picked) {
                    (s.exact, s.anti_aliasing) = (false, *level);
                }
            }
            None => {}
        }
    });
    overrides.row(ui, t, i18n::tr("printing.anti_aliasing_z"), &["anti_aliasing_z"], c, |ui, c, column| {
        let s = &mut c.settings.slicing;
        let (response, picked) = choice(ui, t, ("anti_aliasing_z", column), &s.anti_aliasing_z.to_string(), &ANTI_ALIASING_Z_NAMES);
        response.tip_always(i18n::tr("printing.anti_aliasing_z.help"));
        if let Some(level) = picked.and_then(|p| ANTI_ALIASING.iter().find(|a| a.to_string() == p)) {
            s.anti_aliasing_z = *level;
        }
    });
    for r in SLICING_ROWS {
        if r.key == "dither_floor" {
            for (key, label, help) in DITHER_SWITCHES {
                overrides.row(ui, t, i18n::tr(label), &[key], c, |ui, c, _| dither_switch(ui, t, c, key, help));
            }
        }
        r.slicing_row(ui, t, c, overrides);
        if r.key == "gamma" {
            // The model's curve while it has a gamma of its own.
            let slicing = if overrides.owns("gamma") { &overrides.object.settings.slicing } else { &c.settings.slicing };
            gamma_curve(ui, t, &slicing.gamma_table());
        }
    }
}

/// A drop-down of `options` (stored value, catalog id of its name) showing `value`; the stored
/// value picked, if one was.
fn choice(
    ui: &mut egui::Ui,
    t: &Tokens,
    id: impl std::hash::Hash + std::fmt::Debug,
    value: &str,
    options: &[(&'static str, &'static str)],
) -> (egui::Response, Option<&'static str>) {
    let names: Vec<&str> = options.iter().map(|(_, name)| i18n::tr(name)).collect();
    let mut index = options.iter().position(|(v, _)| *v == value).unwrap_or(usize::MAX);
    let response = ui_kit::dropdown(ui, t, id, &mut index, &names);
    let picked = if response.changed() { options.get(index).map(|(v, _)| *v) } else { None };
    (response, picked)
}

/// Which of a Slicing row's values a control draws, for the ids of its widgets.
type Column = &'static str;

/// The Slicing tab beside the one selected model's own settings. A row the model follows the
/// Slicing tab on shows its value and the model icon, which gives the model the tab's value as its
/// own; a row the model sets shows the tab's value dimmed, the model's beside it and the arrow
/// back, over a highlight. While not exactly one model is selected the icons are dimmed.
pub(crate) struct Overrides {
    /// The model's own settings and its name, with one model selected.
    model: Option<(SlicingOverride, String)>,
    /// The configuration with the model's own settings in: what its column shows and edits.
    pub(crate) object: PrintConfig,
    /// The settings given the Slicing tab's value as the model's own.
    adopted: Vec<&'static str>,
    /// The settings given back to the Slicing tab.
    pub(crate) cleared: Vec<&'static str>,
}

impl Overrides {
    pub(crate) fn new(plate: &PrintConfig, model: Option<(SlicingOverride, String)>) -> Overrides {
        let mut object = plate.clone();
        if let Some((own, _)) = &model {
            object.settings.slicing = own.apply(&plate.settings.slicing);
        }
        Overrides { model, object, adopted: Vec::new(), cleared: Vec::new() }
    }

    /// Whether the model has its own `key`.
    fn owns(&self, key: &str) -> bool {
        self.model.as_ref().is_some_and(|(own, _)| own.has(key))
    }

    /// The model's name, while it has settings of its own.
    pub(crate) fn name_with_own(&self) -> Option<String> {
        self.model.as_ref().filter(|(own, _)| !own.is_empty()).map(|(_, name)| name.clone())
    }

    /// `model.slicing`'s `set` and `clear` for what was done this frame, from the Slicing tab's
    /// settings before it (`plate`); `None` when nothing was.
    pub(crate) fn edits(&self, plate: &Slicing) -> Option<Value> {
        let (own, _) = self.model.as_ref()?;
        let mut set = crate::object_slicing::changes(&own.apply(plate), &self.object.settings.slicing);
        if let Ok(Value::Object(values)) = serde_json::to_value(plate) {
            for k in &self.adopted {
                if let Some(v) = values.get(*k) {
                    set.insert((*k).to_owned(), v.clone());
                }
            }
        }
        (!set.is_empty() || !self.cleared.is_empty()).then(|| json!({ "set": set, "clear": self.cleared }))
    }

    /// The row `label` of the settings `keys`: `control` draws them from the configuration it is
    /// given, the Slicing tab's `c` or the model's.
    fn row(
        &mut self,
        ui: &mut egui::Ui,
        t: &Tokens,
        label: &str,
        keys: &[&'static str],
        c: &mut PrintConfig,
        mut control: impl FnMut(&mut egui::Ui, &mut PrintConfig, Column),
    ) {
        let Overrides { model, object, adopted, cleared } = self;
        let own = model.as_ref().is_some_and(|(o, _)| keys.iter().any(|k| o.has(k)));
        // The highlight goes under the row, which is only measured once it is laid out.
        let under = ui.painter().add(egui::Shape::Noop);
        let laid = ui.scope(|ui| {
            ui_kit::row(ui, t, label, |ui| {
                let gap = ui.spacing().item_spacing.x;
                let fields = (ui.available_width() - CONTROL_HEIGHT - gap).max(0.0);
                if own {
                    let width = ((fields - gap) / 2.0).max(0.0);
                    column(ui, width, |ui| {
                        ui.add_enabled_ui(false, |ui| control(ui, c, "preset"));
                    });
                    column(ui, width, |ui| control(ui, object, "model"));
                    if ui_kit::icon_button(ui, t, "undo", i18n::tr("printing.object.use_plate"), true).clicked() {
                        cleared.extend_from_slice(keys);
                    }
                } else {
                    column(ui, fields, |ui| control(ui, c, "preset"));
                    let (tip, enabled) = match model {
                        Some((_, name)) => (i18n::format("printing.object.override", &[("name", name)]), true),
                        None => (i18n::tr("reason.select_one_model").to_owned(), false),
                    };
                    if ui_kit::icon_button(ui, t, "object_override", &tip, enabled).clicked() {
                        adopted.extend_from_slice(keys);
                    }
                }
            });
        });
        if own {
            let rect = laid.response.rect.expand2(vec2(SPACE_4, SPACE_2));
            let bar = Rect::from_min_size(rect.min, vec2(SPACE_3, rect.height()));
            ui.painter().set(
                under,
                egui::Shape::Vec(vec![egui::Shape::rect_filled(rect, RADIUS_SM, t.selected_bg), egui::Shape::rect_filled(bar, RADIUS_SM, t.accent)]),
            );
        }
    }
}

/// `add`'s control in `width` of a row's control column.
fn column(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(vec2(width, CONTROL_HEIGHT), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_width(width);
        add(ui);
    });
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, Rect};
    use resin_engine::slice::{PrintSettings, PrinterProfile};

    use super::*;
    use crate::prefs::Prefs;

    fn key(k: egui::Key) -> egui::Event {
        egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    fn frame(ctx: &egui::Context, app: &mut ResinApp, events: Vec<egui::Event>) {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| panel(app, ui.ctx()));
        out.textures_delta.clear();
    }

    fn shown(ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.id == egui::Id::unique(CARD_ID)))
    }

    #[test]
    fn the_card_shows_in_slice_mode_on_every_tab_without_changing_a_setting() {
        let mut app = ResinApp::build(Prefs::default(), &[]);
        let ctx = egui::Context::default();
        frame(&ctx, &mut app, vec![]);
        assert!(!shown(&ctx));
        // Set directly: entering the mode through `set_mode` would start a slice.
        app.mode = EditMode::Slice;
        let (config, depth) = (app.session.print_config().clone(), app.session.undo_depth());
        for tab in 0..TABS.len() {
            app.print_tab = tab;
            frame(&ctx, &mut app, vec![]);
            frame(&ctx, &mut app, vec![]);
            assert!(shown(&ctx), "tab {tab}");
        }
        // Esc leaves it alone: it lasts as long as the mode.
        frame(&ctx, &mut app, vec![key(egui::Key::Escape)]);
        assert!(shown(&ctx));
        assert_eq!((app.session.print_config(), app.session.undo_depth()), (&config, depth));
        for mode in [EditMode::Object, EditMode::Support] {
            app.mode = mode;
            frame(&ctx, &mut app, vec![]);
            frame(&ctx, &mut app, vec![]);
            assert!(!shown(&ctx), "{mode:?}");
        }
    }

    #[test]
    fn a_field_edit_makes_no_undo_step_and_is_kept_in_the_preferences() {
        // A printer of its own, unmirrored: the default one is bundled, read-only.
        let own = PrinterProfile { name: "Mine".into(), mirror_x: false, ..PrinterProfile::default() };
        let mut app = ResinApp::build(Prefs { print_config: PrintConfig { printer: own, ..PrintConfig::default() }, ..Prefs::default() }, &[]);
        let (undo, redo) = (app.session.undo_depth(), app.session.redo_depth());
        let before = app.session.print_config().clone();
        let mut c = before.clone();
        c.settings.exposure.normal = 2.2;
        c.printer.mirror_x = true;
        let edit = changes(&before, &c).unwrap();
        assert_eq!(edit, json!({ "printer": { "mirror_x": true }, "exposure": { "normal": 2.2 } }));
        configure(&mut app, edit);
        assert_eq!((app.session.undo_depth(), app.session.redo_depth()), (undo, redo));
        assert_eq!(*app.session.print_config(), c);
        assert_eq!(app.prefs.print_config, c);
        // So does one run from elsewhere (a script).
        app.run("print.configure", json!({ "layers": { "height": 0.03 } }));
        assert_eq!(app.prefs.print_config.settings.layers.height, 0.03);
        assert_eq!(changes(&c, &c), None);
    }

    /// The preset rows run their kind's commands. With none yet, Create preset is all the tab
    /// shows, and makes the first from the kind's built-in settings, which then follow it; the
    /// slicing row is one row on three tabs; the printer's offers the bundled printers.
    #[test]
    fn the_preset_rows_save_and_follow_each_kind() {
        let mut app = ResinApp::build(Prefs::default(), &[]);
        app.mode = EditMode::Slice;
        let ctx = egui::Context::default();
        let combo = |app: &ResinApp, row: &'static str| app.preset_rows.get(row).and_then(|s| s.combo).unwrap();
        let type_name = |ctx: &egui::Context, app: &mut ResinApp, row: &'static str, name: &str| {
            let at = combo(app, row).center();
            frame(ctx, app, vec![egui::Event::PointerMoved(at)]);
            let button =
                |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            frame(ctx, app, vec![button(true), button(false)]);
            frame(ctx, app, vec![]);
            if !name.is_empty() {
                frame(ctx, app, vec![egui::Event::Text(name.into())]);
            }
            frame(ctx, app, vec![key(egui::Key::Enter)]);
        };

        let height = |ctx: &egui::Context| ctx.memory(|m| m.area_rect(egui::Id::unique(CARD_ID))).map_or(0.0, |r| r.height());
        configure(&mut app, json!({ "exposure": { "normal": 2.2 }, "estimates": { "bottle_cost": 9 } }));
        app.print_tab = BOTTOM;
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        let empty = height(&ctx);
        type_name(&ctx, &mut app, "slicing", "Fine");
        let c = app.session.print_config();
        assert_eq!(c.presets.slicing.as_deref(), Some("Fine"), "saved and followed");
        assert_eq!((c.settings.exposure.normal, c.settings.estimates.bottle_cost), (3.0, 9.0), "the kind's built-in settings, the rest kept");
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        assert!(height(&ctx) > empty + 10.0 * CONTROL_HEIGHT, "the settings show once there is a preset: {} then {}", empty, height(&ctx));
        assert_eq!(app.prefs.presets.slicing.presets().len(), 1, "kept in the preferences");
        app.print_tab = SLICING;
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        assert!(app.preset_rows.get("slicing").is_some_and(|s| !s.editing()), "the same row");

        // The printer always has presets, the bundled ones, so no Create preset; the bundled
        // printer followed changes only once duplicated.
        app.print_tab = PRINTER;
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]);
        assert!(app.session.print_config().bundled_printer().is_some());
        let before = app.session.print_config().clone();
        configure(&mut app, json!({ "printer": { "mirror_y": true } }));
        assert_eq!(*app.session.print_config(), before, "read-only");
        PRINTER_PRESETS.run(&mut app, PresetAction::Save("Mine".into()));
        configure(&mut app, json!({ "printer": { "mirror_y": true } }));
        assert_eq!(app.session.presets().printer.find("Mine").map(|p| p.settings.mirror_y), Some(true), "the copy is the user's own");

        app.mode = EditMode::Object;
        frame(&ctx, &mut app, vec![]);
        assert!(PRESET_ROWS.iter().all(|r| app.preset_rows.get(r.row).is_none()), "leaving the mode forgets the rows");
    }

    /// Ticking Dynamic lift runs `print.configure`, and the travel rows take a third column under
    /// the peeled areas: one row more, and the job's range of areas under them.
    #[test]
    fn dynamic_lift_adds_the_peeled_areas_to_the_regular_layers_travel() {
        let mut app = ResinApp::build(Prefs::default(), &[]);
        app.mode = EditMode::Slice;
        app.print_tab = REGULAR;
        let ctx = egui::Context::default();
        let height = |ctx: &egui::Context, app: &mut ResinApp| {
            frame(ctx, app, vec![]);
            frame(ctx, app, vec![]);
            ctx.memory(|m| m.area_rect(egui::Id::unique(CARD_ID))).map_or(0.0, |r| r.height())
        };
        app.run("slicing.preset.save", json!({ "name": "Fine" }));
        let off = height(&ctx, &mut app);
        let mut c = app.session.print_config().clone();
        let before = c.clone();
        c.settings.motion.dynamic_lift = true;
        configure(&mut app, changes(&before, &c).unwrap());
        assert!(app.session.print_config().settings.motion.dynamic_lift);
        let on = height(&ctx, &mut app);
        assert!((on - off - CONTROL_HEIGHT).abs() < CONTROL_HEIGHT / 2.0, "one row more: {off} then {on}");
    }

    /// Lit areas of 1, 4, 9 and 2 mm² on a 1 mm pixel, one bottom layer: the regular layers 1 to 3
    /// peel the layers 0 to 2, 1 to 9 mm². Bottom layers only: no range.
    #[test]
    fn the_peeled_range_covers_the_regular_layers() {
        use resin_engine::slice::{JobStats, Layer, Stamp};
        let profile = PrinterProfile { resolution_x: 10, resolution_y: 10, display_x: 10.0, display_y: 10.0, ..PrinterProfile::default() };
        let mut settings = PrintSettings::default();
        (settings.layers.bottom_count, settings.layers.transition_count) = (1, 0);
        let layers = [1, 4, 9, 2].map(|lit| Layer { lit, ..Layer::default() }).to_vec();
        let mut job = SlicedJob { layers, profile, settings, stats: JobStats::default(), stamp: Stamp::default() };
        assert_eq!(peeled_range(&job), Some((1.0, 9.0)));
        job.settings.layers.bottom_count = 4;
        assert_eq!(peeled_range(&job), None);
    }

    #[test]
    fn every_number_setting_is_on_exactly_one_tab() {
        let all = [PRINTER_ROWS, BOTTOM_ROWS, REGULAR_ROWS, SLICING_ROWS, RESIN_ROWS];
        let mut shown: Vec<(&str, &str)> = all.iter().flat_map(|rows| rows.iter().map(|r| (r.group, r.key))).collect();
        for p in [BOTTOM_MOTION, REGULAR_MOTION].into_iter().flatten() {
            for phase in [p.fast, p.slow] {
                if let Phase::Setting(key) = phase {
                    shown.push(("motion", key));
                }
            }
            shown.extend(p.small.map(|key| ("motion", key)));
        }
        shown.extend(PEELED_AREAS.map(|key| ("motion", key)));
        // The anti-aliasing choices, before the Slicing tab's numbers.
        shown.extend([("slicing", "anti_aliasing"), ("slicing", "anti_aliasing_z")]);
        shown.sort_unstable();
        let mut every: Vec<(&str, &str)> = resin_engine::slice::FIELDS.iter().map(|f| (f.group, f.key)).collect();
        every.sort_unstable();
        assert_eq!(shown, every);
    }

    #[test]
    fn each_tab_moves_its_own_layers_and_the_slow_retract_stays_within_the_lift() {
        let m = PrintSettings::default().motion;
        for (pairs, bottom, lift) in [(BOTTOM_MOTION, true, m.bottom().lift_distance()), (REGULAR_MOTION, false, m.regular().lift_distance())] {
            for p in pairs {
                for phase in [p.fast, p.slow] {
                    if let Phase::Setting(key) = phase {
                        assert_eq!(key.starts_with("bottom_"), bottom, "{key}");
                    }
                }
                assert!(!bottom || p.small.is_none(), "dynamic lift is the regular layers' own");
            }
            let retract = pairs.iter().find(|p| p.label == "printing.motion.retract_distance").unwrap();
            assert!(matches!(retract.fast, Phase::Derived(_)));
            assert_eq!(retract.slow_max.map(|max| max(&m)), Some(lift));
        }
    }

    /// A model's own settings are the Slicing tab's, every one of them, and nothing else is.
    #[test]
    fn the_slicing_tab_shows_every_setting_a_model_may_have_of_its_own() {
        let mut keys: Vec<&str> =
            SLICING_ROWS.iter().map(|r| r.key).chain(["anti_aliasing", "exact", "anti_aliasing_z", "dither_z", "dither_xy"]).collect();
        assert!(SLICING_ROWS.iter().all(|r| r.group == "slicing"));
        keys.sort_unstable();
        let mut own = resin_engine::slice::SLICING_KEYS.to_vec();
        own.sort_unstable();
        assert_eq!(keys, own);
    }

    #[test]
    fn the_blur_radius_waits_for_a_pass_and_each_layer_tab_has_its_layers_height() {
        let radius = SLICING_ROWS.iter().find(|r| r.key == "blur_radius").and_then(|r| r.when).unwrap();
        let mut c = PrintConfig::default();
        assert_eq!(c.settings.slicing.blur_passes, 0);
        assert!(!radius(&c));
        c.settings.slicing.blur_passes = 1;
        assert!(radius(&c));
        assert_eq!(BOTTOM_ROWS.first().map(|r| (r.group, r.key)), Some(("layers", "bottom_height")));
        assert_eq!(REGULAR_ROWS.first().map(|r| (r.group, r.key)), Some(("layers", "height")));
    }

    #[test]
    fn the_dither_floor_waits_for_a_dither() {
        let floor = SLICING_ROWS.iter().find(|r| r.key == "dither_floor").and_then(|r| r.when).unwrap();
        let angle = SLICING_ROWS.iter().find(|r| r.key == "dither_max_angle").and_then(|r| r.when).unwrap();
        let mut c = PrintConfig::default();
        assert!(!floor(&c) && !angle(&c));
        c.settings.slicing.dither_xy = true;
        assert!(floor(&c) && angle(&c));
        c.settings.slicing = PrintConfig::default().settings.slicing;
        c.settings.slicing.dither_z = true;
        assert!(floor(&c) && angle(&c));
    }

    #[test]
    fn every_card_word_is_in_the_catalog() {
        for id in TABS
            .into_iter()
            .chain(ANTI_ALIASING_NAMES.map(|(_, id)| id))
            .chain(CTB_FORMAT_NAMES.map(|(_, id)| id))
            .chain(ANTI_ALIASING_Z_NAMES.map(|(_, id)| id))
            .chain(PHASES)
            .chain(DYNAMIC_PHASES)
            .chain([
                "printing.motion.dynamic_lift",
                "printing.motion.dynamic_lift.help",
                "printing.motion.peeled_area",
                "printing.motion.peeled_area.help",
            ])
        {
            assert!(i18n::has(id), "{id}");
        }
        for r in PRESET_ROWS {
            assert!(i18n::has(r.tip), "{}", r.tip);
        }
        assert!(i18n::has("printing.preset"));
        for r in [PRINTER_ROWS, BOTTOM_ROWS, REGULAR_ROWS, SLICING_ROWS, RESIN_ROWS].into_iter().flatten() {
            assert!(i18n::has(r.label) && r.help.is_none_or(i18n::has), "{}", r.label);
        }
        for p in [BOTTOM_MOTION, REGULAR_MOTION].into_iter().flatten() {
            assert!(i18n::has(p.label) && p.help.is_none_or(i18n::has), "{}", p.label);
        }
        let levels: Vec<u8> = ANTI_ALIASING_NAMES.iter().filter_map(|(v, _)| v.parse().ok()).collect();
        assert_eq!(levels, ANTI_ALIASING);
        assert_eq!(ANTI_ALIASING_NAMES.last().map(|(v, _)| *v), Some(EXACT));
        assert_eq!(ANTI_ALIASING_Z_NAMES.map(|(v, _)| v.parse::<u8>().unwrap_or(0)), ANTI_ALIASING);
        assert!(i18n::has("printing.anti_aliasing_z") && i18n::has("printing.anti_aliasing_z.help"));
        assert!(i18n::has("printing.gamma.curve.help"));
        for id in ["printing.dither_z", "printing.dither_z.help", "printing.dither_xy", "printing.dither_xy.help"] {
            assert!(i18n::has(id), "{id}");
        }
    }
}
