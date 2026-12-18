//! `cargo xtask docs [--fix]`: the user guide (`docs/book`, an mdBook). Checks that the pages
//! generated from the app are current (`--fix` rewrites them): the shortcuts, mouse mappings,
//! printer list and command-line help by the crates' `user_guide` tests, the roadmap from
//! `docs/features.md` here. Then that every page is in the table of contents, every relative link
//! and image resolves and every image is shown, then builds the book when `mdbook` is installed.
//! `cargo xtask ci` runs the checks made here; its tests cover the rest.

use std::path::{Path, PathBuf};
use std::process::Command;

const BOOK: &str = "docs/book";
const SRC: &str = "docs/book/src";
/// Pages written by tests, not listed in the table of contents but included by pages that are.
const GENERATED: &str = "generated/";
/// Screenshots, each shown by a page.
const IMAGES: &str = "images";

pub fn docs(root: &Path, fix: bool) -> Vec<String> {
    let mut problems = Vec::new();
    eprintln!("== docs: generated tables");
    let mut test = Command::new(env!("CARGO"));
    // winit needs the app's platform features: alone, the UI crate does not build.
    test.args(["test", "-p", "resin-engine", "-p", "resin-ui-egui", "-p", "resinsupport", "--lib", "--bins", "--", "user_guide"]).current_dir(root);
    if fix {
        test.env("RESIN_DOCS_FIX", "1");
    }
    if !test.status().is_ok_and(|s| s.success()) {
        problems.push("the generated tables are out of date: run `cargo xtask docs --fix`".into());
    }
    problems.extend(roadmap(root, fix));
    // After the generated pages: `--fix` may have just written one the others include.
    problems.extend(links(root));
    match Command::new("mdbook").arg("build").arg(root.join(BOOK)).arg("-d").arg(root.join("target/book")).status() {
        Ok(s) if s.success() => eprintln!("  built target/book/index.html"),
        Ok(_) => problems.push("mdbook build failed".into()),
        Err(_) => eprintln!("  mdbook is not installed (`cargo install mdbook`): the book was not built"),
    }
    problems
}

/// Every page is listed in `SUMMARY.md`, every relative link, image and include resolves, and
/// every image is shown somewhere: a screenshot no page uses is one nobody keeps up to date.
pub fn links(root: &Path) -> Vec<String> {
    let src = root.join(SRC);
    let mut problems = Vec::new();
    let summary = match std::fs::read_to_string(src.join("SUMMARY.md")) {
        Ok(s) => s,
        Err(e) => return vec![format!("{SRC}/SUMMARY.md: {e}")],
    };
    let listed: Vec<String> = targets(&summary).into_iter().filter(|t| !t.is_empty()).collect();
    let mut pages = Vec::new();
    markdown_files(&src, &mut pages);
    pages.sort();
    let mut used = Vec::new();
    for page in &pages {
        let Ok(rel) = page.strip_prefix(&src) else { continue };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if rel != "SUMMARY.md" && !rel.starts_with(GENERATED) && !listed.contains(&rel) {
            problems.push(format!("{SRC}/{rel}: not in SUMMARY.md"));
        }
        let Ok(text) = std::fs::read_to_string(page) else {
            problems.push(format!("{SRC}/{rel}: unreadable"));
            continue;
        };
        let dir = page.parent().unwrap_or(&src);
        for target in targets(&text).into_iter().chain(includes(&text)) {
            let path = target.split('#').next().unwrap_or("");
            // An empty link in SUMMARY.md is a draft chapter, still to write.
            if path.is_empty() || path.contains("://") || path.starts_with("mailto:") {
                continue;
            }
            let file = dir.join(path);
            if !file.exists() {
                problems.push(format!("{SRC}/{rel}: `{target}` does not exist"));
            }
            used.push(file.canonicalize().unwrap_or(file));
        }
    }
    let mut images: Vec<PathBuf> =
        std::fs::read_dir(src.join(IMAGES)).into_iter().flatten().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_file()).collect();
    images.sort();
    for image in images {
        let shown = image.canonicalize().unwrap_or_else(|_| image.clone());
        if !used.contains(&shown) {
            let name = image.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            problems.push(format!("{SRC}/{IMAGES}/{name}: no page shows it"));
        }
    }
    problems
}

const FEATURES: &str = "docs/features.md";
const ROADMAP: &str = "docs/book/src/generated/roadmap.md";

/// The roadmap page: each category's **Not yet** stories in `docs/features.md`, which says what is
/// missing; `--fix` writes it, otherwise a page out of date is a problem.
pub fn roadmap(root: &Path, fix: bool) -> Vec<String> {
    let features = match std::fs::read_to_string(root.join(FEATURES)) {
        Ok(s) => s,
        Err(e) => return vec![format!("{FEATURES}: {e}")],
    };
    let want = roadmap_page(&features);
    if fix && let Err(e) = std::fs::write(root.join(ROADMAP), &want) {
        return vec![format!("{ROADMAP}: {e}")];
    }
    match std::fs::read_to_string(root.join(ROADMAP)) {
        Ok(have) if have == want => Vec::new(),
        _ => vec![format!("{ROADMAP} is out of date: run `cargo xtask docs --fix`")],
    }
}

fn roadmap_page(features: &str) -> String {
    let mut out = String::from(
        "<!-- Written by `cargo xtask docs --fix` from the Not yet stories of docs/features.md.\n     Do not edit: change docs/features.md. -->\n",
    );
    let mut category = "";
    let mut in_not_yet = false;
    for line in features.lines() {
        if let Some(name) = line.strip_prefix("## ") {
            category = name.trim();
            in_not_yet = false;
        } else if line.starts_with('#') {
            in_not_yet = false;
        } else if line.trim() == "**Not yet**" {
            in_not_yet = true;
            out.push_str(&format!("\n## {category}\n\n"));
        } else if in_not_yet && let Some(story) = line.strip_prefix("- ") {
            out.push_str(&format!("- {}\n", story.replace("**", "")));
        }
    }
    out
}

fn markdown_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for path in entries.filter_map(|e| e.ok().map(|e| e.path())) {
        if path.is_dir() {
            markdown_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path);
        }
    }
}

/// The targets of `[text](target)` and `![alt](target)` outside code.
fn targets(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut rest = line;
        while let Some(at) = rest.find("](") {
            rest = &rest[at + 2..];
            let Some(end) = rest.find(')') else { break };
            let target = rest[..end].split_whitespace().next().unwrap_or("");
            out.push(target.trim_matches(['<', '>']).to_string());
            rest = &rest[end..];
        }
    }
    out
}

/// The files of `{{#include file}}`, without a line range.
fn includes(text: &str) -> Vec<String> {
    text.split("{{#include ").skip(1).filter_map(|s| s.split("}}").next()).map(|s| s.trim().split(':').next().unwrap_or("").to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roadmap_takes_each_categorys_not_yet_stories() {
        let md = "## Files\n\n### Import\n- Command: `x`\n\n**Not yet**\n- **As a** maker, **I want** OBJ.\n\n## Working\n\n### Undo\n- Ctrl+Z\n";
        assert!(roadmap_page(md).ends_with("\n## Files\n\n- As a maker, I want OBJ.\n"));
    }

    #[test]
    fn reads_links_images_and_includes_outside_code() {
        let md = "See [a](a.md#x) and ![b](img/b.png \"t\").\n```\n[no](skip.md)\n```\n{{#include generated/k.md:3:5}}\n";
        assert_eq!(targets(md), ["a.md#x", "img/b.png"]);
        assert_eq!(includes(md), ["generated/k.md"]);
    }
}
