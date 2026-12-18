//! L3: reading model files; reading and writing project files; writing printer files ([`printer_file`]). Every file is hostile input: errors are values, never panics.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod ctb;
pub mod goo;
pub mod printer_file;
pub mod project;
#[cfg(not(target_arch = "wasm32"))]
pub mod safe_write;
pub mod source;
pub mod stl;

pub use ctb::{CtbFile, CtbFormat, CtbOptions, read_ctb, write_ctb, write_ctb_with};
pub use printer_file::{FileSummary, FormatSpec, Preview, Previews, WriteOptions};
#[cfg(not(target_arch = "wasm32"))]
pub use project::read_project_file;
pub use project::{BracePattern, ModelSource, Project, ProjectBrace, ProjectModel, ProjectSupport, read_project, write_project};
#[cfg(not(target_arch = "wasm32"))]
pub use safe_write::write_atomic;
pub use source::{FileStamp, is_sha256_hex, sha256_hex};
#[cfg(not(target_arch = "wasm32"))]
pub use source::{file_sha256, file_stamp};
pub use stl::{StlImport, read_stl};
#[cfg(not(target_arch = "wasm32"))]
pub use stl::{read_stl_file, read_stl_file_hashed};

#[derive(Debug, thiserror::Error)]
pub enum IoError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("bad file: {0}")]
    Format(String),
    #[error("file too large: {0}")]
    TooLarge(String),
    #[error("cancelled")]
    Cancelled,
}
