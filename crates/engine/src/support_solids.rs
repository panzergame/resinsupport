//! The solids a support is made of, sized by its preset: one description for the viewport, which
//! draws them, and for the slicer, which prints them, so what is printed is what is drawn.

use resin_geom::{ShadedVertex, Vec3, frustum, unit_sphere};

use crate::{ContactShape, PillarShape, Route, SupportPart, SupportPreset};

/// One solid of a support.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Primitive {
    /// A cone, cylinder or prism from `a` (radius `ra`) to `b` (radius `rb`) with `sides` sides;
    /// `smooth` shades it round. `caps` are the ends drawn closed: inner ends are left open on
    /// screen, where a joint or another part covers them.
    Frustum {
        a: Vec3,
        b: Vec3,
        ra: f64,
        rb: f64,
        sides: u32,
        smooth: bool,
        caps: (bool, bool),
    },
    Sphere {
        center: Vec3,
        radius: f64,
    },
}

/// What a solid of a support belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The tip and its round contact: what selecting the support lights up.
    Tip,
    PillarBase,
    /// A pillar column or the joint at a bend.
    Part(SupportPart),
}

/// Each solid of route `r` sized by `p`, with what it belongs to.
pub fn support_primitives(r: &Route, p: &SupportPreset, mut f: impl FnMut(Owner, Primitive)) {
    let sides = p.pillar.segments;
    let tip_start = r.contact - r.axis * p.tip.penetration;
    f(
        Owner::Tip,
        Primitive::Frustum {
            a: tip_start,
            b: r.head,
            ra: p.tip.contact_diameter / 2.0,
            rb: p.tip.upper_diameter / 2.0,
            sides,
            smooth: true,
            caps: (true, true),
        },
    );
    if p.tip.contact_shape == ContactShape::Sphere {
        f(Owner::Tip, Primitive::Sphere { center: r.contact, radius: p.tip.contact_diameter / 2.0 });
    }
    let radius = p.pillar.diameter / 2.0;
    let smooth = p.pillar.shape == PillarShape::Cylinder;
    for (w, i) in r.pillar.windows(2).zip(0u32..) {
        if let [a, b] = w {
            f(Owner::Part(SupportPart::Segment(i)), Primitive::Frustum { a: *a, b: *b, ra: radius, rb: radius, sides, smooth, caps: (false, false) });
        }
    }
    // Every corner but the foot.
    let corners = r.pillar.split_last().map(|(_, c)| c).unwrap_or_default();
    for (c, i) in corners.iter().zip(0u32..) {
        f(Owner::Part(SupportPart::Joint(i)), Primitive::Sphere { center: *c, radius });
    }
    // On the raft: the pillar goes on down into it, and the slicer prints their union.
    if let Some(foot) = r.pillar.last().filter(|_| r.foot) {
        let (bottom, top) = (*foot + Vec3::Z * p.foot_z(), *foot + Vec3::Z * p.base_top());
        f(
            Owner::PillarBase,
            Primitive::Frustum { a: bottom, b: top, ra: p.pillar_base.diameter / 2.0, rb: radius, sides, smooth, caps: (true, false) },
        );
    }
}

/// A brace's struts, `ratio` of the pillar's diameter, as `p` shapes the pillar. Their ends lie on
/// the pillars' axes, inside the columns, so they are left open on screen.
pub fn strut_primitives(struts: &[(Vec3, Vec3)], ratio: f64, p: &SupportPreset, mut f: impl FnMut(Primitive)) {
    let r = p.pillar.diameter * ratio / 2.0;
    let smooth = p.pillar.shape == PillarShape::Cylinder;
    for &(a, b) in struts {
        f(Primitive::Frustum { a, b, ra: r, rb: r, sides: p.pillar.segments, smooth, caps: (false, false) });
    }
}

/// Turns support solids into closed triangle soups for the slicer.
pub struct SupportTessellator {
    sphere: Vec<[[f32; 3]; 3]>,
    scratch: Vec<ShadedVertex>,
}

/// The sphere's subdivisions: as drawn.
const SPHERE_DETAIL: u32 = 2;

impl Default for SupportTessellator {
    fn default() -> Self {
        SupportTessellator { sphere: unit_sphere(SPHERE_DETAIL), scratch: Vec::new() }
    }
}

impl SupportTessellator {
    /// A brace's struts ([`strut_primitives`]), each closed, appended to `out`.
    pub fn strut_triangles(&mut self, struts: &[(Vec3, Vec3)], ratio: f64, p: &SupportPreset, out: &mut Vec<[[f32; 3]; 3]>) {
        let scratch = &mut self.scratch;
        strut_primitives(struts, ratio, p, |prim| {
            if let Primitive::Frustum { a, b, ra, rb, sides, smooth, .. } = prim {
                scratch.clear();
                frustum(a, b, ra, rb, sides, smooth, (true, true), scratch);
                out.extend(scratch.as_chunks::<3>().0.iter().map(|[a, b, c]| [a.pos, b.pos, c.pos]));
            }
        });
    }
    /// Route `r`'s solids sized by `p`, each closed (both caps on), appended to `out`.
    pub fn triangles(&mut self, r: &Route, p: &SupportPreset, out: &mut Vec<[[f32; 3]; 3]>) {
        let sphere = &self.sphere;
        let scratch = &mut self.scratch;
        support_primitives(r, p, |_, prim| match prim {
            Primitive::Frustum { a, b, ra, rb, sides, smooth, .. } => {
                scratch.clear();
                frustum(a, b, ra, rb, sides, smooth, (true, true), scratch);
                out.extend(scratch.as_chunks::<3>().0.iter().map(|[a, b, c]| [a.pos, b.pos, c.pos]));
            }
            Primitive::Sphere { center, radius } => {
                if !(radius > 0.0) || !center.is_finite() {
                    return;
                }
                let at = |v: [f32; 3]| (center + Vec3::from(v) * radius).to_f32();
                out.extend(sphere.iter().map(|t| t.map(at)));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PresetId;
    use resin_geom::Mesh;

    #[test]
    fn a_support_prints_as_closed_solids_that_reach_the_plate() {
        let r = Route {
            contact: Vec3::new(0.0, 0.0, 10.0),
            axis: -Vec3::Z,
            head: Vec3::new(0.0, 0.0, 8.0),
            pillar: vec![Vec3::new(0.0, 0.0, 8.0), Vec3::new(2.0, 0.0, 5.0), Vec3::new(2.0, 0.0, 0.0)],
            tests: 0,
            fault: false,
            foot: true,
        };
        let p = PresetId::Medium.defaults();
        let mut parts = Vec::new();
        support_primitives(&r, &p, |part, _| parts.push(part));
        assert!(parts.contains(&Owner::Part(SupportPart::Segment(1))) && parts.contains(&Owner::Part(SupportPart::Joint(1))));
        assert!(!parts.contains(&Owner::Part(SupportPart::Joint(2))), "the foot has no joint");
        assert!(parts.contains(&Owner::Tip) && parts.contains(&Owner::PillarBase));
        let mut t = Vec::new();
        SupportTessellator::default().triangles(&r, &p, &mut t);
        let mesh = Mesh::new(t);
        assert!(mesh.signed_volume() > 0.0, "wound outwards");
        assert!(mesh.bounds().min.z.abs() < 1e-6, "the pillar reaches the plate");
        let mut base = None;
        support_primitives(&r, &p, |part, prim| {
            if let (Owner::PillarBase, Primitive::Frustum { a, b, .. }) = (part, prim) {
                base = Some((a.z, b.z));
            }
        });
        assert_eq!(base, Some((p.raft.thickness, p.raft.thickness + p.pillar_base.height)), "the base stands on the raft");
        let mut bare = p;
        bare.raft.enabled = false;
        support_primitives(&r, &bare, |part, prim| {
            if let (Owner::PillarBase, Primitive::Frustum { a, .. }) = (part, prim) {
                assert_eq!(a.z, 0.0, "and on the plate without one");
            }
        });
    }
}
