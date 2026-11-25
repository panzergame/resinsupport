//! What follows the print settings card's presets: the session's print configuration
//! (`printer.preset.*`, `slicing.preset.*`, `resin.preset.*`, run by [`super::preset`]). It is
//! outside the scene, so following, renaming and relinking touch no scene and no model.

use resin_geom::same_preset_name;
use resin_slice::Estimates;
use serde_json::Value;

use crate::presets::{Follow, Preset, Presets};
use crate::{PrinterPresetKind, PrinterSettings, ResinPresetKind, Result, Session, SlicingPresetKind, SlicingSettings};

/// Whether `follows` names the preset called `name`.
fn names(follows: Option<&str>, name: &str) -> bool {
    follows.is_some_and(|f| same_preset_name(f, name))
}

impl Follow for PrinterPresetKind {
    const TARGET_PARAMS: &'static [&'static str] = &[];
    type Target = ();

    fn library(s: &Session) -> &Presets<Self> {
        &s.presets.printer
    }

    fn library_mut(s: &mut Session) -> &mut Presets<Self> {
        &mut s.presets.printer
    }

    fn target(_: &Session, _: &Value) -> Result<()> {
        Ok(())
    }

    fn settings(s: &Session, (): &()) -> Result<PrinterSettings> {
        Ok(PrinterSettings::of(&s.print_config.printer))
    }

    /// The printer follows the preset its name names: it takes the preset's.
    fn link(s: &mut Session, (): &(), preset: &Preset<PrinterSettings>) -> Result<()> {
        s.print_config.printer.name = preset.name.clone();
        Ok(())
    }

    fn rename(s: &mut Session, old: &str, new: &str) -> Result<Vec<u64>> {
        if names(Some(&s.print_config.printer.name), old) {
            s.print_config.printer.name = new.into();
        }
        Ok(Vec::new())
    }

    fn relink(s: &mut Session, old: &str, preset: &Preset<PrinterSettings>) -> Result<Vec<u64>> {
        if names(Some(&s.print_config.printer.name), old) {
            s.print_config.printer = preset.settings.applied(&preset.name);
        }
        Ok(Vec::new())
    }
}

impl Follow for SlicingPresetKind {
    const TARGET_PARAMS: &'static [&'static str] = &[];
    type Target = ();

    fn library(s: &Session) -> &Presets<Self> {
        &s.presets.slicing
    }

    fn library_mut(s: &mut Session) -> &mut Presets<Self> {
        &mut s.presets.slicing
    }

    fn target(_: &Session, _: &Value) -> Result<()> {
        Ok(())
    }

    fn settings(s: &Session, (): &()) -> Result<SlicingSettings> {
        Ok(SlicingSettings::of(&s.print_config.settings))
    }

    fn link(s: &mut Session, (): &(), preset: &Preset<SlicingSettings>) -> Result<()> {
        s.print_config.presets.slicing = Some(preset.name.clone());
        Ok(())
    }

    fn rename(s: &mut Session, old: &str, new: &str) -> Result<Vec<u64>> {
        if names(s.print_config.presets.slicing.as_deref(), old) {
            s.print_config.presets.slicing = Some(new.into());
        }
        Ok(Vec::new())
    }

    fn relink(s: &mut Session, old: &str, preset: &Preset<SlicingSettings>) -> Result<Vec<u64>> {
        if names(s.print_config.presets.slicing.as_deref(), old) {
            s.print_config.settings = preset.settings.applied(&s.print_config.settings);
            s.print_config.presets.slicing = Some(preset.name.clone());
        }
        Ok(Vec::new())
    }
}

impl Follow for ResinPresetKind {
    const TARGET_PARAMS: &'static [&'static str] = &[];
    type Target = ();

    fn library(s: &Session) -> &Presets<Self> {
        &s.presets.resin
    }

    fn library_mut(s: &mut Session) -> &mut Presets<Self> {
        &mut s.presets.resin
    }

    fn target(_: &Session, _: &Value) -> Result<()> {
        Ok(())
    }

    fn settings(s: &Session, (): &()) -> Result<Estimates> {
        Ok(s.print_config.settings.estimates)
    }

    fn link(s: &mut Session, (): &(), preset: &Preset<Estimates>) -> Result<()> {
        s.print_config.presets.resin = Some(preset.name.clone());
        Ok(())
    }

    fn rename(s: &mut Session, old: &str, new: &str) -> Result<Vec<u64>> {
        if names(s.print_config.presets.resin.as_deref(), old) {
            s.print_config.presets.resin = Some(new.into());
        }
        Ok(Vec::new())
    }

    fn relink(s: &mut Session, old: &str, preset: &Preset<Estimates>) -> Result<Vec<u64>> {
        if names(s.print_config.presets.resin.as_deref(), old) {
            s.print_config.settings.estimates = preset.settings;
            s.print_config.presets.resin = Some(preset.name.clone());
        }
        Ok(Vec::new())
    }
}
