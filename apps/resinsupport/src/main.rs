//! ResinSupport desktop app: reads the command line, opens the window and hands it to the egui
//! front end.
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
Usage: resinsupport [OPTIONS] [FILE.stl | PROJECT.rsup]...

Prepares STL models for resin printers. A PROJECT (the last one given) is opened when the
window opens, then each FILE is imported.

Options:
  -h, --help     Print this help and exit
  -V, --version  Print the version and exit
      --licences Print the licences of ResinSupport and of what it is built from, and exit
  --             Treat every later argument as a file
";

/// The licence texts a copy of the program must come with. In the program itself: on Windows it is a
/// lone file.
const LICENCES: &[&str] = &[
    include_str!("../../../LICENSE"),
    include_str!("../../../ATTRIBUTION.md"),
    include_str!("../../../licenses/LICENSE-AGPL-UVtools"),
    include_str!("../../../licenses/LICENSE-APACHE-SolidCraft"),
    include_str!("../../../licenses/LICENSE-MIT-SolidCraft"),
    include_str!("../../../licenses/LICENSE-MIT-tstack"),
    include_str!("../../../THIRD-PARTY-LICENSES.txt"),
];

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Cli {
    Help,
    Version,
    Licences,
    Open(Vec<PathBuf>),
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Cli, String> {
    let mut files = Vec::new();
    let mut options = true;
    for arg in args {
        if options {
            match arg.to_str() {
                Some("-h" | "--help") => return Ok(Cli::Help),
                Some("-V" | "--version") => return Ok(Cli::Version),
                Some("--licences" | "--licenses") => return Ok(Cli::Licences),
                Some("--") => {
                    options = false;
                    continue;
                }
                // A lone `-` is a file name, as in most tools.
                Some(s) if s.starts_with('-') && s != "-" => return Err(format!("unknown option `{s}`")),
                _ => {}
            }
        }
        files.push(PathBuf::from(arg));
    }
    Ok(Cli::Open(files))
}

/// The files that can be opened; the others are reported on stderr so the window still opens
/// with the rest.
fn usable(files: Vec<PathBuf>) -> Vec<PathBuf> {
    files
        .into_iter()
        .filter(|f| {
            let problem = if !f.is_file() {
                Some("no such file")
            } else if !f.extension().is_some_and(|e| e.eq_ignore_ascii_case("stl") || e.eq_ignore_ascii_case("rsup")) {
                Some("not an .stl or .rsup file")
            } else {
                None
            };
            if let Some(p) = problem {
                eprintln!("resinsupport: {}: {p}", f.display());
            }
            problem.is_none()
        })
        .collect()
}

/// The reverse-DNS id: the Wayland app_id and X11 class, which desktops match to the installed
/// `.desktop` entry and its icon (`assets/platforms/linux`, `packaging/env.sh`).
const APP_ID: &str = "io.github.panzergame.resinsupport";

fn viewport() -> eframe::egui::ViewportBuilder {
    let builder = eframe::egui::ViewportBuilder::default()
        .with_title("ResinSupport")
        .with_app_id(APP_ID)
        .with_inner_size([1280.0, 800.0])
        .with_drag_and_drop(true);
    // macOS takes the bundle's icon (`assets/platforms/macos`); elsewhere a window from `cargo run`
    // has no installed entry to take it from.
    #[cfg(not(target_os = "macos"))]
    let builder = match eframe::icon_data::from_png_bytes(include_bytes!(
        "../../../assets/icons/app/linux/hicolor/256x256/apps/io.github.panzergame.resinsupport.png"
    )) {
        Ok(icon) => builder.with_icon(std::sync::Arc::new(icon)),
        Err(e) => {
            log::warn!("app icon: {e}");
            builder
        }
    };
    builder
}

fn main() -> ExitCode {
    // A broken Vulkan driver logs warnings on every start while wgpu falls back to another one.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,wgpu_hal=error")).init();
    let files = match parse(std::env::args_os().skip(1)) {
        Ok(Cli::Help) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Cli::Version) => {
            println!("resinsupport {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Ok(Cli::Licences) => {
            // Not `print!`, which panics when the reader stops early (`| head`).
            let mut out = std::io::stdout().lock();
            let written = LICENCES.iter().try_for_each(|text| writeln!(out, "{text}"));
            return if written.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
        }
        Ok(Cli::Open(files)) => usable(files),
        Err(e) => {
            eprintln!("resinsupport: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let options = eframe::NativeOptions {
        viewport: viewport(),
        // eframe would otherwise key its storage on the app id; the preferences stay where
        // releases before the app id kept them.
        persistence_path: eframe::storage_dir("ResinSupport").map(|d| d.join("app.ron")),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    let run = eframe::run_native(
        "ResinSupport",
        options,
        Box::new(|cc| {
            let mut app = resin_ui_egui::ResinApp::new(cc)?;
            if let Some(dir) = eframe::storage_dir("ResinSupport") {
                app.keep_unsaved_work(&cc.egui_ctx, dir.join("recovery"));
            }
            app.open_later(files);
            Ok(Box::new(app) as Box<dyn eframe::App>)
        }),
    );
    match run {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("resinsupport: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user guide's command-line help (`docs/book/src/generated/usage.md`), written from
    /// [`USAGE`] so it can't drift from it. `cargo xtask docs --fix` rewrites it.
    #[test]
    fn user_guide_usage_is_current() {
        let out = format!(
            "<!-- Written by the resinsupport test tests::user_guide_usage_is_current from USAGE.\n     Do not edit: run `cargo xtask docs --fix`. -->\n\n```text\n{USAGE}```\n"
        );
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/book/src/generated/usage.md");
        if std::env::var_os("RESIN_DOCS_FIX").is_some() {
            std::fs::write(&path, &out).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(have == out, "docs/book/src/generated/usage.md is out of date: run `cargo xtask docs --fix`");
    }

    fn args(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
    }

    #[test]
    fn options_and_files() {
        assert_eq!(parse(args(&[])), Ok(Cli::Open(vec![])));
        assert_eq!(parse(args(&["a.stl", "b.STL"])), Ok(Cli::Open(vec!["a.stl".into(), "b.STL".into()])));
        assert_eq!(parse(args(&["a.stl", "--help"])), Ok(Cli::Help));
        assert_eq!(parse(args(&["-V"])), Ok(Cli::Version));
        assert_eq!(parse(args(&["--licences"])), Ok(Cli::Licences));
        assert!(parse(args(&["-x", "a.stl"])).is_err());
        assert_eq!(parse(args(&["--", "--help", "-"])), Ok(Cli::Open(vec!["--help".into(), "-".into()])));
    }

    #[test]
    fn missing_and_foreign_files_are_left_out() {
        let dir = std::env::temp_dir().join(format!("resinsupport-cli-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (stl, txt, project) = (dir.join("part.StL"), dir.join("notes.txt"), dir.join("plate.rsup"));
        std::fs::write(&stl, b"solid x\nendsolid x\n").unwrap();
        std::fs::write(&txt, b"").unwrap();
        std::fs::write(&project, b"").unwrap();
        assert_eq!(usable(vec![stl.clone(), txt, dir.join("gone.stl"), dir.clone(), project.clone()]), vec![stl, project]);
        std::fs::remove_dir_all(dir).ok();
    }
}
