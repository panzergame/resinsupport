use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use resin_geom::{Aabb3, Affine3, Item, Label, Mesh, MeshIndex, Placement, RayHit, Rect, Vec3};
use resin_io::{ModelSource, Project, ProjectBrace, ProjectModel, ProjectSupport};
use resin_render::Camera;
use resin_slice::SlicingOverride;
use serde_json::Value;

use crate::{Brace, BraceParams, CommandSpec, EngineError, PresetId, PresetLibraries, PrintConfig, Result, SupportSettings, cmd};

/// How far from the origin a model may be moved or grown, in millimetres: well past any build
/// plate, and still exact enough in the f32 the mesh is stored in.
pub const MAX_EXTENT: f64 = 1.0e6;

/// Scale factors outside this range are typos, not intents.
pub const SCALE_RANGE: std::ops::RangeInclusive<f64> = 0.001..=1000.0;

/// The longest model name `model.rename` takes, in characters.
pub const MAX_NAME_CHARS: usize = 255;

/// How far, in degrees, a face may turn from the one a support's tip was on and still take the tip
/// back when the model's mesh is read again ([`Scene::replace_mesh`]): past it, the nearest point
/// is on another side of the model (the far face of a thin wall).
pub const REATTACH_ANGLE: f64 = 45.0;

/// How high above the plate a lifted model's lowest point sits, in millimetres, until changed:
/// room for supports under it.
pub const DEFAULT_LIFT_HEIGHT: f64 = 5.0;

/// The lift heights `scene.lift_height` takes.
pub const LIFT_RANGE: std::ops::RangeInclusive<f64> = 0.0..=500.0;

/// One imported model. Its mesh and index stay as imported, so the front end can key GPU buffers
/// on `id`; where it sits is `placement`, always measured from the imported mesh.
#[derive(Clone, Debug)]
pub struct Model {
    pub id: u64,
    pub name: String,
    /// The mesh as imported, in its own coordinates.
    pub mesh: Arc<Mesh>,
    /// The mesh's triangles in a hierarchy, for picking.
    pub index: Arc<MeshIndex>,
    /// The imported mesh's bounds centre: the point `placement.position` puts somewhere.
    pub pivot: Vec3,
    pub placement: Placement,
    /// `placement` as a map from the mesh's coordinates to the scene's.
    pub transform: Affine3,
    /// In the scene.
    pub bounds: Aabb3,
    /// Its lowest point is kept at [`Scene::lift_height`]: placing it any way but moving it up or
    /// down puts it back there.
    pub lifted: bool,
    /// The slicing settings it and its supports take in place of the plate's.
    pub slicing: SlicingOverride,
    /// Its label on the raft, past its supports' farthest foot on one side.
    pub label: Option<Label>,
    /// Out of sight with its supports: not drawn, picked, selected, sliced or exported.
    pub hidden: bool,
    /// The file it was read from, and the hash of its bytes then; `None` for a model from no file
    /// or from a project saved before models kept theirs.
    pub source: Option<ModelSource>,
    /// Of `mesh`, kept so that no frame walks its triangles for them.
    measures: MeshMeasures,
}

/// What is measured once over a mesh's triangles, in its own coordinates.
#[derive(Clone, Copy, Debug)]
struct MeshMeasures {
    bounds: Aabb3,
    signed_volume: f64,
}

impl MeshMeasures {
    fn of(mesh: &Mesh) -> MeshMeasures {
        MeshMeasures { bounds: mesh.bounds(), signed_volume: mesh.signed_volume() }
    }
}

impl Model {
    /// The world placement for `p`, its Z moved so the lowest point is at `lift` if given:
    /// placement, transform and bounds. Fails when the model would collapse or leave
    /// [`MAX_EXTENT`].
    fn placed(&self, mut p: Placement, lift: Option<f64>) -> Result<(Placement, Affine3, Aabb3)> {
        let bad = |why: &str| Err(EngineError::BadParams(format!("model {}: {why}", self.id)));
        if !p.is_finite() {
            return bad("the placement must be finite numbers");
        }
        if ![p.scale.x, p.scale.y, p.scale.z].iter().all(|k| SCALE_RANGE.contains(k)) {
            return bad(&format!("scale factors must be from {} to {}", SCALE_RANGE.start(), SCALE_RANGE.end()));
        }
        let mut xf = p.affine(self.pivot);
        let mut bounds: Aabb3 = self.mesh.triangles.iter().flatten().map(|&v| xf.point(Vec3::from(v))).collect();
        if let Some(h) = lift.filter(|_| !bounds.is_empty()) {
            // A translation only: the bounds move with it, no vertex is walked again.
            let up = Vec3::new(0.0, 0.0, h - bounds.min.z);
            p.position += up;
            xf = xf.then(&Affine3::translation(up));
            bounds = Aabb3 { min: bounds.min + up, max: bounds.max + up };
        }
        let far = bounds.min.min(-bounds.max);
        if bounds.is_empty() || !(far.x >= -MAX_EXTENT && far.y >= -MAX_EXTENT && far.z >= -MAX_EXTENT) {
            return bad(&format!("it would leave the {MAX_EXTENT} mm workspace"));
        }
        Ok((p, xf, bounds))
    }
    /// The outward unit normal of triangle `i`, in the scene.
    pub fn face_normal(&self, i: usize) -> Option<Vec3> {
        let n = self.mesh.triangles.get(i).and_then(Mesh::face_normal)?;
        self.transform.normal(n)
    }
    /// The enclosed volume in the scene, mm³ (meaningless for an open mesh).
    pub fn volume(&self) -> f64 {
        (self.measures.signed_volume * self.transform.determinant()).abs()
    }
    /// The mesh's bounds in its own coordinates.
    pub fn mesh_bounds(&self) -> Aabb3 {
        self.measures.bounds
    }
    /// The model's size along its own axes, scaled: what Scale's target sizes measure.
    pub fn scaled_size(&self) -> Vec3 {
        let s = self.mesh_bounds().size();
        let k = self.placement.scale;
        Vec3::new(s.x * k.x, s.y * k.y, s.z * k.z)
    }
}

/// A support: where its tip touches a model's surface, and the path the user gave it, if any.
#[derive(Clone, Debug, PartialEq)]
pub struct Support {
    pub id: u64,
    pub model: u64,
    /// In the scene.
    pub tip: Vec3,
    /// The surface's outward unit normal at the tip, in the scene.
    pub normal: Vec3,
    /// The pillar's corners the user placed (the head, then each knee), in the scene; the foot
    /// drops straight down from the last. `None` while the route is worked out from the tip.
    /// Moving the model carries them with it, under the plate too (flagged); turning or scaling it
    /// leaves them where they were put, and the tip stretches to them.
    pub corners: Option<Vec<Vec3>>,
    /// For a branch, the support whose head its tip runs straight to, sharing that support's pillar:
    /// never itself a branch, and always one before it in [`Scene::supports`].
    pub parent: Option<u64>,
    /// The preset that sizes it ([`SupportSettings::preset`]): a branch's is always its parent's,
    /// as they share one pillar.
    pub preset: PresetId,
    /// Reading its model again ([`Scene::replace_mesh`]) found no surface near its tip: the tip
    /// stays where it was, off the model, and no route is built from it until it is moved onto a
    /// surface.
    pub detached: bool,
    /// The same in the model's own coordinates: what the tip keeps as the model is placed.
    local_tip: Vec3,
    local_normal: Vec3,
}

/// A part of a support, numbered along its route's pillar ([`crate::Route::pillar`]): joint `i` is
/// corner `i` (the head is 0, a knee 1), segment `i` runs from corner `i` to corner `i + 1`.
/// Routes are derived, so a number can outlive the route it named: anything reading one skips a
/// number the route no longer has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SupportPart {
    Joint(u32),
    Segment(u32),
}

impl SupportPart {
    /// The corners of `pillar` it spans, if the route still has it: one for a joint (never the
    /// foot), two for a segment.
    pub fn corners(self, pillar: &[Vec3]) -> Option<(Vec3, Option<Vec3>)> {
        match self {
            SupportPart::Joint(i) => {
                let i = i as usize;
                (i + 1 < pillar.len()).then(|| pillar.get(i).map(|&p| (p, None))).flatten()
            }
            SupportPart::Segment(i) => {
                let i = i as usize;
                Some((*pillar.get(i)?, Some(*pillar.get(i + 1)?)))
            }
        }
    }
}

/// Everything an undo step puts back: what is in the scene and what is selected. The camera is
/// not part of it. New user state belongs here, so that undo covers it without further work.
#[derive(Clone, Debug)]
pub struct Scene {
    // Private so that every change goes through a method that bumps `revision`: that bump is what
    // makes a command an undo step and invalidates pick caches.
    models: Vec<Model>,
    supports: Vec<Support>,
    /// Struts between two supports' pillars, neither a branch.
    braces: Vec<Brace>,
    /// Selected supports, by id; only ids in `supports`.
    pub selected: BTreeSet<u64>,
    /// Selected parts of supports: (support id, part); only ids in `supports`.
    pub selected_parts: BTreeSet<(u64, SupportPart)>,
    /// Selected models, by id; only ids in `models`.
    pub selected_models: BTreeSet<u64>,
    /// Selected braces, by id; only ids in `braces`.
    pub selected_braces: BTreeSet<u64>,
    /// Where lifted models' lowest points sit. Here rather than beside the support settings:
    /// changing it moves models, so undoing that must put it back with them.
    lift_height: f64,
    next_id: u64,
    next_support_id: u64,
    next_brace_id: u64,
    revision: u64,
    /// Like `revision`, but left alone by showing or hiding a model: what is built from the
    /// scene (routes, rafts) is the same either way, only what is drawn and sliced changes.
    shape_revision: u64,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene {
            models: Vec::new(),
            supports: Vec::new(),
            braces: Vec::new(),
            selected: BTreeSet::new(),
            selected_parts: BTreeSet::new(),
            selected_models: BTreeSet::new(),
            selected_braces: BTreeSet::new(),
            lift_height: DEFAULT_LIFT_HEIGHT,
            next_id: 0,
            next_support_id: 0,
            next_brace_id: 0,
            revision: 0,
            shape_revision: 0,
        }
    }
}

impl Scene {
    pub fn models(&self) -> &[Model] {
        &self.models
    }
    pub fn supports(&self) -> &[Support] {
        &self.supports
    }
    pub fn braces(&self) -> &[Brace] {
        &self.braces
    }
    pub fn bounds(&self) -> Aabb3 {
        self.models.iter().fold(Aabb3::EMPTY, |b, m| b.union(&m.bounds))
    }
    pub fn model(&self, id: u64) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }
    fn model_mut(&mut self, id: u64) -> Option<&mut Model> {
        self.models.iter_mut().find(|m| m.id == id)
    }
    pub fn support(&self, id: u64) -> Option<&Support> {
        self.supports.iter().find(|s| s.id == id)
    }
    pub fn brace(&self, id: u64) -> Option<&Brace> {
        self.braces.iter().find(|b| b.id == id)
    }
    /// The supports a command acts on when given none: the selected ones and those with selected
    /// parts.
    pub fn selected_supports(&self) -> BTreeSet<u64> {
        self.selected.iter().copied().chain(self.selected_parts.iter().map(|(id, _)| *id)).collect()
    }
    /// [`Scene::selected_supports`], each as the support whose pillar it shares.
    pub fn selected_roots(&self) -> BTreeSet<u64> {
        self.selected_supports().into_iter().filter_map(|id| self.root_of(id)).collect()
    }
    /// How high above the plate lifted models sit.
    pub fn lift_height(&self) -> f64 {
        self.lift_height
    }
    /// Changes whenever a model or support is added, removed or placed: a cache of anything
    /// picked from the scene is stale once it does.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Changes with [`Self::revision`], except when a model is only shown or hidden: a cache of
    /// solids built for every model, shown or not, is stale once it does.
    pub fn shape_revision(&self) -> u64 {
        self.shape_revision
    }
    fn bump(&mut self) {
        self.revision += 1;
        self.shape_revision += 1;
    }
    /// The box around these models.
    pub fn bounds_of(&self, ids: &[u64]) -> Aabb3 {
        self.models.iter().filter(|m| ids.contains(&m.id)).fold(Aabb3::EMPTY, |b, m| b.union(&m.bounds))
    }
    #[cfg(test)]
    pub(crate) fn add(&mut self, name: String, mesh: Mesh) -> u64 {
        self.add_from(name, mesh, None)
    }
    /// [`Scene::add`] for a model read from the file `source` names.
    pub(crate) fn add_from(&mut self, name: String, mesh: Mesh, source: Option<ModelSource>) -> u64 {
        let mesh = Arc::new(mesh);
        let index = Arc::new(MeshIndex::new(&mesh));
        self.add_indexed(name, mesh, index, source)
    }
    fn add_indexed(&mut self, name: String, mesh: Arc<Mesh>, index: Arc<MeshIndex>, source: Option<ModelSource>) -> u64 {
        self.next_id += 1;
        self.bump();
        // Copies share their mesh: it is measured once.
        let known = self.models.iter().find(|m| Arc::ptr_eq(&m.mesh, &mesh)).map(|m| m.measures);
        let measures = known.unwrap_or_else(|| MeshMeasures::of(&mesh));
        let bounds = measures.bounds;
        let pivot = bounds.center();
        self.models.push(Model {
            id: self.next_id,
            name,
            mesh,
            index,
            pivot,
            placement: Placement::at(pivot),
            transform: Affine3::IDENTITY,
            bounds,
            lifted: false,
            slicing: SlicingOverride::default(),
            label: None,
            hidden: false,
            source,
            measures,
        });
        self.next_id
    }
    /// Give each listed model its slicing settings. All or nothing: an unknown model or a
    /// setting out of its range changes nothing.
    pub(crate) fn set_slicing(&mut self, edits: &[(u64, SlicingOverride)]) -> Result<()> {
        for (id, o) in edits {
            if self.model(*id).is_none() {
                return Err(EngineError::BadParams(format!("no model {id}")));
            }
            o.validate().map_err(|e| EngineError::BadParams(format!("model {id}: {e}")))?;
        }
        // Setting what is already there must not bump: it would make an empty undo step.
        if edits.iter().all(|(id, o)| self.model(*id).is_some_and(|m| m.slicing == *o)) {
            return Ok(());
        }
        self.bump();
        for (id, o) in edits {
            if let Some(m) = self.model_mut(*id) {
                m.slicing = *o;
            }
        }
        Ok(())
    }
    /// Give model `id` its label, or take it away (`None`). Refused for an unknown model or a
    /// label that does not validate.
    pub(crate) fn set_label(&mut self, id: u64, label: Option<Label>) -> Result<()> {
        let m = self.model(id).ok_or_else(|| EngineError::BadParams(format!("no model {id}")))?;
        if let Some(l) = &label {
            l.validate().map_err(|e| EngineError::BadParams(format!("model {id}: {e}")))?;
        }
        // Setting what is already there must not bump: it would make an empty undo step.
        if m.label == label {
            return Ok(());
        }
        self.bump();
        if let Some(m) = self.model_mut(id) {
            m.label = label;
        }
        Ok(())
    }
    /// Rename model `id`, the name trimmed. Refused for an unknown model or a name that is empty,
    /// longer than [`MAX_NAME_CHARS`] or holds a control character.
    pub(crate) fn rename_model(&mut self, id: u64, name: &str) -> Result<()> {
        let m = self.model(id).ok_or_else(|| EngineError::BadParams(format!("no model {id}")))?;
        let name = name.trim();
        if name.is_empty() {
            return Err(EngineError::BadParams("a model's name cannot be empty".into()));
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(EngineError::BadParams(format!("a model's name is at most {MAX_NAME_CHARS} characters")));
        }
        if name.chars().any(char::is_control) {
            return Err(EngineError::BadParams("a model's name cannot hold a control character".into()));
        }
        // Renaming to the same name must not bump: it would make an empty undo step.
        if m.name == name {
            return Ok(());
        }
        self.bump();
        if let Some(m) = self.model_mut(id) {
            m.name = name.to_string();
        }
        Ok(())
    }
    /// Hide or show these models. A hidden model and its supports leave the selection: nothing
    /// unseen is moved or deleted with what is. All or nothing: an unknown model changes nothing.
    pub(crate) fn set_hidden(&mut self, ids: &[u64], hidden: bool) -> Result<()> {
        if let Some(id) = ids.iter().find(|id| self.model(**id).is_none()) {
            return Err(EngineError::BadParams(format!("no model {id}")));
        }
        // Setting what is already there must not bump: it would make an empty undo step.
        if ids.iter().all(|id| self.model(*id).is_some_and(|m| m.hidden == hidden)) {
            return Ok(());
        }
        self.revision += 1;
        for m in self.models.iter_mut().filter(|m| ids.contains(&m.id)) {
            m.hidden = hidden;
        }
        self.prune_selection();
        Ok(())
    }
    /// The hidden models' ids: what the view leaves out of the models, their supports and their
    /// rafts alike.
    pub fn hidden_models(&self) -> BTreeSet<u64> {
        self.models.iter().filter(|m| m.hidden).map(|m| m.id).collect()
    }
    /// Whether model `id` is in the scene and not hidden.
    pub fn shows(&self, id: u64) -> bool {
        self.model(id).is_some_and(|m| !m.hidden)
    }
    /// Whether support `id` is in the scene on a model that is not hidden.
    pub fn shows_support(&self, id: u64) -> bool {
        self.support(id).is_some_and(|s| self.shows(s.model))
    }
    /// The scene without its hidden models and their supports, as [`Scene::remove_models`]
    /// leaves it: what is sliced.
    pub(crate) fn shown(&self, settings: &SupportSettings) -> Scene {
        let mut out = self.clone();
        let hidden = self.hidden_models();
        if !hidden.is_empty() {
            out.remove_models(|id| hidden.contains(&id), settings);
        }
        out
    }
    /// Give each listed model its placement and, when given, whether it is lifted (`None` keeps
    /// what it is), carrying its supports along. A lifted model's Z is then moved to the lift
    /// height. All or nothing: a placement that fails (unknown model, out of range) changes
    /// nothing.
    pub(crate) fn place(&mut self, placements: &[(u64, Placement, Option<bool>)]) -> Result<()> {
        let mut placed = Vec::with_capacity(placements.len());
        for (id, p, lifted) in placements {
            let m = self.model(*id).ok_or_else(|| EngineError::BadParams(format!("no model {id}")))?;
            let lifted = lifted.unwrap_or(m.lifted);
            let (p, xf, bounds) = m.placed(*p, lifted.then_some(self.lift_height))?;
            placed.push((*id, p, lifted, xf, bounds));
        }
        // Placing where it already is must not bump: it would make an empty undo step.
        if !placed.iter().any(|(id, p, lifted, ..)| self.model(*id).is_some_and(|m| m.placement != *p || m.lifted != *lifted)) {
            return Ok(());
        }
        self.bump();
        for (id, p, lifted, xf, bounds) in placed {
            let mut shift = None;
            if let Some(m) = self.model_mut(id) {
                // Only a move carries placed corners: turned or scaled, the model leaves them where
                // the user put them, and the tip stretches to them.
                if p.rotation == m.placement.rotation && p.scale == m.placement.scale {
                    shift = Some(p.position - m.placement.position);
                }
                m.placement = p;
                m.transform = xf;
                m.bounds = bounds;
                m.lifted = lifted;
            }
            for s in self.supports.iter_mut().filter(|s| s.model == id) {
                s.tip = xf.point(s.local_tip);
                s.normal = xf.normal(s.local_normal).unwrap_or(s.normal);
                if let (Some(d), Some(corners)) = (shift, s.corners.as_mut()) {
                    // Even under the plate: the route is flagged, and the user moves the corners back.
                    for c in corners {
                        *c += d;
                    }
                }
            }
        }
        Ok(())
    }
    /// Arrange models `ids` on a `plate` (width, depth) centred on the origin, around the other
    /// models, which stay put ([`resin_geom::arrange`]): moved across, turned a quarter about Z
    /// to lay their long side along the plate's or when only that fits, and, if `put_down`, put
    /// down on the plate (a lifted one at the lift height); otherwise their Z stays. A model with
    /// supports is not turned: placed corners would stay behind. Returns the ids that found no
    /// room on the plate and went beside it. All or nothing, as [`Scene::place`].
    pub(crate) fn arrange(&mut self, ids: &[u64], plate: (f64, f64), put_down: bool) -> Result<Vec<u64>> {
        let footprint = |b: &Aabb3| Rect { min: [b.min.x, b.min.y], max: [b.max.x, b.max.y] };
        let fixed: Vec<Rect> = self.models.iter().filter(|m| !ids.contains(&m.id)).map(|m| footprint(&m.bounds)).collect();
        let moving: Vec<&Model> = self.models.iter().filter(|m| ids.contains(&m.id)).collect();
        let items: Vec<Item> =
            moving.iter().map(|m| Item { size: footprint(&m.bounds).size(), turnable: !self.supports.iter().any(|s| s.model == m.id) }).collect();
        let spots = resin_geom::arrange(Rect::centred(plate.0, plate.1), &fixed, &items);
        let mut beside = Vec::new();
        let mut placements = Vec::with_capacity(moving.len());
        for (m, spot) in moving.iter().zip(spots) {
            let (mut p, mut b) = (m.placement, footprint(&m.bounds));
            if spot.turned {
                // The last of the rotations is about the world Z through `position`, so a quarter
                // turn added to it turns the bounds about that point, exactly.
                let turned = |d: f64| {
                    let z = (p.rotation.z + d).rem_euclid(360.0);
                    if z > 180.0 { z - 360.0 } else { z }
                };
                let left = turned(90.0).abs() <= turned(-90.0).abs();
                p.rotation.z = if left { turned(90.0) } else { turned(-90.0) };
                // Both ways give the same size, but the bounds land elsewhere unless centred on
                // `position`.
                let (px, py) = (p.position.x, p.position.y);
                b = if left {
                    Rect { min: [px - (b.max[1] - py), py + (b.min[0] - px)], max: [px - (b.min[1] - py), py + (b.max[0] - px)] }
                } else {
                    Rect { min: [px + (b.min[1] - py), py - (b.max[0] - px)], max: [px + (b.max[1] - py), py - (b.min[0] - px)] }
                };
            }
            let (c, at) = (b.centre(), spot.centre);
            // Rounding noise is no move: arranging an arranged scene must not make an undo step.
            let snap = |d: f64| if d.abs() < 1e-9 { 0.0 } else { d };
            p.position += Vec3::new(snap(at[0] - c[0]), snap(at[1] - c[1]), if m.lifted || !put_down { 0.0 } else { snap(-m.bounds.min.z) });
            placements.push((m.id, p, None));
            if !spot.on_plate {
                beside.push(m.id);
            }
        }
        self.place(&placements)?;
        Ok(beside)
    }
    /// Set the lift height and put every lifted model at it. All or nothing, as [`Scene::place`].
    pub(crate) fn set_lift_height(&mut self, h: f64) -> Result<()> {
        if !LIFT_RANGE.contains(&h) {
            return Err(EngineError::BadParams(format!("the lift height must be from {} to {} mm", LIFT_RANGE.start(), LIFT_RANGE.end())));
        }
        if h == self.lift_height {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.lift_height, h);
        let lifted: Vec<(u64, Placement, Option<bool>)> = self.models.iter().filter(|m| m.lifted).map(|m| (m.id, m.placement, None)).collect();
        if let Err(e) = self.place(&lifted) {
            self.lift_height = old;
            return Err(e);
        }
        // The height alone is a change too: it decides where the next lifted model goes.
        self.bump();
        Ok(())
    }
    /// Give model `id` the mesh read again from its file, and `source` with it, under a new id: a
    /// model id never names two meshes (the front end keys GPU buffers on it). The new id is
    /// returned, with the supports that found no surface. The mesh's own coordinates stay where
    /// they were in the scene, so an unchanged part of the model does not move; a lifted model goes
    /// back to the lift height, carrying its placed corners as a move does.
    ///
    /// Each of its supports' tips goes to the nearest point of the new mesh, in its own
    /// coordinates, on a face turned no more than [`REATTACH_ANGLE`] from the tip's normal, and no
    /// farther than `reach(support)` millimetres in the scene. A tip that finds none stays where it
    /// was, [`Support::detached`]. Refused, changing nothing, for an unknown model, an empty mesh
    /// or a placement the scene would refuse.
    pub(crate) fn replace_mesh(
        &mut self,
        id: u64,
        mesh: Mesh,
        source: Option<ModelSource>,
        reach: impl Fn(&Support) -> f64,
    ) -> Result<(u64, Vec<u64>)> {
        let old = self.model(id).ok_or_else(|| EngineError::BadParams(format!("no model {id}")))?;
        let measures = MeshMeasures::of(&mesh);
        let bounds = measures.bounds;
        if bounds.is_empty() {
            return Err(EngineError::Failed(format!("model {id}: the new mesh has no triangles")));
        }
        let mesh = Arc::new(mesh);
        let pivot = bounds.center();
        let mut next = Model {
            id: self.next_id + 1,
            name: old.name.clone(),
            index: Arc::new(MeshIndex::new(&mesh)),
            mesh,
            pivot,
            placement: old.placement,
            transform: old.transform,
            bounds: old.bounds,
            lifted: old.lifted,
            slicing: old.slicing,
            label: old.label.clone(),
            hidden: old.hidden,
            source,
            measures,
        };
        // Where the old placement put the new pivot: the mesh's coordinates then map as before.
        let mut placement = old.placement;
        placement.position = old.transform.point(pivot);
        let (placement, xf, bounds) = next.placed(placement, old.lifted.then_some(self.lift_height))?;
        (next.placement, next.transform, next.bounds) = (placement, xf, bounds);
        // Only a translation tells the old frame from the new: what lifting added, and rounding.
        let snap = |d: f64| if d.abs() < 1e-9 { 0.0 } else { d };
        let moved = xf.point(old.pivot) - old.transform.point(old.pivot);
        let shift = Vec3::new(snap(moved.x), snap(moved.y), snap(moved.z));
        // A scene distance is at most this many times the same distance in the mesh's coordinates.
        let k = placement.scale;
        let shrink = k.x.abs().min(k.y.abs()).min(k.z.abs());
        let cos = REATTACH_ANGLE.to_radians().cos();
        let mut detached = Vec::new();
        for s in self.supports.iter_mut().filter(|s| s.model == id) {
            let r = reach(s);
            let was = xf.normal(s.local_normal);
            let faces = |t: usize| {
                let n = next.mesh.triangles.get(t).and_then(Mesh::face_normal).and_then(|n| xf.normal(n));
                matches!((n, was), (Some(n), Some(w)) if n.dot(w) >= cos)
            };
            let found = (r.is_finite() && r >= 0.0 && shrink > 0.0)
                .then(|| next.index.closest_point(&next.mesh, s.local_tip, r / shrink, faces))
                .flatten()
                .filter(|(q, _)| xf.point(*q).dist(xf.point(s.local_tip)) <= r);
            match found.and_then(|(q, t)| Some((q, next.mesh.triangles.get(t).and_then(Mesh::face_normal)?))) {
                Some((q, n)) => {
                    (s.local_tip, s.local_normal, s.detached) = (q, n, false);
                }
                None => {
                    s.detached = true;
                    detached.push(s.id);
                }
            }
            s.model = next.id;
            s.tip = xf.point(s.local_tip);
            s.normal = xf.normal(s.local_normal).unwrap_or(s.normal);
            if let Some(corners) = s.corners.as_mut().filter(|_| shift != Vec3::ZERO) {
                for c in corners {
                    *c += shift;
                }
            }
        }
        self.next_id += 1;
        let new_id = next.id;
        if let Some(m) = self.model_mut(id) {
            *m = next;
        }
        if self.selected_models.remove(&id) {
            self.selected_models.insert(new_id);
        }
        self.prune_selection();
        self.bump();
        Ok((new_id, detached))
    }
    /// A tip at scene point `tip` with scene normal `normal` on `model`, which must exist,
    /// following `preset`; when `parent` is given, which must exist too, a branch sharing its pillar
    /// (a branch of a branch shares the same one) and following its preset instead.
    pub(crate) fn add_support(&mut self, model: u64, tip: Vec3, normal: Vec3, parent: Option<u64>, preset: PresetId) -> Result<u64> {
        let (parent, preset) = match parent {
            Some(p) => {
                let root = self.root_of(p).ok_or_else(|| EngineError::BadParams(format!("no support {p}")))?;
                (Some(root), self.support(root).map_or(preset, |s| s.preset))
            }
            None => (None, preset),
        };
        let m = self.model(model).ok_or_else(|| EngineError::BadParams(format!("no model {model}")))?;
        let inv = m.transform.inverse().ok_or_else(|| EngineError::Failed(format!("model {model} is degenerate")))?;
        let local_tip = inv.point(tip);
        let local_normal = inv.normal(normal).unwrap_or(normal);
        self.next_support_id += 1;
        self.bump();
        self.supports.push(Support {
            id: self.next_support_id,
            model,
            tip,
            normal,
            corners: None,
            parent,
            preset,
            detached: false,
            local_tip,
            local_normal,
        });
        Ok(self.next_support_id)
    }
    /// Make supports `ids`, with every support sharing a pillar with one of them, follow `preset`.
    /// The supports that changed, in scene order; none changing makes no step. All or nothing: an
    /// unknown support changes nothing.
    pub(crate) fn assign_preset(&mut self, ids: &[u64], preset: PresetId) -> Result<Vec<u64>> {
        let mut roots = BTreeSet::new();
        for id in ids {
            roots.insert(self.root_of(*id).ok_or_else(|| EngineError::BadParams(format!("no support {id}")))?);
        }
        let root_of = |s: &Support| s.parent.unwrap_or(s.id);
        let changed: Vec<u64> = self.supports.iter().filter(|s| roots.contains(&root_of(s)) && s.preset != preset).map(|s| s.id).collect();
        if changed.is_empty() {
            return Ok(changed);
        }
        for s in self.supports.iter_mut().filter(|s| changed.contains(&s.id)) {
            s.preset = preset;
        }
        self.bump();
        Ok(changed)
    }
    /// Put support `id`'s tip at scene point `tip` with scene normal `normal` on `model`, which
    /// may be another model than its own, back on a surface if it was detached. Its placed corners
    /// and its branches stay.
    pub(crate) fn set_tip(&mut self, id: u64, model: u64, tip: Vec3, normal: Vec3) -> Result<()> {
        let m = self.model(model).ok_or_else(|| EngineError::BadParams(format!("no model {model}")))?;
        let inv = m.transform.inverse().ok_or_else(|| EngineError::Failed(format!("model {model} is degenerate")))?;
        let local_tip = inv.point(tip);
        let local_normal = inv.normal(normal).unwrap_or(normal);
        let s = self.supports.iter_mut().find(|s| s.id == id).ok_or_else(|| EngineError::BadParams(format!("no support {id}")))?;
        // Putting it where it is must not bump: it would make an empty undo step.
        if (s.model, s.tip, s.normal) == (model, tip, normal) && !s.detached {
            return Ok(());
        }
        (s.model, s.tip, s.normal, s.local_tip, s.local_normal) = (model, tip, normal, local_tip, local_normal);
        s.detached = false;
        // A branch's tip leaves the pillar as it was; a support's own tip moves its head.
        if s.parent.is_none() {
            self.drop_braces_of(&[id]);
        }
        self.bump();
        Ok(())
    }
    /// Give each listed support the corners the user placed, or (`None`) its worked-out route
    /// back. All or nothing: an unknown support changes nothing.
    pub(crate) fn set_corners(&mut self, corners: Vec<(u64, Option<Vec<Vec3>>)>) -> Result<()> {
        if let Some((id, _)) = corners.iter().find(|(id, _)| !self.supports.iter().any(|s| s.id == *id)) {
            return Err(EngineError::BadParams(format!("no support {id}")));
        }
        // Setting what is already there must not bump: it would make an empty undo step.
        if corners.iter().all(|(id, c)| self.supports.iter().any(|s| s.id == *id && s.corners == *c)) {
            return Ok(());
        }
        self.bump();
        let mut edited = Vec::new();
        for (id, c) in corners {
            if let Some(s) = self.supports.iter_mut().find(|s| s.id == id)
                && s.corners != c
            {
                s.corners = c;
                edited.push(id);
            }
        }
        self.drop_braces_of(&edited);
        Ok(())
    }
    /// Remove these models and their supports, as [`Scene::remove_supports`]; whether any model went.
    pub(crate) fn remove_models(&mut self, gone: impl Fn(u64) -> bool, settings: &SupportSettings) -> bool {
        let before = self.models.len();
        self.drop_supports(|s| gone(s.model), settings);
        self.models.retain(|m| !gone(m.id));
        self.prune_selection();
        // Removing nothing must not bump: it would make an empty undo step.
        let removed = self.models.len() != before;
        if removed {
            self.bump();
        }
        removed
    }
    /// Remove these tips. A pillar goes with its last tip: when a support goes and some of its
    /// branches stay, the first of them takes its pillar, as placed corners under its preset, and the
    /// others branch from it.
    pub(crate) fn remove_supports(&mut self, ids: &[u64], settings: &SupportSettings) {
        let before = self.supports.len();
        self.drop_supports(|s| ids.contains(&s.id), settings);
        self.prune_selection();
        if self.supports.len() != before {
            self.bump();
        }
    }
    /// Remove every support and brace; how many supports went.
    pub(crate) fn clear_supports(&mut self) -> usize {
        let removed = self.supports.len();
        if removed > 0 {
            self.supports.clear();
            self.braces.clear();
            self.prune_selection();
            self.bump();
        }
        removed
    }
    /// Make `pairs` the braces among supports `among`: every brace joining two of them goes, and
    /// each pair is braced with its settings; braces to other supports stay. Returns the new
    /// braces' ids in the order given, and how many braces went. Asking for the braces already
    /// there keeps them and makes no change. All or nothing, as [`Scene::add_braces`].
    pub(crate) fn rebuild_braces(&mut self, among: &BTreeSet<u64>, pairs: &[(u64, u64, BraceParams)]) -> Result<(Vec<u64>, usize)> {
        let inside = |b: &Brace| among.contains(&b.a) && among.contains(&b.b);
        let mut old: Vec<(u64, u64, BraceParams)> = self.braces.iter().filter(|b| inside(b)).map(|b| (b.a, b.b, b.params)).collect();
        let mut new: Vec<(u64, u64, BraceParams)> = pairs.iter().map(|&(a, b, p)| (a.min(b), a.max(b), p)).collect();
        old.sort_by_key(|&(a, b, _)| (a, b));
        new.sort_by_key(|&(a, b, _)| (a, b));
        // The same braces again must not bump: it would make an empty undo step.
        if old == new {
            return self.add_braces(pairs).map(|ids| (ids, 0));
        }
        let (kept, gone): (Vec<Brace>, Vec<Brace>) = self.braces.iter().partition(|b| !inside(b));
        let before = std::mem::replace(&mut self.braces, kept);
        match self.add_braces(pairs) {
            Ok(ids) => {
                self.prune_selection();
                self.bump();
                Ok((ids, gone.len()))
            }
            Err(e) => {
                self.braces = before;
                Err(e)
            }
        }
    }
    /// Brace each pair of supports `(a, b)` with its settings, replacing a brace the pair already
    /// has. Returns the braces' ids in the order given; a pair braced already as asked keeps its
    /// brace and makes no change. All or nothing: a support that is unknown or a branch, a pair
    /// of one support, or settings out of range change nothing.
    pub(crate) fn add_braces(&mut self, pairs: &[(u64, u64, BraceParams)]) -> Result<Vec<u64>> {
        for (a, b, params) in pairs {
            for id in [a, b] {
                if !self.support(*id).is_some_and(|s| s.parent.is_none()) {
                    return Err(EngineError::BadParams(format!("support {id} is not a support with a pillar")));
                }
            }
            if a == b {
                return Err(EngineError::BadParams(format!("support {a} cannot be braced to itself")));
            }
            params.validate().map_err(EngineError::BadParams)?;
        }
        let mut ids = Vec::with_capacity(pairs.len());
        let mut changed = false;
        for &(a, b, params) in pairs {
            let (a, b) = (a.min(b), a.max(b));
            if let Some(old) = self.braces.iter().find(|x| (x.a, x.b) == (a, b)) {
                if old.params == params {
                    ids.push(old.id);
                    continue;
                }
                let gone = old.id;
                self.braces.retain(|x| x.id != gone);
            }
            self.next_brace_id += 1;
            self.braces.push(Brace { id: self.next_brace_id, a, b, params });
            ids.push(self.next_brace_id);
            changed = true;
        }
        if changed {
            self.prune_selection();
            self.bump();
        }
        Ok(ids)
    }
    /// Remove these braces; how many went.
    pub(crate) fn remove_braces(&mut self, ids: &[u64]) -> usize {
        let before = self.braces.len();
        self.braces.retain(|b| !ids.contains(&b.id));
        let removed = before - self.braces.len();
        if removed > 0 {
            self.prune_selection();
            self.bump();
        }
        removed
    }
    /// Remove the braces of supports `ids`, without the bump: the caller's change bumps.
    fn drop_braces_of(&mut self, ids: &[u64]) {
        self.braces.retain(|b| !ids.contains(&b.a) && !ids.contains(&b.b));
        let braces = &self.braces;
        self.selected_braces.retain(|id| braces.iter().any(|b| b.id == *id));
    }
    /// What a project file keeps: each model's mesh, name, placement, slicing settings and label, each support's tip and
    /// normal on its model, placed corners and preset, and the braces. Not the lift (a model setting), ids
    /// or the selection.
    pub fn project(&self) -> Project {
        self.project_of(|_| true)
    }
    /// [`Scene::project`] for the models `keep` takes, and their supports.
    pub(crate) fn project_of(&self, keep: impl Fn(u64) -> bool) -> Project {
        let kept: Vec<&Model> = self.models.iter().filter(|m| keep(m.id)).collect();
        let models = kept
            .iter()
            .map(|m| ProjectModel {
                name: m.name.clone(),
                mesh: m.mesh.clone(),
                placement: m.placement,
                slicing: m.slicing,
                label: m.label.clone(),
                hidden: m.hidden,
                source: m.source.clone(),
            })
            .collect();
        // A branch goes with the support it joins: a parent always comes before its branches, so
        // it is already kept, or left out, by the time they come.
        let mut kept_supports: Vec<u64> = Vec::new();
        let mut supports = Vec::new();
        for s in &self.supports {
            let Some(model) = kept.iter().position(|m| m.id == s.model) else { continue };
            let parent = match s.parent {
                None => None,
                Some(p) => match kept_supports.iter().position(|k| *k == p) {
                    Some(i) => Some(i),
                    None => continue,
                },
            };
            kept_supports.push(s.id);
            supports.push(ProjectSupport {
                model,
                tip: s.local_tip,
                normal: s.local_normal,
                corners: s.corners.clone(),
                parent,
                preset: Some(s.preset.id().into()),
                detached: s.detached,
            });
        }
        let index = |id: u64| kept_supports.iter().position(|k| *k == id);
        let braces = self
            .braces
            .iter()
            .filter_map(|b| {
                let p = b.params;
                Some(ProjectBrace {
                    a: index(b.a)?,
                    b: index(b.b)?,
                    pattern: p.pattern,
                    angle: p.angle,
                    diameter_ratio: p.diameter_ratio,
                    head_gap: p.head_gap,
                    foot_gap: p.foot_gap,
                })
            })
            .collect();
        Project { models, supports, braces }
    }
    /// Become the project `p`: everything in the scene goes, its models and
    /// supports come in with new ids, unlifted, exactly where they were saved. The lift height
    /// stays. A support the file names no preset for (one saved before supports had their own)
    /// follows `legacy`. Fails, half done, on a placement or support the scene would refuse: the
    /// caller puts the scene back, as [`Session::execute`] does.
    pub(crate) fn adopt(&mut self, p: Project, legacy: PresetId) -> Result<()> {
        self.models.clear();
        self.supports.clear();
        self.braces.clear();
        self.prune_selection();
        self.bump();
        self.append(p, legacy).map(|_| ())
    }
    /// Add the project `p`'s models and supports beside what is there, with new ids, unlifted,
    /// exactly where they were saved; returns the new models' ids in `p`'s order. Fails half done,
    /// as [`Scene::adopt`], whose `legacy` this takes too.
    pub(crate) fn append(&mut self, p: Project, legacy: PresetId) -> Result<Vec<u64>> {
        self.append_indexed(p, legacy, &|mesh| Arc::new(MeshIndex::new(mesh)))
    }
    /// [`Scene::append`], with each mesh's index from `index`.
    pub(crate) fn append_indexed(&mut self, p: Project, legacy: PresetId, index: &dyn Fn(&Arc<Mesh>) -> Arc<MeshIndex>) -> Result<Vec<u64>> {
        let mut ids = Vec::with_capacity(p.models.len());
        for pm in p.models {
            pm.slicing.validate().map_err(|e| EngineError::Failed(format!("model {}: {e}", pm.name)))?;
            if let Some(l) = &pm.label {
                l.validate().map_err(|e| EngineError::Failed(format!("model {}: {e}", pm.name)))?;
            }
            if let Some(src) = &pm.source {
                src.validate().map_err(|e| EngineError::Failed(format!("model {}: {e}", pm.name)))?;
            }
            let index = index(&pm.mesh);
            let id = self.add_indexed(pm.name, pm.mesh, index, pm.source);
            let m = self.model(id).ok_or_else(|| EngineError::Internal(format!("model {id} went missing")))?;
            let (placement, transform, bounds) = m.placed(pm.placement, None)?;
            if let Some(m) = self.model_mut(id) {
                m.placement = placement;
                m.transform = transform;
                m.bounds = bounds;
                m.slicing = pm.slicing;
                m.label = pm.label;
                m.hidden = pm.hidden;
            }
            ids.push(id);
        }
        let mut support_ids: Vec<u64> = Vec::with_capacity(p.supports.len());
        for ps in p.supports {
            let bad = |why: &str| EngineError::Failed(format!("a support in the file {why}"));
            let preset = match &ps.preset {
                None => legacy,
                Some(name) => PresetId::parse(name).ok_or_else(|| bad("names no support preset"))?,
            };
            // Only an earlier support: `resin_io` checks that too, but a project need not come from a file.
            let (parent, preset) = match ps.parent {
                None => (None, preset),
                Some(i) => {
                    let p = support_ids.get(i).copied().ok_or_else(|| bad("branches from no support before it"))?;
                    let root = self.root_of(p).ok_or_else(|| bad("branches from no support before it"))?;
                    (Some(root), self.support(root).map_or(preset, |s| s.preset))
                }
            };
            let model = *ids.get(ps.model).ok_or_else(|| bad("names no model"))?;
            let m = self.model(model).ok_or_else(|| bad("names no model"))?;
            let local_normal = ps.normal.normalized().ok_or_else(|| bad("has no normal"))?;
            let tip = m.transform.point(ps.tip);
            let normal = m.transform.normal(local_normal).ok_or_else(|| bad("has no normal"))?;
            let inside = |p: &Vec3| p.is_finite() && p.x.abs() <= MAX_EXTENT && p.y.abs() <= MAX_EXTENT && p.z.abs() <= MAX_EXTENT;
            if !inside(&tip) || !ps.corners.as_ref().is_none_or(|c| !c.is_empty() && c.iter().all(inside)) {
                return Err(bad(&format!("is outside the {MAX_EXTENT} mm workspace")));
            }
            self.next_support_id += 1;
            self.supports.push(Support {
                id: self.next_support_id,
                model,
                tip,
                normal,
                corners: ps.corners,
                parent,
                preset,
                detached: ps.detached,
                local_tip: ps.tip,
                local_normal,
            });
            support_ids.push(self.next_support_id);
        }
        let mut braces = Vec::with_capacity(p.braces.len());
        for pb in p.braces {
            let bad = || EngineError::Failed("a brace in the file joins no two supports".into());
            let params =
                BraceParams { pattern: pb.pattern, angle: pb.angle, diameter_ratio: pb.diameter_ratio, head_gap: pb.head_gap, foot_gap: pb.foot_gap };
            params.validate().map_err(|e| EngineError::Failed(format!("a brace in the file: {e}")))?;
            braces.push((*support_ids.get(pb.a).ok_or_else(bad)?, *support_ids.get(pb.b).ok_or_else(bad)?, params));
        }
        self.add_braces(&braces).map_err(|e| EngineError::Failed(format!("a brace in the file: {e}")))?;
        Ok(ids)
    }
    /// Become `older` (an undo or redo step). Ids and the revision only ever grow: a model id is
    /// never reused for another mesh (the GPU keys meshes on it), and a cache keyed on the
    /// revision never mistakes the restored scene for one it has seen.
    pub(crate) fn restore(&mut self, mut older: Scene) -> Scene {
        older.next_id = older.next_id.max(self.next_id);
        older.next_support_id = older.next_support_id.max(self.next_support_id);
        older.next_brace_id = older.next_brace_id.max(self.next_brace_id);
        older.revision = older.revision.max(self.revision) + 1;
        // The shape revision only grows, so an equal one is the same shapes: a step that only
        // showed or hid models.
        if older.shape_revision != self.shape_revision {
            older.shape_revision = older.shape_revision.max(self.shape_revision) + 1;
        }
        std::mem::replace(self, older)
    }
    /// The support whose pillar `id` shares: itself unless it is a branch. `None` when `id` is unknown.
    pub fn root_of(&self, id: u64) -> Option<u64> {
        let s = self.support(id)?;
        match s.parent {
            None => Some(s.id),
            Some(p) => self.support(p).filter(|t| t.parent.is_none()).map(|t| t.id),
        }
    }
    /// [`Scene::remove_supports`] for the supports `gone` takes, without the bump.
    fn drop_supports(&mut self, gone: impl Fn(&Support) -> bool, settings: &SupportSettings) {
        let mut heirs: Vec<(u64, u64, Vec<Vec3>)> = Vec::new();
        for root in self.supports.iter().filter(|s| s.parent.is_none() && gone(s)) {
            // The first in order: it comes before the other branches, as a parent must.
            if let Some(heir) = self.supports.iter().find(|b| b.parent == Some(root.id) && !gone(b)) {
                heirs.push((root.id, heir.id, crate::route::placed_corners(self, root, &settings.of(root))));
            }
        }
        for (root, heir, corners) in heirs {
            for s in &mut self.supports {
                if s.id == heir {
                    s.parent = None;
                    s.corners = Some(corners.clone());
                } else if s.parent == Some(root) {
                    s.parent = Some(heir);
                }
            }
        }
        let gone_ids: Vec<u64> = self.supports.iter().filter(|s| gone(s)).map(|s| s.id).collect();
        self.drop_braces_of(&gone_ids);
        self.supports.retain(|s| !gone(s));
        // A parent always comes before its branches: one pass in order finds the orphans, which
        // only a broken scene has.
        let mut kept: BTreeSet<u64> = BTreeSet::new();
        self.supports.retain(|s| {
            let keep = s.parent.is_none_or(|p| kept.contains(&p));
            if keep {
                kept.insert(s.id);
            }
            keep
        });
        let kept = &self.supports;
        self.braces.retain(|b| kept.iter().any(|s| s.id == b.a) && kept.iter().any(|s| s.id == b.b));
    }
    fn prune_selection(&mut self) {
        let (models, supports, braces) = (&self.models, &self.supports, &self.braces);
        let shows = |id: u64| models.iter().any(|m| m.id == id && !m.hidden);
        self.selected_models.retain(|id| shows(*id));
        let on_shown = |id: u64| supports.iter().any(|s| s.id == id && shows(s.model));
        self.selected.retain(|id| on_shown(*id));
        self.selected_parts.retain(|(id, _)| on_shown(*id));
        self.selected_braces.retain(|id| braces.iter().any(|b| b.id == *id && on_shown(b.a) && on_shown(b.b)));
    }
    /// The nearest surface of a shown model along the ray from `origin` along unit `dir`: the
    /// model's id and where it is hit, in the scene. Each model is picked in its own coordinates.
    pub fn ray_hit(&self, origin: Vec3, dir: Vec3) -> Option<(u64, RayHit)> {
        self.models.iter().filter(|m| !m.hidden).filter_map(|m| Some((m.id, Self::hit_model(m, origin, dir)?))).min_by(|a, b| a.1.t.total_cmp(&b.1.t))
    }
    /// As [`Scene::ray_hit`], against shown model `model` alone: the others neither are hit nor
    /// stand in the way.
    pub fn model_ray_hit(&self, model: u64, origin: Vec3, dir: Vec3) -> Option<RayHit> {
        self.models.iter().find(|m| m.id == model && !m.hidden).and_then(|m| Self::hit_model(m, origin, dir))
    }
    fn hit_model(m: &Model, origin: Vec3, dir: Vec3) -> Option<RayHit> {
        let inv = m.transform.inverse()?;
        let d = inv.vector(dir);
        let stretch = d.len();
        let h = m.index.ray_hit(&m.mesh, inv.point(origin), d.normalized()?)?;
        Some(RayHit { t: h.t / stretch, point: m.transform.point(h.point), triangle: h.triangle })
    }
    /// The nearest tip of a shown model's support along the ray, a sphere of the radius `r` gives the support around its
    /// contact: its id and the distance to it.
    pub fn support_hit(&self, origin: Vec3, dir: Vec3, r: impl Fn(&Support) -> f64) -> Option<(u64, f64)> {
        self.supports
            .iter()
            .filter(|s| self.shows(s.model))
            .filter_map(|s| resin_geom::ray_sphere(origin, dir, s.tip, r(s)).map(|t| (s.id, t)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }
}

/// How many undo steps are kept; the oldest go first.
pub const MAX_UNDO: usize = 200;

/// The scene before (on the undo stack) or after (on the redo stack) one step.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// The label of the command that made the step.
    pub label: &'static str,
    /// The id of that command.
    pub command: &'static str,
    /// Numbers steps in the order they were made, so a mark survives the oldest steps dropping.
    pub(crate) serial: u64,
    /// Shared, so that copying the history to put back on failure copies no scene.
    pub scene: Arc<Scene>,
}

/// Undo and redo. Taken out of the session while a command runs, so that `execute` copies only
/// the scene and camera to put back on failure.
#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    pub(crate) undo: Vec<Snapshot>,
    pub(crate) redo: Vec<Snapshot>,
    next_serial: u64,
    /// `Some` between `begin_step` and `end_step`; true once the step has been recorded.
    open: Option<bool>,
}

/// What is open: the models and the view onto them, the support and print settings, and the undo
/// history.
#[derive(Clone, Debug, Default)]
pub struct Session {
    pub scene: Scene,
    pub camera: Camera,
    /// Outside `scene` on purpose: a settings change is never an undo step, and undoing a support
    /// edit never changes a setting. Changed only through validated commands or the setter.
    pub(crate) support_settings: SupportSettings,
    /// The printer profile and print settings: outside `scene` for the same reason.
    pub(crate) print_config: PrintConfig,
    /// The user's presets of every kind, across projects: outside `scene` for the same reason.
    pub(crate) presets: PresetLibraries,
    pub(crate) history: History,
    /// The scene's file and the scene revision last saved to or opened from it.
    pub(crate) file: Option<(String, u64)>,
    /// The last slice kept: derived, never an undo step.
    pub(crate) job: Option<crate::Job>,
    /// What `edit.copy` copied, for `edit.paste`: the models themselves rather than ids, so a
    /// copied model deleted since still pastes. Outside `scene`: copying is no undo step, and
    /// undoing never changes what Paste pastes.
    pub(crate) clipboard: Option<Clipboard>,
}

/// Copied models and their supports, and which of the models are lifted.
#[derive(Clone, Debug)]
pub(crate) struct Clipboard {
    pub(crate) project: Project,
    pub(crate) lifted: Vec<bool>,
}

impl Session {
    pub fn new() -> Session {
        Session::default()
    }

    /// Run command `id` with `params`. A failing command leaves the session as it was; a panic
    /// inside one (which would be a bug) is caught, the session restored and
    /// [`EngineError::Internal`] returned. A command that changes the scene (its revision) is one
    /// undo step, unless it is [`CommandSpec::undoable`] false or a step is open
    /// ([`Session::begin_step`]).
    pub fn execute(&mut self, id: &str, params: &Value) -> Result<Value> {
        let spec = cmd::find(id).ok_or_else(|| EngineError::UnknownCommand(id.to_owned()))?;
        let (scene, camera, settings) = (self.scene.clone(), self.camera, self.support_settings);
        let history = if spec.undoable { None } else { Some(self.history.clone()) };
        let print = self.print_config.clone();
        let presets = self.presets.clone();
        let outcome = catch_unwind(AssertUnwindSafe(|| (spec.run)(self, params)));
        let result = match outcome {
            Ok(Ok(v)) if self.camera.is_valid() => Ok(v),
            Ok(Ok(_)) => Err(EngineError::Internal(format!("{id} left the camera invalid"))),
            Ok(Err(e)) => Err(e),
            Err(panic) => {
                let msg = panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_default();
                log::error!("command {id} panicked: {msg}");
                Err(EngineError::Internal(format!("{id} panicked: {msg}")))
            }
        };
        if result.is_err() {
            self.scene = scene;
            self.camera = camera;
            self.support_settings = settings;
            self.print_config = print;
            self.presets = presets;
            if let Some(h) = history {
                self.history = h;
            }
        } else if spec.undoable && self.scene.revision != scene.revision {
            self.record(spec, scene);
        }
        result
    }

    fn record(&mut self, spec: &CommandSpec, before: Scene) {
        let h = &mut self.history;
        h.redo.clear();
        if h.open == Some(true) {
            return;
        }
        if h.open.is_some() {
            h.open = Some(true);
        }
        h.undo.push(Snapshot { label: spec.label, command: spec.id, serial: h.next_serial, scene: Arc::new(before) });
        h.next_serial += 1;
        if h.undo.len() > MAX_UNDO {
            h.undo.remove(0);
        }
    }

    /// Forget every undo and redo step: what came before is out of reach. The serial keeps
    /// counting, so a [`Session::history_mark`] taken earlier never names a later step.
    pub(crate) fn clear_history(&mut self) {
        self.history.undo.clear();
        self.history.redo.clear();
        if self.history.open.is_some() {
            self.history.open = Some(false);
        }
    }

    /// Make every command until [`Session::end_step`] one undo step: a drag, or a delete of
    /// several models. Its label is the first command's. Opening a step already open does
    /// nothing.
    pub fn begin_step(&mut self) {
        if self.history.open.is_none() {
            self.history.open = Some(false);
        }
    }

    /// Apply `f` to the scene and to every scene of the undo and redo history: a change no undo
    /// or redo may take back (a renamed preset's name on what follows it).
    pub(crate) fn every_scene(&mut self, mut f: impl FnMut(&mut Scene) -> Result<()>) -> Result<()> {
        f(&mut self.scene)?;
        for step in self.history.undo.iter_mut().chain(self.history.redo.iter_mut()) {
            f(Arc::make_mut(&mut step.scene))?;
        }
        Ok(())
    }

    /// Whether `edit.paste` has something to paste.
    pub fn can_paste(&self) -> bool {
        self.clipboard.is_some()
    }

    pub fn end_step(&mut self) {
        self.history.open = None;
    }

    /// Whether a step is open.
    pub fn step_open(&self) -> bool {
        self.history.open.is_some()
    }

    /// Where the history is now, for [`Session::forget_since`].
    pub fn history_mark(&self) -> u64 {
        self.history.next_serial
    }

    /// Drop the undo steps made since `mark`, if each was made by `command`: after a tool's
    /// Cancel has put the scene back, the history reads as though the tool never ran. Whether
    /// they were dropped; steps of any other command are kept, the scene and history must agree.
    pub fn forget_since(&mut self, mark: u64, command: &str) -> bool {
        let h = &mut self.history;
        let since = h.undo.iter().position(|s| s.serial >= mark).unwrap_or(h.undo.len());
        if !h.undo.get(since..).unwrap_or_default().iter().all(|s| s.command == command) {
            return false;
        }
        h.undo.truncate(since);
        // An open step may have been among them: the next change must record a new one.
        if h.open.is_some() {
            h.open = Some(false);
        }
        true
    }

    /// The command that made the step Undo would undo.
    pub fn undo_command(&self) -> Option<&'static str> {
        self.history.undo.last().map(|s| s.command)
    }

    /// The command that made the step Redo would redo.
    pub fn redo_command(&self) -> Option<&'static str> {
        self.history.redo.last().map(|s| s.command)
    }

    pub fn undo_depth(&self) -> usize {
        self.history.undo.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.history.redo.len()
    }

    /// The file the scene was opened from or last saved to.
    pub fn file(&self) -> Option<&str> {
        self.file.as_ref().map(|(path, _)| path.as_str())
    }

    /// Whether closing now would lose work: the scene changed since it was saved or opened, or,
    /// never saved, it has models.
    pub fn modified(&self) -> bool {
        match &self.file {
            Some((_, revision)) => *revision != self.scene.revision(),
            None => !self.scene.models().is_empty(),
        }
    }

    /// The scene is now what the file at `path` holds.
    pub(crate) fn mark_saved(&mut self, path: String) {
        self.file = Some((path, self.scene.revision()));
    }

    /// The scene holds changes `file` (none: never saved) does not.
    pub(crate) fn mark_unsaved(&mut self, file: Option<String>) {
        // A revision only grows from 0, one change at a time: it is never this one.
        self.file = file.map(|path| (path, u64::MAX));
    }

    /// Set the lift height (the stored one, at start), moving lifted models. Outside the undo
    /// history, as for [`Session::set_support_settings`].
    pub fn set_lift_height(&mut self, h: f64) -> Result<()> {
        self.scene.set_lift_height(h)
    }

    pub fn support_settings(&self) -> &SupportSettings {
        &self.support_settings
    }

    /// Replace the support settings (stored ones, at start), if they pass
    /// [`SupportSettings::validate`]. No undo step, as for `support.configure`.
    pub fn set_support_settings(&mut self, s: SupportSettings) -> Result<()> {
        s.validate()?;
        self.support_settings = s;
        Ok(())
    }

    pub fn print_config(&self) -> &PrintConfig {
        &self.print_config
    }

    /// Replace the print configuration (the stored one, at start), if it passes
    /// [`PrintConfig::validate`]. No undo step, as for `print.configure`.
    pub fn set_print_config(&mut self, c: PrintConfig) -> Result<()> {
        c.validate()?;
        self.print_config = c;
        Ok(())
    }

    pub fn presets(&self) -> &PresetLibraries {
        &self.presets
    }

    /// Replace the presets (the stored ones, at start), if they pass
    /// [`PresetLibraries::validate`]. No undo step, as for `label.preset.save`.
    pub fn set_presets(&mut self, p: PresetLibraries) -> Result<()> {
        p.validate()?;
        self.presets = p;
        Ok(())
    }
}
