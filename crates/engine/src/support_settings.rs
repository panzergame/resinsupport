// The lenient reading of stored settings follows SolidCraft's `hole_presets::Library` (MIT OR
// Apache-2.0), crates/ui-egui/src/hole_presets.rs at 4bdffef0; see ATTRIBUTION.md.

//! The settings for manually placed supports: three presets (Light, Medium, Heavy), each sizing
//! a support's tip, pillar and base, which one new supports take, and the one raft every support
//! stands on. They live on the session beside the camera, outside the scene, so changing them is
//! never an undo step; which preset each support follows is the scene's
//! ([`crate::Support::preset`]), so editing a preset changes every support that follows it.
//!
//! The ranges and the cross-field rules are in one place, [`SupportPreset::validate`]: the
//! `support.*` commands and the stored preferences go through them alike. Stored settings are read
//! leniently ([`SupportSettings::from_stored`]): a field that does not read falls back to its
//! default on its own.

use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::{EngineError, Result};

/// One of the three presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresetId {
    Light,
    #[default]
    Medium,
    Heavy,
}

impl PresetId {
    pub const ALL: [PresetId; 3] = [PresetId::Light, PresetId::Medium, PresetId::Heavy];

    pub fn id(self) -> &'static str {
        match self {
            PresetId::Light => "light",
            PresetId::Medium => "medium",
            PresetId::Heavy => "heavy",
        }
    }

    pub fn parse(s: &str) -> Option<PresetId> {
        PresetId::ALL.into_iter().find(|p| p.id() == s)
    }

    /// The built-in sizes, on the default raft: what Restore defaults puts back.
    pub fn defaults(self) -> SupportPreset {
        let (contact, penetration, length, upper, pillar, segments, base, base_h) = match self {
            PresetId::Light => (0.25, 0.1, 1.5, 0.5, 0.7, 8, 3.0, 0.6),
            PresetId::Medium => (0.35, 0.15, 2.0, 0.7, 1.0, 12, 4.2, 0.8),
            PresetId::Heavy => (0.5, 0.25, 2.6, 1.0, 1.4, 16, 5.6, 1.0),
        };
        SupportPreset {
            tip: Tip {
                contact_shape: ContactShape::Cone,
                contact_diameter: contact,
                penetration,
                length,
                upper_diameter: upper,
                max_angle: 85.0,
                max_normal_angle: 60.0,
                clearance: 0.5,
            },
            pillar: Pillar { shape: PillarShape::Cylinder, diameter: pillar, max_angle: 40.0, clearance: 0.5, segments },
            pillar_base: PillarBase { diameter: base, height: base_h },
            raft: Raft::default(),
        }
    }

    /// The raft this preset had when each preset had one: what settings stored then read as.
    fn legacy_raft(self) -> Raft {
        let (thickness, margin, merge_distance) = match self {
            PresetId::Light => (0.6, 1.5, 4.0),
            PresetId::Medium => (1.0, 2.0, 5.0),
            PresetId::Heavy => (1.4, 2.5, 6.0),
        };
        Raft { thickness, margin, merge_distance, ..Raft::default() }
    }
}

/// What touches the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ContactShape {
    Cone,
    Sphere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PillarShape {
    Cylinder,
    Prism,
}

/// The raft's outer edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RaftEdge {
    Straight,
    /// Wider at the top than on the plate, so a scraper gets under it.
    Undercut,
    /// Narrower at the top.
    Chamfer,
}

impl RaftEdge {
    pub const ALL: [RaftEdge; 3] = [RaftEdge::Straight, RaftEdge::Undercut, RaftEdge::Chamfer];
    pub fn id(self) -> &'static str {
        match self {
            RaftEdge::Straight => "straight",
            RaftEdge::Undercut => "undercut",
            RaftEdge::Chamfer => "chamfer",
        }
    }
}

impl ContactShape {
    pub const ALL: [ContactShape; 2] = [ContactShape::Cone, ContactShape::Sphere];
    pub fn id(self) -> &'static str {
        match self {
            ContactShape::Cone => "cone",
            ContactShape::Sphere => "sphere",
        }
    }
}

impl PillarShape {
    pub const ALL: [PillarShape; 2] = [PillarShape::Cylinder, PillarShape::Prism];
    pub fn id(self) -> &'static str {
        match self {
            PillarShape::Cylinder => "cylinder",
            PillarShape::Prism => "prism",
        }
    }
}

/// Millimetres unless named otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Tip {
    pub contact_shape: ContactShape,
    pub contact_diameter: f64,
    /// How deep the contact sinks into the model.
    pub penetration: f64,
    pub length: f64,
    /// Where the tip meets the pillar.
    pub upper_diameter: f64,
    /// Degrees from straight down (0: vertical, 90: horizontal): the tip follows the surface
    /// normal, turned towards straight down until it leans no further. Kept by branches too: a
    /// tip whose contact is lower than its head would print downwards from the joint.
    pub max_angle: f64,
    /// Degrees from the surface normal: a tip meeting the surface more obliquely holds poorly.
    pub max_normal_angle: f64,
    /// The gap the top of the pillar keeps from every model, for one pillar clearance radius below
    /// the head: a head beside a lip can start its pillar there and still keep `pillar.clearance`
    /// further down.
    pub clearance: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Pillar {
    pub shape: PillarShape,
    pub diameter: f64,
    /// Degrees from vertical.
    pub max_angle: f64,
    /// The gap the pillar and base keep from every model; only the tip touches one.
    pub clearance: f64,
    /// Sides of a prism, facets of a cylinder.
    pub segments: u32,
}

/// A cone under the pillar, from `diameter` on the raft (or the plate) to the pillar's at `height`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PillarBase {
    pub diameter: f64,
    pub height: f64,
}

/// One plate joining every base: the bases' outline widened by `margin`, gaps narrower than
/// `merge_distance` filled.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Raft {
    pub enabled: bool,
    pub thickness: f64,
    /// How far the raft reaches past the bases, at its top.
    pub margin: f64,
    pub merge_distance: f64,
    pub edge: RaftEdge,
    /// Degrees of an undercut's or a chamfer's edge from the plate.
    pub edge_angle: f64,
    /// A rim round the raft's edge, standing on it, the inside left hollow; 0 for none.
    pub rim_height: f64,
    /// The rim's width where it is narrowest.
    pub rim_width: f64,
}

impl Default for Raft {
    fn default() -> Self {
        Raft {
            enabled: true,
            thickness: 1.0,
            margin: 2.0,
            merge_distance: 5.0,
            edge: RaftEdge::Chamfer,
            edge_angle: 45.0,
            rim_height: 0.0,
            rim_width: 1.0,
        }
    }
}

impl Raft {
    /// How far the edge moves out per millimetre down: [`resin_geom::RaftProfile::slope`]. An
    /// undercut reaches in no further than the margin, steeper than its angle if need be: past
    /// it, the raft's foot would shrink under the bases.
    pub fn slope(&self) -> f64 {
        let run = 1.0 / self.edge_angle.to_radians().tan();
        match self.edge {
            RaftEdge::Straight => 0.0,
            RaftEdge::Undercut => -run.min((self.margin / self.thickness).max(0.0)),
            RaftEdge::Chamfer => run,
        }
    }
}

/// What a support is built with: its preset's sizes on the shared raft
/// ([`SupportSettings::preset`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SupportPreset {
    pub tip: Tip,
    pub pillar: Pillar,
    pub pillar_base: PillarBase,
    pub raft: Raft,
}

/// What one preset sizes. The raft is no preset's: every support stands on the same one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PresetSizes {
    pub tip: Tip,
    pub pillar: Pillar,
    pub pillar_base: PillarBase,
}

impl SupportPreset {
    pub fn sizes(&self) -> PresetSizes {
        PresetSizes { tip: self.tip, pillar: self.pillar, pillar_base: self.pillar_base }
    }

    fn on(sizes: PresetSizes, raft: Raft) -> SupportPreset {
        SupportPreset { tip: sizes.tip, pillar: sizes.pillar, pillar_base: sizes.pillar_base, raft }
    }

    /// Where the bases stand: on the raft, or on the plate without one.
    pub fn foot_z(&self) -> f64 {
        if self.raft.enabled { self.raft.thickness } else { 0.0 }
    }

    /// The top of the bases' cones.
    pub fn base_top(&self) -> f64 {
        self.foot_z() + self.pillar_base.height
    }
}

/// The groups of a preset, as named in parameters and stored settings.
pub const GROUPS: [&str; 4] = ["tip", "pillar", "pillar_base", "raft"];

/// Every number's group, key and accepted range: beyond them a value is a typo, not an intent.
const NUMBERS: &[(&str, &str, f64, f64)] = &[
    ("tip", "contact_diameter", 0.05, 2.0),
    ("tip", "penetration", 0.0, 1.0),
    ("tip", "length", 0.2, 10.0),
    ("tip", "upper_diameter", 0.1, 5.0),
    ("tip", "max_angle", 0.0, 90.0),
    ("tip", "max_normal_angle", 0.0, 90.0),
    ("tip", "clearance", 0.0, 5.0),
    ("pillar", "diameter", 0.2, 10.0),
    ("pillar", "max_angle", 0.0, 80.0),
    ("pillar", "clearance", 0.0, 5.0),
    ("pillar_base", "diameter", 0.5, 30.0),
    ("pillar_base", "height", 0.1, 5.0),
    ("raft", "thickness", 0.1, 5.0),
    ("raft", "margin", 0.0, 20.0),
    ("raft", "merge_distance", 0.0, 50.0),
    ("raft", "edge_angle", 30.0, 89.0),
    ("raft", "rim_height", 0.0, 10.0),
    ("raft", "rim_width", 0.4, 5.0),
];

pub const SEGMENTS: RangeInclusive<u32> = 3..=64;

/// The accepted range of number `group.key`.
pub fn range(group: &str, key: &str) -> Option<RangeInclusive<f64>> {
    NUMBERS.iter().find(|(g, k, ..)| *g == group && *k == key).map(|(.., lo, hi)| *lo..=*hi)
}

/// Why one field was not set.
enum FieldError {
    /// No such field: a typo in parameters, a field from another version in stored settings.
    Unknown,
    Bad(String),
}

impl SupportPreset {
    fn number_mut(&mut self, group: &str, key: &str) -> Option<&mut f64> {
        Some(match (group, key) {
            ("tip", "contact_diameter") => &mut self.tip.contact_diameter,
            ("tip", "penetration") => &mut self.tip.penetration,
            ("tip", "length") => &mut self.tip.length,
            ("tip", "upper_diameter") => &mut self.tip.upper_diameter,
            ("tip", "max_angle") => &mut self.tip.max_angle,
            ("tip", "max_normal_angle") => &mut self.tip.max_normal_angle,
            ("tip", "clearance") => &mut self.tip.clearance,
            ("pillar", "diameter") => &mut self.pillar.diameter,
            ("pillar", "max_angle") => &mut self.pillar.max_angle,
            ("pillar", "clearance") => &mut self.pillar.clearance,
            ("pillar_base", "diameter") => &mut self.pillar_base.diameter,
            ("pillar_base", "height") => &mut self.pillar_base.height,
            ("raft", "thickness") => &mut self.raft.thickness,
            ("raft", "margin") => &mut self.raft.margin,
            ("raft", "merge_distance") => &mut self.raft.merge_distance,
            ("raft", "edge_angle") => &mut self.raft.edge_angle,
            ("raft", "rim_height") => &mut self.raft.rim_height,
            ("raft", "rim_width") => &mut self.raft.rim_width,
            _ => return None,
        })
    }

    /// Set field `group.key` to `v`, checking its type and range (not the other fields).
    fn set(&mut self, group: &str, key: &str, v: &Value) -> std::result::Result<(), FieldError> {
        let bad = |what: &str| FieldError::Bad(format!("`{group}.{key}` must be {what}"));
        match (group, key) {
            ("tip", "contact_shape") => {
                self.tip.contact_shape = match v.as_str() {
                    Some("cone") => ContactShape::Cone,
                    Some("sphere") => ContactShape::Sphere,
                    _ => return Err(bad("\"cone\" or \"sphere\"")),
                }
            }
            ("pillar", "shape") => {
                self.pillar.shape = match v.as_str() {
                    Some("cylinder") => PillarShape::Cylinder,
                    Some("prism") => PillarShape::Prism,
                    _ => return Err(bad("\"cylinder\" or \"prism\"")),
                }
            }
            ("pillar", "segments") => {
                self.pillar.segments = v
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| SEGMENTS.contains(n))
                    .ok_or_else(|| bad(&format!("an integer from {} to {}", SEGMENTS.start(), SEGMENTS.end())))?
            }
            ("raft", "enabled") => self.raft.enabled = v.as_bool().ok_or_else(|| bad("true or false"))?,
            ("raft", "edge") => {
                self.raft.edge = v
                    .as_str()
                    .and_then(|s| RaftEdge::ALL.into_iter().find(|e| e.id() == s))
                    .ok_or_else(|| bad("\"straight\", \"undercut\" or \"chamfer\""))?
            }
            _ => {
                let r = range(group, key).ok_or(FieldError::Unknown)?;
                let x = v.as_f64().filter(|x| r.contains(x)).ok_or_else(|| bad(&format!("a number from {} to {}", r.start(), r.end())))?;
                *self.number_mut(group, key).ok_or(FieldError::Unknown)? = x;
            }
        }
        Ok(())
    }

    /// Every field in its range, and the sizes in an order a support can be built in.
    pub fn validate(&self) -> std::result::Result<(), String> {
        let mut copy = *self;
        for (group, key, lo, hi) in NUMBERS {
            let x = copy.number_mut(group, key).map_or(f64::NAN, |x| *x);
            if !(x >= *lo && x <= *hi) {
                return Err(format!("`{group}.{key}` must be a number from {lo} to {hi}"));
            }
        }
        if !SEGMENTS.contains(&self.pillar.segments) {
            return Err(format!("`pillar.segments` must be from {} to {}", SEGMENTS.start(), SEGMENTS.end()));
        }
        let (tip, pillar, base) = (&self.tip, &self.pillar, &self.pillar_base);
        if tip.contact_diameter > tip.upper_diameter {
            return Err("the contact diameter must not exceed the tip's upper diameter".into());
        }
        if tip.upper_diameter > pillar.diameter {
            return Err("the tip's upper diameter must not exceed the pillar diameter".into());
        }
        if pillar.diameter > base.diameter {
            return Err("the pillar diameter must not exceed the pillar base diameter".into());
        }
        if tip.penetration > tip.length {
            return Err("the penetration must not exceed the tip length".into());
        }
        Ok(())
    }

    /// A stored preset, read field by field over `id`'s defaults: a field that doesn't read keeps
    /// its default and is named in `problems` (`light.tip.length`); a preset whose fields read
    /// but don't fit together falls back whole.
    fn from_stored(id: PresetId, v: &Value, problems: &mut Vec<String>) -> SupportPreset {
        let defaults = SupportPreset { raft: id.legacy_raft(), ..id.defaults() };
        let mut p = defaults;
        let Some(o) = v.as_object() else {
            problems.push(id.id().into());
            return p;
        };
        for group in GROUPS {
            match o.get(group) {
                None => {}
                Some(Value::Object(fields)) => {
                    for (key, value) in fields.iter().take(64) {
                        if let Err(FieldError::Bad(_)) = p.set(group, key, value) {
                            problems.push(format!("{}.{group}.{key}", id.id()));
                        }
                    }
                }
                Some(_) => problems.push(format!("{}.{group}", id.id())),
            }
        }
        // Stored before the tip had a clearance of its own: the pillar's applied up to the head.
        if o.get("tip").and_then(|t| t.get("clearance")).is_none() {
            p.tip.clearance = p.pillar.clearance;
        }
        // Stored before the tip had a limit from the normal: none held but leaving the surface.
        if o.get("tip").and_then(|t| t.get("max_normal_angle")).is_none() {
            p.tip.max_normal_angle = 90.0;
        }
        if p.validate().is_err() {
            problems.push(id.id().into());
            return defaults;
        }
        p
    }
}

/// A stored raft, read field by field over the default as [`SupportPreset::from_stored`] reads a
/// preset; problems are named `raft.<key>`.
fn raft_from_stored(v: &Value, problems: &mut Vec<String>) -> Raft {
    let mut p = PresetId::Medium.defaults();
    let Some(fields) = v.as_object() else {
        problems.push("raft".into());
        return p.raft;
    };
    for (key, value) in fields.iter().take(64) {
        if let Err(FieldError::Bad(_)) = p.set("raft", key, value) {
            problems.push(format!("raft.{key}"));
        }
    }
    if p.validate().is_err() {
        problems.push("raft".into());
        return Raft::default();
    }
    p.raft
}

/// The three presets, the one new supports take and the edits go to, and the raft.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SupportSettings {
    pub active: PresetId,
    pub light: PresetSizes,
    pub medium: PresetSizes,
    pub heavy: PresetSizes,
    pub raft: Raft,
}

impl Default for SupportSettings {
    fn default() -> Self {
        SupportSettings {
            active: PresetId::default(),
            light: PresetId::Light.defaults().sizes(),
            medium: PresetId::Medium.defaults().sizes(),
            heavy: PresetId::Heavy.defaults().sizes(),
            raft: Raft::default(),
        }
    }
}

impl SupportSettings {
    pub fn sizes(&self, id: PresetId) -> &PresetSizes {
        match id {
            PresetId::Light => &self.light,
            PresetId::Medium => &self.medium,
            PresetId::Heavy => &self.heavy,
        }
    }

    fn sizes_mut(&mut self, id: PresetId) -> &mut PresetSizes {
        match id {
            PresetId::Light => &mut self.light,
            PresetId::Medium => &mut self.medium,
            PresetId::Heavy => &mut self.heavy,
        }
    }

    /// What a support following preset `id` is built with.
    pub fn preset(&self, id: PresetId) -> SupportPreset {
        SupportPreset::on(*self.sizes(id), self.raft)
    }

    /// The preset in use: what new supports take.
    pub fn current(&self) -> SupportPreset {
        self.preset(self.active)
    }

    /// What support `s` is built with.
    pub fn of(&self, s: &crate::Support) -> SupportPreset {
        self.preset(s.preset)
    }

    /// Of `ids`, the preset whose `key` is largest; the one in use when there is none. What a
    /// thing shared by supports of several presets is sized by: a raft by their widest base, a
    /// brace by its thicker pillar.
    fn widest(&self, ids: impl IntoIterator<Item = PresetId>, key: fn(&SupportPreset) -> f64) -> SupportPreset {
        ids.into_iter().map(|id| self.preset(id)).max_by(|a, b| key(a).total_cmp(&key(b))).unwrap_or_else(|| self.current())
    }

    /// What a raft under supports following `ids` is sized by: their widest base.
    pub fn raft_preset(&self, ids: impl IntoIterator<Item = PresetId>) -> SupportPreset {
        self.widest(ids, |p| p.pillar_base.diameter)
    }

    /// What a brace between supports following `a` and `b` is sized by: the thicker pillar.
    pub fn brace_preset(&self, a: PresetId, b: PresetId) -> SupportPreset {
        self.widest([a, b], |p| p.pillar.diameter)
    }

    /// Everything but which preset is in use: what supports already placed are built from.
    pub fn built(&self) -> SupportSettings {
        SupportSettings { active: PresetId::default(), ..*self }
    }

    /// The rules the commands and the stored preferences share.
    pub fn validate(&self) -> Result<()> {
        for id in PresetId::ALL {
            self.preset(id).validate().map_err(|why| EngineError::BadParams(format!("{} preset: {why}", id.id())))?;
        }
        Ok(())
    }

    /// Merge `support.configure`'s parameters: `preset?`, `active?` and partial `tip?`, `pillar?`,
    /// `pillar_base?`, `raft?`. All or nothing: the result is validated as a whole before it replaces
    /// these settings. `preset` defaults to the active preset (the new one when `active` is given).
    pub(crate) fn configure(&mut self, p: &Value) -> Result<()> {
        let empty = serde_json::Map::new();
        let o = match p {
            Value::Null => &empty,
            Value::Object(o) => o,
            _ => return Err(EngineError::BadParams("parameters must be an object".into())),
        };
        if let Some(k) = o.keys().find(|k| !matches!(k.as_str(), "preset" | "active") && !GROUPS.contains(&k.as_str())) {
            return Err(EngineError::BadParams(format!("unknown parameter `{k}`")));
        }
        let mut next = *self;
        if let Some(active) = preset_param(p, "active")? {
            next.active = active;
        }
        let target = preset_param(p, "preset")?.unwrap_or(next.active);
        let mut preset = next.preset(target);
        for group in GROUPS {
            match o.get(group) {
                None | Some(Value::Null) => {}
                Some(Value::Object(fields)) => {
                    for (key, v) in fields {
                        preset.set(group, key, v).map_err(|e| match e {
                            FieldError::Unknown => EngineError::BadParams(format!("unknown setting `{group}.{key}`")),
                            FieldError::Bad(why) => EngineError::BadParams(why),
                        })?;
                    }
                }
                Some(_) => return Err(EngineError::BadParams(format!("`{group}` must be an object of settings"))),
            }
        }
        *next.sizes_mut(target) = preset.sizes();
        next.raft = preset.raft;
        next.validate()?;
        *self = next;
        Ok(())
    }

    /// Put preset `id`'s sizes back to their built-in values.
    pub(crate) fn reset(&mut self, id: PresetId) {
        *self.sizes_mut(id) = id.defaults().sizes();
    }

    /// Put the raft back to its built-in values.
    pub(crate) fn reset_raft(&mut self) {
        self.raft = Raft::default();
    }

    /// Settings read leniently from storage, and what could not be read (`active`,
    /// `light.tip.length`, `heavy` for a whole preset, `raft.thickness`), which fell back to
    /// defaults. Unknown keys are ignored. Settings stored when each preset had its own raft have
    /// no `raft`: they take the raft of the preset that was in use, which is what was built.
    pub fn from_stored(v: &Value) -> (SupportSettings, Vec<String>) {
        let mut s = SupportSettings::default();
        let mut problems = Vec::new();
        let Some(o) = v.as_object() else {
            if !v.is_null() {
                problems.push("support_settings".into());
            }
            return (s, problems);
        };
        if let Some(a) = o.get("active") {
            match a.as_str().and_then(PresetId::parse) {
                Some(id) => s.active = id,
                None => problems.push("active".into()),
            }
        }
        s.raft = s.active.legacy_raft();
        for id in PresetId::ALL {
            if let Some(pv) = o.get(id.id()) {
                let p = SupportPreset::from_stored(id, pv, &mut problems);
                *s.sizes_mut(id) = p.sizes();
                if id == s.active {
                    s.raft = p.raft;
                }
            }
        }
        if let Some(raft) = o.get("raft") {
            s.raft = raft_from_stored(raft, &mut problems);
        }
        (s, problems)
    }
}

/// Never fails: what doesn't read falls back to its default, with a warning in the log.
impl<'de> Deserialize<'de> for SupportSettings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let v = Value::deserialize(deserializer).unwrap_or(Value::Null);
        let (s, problems) = SupportSettings::from_stored(&v);
        for p in problems {
            log::warn!("support settings: `{p}` could not be read; using its default");
        }
        Ok(s)
    }
}

/// An optional preset name.
pub(crate) fn preset_param(p: &Value, key: &str) -> Result<Option<PresetId>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            v.as_str().and_then(PresetId::parse).map(Some).ok_or_else(|| EngineError::BadParams(format!("`{key}` must be light, medium or heavy")))
        }
    }
}
