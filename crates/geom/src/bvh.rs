// Ported from SolidCraft (MIT OR Apache-2.0), crates/geom/src/bvh.rs at 4bdffef0; see
// ATTRIBUTION.md. Reduced to ray and box queries; `MeshIndex` works on our triangle soup. The
// nearest-point query is our own.
//! A bounding volume hierarchy over boxes: the nearest hit along a ray without looking at each
//! item. Built once (median split on the widest axis of the box centres, a few items per leaf)
//! and only read afterwards. [`MeshIndex`] holds one over a mesh's triangles, for picking.

use crate::{Aabb3, Affine3, Mesh, RayHit, Vec3};

/// Most items in a leaf.
const LEAF: usize = 4;

#[derive(Clone, Copy, Debug)]
struct Node {
    bounds: Aabb3,
    /// A leaf: the first of its `count` items in [`Bvh::order`]. Otherwise its children are
    /// `first` and `first + 1`.
    first: u32,
    count: u32,
}

/// A hierarchy over boxes; items are the boxes' indices.
#[derive(Clone, Debug, Default)]
pub struct Bvh {
    nodes: Vec<Node>,
    order: Vec<u32>,
}

impl Bvh {
    /// The hierarchy over `boxes` (empty boxes are left out).
    pub fn new(boxes: &[Aabb3]) -> Bvh {
        let mut order: Vec<u32> =
            (0..boxes.len().min(u32::MAX as usize)).filter(|&i| boxes.get(i).is_some_and(|b| !b.is_empty() && finite(b))).map(|i| i as u32).collect();
        if order.is_empty() {
            return Bvh::default();
        }
        let item = |i: u32| boxes.get(i as usize).copied().unwrap_or(Aabb3::EMPTY);
        let centre = |i: u32| item(i).center();
        let mut nodes = vec![Node { bounds: Aabb3::EMPTY, first: 0, count: 0 }];
        // (node, start, end) in `order` still to be filled in.
        let mut todo = vec![(0usize, 0usize, order.len())];
        while let Some((n, start, end)) = todo.pop() {
            let Some(span) = order.get_mut(start..end) else { continue };
            let mut bounds = Aabb3::EMPTY;
            let mut centres = Aabb3::EMPTY;
            for &i in span.iter() {
                bounds = bounds.union(&item(i));
                centres.add(centre(i));
            }
            let size = centres.size();
            let axis = if size.x >= size.y && size.x >= size.z {
                0
            } else if size.y >= size.z {
                1
            } else {
                2
            };
            let extent = [size.x, size.y, size.z][axis];
            if span.len() <= LEAF || !(extent > 0.0) {
                if let Some(node) = nodes.get_mut(n) {
                    *node = Node { bounds, first: start as u32, count: span.len() as u32 };
                }
                continue;
            }
            let key = |i: &u32| {
                let c = centre(*i);
                [c.x, c.y, c.z][axis]
            };
            let mid = span.len() / 2;
            span.select_nth_unstable_by(mid, |a, b| key(a).total_cmp(&key(b)));
            let left = nodes.len();
            nodes.push(Node { bounds: Aabb3::EMPTY, first: 0, count: 0 });
            nodes.push(Node { bounds: Aabb3::EMPTY, first: 0, count: 0 });
            if let Some(node) = nodes.get_mut(n) {
                *node = Node { bounds, first: left as u32, count: 0 };
            }
            todo.push((left, start, start + mid));
            todo.push((left + 1, start + mid, end));
        }
        Bvh { nodes, order }
    }

    /// The box around everything (empty for no items).
    pub fn bounds(&self) -> Aabb3 {
        self.nodes.first().map_or(Aabb3::EMPTY, |n| n.bounds)
    }

    /// The nearest item along the ray from `o` along `d`: `hit` gives an item's distance along
    /// `d` (`None`: missed). Equal distances go to the lowest item, as a scan in item order
    /// keeping strictly nearer hits would answer. Boxes are entered nearest first, and one that
    /// starts past the best hit so far is skipped.
    pub fn nearest(&self, o: Vec3, d: Vec3, mut hit: impl FnMut(u32) -> Option<f64>) -> Option<(f64, u32)> {
        if !o.is_finite() || !d.is_finite() {
            return None;
        }
        let inv = Vec3::new(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        let mut best: Option<(f64, u32)> = None;
        let root = self.nodes.first().and_then(|n| ray_box(o, d, inv, &n.bounds))?;
        let mut stack = vec![(0usize, root)];
        while let Some((n, t0)) = stack.pop() {
            if best.is_some_and(|(bt, _)| t0 > bt) {
                continue;
            }
            let Some(node) = self.nodes.get(n) else { continue };
            if node.count > 0 {
                let (a, b) = (node.first as usize, node.first as usize + node.count as usize);
                for &i in self.order.get(a..b).unwrap_or(&[]) {
                    if let Some(t) = hit(i)
                        && best.is_none_or(|(bt, bi)| t < bt || (t == bt && i < bi))
                    {
                        best = Some((t, i));
                    }
                }
                continue;
            }
            let (l, r) = (node.first as usize, node.first as usize + 1);
            let tl = self.nodes.get(l).and_then(|c| ray_box(o, d, inv, &c.bounds));
            let tr = self.nodes.get(r).and_then(|c| ray_box(o, d, inv, &c.bounds));
            // The nearer child is popped first.
            match (tl, tr) {
                (Some(a), Some(b)) if a <= b => stack.extend([(r, b), (l, a)]),
                (Some(a), Some(b)) => stack.extend([(l, a), (r, b)]),
                (Some(a), None) => stack.push((l, a)),
                (None, Some(b)) => stack.push((r, b)),
                (None, None) => {}
            }
        }
        best
    }

    /// The nearest item to point `p` no farther than `max`: `dist` gives an item's distance from
    /// `p` (`None`: not a candidate). Equal distances go to the lowest item. Boxes are entered
    /// nearest first, and one farther than the best so far is skipped.
    pub fn closest(&self, p: Vec3, max: f64, mut dist: impl FnMut(u32) -> Option<f64>) -> Option<(f64, u32)> {
        if !p.is_finite() || !(max >= 0.0) {
            return None;
        }
        let mut best: Option<(f64, u32)> = None;
        let root = self.nodes.first().map(|n| box_distance(p, &n.bounds)).filter(|d| *d <= max)?;
        let mut stack = vec![(0usize, root)];
        while let Some((n, d0)) = stack.pop() {
            if d0 > max || best.is_some_and(|(bd, _)| d0 > bd) {
                continue;
            }
            let Some(node) = self.nodes.get(n) else { continue };
            if node.count > 0 {
                let (a, b) = (node.first as usize, node.first as usize + node.count as usize);
                for &i in self.order.get(a..b).unwrap_or(&[]) {
                    if let Some(d) = dist(i).filter(|d| *d <= max)
                        && best.is_none_or(|(bd, bi)| d < bd || (d == bd && i < bi))
                    {
                        best = Some((d, i));
                    }
                }
                continue;
            }
            let (l, r) = (node.first as usize, node.first as usize + 1);
            let dl = self.nodes.get(l).map(|c| box_distance(p, &c.bounds));
            let dr = self.nodes.get(r).map(|c| box_distance(p, &c.bounds));
            // The nearer child is popped first.
            match (dl, dr) {
                (Some(a), Some(b)) if a <= b => stack.extend([(r, b), (l, a)]),
                (Some(a), Some(b)) => stack.extend([(l, a), (r, b)]),
                (Some(a), None) => stack.push((l, a)),
                (None, Some(b)) => stack.push((r, b)),
                (None, None) => {}
            }
        }
        best
    }

    /// Whether `test` holds for any item whose box overlaps `b`; stops at the first that does.
    pub fn any_overlapping(&self, b: &Aabb3, mut test: impl FnMut(u32) -> bool) -> bool {
        if b.is_empty() || !finite(b) {
            return false;
        }
        let mut stack = vec![0usize];
        while let Some(n) = stack.pop() {
            let Some(node) = self.nodes.get(n) else { continue };
            if !node.bounds.overlaps(b) {
                continue;
            }
            if node.count > 0 {
                let (a, z) = (node.first as usize, node.first as usize + node.count as usize);
                if self.order.get(a..z).unwrap_or(&[]).iter().any(|&i| test(i)) {
                    return true;
                }
                continue;
            }
            stack.extend([node.first as usize, node.first as usize + 1]);
        }
        false
    }
}

fn finite(b: &Aabb3) -> bool {
    b.min.is_finite() && b.max.is_finite()
}

/// How far point `p` is from box `b`: 0 inside it.
fn box_distance(p: Vec3, b: &Aabb3) -> f64 {
    let gap = |v: f64, lo: f64, hi: f64| (lo - v).max(v - hi).max(0.0);
    Vec3::new(gap(p.x, b.min.x, b.max.x), gap(p.y, b.min.y, b.max.y), gap(p.z, b.min.z, b.max.z)).len()
}

/// Where the ray from `o` along `d` (`inv` = 1 / `d` per axis) enters box `b`, from 0 on; `None`
/// when it misses or the box lies behind.
fn ray_box(o: Vec3, d: Vec3, inv: Vec3, b: &Aabb3) -> Option<f64> {
    let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
    for (o, d, inv, lo, hi) in [(o.x, d.x, inv.x, b.min.x, b.max.x), (o.y, d.y, inv.y, b.min.y, b.max.y), (o.z, d.z, inv.z, b.min.z, b.max.z)] {
        if d == 0.0 || !inv.is_finite() {
            if o < lo || o > hi {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo - o) * inv, (hi - o) * inv);
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        t0 = t0.max(a);
        t1 = t1.min(b);
        if t0 > t1 {
            return None;
        }
    }
    (t0 <= t1).then_some(t0)
}

/// A mesh's triangles in a hierarchy, for picking: the nearest triangle along a ray. Built from
/// one mesh and answers only for it.
#[derive(Clone, Debug, Default)]
pub struct MeshIndex {
    triangles: Bvh,
    triangle_count: usize,
}

fn link(n: &Node) -> [u8; 8] {
    (u64::from(n.count) << 32 | u64::from(n.first)).to_le_bytes()
}

/// A node's bytes: its box, then `first` and `count`.
const NODE_BYTES: usize = 56;

impl MeshIndex {
    /// Append the index as bytes, for [`MeshIndex::from_bytes`]: on a big mesh, much less work than
    /// building it again. Not a file format.
    pub fn write(&self, out: &mut Vec<u8>) {
        let Bvh { nodes, order } = &self.triangles;
        for n in [self.triangle_count, nodes.len()] {
            out.extend_from_slice(&(n as u64).to_le_bytes());
        }
        out.reserve(nodes.len() * NODE_BYTES + order.len() * 4);
        for n in nodes {
            let (a, b) = (n.bounds.min, n.bounds.max);
            let mut bytes = [0; NODE_BYTES];
            let (corners, links) = bytes.as_chunks_mut::<8>();
            for (to, v) in corners.iter_mut().zip([a.x, a.y, a.z, b.x, b.y, b.z].map(f64::to_le_bytes).into_iter().chain([link(n)])) {
                *to = v;
            }
            debug_assert!(links.is_empty());
            out.extend_from_slice(&bytes);
        }
        for i in order {
            out.extend_from_slice(&i.to_le_bytes());
        }
    }

    /// The index [`MeshIndex::write`] wrote; none for bytes it can't have written.
    pub fn from_bytes(bytes: &[u8]) -> Option<MeshIndex> {
        let (triangle_count, bytes) = bytes.split_first_chunk::<8>()?;
        let (node_count, bytes) = bytes.split_first_chunk::<8>()?;
        let node_count = usize::try_from(u64::from_le_bytes(*node_count)).ok()?;
        let (table, order) = bytes.split_at_checked(node_count.checked_mul(NODE_BYTES)?)?;
        let mut nodes = Vec::with_capacity(node_count);
        for (at, record) in table.as_chunks::<NODE_BYTES>().0.iter().enumerate() {
            let [min_x, min_y, min_z, max_x, max_y, max_z, link] = record.as_chunks::<8>().0 else { return None };
            let vec = |x, y, z| Vec3::new(f64::from_le_bytes(x), f64::from_le_bytes(y), f64::from_le_bytes(z));
            let bounds = Aabb3 { min: vec(*min_x, *min_y, *min_z), max: vec(*max_x, *max_y, *max_z) };
            let link = u64::from_le_bytes(*link);
            let (first, count) = (link as u32, (link >> 32) as u32);
            // Children come after their parent, or a walk down the tree might never end.
            if count == 0 && first as usize <= at {
                return None;
            }
            nodes.push(Node { bounds, first, count });
        }
        let (order, rest) = order.as_chunks::<4>();
        let order = order.iter().map(|b| u32::from_le_bytes(*b)).collect();
        let triangle_count = usize::try_from(u64::from_le_bytes(*triangle_count)).ok()?;
        rest.is_empty().then_some(MeshIndex { triangles: Bvh { nodes, order }, triangle_count })
    }

    pub fn new(mesh: &Mesh) -> MeshIndex {
        let boxes: Vec<Aabb3> = mesh
            .triangles
            .iter()
            .map(|t| {
                let mut b: Aabb3 = t.iter().map(|&p| Vec3::from(p)).collect();
                if !b.is_empty() {
                    // Flat boxes (a triangle square to an axis) are grown a little, so a ray
                    // through them is never lost to rounding in the box test.
                    let scale = [b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z].iter().fold(1.0f64, |m, v| m.max(v.abs()));
                    let e = scale * 1e-9;
                    b.min -= Vec3::new(e, e, e);
                    b.max += Vec3::new(e, e, e);
                }
                b
            })
            .collect();
        MeshIndex { triangles: Bvh::new(&boxes), triangle_count: mesh.triangles.len() }
    }

    /// [`Mesh::ray_hit`] through the index: the same answer, including which triangle wins a
    /// tie. For a mesh other than the one indexed, the plain scan answers.
    pub fn ray_hit(&self, mesh: &Mesh, origin: Vec3, dir: Vec3) -> Option<RayHit> {
        if mesh.triangles.len() != self.triangle_count {
            return mesh.ray_hit(origin, dir);
        }
        let frame = crate::ray::RayFrame::new(origin, dir)?;
        self.triangles.nearest(origin, dir, |i| mesh.triangles.get(i as usize).and_then(|t| frame.hit(t.map(Vec3::from)))).map(|(t, i)| RayHit {
            t,
            point: origin + dir * t,
            triangle: i as usize,
        })
    }

    /// The point of `mesh` nearest `p`, no farther than `max`, among the triangles `keep` takes:
    /// the point and its triangle. In the mesh's own coordinates. For a mesh other than the one
    /// indexed, a plain scan answers.
    pub fn closest_point(&self, mesh: &Mesh, p: Vec3, max: f64, keep: impl Fn(usize) -> bool) -> Option<(Vec3, usize)> {
        let near = |i: u32| {
            let t = mesh.triangles.get(i as usize).filter(|_| keep(i as usize))?;
            let [a, b, c] = t.map(Vec3::from);
            let q = crate::closest_point_triangle(p, a, b, c);
            q.is_finite().then(|| q.dist(p))
        };
        let (_, i) = if mesh.triangles.len() == self.triangle_count {
            self.triangles.closest(p, max, near)?
        } else {
            if !p.is_finite() || !(max >= 0.0) {
                return None;
            }
            (0..mesh.triangles.len().min(u32::MAX as usize) as u32)
                .filter_map(|i| near(i).filter(|d| *d <= max).map(|d| (d, i)))
                .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)))?
        };
        let [a, b, c] = mesh.triangles.get(i as usize)?.map(Vec3::from);
        Some((crate::closest_point_triangle(p, a, b, c), i as usize))
    }

    /// Whether any triangle of `mesh`, placed in the scene by `xf` (`inv` its inverse), comes
    /// closer than `r` to the scene segment `p q`. The distance is measured in the scene, so a
    /// stretched model is measured as it is drawn; the index is only asked for the triangles
    /// whose boxes meet the segment's, mapped back into the mesh's coordinates.
    pub fn near_segment(&self, mesh: &Mesh, xf: &Affine3, inv: &Affine3, p: Vec3, q: Vec3, r: f64) -> bool {
        if !(p.is_finite() && q.is_finite() && r.is_finite()) {
            return false;
        }
        let near =
            |i: u32| mesh.triangles.get(i as usize).is_some_and(|t| crate::segment_triangle_distance(p, q, t.map(|c| xf.point(Vec3::from(c)))) < r);
        if mesh.triangles.len() != self.triangle_count {
            return (0..mesh.triangles.len().min(u32::MAX as usize) as u32).any(near);
        }
        let g = Vec3::new(r, r, r);
        let (lo, hi) = (p.min(q) - g, p.max(q) + g);
        let local: Aabb3 = (0..8)
            .map(|k| {
                inv.point(Vec3::new(if k & 1 == 0 { lo.x } else { hi.x }, if k & 2 == 0 { lo.y } else { hi.y }, if k & 4 == 0 { lo.z } else { hi.z }))
            })
            .collect();
        self.triangles.any_overlapping(&local, near)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cube;

    #[test]
    fn an_index_reads_back_and_a_broken_one_is_refused() {
        let mesh = Mesh::new((0..100).map(|i| [[i as f32, 0.0, 0.0], [i as f32, 1.0, 0.0], [i as f32 + 0.5, 0.0, 1.0]]).collect());
        let index = MeshIndex::new(&mesh);
        let mut bytes = Vec::new();
        index.write(&mut bytes);
        let read = MeshIndex::from_bytes(&bytes).unwrap();
        assert_eq!(format!("{read:?}"), format!("{index:?}"));
        for cut in [0, 7, 15, 16, 60, bytes.len() - 1] {
            assert!(MeshIndex::from_bytes(&bytes[..cut]).is_none(), "{cut}");
        }
        // The root its own child: a walk would never end.
        let mut looped = bytes.clone();
        looped[16 + 48..16 + 56].fill(0);
        assert!(MeshIndex::from_bytes(&looped).is_none());
        let mut huge = bytes;
        huge[8..16].fill(0xFF);
        assert!(MeshIndex::from_bytes(&huge).is_none());
    }

    #[test]
    fn index_answers_as_the_scan_does() {
        // A row of cubes, so the hierarchy has several levels.
        let mut tris = Vec::new();
        for k in 0..20 {
            let off = k as f32 * 15.0;
            tris.extend(cube(10.0).triangles.iter().map(|t| t.map(|[x, y, z]| [x + off, y, z])));
        }
        let mesh = Mesh::new(tris);
        let index = MeshIndex::new(&mesh);
        for i in 0..200 {
            let x = f64::from(i) * 1.6 - 5.0;
            for (o, d) in [
                (Vec3::new(x, 5.0, 50.0), -Vec3::Z),
                (Vec3::new(x, -50.0, 5.0), Vec3::Y),
                (Vec3::new(-20.0, 5.0, 5.0), Vec3::new(1.0, 0.0, 0.01 * f64::from(i)).normalized().unwrap()),
            ] {
                assert_eq!(index.ray_hit(&mesh, o, d), mesh.ray_hit(o, d), "{o:?} {d:?}");
            }
        }
        assert!(index.ray_hit(&mesh, Vec3::new(f64::NAN, 0.0, 0.0), Vec3::Z).is_none());
        assert!(index.ray_hit(&mesh, Vec3::ZERO, Vec3::ZERO).is_none());
    }

    #[test]
    fn near_segment_answers_as_the_scan_does() {
        let mut tris = Vec::new();
        for k in 0..20 {
            let off = k as f32 * 15.0;
            tris.extend(cube(10.0).triangles.iter().map(|t| t.map(|[x, y, z]| [x + off, y, z])));
        }
        let mesh = Mesh::new(tris);
        let index = MeshIndex::new(&mesh);
        // Turned and stretched: the box mapped back into the mesh must still find every triangle.
        let xf = Affine3::rotation_xyz(Vec3::new(20.0, -35.0, 50.0)).then(&Affine3::scale(Vec3::new(1.0, 2.5, 0.5)));
        let inv = xf.inverse().unwrap();
        let mut hits = 0;
        for i in 0..300 {
            let x = f64::from(i) * 1.1 - 20.0;
            let (p, q) = (Vec3::new(x, -40.0 + f64::from(i % 7) * 9.0, 30.0), Vec3::new(x * 0.7, 10.0, -30.0 + f64::from(i % 5) * 6.0));
            for r in [0.0, 0.5, 3.0] {
                let scan = mesh.triangles.iter().any(|t| crate::segment_triangle_distance(p, q, t.map(|c| xf.point(Vec3::from(c)))) < r);
                assert_eq!(index.near_segment(&mesh, &xf, &inv, p, q, r), scan, "{p:?} {q:?} {r}");
                hits += usize::from(scan);
            }
        }
        assert!(hits > 20 && hits < 850, "the cases should go both ways: {hits}");
        assert!(!index.near_segment(&mesh, &xf, &inv, Vec3::new(f64::NAN, 0.0, 0.0), Vec3::ZERO, 1.0));
    }

    #[test]
    fn closest_point_answers_as_the_scan_does() {
        let mut tris = Vec::new();
        for k in 0..20 {
            let off = k as f32 * 15.0;
            tris.extend(cube(10.0).triangles.iter().map(|t| t.map(|[x, y, z]| [x + off, y, z])));
        }
        let mesh = Mesh::new(tris);
        let index = MeshIndex::new(&mesh);
        let scan = |p: Vec3, max: f64, keep: &dyn Fn(usize) -> bool| {
            mesh.triangles
                .iter()
                .enumerate()
                .filter(|(i, _)| keep(*i))
                .map(|(i, t)| {
                    let [a, b, c] = t.map(Vec3::from);
                    (crate::closest_point_triangle(p, a, b, c).dist(p), i)
                })
                .filter(|(d, _)| *d <= max)
                .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)))
                .map(|(_, i)| i)
        };
        let mut found = 0;
        for i in 0..300 {
            let p = Vec3::new(f64::from(i) * 1.03 - 10.0, f64::from(i % 13) * 1.7 - 6.0, f64::from(i % 7) * 2.9 - 5.0);
            for max in [0.5, 3.0, 50.0] {
                let odd = |t: usize| t % 2 == 1;
                for keep in [&(|_: usize| true) as &dyn Fn(usize) -> bool, &odd] {
                    let got = index.closest_point(&mesh, p, max, keep);
                    assert_eq!(got.map(|(_, t)| t), scan(p, max, keep), "{p:?} {max}");
                    if let Some((q, t)) = got {
                        let [a, b, c] = mesh.triangles[t].map(Vec3::from);
                        assert_eq!(q, crate::closest_point_triangle(p, a, b, c));
                        found += 1;
                    }
                }
            }
        }
        assert!(found > 300 && found < 1800, "the cases should go both ways: {found}");
        // Inside a cube, a face is still found; past `max`, none.
        let inside = index.closest_point(&mesh, Vec3::new(5.0, 5.0, 2.0), 3.0, |_| true).unwrap();
        assert_eq!(inside.0, Vec3::new(5.0, 5.0, 0.0));
        assert!(index.closest_point(&mesh, Vec3::new(5.0, 5.0, 2.0), 1.0, |_| true).is_none());
        assert!(index.closest_point(&mesh, Vec3::new(f64::NAN, 0.0, 0.0), 10.0, |_| true).is_none());
        assert!(index.closest_point(&mesh, Vec3::ZERO, f64::NAN, |_| true).is_none());
    }

    #[test]
    fn empty_and_junk_meshes_have_no_hits() {
        let empty = Mesh::default();
        assert!(MeshIndex::new(&empty).ray_hit(&empty, Vec3::ZERO, Vec3::Z).is_none());
        let junk = Mesh::new(vec![[[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]; 10]);
        assert!(MeshIndex::new(&junk).ray_hit(&junk, Vec3::new(0.2, 0.2, 5.0), -Vec3::Z).is_none());
    }
}
