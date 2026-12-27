// Ported from SolidCraft (MIT OR Apache-2.0), crates/engine/src/cmd/edit.rs (`undo`, `redo`,
// `go_to`) at 4bdffef0; see ATTRIBUTION.md. Our steps hold the scene, not a document.
//! Undo and redo: swap the scene with the step on top of one stack, and push where it was onto
//! the other under the same label.

use std::sync::Arc;

use resin_geom::{Mesh, MeshIndex};
use serde_json::{Value, json};

use crate::session::{Clipboard, Snapshot};
use crate::{EngineError, Result, Session};

use super::model::{plate, targets};

pub(crate) fn undo(s: &mut Session, _: &Value) -> Result<Value> {
    s.end_step();
    let step = s.history.undo.pop().ok_or_else(|| EngineError::Failed("nothing to undo".into()))?;
    let was = go_to(s, step);
    let reply = json!({ "undone": was.label, "command": was.command });
    s.history.redo.push(was);
    Ok(reply)
}

pub(crate) fn redo(s: &mut Session, _: &Value) -> Result<Value> {
    s.end_step();
    let step = s.history.redo.pop().ok_or_else(|| EngineError::Failed("nothing to redo".into()))?;
    let was = go_to(s, step);
    let reply = json!({ "redone": was.label, "command": was.command });
    s.history.undo.push(was);
    Ok(reply)
}

/// Put the session at `step`; returns where it was, as the same step.
fn go_to(s: &mut Session, step: Snapshot) -> Snapshot {
    let Snapshot { label, command, serial, scene } = step;
    let was = s.scene.restore(Arc::unwrap_or_clone(scene));
    Snapshot { label, command, serial, scene: Arc::new(was) }
}

/// `ids?` (default the selected models): keep them and their supports for `edit.paste`, in place
/// of what was copied before.
pub(crate) fn copy(s: &mut Session, p: &Value) -> Result<Value> {
    let ids = targets(s, p)?;
    let clip = copied(s, &ids);
    let count = clip.project.models.len();
    s.clipboard = Some(clip);
    Ok(json!({ "copied": count }))
}

/// Add what was copied, arranged on the plate around the other models at the height it was
/// copied at, and select it.
pub(crate) fn paste(s: &mut Session, _: &Value) -> Result<Value> {
    let clip = s.clipboard.clone().ok_or_else(|| EngineError::Failed("nothing to paste".into()))?;
    add_copies(s, clip, 1, false)
}

/// Add `clip`'s models and supports `times` times, shown, arranged on the plate at the height they
/// were copied at, and select them: what `edit.paste`, `model.duplicate` and
/// `model.duplicate.many` do. The other models stay put, or with `rearrange` are arranged with the
/// copies, each at its own height.
pub(super) fn add_copies(s: &mut Session, clip: Clipboard, times: usize, rearrange: bool) -> Result<Value> {
    // Every copy of a mesh shares one picking index, the scene's when a model there has it.
    let mut indexes: Vec<(Arc<Mesh>, Arc<MeshIndex>)> = Vec::new();
    for pm in &clip.project.models {
        if !indexes.iter().any(|(mesh, _)| Arc::ptr_eq(mesh, &pm.mesh)) {
            let known = s.scene.models().iter().find(|m| Arc::ptr_eq(&m.mesh, &pm.mesh)).map(|m| Arc::clone(&m.index));
            indexes.push((Arc::clone(&pm.mesh), known.unwrap_or_else(|| Arc::new(MeshIndex::new(&pm.mesh)))));
        }
    }
    let index = |mesh: &Arc<Mesh>| {
        indexes.iter().find(|(m, _)| Arc::ptr_eq(m, mesh)).map_or_else(|| Arc::new(MeshIndex::new(mesh)), |(_, index)| Arc::clone(index))
    };
    let mut ids = Vec::with_capacity(times * clip.lifted.len());
    for _ in 0..times {
        ids.extend(s.scene.append_indexed(clip.project.clone(), s.support_settings.active, &index)?);
    }
    let lifted: Vec<_> =
        ids.iter().zip(clip.lifted.iter().cycle()).filter_map(|(&id, &l)| s.scene.model(id).map(|m| (id, m.placement, Some(l)))).collect();
    s.scene.place(&lifted)?;
    s.scene.set_hidden(&ids, false)?;
    let moving = if rearrange { s.scene.models().iter().map(|m| m.id).collect() } else { ids.clone() };
    // A model is put beside, not down: its supports were made for the height it is at.
    let beside = s.scene.arrange(&moving, plate(s), false)?;
    s.scene.selected_models = ids.iter().copied().collect();
    Ok(json!({ "ids": ids, "beside": beside }))
}

/// Keep models `ids` and their supports as copied: what `edit.copy` and the duplicate commands take.
pub(super) fn copied(s: &Session, ids: &[u64]) -> Clipboard {
    let project = s.scene.project_of(|id| ids.contains(&id));
    let lifted = s.scene.models().iter().filter(|m| ids.contains(&m.id)).map(|m| m.lifted).collect();
    Clipboard { project, lifted }
}
