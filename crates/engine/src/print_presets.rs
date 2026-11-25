//! The print settings card's presets ([`crate::presets`]), one kind per row of the card:
//! - printer: the printer profile but its name, which is the preset's ([`PrinterSettings`]);
//! - slicing: the Bottom Layers, Regular Layers and Slicing tabs ([`SlicingSettings`]);
//! - resin: the estimates ([`Estimates`]).
//!
//! What follows them is the session's print configuration ([`crate::PrintConfig`]): the printer
//! follows the preset its name names, the slicing and resin settings the ones
//! [`PrintFollows`] names. What follows them is in `cmd::print_preset`.

use resin_slice::{CtbFormat, Estimates, Exposure, Layers, Motion, PrintSettings, PrinterProfile, Slicing, validate};
use serde::{Deserialize, Serialize};

use crate::presets::{PresetKind, Presets};

/// What a printer preset sets: the profile, its name being the preset's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrinterSettings {
    pub resolution_x: u32,
    pub resolution_y: u32,
    pub display_x: f64,
    pub display_y: f64,
    pub build_height: f64,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub ctb_format: CtbFormat,
}

impl PrinterSettings {
    pub fn of(p: &PrinterProfile) -> PrinterSettings {
        PrinterSettings {
            resolution_x: p.resolution_x,
            resolution_y: p.resolution_y,
            display_x: p.display_x,
            display_y: p.display_y,
            build_height: p.build_height,
            mirror_x: p.mirror_x,
            mirror_y: p.mirror_y,
            ctb_format: p.ctb_format,
        }
    }

    /// The printer these settings make, called `name`.
    pub fn applied(&self, name: &str) -> PrinterProfile {
        PrinterProfile {
            name: name.into(),
            resolution_x: self.resolution_x,
            resolution_y: self.resolution_y,
            display_x: self.display_x,
            display_y: self.display_y,
            build_height: self.build_height,
            mirror_x: self.mirror_x,
            mirror_y: self.mirror_y,
            ctb_format: self.ctb_format,
        }
    }
}

/// What a slicing preset sets: how the layers are made, exposed and moved, and sliced.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlicingSettings {
    pub layers: Layers,
    pub exposure: Exposure,
    pub motion: Motion,
    pub slicing: Slicing,
}

impl SlicingSettings {
    pub fn of(s: &PrintSettings) -> SlicingSettings {
        SlicingSettings { layers: s.layers, exposure: s.exposure, motion: s.motion, slicing: s.slicing }
    }

    /// `s` with these settings in place of its own; its estimates stay.
    pub fn applied(&self, s: &PrintSettings) -> PrintSettings {
        PrintSettings { layers: self.layers, exposure: self.exposure, motion: self.motion, slicing: self.slicing, ..*s }
    }
}

pub struct PrinterPresetKind;
pub struct SlicingPresetKind;
pub struct ResinPresetKind;

impl PresetKind for PrinterPresetKind {
    const KIND: &'static str = "printer";
    type Settings = PrinterSettings;

    fn check(s: &PrinterSettings) -> Result<(), String> {
        validate(&s.applied("x"), &PrintSettings::default())
    }
}

impl PresetKind for SlicingPresetKind {
    const KIND: &'static str = "slicing";
    type Settings = SlicingSettings;

    /// The tallest printer the ranges allow: a preset's layers need fit only the printer it is
    /// applied to, which `print.configure` checks then.
    fn check(s: &SlicingSettings) -> Result<(), String> {
        let tallest = PrinterProfile { build_height: 1000.0, ..PrinterProfile::default() };
        validate(&tallest, &s.applied(&PrintSettings::default()))
    }
}

impl PresetKind for ResinPresetKind {
    const KIND: &'static str = "resin";
    type Settings = Estimates;

    fn check(s: &Estimates) -> Result<(), String> {
        validate(&PrinterProfile::default(), &PrintSettings { estimates: *s, ..PrintSettings::default() })
    }
}

pub type PrinterPresets = Presets<PrinterPresetKind>;
pub type SlicingPresets = Presets<SlicingPresetKind>;
pub type ResinPresets = Presets<ResinPresetKind>;

/// The slicing and resin presets the print configuration follows, by name, whether or not they
/// are in the library. The printer's is its name.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PrintFollows {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slicing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resin: Option<String>,
}

impl PrintFollows {
    pub fn is_empty(&self) -> bool {
        self.slicing.is_none() && self.resin.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_takes_its_part_of_the_configuration_and_leaves_the_rest() {
        let mut settings = PrintSettings::default();
        settings.layers.bottom_height = 0.1;
        settings.estimates.bottle_cost = 30.0;
        let slicing = SlicingSettings::of(&settings);
        let other = PrintSettings { estimates: Estimates { bottle_cost: 5.0, ..settings.estimates }, ..PrintSettings::default() };
        let applied = slicing.applied(&other);
        assert_eq!((applied.layers.bottom_height, applied.estimates.bottle_cost), (0.1, 5.0), "the estimates stay");
        assert!(SlicingPresetKind::check(&slicing).is_ok());
        let tall = SlicingSettings { layers: Layers { bottom_count: 200, transition_count: 200, ..slicing.layers }, ..slicing };
        assert!(SlicingPresetKind::check(&tall).is_ok(), "fits a tall enough printer");

        let printer = PrinterProfile { name: "Mine".into(), mirror_x: true, ..PrinterProfile::default() };
        let p = PrinterSettings::of(&printer);
        assert_eq!(p.applied("Mine"), printer);
        assert!(PrinterPresetKind::check(&PrinterSettings { resolution_x: 0, ..p }).is_err());
        assert!(ResinPresetKind::check(&Estimates { resin_density: -1.0, ..settings.estimates }).is_err());
    }
}
