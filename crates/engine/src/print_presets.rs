//! The print settings card's presets ([`crate::presets`]), one kind per row of the card:
//! - printer: the printer profile but its name, which is the preset's ([`PrinterSettings`]);
//! - slicing: the Bottom Layers, Regular Layers and Slicing tabs ([`SlicingSettings`]);
//! - resin: the estimates ([`Estimates`]).
//!
//! What follows them is the session's print configuration ([`crate::PrintConfig`]): the printer
//! follows the preset its name names, the slicing and resin settings the ones
//! [`PrintFollows`] names. What follows them is in `cmd::print_preset`.

use std::sync::OnceLock;

use resin_slice::{CtbFormat, Estimates, Exposure, FileFormat, Layers, Motion, PrintSettings, PrinterProfile, Slicing, validate};
use serde::{Deserialize, Serialize};

use crate::presets::{Preset, PresetKind, Presets};
use crate::printer_catalog::CATALOG;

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
    /// Presets stored before it existed read CTB, as stored printers do.
    #[serde(default)]
    pub file_format: FileFormat,
    /// Presets stored before it existed read none, the format's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_version: Option<u32>,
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
            file_format: p.file_format,
            file_version: p.file_version,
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
            file_format: self.file_format,
            file_version: self.file_version,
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

/// A bundled printer ([`crate::printer_catalog`]).
pub(crate) struct CatalogPrinter {
    pub name: &'static str,
    pub resolution: [u32; 2],
    /// The display's width and depth and the build height, mm.
    pub size: [f64; 3],
    pub mirror: [bool; 2],
    /// UVtools' name for the file the printer reads.
    pub format: &'static str,
    /// The file's version, when the printer's profile names one (`FILEVERSION_`).
    pub version: Option<u32>,
}

impl CatalogPrinter {
    /// Its preset; none when its format is unknown.
    fn preset(&self) -> Option<Preset<PrinterSettings>> {
        let (file_format, ctb_format) = match self.format {
            "encrypted.ctb" => (FileFormat::CTB, CtbFormat::Encrypted),
            // Plain CTB in the version UVtools gives it, 3 or 4; v2 for the one it gives none.
            "ctb" => (FileFormat::CTB, CtbFormat::V2),
            other => (FileFormat::from_id(other)?, CtbFormat::default()),
        };
        let ([resolution_x, resolution_y], [display_x, display_y, build_height], [mirror_x, mirror_y]) = (self.resolution, self.size, self.mirror);
        let settings = PrinterSettings {
            resolution_x,
            resolution_y,
            display_x,
            display_y,
            build_height,
            mirror_x,
            mirror_y,
            ctb_format,
            file_format,
            file_version: self.version,
        };
        Some(Preset { name: self.name.into(), settings })
    }
}

/// [`validate`], and a file version the printer's format comes in.
pub(crate) fn validate_printer(p: &PrinterProfile, s: &PrintSettings) -> Result<(), String> {
    validate(p, s)?;
    let versions = resin_io::printer_file::spec(p.file_format).versions;
    if p.file_format == FileFormat::CTB
        && p.ctb_format == CtbFormat::Encrypted
        && p.file_version.is_some_and(|v| v != resin_io::ctb::ENCRYPTED_VERSION)
    {
        return Err("`printer.file_version` must be null or 5 for an encrypted CTB".into());
    }
    match p.file_version {
        Some(v) if !versions.contains(&v) => Err(match versions {
            [] => format!("`printer.file_version` must be null: {} files have no versions", p.file_format.name()),
            _ => format!(
                "`printer.file_version` must be null or one of {}, the versions of {} files",
                versions.iter().map(u32::to_string).collect::<Vec<_>>().join(", "),
                p.file_format.name()
            ),
        }),
        _ => Ok(()),
    }
}

pub struct PrinterPresetKind;
pub struct SlicingPresetKind;
pub struct ResinPresetKind;

impl PresetKind for PrinterPresetKind {
    const KIND: &'static str = "printer";
    type Settings = PrinterSettings;

    fn check(s: &PrinterSettings) -> Result<(), String> {
        validate_printer(&s.applied("x"), &PrintSettings::default())
    }

    /// [`crate::printer_catalog`]'s printers; one that would not be a preset is left out
    /// (`bundled_printers_are_all_presets` keeps there being none).
    fn bundled() -> &'static [Preset<PrinterSettings>] {
        static BUNDLED: OnceLock<Vec<Preset<PrinterSettings>>> = OnceLock::new();
        BUNDLED.get_or_init(|| {
            let mut all: Vec<_> = CATALOG.iter().filter_map(CatalogPrinter::preset).filter(|p| Self::check(&p.settings).is_ok()).collect();
            all.sort_by_key(|p| p.name.to_lowercase());
            all
        })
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
    use crate::presets::bundled;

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
        assert!(PrinterPresetKind::check(&PrinterSettings { resolution_x: 0, ..p.clone() }).is_err());
        assert!(PrinterPresetKind::check(&PrinterSettings { file_version: Some(5), ..p.clone() }).is_ok());
        assert!(PrinterPresetKind::check(&PrinterSettings { file_version: Some(6), ..p.clone() }).is_err(), "no CTB v6");
        let goo = PrinterSettings { file_format: FileFormat::from_id("goo").unwrap(), ..p };
        assert!(PrinterPresetKind::check(&PrinterSettings { file_version: Some(51), ..goo.clone() }).is_ok());
        assert!(PrinterPresetKind::check(&PrinterSettings { file_version: Some(5), ..goo }).is_err(), "a CTB version");
        assert!(ResinPresetKind::check(&Estimates { resin_density: -1.0, ..settings.estimates }).is_err());
    }

    /// The user guide's printer list (`docs/book/src/generated/printers.md`), written from the
    /// bundled printers so it can't drift from them. `cargo xtask docs --fix` rewrites it.
    #[test]
    fn user_guide_printer_list_is_current() {
        let file = |s: &PrinterSettings| {
            let id = s.file_format.id();
            let kind = match (s.file_format == FileFormat::CTB, s.ctb_format, s.file_version) {
                (true, CtbFormat::Encrypted, _) => "CTB, encrypted v5".to_string(),
                (true, CtbFormat::V2, v) => format!("CTB, plain v{}", v.unwrap_or(2)),
                (false, _, Some(v)) if id == "goo" => format!("`.goo` V{}.{}", v / 10, v % 10),
                _ => format!("`.{id}`"),
            };
            let written = if crate::io::printer_file::is_written(s.file_format) { "yes" } else { "not yet" };
            (kind, written)
        };
        let mm = |v: f64| format!("{v:.2}").trim_end_matches('0').trim_end_matches('.').to_string();
        let mut out = String::from(
            "<!-- Written by the resin-engine test print_presets::tests::user_guide_printer_list_is_current from the\n     bundled printers. Do not edit: run `cargo xtask docs --fix`. -->\n",
        );
        let mut maker = "";
        for p in PrinterPresetKind::bundled() {
            let first = p.name.split_whitespace().next().unwrap_or("");
            if first != maker {
                maker = first;
                out.push_str(&format!(
                    "\n## {maker}\n\n| Printer | Resolution (px) | Screen (mm) | Build height (mm) | File | Exported |\n|---|---|---|---|---|---|\n"
                ));
            }
            let s = &p.settings;
            let (kind, written) = file(s);
            out.push_str(&format!(
                "| {} | {} × {} | {} × {} | {} | {kind} | {written} |\n",
                p.name,
                s.resolution_x,
                s.resolution_y,
                mm(s.display_x),
                mm(s.display_y),
                mm(s.build_height)
            ));
        }
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/book/src/generated/printers.md");
        if std::env::var_os("RESIN_DOCS_FIX").is_some() {
            std::fs::write(&path, &out).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(have == out, "docs/book/src/generated/printers.md is out of date: run `cargo xtask docs --fix`");
    }

    #[test]
    fn bundled_printers_are_all_presets() {
        let all = PrinterPresetKind::bundled();
        assert_eq!(all.len(), CATALOG.len(), "none left out: a format or a value it does not take");
        assert!(all.windows(2).all(|w| w[0].name.to_lowercase() < w[1].name.to_lowercase()), "sorted, each name once");
        assert!(all.iter().all(|p| resin_geom::check_preset_name(&p.name).is_ok()));
        let find = bundled::<PrinterPresetKind>;
        let saturn = find("elegoo saturn 2").map(|p| &p.settings);
        assert_eq!(saturn.map(|s| (s.resolution_x, s.file_format, s.ctb_format)), Some((7680, FileFormat::CTB, CtbFormat::Encrypted)));
        let mars = find("Elegoo Mars").map(|p| (p.settings.file_format, p.settings.ctb_format));
        assert_eq!(mars, Some((FileFormat::CTB, CtbFormat::V2)), "UVtools' plain CTB");
        let version = |name: &str| find(name).map(|p| p.settings.file_version);
        assert_eq!(version("Elegoo Saturn"), Some(Some(3)), "recorded, though v2 is written until v3 is");
        assert_eq!(version("Elegoo Mars 2"), Some(Some(4)));
        assert_eq!(version("Elegoo Mars"), Some(None), "its profile names none: UVtools' CTB default");
        assert_eq!(version("Elegoo Jupiter 2"), Some(Some(51)), "GOO V5.1");
        assert_eq!(version("Anycubic Photon Mono M5s"), Some(Some(518)));
        assert_eq!(version("Elegoo Saturn 3"), Some(None), "the format's default");
        assert_eq!(find("Elegoo Saturn 3").map(|p| p.settings.file_format.id()), Some("goo"));
        assert_eq!(find("Prusa SL1").map(|p| p.settings.file_format.id()), Some("sl1"));
        assert_eq!(find("Nova3D Whale").map(|p| p.settings.file_format.id()), Some("rgb.cws"));
    }
}
