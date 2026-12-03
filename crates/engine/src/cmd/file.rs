//! Project files: open and save; printer files: export.

use serde_json::{Value, json};

use resin_slice::FileFormat;

use super::str_param;
use crate::{EngineError, Result, Session};

fn is_project_path(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(resin_io::project::EXTENSION))
}

pub(crate) fn open(s: &mut Session, p: &Value) -> Result<Value> {
    let path = str_param(p, "path")?;
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (s, path);
        Err(EngineError::Failed("not supported yet: opening a path in the browser".into()))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let project = resin_io::read_project_file(std::path::Path::new(path)).map_err(|e| EngineError::Failed(format!("{path}: {e}")))?;
        let (models, supports) = (project.models.len(), project.supports.len());
        s.scene.adopt(project, s.support_settings.active)?;
        // A project starts its own history: undo never brings back the scene it replaced.
        s.clear_history();
        if !s.scene.models().is_empty() {
            s.camera.fit(&s.scene.bounds());
        }
        s.mark_saved(path.to_owned());
        Ok(json!({ "path": path, "models": models, "supports": supports }))
    }
}

/// Write the job as a CTB file, slicing first when the job no longer matches the scene: an
/// [`export_print`] that names the CTB and its key.
pub(crate) fn export_ctb(s: &mut Session, p: &Value) -> Result<Value> {
    let path = str_param(p, "path")?.to_owned();
    if !resin_io::ctb::is_ctb_path(std::path::Path::new(&path)) {
        return Err(EngineError::BadParams(format!("a CTB file name ends in .{}: {path}", resin_io::ctb::EXTENSION)));
    }
    let printer = &s.print_config().printer;
    if printer.file_format != FileFormat::CTB {
        return Err(EngineError::BadParams(format!(
            "the printer reads {} files, which ResinSupport cannot write yet: pick a printer that reads CTB",
            printer.file_format.name()
        )));
    }
    let key = match p.get("encryption_key") {
        None | Some(Value::Null) => resin_io::ctb::DEFAULT_KEY,
        Some(v) => v
            .as_u64()
            .and_then(|k| u32::try_from(k).ok())
            .ok_or_else(|| EngineError::BadParams("`encryption_key` must be an integer from 0 to 4294967295".into()))?,
    };
    let format = match p.get("format") {
        None | Some(Value::Null) => s.print_config().printer.ctb_format,
        Some(v) => v
            .as_str()
            .and_then(resin_slice::CtbFormat::from_id)
            .ok_or_else(|| EngineError::BadParams("`format` must be \"encrypted\" or \"v2\"".into()))?,
    };
    let mut out = export(s, &path, FileFormat::CTB, Some(format), key)?;
    out["format"] = json!(format.id());
    Ok(out)
}

/// Write the job as the file the printer reads, or as `format`, slicing first when the job no
/// longer matches the scene.
pub(crate) fn export_print(s: &mut Session, p: &Value) -> Result<Value> {
    let path = str_param(p, "path")?.to_owned();
    let format = match p.get("format") {
        None | Some(Value::Null) => s.print_config().printer.file_format,
        Some(v) => v
            .as_str()
            .and_then(FileFormat::from_id)
            .ok_or_else(|| EngineError::BadParams("`format` must be a file format's id (`ctb`, `goo`, `rgb.cws`, …)".into()))?,
    };
    if resin_io::printer_file::format_of_path(std::path::Path::new(&path)) != Some(format) {
        return Err(EngineError::BadParams(format!("a {0} file name ends in {0}: {path}", format.name())));
    }
    export(s, &path, format, None, resin_io::ctb::DEFAULT_KEY)
}

/// Why a `format` file cannot be exported: it has no writer yet.
fn export_refusal(format: FileFormat) -> Option<String> {
    (!resin_io::printer_file::is_written(format)).then(|| format!("ResinSupport cannot write {} files yet", format.name()))
}

/// Write the job to `path` as a `format` file: the printer's version of it when it is the
/// printer's format, its CTB unless `ctb_format` says which.
fn export(s: &mut Session, path: &str, format: FileFormat, ctb_format: Option<resin_slice::CtbFormat>, key: u32) -> Result<Value> {
    if let Some(why) = export_refusal(format) {
        return Err(EngineError::BadParams(why));
    }
    let printer = &s.print_config().printer;
    // The printer's version is for the file it reads: another format, or another CTB, takes its own
    // default.
    let own = format == printer.file_format && ctb_format.is_none_or(|f| f == printer.ctb_format);
    let version = if own { printer.file_version } else { None };
    let ctb_format = ctb_format.unwrap_or(printer.ctb_format);
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (s, path, version, ctb_format, key);
        Err(EngineError::Failed("not supported yet: exporting to a path in the browser".into()))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if !s.job_is_current() {
            super::print_config::slice(s, &Value::Null)?;
        }
        let job = s.job().map(|j| std::sync::Arc::clone(&j.sliced)).ok_or_else(|| EngineError::Internal("no job after slicing".into()))?;
        let opts = resin_io::WriteOptions { version, ctb_format, encryption_key: key, modified_minutes: resin_io::ctb::minutes_now() };
        let previews = resin_io::Previews::plain(&job, resin_io::printer_file::spec(format).previews);
        let (progress, cancel) = (resin_slice::Progress::default(), resin_slice::Cancel::default());
        let bytes = resin_io::printer_file::write(&job, &previews, format, &opts, &progress, &cancel)?;
        resin_io::write_atomic(std::path::Path::new(path), &bytes, false).map_err(|e| EngineError::Failed(format!("{path}: {e}")))?;
        Ok(json!({ "path": path, "bytes": bytes.len(), "layers": job.layers.len(), "format": format.id() }))
    }
}

pub(crate) fn save(s: &mut Session, p: &Value) -> Result<Value> {
    let path = match p.get("path") {
        None | Some(Value::Null) => {
            s.file().map(str::to_owned).ok_or_else(|| EngineError::BadParams("the scene has no file yet: give a `path`".into()))?
        }
        Some(_) => str_param(p, "path")?.to_owned(),
    };
    // Saving over a model file someone imports from would lose it.
    if !is_project_path(std::path::Path::new(&path)) {
        return Err(EngineError::BadParams(format!("a project file name ends in .{}: {path}", resin_io::project::EXTENSION)));
    }
    let bytes = resin_io::write_project(&s.scene.project())?;
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (s, bytes);
        Err(EngineError::Failed("not supported yet: saving to a path in the browser".into()))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        resin_io::write_atomic(std::path::Path::new(&path), &bytes, true).map_err(|e| EngineError::Failed(format!("{path}: {e}")))?;
        s.mark_saved(path.clone());
        Ok(json!({ "path": path, "bytes": bytes.len() }))
    }
}
