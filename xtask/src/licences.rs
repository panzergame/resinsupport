//! `cargo xtask licences [--check]`: `THIRD-PARTY-LICENSES.txt`, the licences of every crate built
//! into the programs we ship, on each system we ship them for. The desktop app embeds it
//! (`--licences`), the packages and the web app's site carry it. `--check`, in `cargo xtask ci`,
//! fails when it is out of date: write it again after a change to `Cargo.lock`.
//!
//! Ported from SolidCraft's `xtask/src/licences.rs` (MIT OR Apache-2.0) at `dd80203d8e`, reduced; see
//! ATTRIBUTION.md. Ours keeps to the systems shipped, and refuses a crate whose licence text it
//! cannot give.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

const FILE: &str = "THIRD-PARTY-LICENSES.txt";
/// The programs shipped, and what they are built for (`.github/workflows/release.yml`, `pages.yml`).
const SHIPPED: &[(&str, &str)] = &[
    ("resinsupport", "x86_64-unknown-linux-gnu"),
    ("resinsupport", "x86_64-pc-windows-msvc"),
    ("resinsupport", "aarch64-apple-darwin"),
    ("resinsupport", "x86_64-apple-darwin"),
    ("resinsupport-web", "wasm32-unknown-unknown"),
];
const LICENCE_NAMES: &[&str] = &["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT"];
/// Crates whose package has no licence file, by repository: the notice taken from there.
const NOTICES: &[(&str, &str)] = &[
    ("https://github.com/madsmtm/objc2", "packaging/notices/objc2.txt"),
    ("https://github.com/DoumanAsh/clipboard-win", "packaging/notices/clipboard-win.txt"),
    ("http://github.com/SSheldon/rust-dispatch", "packaging/notices/dispatch.txt"),
];
/// The licence texts of the fonts a crate embeds, in a folder of its package.
const FONTS: &[(&str, &str)] = &[("epaint_default_fonts", "fonts")];
/// The Apache licence's text, for the crates without a file that offer it.
const APACHE: &str = "licenses/LICENSE-APACHE-SolidCraft";
/// The font of the labels' letters.
const LIBERATION: &str = "assets/fonts/liberation-sans/OFL.txt";

pub fn licences(root: &Path, check: bool) -> Vec<String> {
    let text = match shipped(root).and_then(|crates| render(root, &crates)) {
        Ok(t) => t,
        Err(problems) => return problems,
    };
    let path = root.join(FILE);
    if check {
        let old = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        return if old == text { Vec::new() } else { vec![format!("{FILE} is out of date: run `cargo xtask licences`")] };
    }
    match std::fs::write(&path, &text) {
        Ok(()) => Vec::new(),
        Err(e) => vec![format!("{FILE}: {e}")],
    }
}

/// A licence text, and what it covers.
type Texts = BTreeMap<String, (String, BTreeSet<String>)>;

/// The crates in the shipped programs, ours left out, by name and version.
fn shipped(root: &Path) -> Result<BTreeMap<(String, String), Value>, Vec<String>> {
    let mut crates = BTreeMap::new();
    for (program, target) in SHIPPED {
        let out = Command::new(env!("CARGO"))
            .args(["metadata", "--format-version", "1", "--locked", "--filter-platform", target])
            .current_dir(root)
            .output()
            .map_err(|e| vec![format!("cargo metadata: {e}")])?;
        if !out.status.success() {
            return Err(vec![format!("cargo metadata for {target}: {}", String::from_utf8_lossy(&out.stderr))]);
        }
        let meta: Value = serde_json::from_slice(&out.stdout).map_err(|e| vec![format!("cargo metadata for {target}: {e}")])?;
        for p in reachable(&meta, program) {
            crates.insert((field(p, "name").to_string(), field(p, "version").to_string()), p.clone());
        }
    }
    Ok(crates)
}

/// The packages `program` links, but for the workspace's own: dependencies of its build scripts and
/// tests are not shipped.
fn reachable<'a>(meta: &'a Value, program: &str) -> Vec<&'a Value> {
    let list = |v: &'a Value| v.as_array().into_iter().flatten();
    let packages: BTreeMap<&str, &Value> = list(&meta["packages"]).map(|p| (field(p, "id"), p)).collect();
    let nodes: BTreeMap<&str, &Value> = list(&meta["resolve"]["nodes"]).map(|n| (field(n, "id"), n)).collect();
    let members: BTreeSet<&str> = list(&meta["workspace_members"]).filter_map(Value::as_str).collect();
    let mut seen = BTreeSet::new();
    let mut queue: Vec<&str> = members.iter().copied().filter(|id| packages.get(id).is_some_and(|p| field(p, "name") == program)).collect();
    while let Some(id) = queue.pop() {
        if !seen.insert(id) {
            continue;
        }
        let deps = nodes.get(id).into_iter().flat_map(|n| list(&n["deps"]));
        queue.extend(deps.filter(|d| list(&d["dep_kinds"]).any(|k| k["kind"].is_null())).map(|d| field(d, "pkg")));
    }
    seen.into_iter().filter(|id| !members.contains(id)).filter_map(|id| packages.get(id).copied()).collect()
}

fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn render(root: &Path, crates: &BTreeMap<(String, String), Value>) -> Result<String, Vec<String>> {
    let mut texts = Texts::new();
    let mut problems = Vec::new();
    let mut list = String::new();
    for ((name, version), p) in crates {
        let label = format!("{name} {version}");
        let licence = field(p, "license");
        list += &format!("{label}  ({})\n", if licence.is_empty() { "see its licence file" } else { licence });
        let dir = Path::new(field(p, "manifest_path")).parent().unwrap_or(root);
        let mut files = licence_files(dir, p);
        if files.is_empty() {
            if let Some((_, notice)) = NOTICES.iter().find(|(repository, _)| field(p, "repository") == *repository) {
                files.push(root.join(notice));
            } else if licence.contains("Apache-2.0") {
                files.push(root.join(APACHE));
            } else {
                problems.push(format!("{label} ({licence}) has no licence file: add its notice to packaging/notices and NOTICES"));
            }
        }
        if let Some((_, folder)) = FONTS.iter().find(|(n, _)| n == name) {
            files.extend(entries(&dir.join(folder)).into_iter().filter(|f| f.extension().is_some_and(|e| e == "txt")));
        }
        for f in files {
            add(&mut texts, &f, label.clone(), &mut problems);
        }
    }
    add(&mut texts, &root.join(LIBERATION), "Liberation Sans (font of the labels' letters)".into(), &mut problems);
    if !problems.is_empty() {
        return Err(problems);
    }

    let rule = "=".repeat(80);
    let mut out = format!(
        "Third-party software in ResinSupport\n\n\
         The desktop and browser versions of ResinSupport are built from the {} Rust crates below and the Rust\n\
         standard library (MIT OR Apache-2.0, https://github.com/rust-lang/rust). Their licence texts follow.\n\
         ResinSupport's own licence is in LICENSE; ATTRIBUTION.md lists the code taken from other projects.\n\
         Written by `cargo xtask licences`: do not edit.\n\n{list}",
        crates.len()
    );
    let mut sections: Vec<(String, String)> = texts.into_values().map(|(text, names)| (wrap(names), text)).collect();
    sections.sort();
    for (names, text) in sections {
        out += &format!("\n{rule}\n{names}\n{rule}\n\n{text}\n");
    }
    Ok(out)
}

/// The licence and notice files of the package in `dir`, and the one its manifest names.
fn licence_files(dir: &Path, p: &Value) -> Vec<std::path::PathBuf> {
    let named = p["license_file"].as_str().map(|f| dir.join(f));
    let mut files: Vec<_> = entries(dir)
        .into_iter()
        .filter(|f| {
            let name = f.file_name().unwrap_or_default().to_string_lossy().to_ascii_uppercase();
            LICENCE_NAMES.iter().any(|k| name.starts_with(k))
        })
        .collect();
    if let Some(f) = named
        && !files.contains(&f)
    {
        files.push(f);
    }
    files
}

/// The files of `dir`, sorted.
fn entries(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort();
    files
}

/// Add the text of `file` for `label`; texts that differ only in their spacing are given once.
fn add(texts: &mut Texts, file: &Path, label: String, problems: &mut Vec<String>) {
    match std::fs::read(file) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n").trim_matches(['\n', ' ', '\u{feff}']).to_string();
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if words.is_empty() {
                problems.push(format!("{}: empty", file.display()));
                return;
            }
            texts.entry(words).or_insert_with(|| (text, BTreeSet::new())).1.insert(label);
        }
        Err(e) => problems.push(format!("{}: {e}", file.display())),
    }
}

/// The names, in lines of at most 100 characters.
fn wrap(names: BTreeSet<String>) -> String {
    let mut lines = vec![String::new()];
    for name in names {
        match lines.last_mut() {
            Some(line) if line.is_empty() => *line = name,
            Some(line) if line.len() + name.len() + 2 <= 100 => *line += &format!(", {name}"),
            Some(line) => {
                line.push(',');
                lines.push(name);
            }
            None => {}
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_what_the_program_links_is_listed() {
        let dep = |pkg: &str, kind: Value| json!({ "pkg": pkg, "dep_kinds": [{ "kind": kind }] });
        let package = |id: &str| json!({ "id": id, "name": id, "version": "1.0.0" });
        let packages = ["app", "ours", "linked", "deeper", "tests", "build", "other"].map(package);
        let meta = json!({
            "packages": packages,
            "workspace_members": ["app", "ours", "other"],
            "resolve": { "nodes": [
                { "id": "app", "deps": [dep("ours", Value::Null), dep("tests", json!("dev")), dep("build", json!("build"))] },
                { "id": "ours", "deps": [dep("linked", Value::Null)] },
                { "id": "linked", "deps": [dep("deeper", Value::Null)] },
                { "id": "other", "deps": [dep("tests", Value::Null)] },
            ] },
        });
        let names: Vec<_> = reachable(&meta, "app").into_iter().map(|p| field(p, "name")).collect();
        assert_eq!(names, ["deeper", "linked"]);
    }

    #[test]
    fn a_crate_without_its_licence_text_is_refused() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let one = |licence: &str, repository: &str| {
            let p = json!({ "license": licence, "repository": repository, "manifest_path": root.join("no/such/Cargo.toml") });
            render(root, &BTreeMap::from([(("part".to_string(), "1.0.0".to_string()), p)]))
        };
        assert!(one("MIT", "https://example.com").unwrap_err()[0].starts_with("part 1.0.0 (MIT) has no licence file"));
        assert!(one("MIT OR Apache-2.0", "").unwrap().contains("Apache License"));
        assert!(one("MIT", "https://github.com/madsmtm/objc2").unwrap().contains("Mads Marquart"));
    }
}
