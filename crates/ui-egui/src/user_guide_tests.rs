//! The user guide's tables that come from the app's own tables (`docs/book/src/generated/`), so
//! the guide can't drift from what the app ships with. Each test fails when its page is out of
//! date; `cargo xtask docs --fix` rewrites them.

use crate::i18n;
use crate::keymap::{ACTIONS, Kind, RESERVED, Scope};
use crate::prefs::NAV_PRESETS;

const GENERATED: &str = "docs/book/src/generated";

/// English whatever the current language: other tests switch it.
fn en(id: &str) -> &'static str {
    i18n::english(id).unwrap_or("")
}

fn kbd(key: &str) -> String {
    format!("<kbd>{key}</kbd>")
}

fn header(test: &str, from: &str) -> String {
    format!("<!-- Written by the ui-egui test user_guide_tests::{test} from {from}.\n     Do not edit: run `cargo xtask docs --fix`. -->\n")
}

fn check(page: &str, want: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(GENERATED).join(page);
    if std::env::var_os("RESIN_DOCS_FIX").is_some() {
        std::fs::write(&path, want).unwrap();
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(have == want, "{GENERATED}/{page} is out of date: run `cargo xtask docs --fix`");
}

#[test]
fn shortcuts_page_is_current() {
    let mut out = header("shortcuts_page_is_current", "keymap::ACTIONS");
    for scope in Scope::ALL {
        out.push_str(&format!("\n### {}\n\n| Action | Default keys |\n|---|---|\n", en(scope.title())));
        for a in ACTIONS.iter().filter(|a| a.scope == scope) {
            let keys = if a.defaults.is_empty() { "none".to_string() } else { a.defaults.iter().map(|k| kbd(k)).collect::<Vec<_>>().join(" or ") };
            let held = if a.kind == Kind::Hold { " (hold)" } else { "" };
            out.push_str(&format!("| {} | {keys}{held} |\n", en(&format!("prefs.key.{}", a.id))));
        }
    }
    out.push_str("\n### Keys that can't be changed\n\n");
    out.push_str(&RESERVED.iter().map(|k| kbd(k)).collect::<Vec<_>>().join(", "));
    out.push('\n');
    check("shortcuts.md", &out);
}

#[test]
fn mouse_mappings_page_is_current() {
    let mut out = header("mouse_mappings_page_is_current", "prefs::NAV_PRESETS");
    out.push_str("\n| Mapping | What the mouse does |\n|---|---|\n");
    for (i, p) in NAV_PRESETS.iter().enumerate() {
        let default = if i == 0 { " (default)" } else { "" };
        out.push_str(&format!("| {}{default} | {} |\n", en(p.label), en(p.help)));
    }
    check("mouse-mappings.md", &out);
}
