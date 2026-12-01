//! `cargo xtask printer-catalog <dir>`: writes `crates/engine/src/printer_catalog.rs` from
//! UVtools' PrusaSlicer printer profiles (`Assets/PrusaSlicer/printer/*.ini` of a UVtools
//! release), one bundled printer preset per profile.

use std::fmt::Write as _;
use std::path::Path;

const OUT: &str = "crates/engine/src/printer_catalog.rs";

/// UVtools' file names that are not `<maker> <model>` as the maker writes it, and what the preset
/// is called instead.
const RENAMES: &[(&str, &str)] = &[
    ("EPAX DX1 PRO", "EPAX DX1 Pro"),
    ("UVtools Prusa SL1", "Prusa SL1"),
    ("UVtools Prusa SL1S SPEED", "Prusa SL1S Speed"),
    ("Voxelab Proxima 6 - SVGX", "Voxelab Proxima 6 (SVGX)"),
];

/// The format of a profile without a `FILEFORMAT_` keyword: Prusa's own printers.
const PRUSA_FORMAT: &str = "sl1";

pub fn printer_catalog(root: &Path, dir: Option<&str>) -> Vec<String> {
    let Some(dir) = dir else {
        return vec!["usage: cargo xtask printer-catalog <UVtools' Assets/PrusaSlicer/printer folder>".into()];
    };
    let mut files = match std::fs::read_dir(dir) {
        Ok(entries) => entries.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "ini")).collect::<Vec<_>>(),
        Err(e) => return vec![format!("{dir}: {e}")],
    };
    files.sort();
    let mut problems = Vec::new();
    let mut rows = Vec::new();
    for path in &files {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|text| row(stem, &text)) {
            Ok(r) => rows.push(r),
            Err(e) => problems.push(format!("{}: {e}", path.display())),
        }
    }
    if !problems.is_empty() {
        return problems;
    }
    rows.sort_by_key(|r| r.0.to_lowercase());
    let mut out = String::from(HEADER);
    for (_, line) in &rows {
        out.push_str(line);
    }
    out.push_str("];\n");
    match std::fs::write(root.join(OUT), out) {
        Ok(()) => {
            eprintln!("printer-catalog: {} printers written to {OUT}", rows.len());
            Vec::new()
        }
        Err(e) => vec![format!("{OUT}: {e}")],
    }
}

/// The catalog line for profile `stem`, and its preset's name.
fn row(stem: &str, text: &str) -> Result<(String, String), String> {
    let get = |key: &str| text.lines().find_map(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix(" = "))).ok_or_else(|| format!("no `{key}`"));
    let num = |key: &str| get(key)?.trim().parse::<f64>().map_err(|e| format!("`{key}`: {e}"));
    let int = |key: &str| get(key)?.trim().parse::<u32>().map_err(|e| format!("`{key}`: {e}"));
    let flag = |key: &str| Ok::<_, String>(get(key)?.trim() == "1");
    if get("display_orientation")?.trim() != "landscape" {
        return Err("only landscape displays are read".into());
    }
    let notes = get("printer_notes").unwrap_or("");
    let format = notes.split("\\n").find_map(|w| w.strip_prefix("FILEFORMAT_")).map_or(PRUSA_FORMAT.to_owned(), |f| f.trim().to_lowercase());
    let version = match notes.split("\\n").find_map(|w| w.strip_prefix("FILEVERSION_")) {
        Some(v) => Some(v.trim().parse::<u32>().map_err(|e| format!("`FILEVERSION_{v}`: {e}"))?),
        None => None,
    };
    let name = RENAMES.iter().find(|(from, _)| *from == stem).map_or(stem, |(_, to)| to);
    let mut line = String::new();
    let _ = writeln!(
        line,
        "    printer({name:?}, [{}, {}], [{:?}, {:?}, {:?}], [{}, {}], {format:?}, {version:?}),",
        int("display_pixels_x")?,
        int("display_pixels_y")?,
        num("display_width")?,
        num("display_height")?,
        num("max_print_height")?,
        flag("display_mirror_x")?,
        flag("display_mirror_y")?,
    );
    Ok((name.to_owned(), line))
}

const HEADER: &str = "\
// SPDX-License-Identifier: AGPL-3.0-or-later
// Converted from UVtools (AGPL-3.0), the PrusaSlicer printer profiles its v7.1.2 release ships
// (`Assets/PrusaSlicer/printer/*.ini`); see ATTRIBUTION.md. Written by
// `cargo xtask printer-catalog`: regenerate rather than edit.

//! The printers a new installation's printer presets start from ([`crate::print_presets`]):
//! name, resolution (px), display and build height (mm), mirroring (x, y), and the file the
//! printer reads, by UVtools' name for it (`encrypted.ctb` and `ctb` are CTB, encrypted or plain),
//! and its version when the profile names one.

use crate::print_presets::CatalogPrinter;

const fn printer(
    name: &'static str,
    resolution: [u32; 2],
    size: [f64; 3],
    mirror: [bool; 2],
    format: &'static str,
    version: Option<u32>,
) -> CatalogPrinter {
    CatalogPrinter { name, resolution, size, mirror, format, version }
}

#[rustfmt::skip]
pub(crate) const CATALOG: &[CatalogPrinter] = &[
";
