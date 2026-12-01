//! `print.configure`, `print.settings`: the print configuration on the session,
//! and the presets it follows; `print.slice`: the job sliced from the scene with it. None touches
//! the scene, so these make no undo step.

use resin_slice::{Cancel, Progress};
use serde_json::{Map, Value, json};

use crate::presets::{Follow, edited};
use crate::{EngineError, PrinterPresetKind, PrinterSettings, ResinPresetKind, Result, Session, SlicingPresetKind, SlicingSettings};

/// The groups a slicing preset holds.
const SLICING_GROUPS: [&str; 4] = ["layers", "exposure", "motion", "slicing"];

fn settings_value(s: &Session) -> Result<Value> {
    serde_json::to_value(&s.print_config).map_err(|e| EngineError::Internal(e.to_string()))
}

pub(crate) fn settings(s: &mut Session, _: &Value) -> Result<Value> {
    settings_value(s)
}

/// A preset named in `presets.<key>`: `Some(None)` for null (follow none), `None` when left out.
fn picked<'a>(presets: &'a Map<String, Value>, key: &str) -> Result<Option<Option<&'a str>>> {
    match presets.get(key) {
        None => Ok(None),
        Some(Value::Null) if key != "printer" => Ok(Some(None)),
        Some(Value::String(name)) => Ok(Some(Some(name))),
        Some(_) if key == "printer" => Err(EngineError::BadParams("`presets.printer` must be a printer preset's name".into())),
        Some(_) => Err(EngineError::BadParams(format!("`presets.{key}` must be a {key} preset's name or null"))),
    }
}

fn unknown<K: Follow>(name: &str) -> EngineError {
    EngineError::BadParams(format!("there is no {} preset named {name}", K::KIND))
}

/// The presets picked first (each kind's settings and its name), then the groups given; a group
/// of a followed known preset edits the preset, as the card does.
pub(crate) fn configure(s: &mut Session, p: &Value) -> Result<Value> {
    let mut groups = match p {
        Value::Null => Map::new(),
        Value::Object(o) => o.clone(),
        _ => return Err(EngineError::BadParams("parameters must be an object".into())),
    };
    let presets = match groups.remove("presets") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(o)) => o,
        Some(_) => return Err(EngineError::BadParams("`presets` must be an object".into())),
    };
    if let Some(k) = presets.keys().find(|k| !["printer", "slicing", "resin"].contains(&k.as_str())) {
        return Err(EngineError::BadParams(format!("unknown preset kind `presets.{k}`")));
    }
    let mut next = s.print_config.clone();
    if let Some(Some(name)) = picked(&presets, "printer")? {
        let preset = s.presets.printer.find_any(name).ok_or_else(|| unknown::<PrinterPresetKind>(name))?;
        next.printer = preset.settings.applied(&preset.name);
    }
    match picked(&presets, "slicing")? {
        Some(Some(name)) => {
            let preset = s.presets.slicing.find(name).ok_or_else(|| unknown::<SlicingPresetKind>(name))?;
            next.settings = preset.settings.applied(&next.settings);
            next.presets.slicing = Some(preset.name.clone());
        }
        Some(None) => next.presets.slicing = None,
        None => {}
    }
    match picked(&presets, "resin")? {
        Some(Some(name)) => {
            let preset = s.presets.resin.find(name).ok_or_else(|| unknown::<ResinPresetKind>(name))?;
            next.settings.estimates = preset.settings;
            next.presets.resin = Some(preset.name.clone());
        }
        Some(None) => next.presets.resin = None,
        None => {}
    }
    // A name a printer preset has picks that preset, so the printer never follows a preset
    // whose profile it does not have; another name is a printer of its own, editing none.
    let mut printer_edits = groups.contains_key("printer");
    if let Some(fields) = groups.get_mut("printer").and_then(Value::as_object_mut)
        && let Some(name) = fields.get("name").and_then(Value::as_str)
    {
        match s.presets.printer.find_any(name) {
            Some(preset) => {
                next.printer = preset.settings.applied(&preset.name);
                fields.remove("name");
            }
            None => printer_edits = false,
        }
    }
    next.configure(&Value::Object(groups.clone()))?;
    s.print_config = next;

    if printer_edits {
        let follows = s.print_config.printer.name.clone();
        edited::<PrinterPresetKind>(s, Some(&follows), &PrinterSettings::of(&s.print_config.printer))?;
    }
    if SLICING_GROUPS.iter().any(|g| groups.contains_key(*g)) {
        let follows = s.print_config.presets.slicing.clone();
        edited::<SlicingPresetKind>(s, follows.as_deref(), &SlicingSettings::of(&s.print_config.settings))?;
    }
    if groups.contains_key("estimates") {
        let follows = s.print_config.presets.resin.clone();
        edited::<ResinPresetKind>(s, follows.as_deref(), &s.print_config.settings.estimates.clone())?;
    }
    settings_value(s)
}

/// Slice the scene now, on this thread, and keep the job on the session.
pub(crate) fn slice(s: &mut Session, _: &Value) -> Result<Value> {
    let (input, unreachable) = s.slice_input();
    let job = resin_slice::slice(&input, &Progress::default(), &Cancel::default()).map_err(|e| EngineError::Failed(e.to_string()))?;
    let st = job.stats;
    let out = json!({
        "layers": job.layers.len(),
        "height": job.height(),
        "volume_ml": st.volume_ml,
        "print_time_s": st.print_time_s,
        "clipped": st.clipped,
        "unreachable_supports": unreachable,
        "open_rows": st.open_rows,
    });
    if !s.adopt_job(job, unreachable) {
        return Err(EngineError::Internal("the scene changed while it was sliced".into()));
    }
    Ok(out)
}
