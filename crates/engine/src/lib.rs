//! L4: the session and its command registry. Everything the user can do is a command run through
//! [`Session::execute`] with JSON parameters, so the UI, tests and future scripting reach the
//! same code. Programmatic calls never open dialogs.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod brace;
mod cmd;
mod label;
mod label_presets;
pub mod offload;
mod presets;
mod print_config;
mod print_presets;
mod printer_catalog;
mod raft;
mod route;
mod session;
mod settings_merge;
mod slice_job;
mod support_line;
mod support_settings;
mod support_solids;

pub use brace::{
    ANGLE_RANGE, Brace, BracePairing, BraceParams, BracePattern, DEFAULT_MAX_DISTANCE, DIAMETER_RATIO_RANGE, GAP_RANGE, MAX_BAYS, MAX_BRACES,
    MAX_DISTANCE_RANGE, brace_pairs, brace_solids, brace_struts, clear_struts,
};
pub use cmd::{CommandSpec, MAX_COPIES, commands};
pub use label::{label_sites, label_triangles};
pub use label_presets::{LabelPreset, LabelPresetKind, LabelPresets, LabelSettings};
pub use presets::{Follow, MAX_PRESETS, Preset, PresetKind, PresetLibraries, Presets};
pub use print_config::PrintConfig;
pub use print_presets::{
    PrintFollows, PrinterPresetKind, PrinterPresets, PrinterSettings, ResinPresetKind, ResinPresets, SlicingPresetKind, SlicingPresets,
    SlicingSettings,
};
pub use raft::{raft_feet, raft_triangles};
pub use resin_geom as geom;
pub use resin_io as io;
pub use resin_render as render;
pub use resin_slice as slice;
pub use route::{Route, route, support_head};
pub use session::{
    DEFAULT_LIFT_HEIGHT, LIFT_RANGE, MAX_EXTENT, MAX_NAME_CHARS, Model, REATTACH_ANGLE, SCALE_RANGE, Scene, Session, Support, SupportPart,
};
pub use slice_job::{Job, SliceSource};
pub use support_line::{DEFAULT_LINE_SPACING, DEFAULT_TIPS_PER_PILLAR, LinePoint, MAX_LINE_TIPS, line_points};
pub use support_settings::{
    ContactShape, GROUPS, Pillar, PillarBase, PillarShape, PresetId, PresetSizes, Raft, RaftEdge, SEGMENTS, SupportPreset, SupportSettings, Tip,
    range,
};
pub use support_solids::{Owner, Primitive, SupportTessellator, strut_primitives, support_primitives};

pub type Result<T, E = EngineError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("unknown command: {0}")]
    UnknownCommand(String),
    #[error("bad parameters: {0}")]
    BadParams(String),
    #[error("{0}")]
    Failed(String),
    #[error(transparent)]
    Io(#[from] resin_io::IoError),
    #[error("internal error: {0}")]
    Internal(String),
}

#[cfg(test)]
mod tests;
