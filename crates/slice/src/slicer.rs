// Z anti-aliasing follows mslicer (GPL-3.0), `slice_raster` in slicer/src/slicer/raster/mod.rs at
// 355aca2; see ATTRIBUTION.md. Changed: each layer's planes are centred in their share of it,
// rather than starting at its bottom, and the layer's open rows are its worst plane's.

//! The slicer: closed solids in, a [`SlicedJob`] out. Each layer is a plane cut filled with the
//! nonzero rule, so overlapping solids print as their union and nothing needs merging first.
//! No threads here: the caller says how layers are run ([`slice_with`]).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError, RwLock};

use crate::raster::{self, Segment, Segments1D};
use crate::{JobStats, Layer, Layers, PrintSettings, PrinterProfile, Run, SlicedJob, Slicing, Stamp, validate};

/// What a solid is, for the statistics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolidKind {
    Model,
    Support,
}

/// A closed triangle soup in scene millimetres, wound counter-clockwise seen from outside.
#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub kind: SolidKind,
    pub triangles: Vec<[[f32; 3]; 3]>,
    /// Its own slicing settings, in place of the job's: a model set to slice otherwise, and its
    /// supports. Each set of settings is sliced apart, then the brightest grey of any is kept.
    pub slicing: Option<Slicing>,
}

/// Everything a slice needs: plain data, so it can go to another thread.
#[derive(Clone, Debug, PartialEq)]
pub struct SliceInput {
    pub solids: Vec<Solid>,
    pub profile: PrinterProfile,
    pub settings: PrintSettings,
    pub stamp: Stamp,
}

/// Layers done out of layers to do, read from any thread while a slice runs; and the layers done
/// so far, so the one on screen can be shown before the whole job is in.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
    /// The layer to slice next, plus one; 0 for none.
    wanted: AtomicUsize,
    /// Each layer once sliced. Emptied when the job is put together.
    layers: RwLock<Vec<Mutex<Option<Sliced>>>>,
    watcher: Option<Watcher>,
}

/// What a watched [`Progress`] tells as it happens.
#[derive(Debug)]
pub enum Step<'a> {
    /// The work starts, with this many steps to do.
    Begin(usize),
    /// This layer is sliced.
    Layer(usize, &'a Layer),
    /// So many steps are done, of so many.
    Done(usize, usize),
}

struct Watcher(Box<dyn Fn(Step<'_>) + Send + Sync>);

impl std::fmt::Debug for Watcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Watcher")
    }
}

/// A layer as it comes out of the slicer, before the job's statistics are added up.
#[derive(Debug)]
struct Sliced {
    layer: Layer,
    open: u64,
    /// The sum of its pixels' grey levels.
    grey: u64,
}

impl Progress {
    /// Tell `watcher` each step, on the thread that made it: for who can't read this from another
    /// thread, as the browser's page can't its worker's.
    pub fn watched(watcher: impl Fn(Step<'_>) + Send + Sync + 'static) -> Progress {
        Progress { watcher: Some(Watcher(Box::new(watcher))), ..Progress::default() }
    }

    fn tell(&self, step: Step<'_>) {
        if let Some(Watcher(w)) = &self.watcher {
            w(step);
        }
    }

    /// (done, total).
    pub fn get(&self) -> (usize, usize) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }

    /// Start over with `total` steps to do.
    pub fn begin(&self, total: usize) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(0, Ordering::Relaxed);
        self.tell(Step::Begin(total));
    }

    /// As a progress running elsewhere tells it.
    pub fn set(&self, done: usize, total: usize) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
    }

    /// One more step done.
    pub fn advance(&self) {
        let done = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        self.tell(Step::Done(done, self.total.load(Ordering::Relaxed)));
    }

    /// Take the place of a slice running elsewhere that has `count` layers to do:
    /// [`Progress::receive`] then gives them, and [`Progress::assemble`] makes the job.
    pub fn expect(&self, count: usize) {
        self.reset_layers(count);
        self.begin(count);
    }

    /// Layer `i`, sliced elsewhere.
    pub fn receive(&self, i: usize, layer: Layer) {
        self.put_layer(i, Sliced { layer, open: 0, grey: 0 });
        self.advance();
    }

    /// The job of the layers received, with the statistics measured where they were sliced.
    pub fn assemble(&self, profile: PrinterProfile, settings: PrintSettings, stats: JobStats, stamp: Stamp) -> Result<SlicedJob, SliceError> {
        let layers: Option<Vec<Layer>> = self.take_layers().into_iter().map(|s| s.map(|s| s.layer)).collect();
        Ok(SlicedJob { layers: layers.ok_or(SliceError::Incomplete)?, profile, settings, stats, stamp })
    }

    /// Slice layer `i` next (the last one when `i` is past the end), unless it is already done or
    /// being done. Called again, the newer layer wins.
    pub fn want(&self, i: usize) {
        self.wanted.store(i.saturating_add(1), Ordering::Relaxed);
    }

    fn take_wanted(&self) -> Option<usize> {
        self.wanted.swap(0, Ordering::Relaxed).checked_sub(1)
    }

    /// Layer `i` of the slice running, once it is done; nothing once the job is put together.
    pub fn layer(&self, i: usize) -> Option<Layer> {
        let layers = self.layers.read().unwrap_or_else(PoisonError::into_inner);
        let slot = layers.get(i)?.lock().unwrap_or_else(PoisonError::into_inner);
        slot.as_ref().map(|s| s.layer.clone())
    }

    fn reset_layers(&self, count: usize) {
        *self.layers.write().unwrap_or_else(PoisonError::into_inner) = (0..count).map(|_| Mutex::new(None)).collect();
    }

    fn put_layer(&self, i: usize, sliced: Sliced) {
        self.tell(Step::Layer(i, &sliced.layer));
        let layers = self.layers.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = layers.get(i) {
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(sliced);
        }
    }

    fn take_layers(&self) -> Vec<Option<Sliced>> {
        let layers = std::mem::take(&mut *self.layers.write().unwrap_or_else(PoisonError::into_inner));
        layers.into_iter().map(|m| m.into_inner().unwrap_or_else(PoisonError::into_inner)).collect()
    }
}

/// Set from any thread to stop a slice early.
#[derive(Debug, Default)]
pub struct Cancel(AtomicBool);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SliceError {
    Cancelled,
    /// The settings do not pass [`validate`].
    BadInput(String),
    /// The layer runner skipped a layer.
    Incomplete,
}

impl std::fmt::Display for SliceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SliceError::Cancelled => write!(f, "the slice was cancelled"),
            SliceError::BadInput(why) => write!(f, "cannot slice: {why}"),
            SliceError::Incomplete => write!(f, "the slice left layers out"),
        }
    }
}

impl std::error::Error for SliceError {}

/// Slice `input`, one layer after another on this thread.
pub fn slice(input: &SliceInput, progress: &Progress, cancel: &Cancel) -> Result<SlicedJob, SliceError> {
    slice_with(input, progress, cancel, &|_, work| while work() {})
}

/// Slice `input`, `run(count, work)` calling `work()` until it returns false, from as many
/// threads as it likes: each call slices one of the `count` layers, the one
/// [`Progress::want`] asked for first. Layers are independent, so the order changes nothing in
/// the job.
pub fn slice_with(
    input: &SliceInput,
    progress: &Progress,
    cancel: &Cancel,
    run: &dyn Fn(usize, &(dyn Fn() -> bool + Sync)),
) -> Result<SlicedJob, SliceError> {
    let (profile, settings) = (&input.profile, &input.settings);
    validate(profile, settings).map_err(SliceError::BadInput)?;
    let res = (profile.resolution_x, profile.resolution_y);
    let table = &settings.layers;
    let pixels = u64::from(res.0) * u64::from(res.1);

    let mut clipped = 0;
    // The plate's settings first, so a job without a model of its own slices as one group.
    let mut groups = vec![Group::new(profile, settings.slicing)];
    for s in &input.solids {
        let slicing = s.slicing.unwrap_or(settings.slicing);
        let at = match groups.iter().position(|g| g.slicing == slicing) {
            Some(at) => at,
            None => {
                validate(profile, &PrintSettings { slicing, ..*settings }).map_err(SliceError::BadInput)?;
                groups.push(Group::new(profile, slicing));
                groups.len() - 1
            }
        };
        let Some(g) = groups.get_mut(at) else { continue };
        let (placed, outside, high) = g.place.solid(&s.triangles, profile.build_height);
        clipped += u32::from(outside);
        g.top = g.top.max(high);
        if !placed.0.is_empty() {
            g.solids.push(Segments1D::new(placed.0, placed.1));
        }
    }
    let fit = table.fit(profile.build_height);
    for g in &mut groups {
        // Layer `i`'s plane `j` of `n` samples `(j + 0.5) / n` of the way up it: a layer exists
        // while its lowest plane is under the top.
        let lowest = 0.5 / f64::from(g.planes);
        g.count = table.count_under(g.top.min(profile.build_height), lowest, fit) as usize;
    }
    groups.retain(|g| g.count > 0);
    let count = groups.iter().map(|g| g.count).max().unwrap_or(0);

    progress.reset_layers(count);
    progress.begin(count);
    let claimed: Vec<AtomicBool> = (0..count).map(|_| AtomicBool::new(false)).collect();
    let next = AtomicUsize::new(0);
    let claim = |i: usize| claimed.get(i).is_some_and(|c| !c.swap(true, Ordering::Relaxed));
    let layer = |i: usize| {
        let mut runs: Option<Vec<Run>> = None;
        let mut open = 0;
        // Each group through its own settings, then the brightest grey of any: where solids of
        // two groups meet, the one that lights a pixel more wins it.
        for g in groups.iter().filter(|g| i < g.count) {
            let Some((r, o)) = g.layer(i, table, res, pixels, cancel) else { return };
            open = open.max(o);
            runs = Some(match runs {
                Some(before) => raster::brightest(&before, &r),
                None => r,
            });
        }
        let mut runs = runs.unwrap_or_default();
        if runs.is_empty() {
            raster::push(&mut runs, pixels, 0);
        }
        let grey: u64 = runs.iter().map(|r| r.len * u64::from(r.grey)).sum();
        let motion = settings.layer_motion(i as u32);
        let layer = Layer {
            runs,
            z: table.layer_top(i as u32) as f32,
            exposure: motion.exposure as f32,
            light_off: motion.light_off as f32,
            lit: (grey as f64 / 255.0).round() as u64,
        };
        progress.put_layer(i, Sliced { layer, open, grey });
        progress.advance();
    };
    let work = || {
        if cancel.is_cancelled() {
            return false;
        }
        let wanted = progress.take_wanted().map(|w| w.min(count.saturating_sub(1))).filter(|&w| claim(w));
        let Some(i) =
            wanted.or_else(|| std::iter::repeat_with(|| next.fetch_add(1, Ordering::Relaxed)).take_while(|&i| i < count).find(|&i| claim(i)))
        else {
            return false;
        };
        layer(i);
        true
    };
    run(count, &work);
    let slots = progress.take_layers();
    if cancel.is_cancelled() {
        return Err(SliceError::Cancelled);
    }

    let (px, py) = profile.pixel_pitch();
    let mut stats = JobStats { clipped, ..JobStats::default() };
    let mut layers = Vec::with_capacity(count);
    // As `SlicedJob::peeled_area` measures it.
    let mut peeled = 0.0;
    for (i, slot) in slots.into_iter().enumerate() {
        let Sliced { layer, open, grey } = slot.ok_or(SliceError::Incomplete)?;
        let lit = grey as f64 / 255.0;
        stats.volume_ml += lit * px * py * table.layer_height(i as u32) / 1000.0;
        stats.print_time_s += settings.layer_motion_peeling(i as u32, peeled).seconds();
        peeled = layer.lit as f64 * px * py;
        stats.open_rows += open;
        layers.push(layer);
    }
    if layers.len() != count {
        return Err(SliceError::Incomplete);
    }
    Ok(SlicedJob { layers, profile: profile.clone(), settings: *settings, stats, stamp: input.stamp })
}

/// The solids sliced with one set of [`Slicing`] settings, and those settings worked out.
struct Group {
    slicing: Slicing,
    exact: bool,
    /// Sub-samples per pixel side.
    aa: u32,
    planes: u8,
    radius: u32,
    passes: u8,
    gamma: Option<[u8; 256]>,
    dither: Option<raster::Dither>,
    /// The flattest surface dithered (degrees from vertical) and the pixel's width, mm, when a
    /// dither is on: the steepness threshold depends on each layer's height
    /// ([`raster::steep_grey`]).
    steep: Option<(f64, f64)>,
    place: Placement,
    solids: Vec<Segments1D>,
    /// mm.
    top: f64,
    /// Layers the group reaches.
    count: usize,
}

impl Group {
    fn new(profile: &PrinterProfile, s: Slicing) -> Group {
        let exact = s.exact;
        let aa = if exact { 1 } else { u32::from(s.anti_aliasing.max(1)) };
        let planes = s.anti_aliasing_z.max(1);
        let gamma = (s.gamma != 1.0).then(|| raster::gamma_table(s.gamma));
        let dither = (s.dither_z || s.dither_xy).then(|| raster::Dither {
            z: s.dither_z,
            xy: s.dither_xy,
            floor: raster::coverage_floor(gamma.as_ref(), s.dither_floor_grey()),
        });
        let (px, py) = profile.pixel_pitch();
        let steep = dither.map(|_| (s.dither_max_angle, (px + py) / 2.0));
        Group {
            slicing: s,
            exact,
            aa,
            planes,
            radius: s.blur_radius,
            passes: s.blur_passes,
            gamma,
            dither,
            steep,
            place: Placement::new(profile, aa),
            solids: Vec::new(),
            top: 0.0,
            count: 0,
        }
    }

    /// Layer `i` of this group's solids, placed by `table`, on a screen of `res` (`pixels`)
    /// pixels: its runs and how many rows did not close. Nothing once cancelled.
    fn layer(&self, i: usize, table: &Layers, res: (u32, u32), pixels: u64, cancel: &Cancel) -> Option<(Vec<Run>, u64)> {
        let mut segments: Vec<Segment> = Vec::new();
        let mut cuts = Vec::with_capacity(usize::from(self.planes));
        let mut open = 0;
        for j in 0..self.planes {
            if cancel.is_cancelled() {
                return None;
            }
            let z = table.plane(i as u32, (f64::from(j) + 0.5) / f64::from(self.planes)) as f32;
            segments.clear();
            for s in &self.solids {
                s.intersect_plane(z, &mut segments);
            }
            let (runs, o) = if self.exact { raster::exact_layer(res, &segments, cancel) } else { raster::layer(self.aa, res, &segments, cancel) };
            open = open.max(o);
            cuts.push(runs);
        }
        let (radius, passes) = (self.radius, self.passes);
        let steep_grey = self.steep.and_then(|(angle, pitch)| raster::steep_grey(angle, table.layer_height(i as u32), self.planes, pitch));
        let steep = steep_grey.map(|t| {
            let mask = raster::steep(&cuts, pixels, t);
            if passes > 0 { raster::dilate(&mask, res, u64::from(radius) * u64::from(passes), cancel) } else { mask }
        });
        let mut runs = if cuts.len() == 1 { cuts.pop().unwrap_or_default() } else { raster::average(&cuts, pixels) };
        if passes > 0 {
            runs = raster::blur(&runs, res, radius, passes, cancel);
        }
        if let Some(d) = self.dither {
            runs = raster::dither(&runs, res.0, i as u32, d, steep.as_deref(), cancel);
        }
        if let Some(table) = &self.gamma {
            runs = raster::regrey(&runs, table);
        }
        (!cancel.is_cancelled()).then_some((runs, open))
    }
}

/// From scene millimetres to (anti-aliased) pixels: the plate's centre is the image's, row 0 its
/// +Y edge, then the profile's mirrors.
struct Placement {
    scale: (f64, f64),
    offset: (f64, f64),
    size: (f64, f64),
    /// −1 when the map turns the plane over, which turns every triangle's winding with it.
    handedness: f64,
}

impl Placement {
    fn new(p: &PrinterProfile, aa: u32) -> Placement {
        let size = (f64::from(p.resolution_x) * f64::from(aa), f64::from(p.resolution_y) * f64::from(aa));
        let ([sx, sy], [ox, oy]) = p.image_map(aa);
        Placement { scale: (sx, sy), offset: (ox, oy), size, handedness: (sx * sy).signum() }
    }

    /// The solid's finite triangles placed, each with its depth change; whether any part of it
    /// lies off the plate, under it or above `build_height`; and its top, mm.
    fn solid(&self, triangles: &[[[f32; 3]; 3]], build_height: f64) -> ((Vec<[[f32; 3]; 3]>, Vec<i8>), bool, f64) {
        const SLACK: f64 = 1e-3;
        let mut placed = Vec::with_capacity(triangles.len());
        let mut delta = Vec::with_capacity(triangles.len());
        let mut outside = false;
        let mut top = 0.0f64;
        for t in triangles {
            if !t.iter().flatten().all(|c| c.is_finite()) {
                continue;
            }
            let p = t.map(|[x, y, z]| {
                let (x, y, z) = (f64::from(x), f64::from(y), f64::from(z));
                [x * self.scale.0 + self.offset.0, y * self.scale.1 + self.offset.1, z]
            });
            for [x, y, z] in p {
                outside |= x < -SLACK || y < -SLACK || x > self.size.0 + SLACK || y > self.size.1 + SLACK;
                outside |= z < -SLACK || z > build_height + SLACK;
                top = top.max(z);
            }
            let [a, b, c] = p;
            let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
            let normal_x = (u[1] * v[2] - u[2] * v[1]) * self.handedness;
            // Along +X a scanline enters the solid through a face looking towards −X.
            delta.push(if normal_x > 0.0 { -1 } else { 1 });
            placed.push(p.map(|v| v.map(|c| c as f32)));
        }
        ((placed, delta), outside, top)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from `min` to `max`, as twelve triangles wound outwards.
    fn cuboid(min: [f32; 3], max: [f32; 3]) -> Vec<[[f32; 3]; 3]> {
        let c =
            |i: usize| [if i & 1 == 0 { min[0] } else { max[0] }, if i & 2 == 0 { min[1] } else { max[1] }, if i & 4 == 0 { min[2] } else { max[2] }];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        quads.iter().flat_map(|&[a, b, cc, d]| [[c(a), c(b), c(cc)], [c(a), c(cc), c(d)]]).collect()
    }

    fn input(solids: Vec<Vec<[[f32; 3]; 3]>>) -> SliceInput {
        SliceInput {
            solids: solids.into_iter().map(|triangles| Solid { kind: SolidKind::Model, triangles, slicing: None }).collect(),
            // Unmirrored: the tests that mirror say so.
            profile: PrinterProfile { mirror_x: false, ..PrinterProfile::default() },
            settings: PrintSettings::default(),
            stamp: Stamp::default(),
        }
    }

    fn run(i: &SliceInput) -> SlicedJob {
        slice(i, &Progress::default(), &Cancel::default()).unwrap()
    }

    fn pixels(p: &PrinterProfile) -> u64 {
        u64::from(p.resolution_x) * u64::from(p.resolution_y)
    }

    /// The lit pixels' mean column and row.
    fn centroid(layer: &Layer, width: u64) -> (f64, f64) {
        let (mut at, mut sx, mut sy, mut n) = (0u64, 0.0, 0.0, 0.0);
        for r in &layer.runs {
            if r.grey > 0 {
                for p in at..at + r.len {
                    sx += (p % width) as f64;
                    sy += (p / width) as f64;
                    n += 1.0;
                }
            }
            at += r.len;
        }
        (sx / n, sy / n)
    }

    #[test]
    fn a_cube_on_the_plate_fills_its_square_on_every_layer() {
        let job = run(&input(vec![cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 10.0])]));
        assert_eq!(job.layers.len(), 200);
        assert!((job.height() - 10.0).abs() < 1e-4);
        let side = 10.0 / 0.0285;
        let total = pixels(&job.profile);
        for (i, l) in job.layers.iter().enumerate() {
            assert_eq!(l.runs.iter().map(|r| r.len).sum::<u64>(), total, "layer {i}");
            let (lo, hi) = ((side - 1.0) * (side - 1.0), (side + 1.0) * (side + 1.0));
            assert!((lo..=hi).contains(&(l.lit as f64)), "layer {i}: {} lit, {side}² expected", l.lit);
        }
        assert_eq!(job.stats.open_rows, 0);
        assert_eq!(job.stats.clipped, 0);
        let mut bitmap = Vec::new();
        let middle = &job.layers[100];
        middle.decode_into(job.profile.resolution_x, job.profile.resolution_y, &mut bitmap);
        assert_eq!(bitmap.len() as u64, total);
        let lit = bitmap.iter().map(|&g| f64::from(g) / 255.0).sum::<f64>();
        assert_eq!(lit.round() as u64, middle.lit);
        assert_eq!(middle.regions(job.profile.resolution_x), 1);
        // 1 ml, as rasterized.
        assert!((job.stats.volume_ml - 1.0).abs() < 0.02, "{}", job.stats.volume_ml);
        assert!(job.stats.print_time_s > 0.0);
        assert_eq!(job.layers[0].exposure, 30.0);
        assert_eq!(job.layers[199].exposure, 3.0);
    }

    /// Bottom layers 0.1 mm, regular 0.05 mm, the 4 transition layers stepping between them by
    /// (0.05 − 0.1) / 5: 0.09, 0.08, 0.07 and 0.06 mm. The 10 mm cube takes 10 bottom layers
    /// (1 mm), the transition (0.3 mm), then 8.7 / 0.05 = 174 regular ones: 188 layers.
    #[test]
    fn the_bottom_layers_take_their_own_height_and_the_transition_steps_to_the_regular_one() {
        let mut i = input(vec![cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 10.0])]);
        i.settings.layers.bottom_height = 0.1;
        let job = run(&i);
        assert_eq!(job.layers.len(), 188);
        let top = |n: usize| f64::from(job.layers[n].z);
        for (n, want) in [(0, 0.1), (9, 1.0), (10, 1.09), (13, 1.3), (14, 1.35), (187, 10.0)] {
            assert!((top(n) - want).abs() < 1e-5, "layer {n}: {} not {want}", top(n));
        }
        // 1 ml whatever the layers' heights.
        assert!((job.stats.volume_ml - 1.0).abs() < 0.02, "{}", job.stats.volume_ml);
        let uniform = run(&input(vec![cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 10.0])]));
        assert!(job.stats.print_time_s < uniform.stats.print_time_s, "fewer layers, each lifted");
    }

    /// Each regular layer of the 10 mm cube peels its 100 mm² square: with dynamic lift that is
    /// a shorter lift than the regular one, so a shorter print, timed as the job's own layers say.
    #[test]
    fn dynamic_lift_times_each_layer_by_the_area_it_peels() {
        let fixed = run(&input(vec![cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 10.0])]));
        let mut i = input(vec![cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 10.0])]);
        i.settings.motion.dynamic_lift = true;
        let job = run(&i);
        let timed: f64 = (0..job.layers.len() as u32).map(|n| job.layer_motion(n).seconds()).sum();
        assert!((job.stats.print_time_s - timed).abs() < 1e-6, "{} not {timed}", job.stats.print_time_s);
        assert!(job.stats.print_time_s < fixed.stats.print_time_s);
        let regular = job.settings.motion.regular().lift_distance_slow;
        assert!((95.0..105.0).contains(&job.peeled_area(150)), "{}", job.peeled_area(150));
        assert!(job.layer_motion(150).travel.lift_distance_slow < regular);
        assert_eq!(job.layer_motion(0).travel, job.settings.motion.bottom(), "the bottom layers keep their lift");
    }

    #[test]
    fn overlapping_cubes_print_their_union() {
        let a = cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 1.0]);
        let b = cuboid([0.0, -5.0, 0.0], [10.0, 5.0, 1.0]);
        let one = run(&input(vec![cuboid([-5.0, -5.0, 0.0], [10.0, 5.0, 1.0])]));
        let both = run(&input(vec![a, b]));
        assert_eq!(both.layers.len(), one.layers.len());
        for (x, y) in both.layers.iter().zip(&one.layers) {
            assert_eq!(x.lit, y.lit);
        }
        assert_eq!(both.stats.open_rows, 0);
        // Exact coverage too: the faces they share cut pixels part way, and count once.
        let mut one = input(vec![cuboid([-5.0, -5.0, 0.0], [10.0, 5.0, 1.0])]);
        let mut both = input(vec![cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 1.0]), cuboid([0.0, -5.0, 0.0], [10.0, 5.0, 1.0])]);
        one.settings.slicing.exact = true;
        both.settings.slicing.exact = true;
        let (one, both) = (run(&one), run(&both));
        for (x, y) in both.layers.iter().zip(&one.layers) {
            assert_eq!(x.runs, y.runs);
        }
    }

    #[test]
    fn plus_x_is_right_plus_y_is_up_and_mirrors_swap() {
        let w = u64::from(PrinterProfile::default().resolution_x);
        let (cx, cy) = (3840.0, 2160.0);
        let right = run(&input(vec![cuboid([20.0, -2.0, 0.0], [24.0, 2.0, 0.5])]));
        let (x, y) = centroid(&right.layers[0], w);
        assert!(x > cx + 500.0 && (y - cy).abs() < 2.0, "{x} {y}");
        let up = run(&input(vec![cuboid([-2.0, 20.0, 0.0], [2.0, 24.0, 0.5])]));
        let (x, y) = centroid(&up.layers[0], w);
        assert!(y < cy - 500.0 && (x - cx).abs() < 2.0, "rows above the centre: {x} {y}");
        let mut mirrored = input(vec![cuboid([20.0, -2.0, 0.0], [24.0, 2.0, 0.5])]);
        mirrored.profile.mirror_x = true;
        let job = run(&mirrored);
        let (x, _) = centroid(&job.layers[0], w);
        assert!(x < cx - 500.0, "{x}");
        assert_eq!(job.stats.open_rows, 0, "the mirror keeps the inside inside");
        assert_eq!(job.layers[0].lit, right.layers[0].lit);
    }

    #[test]
    fn open_and_inside_out_meshes_slice_and_are_counted() {
        let mut open = cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 1.0]);
        open.retain(|t| !(t.iter().all(|v| v[0] == 5.0)));
        // Half the sides turned inside out.
        let mut flipped = cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 1.0]);
        for t in flipped.iter_mut().filter(|t| t.iter().all(|v| v[0] == -5.0)) {
            t.swap(1, 2);
        }
        for exact in [false, true] {
            let mut i = input(vec![open.clone()]);
            i.settings.slicing.exact = exact;
            let job = run(&i);
            assert!(job.stats.open_rows > 0);
            // The missing side leaves nothing to fill, and no streak to the screen's edge: at most
            // the pixels the remaining side crosses, one a row.
            let rows = 10.0 / job.profile.pixel_pitch().1;
            assert!(job.layers.iter().all(|l| (l.lit as f64) <= rows + 2.0), "exact: {exact}");
            let mut i = input(vec![flipped.clone()]);
            i.settings.slicing.exact = exact;
            let job = run(&i);
            assert!(job.stats.open_rows > 0);
            for l in &job.layers {
                assert_eq!(l.runs.iter().map(|r| r.len).sum::<u64>(), pixels(&job.profile));
            }
        }
    }

    #[test]
    fn anti_aliasing_greys_a_slanted_edge_and_keeps_the_area() {
        // A prism whose cut is a right triangle: its long side runs at 45°.
        let (a, b, c) = ([-5.0f32, -5.0], [5.0f32, -5.0], [-5.0f32, 5.0]);
        let tri = |z: f32, p: [f32; 2]| [p[0], p[1], z];
        let mut prism = vec![[tri(0.0, a), tri(0.0, c), tri(0.0, b)], [tri(1.0, a), tri(1.0, b), tri(1.0, c)]];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            prism.push([tri(0.0, p), tri(0.0, q), tri(1.0, q)]);
            prism.push([tri(0.0, p), tri(1.0, q), tri(1.0, p)]);
        }
        let binary = run(&input(vec![prism.clone()]));
        let mut smooth = input(vec![prism]);
        smooth.settings.slicing.anti_aliasing = 4;
        let smooth = run(&smooth);
        let l = &smooth.layers[0];
        assert!(l.runs.iter().any(|r| r.grey > 0 && r.grey < 255), "grey along the slant");
        assert_eq!(l.runs.iter().map(|r| r.len).sum::<u64>(), pixels(&smooth.profile));
        let (x, y) = (binary.layers[0].lit as f64, l.lit as f64);
        assert!((x - y).abs() / x < 0.01, "{x} {y}");
        assert_eq!(smooth.stats.open_rows, 0);
    }

    #[test]
    fn exact_coverage_greys_by_area_and_gamma_bends_it() {
        // A cube 10 mm wide: 350.877… pixels of 0.0285 mm, so its far sides cut pixels part way.
        let cube = cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 0.1]);
        let mut exact = input(vec![cube.clone()]);
        exact.settings.slicing.exact = true;
        let job = run(&exact);
        let l = &job.layers[0];
        let greys: Vec<u8> = l.runs.iter().map(|r| r.grey).filter(|&g| g > 0 && g < 255).collect();
        assert!(!greys.is_empty(), "grey where the sides cut pixels");
        assert_eq!(l.runs.iter().map(|r| r.len).sum::<u64>(), pixels(&job.profile));
        let side = 10.0 / job.profile.pixel_pitch().0;
        assert!((l.lit as f64 - side * side).abs() < 2.0, "{} lit, {} expected", l.lit, side * side);
        assert_eq!(job.stats.open_rows, 0);
        // The sub-sample level does not matter when exact.
        exact.settings.slicing.anti_aliasing = 8;
        assert_eq!(run(&exact).layers[0].runs, l.runs);
        // Gamma 0: the half-covered pixels lit or not, no grey left.
        exact.settings.slicing.gamma = 0.0;
        let cut = run(&exact);
        assert!(cut.layers[0].runs.iter().all(|r| r.grey == 0 || r.grey == 255));
        // Below 1 it brightens the greys; it leaves a binary layer alone.
        exact.settings.slicing.gamma = 0.5;
        assert!(run(&exact).layers[0].lit > l.lit);
        let mut binary = input(vec![cube]);
        let plain = run(&binary);
        binary.settings.slicing.gamma = 0.5;
        assert_eq!(run(&binary).layers[0].runs, plain.layers[0].runs);
    }

    #[test]
    fn z_anti_aliasing_greys_a_layer_the_top_cuts_part_way() {
        // 2.5 layers of 0.05 mm: one plane a layer stops after two, four planes see the third
        // half full.
        let slab = cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 0.125]);
        let flat = run(&input(vec![slab.clone()]));
        assert_eq!(flat.layers.len(), 2);
        let mut i = input(vec![slab]);
        i.settings.slicing.anti_aliasing_z = 4;
        let job = run(&i);
        assert_eq!(job.layers.len(), 3);
        assert_eq!(job.layers[0].runs, flat.layers[0].runs);
        assert!(job.layers[2].runs.iter().all(|r| r.grey == 0 || r.grey == 127));
        assert!((job.layers[2].lit as f64 / job.layers[0].lit as f64 - 0.5).abs() < 0.01);
        assert_eq!(job.layers[2].runs.iter().map(|r| r.len).sum::<u64>(), pixels(&job.profile));
    }

    #[test]
    fn blur_greys_the_edges_keeps_the_light_and_comes_before_the_gamma() {
        let cube = cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 0.1]);
        let sharp = run(&input(vec![cube.clone()]));
        let mut i = input(vec![cube]);
        i.settings.slicing.blur_radius = 3;
        i.settings.slicing.blur_passes = 2;
        let soft = run(&i);
        let l = &soft.layers[0];
        assert!(l.runs.iter().any(|r| r.grey > 0 && r.grey < 255));
        assert_eq!(l.runs.iter().map(|r| r.len).sum::<u64>(), pixels(&soft.profile));
        let (a, b) = (sharp.layers[0].lit as f64, l.lit as f64);
        assert!((a - b).abs() / a < 0.01, "{a} lit, {b} blurred");
        // Gamma 0 after it: binary again, the corners rounded.
        i.settings.slicing.gamma = 0.0;
        let cut = run(&i);
        assert!(cut.layers[0].runs.iter().all(|r| r.grey == 0 || r.grey == 255));
        assert!(cut.layers[0].lit < sharp.layers[0].lit);
    }

    #[test]
    fn dithering_leaves_no_grey_under_the_floor_and_keeps_the_light() {
        let cube = cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 0.1]);
        let mut i = input(vec![cube]);
        i.settings.slicing.exact = true;
        let grey = run(&i);
        i.settings.slicing.dither_z = true;
        i.settings.slicing.dither_xy = true;
        i.settings.slicing.dither_floor = 100;
        let job = run(&i);
        for (g, d) in grey.layers.iter().zip(&job.layers) {
            assert!(d.runs.iter().all(|r| r.grey == 0 || r.grey == 255));
            assert_eq!(d.runs.iter().map(|r| r.len).sum::<u64>(), pixels(&job.profile));
            let (a, b) = (g.lit as f64, d.lit as f64);
            assert!((a - b).abs() / a < 0.005, "{a} lit, {b} dithered");
        }
        // The floor is read through the gamma: every grey comes out dark or at least the floor.
        i.settings.slicing.dither_floor = 50;
        i.settings.slicing.gamma = 0.5;
        let job = run(&i);
        assert!(job.layers.iter().flat_map(|l| &l.runs).all(|r| r.grey == 0 || r.grey >= 128));
        assert_eq!(PrintSettings::default().slicing.dither_floor_grey(), 128);
        // Off, nothing changes.
        i.settings.slicing = PrintSettings::default().slicing;
        i.settings.slicing.exact = true;
        i.settings.slicing.dither_floor = 20;
        assert_eq!(run(&i).layers, grey.layers);
    }

    #[test]
    fn only_surfaces_within_the_angle_limit_are_dithered() {
        // Left of the plate's centre a wall whose +Y face leans 2° from vertical; right of it a
        // block whose top slopes 10° from horizontal, 80° from vertical.
        let tri = |p: [f32; 3], q: [f32; 3], r: [f32; 3]| [p, q, r];
        let hexa = |b: [[f32; 3]; 4], t: [[f32; 3]; 4]| {
            let mut v = vec![tri(b[0], b[3], b[2]), tri(b[0], b[2], b[1]), tri(t[0], t[1], t[2]), tri(t[0], t[2], t[3])];
            for i in 0..4 {
                let j = (i + 1) % 4;
                v.extend([tri(b[i], b[j], t[j]), tri(b[i], t[j], t[i])]);
            }
            v
        };
        let lean = 2f32.to_radians().tan() * 2.5;
        let wall = hexa(
            [[-20.0, -2.0, 0.0], [-5.0, -2.0, 0.0], [-5.0, 2.0, 0.0], [-20.0, 2.0, 0.0]],
            [[-20.0, -2.0, 2.5], [-5.0, -2.0, 2.5], [-5.0, 2.0 - lean, 2.5], [-20.0, 2.0 - lean, 2.5]],
        );
        let rise = 10f32.to_radians().tan() * 10.0;
        let ramp = hexa(
            [[5.0, -5.0, 0.0], [20.0, -5.0, 0.0], [20.0, 5.0, 0.0], [5.0, 5.0, 0.0]],
            [[5.0, -5.0, 0.5], [20.0, -5.0, 0.5], [20.0, 5.0, 0.5 + rise], [5.0, 5.0, 0.5 + rise]],
        );
        let mut i = input(vec![wall, ramp]);
        let s = &mut i.settings.slicing;
        (s.exact, s.anti_aliasing_z, s.dither_z, s.dither_xy, s.dither_floor) = (true, 8, true, true, 100);
        let width = u64::from(i.profile.resolution_x);
        // Grey pixels (neither dark nor lit) left and right of the centre, on layer 20 (1 mm up).
        let greys = |i: &SliceInput| {
            let job = run(i);
            let (mut at, mut left, mut right) = (0u64, 0u64, 0u64);
            for r in &job.layers[20].runs {
                if r.grey > 0 && r.grey < 255 {
                    for p in at..at + r.len {
                        if p % width < width / 2 { left += 1 } else { right += 1 }
                    }
                }
                at += r.len;
            }
            (left, right)
        };
        let (wall_greys, ramp_greys) = greys(&i);
        assert_eq!(wall_greys, 0, "the wall is dithered");
        assert!(ramp_greys > 1000, "the ramp keeps its greys: {ramp_greys}");
        // Its blurred surroundings too.
        (i.settings.slicing.blur_radius, i.settings.slicing.blur_passes) = (2, 2);
        let (wall_greys, ramp_greys) = greys(&i);
        assert_eq!(wall_greys, 0);
        assert!(ramp_greys > 1000);
        // At 90°, or with one cut, everything is dithered.
        i.settings.slicing.dither_max_angle = 90.0;
        assert_eq!(greys(&i), (0, 0));
        (i.settings.slicing.dither_max_angle, i.settings.slicing.anti_aliasing_z) = (20.0, 1);
        assert_eq!(greys(&i), (0, 0));
    }

    #[test]
    fn a_cancelled_slice_stops() {
        let i = input(vec![cuboid([-50.0, -50.0, 0.0], [50.0, 50.0, 200.0])]);
        let cancel = Cancel::default();
        cancel.cancel();
        let start = std::time::Instant::now();
        assert_eq!(slice(&i, &Progress::default(), &cancel), Err(SliceError::Cancelled));
        assert!(start.elapsed().as_secs_f64() < 1.0);
        // Cancelled midway, from the runner.
        let cancel = Cancel::default();
        let r = slice_with(&i, &Progress::default(), &cancel, &|_, work| {
            let mut k = 0;
            while work() {
                k += 1;
                if k == 3 {
                    cancel.cancel();
                }
            }
        });
        assert_eq!(r, Err(SliceError::Cancelled));
        // A runner that skips layers is caught.
        let r = slice_with(&i, &Progress::default(), &Cancel::default(), &|_, _| {});
        assert_eq!(r, Err(SliceError::Incomplete));
    }

    #[test]
    fn a_solid_with_its_own_settings_slices_with_them_and_the_others_with_the_jobs() {
        // The default printer's pixels on a screen just round the cubes: the same edges and blur,
        // without its 33 million pixels a layer.
        let on_small_screen = |solids| {
            let mut i = input(solids);
            let (pitch_x, pitch_y) = i.profile.pixel_pitch();
            (i.profile.resolution_x, i.profile.resolution_y) = (1280, 480);
            (i.profile.display_x, i.profile.display_y) = (1280.0 * pitch_x, 480.0 * pitch_y);
            i
        };
        let (left, right) = (cuboid([-15.0, -5.0, 0.0], [-5.0, 5.0, 2.0]), cuboid([5.0, -5.0, 0.0], [15.0, 5.0, 2.0]));
        let plain = on_small_screen(vec![left.clone(), right.clone()]);
        let mut blurred_all = plain.clone();
        blurred_all.settings.slicing.blur_passes = 2;
        let mut blurred_right = plain.clone();
        blurred_right.solids[1].slicing = Some(blurred_all.settings.slicing);
        let width = plain.profile.resolution_x as usize;
        // Each layer's left half from one job and right half from another.
        let halves = |job: &SlicedJob, right: bool| -> Vec<Vec<u8>> {
            job.layers
                .iter()
                .map(|l| {
                    let mut bitmap = Vec::new();
                    l.decode_into(job.profile.resolution_x, job.profile.resolution_y, &mut bitmap);
                    let half = if right { width / 2..width } else { 0..width / 2 };
                    bitmap.chunks_exact(width).map(|row| &row[half.clone()]).collect::<Vec<_>>().concat()
                })
                .collect()
        };
        let (plain, blurred_all, mixed) = (run(&plain), run(&blurred_all), run(&blurred_right));
        assert_eq!(mixed.layers.len(), plain.layers.len());
        assert_eq!(halves(&mixed, false), halves(&plain, false), "the left cube keeps the job's settings");
        assert_eq!(halves(&mixed, true), halves(&blurred_all, true), "the right one is blurred");
        assert_ne!(halves(&mixed, true), halves(&plain, true));
        assert_eq!(mixed.settings, plain.settings, "the job keeps the plate's");

        // Its own settings the same as the job's: one group, the same job.
        let mut same = on_small_screen(vec![left.clone(), right.clone()]);
        same.solids[1].slicing = Some(same.settings.slicing);
        assert_eq!(run(&same).layers, plain.layers);

        // A taller solid with more Z cuts: the layers reach its top; a bad setting is refused.
        let mut tall = on_small_screen(vec![left, cuboid([5.0, -5.0, 0.0], [15.0, 5.0, 3.0])]);
        let mut z = tall.settings.slicing;
        z.anti_aliasing_z = 4;
        tall.solids[1].slicing = Some(z);
        assert_eq!(run(&tall).layers.len(), 60);
        z.anti_aliasing_z = 3;
        tall.solids[1].slicing = Some(z);
        assert!(matches!(slice(&tall, &Progress::default(), &Cancel::default()), Err(SliceError::BadInput(_))));
    }

    #[test]
    fn hostile_inputs_never_panic() {
        let mut wild = cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 1.0]);
        wild[0][0][0] = f32::NAN;
        wild[3][1] = [f32::MAX, -f32::MAX, 0.5];
        wild.push([[-1e30, 3.0, 0.0], [1e30, -3.0, 0.4], [2.0, 1e30, 1.0]]);
        let mut exact = input(vec![wild, cuboid([-500.0, -5.0, 0.0], [5.0, 5.0, 2.0])]);
        exact.settings.slicing.exact = true;
        exact.settings.slicing.gamma = 0.0;
        for l in &run(&exact).layers {
            assert_eq!(l.runs.iter().map(|r| r.len).sum::<u64>(), pixels(&exact.profile));
        }
        exact.settings.slicing.exact = false;
        exact.settings.slicing.anti_aliasing = 2;
        exact.settings.slicing.anti_aliasing_z = 8;
        exact.settings.slicing.blur_radius = 16;
        exact.settings.slicing.blur_passes = 4;
        assert_eq!(validate(&exact.profile, &exact.settings), Ok(()));
        for l in &run(&exact).layers {
            assert_eq!(l.runs.iter().map(|r| r.len).sum::<u64>(), pixels(&exact.profile));
        }
        let empty = run(&input(Vec::new()));
        assert!(empty.layers.is_empty());
        let mut nan = cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 1.0]);
        nan[0][0][0] = f32::NAN;
        nan[1][1][2] = f32::INFINITY;
        run(&input(vec![nan]));
        // Far off the plate and past the build height: clipped, counted, sliced up to it.
        let job = run(&input(vec![cuboid([-500.0, -5.0, 0.0], [5.0, 5.0, 300.0])]));
        assert_eq!(job.stats.clipped, 1);
        assert_eq!(job.layers.len(), 5000);
        let mut huge = input(vec![cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 1.0])]);
        huge.profile.resolution_x = u32::MAX;
        assert!(matches!(slice(&huge, &Progress::default(), &Cancel::default()), Err(SliceError::BadInput(_))));
        let mut flat = input(vec![cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 1.0])]);
        flat.settings.layers.height = 0.0;
        assert!(matches!(slice(&flat, &Progress::default(), &Cancel::default()), Err(SliceError::BadInput(_))));
        flat.settings.layers.height = f64::NAN;
        assert!(matches!(slice(&flat, &Progress::default(), &Cancel::default()), Err(SliceError::BadInput(_))));
    }

    #[test]
    fn progress_counts_layers() {
        let p = Progress::default();
        slice(&input(vec![cuboid([-1.0, -1.0, 0.0], [1.0, 1.0, 1.0])]), &p, &Cancel::default()).unwrap();
        assert_eq!(p.get(), (20, 20));
        assert_eq!(p.layer(0), None, "the layers went into the job");
    }

    #[test]
    fn the_wanted_layer_is_sliced_first_and_shown_before_the_job_is_in() {
        let mut i = input(vec![cuboid([-5.0, -5.0, 0.0], [5.0, 5.0, 2.0]), cuboid([-1.0, -1.0, 0.0], [1.0, 1.0, 1.0])]);
        i.settings.slicing.anti_aliasing_z = 4;
        i.settings.slicing.blur_radius = 2;
        i.settings.slicing.blur_passes = 1;
        let plain = run(&i);
        let p = Progress::default();
        p.want(30);
        let job = slice_with(&i, &p, &Cancel::default(), &|count, work| {
            assert!(work());
            assert_eq!(p.get(), (1, count));
            assert_eq!(p.layer(30).as_ref(), Some(&plain.layers[30]));
            assert_eq!(p.layer(0), None);
            // Asked for while slicing: next.
            p.want(25);
            assert!(work());
            assert!(p.layer(25).is_some() && p.layer(0).is_none());
            // Already done: back to the order.
            p.want(30);
            assert!(work());
            assert!(p.layer(0).is_some() && p.layer(1).is_none());
            while work() {}
        });
        assert_eq!(job, Ok(plain.clone()), "the order changes nothing");
        // Past the end: the last layer.
        let p = Progress::default();
        p.want(usize::MAX);
        let last = plain.layers.len() - 1;
        slice_with(&i, &p, &Cancel::default(), &|_, work| {
            assert!(work());
            assert!(p.layer(last).is_some());
            assert!(p.layer(last - 1).is_none());
            let _ = work();
        })
        .unwrap_err();
    }
}
