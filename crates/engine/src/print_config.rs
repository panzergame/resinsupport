// The lenient reading of stored settings follows SolidCraft's `hole_presets::Library` (MIT OR
// Apache-2.0), crates/ui-egui/src/hole_presets.rs at 4bdffef0; see ATTRIBUTION.md.

//! The print configuration: the printer profile and the print settings ([`resin_slice`]). It
//! lives on the session beside the camera and the support settings, outside the scene, so
//! changing it is never an undo step.
//!
//! One JSON shape serves `print.configure`'s parameters, `print.settings`' answer and the stored
//! preferences: `{ printer, layers, exposure, motion, slicing, estimates }`, each an object of
//! fields, and `presets`, the slicing and resin presets followed ([`PrintFollows`]). Ranges and cross-field rules are [`resin_slice::validate`]'s. Stored settings are read
//! leniently ([`PrintConfig::from_stored`]): a field that does not read falls back to its default
//! on its own.

use resin_geom::check_preset_name;
use resin_slice::{CtbFormat, FileFormat, GROUPS, PrintSettings, PrinterProfile, field};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::presets::{Preset, bundled};
use crate::print_presets::{PrintFollows, PrinterPresetKind, PrinterSettings};
use crate::{EngineError, Result};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PrintConfig {
    pub printer: PrinterProfile,
    #[serde(flatten)]
    pub settings: PrintSettings,
    #[serde(skip_serializing_if = "PrintFollows::is_empty")]
    pub presets: PrintFollows,
}

/// Stored motion keys from before the two-phase lift and retract, and what each became: one phase
/// each way, as they moved, so a tuned configuration prints as it did.
const LEGACY_MOTION: &[(&str, &[&str])] = &[
    ("lift_height", &["lift_distance_slow"]),
    ("lift_speed", &["lift_speed_slow"]),
    ("bottom_lift_height", &["bottom_lift_distance_slow"]),
    ("bottom_lift_speed", &["bottom_lift_speed_slow"]),
    ("retract_speed", &["retract_speed_fast", "bottom_retract_speed_fast"]),
];

/// Why one field was not set.
enum FieldError {
    /// No such field: a typo in parameters, a field from another version in stored settings.
    Unknown,
    Bad(String),
}

impl PrintConfig {
    /// The bundled printer preset the printer follows, by its name: its values are read-only.
    pub fn bundled_printer(&self) -> Option<&'static Preset<PrinterSettings>> {
        bundled::<PrinterPresetKind>(&self.printer.name)
    }

    /// The rules the commands and the stored preferences share.
    pub fn validate(&self) -> Result<()> {
        crate::print_presets::validate_printer(&self.printer, &self.settings).map_err(EngineError::BadParams)
    }

    /// Set field `group.key` to `v`, checking its type and range (not the other fields).
    fn set(&mut self, group: &str, key: &str, v: &Value) -> std::result::Result<(), FieldError> {
        let bad = |what: &str| FieldError::Bad(format!("`{group}.{key}` must be {what}"));
        match (group, key) {
            ("printer", "name") => self.printer.name = v.as_str().ok_or_else(|| bad("a string"))?.to_owned(),
            ("printer", "mirror_x") => self.printer.mirror_x = v.as_bool().ok_or_else(|| bad("true or false"))?,
            ("printer", "mirror_y") => self.printer.mirror_y = v.as_bool().ok_or_else(|| bad("true or false"))?,
            ("printer", "ctb_format") => {
                self.printer.ctb_format = v.as_str().and_then(CtbFormat::from_id).ok_or_else(|| bad("\"encrypted\" or \"v2\""))?;
            }
            ("printer", "file_format") => {
                self.printer.file_format =
                    v.as_str().and_then(FileFormat::from_id).ok_or_else(|| bad("a file format's id (`ctb`, `goo`, `rgb.cws`, …)"))?;
            }
            ("printer", "file_version") => {
                self.printer.file_version = match v {
                    Value::Null => None,
                    _ => Some(v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad("null or a version number"))?),
                };
            }
            ("slicing", "exact") => self.settings.slicing.exact = v.as_bool().ok_or_else(|| bad("true or false"))?,
            ("slicing", "dither_z") => self.settings.slicing.dither_z = v.as_bool().ok_or_else(|| bad("true or false"))?,
            ("slicing", "dither_xy") => self.settings.slicing.dither_xy = v.as_bool().ok_or_else(|| bad("true or false"))?,
            ("motion", "dynamic_lift") => self.settings.motion.dynamic_lift = v.as_bool().ok_or_else(|| bad("true or false"))?,
            _ => {
                let f = field(group, key).ok_or(FieldError::Unknown)?;
                let x = v.as_f64().ok_or_else(|| FieldError::Bad(f.describe()))?;
                if !f.set(&mut self.printer, &mut self.settings, x) {
                    return Err(FieldError::Bad(f.describe()));
                }
            }
        }
        Ok(())
    }

    /// Merge `print.configure`'s parameters: partial `printer`, `layers`, `exposure`, `motion`,
    /// `slicing`, `estimates`. A slow retract the parameters leave out is shortened to fit a
    /// shorter lift. All or nothing: the result is validated as a whole before it replaces this
    /// configuration.
    pub(crate) fn configure(&mut self, p: &Value) -> Result<()> {
        let empty = serde_json::Map::new();
        let o = match p {
            Value::Null => &empty,
            Value::Object(o) => o,
            _ => return Err(EngineError::BadParams("parameters must be an object".into())),
        };
        if let Some(k) = o.keys().find(|k| !GROUPS.contains(&k.as_str())) {
            return Err(EngineError::BadParams(format!("unknown parameter `{k}`")));
        }
        let mut next = self.clone();
        for group in GROUPS {
            match o.get(group) {
                None | Some(Value::Null) => {}
                Some(Value::Object(fields)) => {
                    for (key, v) in fields {
                        next.set(group, key, v).map_err(|e| match e {
                            FieldError::Unknown => EngineError::BadParams(format!("unknown setting `{group}.{key}`")),
                            FieldError::Bad(why) => EngineError::BadParams(why),
                        })?;
                    }
                }
                Some(_) => return Err(EngineError::BadParams(format!("`{group}` must be an object of settings"))),
            }
        }
        let printer_has = |key: &str| o.get("printer").and_then(Value::as_object).is_some_and(|m| m.contains_key(key));
        // Another format's version would mean nothing to it, nor a plain CTB's to an encrypted one.
        let (before, after) = (&self.printer, &next.printer);
        if (before.file_format != after.file_format || before.ctb_format != after.ctb_format) && !printer_has("file_version") {
            next.printer.file_version = None;
        }
        let named = |key: &str| o.get("motion").and_then(Value::as_object).is_some_and(|m| m.contains_key(key));
        for (key, bottom) in [("retract_distance_slow", false), ("bottom_retract_distance_slow", true)] {
            if !named(key) {
                next.settings.motion.fit_retract(bottom);
            }
        }
        next.validate()?;
        *self = next;
        Ok(())
    }

    /// A configuration read leniently from storage, and what could not be read
    /// (`exposure.normal`, `printer` for a whole group), which fell back to defaults. Unknown
    /// keys are ignored; the motion keys from before the two-phase lift and retract are read as
    /// one phase each way, and layers stored before the bottom layers had a height of their own
    /// take the regular one, so they slice as they did. Fields that read but don't fit together fall back a group at a time:
    /// the layers, the motion, then the printer, then everything.
    pub fn from_stored(v: &Value) -> (PrintConfig, Vec<String>) {
        let mut c = PrintConfig::default();
        let mut problems = Vec::new();
        let Some(o) = v.as_object() else {
            if !v.is_null() {
                problems.push("print_config".into());
            }
            return (c, problems);
        };
        for group in GROUPS {
            match o.get(group) {
                None => {}
                Some(Value::Object(fields)) => {
                    let legacy = |key: &str| LEGACY_MOTION.iter().find(|(old, _)| group == "motion" && *old == key).map(|(_, new)| *new);
                    // The old keys first, so a new one stored beside them wins.
                    for old_keys in [true, false] {
                        for (key, value) in fields.iter().take(64) {
                            let keys = match legacy(key) {
                                Some(new) if old_keys => new.to_vec(),
                                None if !old_keys => vec![key.as_str()],
                                _ => continue,
                            };
                            if keys.iter().any(|k| matches!(c.set(group, k, value), Err(FieldError::Bad(_)))) {
                                problems.push(format!("{group}.{key}"));
                            }
                        }
                    }
                }
                Some(_) => problems.push(group.into()),
            }
        }
        if let Some(layers) = o.get("layers").and_then(Value::as_object)
            && !layers.contains_key("bottom_height")
        {
            c.settings.layers.bottom_height = c.settings.layers.height;
        }
        c.presets = stored_follows(o.get("presets"), &mut problems);
        // Stored before printers had a file version: a bundled printer's is its preset's.
        let stored_version = o.get("printer").and_then(Value::as_object).is_some_and(|p| p.contains_key("file_version"));
        if !stored_version
            && let Some(b) = c.bundled_printer()
            && b.settings.file_format == c.printer.file_format
        {
            c.printer.file_version = b.settings.file_version;
        }
        // A printer stored under a bundled printer's name with other values is a printer of its
        // own: renamed, so it never seems to follow the bundled one, and keeps what it prints.
        if c.bundled_printer().is_some_and(|b| b.settings != PrinterSettings::of(&c.printer)) {
            let own: String = format!("{} (custom)", c.printer.name).chars().take(resin_slice::MAX_NAME_CHARS).collect();
            c.printer.name = own;
        }
        if c.validate().is_ok() {
            return (c, problems);
        }
        let layers = PrintConfig { settings: PrintSettings { layers: PrintSettings::default().layers, ..c.settings }, ..c.clone() };
        if layers.validate().is_ok() {
            problems.push("layers".into());
            return (layers, problems);
        }
        let motion = PrintConfig { settings: PrintSettings { motion: PrintSettings::default().motion, ..c.settings }, ..c.clone() };
        if motion.validate().is_ok() {
            problems.push("motion".into());
            return (motion, problems);
        }
        let printer = PrintConfig { printer: PrinterProfile::default(), ..c };
        if printer.validate().is_ok() {
            problems.push("printer".into());
            return (printer, problems);
        }
        problems.push("print_config".into());
        (PrintConfig::default(), problems)
    }
}

/// The presets followed, as stored: each name that reads, the others left out and named in
/// `problems`.
fn stored_follows(v: Option<&Value>, problems: &mut Vec<String>) -> PrintFollows {
    let Some(v) = v.filter(|v| !v.is_null()) else { return PrintFollows::default() };
    let Some(o) = v.as_object() else {
        problems.push("presets".into());
        return PrintFollows::default();
    };
    let mut name = |key: &str| match o.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(n)) if check_preset_name(n).is_ok() => Some(n.clone()),
        Some(_) => {
            problems.push(format!("presets.{key}"));
            None
        }
    };
    PrintFollows { slicing: name("slicing"), resin: name("resin") }
}

/// Never fails: what doesn't read falls back to its default, with a warning in the log.
impl<'de> Deserialize<'de> for PrintConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let v = Value::deserialize(deserializer).unwrap_or(Value::Null);
        let (c, problems) = PrintConfig::from_stored(&v);
        for p in problems {
            log::warn!("print settings: `{p}` could not be read; using its default");
        }
        Ok(c)
    }
}
