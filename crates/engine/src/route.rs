//! A support's path from its tip to the build plate. The support touches a model only at its
//! tip: the pillar and the base keep `pillar.clearance` from every model, and no part of the pillar
//! leans more than `pillar.max_angle` from vertical. Supports may cross each other. The pillar's
//! first stretch below the head, as long as its clearance radius, keeps `tip.clearance`
//! instead, so a head beside a lip can still start a pillar that keeps the full clearance below.
//!
//! The idea is the support cone of Vanek, Galicia and Benes, "Clever Support" (SGP 2014): the
//! places a straight strut from a point may go lie in a cone opening downwards from it, with the
//! steepest printable lean as its half-angle. Here each support stands alone. It goes straight
//! down when it can. Otherwise it leans along one direction of its cone, then drops straight
//! down beside whatever was below, choosing the shortest such path.
//!
//! A route is derived from the tip, the models' placement and the settings; it is never stored
//! in the scene. Once the user has placed a support's corners ([`Support::corners`]) its route
//! is those corners as they are, never searched again, only checked.
//!
//! A detached support ([`Support::detached`]) has no route: its tip is off the model, so nothing is
//! built from it, and it counts as one that cannot reach the plate until it is moved back.
//!
//! A branch ([`Support::parent`]) is a tip alone: straight from its contact to its parent's head,
//! sharing the parent's pillar, with no pillar or joint of its own. A head is known without a route
//! ([`support_head`]), so a branch never waits on its parent's.

use resin_geom::{Aabb3, Affine3, Vec3};

use crate::{Model, Scene, Support, SupportPreset, Tip};

/// The polar steps of the cone search: no coarser than this, in degrees.
const POLAR_STEP: f64 = 5.0;
/// The azimuth steps of the cone search.
const AZIMUTHS: u32 = 24;
/// The march along a leaning direction never steps finer than this, in millimetres.
const MIN_STEP: f64 = 0.25;
/// How much a lean costs on top of its length, per radian: of two paths about as long, the one
/// nearer vertical wins.
const LEAN_COST: f64 = 0.1;
/// Where along the tip its pierce test starts, as a fraction of its length: the end that meets
/// the model is in the surface on purpose.
const TIP_FREE: f64 = 0.25;
/// A segment this close to a triangle crosses it.
const TOUCH: f64 = 1e-6;
/// How far past a tilt limit a tip's cosine may be and still keep it: the axis [`tip_axis`]
/// makes sits on the limit.
const TILT_SLACK: f64 = 1e-9;

/// Where a support goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    /// Where the tip touches the model, in the scene.
    pub contact: Vec3,
    /// The tip's unit axis, from the contact away from the model.
    pub axis: Vec3,
    /// The tip's upper end, where the pillar starts.
    pub head: Vec3,
    /// The pillar's corners: `head`, the knee where it bends if it does, and its foot on the plate
    /// (Z = 0). Empty when no path reaches the plate, or the tip is detached. A branch's is its
    /// head alone: it has no pillar of its own.
    pub pillar: Vec<Vec3>,
    /// The pillar ends on the plate, on a base: not a branch's.
    pub foot: bool,
    /// How many clearance tests the search ran: what it cost.
    pub tests: u32,
    /// The user placed the corners, and they break a rule: a tip past its tilt limits, a lean
    /// past `pillar.max_angle`, a pillar that goes up or comes within `pillar.clearance` of a model, a
    /// knee in the base. A branch breaking its tip's limits or going through a model.
    pub fault: bool,
}

impl Route {
    pub fn reachable(&self) -> bool {
        !self.pillar.is_empty()
    }
}

/// The models a support must keep clear of, each with the inverse of its placement.
pub(crate) struct Obstacles<'a> {
    models: Vec<(&'a Model, Affine3)>,
    pub(crate) tests: u32,
}

impl<'a> Obstacles<'a> {
    pub(crate) fn of(models: &'a [Model]) -> Obstacles<'a> {
        Obstacles { models: models.iter().filter_map(|m| Some((m, m.transform.inverse()?))).collect(), tests: 0 }
    }
    /// Whether segment `p q` keeps at least `r` from every model.
    pub(crate) fn clear(&mut self, p: Vec3, q: Vec3, r: f64) -> bool {
        self.tests = self.tests.saturating_add(1);
        let g = Vec3::new(r, r, r);
        let reach = Aabb3 { min: p.min(q) - g, max: p.max(q) + g };
        !self.models.iter().any(|(m, inv)| m.bounds.overlaps(&reach) && m.index.near_segment(&m.mesh, &m.transform, inv, p, q, r))
    }
}

/// The clearance a pillar keeps: `tip.clearance` for its first `length` below the head, which is
/// as far as the head's own pillar clearance reaches, and `pillar.clearance` past it.
struct Neck {
    length: f64,
    neck_r: f64,
    pillar_r: f64,
}

impl Neck {
    fn of(p: &SupportPreset) -> Neck {
        let pillar_r = p.pillar.diameter / 2.0 + p.pillar.clearance;
        Neck { length: pillar_r, neck_r: p.pillar.diameter / 2.0 + p.tip.clearance, pillar_r }
    }

    /// Whether pillar segment `a b`, starting `along` down the pillar from the head, keeps its clearance.
    fn clear(&self, obs: &mut Obstacles, a: Vec3, b: Vec3, along: f64) -> bool {
        let len = a.dist(b);
        let cut = (self.length - along).min(len);
        // The same radius on both sides of the cut is one capsule: one test, as before the neck.
        if cut <= 0.0 || self.neck_r == self.pillar_r {
            return obs.clear(a, b, self.pillar_r);
        }
        if cut >= len {
            return obs.clear(a, b, self.neck_r);
        }
        let m = a + (b - a) * (cut / len);
        obs.clear(a, m, self.neck_r) && obs.clear(m, b, self.pillar_r)
    }
}

/// The tip's axis: the surface normal, turned towards straight down until it leans no more than
/// `tip.max_angle` from it, which leaves it as near the normal as that limit allows. `None` when
/// that is still more than `tip.max_normal_angle` from the normal or does not leave the surface
/// (a face looking straight up, a normal that is not a direction).
fn tip_axis(normal: Vec3, tip: &Tip) -> Option<Vec3> {
    let n = normal.normalized()?;
    let max = tip.max_angle.to_radians();
    if n.dot(-Vec3::Z) >= max.cos() - 1e-12 {
        return Some(n);
    }
    let side = Vec3::new(n.x, n.y, 0.0).normalized()?;
    let axis = -Vec3::Z * max.cos() + side * max.sin();
    (axis.dot(n) > 0.0 && axis.dot(n) >= tip.max_normal_angle.to_radians().cos() - TILT_SLACK).then_some(axis)
}

/// Where a support's own tip at `contact`, on a face with outward `normal`, puts its head under
/// `tip`. `None` when no axis keeps both of the tip's tilt limits.
pub(crate) fn free_head(contact: Vec3, normal: Vec3, tip: &Tip) -> Option<Vec3> {
    tip_axis(normal, tip).map(|axis| contact + axis * tip.length)
}

/// Whether a tip straight from `contact` (outward `normal`) to `head` keeps `tip`'s limits: it
/// leaves the surface, leans no more than `max_angle` from straight down, so it never goes down
/// from its joint, and no more than `max_normal_angle` from the normal.
pub(crate) fn tip_fits(contact: Vec3, normal: Vec3, head: Vec3, tip: &Tip) -> bool {
    let (Some(axis), Some(n)) = ((head - contact).normalized(), normal.normalized()) else { return false };
    let along = axis.dot(n);
    along > 0.0
        && along >= tip.max_normal_angle.to_radians().cos() - TILT_SLACK
        && axis.dot(-Vec3::Z) >= tip.max_angle.to_radians().cos() - TILT_SLACK
}

/// Where support `s`'s tip meets its pillar under preset `p`, as [`route`] puts it: a branch's is
/// the head of the support at the root of its parents. `None` for a branch whose parent is gone.
pub fn support_head(scene: &Scene, s: &Support, p: &SupportPreset) -> Option<Vec3> {
    let mut s = s;
    // A parent comes before its branches, so the walk ends; the bound guards a broken scene.
    for _ in 0..=scene.supports().len() {
        let Some(parent) = s.parent else {
            return Some(match s.corners.as_ref().and_then(|c| c.first()) {
                Some(&h) => h,
                None => free_head(s.tip, s.normal, &p.tip).unwrap_or(s.tip),
            });
        };
        s = scene.supports().iter().find(|t| t.id == parent)?;
    }
    None
}

/// The path of support `s` in `scene`, sized by preset `p`.
pub fn route(scene: &Scene, s: &Support, p: &SupportPreset) -> Route {
    let models = scene.models();
    if s.detached {
        let axis = tip_axis(s.normal, &p.tip).unwrap_or(s.normal);
        return Route {
            contact: s.tip,
            axis,
            head: s.tip + axis * p.tip.length,
            pillar: Vec::new(),
            tests: 0,
            fault: false,
            foot: s.parent.is_none(),
        };
    }
    if s.parent.is_some() {
        return branch(scene, s, p);
    }
    if let Some(corners) = &s.corners {
        return placed(models, s, corners, p);
    }
    let mut out = Route { contact: s.tip, axis: s.normal, head: s.tip, pillar: Vec::new(), tests: 0, fault: false, foot: true };
    let Some(axis) = tip_axis(s.normal, &p.tip) else { return out };
    let head = s.tip + axis * p.tip.length;
    out.axis = axis;
    out.head = head;
    let base_top = p.base_top();
    if !(head.is_finite() && head.z > base_top) {
        return out;
    }
    let mut obs = Obstacles { models: models.iter().filter_map(|m| Some((m, m.transform.inverse()?))).collect(), tests: 0 };
    let neck = Neck::of(p);
    let base_r = p.pillar_base.diameter / 2.0 + p.pillar.clearance;
    let tip_clear = obs.clear(s.tip + axis * (p.tip.length * TIP_FREE), head, TOUCH);
    // Straight down from `k`, `along` down the pillar, to the plate, with the base around the foot.
    // The base is a short, wide cone; a capsule of its radius ending at its top holds it.
    let drop = |obs: &mut Obstacles, k: Vec3, along: f64| {
        let foot = Vec3::new(k.x, k.y, 0.0);
        let clear = neck.clear(obs, k, foot, along) && obs.clear(foot, foot + Vec3::Z * (base_top - base_r).max(0.0), base_r);
        clear.then_some(foot)
    };
    if !tip_clear {
        out.tests = obs.tests;
        return out;
    }
    if let Some(foot) = drop(&mut obs, head, 0.0) {
        out.pillar = vec![head, foot];
        out.tests = obs.tests;
        return out;
    }

    let max = p.pillar.max_angle.to_radians();
    let polar_steps = (p.pillar.max_angle / POLAR_STEP).ceil().max(0.0) as u32;
    let step = p.pillar.diameter.max(MIN_STEP);
    // (cost, knee, foot)
    let mut best: Option<(f64, Vec3, Vec3)> = None;
    for i in 1..=polar_steps {
        let theta = max * f64::from(i) / f64::from(polar_steps);
        let (sin, cos) = theta.sin_cos();
        // The knee stays above the base.
        let end = (head.z - base_top) / cos;
        for j in 0..AZIMUTHS {
            let phi = std::f64::consts::TAU * f64::from(j) / f64::from(AZIMUTHS);
            let d = Vec3::new(sin * phi.cos(), sin * phi.sin(), -cos);
            let (mut prev, mut along) = (head, 0.0);
            while along < end {
                let from = along;
                along = (along + step).min(end);
                let knee = head + d * along;
                // The length grows along `d`: past the best so far, nothing further can win.
                let length = along + knee.z;
                if best.is_some_and(|(c, ..)| length >= c) {
                    break;
                }
                if !neck.clear(&mut obs, prev, knee, from) {
                    break;
                }
                if let Some(foot) = drop(&mut obs, knee, along) {
                    let cost = length * (1.0 + LEAN_COST * theta);
                    if best.is_none_or(|(c, ..)| cost < c) {
                        best = Some((cost, knee, foot));
                    }
                    break;
                }
                prev = knee;
            }
        }
    }
    if let Some((_, knee, foot)) = best {
        out.pillar = vec![head, knee, foot];
    }
    out.tests = obs.tests;
    out
}

/// The corners support `s`'s pillar has, to keep as placed corners: those placed, or its route's
/// but the foot; its head alone when no path reaches the plate.
pub(crate) fn placed_corners(scene: &Scene, s: &Support, p: &SupportPreset) -> Vec<Vec3> {
    if let Some(c) = &s.corners {
        return c.clone();
    }
    let r = route(scene, s, p);
    match r.pillar.split_last() {
        Some((_, c)) if !c.is_empty() => c.to_vec(),
        _ => vec![r.head],
    }
}

/// A branch: its tip straight from its contact to the head it shares, flagged when it breaks the
/// tip's tilt limits ([`tip_fits`]) or goes through a model. Placed corners are ignored: it has
/// no joint to place.
fn branch(scene: &Scene, s: &Support, p: &SupportPreset) -> Route {
    let mut out = Route { contact: s.tip, axis: s.normal, head: s.tip, pillar: Vec::new(), tests: 0, fault: false, foot: false };
    let Some(head) = support_head(scene, s, p) else { return out };
    let Some(axis) = (head - s.tip).normalized() else { return out };
    let mut obs = Obstacles { models: scene.models().iter().filter_map(|m| Some((m, m.transform.inverse()?))).collect(), tests: 0 };
    out.fault = !(tip_fits(s.tip, s.normal, head, &p.tip) && obs.clear(s.tip + axis * (s.tip.dist(head) * TIP_FREE), head, TOUCH));
    out.axis = axis;
    out.head = head;
    out.pillar = vec![head];
    out.tests = obs.tests;
    out
}

/// The route through the corners the user placed, checked against the rules the search keeps.
fn placed(models: &[Model], s: &Support, corners: &[Vec3], p: &SupportPreset) -> Route {
    let mut out = Route { contact: s.tip, axis: s.normal, head: s.tip, pillar: Vec::new(), tests: 0, fault: true, foot: true };
    let (Some(&head), Some(&last)) = (corners.first(), corners.last()) else { return out };
    out.axis = (head - s.tip).normalized().unwrap_or(s.normal);
    out.head = head;
    out.pillar = corners.iter().copied().chain(std::iter::once(Vec3::new(last.x, last.y, 0.0))).collect();
    let mut obs = Obstacles { models: models.iter().filter_map(|m| Some((m, m.transform.inverse()?))).collect(), tests: 0 };
    let neck = Neck::of(p);
    let base_r = p.pillar_base.diameter / 2.0 + p.pillar.clearance;
    let base_top = p.base_top();
    let steep = p.pillar.max_angle.to_radians().cos() - 1e-9;
    let leans_ok = out.pillar.windows(2).all(|w| match w {
        [a, b] => a.dist(*b) <= TOUCH || (a.z - b.z) >= steep * a.dist(*b),
        _ => true,
    });
    let foot = Vec3::new(last.x, last.y, 0.0);
    let clear = obs.clear(s.tip + out.axis * (s.tip.dist(head) * TIP_FREE), head, TOUCH)
        && {
            let mut along = 0.0;
            out.pillar.windows(2).all(|w| match w {
                [a, b] => {
                    let ok = neck.clear(&mut obs, *a, *b, along);
                    along += a.dist(*b);
                    ok
                }
                _ => true,
            })
        }
        && obs.clear(foot, foot + Vec3::Z * (base_top - base_r).max(0.0), base_r);
    let tip_ok = tip_fits(s.tip, s.normal, head, &p.tip);
    out.fault = !(tip_ok && leans_ok && clear && last.z > base_top);
    out.tests = obs.tests;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tip with `vertical` degrees from straight down and `normal` from the normal to lean.
    fn limits(vertical: f64, normal: f64) -> Tip {
        Tip { max_angle: vertical, max_normal_angle: normal, ..crate::PresetId::Medium.defaults().tip }
    }

    #[test]
    fn the_tip_leans_no_more_than_allowed() {
        // No limit from the normal but leaving the surface: the lean from straight down alone.
        let tip = limits(40.0, 90.0);
        let down = tip_axis(-Vec3::Z, &tip).unwrap();
        assert_eq!(down, -Vec3::Z);
        let wall = tip_axis(Vec3::X, &tip).unwrap();
        assert!((wall.dot(-Vec3::Z) - 40f64.to_radians().cos()).abs() < 1e-12);
        assert!(wall.x > 0.0 && wall.y.abs() < 1e-12);
        // Within the lean: the normal as it is.
        let n = Vec3::new(0.3, 0.0, -1.0).normalized().unwrap();
        assert!(tip_axis(n, &tip).unwrap().dist(n) < 1e-12);
        assert_eq!(tip_axis(Vec3::Z, &tip), None);
        assert_eq!(tip_axis(Vec3::ZERO, &tip), None);
        assert_eq!(tip_axis(Vec3::new(f64::NAN, 0.0, 0.0), &tip), None);
        // A face looking up and out gets an axis only while it still leaves the face.
        let up_and_out = Vec3::new(1.0, 0.0, 0.2).normalized().unwrap();
        assert!(tip_axis(up_and_out, &tip).is_some());
        assert_eq!(tip_axis(Vec3::new(1.0, 0.0, 3.0).normalized().unwrap(), &tip), None);
    }

    /// A wall's normal is 90° from straight down: held to 40° from it, the tip is 50° from the
    /// normal. A face looking up and out (1, 0, 0.2) is 90° + atan(0.2) = 101.3° from straight
    /// down, so 61.3° from the normal at 40°.
    #[test]
    fn the_tip_keeps_near_the_normal() {
        assert!(tip_axis(Vec3::X, &limits(40.0, 50.0)).is_some());
        assert_eq!(tip_axis(Vec3::X, &limits(40.0, 45.0)), None);
        let up_and_out = Vec3::new(1.0, 0.0, 0.2).normalized().unwrap();
        assert!(tip_axis(up_and_out, &limits(40.0, 62.0)).is_some());
        assert_eq!(tip_axis(up_and_out, &limits(40.0, 60.0)), None);
        // Within both limits, a free head fits as a branch's would.
        let tip = limits(85.0, 60.0);
        let head = free_head(Vec3::ZERO, Vec3::X, &tip).unwrap();
        assert!(tip_fits(Vec3::ZERO, Vec3::X, head, &tip));
    }

    #[test]
    fn a_tip_never_goes_down_from_its_head() {
        let tip = limits(85.0, 60.0);
        let under = -Vec3::Z;
        // Straight up from a face looking down, then 45° off it: both within.
        assert!(tip_fits(Vec3::ZERO, under, Vec3::new(0.0, 0.0, -2.0), &tip));
        assert!(tip_fits(Vec3::ZERO, under, Vec3::new(2.0, 0.0, -2.0), &tip));
        // 63.4° from the normal: past 60°.
        assert!(!tip_fits(Vec3::ZERO, under, Vec3::new(2.0, 0.0, -1.0), &tip));
        // On a wall, the head level with the contact is 90° from straight down, and above it the
        // tip would print downwards from its joint: both past 85°, though near the normal.
        let wall = Vec3::X;
        assert!(tip_fits(Vec3::ZERO, wall, Vec3::new(2.0, 0.0, -0.5), &tip));
        assert!(!tip_fits(Vec3::ZERO, wall, Vec3::new(2.0, 0.0, 0.0), &tip));
        assert!(!tip_fits(Vec3::ZERO, wall, Vec3::new(2.0, 0.0, 0.5), &tip));
        // Into the surface, onto the contact, or no direction at all.
        assert!(!tip_fits(Vec3::ZERO, wall, Vec3::new(-2.0, 0.0, -0.5), &tip));
        assert!(!tip_fits(Vec3::ZERO, wall, Vec3::ZERO, &tip));
        assert!(!tip_fits(Vec3::ZERO, Vec3::ZERO, Vec3::new(0.0, 0.0, -2.0), &tip));
    }
}
