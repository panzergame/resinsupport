use serde_json::{Value, json};

use crate::{EngineError, Session, commands, label_sites, label_triangles, route};
use resin_geom::Vec3;
use resin_slice::{FileFormat, Slicing, SlicingOverride, SolidKind};

fn write_cube_stl(dir: &std::path::Path) -> std::path::PathBuf {
    let s = |x: f32| x * 10.0;
    let v = |x: f32, y: f32, z: f32| format!("vertex {} {} {}", s(x), s(y), s(z));
    let quads = [
        [(0., 0., 0.), (0., 1., 0.), (1., 1., 0.), (1., 0., 0.)],
        [(0., 0., 1.), (1., 0., 1.), (1., 1., 1.), (0., 1., 1.)],
        [(0., 0., 0.), (1., 0., 0.), (1., 0., 1.), (0., 0., 1.)],
        [(0., 1., 0.), (0., 1., 1.), (1., 1., 1.), (1., 1., 0.)],
        [(0., 0., 0.), (0., 0., 1.), (0., 1., 1.), (0., 1., 0.)],
        [(1., 0., 0.), (1., 1., 0.), (1., 1., 1.), (1., 0., 1.)],
    ];
    let mut text = String::from("solid cube\n");
    for [a, b, c, d] in quads {
        for [p, q, r] in [[a, b, c], [a, c, d]] {
            text += &format!("facet normal 0 0 0\nouter loop\n{}\n{}\n{}\nendloop\nendfacet\n", v(p.0, p.1, p.2), v(q.0, q.1, q.2), v(r.0, r.1, r.2));
        }
    }
    text += "endsolid cube\n";
    let path = dir.join("cube.stl");
    std::fs::write(&path, text).unwrap();
    path
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("resin-engine-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn import_measures_and_frames_the_model() {
    let dir = temp_dir("import");
    let path = write_cube_stl(&dir);
    let mut s = Session::new();
    let r = s.execute("file.import_stl", &json!({ "path": path })).unwrap();
    assert_eq!(r["triangles"], 12);
    assert_eq!(r["name"], "cube");
    let m = &s.scene.models()[0];
    assert!((m.mesh.signed_volume() - 1000.0).abs() < 1e-6);
    assert_eq!(s.camera.target, m.bounds.center());

    let list = s.execute("model.list", &json!({})).unwrap();
    assert_eq!(list["models"].as_array().map(Vec::len), Some(1));
    let id = r["id"].clone();
    s.execute("model.delete", &json!({ "id": id })).unwrap();
    assert!(s.scene.models().is_empty());
    assert!(matches!(s.execute("model.delete", &json!({ "id": id })), Err(EngineError::BadParams(_))));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_failed_import_leaves_the_session_unchanged() {
    let mut s = Session::new();
    let cam = s.camera;
    assert!(s.execute("file.import_stl", &json!({ "path": "/definitely/not/here.stl" })).is_err());
    assert!(s.scene.models().is_empty());
    assert_eq!(s.camera, cam);
}

/// The default plate's footprint, Elegoo Saturn 2 sized.
fn plate_of(s: &Session) -> resin_geom::Rect {
    let p = &s.print_config().printer;
    resin_geom::Rect::centred(p.display_x, p.display_y)
}

fn footprint_of(s: &Session, id: u64) -> resin_geom::Rect {
    let b = s.scene.model(id).unwrap().bounds;
    resin_geom::Rect { min: [b.min.x, b.min.y], max: [b.max.x, b.max.y] }
}

fn on(r: &resin_geom::Rect, plate: &resin_geom::Rect) -> bool {
    r.min[0] >= plate.min[0] && r.min[1] >= plate.min[1] && r.max[0] <= plate.max[0] && r.max[1] <= plate.max[1]
}

#[test]
fn imports_are_arranged_on_the_plate_apart_and_put_down() {
    let dir = temp_dir("import-arranged");
    let path = write_cube_stl(&dir);
    let mut s = Session::new();
    let mut ids = Vec::new();
    for lifted in [false, false, true] {
        let r = s.execute("file.import_stl", &json!({ "path": path, "arrange": true, "lifted": lifted })).unwrap();
        assert_eq!(r["on_plate"], true);
        ids.push(r["id"].as_u64().unwrap());
    }
    let first = s.scene.model(ids[0]).unwrap().bounds;
    assert!(first.center().x.abs() < 1e-6 && first.center().y.abs() < 1e-6, "the first on the plate's centre: {first:?}");
    let plate = plate_of(&s);
    for (k, id) in ids.iter().enumerate() {
        let (m, f) = (s.scene.model(*id).unwrap(), footprint_of(&s, *id));
        assert!(on(&f, &plate), "{f:?} on the plate");
        let want = if m.lifted { s.scene.lift_height() } else { 0.0 };
        assert!((m.bounds.min.z - want).abs() < 1e-6, "model {id} put down at {want}: {:?}", m.bounds);
        for o in &ids[..k] {
            let g = footprint_of(&s, *o);
            assert!(f.min[0] >= g.max[0] || g.min[0] >= f.max[0] || f.min[1] >= g.max[1] || g.min[1] >= f.max[1], "{f:?} apart from {g:?}");
        }
    }
    // Arranging is part of the import: one undo step takes the model away.
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.scene.models().len(), 2);

    // Without `arrange`, the file's coordinates are kept.
    let r = s.execute("file.import_stl", &json!({ "path": path })).unwrap();
    assert!(r.get("on_plate").is_none());
    let b = s.scene.model(r["id"].as_u64().unwrap()).unwrap().bounds;
    assert_eq!((b.min, b.max), (Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0)));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn arranging_lays_a_long_side_along_the_plate_unless_supported() {
    let mut s = Session::new();
    let long = s.scene.add("long".into(), boxes(&[([100.0, 50.0, 7.0], [110.0, 110.0, 12.0])]));
    let r = s.execute("model.arrange", &json!({})).unwrap();
    assert_eq!(r["beside"], json!([]));
    let m = s.scene.model(long).unwrap();
    assert_eq!(m.placement.rotation.z.abs(), 90.0);
    let (b, size) = (m.bounds, m.bounds.size());
    assert!((size.x - 60.0).abs() < 1e-6 && (size.y - 10.0).abs() < 1e-6, "turned: {b:?}");
    assert!(b.center().x.abs() < 1e-6 && b.center().y.abs() < 1e-6 && b.min.z.abs() < 1e-6, "centred and put down: {b:?}");
    // Arranged already: a second run changes nothing and makes no step.
    let depth = s.undo_depth();
    s.execute("model.arrange", &json!({})).unwrap();
    assert_eq!(s.undo_depth(), depth);

    // Off-centre on its pivot and turned so the quarter turn back is the shorter one: the bounds
    // still land on the cell.
    let mut s = Session::new();
    let l = s.scene.add("l".into(), boxes(&[([0.0, 0.0, 0.0], [30.0, 10.0, 5.0]), ([0.0, 0.0, 0.0], [10.0, 60.0, 5.0])]));
    s.execute("model.rotate", &json!({ "ids": [l], "degrees": [0, 0, 30] })).unwrap();
    s.execute("model.arrange", &json!({})).unwrap();
    let m = s.scene.model(l).unwrap();
    assert!((m.placement.rotation.z - -60.0).abs() < 1e-9, "{:?}", m.placement);
    let c = m.bounds.center();
    assert!(c.x.abs() < 1e-6 && c.y.abs() < 1e-6, "on the cell: {:?}", m.bounds);

    let mut s = Session::new();
    let held = s.scene.add("held".into(), boxes(&[([0.0, 0.0, 7.0], [10.0, 60.0, 12.0])]));
    s.execute("support.add", &json!({ "model": held, "point": [5, 30, 7] })).unwrap();
    s.execute("model.arrange", &json!({ "ids": [held] })).unwrap();
    let m = s.scene.model(held).unwrap();
    assert_eq!(m.placement.rotation.z, 0.0, "a model with supports is only moved");
    assert!(on(&footprint_of(&s, held), &plate_of(&s)));
}

/// Two 90 × 47 mm models imported one after the other on the 219 × 123 mm plate: the second fits
/// only turned, beside the first.
#[test]
fn a_model_that_fits_only_turned_is_turned_beside_the_first() {
    let mut s = Session::new();
    let first = s.scene.add("first".into(), boxes(&[([0.0, 0.0, 0.0], [90.0, 47.0, 70.0])]));
    s.execute("model.arrange", &json!({ "ids": [first] })).unwrap();
    let second = s.scene.add("second".into(), boxes(&[([0.0, 0.0, 0.0], [90.0, 47.0, 70.0])]));
    let r = s.execute("model.arrange", &json!({ "ids": [second] })).unwrap();
    assert_eq!(r["beside"], json!([]));
    let (a, b) = (footprint_of(&s, first), footprint_of(&s, second));
    assert_eq!(s.scene.model(second).unwrap().placement.rotation.z.abs(), 90.0);
    assert!(on(&b, &plate_of(&s)), "{b:?}");
    assert!(b.min[0] >= a.max[0] || a.min[0] >= b.max[0], "beside the first: {a:?} {b:?}");
}

#[test]
fn a_model_too_big_for_the_plate_goes_beside_it() {
    let mut s = Session::new();
    let small = s.scene.add("small".into(), boxes(&[([0.0, 0.0, 0.0], [10.0, 10.0, 10.0])]));
    let big = s.scene.add("big".into(), boxes(&[([0.0, 0.0, 0.0], [300.0, 20.0, 10.0])]));
    let r = s.execute("model.arrange", &json!({})).unwrap();
    assert_eq!(r["beside"], json!([big]));
    let plate = plate_of(&s);
    assert!(footprint_of(&s, big).min[0] > plate.max[0], "right of the plate");
    assert!(on(&footprint_of(&s, small), &plate));
    assert!(matches!(s.execute("model.arrange", &json!({ "ids": [999] })), Err(EngineError::BadParams(_))));
}

#[test]
fn view_commands() {
    let mut s = Session::new();
    s.execute("view.standard", &json!({ "view": "top" })).unwrap();
    assert!(s.camera.pitch > 1.5);
    s.execute("view.projection", &json!({ "mode": "toggle" })).unwrap();
    assert!(s.camera.fov > 0.0);
    s.execute("view.projection", &json!({ "mode": "toggle" })).unwrap();
    assert_eq!(s.camera.fov, 0.0);
    s.execute("view.standard", &json!({ "view": "front" })).unwrap();
    s.execute("view.fit", &json!({ "aspect": 2.0 })).unwrap();
    assert!(s.camera.is_valid());
}

#[test]
fn supports_are_added_selected_and_deleted() {
    let dir = temp_dir("supports");
    let path = write_cube_stl(&dir);
    let mut s = Session::new();
    let model = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].clone();

    // A ray from below meets the cube's bottom face, as a click on it would.
    let (hit_model, hit) = s.scene.ray_hit(Vec3::new(5.0, 5.0, -50.0), Vec3::Z).unwrap();
    assert_eq!(json!(hit_model), model);
    let a = s.execute("support.add", &json!({ "model": model, "point": hit.point, "normal": [0, 0, -2] })).unwrap()["id"].clone();
    let b = s.execute("support.add", &json!({ "model": model, "point": [2, 2, 0] })).unwrap()["id"].clone();
    assert_eq!(s.scene.supports()[0].normal, -Vec3::Z);
    assert!(matches!(s.execute("support.add", &json!({ "model": model, "point": [50, 2, 0] })), Err(EngineError::BadParams(_))));
    assert!(matches!(s.execute("support.add", &json!({ "model": 99, "point": [2, 2, 0] })), Err(EngineError::BadParams(_))));

    // The tip sphere is nearer than the face it sits on.
    let (picked, t) = s.scene.support_hit(Vec3::new(5.0, 5.0, -50.0), Vec3::Z, |_| 0.25).unwrap();
    assert_eq!(json!(picked), a);
    assert!(t < hit.t);

    s.execute("support.select", &json!({ "ids": [a] })).unwrap();
    s.execute("support.select", &json!({ "ids": [b], "mode": "toggle" })).unwrap();
    assert_eq!(s.scene.selected.len(), 2);
    s.execute("support.select", &json!({ "ids": [a], "mode": "toggle" })).unwrap();
    assert!(matches!(s.execute("support.select", &json!({ "ids": [a, 99] })), Err(EngineError::BadParams(_))));
    assert_eq!(json!(s.scene.selected), json!([b]));

    let removed = s.execute("support.delete", &json!({})).unwrap();
    assert_eq!(removed["removed"], json!([b]));
    assert!(s.scene.selected.is_empty());
    assert_eq!(s.execute("support.list", &json!({})).unwrap()["supports"].as_array().map(Vec::len), Some(1));
    assert_eq!(s.execute("support.delete", &json!({})).unwrap()["removed"], json!([]));

    // A model's supports go with it.
    s.execute("support.select", &json!({ "ids": [a] })).unwrap();
    s.execute("model.delete", &json!({ "id": model })).unwrap();
    assert!(s.scene.supports().is_empty() && s.scene.selected.is_empty());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_tip_moves_on_the_surface_and_keeps_its_pillar_and_branches() {
    let (mut s, wall, high, a_id, a, b) = branch_scene();
    let p = s.support_settings().current();
    s.execute("support.place_joints", &json!({ "joints": [{ "support": a, "joint": 0, "position": [6, 10, 4] }] })).unwrap();
    let depth = s.undo_depth();
    let before = s.scene.clone();

    // Onto the other model: the tip follows it, the placed head stays, the branch stays.
    s.execute("support.move_tip", &json!({ "support": a, "model": high, "point": [10, 5, 12], "normal": [0, 0, -3] })).unwrap();
    let t = &s.scene.supports()[0];
    assert_eq!((t.model, t.tip, t.normal, t.corners.clone()), (high, Vec3::new(10.0, 5.0, 12.0), -Vec3::Z, Some(vec![Vec3::new(6.0, 10.0, 4.0)])));
    assert_eq!(s.scene.supports()[1].parent, Some(a_id));
    assert_eq!(s.undo_depth(), depth + 1);
    // Where it is already: no step.
    s.execute("support.move_tip", &json!({ "support": a, "model": high, "point": [10, 5, 12] })).unwrap();
    assert_eq!(s.undo_depth(), depth + 1);
    // It is carried with the model it now sits on.
    s.execute("model.move", &json!({ "ids": [high], "by": [1, 0, 0] })).unwrap();
    assert_eq!(s.scene.supports()[0].tip, Vec3::new(11.0, 5.0, 12.0));
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.scene.supports(), before.supports());

    // A branch's tip moves too, still running to its parent's head.
    s.execute("support.move_tip", &json!({ "support": b, "model": high, "point": [12, 15, 12] })).unwrap();
    let branch = crate::route(&s.scene, &s.scene.supports()[1], &p);
    assert_eq!((branch.contact, branch.head), (Vec3::new(12.0, 15.0, 12.0), Vec3::new(6.0, 10.0, 4.0)));

    for bad in [
        json!({ "support": 99, "model": wall, "point": [4, 10, 6.5] }),
        json!({ "support": a, "model": wall, "point": [40, 10, 6.5] }),
        json!({ "support": a, "model": 99, "point": [4, 10, 6.5] }),
        json!({ "support": a, "model": wall, "point": [4, 10, 6.5], "normal": [0, 0, 0] }),
        json!({ "model": wall, "point": [4, 10, 6.5] }),
    ] {
        assert!(matches!(s.execute("support.move_tip", &bad), Err(EngineError::BadParams(_))), "{bad}");
    }
}

/// A line between two supports with pillars of their own: runs of `per_pillar` new tips, each run's
/// middle tip a new support and the others its branches, all in one step. Between two tips of
/// one pillar: branches of it. To a surface: a new support there first. Points over a gap are
/// skipped, and no run reaches across it. Both ends are on one model, and the points land on it
/// alone.
#[test]
fn a_line_of_tips_between_two_tips() {
    let mut s = Session::new();
    // One model of two plates facing down, with a gap between them.
    let plates = s.scene.add("plates".into(), boxes(&[([0.0, 0.0, 10.0], [20.0, 20.0, 11.0]), ([30.0, 0.0, 10.0], [50.0, 20.0, 11.0])]));
    let add = |s: &mut Session, model: u64, x: f64, y: f64, parent: Option<u64>| {
        s.execute("support.add", &json!({ "model": model, "point": [x, y, 10], "parent": parent })).unwrap()["id"].as_u64().unwrap()
    };
    let a = add(&mut s, plates, 1.0, 10.0, None);
    let b = add(&mut s, plates, 19.0, 10.0, None);
    let depth = s.undo_depth();
    let before = s.scene.clone();

    // 18 mm in gaps of at most 2: 8 points between, runs of 3, 3 and 2.
    let r = s.execute("support.add_line", &json!({ "from": a, "to": b, "spacing": 2, "per_pillar": 3 })).unwrap();
    assert_eq!((r["ids"].as_array().map(Vec::len), r["skipped"].as_u64()), (Some(8), Some(0)), "{r}");
    assert_eq!(s.undo_depth(), depth + 1, "one line, one step");
    let new = &s.scene.supports()[2..];
    // Each run's middle tip first, as a parent comes before its branches.
    let xs: Vec<f64> = new.iter().map(|t| t.tip.x).collect();
    assert_eq!(xs, vec![5.0, 3.0, 7.0, 11.0, 9.0, 13.0, 17.0, 15.0]);
    let roots: Vec<f64> = new.iter().filter(|t| t.parent.is_none()).map(|t| t.tip.x).collect();
    assert_eq!(roots, vec![5.0, 11.0, 17.0]);
    for t in new {
        assert!((t.tip.z - 10.0).abs() < 1e-9 && t.normal == -Vec3::Z && t.model == plates, "{t:?}");
        if let Some(p) = t.parent {
            let root = s.scene.supports().iter().find(|r| r.id == p).unwrap();
            assert!(root.parent.is_none() && (root.tip.x - t.tip.x).abs() == 2.0, "{t:?} to {root:?}");
        }
    }
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.scene.supports(), before.supports());

    // Between two tips of one pillar: every new tip a branch of it.
    // Test change: c was 6 mm from a, at y 16 with a spacing of 2. a's head is 2 mm below its
    // contact, so a branch 6 mm off leans atan(6 / 2) = 71.6° from the normal, past the 60° normal
    // tilt, and the point 4 mm off (63.4°) would go to a pillar of its own. At 3 mm (56.3°), with a
    // spacing of 1, the line again makes two tips, both within it.
    let c = add(&mut s, plates, 1.0, 13.0, Some(a));
    let r = s.execute("support.add_line", &json!({ "from": c, "to": a, "spacing": 1 })).unwrap();
    let ids: Vec<u64> = r["ids"].as_array().unwrap().iter().filter_map(Value::as_u64).collect();
    assert_eq!(ids.len(), 2);
    assert!(s.scene.supports().iter().filter(|t| ids.contains(&t.id)).all(|t| t.parent == Some(a)));

    // To a surface: the line as between two pillars, then a new support there, the newest of all
    // so that the next line can start where this one ended.
    let r = s
        .execute("support.add_line", &json!({ "from": b, "to": { "model": plates, "point": [19, 2, 10], "normal": [0, 0, -1] }, "spacing": 4 }))
        .unwrap();
    let ids: Vec<u64> = r["ids"].as_array().unwrap().iter().filter_map(Value::as_u64).collect();
    assert_eq!(ids.len(), 2, "one tip between and the new support: {r}");
    let newest = s.scene.supports().iter().max_by_key(|t| t.id).unwrap();
    assert_eq!((Some(&newest.id), newest.tip, newest.parent), (ids.last(), Vec3::new(19.0, 2.0, 10.0), None));

    // Over the gap: the points there land nowhere and are skipped, another model filling the gap
    // being no surface for them; the others land on either plate.
    let bridge = s.scene.add("bridge".into(), boxes(&[([20.5, 0.0, 10.0], [29.5, 20.0, 11.0])]));
    let d = add(&mut s, plates, 39.0, 10.0, None);
    let r = s.execute("support.add_line", &json!({ "from": b, "to": d, "spacing": 2 })).unwrap();
    assert_eq!((r["ids"].as_array().map(Vec::len), r["skipped"].as_u64()), (Some(4), Some(5)), "{r}");
    // Across it, with tips on both sides: no run reaches over the gap.
    let r = s.execute("support.add_line", &json!({ "from": a, "to": d, "spacing": 2 })).unwrap();
    assert_eq!((r["ids"].as_array().map(Vec::len), r["skipped"].as_u64()), (Some(13), Some(5)), "{r}");
    let ids: Vec<u64> = r["ids"].as_array().unwrap().iter().filter_map(Value::as_u64).collect();
    for t in s.scene.supports().iter().filter(|t| ids.contains(&t.id)) {
        if let Some(p) = t.parent {
            let root = s.scene.supports().iter().find(|r| r.id == p).unwrap();
            assert!((root.tip.x - t.tip.x).abs() <= 2.0 + 1e-9 && root.model == t.model, "{t:?} to {root:?}");
        }
    }
    assert!(s.scene.supports().iter().all(|t| t.model == plates), "none on the bridge");

    // Never from one model to another, to a support or a surface on it.
    let e = add(&mut s, bridge, 25.0, 10.0, None);

    for bad in [
        json!({ "from": a, "to": a, "spacing": 2 }),
        json!({ "from": 99, "to": a, "spacing": 2 }),
        json!({ "from": a, "to": 99, "spacing": 2 }),
        json!({ "from": a, "to": b }),
        json!({ "from": a, "to": b, "spacing": 0 }),
        json!({ "from": a, "to": b, "spacing": -1 }),
        json!({ "from": a, "to": b, "spacing": 1e-6 }),
        json!({ "from": a, "to": b, "spacing": 2, "per_pillar": 0 }),
        json!({ "from": a, "to": "b", "spacing": 2 }),
        json!({ "from": a, "to": { "model": plates, "point": [90, 2, 10] }, "spacing": 2 }),
        json!({ "from": a, "to": e, "spacing": 2 }),
        json!({ "from": e, "to": a, "spacing": 2 }),
        json!({ "from": a, "to": { "model": bridge, "point": [25, 2, 10] }, "spacing": 2 }),
    ] {
        assert!(matches!(s.execute("support.add_line", &bad), Err(EngineError::BadParams(_))), "{bad}");
    }
}

/// The points between two tips on different faces are cast along the blended normal onto the
/// nearer face: through the solid over a convex edge, through the air into a concave corner.
#[test]
fn a_line_lands_on_the_faces_around_an_edge() {
    let cast = |s: &Session, m: u64, a: (Vec3, Vec3), b: (Vec3, Vec3)| crate::line_points(&s.scene, m, a, b, 2.0).unwrap();
    let mut s = Session::new();
    // A floating cube: from its bottom face to its +X side, the chord runs inside it.
    let cube = s.scene.add("cube".into(), boxes(&[([0.0, 0.0, 10.0], [10.0, 10.0, 20.0])]));
    let points = cast(&s, cube, (Vec3::new(5.0, 5.0, 10.0), -Vec3::Z), (Vec3::new(10.0, 5.0, 15.0), Vec3::X));
    assert_eq!(points.len(), 3);
    let hits: Vec<(Vec3, Vec3)> = points.iter().map(|p| p.hit.map(|(_, at, n)| (at, n)).unwrap()).collect();
    assert!((hits[0].0.z - 10.0).abs() < 1e-9 && hits[0].1 == -Vec3::Z, "{hits:?}");
    assert!((hits[1].0 - Vec3::new(10.0, 5.0, 10.0)).len() < 1e-6, "on the edge: {hits:?}");
    assert!((hits[2].0.x - 10.0).abs() < 1e-9 && hits[2].1 == Vec3::X, "{hits:?}");

    // A shelf on a wall: from under the shelf to the wall's face, the chord runs through the air.
    let mut s = Session::new();
    let shelf = s.scene.add("shelf".into(), boxes(&[([0.0, 0.0, 10.0], [10.0, 10.0, 12.0]), ([0.0, 0.0, 0.0], [2.0, 10.0, 10.0])]));
    let points = cast(&s, shelf, (Vec3::new(6.0, 5.0, 10.0), -Vec3::Z), (Vec3::new(2.0, 5.0, 6.0), Vec3::X));
    let hits: Vec<(Vec3, Vec3)> = points.iter().map(|p| p.hit.map(|(_, at, n)| (at, n)).unwrap()).collect();
    assert_eq!(hits.len(), 2);
    assert!((hits[0].0 - Vec3::new(4.0, 5.0, 10.0)).len() < 1e-6 && hits[0].1 == -Vec3::Z, "{hits:?}");
    assert!((hits[1].0 - Vec3::new(2.0, 5.0, 8.0)).len() < 1e-6 && hits[1].1 == Vec3::X, "{hits:?}");
}

#[test]
fn models_are_selected_moved_rotated_and_scaled() {
    let dir = temp_dir("transform");
    let path = write_cube_stl(&dir);
    let mut s = Session::new();
    let a = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].clone();
    let b = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].clone();
    let tip = s.execute("support.add", &json!({ "model": a, "point": [5, 5, 0] })).unwrap()["id"].clone();

    // Nothing selected, nothing to act on.
    assert!(matches!(s.execute("model.move", &json!({ "by": [1, 0, 0] })), Err(EngineError::BadParams(_))));
    s.execute("model.select", &json!({ "ids": [a] })).unwrap();
    assert_eq!(json!(s.scene.selected_models), json!([a]));
    assert!(matches!(s.execute("model.select", &json!({ "ids": [99] })), Err(EngineError::BadParams(_))));

    let rev = s.scene.revision();
    s.execute("model.move", &json!({ "by": [10, 0, 5] })).unwrap();
    assert!(s.scene.revision() > rev);
    let m = s.scene.models()[0].clone();
    assert_eq!((m.bounds.min, m.bounds.max), (Vec3::new(10.0, 0.0, 5.0), Vec3::new(20.0, 10.0, 15.0)));
    assert_eq!(s.scene.supports()[0].tip, Vec3::new(15.0, 5.0, 5.0));
    assert_eq!(s.scene.models()[1].bounds.min, Vec3::ZERO);
    // Picking follows the moved mesh.
    assert_eq!(json!(s.scene.ray_hit(Vec3::new(15.0, 5.0, -50.0), Vec3::Z).map(|h| h.0)), a);

    // A quarter turn about X keeps a cube's box and turns its tip's normal with it.
    s.execute("support.select", &json!({ "ids": [tip] })).unwrap();
    s.execute("model.rotate", &json!({ "degrees": [90, 0, 0] })).unwrap();
    let m = &s.scene.models()[0];
    assert!(m.bounds.min.dist(Vec3::new(10.0, 0.0, 5.0)) < 1e-4 && m.bounds.max.dist(Vec3::new(20.0, 10.0, 15.0)) < 1e-4);
    assert!(s.scene.supports()[0].normal.dist(Vec3::Y) < 1e-9);
    assert!((m.volume() - 1000.0).abs() < 1e-2);
    assert!(m.placement.rotation.dist(Vec3::new(90.0, 0.0, 0.0)) < 1e-9);

    // Along the model's own axes: turned a quarter about X, its Y is the scene's Z.
    s.execute("model.scale", &json!({ "factors": [2, 1, 0.5] })).unwrap();
    let size = s.scene.models()[0].bounds.size();
    assert!(size.dist(Vec3::new(20.0, 5.0, 10.0)) < 1e-4);
    assert!(s.scene.models()[0].scaled_size().dist(Vec3::new(20.0, 10.0, 5.0)) < 1e-4);
    assert!(s.scene.models()[0].bounds.center().dist(Vec3::new(15.0, 5.0, 10.0)) < 1e-4);
    s.execute("model.scale", &json!({ "factors": 0.5, "ids": [b] })).unwrap();
    assert!(s.scene.models()[1].bounds.size().dist(Vec3::new(5.0, 5.0, 5.0)) < 1e-4);

    let before = s.scene.models()[0].bounds;
    for bad in [json!({ "factors": 0 }), json!({ "factors": [1, -1, 1] }), json!({ "factors": 1e9 }), json!({ "factors": "2" })] {
        assert!(matches!(s.execute("model.scale", &bad), Err(EngineError::BadParams(_))), "{bad}");
    }
    assert!(matches!(s.execute("model.move", &json!({ "by": [1e300, 0, 0] })), Err(EngineError::BadParams(_))));
    assert_eq!(s.scene.models()[0].bounds, before);

    // Placing is absolute, measured from the import: the tip comes back where it was placed.
    s.execute("model.place", &json!({ "models": [{ "id": a, "position": [5, 5, 5], "rotation": [0, 0, 0], "scale": [1, 1, 1] }] })).unwrap();
    assert!(s.scene.models()[0].bounds.min.dist(Vec3::ZERO) < 1e-9);
    assert!(s.scene.supports()[0].tip.dist(Vec3::new(5.0, 5.0, 0.0)) < 1e-9);
    assert!(s.scene.supports()[0].normal.dist(-Vec3::Z) < 1e-9);
    // Picking goes through the placement: a stretched, turned model is hit where it is drawn.
    s.execute("model.place", &json!({ "models": [{ "id": a, "position": [100, 0, 5], "rotation": [0, 0, 45], "scale": [3, 1, 1] }] })).unwrap();
    let (hit, h) = s.scene.ray_hit(Vec3::new(100.0, 0.0, 50.0), -Vec3::Z).unwrap();
    assert_eq!(json!(hit), a);
    assert!((h.t - 40.0).abs() < 1e-6 && (h.point.z - 10.0).abs() < 1e-6);
    let m = s.scene.models()[0].clone();
    assert!((m.volume() - 3000.0).abs() < 1e-2);
    assert!(m.face_normal(h.triangle).is_some_and(|n| n.dist(Vec3::Z) < 1e-6));
    // A tip added to the placed model stays on it through the next placement.
    let t2 = s.execute("support.add", &json!({ "model": a, "point": h.point, "normal": [0, 0, 1] })).unwrap()["id"].clone();
    s.execute("model.move", &json!({ "ids": [a], "by": [0, 0, 7] })).unwrap();
    let tip2 = s.scene.supports().iter().find(|t| json!(t.id) == t2).unwrap().tip;
    assert!(tip2.dist(h.point + Vec3::new(0.0, 0.0, 7.0)) < 1e-6);
    for bad in [
        json!({ "models": [{ "id": a, "scale": [0, 1, 1] }] }),
        json!({ "models": [{ "id": 99 }] }),
        json!({ "models": [{ "id": a, "position": [2e6, 0, 0] }] }),
    ] {
        assert!(matches!(s.execute("model.place", &bad), Err(EngineError::BadParams(_))), "{bad}");
    }

    s.execute("model.delete", &json!({ "id": a })).unwrap();
    assert!(s.scene.selected_models.is_empty());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn commands_are_sorted_and_unique() {
    let ids: Vec<&str> = commands().iter().map(|c| c.id).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(ids, sorted);
    assert!(ids.iter().all(|id| id.chars().all(|c| c.is_ascii_lowercase() || c == '.' || c == '_') && id.contains('.')));
}

/// Every command, with junk parameters, returns (an error or a value) and never panics or
/// leaves the camera unusable.
#[test]
fn hostile_params_never_panic() {
    let junk: Vec<Value> = vec![
        Value::Null,
        json!({}),
        json!([]),
        json!("x"),
        json!(1e308),
        json!({ "path": 1, "id": -1, "view": [], "mode": {}, "direction": null, "degrees": "a", "aspect": -1e308, "fit": "yes" }),
        json!({ "path": "", "id": u64::MAX, "view": "nope", "mode": "nope", "direction": "nope", "degrees": 1e300, "aspect": 0 }),
        json!({ "path": "/", "view": "iso", "mode": "perspective", "direction": "up", "degrees": -360, "aspect": 1e-300 }),
        json!({ "model": "1", "point": "x", "normal": [1, 2], "ids": "all" }),
        json!({ "model": 1, "point": [1, null, 3], "normal": [[]], "ids": [-1, 1.5, "a"], "mode": "toggle" }),
        json!({ "model": u64::MAX, "point": [1e308, -1e308, 0], "normal": [0, 0, 0], "ids": [u64::MAX], "mode": 3 }),
        json!({ "by": [1e308, 1e308, 1e308], "degrees": [1e308, -1e308, 0], "factors": [0, 0, 0], "ids": [] }),
        json!({ "by": "x", "degrees": 90, "factors": -1, "ids": [1, 1] }),
        json!({ "by": [1, 2], "degrees": [null, 0, 0], "factors": 1e308, "ids": [0] }),
        json!({ "models": [{ "id": 1, "position": [1e308, 0, 0], "rotation": "x", "scale": [-1, 0, 1e308] }] }),
        json!({ "models": "all" }),
        json!({ "models": [null, 1, {}] }),
        json!({ "preset": "x", "active": 1, "tip": 1, "pillar": [], "pillar_base": "x", "raft": null }),
        json!({ "preset": "light", "tip": { "contact_diameter": 1e308, "contact_shape": 3, "nope": 1 }, "pillar": { "segments": -1 } }),
        json!({ "active": "heavy", "pillar": { "segments": 1e20, "diameter": null, "shape": "cube" }, "raft": { "enabled": "yes", "margin": -1 } }),
        json!({ "parts": "all", "ids": null }),
        json!({ "joints": [{ "support": 1, "joint": 0, "position": [0, 0, -1] }, { "support": 1, "joint": u64::MAX, "position": [0, 0, 1e308] }] }),
        json!({ "joints": [{ "support": "1", "joint": -1, "position": "x" }, null], "ids": [u64::MAX] }),
        json!({ "joints": {}, "ids": [-1] }),
        json!({ "parts": [{ "support": 1, "joint": 0, "segment": 1 }, { "support": -1, "joint": 1e300 }, null], "mode": "add" }),
        json!({ "parts": [{ "support": u64::MAX, "segment": u64::MAX }, { "joint": 0 }], "ids": [1] }),
        json!({ "lifted": "yes", "height": -1, "models": [{ "id": 1, "lifted": 1 }] }),
        json!({ "lifted": true, "height": 1e308, "ids": [u64::MAX], "path": "/", "fit": false }),
        json!({ "arrange": "yes", "ids": [1, 1, 2] }),
        json!({ "ids": [1], "count": u64::MAX }),
        json!({ "ids": [1, 1], "count": 1.5, "rearrange": "yes" }),
        json!({ "count": -1, "rearrange": true }),
        json!({ "tip": { "length": [], "penetration": {} }, "pillar_base": { "diameter": 0, "height": 1e-300 }, "raft": { "edge_angle": "45" } }),
        json!({ "printer": { "name": 1, "resolution_x": 1e308, "display_x": -1, "mirror_x": "yes" }, "layers": [], "slicing": "aa" }),
        json!({ "printer": { "resolution_x": u64::MAX, "resolution_y": 0.5, "display_y": 1e-300 }, "exposure": { "power": 256, "normal": null } }),
        json!({ "layers": { "height": 1e-300, "bottom_count": u64::MAX, "transition_count": -1 }, "motion": { "lift_speed_slow": 1e308 } }),
        json!({ "motion": { "dynamic_lift": "yes", "lift_area_small": 1e308, "lift_area_large": -1e308, "lift_distance_slow_small": null } }),
        json!({ "motion": { "dynamic_lift": true, "lift_area_small": 1e6, "lift_area_large": 0, "lift_speed_slow_small": -0.0 } }),
        json!({ "layers": { "bottom_count": 200, "transition_count": 200 }, "printer": { "build_height": 1 }, "estimates": { "bottle_cost": -0.0 } }),
        json!({ "slicing": { "anti_aliasing": 3 }, "estimates": { "resin_density": 1e308, "bottle_volume": "1" }, "printer": { "name": "\u{0}" } }),
        json!({ "printer": { "name": "x".repeat(10_000), "display_x": 1, "resolution_x": 32768 }, "from_the_future": {} }),
        json!({ "set": { "gamma": 1e308, "dither_z": 1, "nope": null }, "clear": "some" }),
        json!({ "set": [], "clear": [1, "gamma"], "ids": [u64::MAX] }),
        json!({ "set": { "anti_aliasing": 3, "blur_radius": -1, "exact": "yes" }, "clear": "all", "unknown": true }),
        json!({ "path": "/", "encryption_key": -1 }),
        json!({ "path": "plate.CTB.stl", "encryption_key": u64::MAX }),
        json!({ "path": "plate.ctb", "format": ["v2"], "printer": { "ctb_format": 2 } }),
        json!({ "path": ".gktwo.ctb", "format": "../ctb", "printer": { "file_version": -1, "file_format": "ctb" } }),
        json!({ "path": "plate.ctb\u{0}", "format": "CTB", "printer": { "file_version": u64::MAX } }),
        json!({ "printer": { "file_version": "5", "file_format": null } }),
        json!({ "ids": [1, 2], "pattern": "spiral", "pairing": 3, "angle": 1e308, "diameter_ratio": -1, "max_distance": 0, "braces": "all" }),
        json!({ "ids": [u64::MAX, 0], "pattern": null, "pairing": "all", "angle": 90, "head_gap": 1e300, "foot_gap": -0.0, "braces": [u64::MAX, -1] }),
        json!({ "id": 1, "text": "x".repeat(100_000), "side": "up", "size": 1e308, "depth": -1, "margin": 1e308 }),
        json!({ "id": 1, "text": ["a"], "side": 3, "size": "5", "depth": null, "margin": "1" }),
        json!({ "id": 1, "text": "\u{0}\r\u{1b}", "side": null, "size": 0, "depth": 1e-300, "margin": -0.0 }),
        json!({ "id": 1, "name": 1, "preset": [] }),
        json!({ "id": u64::MAX, "name": "x".repeat(100_000), "preset": "\u{0}" }),
        json!({ "name": "", "preset": "", "size": 5 }),
        json!({ "name": null, "preset": null }),
        json!({ "name": "Slab", "to": 1 }),
        json!({ "name": "\u{0}", "to": "x".repeat(100_000) }),
        json!({ "name": [], "to": "" }),
        json!({ "id": 1, "name": "\u{0}\n\u{202e}", "visible": "no", "ids": [1, u64::MAX] }),
        json!({ "id": 1, "name": " ", "visible": null, "ids": "all" }),
        json!({ "id": [1], "name": "x".repeat(256), "visible": 1, "ids": [] }),
    ];
    for spec in commands() {
        for params in &junk {
            let mut s = Session::new();
            let result = s.execute(spec.id, params);
            assert!(!matches!(result, Err(EngineError::Internal(_))), "{} {params}: {result:?}", spec.id);
            assert!(s.camera.is_valid(), "{} {params}", spec.id);
        }
    }
}

/// What a step must put back, selection aside: the models, where they are, their supports.
fn content(s: &Session) -> String {
    let models: Vec<_> =
        s.scene.models().iter().map(|m| (m.id, &m.name, m.placement, m.bounds, m.lifted, m.slicing, &m.label, m.hidden, &m.source)).collect();
    format!("{models:?} {:?} {:?} {}", s.scene.supports(), s.scene.braces(), s.scene.lift_height())
}

/// All of it, selection included.
fn fingerprint(s: &Session) -> String {
    format!("{} {:?} {:?} {:?} {:?}", content(s), s.scene.selected_models, s.scene.selected, s.scene.selected_parts, s.scene.selected_braces)
}

/// Axis-aligned boxes `(min, max)` as one mesh, wound outward.
fn boxes(list: &[([f64; 3], [f64; 3])]) -> resin_geom::Mesh {
    let mut tris = Vec::new();
    for (lo, hi) in list {
        let c = |i: usize| {
            [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }].map(|v| v as f32)
        };
        for [a, b, cc, d] in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
            tris.push([c(a), c(b), c(cc)]);
            tris.push([c(a), c(cc), c(d)]);
        }
    }
    resin_geom::Mesh::new(tris)
}

/// Every pillar segment and the base keep the clearance from every triangle, measured without
/// the index; no segment leans past the limit; the foot is on the plate. The pillar's first
/// `pillar_r` below the head keeps the tip's clearance, the rest the pillar's.
fn check_route(s: &Session, r: &crate::Route) {
    let p = s.support_settings().current();
    let tris: Vec<[Vec3; 3]> =
        s.scene.models().iter().flat_map(|m| m.mesh.triangles.iter().map(|t| t.map(|c| m.transform.point(Vec3::from(c))))).collect();
    let near = |a: Vec3, b: Vec3| tris.iter().map(|t| resin_geom::segment_triangle_distance(a, b, *t)).fold(f64::INFINITY, f64::min);
    let pillar_r = p.pillar.diameter / 2.0 + p.pillar.clearance;
    let neck_r = p.pillar.diameter / 2.0 + p.tip.clearance;
    // Test change: the pillar's whole length kept `pillar_r` before the tip had a clearance of its
    // own. With `tip.clearance == pillar.clearance` (every test but the neck's) that is still so.
    let mut along = 0.0;
    for w in r.pillar.windows(2) {
        let len = w[0].dist(w[1]);
        let cut = (pillar_r - along).clamp(0.0, len);
        let m = w[0] + (w[1] - w[0]) * if len > 0.0 { cut / len } else { 0.0 };
        assert!(near(w[0], m) >= neck_r.min(pillar_r) - 1e-9, "{:?} comes within {} of a model below the head", w, near(w[0], m));
        assert!(near(m, w[1]) >= pillar_r - 1e-9, "{:?} comes within {} of a model", w, near(m, w[1]));
        along += len;
        let lean = (w[0] - w[1]).normalized().unwrap().dot(Vec3::Z).acos().to_degrees();
        assert!(lean <= p.pillar.max_angle + 1e-6, "{lean}° leans past the limit");
    }
    let foot = *r.pillar.last().unwrap();
    assert_eq!(foot.z, 0.0);
    assert!(near(foot, foot) >= p.pillar_base.diameter / 2.0 + p.pillar.clearance - 1e-9);
    assert!((r.head.dist(r.contact) - p.tip.length).abs() < 1e-9);
}

fn routes(s: &Session) -> Vec<crate::Route> {
    let settings = *s.support_settings();
    s.scene.supports().iter().map(|t| crate::route(&s.scene, t, &settings.of(t))).collect()
}

#[test]
fn a_support_goes_straight_down_when_it_can() {
    let mut s = Session::new();
    let m = s.scene.add("slab".into(), boxes(&[([0.0, 0.0, 10.0], [20.0, 20.0, 12.0])]));
    s.execute("support.add", &json!({ "model": m, "point": [10, 10, 10], "normal": [0, 0, -1] })).unwrap();
    let r = &routes(&s)[0];
    assert_eq!(r.pillar, vec![Vec3::new(10.0, 10.0, 8.0), Vec3::new(10.0, 10.0, 0.0)]);
    check_route(&s, r);
    let listed = s.execute("support.list", &json!({})).unwrap();
    assert_eq!(listed["supports"][0]["reachable"], true);
    assert_eq!(listed["supports"][0]["path"], json!([[10.0, 10.0, 10.0], [10.0, 10.0, 8.0], [10.0, 10.0, 0.0]]));
}

/// Two models' supports 6 mm apart, which one raft would join: each model stands on its own.
#[test]
fn each_model_stands_on_its_own_raft() {
    let mut s = Session::new();
    let a = s.scene.add("a".into(), boxes(&[([0.0, 0.0, 10.0], [10.0, 10.0, 12.0])]));
    let b = s.scene.add("b".into(), boxes(&[([10.5, 0.0, 10.0], [20.0, 10.0, 12.0])]));
    s.execute("support.add", &json!({ "model": a, "point": [7, 5, 10], "normal": [0, 0, -1] })).unwrap();
    s.execute("support.add", &json!({ "model": b, "point": [13, 5, 10], "normal": [0, 0, -1] })).unwrap();
    let p = s.support_settings().current();
    let (input, unreachable) = s.slice_input();
    assert_eq!(unreachable, 0);
    let supports: Vec<&resin_slice::Solid> = input.solids.iter().filter(|x| x.kind == SolidKind::Support).collect();
    assert_eq!(supports.len(), 4, "two supports and two rafts");
    let rafts: Vec<resin_geom::Aabb3> =
        supports.iter().map(|x| resin_geom::Mesh::new(x.triangles.clone()).bounds()).filter(|b| (b.max.z - p.raft.thickness).abs() < 1e-6).collect();
    assert_eq!(rafts.len(), 2);
    let feet = routes(&s).iter().map(|r| r.pillar.last().unwrap().x).collect::<Vec<_>>();
    for (raft, foot) in rafts.iter().zip(feet) {
        assert!((raft.center().x - foot).abs() < 0.05, "one disc under its own foot: {raft:?} {foot}");
    }
}

#[test]
fn joints_and_segments_are_selected_with_their_supports() {
    let mut s = Session::new();
    // A slab over a post: the support bends once, so it has two joints and two segments.
    let m = s.scene.add("arch".into(), boxes(&[([-10.0, -10.0, 12.0], [30.0, 30.0, 14.0]), ([8.0, 8.0, 0.0], [12.0, 12.0, 4.0])]));
    let a = s.execute("support.add", &json!({ "model": m, "point": [10, 10, 12], "normal": [0, 0, -1] })).unwrap()["id"].clone();
    let b = s.execute("support.add", &json!({ "model": m, "point": [25, 25, 12], "normal": [0, 0, -1] })).unwrap()["id"].clone();
    assert_eq!(routes(&s)[0].pillar.len(), 3);

    s.execute("support.select", &json!({ "ids": [b] })).unwrap();
    // A plain click on a part replaces the supports selected as well.
    s.execute("support.select", &json!({ "parts": [{ "support": a, "joint": 1 }] })).unwrap();
    assert!(s.scene.selected.is_empty());
    s.execute("support.select", &json!({ "parts": [{ "support": a, "segment": 0 }, { "support": a, "joint": 1 }], "mode": "toggle" })).unwrap();
    s.execute("support.select", &json!({ "parts": [{ "support": b, "segment": 0 }], "ids": [b], "mode": "add" })).unwrap();
    assert_eq!(s.scene.selected_parts.len(), 2);
    assert_eq!(json!(s.scene.selected), json!([b]));
    // A number the route does not have is kept, and listed only while the route has it; the
    // foot is no joint.
    s.execute("support.select", &json!({ "parts": [{ "support": a, "joint": 2 }, { "support": a, "segment": 7 }], "mode": "add" })).unwrap();
    let listed = s.execute("support.list", &json!({})).unwrap();
    assert_eq!(listed["supports"][0]["selected_segments"], json!([0]));
    assert_eq!(listed["supports"][0]["selected_joints"], json!([]));
    assert_eq!(listed["supports"][1]["selected_segments"], json!([0]));
    assert!(matches!(s.execute("support.select", &json!({ "parts": [{ "support": 99, "joint": 0 }] })), Err(EngineError::BadParams(_))));
    assert!(matches!(s.execute("support.select", &json!({ "parts": [{ "support": a, "joint": 0, "segment": 0 }] })), Err(EngineError::BadParams(_))));
    assert!(matches!(s.execute("support.select", &json!({})), Err(EngineError::BadParams(_))));
    assert_eq!(s.scene.selected_parts.len(), 4, "a failed select changes nothing");

    // Deleting a support drops its parts; undo brings both back.
    let before = fingerprint(&s);
    s.execute("support.delete", &json!({ "ids": [a] })).unwrap();
    assert!(s.scene.selected_parts.iter().all(|(id, _)| json!(id) == b));
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(fingerprint(&s), before);
    // With no ids, a selected part deletes its whole support, once however many of its parts
    // are selected, as one step.
    s.execute("support.select", &json!({ "parts": [{ "support": a, "segment": 0 }, { "support": a, "joint": 1 }] })).unwrap();
    let (depth, before) = (s.undo_depth(), fingerprint(&s));
    assert_eq!(s.execute("support.delete", &json!({})).unwrap()["removed"], json!([a]));
    assert_eq!(s.undo_depth(), depth + 1);
    assert!(s.scene.selected_parts.is_empty());
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(fingerprint(&s), before);
    s.execute("support.select", &json!({ "ids": [] })).unwrap();
    assert!(s.scene.selected.is_empty() && s.scene.selected_parts.is_empty());
}

#[test]
fn placed_joints_keep_their_path() {
    let mut s = Session::new();
    // The arch: a slab over a post, so the worked-out route has one knee.
    let m = s.scene.add("arch".into(), boxes(&[([-10.0, -10.0, 12.0], [30.0, 30.0, 14.0]), ([8.0, 8.0, 0.0], [12.0, 12.0, 4.0])]));
    let a = s.execute("support.add", &json!({ "model": m, "point": [10, 10, 12], "normal": [0, 0, -1] })).unwrap()["id"].clone();
    let auto = routes(&s)[0].clone();
    assert_eq!(auto.pillar.len(), 3);

    // Moving the knee keeps the head where the search put it, and the foot drops below the knee.
    let knee = Vec3::new(10.0, 15.0, 4.0);
    let depth = s.undo_depth();
    s.execute("support.place_joints", &json!({ "joints": [{ "support": a, "joint": 1, "position": knee }] })).unwrap();
    assert_eq!(s.undo_depth(), depth + 1);
    let r = routes(&s)[0].clone();
    assert_eq!(r.pillar, vec![auto.pillar[0], knee, Vec3::new(10.0, 15.0, 0.0)]);
    assert!(!r.fault, "{r:?}");
    let listed = s.execute("support.list", &json!({})).unwrap();
    assert_eq!((listed["supports"][0]["edited"].clone(), listed["supports"][0]["fault"].clone()), (json!(true), json!(false)));

    // Moved, the model carries the corners: the support keeps its shape.
    let up = Vec3::new(3.0, -2.0, 1.0);
    s.execute("model.move", &json!({ "ids": [m], "by": up })).unwrap();
    let moved = routes(&s)[0].clone();
    assert!(moved.pillar[1].dist(knee + up) < 1e-9 && moved.head.dist(auto.pillar[0] + up) < 1e-9, "{moved:?}");
    assert!((moved.contact.z - 13.0).abs() < 1e-9 && !moved.fault);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(routes(&s)[0].pillar, r.pillar);

    // Turned or scaled, it leaves them where they were put, and the tip stretches to them.
    s.execute("model.rotate", &json!({ "ids": [m], "degrees": [0, 0, 10] })).unwrap();
    assert_eq!(routes(&s)[0].pillar[1], knee);
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("model.place", &json!({ "models": [{ "id": m, "position": [10, 10, 8], "scale": [1, 1, 1.2] }] })).unwrap();
    let r2 = routes(&s)[0].clone();
    assert!(r2.pillar[1] == knee && r2.head == auto.pillar[0], "{r2:?}");
    s.execute("edit.undo", &json!({})).unwrap();

    // Moved down past the plate, the corners go under it: kept, flagged, for the user to move.
    s.execute("model.move", &json!({ "ids": [m], "by": [0, 0, -6] })).unwrap();
    let low = routes(&s)[0].clone();
    assert_eq!(low.pillar[1], Vec3::new(10.0, 15.0, -2.0));
    assert!((low.head.z - (auto.pillar[0].z - 6.0)).abs() < 1e-9);
    assert!(low.fault, "{low:?}");
    s.execute("edit.undo", &json!({})).unwrap();

    // A knee pulled out sideways leans past the limit: kept, flagged.
    s.execute("support.place_joints", &json!({ "joints": [{ "support": a, "joint": 1, "position": [10, 30, 7] }] })).unwrap();
    assert!(routes(&s)[0].fault);
    // Into the post: flagged too.
    s.execute("support.place_joints", &json!({ "joints": [{ "support": a, "joint": 1, "position": [10, 10, 6] }] })).unwrap();
    assert!(routes(&s)[0].fault);

    for bad in [
        json!([{ "support": a, "joint": 2, "position": [0, 0, 1] }]),
        json!([{ "support": a, "joint": 0, "position": [0, 0, -1] }]),
        json!([{ "support": 99, "joint": 0, "position": [0, 0, 1] }]),
    ] {
        assert!(matches!(s.execute("support.place_joints", &json!({ "joints": bad })), Err(EngineError::BadParams(_))));
    }

    // Reset: the search's route again; by default for the supports with something selected.
    s.execute("support.select", &json!({ "parts": [{ "support": a, "segment": 0 }] })).unwrap();
    assert_eq!(s.execute("support.reset_route", &json!({})).unwrap()["reset"], json!([a]));
    assert_eq!(routes(&s)[0], auto);
    assert_eq!(s.undo_command(), Some("support.reset_route"));

    // A support with no way down gets its head as its one corner, and a new place gives it a way.
    let low = s.scene.add("low".into(), boxes(&[([40.0, 0.0, 2.0], [50.0, 10.0, 4.0])]));
    let b = s.execute("support.add", &json!({ "model": low, "point": [49.5, 5, 2], "normal": [0, 0, -1] })).unwrap()["id"].clone();
    assert!(!routes(&s)[1].reachable());
    s.execute("support.place_joints", &json!({ "joints": [{ "support": b, "joint": 0, "position": [52, 5, 1.5] }] })).unwrap();
    let r = &routes(&s)[1];
    assert!(r.reachable() && r.pillar.len() == 2);
}

/// A parent whose head stands out from a wall, and a branch whose tip is on a plate above and
/// beside it: nothing between them.
fn branch_scene() -> (Session, u64, u64, u64, Value, Value) {
    let mut s = Session::new();
    let wall = s.scene.add("wall".into(), boxes(&[([0.0, 0.0, 5.0], [4.0, 20.0, 8.0])]));
    let high = s.scene.add("high".into(), boxes(&[([7.0, 0.0, 12.0], [15.0, 20.0, 13.0])]));
    let a = s.execute("support.add", &json!({ "model": wall, "point": [4, 10, 6.5], "normal": [1, 0, 0] })).unwrap()["id"].clone();
    let b = s.execute("support.add", &json!({ "model": high, "point": [8, 10, 12], "normal": [0, 0, -1], "parent": a })).unwrap()["id"].clone();
    (s, wall, high, a.as_u64().unwrap(), a, b)
}

#[test]
fn a_branch_is_a_straight_tip_to_its_parents_head() {
    let (mut s, wall, high, a_id, a, b) = branch_scene();
    let p = s.support_settings().current();
    let [parent, branch] = &routes(&s)[..] else { panic!() };
    check_route(&s, parent);
    assert_eq!(Some(parent.head), crate::support_head(&s.scene, &s.scene.supports()[0], &p), "a head is known without a route");
    // The branch is its tip alone, straight from its contact to the parent's head: no pillar, no joint.
    assert_eq!((branch.contact, branch.head, branch.pillar.clone()), (Vec3::new(8.0, 10.0, 12.0), parent.head, vec![parent.head]));
    assert!((branch.axis - (parent.head - branch.contact).normalized().unwrap()).len() < 1e-12);
    assert!(branch.reachable() && !branch.fault && !branch.foot, "{branch:?}");
    let mut parts = Vec::new();
    crate::support_primitives(branch, &p, |part, _| parts.push(part));
    assert!(parts.iter().all(|o| *o == crate::Owner::Tip), "only the tip: {parts:?}");
    assert!(matches!(
        s.execute("support.place_joints", &json!({ "joints": [{ "support": b, "joint": 0, "position": [8, 10, 10] }] })),
        Err(EngineError::BadParams(_))
    ));
    let listed = s.execute("support.list", &json!({})).unwrap();
    assert_eq!((listed["supports"][0]["parent"].clone(), listed["supports"][1]["parent"].clone()), (Value::Null, a.clone()));
    // Its solids stop at the parent's head: no base on the plate.
    let mut lowest = f64::INFINITY;
    crate::support_primitives(branch, &p, |_, prim| {
        if let crate::Primitive::Frustum { a, b, .. } = prim {
            lowest = lowest.min(a.z).min(b.z);
        }
    });
    assert!((lowest - parent.head.z).abs() < 1e-9, "{lowest}");
    let (input, unreachable) = s.slice_input();
    assert_eq!(unreachable, 0);
    assert_eq!(input.solids.iter().filter(|x| x.kind == resin_slice::SolidKind::Support).count(), 3, "the support, its branch and the raft");

    // Moving the parent's head takes the branch's tip with it; through the model, it is flagged.
    let to = parent.head + Vec3::new(0.0, 1.0, -1.0);
    s.execute("support.place_joints", &json!({ "joints": [{ "support": a, "joint": 0, "position": to }] })).unwrap();
    assert_eq!(routes(&s)[1].head, to);
    s.execute("support.place_joints", &json!({ "joints": [{ "support": a, "joint": 0, "position": [8, 10, 14] }] })).unwrap();
    assert!(routes(&s)[1].fault);
    s.execute("edit.undo", &json!({})).unwrap();

    // A branch of the branch is one more branch of the same support.
    let c = s.execute("support.add", &json!({ "model": high, "point": [10, 10, 12], "normal": [0, 0, -1], "parent": b })).unwrap()["id"].clone();
    let (b_id, c_id) = (b.as_u64().unwrap(), c.as_u64().unwrap());
    assert_eq!(s.scene.supports()[2].parent, Some(a_id));
    assert_eq!(routes(&s)[2].head, to);

    // Deleting the original tip leaves the pillar to the first branch, the other branching from it:
    // one step, undone whole.
    let pillar = routes(&s)[0].pillar.clone();
    let before = content(&s);
    let depth = s.undo_depth();
    let removed = s.execute("support.delete", &json!({ "ids": [a] })).unwrap()["removed"].clone();
    assert_eq!(removed, json!([a]));
    let all = s.scene.supports();
    assert_eq!(all.iter().map(|t| (t.id, t.parent)).collect::<Vec<_>>(), vec![(b_id, None), (c_id, Some(b_id))]);
    let [heir, other] = &routes(&s)[..] else { panic!() };
    assert_eq!((&heir.pillar, heir.contact, heir.head, other.head), (&pillar, Vec3::new(8.0, 10.0, 12.0), to, to));
    assert!(heir.reachable() && heir.foot);
    assert_eq!(s.undo_depth(), depth + 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(content(&s), before);
    // A branch goes alone.
    assert_eq!(s.execute("support.delete", &json!({ "ids": [b] })).unwrap()["removed"], json!([b]));
    assert_eq!(s.scene.supports().iter().map(|t| (t.id, t.parent)).collect::<Vec<_>>(), vec![(a_id, None), (c_id, Some(a_id))]);
    s.execute("edit.undo", &json!({})).unwrap();
    // Every tip of a pillar: the pillar goes with them.
    s.execute("support.delete", &json!({ "ids": [a, b, c] })).unwrap();
    assert!(s.scene.supports().is_empty());
    s.execute("edit.undo", &json!({})).unwrap();
    // A selected part of the pillar takes every tip on it, branches included, in one step.
    s.execute("support.select", &json!({ "parts": [{ "support": a, "segment": 0 }] })).unwrap();
    let (depth, before) = (s.undo_depth(), content(&s));
    assert_eq!(s.execute("support.delete", &json!({})).unwrap()["removed"], json!([a, b, c]));
    assert!(s.scene.supports().is_empty());
    assert_eq!(s.undo_depth(), depth + 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(content(&s), before);
    // Deleting the model under the original tip leaves the pillar to the branches on the other.
    s.execute("model.delete", &json!({ "id": wall })).unwrap();
    assert_eq!(s.scene.supports().iter().map(|t| (t.id, t.parent)).collect::<Vec<_>>(), vec![(b_id, None), (c_id, Some(b_id))]);
    assert_eq!(routes(&s)[0].head, to);
    s.execute("edit.undo", &json!({})).unwrap();

    // Copied alone, the plate leaves its branches behind: they hang from the wall's support.
    s.execute("edit.copy", &json!({ "ids": [high] })).unwrap();
    s.execute("edit.paste", &json!({})).unwrap();
    assert_eq!(s.scene.supports().len(), 3);
    s.execute("edit.undo", &json!({})).unwrap();
    // Copied together, they come with theirs, joined to the copies.
    s.execute("edit.copy", &json!({ "ids": [wall, high] })).unwrap();
    s.execute("edit.paste", &json!({})).unwrap();
    let all = s.scene.supports();
    let [.., na, nb, nc] = all else { panic!("{all:?}") };
    assert_eq!((na.parent, nb.parent, nc.parent), (None, Some(na.id), Some(na.id)));
    assert_eq!(all.len(), 6);
    let _ = c;

    for bad in [json!(99), json!(-1), json!("1"), json!(1.5), json!([1])] {
        let r = s.execute("support.add", &json!({ "model": high, "point": [9, 10, 12], "parent": bad }));
        assert!(matches!(r, Err(EngineError::BadParams(_))), "{r:?}");
    }
}

#[test]
fn a_branch_of_a_support_with_no_way_down_is_not_printed() {
    let (mut s, wall, ..) = branch_scene();
    // A floor under the wall's support: it has no way down, and its branch none either.
    let floor = s.scene.add("floor".into(), boxes(&[([-20.0, -20.0, 0.0], [40.0, 40.0, 1.0])]));
    assert!(!routes(&s)[0].reachable() && routes(&s)[1].reachable());
    let (input, unreachable) = s.slice_input();
    assert_eq!(unreachable, 2);
    assert_eq!(input.solids.iter().filter(|x| x.kind == resin_slice::SolidKind::Support).count(), 0);
    let listed = s.execute("support.list", &json!({})).unwrap();
    assert_eq!((listed["supports"][0]["reachable"].clone(), listed["supports"][1]["reachable"].clone()), (json!(false), json!(false)));
    let _ = (wall, floor);
}

#[test]
fn a_tip_on_a_side_wall_leans_down_and_clears_it() {
    let mut s = Session::new();
    let m = s.scene.add("block".into(), boxes(&[([0.0, 0.0, 5.0], [10.0, 10.0, 25.0])]));
    s.execute("support.add", &json!({ "model": m, "point": [10, 5, 15], "normal": [1, 0, 0] })).unwrap();
    let r = &routes(&s)[0];
    assert!(r.reachable());
    // Medium: a 2 mm tip leaning its 85° from straight down ends 2 sin 85° = 1.99 mm off the wall,
    // past the pillar's 0.5 mm radius and 0.5 mm clearance, so the pillar goes straight down. That is
    // 5° from the wall's normal, within its 60°.
    // Test change: the vertical max tilt was 80° (1.97 mm off); the default is now 85°.
    let off = |deg: f64| Vec3::new(10.0 + 2.0 * deg.to_radians().sin(), 5.0, 15.0 - 2.0 * deg.to_radians().cos());
    assert!(r.head.dist(off(85.0)) < 1e-9, "{:?}", r.head);
    assert_eq!(r.pillar.len(), 2);
    check_route(&s, r);
    // The tip's tilt is its own: set to the pillar's 40°, the tip leans as the pillar may.
    s.execute("support.configure", &json!({ "tip": { "max_angle": 40 } })).unwrap();
    let r = &routes(&s)[0];
    assert!(r.head.dist(off(40.0)) < 1e-9 && r.pillar.len() == 2, "{r:?}");
    check_route(&s, r);
}

/// Held to 40° from straight down, a tip on a wall is 50° from its normal: past a 45° normal
/// tilt there is no tip and no path.
#[test]
fn a_tip_too_far_from_its_normal_has_no_path() {
    let mut s = Session::new();
    let m = s.scene.add("block".into(), boxes(&[([0.0, 0.0, 5.0], [10.0, 10.0, 25.0])]));
    s.execute("support.add", &json!({ "model": m, "point": [10, 5, 15], "normal": [1, 0, 0] })).unwrap();
    s.execute("support.configure", &json!({ "tip": { "max_angle": 40, "max_normal_angle": 50 } })).unwrap();
    assert!(routes(&s)[0].reachable());
    s.execute("support.configure", &json!({ "tip": { "max_normal_angle": 45 } })).unwrap();
    assert!(!routes(&s)[0].reachable());
}

/// Every branch's tip keeps its preset's tilts from its contact to its head.
fn check_branches(s: &Session) {
    let settings = *s.support_settings();
    for (t, r) in s.scene.supports().iter().zip(routes(s)) {
        if t.parent.is_some() {
            assert!(crate::route::tip_fits(t.tip, t.normal, r.head, &settings.of(t).tip), "{t:?} to {:?}", r.head);
            assert!(!r.fault, "{t:?}");
        }
    }
}

/// A line down a wall: a root's head is 2 mm out and 2 cos 85° = 0.17 mm below its contact. The
/// tip 2 mm above it reaches the head 2.17 mm down and 1.99 mm out (42.5° from straight down, 47.5°
/// from the normal); the one 2 mm below would reach it 1.83 mm up, down from the joint, so it is
/// a support of its own.
#[test]
fn a_line_down_a_wall_never_branches_upwards() {
    let mut s = Session::new();
    let m = s.scene.add("block".into(), boxes(&[([0.0, 0.0, 5.0], [10.0, 10.0, 25.0])]));
    let add = |s: &mut Session, z: f64| {
        s.execute("support.add", &json!({ "model": m, "point": [10, 5, z], "normal": [1, 0, 0] })).unwrap()["id"].as_u64().unwrap()
    };
    let (a, b) = (add(&mut s, 22.0), add(&mut s, 8.0));
    // 14 mm in gaps of 2: tips at z 20 to 10, in runs (20, 18, 16) and (14, 12, 10).
    let r = s.execute("support.add_line", &json!({ "from": a, "to": b, "spacing": 2, "per_pillar": 3 })).unwrap();
    assert_eq!(r["ids"].as_array().map(Vec::len), Some(6), "{r}");
    let new = &s.scene.supports()[2..];
    let z_of = |id: u64| new.iter().find(|t| t.id == id).map_or(f64::NAN, |t| t.tip.z);
    let roots: Vec<f64> = new.iter().filter(|t| t.parent.is_none()).map(|t| t.tip.z).collect();
    let branches: Vec<(f64, f64)> = new.iter().filter_map(|t| Some((t.tip.z, z_of(t.parent?)))).collect();
    assert_eq!(roots, vec![18.0, 16.0, 12.0, 10.0]);
    assert_eq!(branches, vec![(20.0, 18.0), (14.0, 12.0)]);
    check_branches(&s);
}

/// Between two tips of one pillar under a slab: a's head is 2 mm below it. Held to 40° from the
/// normal, the branch 3 mm off (56.3°) breaks it and is flagged; of the line's tips, the one 1 mm
/// off (26.6°) joins the pillar and the one 2 mm off (45°) gets a pillar of its own.
#[test]
fn a_line_between_tips_of_one_pillar_keeps_the_normal_tilt() {
    let mut s = Session::new();
    let m = s.scene.add("slab".into(), boxes(&[([-10.0, -10.0, 10.0], [20.0, 20.0, 12.0])]));
    let add = |s: &mut Session, x: f64, parent: Option<u64>| {
        s.execute("support.add", &json!({ "model": m, "point": [x, 5, 10], "parent": parent })).unwrap()["id"].as_u64().unwrap()
    };
    let a = add(&mut s, 0.0, None);
    let c = add(&mut s, 3.0, Some(a));
    assert!(!routes(&s)[1].fault);
    s.execute("support.configure", &json!({ "tip": { "max_normal_angle": 40 } })).unwrap();
    assert!(routes(&s)[1].fault, "a preset edit flags a branch it no longer fits");
    let r = s.execute("support.add_line", &json!({ "from": a, "to": c, "spacing": 1 })).unwrap();
    assert_eq!(r["ids"].as_array().map(Vec::len), Some(2), "{r}");
    let new: Vec<(f64, Option<u64>)> = s.scene.supports()[2..].iter().map(|t| (t.tip.x, t.parent)).collect();
    assert_eq!(new, vec![(1.0, Some(a)), (2.0, None)]);
}

/// Settings stored before the normal tilt have no limit but leaving the surface, as then: their
/// routes stay as they were.
#[test]
fn settings_stored_without_a_normal_tilt_take_none() {
    use crate::SupportSettings;
    let (s, problems) =
        SupportSettings::from_stored(&json!({ "medium": { "tip": { "max_angle": 80 } }, "light": { "tip": { "max_normal_angle": 45 } } }));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!((s.medium.tip.max_angle, s.medium.tip.max_normal_angle), (80.0, 90.0));
    assert_eq!((s.light.tip.max_angle, s.light.tip.max_normal_angle), (85.0, 45.0));
    assert_eq!(s.heavy.tip.max_normal_angle, 60.0, "no preset stored: the built-in one");
}

#[test]
fn a_support_bends_round_what_is_below_it() {
    let mut s = Session::new();
    // A slab over a post standing on the plate, right under the tip.
    let m = s.scene.add("arch".into(), boxes(&[([-10.0, -10.0, 12.0], [30.0, 30.0, 14.0]), ([8.0, 8.0, 0.0], [12.0, 12.0, 4.0])]));
    s.execute("support.add", &json!({ "model": m, "point": [10, 10, 12], "normal": [0, 0, -1] })).unwrap();
    let r = &routes(&s)[0];
    assert_eq!(r.pillar.len(), 3, "one knee: {:?}", r.pillar);
    check_route(&s, r);
    // No longer than it must be: the vertical drop beside the post is at most a few steps out.
    let length: f64 = r.pillar.windows(2).map(|w| w[0].dist(w[1])).sum();
    assert!(length < 14.0, "{length}");

    // Straight down only: nowhere to go. A settings change, so no undo step.
    let undo = s.undo_depth();
    s.execute("support.configure", &json!({ "pillar": { "max_angle": 0 } })).unwrap();
    assert!(!routes(&s)[0].reachable());
    assert_eq!(s.execute("support.list", &json!({})).unwrap()["supports"][0]["reachable"], false);
    assert_eq!(s.undo_depth(), undo);

    // More clearance than the gap allows near the post moves the knee further out.
    s.execute("support.configure", &json!({ "pillar": { "max_angle": 40, "clearance": 1.5 } })).unwrap();
    let wide = &routes(&s)[0];
    check_route(&s, wide);
    let out = |r: &crate::Route| Vec3::new(r.pillar[2].x - 10.0, r.pillar[2].y - 10.0, 0.0).len();
    assert!(out(wide) > out(r));
}

/// A head beside a lip: Medium's 2 mm tip from the slab's underside at z 10 puts its head at
/// (10, 10, 8), and the lip's lower edge at x 10.8, z 8.5 is sqrt(0.8² + 0.5²) = 0.94 mm from it,
/// inside the pillar's 0.5 + 0.5 mm. Every pillar starts at the head, so none keeps that clearance.
/// With a 0.3 mm tip clearance the first 1 mm below the head need only keep 0.8 mm; past it the
/// drop is sqrt(0.8² + 1.5²) = 1.7 mm from the lip, so it goes straight down.
#[test]
fn a_tip_clearance_lets_a_head_beside_a_lip_start_its_pillar() {
    let mut s = Session::new();
    let m = s.scene.add("lip".into(), boxes(&[([0.0, 0.0, 10.0], [20.0, 20.0, 12.0]), ([10.8, 0.0, 8.5], [12.0, 20.0, 10.0])]));
    s.execute("support.add", &json!({ "model": m, "point": [10, 10, 10], "normal": [0, 0, -1] })).unwrap();
    assert!(!routes(&s)[0].reachable());
    s.execute("support.configure", &json!({ "tip": { "clearance": 0.3 } })).unwrap();
    let r = &routes(&s)[0];
    assert_eq!(r.pillar, vec![Vec3::new(10.0, 10.0, 8.0), Vec3::new(10.0, 10.0, 0.0)]);
    check_route(&s, r);
    // A corner placed by hand is checked the same way.
    let joint = json!({ "joints": [{ "support": s.scene.supports()[0].id, "joint": 0, "position": [10, 10, 8] }] });
    s.execute("support.place_joints", &joint).unwrap();
    assert!(s.scene.supports()[0].corners.is_some());
    assert!(!routes(&s)[0].fault);
    s.execute("support.configure", &json!({ "tip": { "clearance": 0.5 } })).unwrap();
    assert!(routes(&s)[0].fault);
}

/// Settings stored before the tip had a clearance read with the pillar's, which was then kept up
/// to the head: their routes stay as they were.
#[test]
fn settings_stored_without_a_tip_clearance_take_the_pillar_s() {
    use crate::{PresetId, SupportSettings};
    let (s, problems) =
        SupportSettings::from_stored(&json!({ "medium": { "pillar": { "clearance": 1.2 } }, "light": { "tip": { "clearance": 0.1 } } }));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!((s.medium.tip.clearance, s.medium.pillar.clearance), (1.2, 1.2));
    assert_eq!((s.light.tip.clearance, s.light.pillar.clearance), (0.1, 0.5));
    assert_eq!(s.heavy, PresetId::Heavy.defaults().sizes());
}

#[test]
fn a_tip_with_no_way_down_is_kept_but_unreachable() {
    let mut s = Session::new();
    // The inner ceiling of a closed hollow box, and a tip too near the plate for a base.
    let m = s.scene.add("box".into(), boxes(&[([0.0, 0.0, 0.0], [20.0, 20.0, 20.0]), ([2.0, 2.0, 2.0], [18.0, 18.0, 18.0])]));
    let low = s.scene.add("low".into(), boxes(&[([40.0, 0.0, 2.0], [50.0, 10.0, 4.0])]));
    s.execute("support.add", &json!({ "model": m, "point": [10, 10, 18], "normal": [0, 0, -1] })).unwrap();
    s.execute("support.add", &json!({ "model": low, "point": [45, 5, 2], "normal": [0, 0, -1] })).unwrap();
    s.execute("support.add", &json!({ "model": low, "point": [45, 5, 4], "normal": [0, 0, 1] })).unwrap();
    assert!(routes(&s).iter().all(|r| !r.reachable()));
    assert_eq!(s.scene.supports().len(), 3);
    let listed = s.execute("support.list", &json!({})).unwrap();
    assert_eq!(listed["supports"][0]["path"].as_array().map(Vec::len), Some(2), "the tip alone");
}

#[test]
fn moving_a_model_moves_its_supports_routes() {
    let mut s = Session::new();
    let m = s.scene.add("slab".into(), boxes(&[([0.0, 0.0, 10.0], [20.0, 20.0, 12.0])]));
    let other = s.scene.add("post".into(), boxes(&[([30.0, 30.0, 0.0], [34.0, 34.0, 3.0])]));
    s.execute("support.add", &json!({ "model": m, "point": [10, 10, 10], "normal": [0, 0, -1] })).unwrap();
    assert_eq!(routes(&s)[0].pillar.len(), 2);
    // The other model's post moved under the tip blocks the straight path.
    s.execute("model.move", &json!({ "ids": [other], "by": [-22, -22, 0] })).unwrap();
    let r = &routes(&s)[0];
    assert_eq!(r.pillar.len(), 3);
    check_route(&s, r);
    // Lifting the slab carries the tip and lengthens the support.
    s.execute("model.move", &json!({ "ids": [m], "by": [0, 0, 5] })).unwrap();
    assert_eq!(routes(&s)[0].head.z, 13.0);
}

/// `mesh` as an ASCII STL at `path`.
fn write_stl(path: &std::path::Path, mesh: &resin_geom::Mesh) {
    let mut text = String::from("solid part\n");
    for t in &mesh.triangles {
        text += "facet normal 0 0 0\nouter loop\n";
        for [x, y, z] in t {
            text += &format!("vertex {x} {y} {z}\n");
        }
        text += "endloop\nendfacet\n";
    }
    text += "endsolid part\n";
    std::fs::write(path, text).unwrap();
}

#[test]
fn reloading_a_model_puts_its_supports_back_on_the_new_surface() {
    let dir = temp_dir("reload");
    let path = dir.join("slab.stl");
    write_stl(&path, &boxes(&[([0.0, 0.0, 10.0], [20.0, 20.0, 12.0])]));
    let mut s = Session::new();
    let old = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].as_u64().unwrap();
    let source = s.scene.model(old).and_then(|m| m.source.clone()).unwrap();
    assert_eq!(source.path, path.to_str().unwrap());
    assert_eq!(source.sha256, resin_io::sha256_hex(&std::fs::read(&path).unwrap()));
    let add = |s: &mut Session, x: f64, y: f64| {
        s.execute("support.add", &json!({ "model": old, "point": [x, y, 10], "normal": [0, 0, -1] })).unwrap()["id"].as_u64().unwrap()
    };
    let (kept, lost) = (add(&mut s, 5.0, 5.0), add(&mut s, 15.0, 15.0));
    s.execute("model.select", &json!({ "ids": [old] })).unwrap();
    let reach = 2.0 * s.support_settings().of(&s.scene.supports()[0]).tip.contact_diameter;
    assert!(reach > 0.125, "the new bottom must be within reach: {reach}");

    // The bottom drops 0.125 mm and the slab loses its far half: its bounds centre moves, the model
    // must not.
    write_stl(&path, &boxes(&[([0.0, 0.0, 9.875], [10.0, 20.0, 12.0])]));
    let before = fingerprint(&s);
    let r = s.execute("model.reload", &json!({ "id": old })).unwrap();
    let new = r["id"].as_u64().unwrap();
    assert_ne!(new, old, "a new mesh takes a new id");
    assert_eq!((r["previous"].as_u64(), r["detached"].clone()), (Some(old), json!([lost])));
    let m = s.scene.model(new).unwrap();
    assert!(s.scene.model(old).is_none());
    assert_eq!((m.bounds.min, m.bounds.max), (Vec3::new(0.0, 0.0, 9.875), Vec3::new(10.0, 20.0, 12.0)));
    assert_ne!(m.source.as_ref().map(|src| &src.sha256), Some(&source.sha256));
    assert!(s.scene.selected_models.contains(&new), "the selection follows the model");
    let tip = |s: &Session, id: u64| s.scene.supports().iter().find(|t| t.id == id).cloned().unwrap();
    let (k, l) = (tip(&s, kept), tip(&s, lost));
    assert_eq!((k.model, l.model), (new, new));
    assert!((k.tip - Vec3::new(5.0, 5.0, 9.875)).len() < 1e-6 && (k.normal - Vec3::new(0.0, 0.0, -1.0)).len() < 1e-9, "{k:?}");
    assert!(!k.detached);
    assert_eq!((l.tip, l.detached), (Vec3::new(15.0, 15.0, 10.0), true), "left where it was");
    let rs = routes(&s);
    assert!(rs[0].reachable() && !rs[1].reachable(), "a detached tip is not built");
    assert_eq!(s.slice_source().input().1, 1, "nor printed");
    let listed = s.execute("support.list", &json!({})).unwrap();
    assert_eq!((listed["supports"][0]["detached"].clone(), listed["supports"][1]["detached"].clone()), (json!(false), json!(true)));

    // Saved and opened, the source and the detached tip stay.
    let back = resin_io::read_project(&resin_io::write_project(&s.scene.project()).unwrap()).unwrap();
    assert_eq!(back.models[0].source, s.scene.model(new).unwrap().source);
    assert_eq!(back.supports.iter().map(|t| t.detached).collect::<Vec<_>>(), [false, true]);

    // Undo puts the old mesh, ids and tips back.
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(fingerprint(&s), before);
    s.execute("edit.redo", &json!({})).unwrap();
    // Moving the tip onto the model attaches it again.
    s.execute("support.move_tip", &json!({ "support": lost, "model": new, "point": [8, 15, 9.875] })).unwrap();
    assert!(!tip(&s, lost).detached && routes(&s)[1].reachable());

    // A turned, scaled, lifted model read again from the same bytes: every tip stays put.
    write_stl(&path, &boxes(&[([0.0, 0.0, 10.0], [20.0, 20.0, 12.0])]));
    let mut s = Session::new();
    let id = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].as_u64().unwrap();
    s.execute("model.place", &json!({ "models": [{ "id": id, "rotation": [0, 0, 30], "scale": [1.5, 0.5, 2] }] })).unwrap();
    s.execute("model.lift", &json!({ "ids": [id], "lifted": true })).unwrap();
    let m = s.scene.model(id).unwrap();
    let under = m.transform.point(Vec3::new(4.0, 7.0, 10.0));
    s.execute("support.add", &json!({ "model": id, "point": under, "normal": [0, 0, -1] })).unwrap();
    s.execute(
        "support.place_joints",
        &json!({ "joints": [{ "support": s.scene.supports()[0].id, "joint": 0, "position": [under.x + 1.0, under.y, under.z - 3.0] }] }),
    )
    .unwrap();
    let was = s.scene.supports()[0].clone();
    let r = s.execute("model.reload", &json!({ "id": id })).unwrap();
    assert_eq!(r["detached"], json!([]));
    let now = &s.scene.supports()[0];
    assert!((now.tip - was.tip).len() < 1e-6 && (now.normal - was.normal).len() < 1e-6, "{was:?} {now:?}");
    assert_eq!(now.corners, was.corners);
    assert!(s.scene.models()[0].lifted);

    // Lifted, and its bottom drops: it goes back to the lift height. The tip, on the new bottom,
    // stays at that height; the model's frame rises by the drop (doubled by the Z scale), and
    // the placed corners with it, as a move carries them.
    write_stl(&path, &boxes(&[([0.0, 0.0, 9.875], [20.0, 20.0, 12.0])]));
    let (lowest, corners) = (s.scene.models()[0].bounds.min.z, s.scene.supports()[0].corners.clone().unwrap());
    let id = s.scene.models()[0].id;
    s.execute("model.reload", &json!({ "id": id })).unwrap();
    let m = &s.scene.models()[0];
    assert!((m.bounds.min.z - lowest).abs() < 1e-9, "still at the lift height");
    let now = &s.scene.supports()[0];
    assert!(!now.detached && (now.tip - m.transform.point(Vec3::new(4.0, 7.0, 9.875))).len() < 1e-6, "{now:?}");
    assert!((now.tip.z - was.tip.z).abs() < 1e-6, "{was:?} {now:?}");
    let rise = m.transform.point(Vec3::new(4.0, 7.0, 12.0)).z - was.tip.z - 4.0;
    assert!((rise - 0.25).abs() < 1e-6, "the top, 2 mm above the old bottom scaled by 2, rose by 0.25 mm: {rise}");
    for (c, old) in now.corners.as_ref().unwrap().iter().zip(&corners) {
        assert!((*c - (*old + Vec3::new(0.0, 0.0, rise))).len() < 1e-9, "{c:?} {old:?}");
    }

    // A model from no file, an unknown one, or a file that is gone: refused, changing nothing.
    let slab = s.scene.add("slab".into(), boxes(&[([0.0, 0.0, 0.0], [5.0, 5.0, 5.0])]));
    let depth = s.undo_depth();
    assert!(s.execute("model.reload", &json!({ "id": slab })).is_err());
    assert!(s.execute("model.reload", &json!({ "id": 999 })).is_err());
    let id = s.scene.models()[0].id;
    assert!(s.execute("model.reload", &json!({ "id": id, "path": dir.join("gone.stl") })).is_err());
    assert_eq!(s.undo_depth(), depth);
}

/// Two cubes (the first selected, moved off the second) and a selected tip on the first; a
/// floating slab with two braced supports under it.
struct Fixture {
    session: Session,
    path: std::path::PathBuf,
    /// A project file holding the fixture's scene.
    project: std::path::PathBuf,
    a: u64,
    b: u64,
    tip: u64,
    /// The slab's supports.
    braced: [u64; 2],
    /// The slab, which has a label.
    labelled: u64,
}

fn fixture(dir: &std::path::Path) -> Fixture {
    let path = write_cube_stl(dir);
    let mut s = Session::new();
    let a = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].as_u64().unwrap();
    let b = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].as_u64().unwrap();
    s.execute("model.move", &json!({ "ids": [b], "by": [30, 0, 0] })).unwrap();
    let tip = s.execute("support.add", &json!({ "model": a, "point": [5, 5, 0] })).unwrap()["id"].as_u64().unwrap();
    let slab = s.scene.add("slab".into(), boxes(&[([60.0, 0.0, 20.0], [80.0, 20.0, 22.0])]));
    let under = |s: &mut Session, x: f64| s.execute("support.add", &json!({ "model": slab, "point": [x, 10, 20] })).unwrap()["id"].as_u64().unwrap();
    let braced = [under(&mut s, 64.0), under(&mut s, 72.0)];
    let made = s.execute("support.add_braces", &json!({ "ids": braced })).unwrap();
    assert_eq!(made["ids"].as_array().map(Vec::len), Some(1), "{made}");
    s.execute("model.label", &json!({ "id": slab })).unwrap();
    s.execute("label.preset.save", &json!({ "id": slab, "name": "Slab" })).unwrap();
    for kind in ["printer", "slicing", "resin"] {
        s.execute(&format!("{kind}.preset.save"), &json!({ "name": "Kept" })).unwrap();
    }
    s.execute("model.select", &json!({ "ids": [a] })).unwrap();
    s.execute("support.select", &json!({ "ids": [tip] })).unwrap();
    // Something for `edit.paste` to paste.
    s.execute("edit.copy", &json!({ "ids": [a] })).unwrap();
    let project = dir.join("fixture.rsup");
    std::fs::write(&project, resin_io::write_project(&s.scene.project()).unwrap()).unwrap();
    Fixture { session: s, path, project, a, b, tip, braced, labelled: slab }
}

/// Valid parameters for every command, run on the fixture. `None`: undo and redo, the history
/// itself, which `undo_and_redo_walk_the_history` covers, and opening a project, which starts a
/// fresh one (`opening_starts_a_fresh_history`). A new command needs a row here.
fn sample(id: &str, f: &Fixture) -> Option<Option<Value>> {
    let (a, b, tip) = (f.a, f.b, f.tip);
    Some(match id {
        "edit.copy" => Some(json!({ "ids": [b] })),
        "edit.paste" => Some(json!({})),
        "edit.redo" | "edit.undo" => None,
        "file.export_ctb" => Some(json!({ "path": f.project.with_file_name("plate.ctb"), "encryption_key": 0 })),
        "file.export_print" => Some(json!({ "path": f.project.with_file_name("plate.ctb") })),
        "file.import_stl" => Some(json!({ "path": f.path, "fit": false, "arrange": true })),
        "file.open" | "file.recover" => None,
        "file.save" => Some(json!({ "path": f.project.with_file_name("saved.rsup") })),
        "label.preset.delete" => Some(json!({ "name": "slab" })),
        "label.preset.list" => Some(json!({})),
        "label.preset.rename" => Some(json!({ "name": "slab", "to": "Raft" })),
        "label.preset.save" => Some(json!({ "id": f.labelled, "name": "Other" })),
        "model.arrange" => Some(json!({})),
        "model.delete" => Some(json!({ "id": a })),
        "model.duplicate" => Some(json!({ "ids": [a] })),
        "model.duplicate.many" => Some(json!({ "ids": [a, b], "count": 3, "rearrange": true })),
        "model.label" => Some(json!({ "id": b, "text": "B\n2", "side": "left", "size": 4, "margin": 2 })),
        "model.label.delete" => Some(json!({ "id": f.labelled })),
        "model.lift" => Some(json!({ "lifted": true })),
        "model.list" | "support.list" | "scene.clear" | "support.clear" => Some(json!({})),
        "scene.lift_height" => Some(json!({ "height": 8 })),
        "model.move" => Some(json!({ "by": [1, 2, 3] })),
        "model.place" => Some(json!({ "models": [{ "id": b, "position": [0, 40, 5], "rotation": [0, 0, 30], "scale": [2, 1, 1] }] })),
        "model.reload" => Some(json!({ "id": a })),
        "model.rename" => Some(json!({ "id": a, "name": " Part A " })),
        "model.rotate" => Some(json!({ "degrees": [0, 90, 0] })),
        "model.scale" => Some(json!({ "factors": 1.5 })),
        "model.select" => Some(json!({ "ids": [b] })),
        "model.slicing" => Some(json!({ "ids": [a, b], "set": { "blur_passes": 2, "dither_xy": true } })),
        "model.visibility" => Some(json!({ "ids": [a], "visible": false })),
        "print.configure" => {
            Some(json!({ "printer": { "name": "Other", "mirror_x": true }, "layers": { "height": 0.03 }, "slicing": { "anti_aliasing": 4 } }))
        }
        "print.settings" | "print.slice" => Some(json!({})),
        "printer.preset.delete" | "resin.preset.delete" | "slicing.preset.delete" => Some(json!({ "name": "kept" })),
        "printer.preset.list" | "resin.preset.list" | "slicing.preset.list" => Some(json!({})),
        "printer.preset.rename" | "resin.preset.rename" | "slicing.preset.rename" => Some(json!({ "name": "kept", "to": "Mine" })),
        "printer.preset.save" | "resin.preset.save" | "slicing.preset.save" => Some(json!({ "name": "Other" })),
        "support.add" => Some(json!({ "model": b, "point": [35, 5, 0], "parent": tip })),
        "support.add_braces" => Some(json!({ "ids": f.braced, "pattern": "cross", "angle": 60 })),
        "support.add_line" => Some(json!({ "from": tip, "to": { "model": a, "point": [9, 9, 0] }, "spacing": 2 })),
        "support.delete" => Some(json!({ "ids": [tip] })),
        "support.move_tip" => Some(json!({ "support": tip, "model": b, "point": [35, 5, 0] })),
        "support.configure" => {
            Some(json!({ "preset": "light", "active": "heavy", "tip": { "contact_diameter": 0.3 }, "raft": { "enabled": false } }))
        }
        "support.assign_preset" => Some(json!({ "preset": "heavy", "ids": [tip] })),
        "support.reset_preset" => Some(json!({ "preset": "medium" })),
        "support.reset_raft" => Some(json!({})),
        "support.place_joints" => Some(json!({ "joints": [{ "support": tip, "joint": 0, "position": [6, 5, 3] }] })),
        "support.reset_route" => Some(json!({ "ids": [tip] })),
        "support.select" => Some(json!({ "parts": [{ "support": tip, "joint": 0 }], "mode": "add" })),
        "support.settings" => Some(json!({})),
        "view.fit" => Some(json!({ "aspect": 1.5 })),
        "view.projection" => Some(json!({ "mode": "toggle" })),
        "view.standard" => Some(json!({ "view": "top" })),
        _ => return None,
    })
}

/// Every command that changes the scene is one undo step that puts back exactly what was there,
/// selection included, and redo makes it again; one that changes only the selection or the view
/// makes no step. A command without a `sample` row fails here.
#[test]
fn every_scene_change_is_undoable() {
    let dir = temp_dir("undoable");
    let f0 = fixture(&dir);
    for spec in commands() {
        let row = sample(spec.id, &f0).unwrap_or_else(|| panic!("{}: add a row to `sample` in crates/engine/src/tests.rs", spec.id));
        let Some(params) = row else {
            assert!(!spec.undoable, "{} runs the history, so it can't be a step of it", spec.id);
            continue;
        };
        let mut f = fixture(&dir);
        let s = &mut f.session;
        let (before, depth) = (fingerprint(s), s.undo_depth());
        let changed_from = content(s);
        s.execute(spec.id, &params).unwrap_or_else(|e| panic!("{} {params}: {e}", spec.id));
        let after = fingerprint(s);
        if content(s) == changed_from {
            assert_eq!(s.undo_depth(), depth, "{} changed nothing in the scene but made an undo step", spec.id);
            continue;
        }
        if spec.across_history {
            // Its own tests check the history follows it (`label_presets_are_saved_…`).
            assert_eq!(s.undo_depth(), depth, "{} reaches across the history, so it makes no step", spec.id);
            continue;
        }
        assert!(spec.undoable, "{} changes the scene but is noundo", spec.id);
        assert_eq!(s.undo_depth(), depth + 1, "{} changed the scene without one undo step (does its Scene method bump the revision?)", spec.id);
        assert_eq!(s.undo_command(), Some(spec.id));
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(fingerprint(s), before, "{}: undo did not put the scene back", spec.id);
        s.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(fingerprint(s), after, "{}: redo did not make it again", spec.id);
    }
    std::fs::remove_dir_all(dir).ok();
}

/// A model's own slicing settings: set and cleared by key, refused out of range, kept with copies
/// and in project files, and given to the slicer with its supports'.
#[test]
fn a_models_slicing_settings_go_with_it_and_its_supports() {
    let dir = temp_dir("model-slicing");
    let f = fixture(&dir);
    let (mut s, a, b) = (f.session, f.a, f.b);
    let own = |s: &Session, id: u64| s.scene.model(id).unwrap().slicing;
    assert!(s.execute("model.slicing", &json!({ "ids": [a], "set": { "anti_aliasing": 3 } })).is_err());
    assert!(s.execute("model.slicing", &json!({ "ids": [a], "set": { "dither_z": 1 } })).is_err());
    assert!(s.execute("model.slicing", &json!({ "ids": [a], "clear": ["height"] })).is_err());
    assert!(own(&s, a).is_empty(), "a refused edit changes nothing");

    let stamp = s.slice_stamp();
    let r = s.execute("model.slicing", &json!({ "set": { "blur_passes": 2, "dither_xy": true, "gamma": 0.5 } })).unwrap();
    assert_eq!(r["models"], json!([{ "id": a, "slicing": { "blur_passes": 2, "dither_xy": true, "gamma": 0.5 } }]), "the selected model");
    assert_ne!(s.slice_stamp(), stamp, "a job sliced before is stale");
    let depth = s.undo_depth();
    s.execute("model.slicing", &json!({ "ids": [a], "set": { "gamma": 0.5 } })).unwrap();
    assert_eq!(s.undo_depth(), depth, "the same again is no step");
    s.execute("model.slicing", &json!({ "ids": [a], "clear": ["gamma"] })).unwrap();
    assert_eq!(own(&s, a).keys().collect::<Vec<_>>(), ["blur_passes", "dither_xy"]);
    assert!(own(&s, b).is_empty());
    assert_eq!(s.execute("model.list", &json!({})).unwrap()["models"][0]["slicing"], json!({ "blur_passes": 2, "dither_xy": true }));

    // The model and its support take them; the other model, the slab and its braced supports the
    // plate's. Lifted, so the support under it reaches the plate and is printed.
    s.execute("model.lift", &json!({ "ids": [a], "lifted": true })).unwrap();
    let (input, _) = s.slice_input();
    let plate = s.print_config().settings.slicing;
    let mine = SlicingOverride { blur_passes: Some(2), dither_xy: Some(true), ..SlicingOverride::default() }.apply(&plate);
    let kinds: Vec<(SolidKind, Option<Slicing>)> = input.solids.iter().map(|x| (x.kind, x.slicing)).collect();
    assert_eq!(kinds.iter().filter(|k| k.1 == Some(mine)).map(|k| k.0).collect::<Vec<_>>(), [SolidKind::Model, SolidKind::Support]);
    assert!(kinds.iter().filter(|k| k.1 != Some(mine)).all(|k| k.1.is_none()));

    // A copy has them, so has a saved and reopened project.
    s.execute("edit.copy", &json!({ "ids": [a] })).unwrap();
    let copy = s.execute("edit.paste", &json!({})).unwrap()["ids"][0].as_u64().unwrap();
    assert_eq!(own(&s, copy), own(&s, a));
    let path = dir.join("slicing.rsup");
    s.execute("file.save", &json!({ "path": path })).unwrap();
    let mut t = Session::new();
    t.execute("file.open", &json!({ "path": path })).unwrap();
    let kept: Vec<SlicingOverride> = t.scene.models().iter().map(|m| m.slicing).filter(|o| !o.is_empty()).collect();
    assert_eq!(kept, [own(&s, a), own(&s, a)]);

    s.execute("model.slicing", &json!({ "ids": [a, copy], "clear": "all" })).unwrap();
    assert!(own(&s, a).is_empty() && own(&s, copy).is_empty());
    std::fs::remove_dir_all(dir).ok();
}

/// A model's label: given one with its number, changed field by field, refused out of range or
/// for no one model, kept with copies and in project files, taken away; printed past its
/// supports' farthest foot on its side, beside the raft, with the plate's slicing settings.
#[test]
fn a_models_label_is_printed_beside_its_raft_and_goes_with_it() {
    let dir = temp_dir("model-label");
    let f = fixture(&dir);
    let (mut s, a, b) = (f.session, f.a, f.b);
    let label = |s: &Session, id: u64| s.scene.model(id).unwrap().label.clone();
    s.execute("model.select", &json!({ "ids": [a, b] })).unwrap();
    assert!(s.execute("model.label", &json!({})).is_err(), "two models selected");
    for bad in [
        json!({ "size": 0.5 }),
        json!({ "depth": 20 }),
        json!({ "margin": -1 }),
        json!({ "side": "up" }),
        json!({ "text": "a\tb" }),
        json!({ "font": "x" }),
    ] {
        let mut p = bad.clone();
        p["id"] = json!(a);
        assert!(s.execute("model.label", &p).is_err(), "{p}");
    }
    assert_eq!(label(&s, a), None, "a refused edit changes nothing");

    s.execute("model.select", &json!({ "ids": [a] })).unwrap();
    let depth = s.undo_depth();
    let r = s.execute("model.label", &json!({})).unwrap();
    assert_eq!(r["label"], json!({ "text": "1", "side": "front", "size": 2.0, "depth": 0.5, "margin": 1.0 }), "the first model's number");
    assert_eq!(s.undo_depth(), depth + 1);
    s.execute("model.label", &json!({ "side": "back", "size": 6, "margin": 1.8 })).unwrap();
    s.execute("model.label", &json!({ "text": "A\n1" })).unwrap();
    let want = resin_geom::Label { text: "A\n1".into(), side: resin_geom::LabelSide::Back, size: 6.0, depth: 0.5, margin: 1.8, preset: None };
    assert_eq!(label(&s, a), Some(want.clone()), "what is left out is kept");
    let depth = s.undo_depth();
    s.execute("model.label", &json!({ "size": 6 })).unwrap();
    assert_eq!(s.undo_depth(), depth, "the same again is no step");
    assert_eq!(s.execute("model.list", &json!({})).unwrap()["models"][0]["label"]["side"], json!("back"));

    // Lifted, the support under it reaches the plate: the label stands past its foot, towards +Y,
    // a plate as thick as the raft and letters standing out of it.
    s.execute("model.lift", &json!({ "ids": [a], "lifted": true })).unwrap();
    let (input, _) = s.slice_input();
    let preset = s.support_settings().current();
    let routes: Vec<(u64, crate::Route)> = s.scene.supports().iter().map(|t| (t.model, route(&s.scene, t, &preset))).collect();
    let sites = label_sites(&s.scene, routes.iter().map(|(m, r)| (*m, r)));
    assert_eq!(sites.iter().map(|(l, _)| l.text.as_str()).collect::<Vec<_>>(), ["A\n1", "3"], "the slab's too");
    // Each model's letters on its own raft.
    let own = label_triangles(&sites[..1], &preset);
    for one in sites.chunks(1) {
        let letters = label_triangles(one, &preset);
        assert!(
            input.solids.iter().any(|x| x.kind == SolidKind::Support && x.slicing.is_none() && x.triangles == letters),
            "printed with the plate's settings"
        );
    }
    let b0 = resin_geom::Mesh::new(label_triangles(&sites[..1], &preset)).bounds();
    let foot = route(&s.scene, &s.scene.supports()[0], &preset).pillar.last().copied().unwrap();
    let r = preset.pillar_base.diameter / 2.0;
    // The letters start their margin (1.8 mm) past the base.
    assert!((b0.min.y - (foot.y + r + 1.8)).abs() < 0.05, "{b0:?} {foot:?}");
    assert!((b0.min.z - preset.raft.thickness / 2.0).abs() < 1e-4 && (b0.max.z - (preset.raft.thickness + 0.5)).abs() < 1e-4, "{b0:?}");
    // The raft comes just before the letters.
    let at = input.solids.iter().position(|x| x.triangles == own).unwrap();
    let raft = &input.solids[at - 1];
    let rb = resin_geom::Mesh::new(raft.triangles.clone()).bounds();
    assert!(rb.max.y > b0.max.y + 0.95, "the raft reaches round the letters: {rb:?} {b0:?}");
    let before = input.solids.len();
    s.execute("support.configure", &json!({ "raft": { "enabled": false } })).unwrap();
    assert_eq!(s.slice_input().0.solids.len(), before - 4, "neither rafts nor labels without a raft");
    s.execute("support.configure", &json!({ "raft": { "enabled": true } })).unwrap();

    // A copy has it, so has a saved and reopened project.
    s.execute("edit.copy", &json!({ "ids": [a] })).unwrap();
    let copy = s.execute("edit.paste", &json!({})).unwrap()["ids"][0].as_u64().unwrap();
    assert_eq!(label(&s, copy), Some(want.clone()));
    let path = dir.join("label.rsup");
    s.execute("file.save", &json!({ "path": path })).unwrap();
    let mut t = Session::new();
    t.execute("file.open", &json!({ "path": path })).unwrap();
    assert_eq!(t.scene.models().iter().filter(|m| m.label.as_ref() == Some(&want)).count(), 2);

    let depth = s.undo_depth();
    s.execute("model.label.delete", &json!({ "id": copy })).unwrap();
    assert_eq!((label(&s, copy), s.undo_depth()), (None, depth + 1));
    s.execute("model.label.delete", &json!({ "id": copy })).unwrap();
    assert_eq!(s.undo_depth(), depth + 1, "nothing to take away is no step");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(label(&s, copy), Some(want));
    std::fs::remove_dir_all(dir).ok();
}

/// Label presets: saved from a model's label, applied to another, its settings followed live by
/// every model of the scene using it; deleted, the models keep a copy and come back with a new
/// preset of the name; renamed, they follow the new name. Saving, renaming and deleting are no
/// undo step, and no undo takes back what they did to the labels. The presets are never an undo step; the models' labels are.
#[test]
fn label_presets_are_saved_applied_followed_and_deleted() {
    let dir = temp_dir("label-presets");
    let f = fixture(&dir);
    let (mut s, a, b, slab) = (f.session, f.a, f.b, f.labelled);
    let label = |s: &Session, id: u64| s.scene.model(id).unwrap().label.clone();
    let names = |s: &Session| s.presets().label.presets().iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&s), ["Slab"], "the fixture's");
    assert!(s.execute("label.preset.save", &json!({ "id": a, "name": "Cal" })).is_err(), "a has no label");
    assert!(s.execute("label.preset.save", &json!({ "id": slab, "name": "SLAB" })).is_err(), "names are unique ignoring case");
    assert!(s.execute("label.preset.save", &json!({ "id": slab, "name": " Cal" })).is_err());
    assert!(s.execute("label.preset.save", &json!({ "id": slab, "name": "" })).is_err());
    assert!(s.execute("model.label", &json!({ "id": a, "preset": "nope" })).is_err());
    assert_eq!(label(&s, a), None, "a refused preset changes nothing");

    s.execute("model.label", &json!({ "id": a, "text": "A0", "size": 4, "side": "left" })).unwrap();
    s.execute("model.label", &json!({ "id": a, "text": "A" })).unwrap();
    let depth = s.undo_depth();
    let r = s.execute("label.preset.save", &json!({ "id": a, "name": "Cal" })).unwrap();
    assert_eq!(r["preset"], json!({ "name": "Cal", "size": 4.0, "depth": 0.5, "margin": 1.0 }), "no side: each label keeps its own");
    assert_eq!(label(&s, a).unwrap().preset.as_deref(), Some("Cal"), "the label follows it");
    assert_eq!(s.undo_depth(), depth, "saving is no step, nor is the link");
    // The link reaches the history wherever the label had these settings: undoing the text keeps it.
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!((label(&s, a).unwrap().text.as_str(), label(&s, a).unwrap().preset.as_deref()), ("A0", Some("Cal")));
    s.execute("edit.redo", &json!({})).unwrap();
    assert_eq!((label(&s, a).unwrap().text.as_str(), label(&s, a).unwrap().preset.as_deref()), ("A", Some("Cal")));
    assert_eq!(names(&s), ["Cal", "Slab"], "sorted");
    assert_eq!(s.execute("label.preset.list", &json!({})).unwrap()["presets"][0]["size"], json!(4.0));

    // Applied to b, which gets a label with its number, the preset's settings and its own text and side.
    s.execute("model.label", &json!({ "id": b, "preset": "cal" })).unwrap();
    let lb = label(&s, b).unwrap();
    assert_eq!((lb.text.as_str(), lb.side, lb.size, lb.preset.as_deref()), ("2", resin_geom::LabelSide::Front, 4.0, Some("Cal")));
    // A side is b's alone: no step for a, nor any follower.
    let r = s.execute("model.label", &json!({ "id": b, "side": "right" })).unwrap();
    assert_eq!((r["followers"].clone(), label(&s, a).unwrap().side), (json!([]), resin_geom::LabelSide::Left));

    // Edited through b: the preset and a follow, in the same step; the slab, on another preset, does not.
    let slab_before = label(&s, slab);
    let depth = s.undo_depth();
    let r = s.execute("model.label", &json!({ "id": b, "size": 6, "depth": 1 })).unwrap();
    assert_eq!(r["followers"], json!([a]));
    assert_eq!(s.undo_depth(), depth + 1);
    assert_eq!((label(&s, a).unwrap().size, label(&s, a).unwrap().depth, label(&s, a).unwrap().text), (6.0, 1.0, "A".into()));
    assert_eq!(s.presets().label.find("Cal").map(|p| (p.settings.size, p.settings.depth)), Some((6.0, 1.0)));
    assert_eq!(label(&s, slab), slab_before);
    // Text is the model's own; setting a preset's value again is no step.
    let depth = s.undo_depth();
    let r = s.execute("model.label", &json!({ "id": b, "text": "B" })).unwrap();
    assert_eq!((r["followers"].clone(), label(&s, a).unwrap().text), (json!([]), "A".into()));
    s.execute("model.label", &json!({ "id": b, "size": 6 })).unwrap();
    assert_eq!(s.undo_depth(), depth + 1);

    // Undone, the models go back; the preset, the user's own, stays. The next edit of a setting
    // makes the preset the label's settings again.
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(label(&s, a).unwrap().size, 4.0);
    assert_eq!(s.presets().label.find("Cal").map(|p| p.settings.size), Some(6.0));
    s.execute("model.label", &json!({ "id": a, "margin": 2 })).unwrap();
    assert_eq!(s.presets().label.find("Cal").map(|p| (p.settings.size, p.settings.margin)), Some((4.0, 2.0)));
    assert_eq!(label(&s, b).unwrap().margin, 2.0, "b follows");
    // Unlinked, b changes alone.
    s.execute("model.label", &json!({ "id": b, "preset": null, "size": 9 })).unwrap();
    assert_eq!((label(&s, a).unwrap().size, label(&s, b).unwrap().preset), (4.0, None));

    // Deleted: the labels keep their settings and the name; a preset of the name takes them back.
    let depth = s.undo_depth();
    s.execute("label.preset.delete", &json!({ "name": "CAL" })).unwrap();
    assert_eq!((names(&s), s.undo_depth()), (vec!["Slab".to_string()], depth), "no step");
    assert!(s.execute("label.preset.delete", &json!({ "name": "Cal" })).is_err());
    let la = label(&s, a).unwrap();
    assert_eq!((la.size, la.preset.as_deref()), (4.0, Some("Cal")));
    let r = s.execute("model.label", &json!({ "id": a, "size": 5 })).unwrap();
    assert_eq!(r["followers"], json!([]), "no preset of the name, nothing follows");
    s.execute("label.preset.save", &json!({ "id": a, "name": "Cal" })).unwrap();
    s.execute("model.label", &json!({ "id": a, "size": 3 })).unwrap();
    assert_eq!(s.presets().label.find("Cal").map(|p| p.settings.size), Some(3.0));

    // Renamed: every label following it follows the new name, with no step; another preset's name
    // is refused, a change of case is not. The history follows the new name too: no undo or redo
    // brings the old one back.
    s.execute("model.label", &json!({ "id": b, "preset": "Cal" })).unwrap();
    assert!(s.execute("label.preset.rename", &json!({ "name": "Cal", "to": "slab" })).is_err());
    assert!(s.execute("label.preset.rename", &json!({ "name": "Nope", "to": "Other" })).is_err());
    let depth = s.undo_depth();
    let r = s.execute("label.preset.rename", &json!({ "name": "cal", "to": "Calibration" })).unwrap();
    assert_eq!((r["relinked"].clone(), s.undo_depth()), (json!([a, b]), depth));
    assert_eq!(names(&s), ["Calibration", "Slab"]);
    assert_eq!((label(&s, a).unwrap().preset.as_deref(), label(&s, a).unwrap().size), (Some("Calibration"), 3.0));
    let r = s.execute("label.preset.rename", &json!({ "name": "Calibration", "to": "CALIBRATION" })).unwrap();
    assert_eq!((r["preset"]["name"].clone(), s.undo_depth()), (json!("CALIBRATION"), depth));
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(
        (label(&s, a).unwrap().preset.as_deref(), label(&s, b).unwrap().preset),
        (Some("CALIBRATION"), None),
        "b's link undone, a's name kept"
    );
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(label(&s, a).unwrap().preset.as_deref(), Some("CALIBRATION"), "further back too");
    s.execute("edit.redo", &json!({})).unwrap();
    s.execute("edit.redo", &json!({})).unwrap();
    assert_eq!(label(&s, b).unwrap().preset.as_deref(), Some("CALIBRATION"), "and forward");
    s.execute("label.preset.rename", &json!({ "name": "Calibration", "to": "Cal" })).unwrap();
    assert_eq!(s.execute("model.label", &json!({ "id": a, "size": 3.5 })).unwrap()["followers"], json!([b]), "followed");

    // A copy and a saved project follow it by name.
    let path = dir.join("presets.rsup");
    s.execute("file.save", &json!({ "path": path })).unwrap();
    let mut t = Session::new();
    t.execute("file.open", &json!({ "path": path })).unwrap();
    assert_eq!(t.scene.models().iter().filter_map(|m| m.label.as_ref()?.preset.clone()).collect::<Vec<_>>(), ["Cal", "Cal", "Slab"]);
    std::fs::remove_dir_all(dir).ok();
}

/// A copied model pastes with its supports and lift, beside the others on the plate and selected,
/// as one step; still after the original is deleted, and as often as asked.
#[test]
fn copied_models_paste_with_their_supports_beside_the_others() {
    let dir = temp_dir("paste");
    let path = write_cube_stl(&dir);
    let mut s = Session::new();
    assert!(s.execute("edit.paste", &json!({})).is_err(), "nothing copied yet");
    assert!(s.execute("edit.copy", &json!({})).is_err(), "nothing selected");
    let a = s.execute("file.import_stl", &json!({ "path": path, "arrange": true })).unwrap()["id"].as_u64().unwrap();
    s.execute("model.lift", &json!({ "lifted": true, "ids": [a] })).unwrap();
    let tip_at = s.scene.model(a).unwrap().bounds.min;
    s.execute("support.add", &json!({ "model": a, "point": [tip_at.x + 5.0, tip_at.y + 5.0, tip_at.z] })).unwrap();
    s.execute("model.select", &json!({ "ids": [a] })).unwrap();
    let depth = s.undo_depth();
    assert_eq!(s.execute("edit.copy", &json!({})).unwrap()["copied"], json!(1));
    assert_eq!(s.undo_depth(), depth, "copying is no step");
    assert!(s.can_paste());

    let r = s.execute("edit.paste", &json!({})).unwrap();
    assert_eq!(s.undo_depth(), depth + 1);
    let ids: Vec<u64> = r["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    let [copy] = ids[..] else { panic!("{r}") };
    assert_eq!(r["beside"], json!([]));
    assert_eq!(s.scene.selected_models.iter().copied().collect::<Vec<_>>(), vec![copy]);
    let (m, orig) = (s.scene.model(copy).unwrap(), s.scene.model(a).unwrap());
    assert!(m.lifted && std::sync::Arc::ptr_eq(&m.mesh, &orig.mesh) && m.name == orig.name);
    assert!((m.bounds.min.z - s.scene.lift_height()).abs() < 1e-9, "at the lift height: {:?}", m.bounds);
    let (fa, fc, plate) = (footprint_of(&s, a), footprint_of(&s, copy), plate_of(&s));
    assert!(on(&fc, &plate), "{fc:?}");
    assert!(fc.min[0] >= fa.max[0] || fa.min[0] >= fc.max[0] || fc.min[1] >= fa.max[1] || fa.min[1] >= fc.max[1], "apart: {fa:?} {fc:?}");
    let tips: Vec<&crate::Support> = s.scene.supports().iter().filter(|t| t.model == copy).collect();
    let [t] = tips[..] else { panic!("one support on the copy: {:?}", s.scene.supports()) };
    let shift = m.placement.position - orig.placement.position;
    let want = s.scene.supports().iter().find(|t| t.model == a).unwrap().tip + shift;
    assert!((t.tip - want).len() < 1e-6, "the tip moved with the copy: {:?} {want:?}", t.tip);

    s.execute("edit.undo", &json!({})).unwrap();
    assert!(s.scene.model(copy).is_none() && s.scene.supports().len() == 1);

    // The clipboard holds the model itself: deleted, it still pastes, and again.
    s.execute("model.delete", &json!({ "id": a })).unwrap();
    let first = s.execute("edit.paste", &json!({})).unwrap()["ids"][0].as_u64().unwrap();
    let second = s.execute("edit.paste", &json!({})).unwrap()["ids"][0].as_u64().unwrap();
    assert_eq!(s.scene.models().len(), 2);
    assert_eq!(s.scene.supports().len(), 2);
    let (f1, f2) = (footprint_of(&s, first), footprint_of(&s, second));
    assert!(f1.min[0] >= f2.max[0] || f2.min[0] >= f1.max[0] || f1.min[1] >= f2.max[1] || f2.min[1] >= f1.max[1], "apart: {f1:?} {f2:?}");
    std::fs::remove_dir_all(dir).ok();
}

/// Regression: a model raised by hand (so not lifted) pasted at Z = 0, burying its supports.
/// A copy keeps the height it was copied at, with or without supports.
#[test]
fn a_raised_model_pastes_at_its_height() {
    let dir = temp_dir("paste-raised");
    let path = write_cube_stl(&dir);
    let mut s = Session::new();
    let bare = s.execute("file.import_stl", &json!({ "path": path, "arrange": true })).unwrap()["id"].as_u64().unwrap();
    let held = s.execute("file.import_stl", &json!({ "path": path, "arrange": true })).unwrap()["id"].as_u64().unwrap();
    s.execute("model.move", &json!({ "ids": [bare, held], "by": [0, 0, 7] })).unwrap();
    let tip_at = s.scene.model(held).unwrap().bounds.min;
    s.execute("support.add", &json!({ "model": held, "point": [tip_at.x + 5.0, tip_at.y + 5.0, tip_at.z] })).unwrap();

    for id in [bare, held] {
        assert!(!s.scene.model(id).unwrap().lifted);
        s.execute("edit.copy", &json!({ "ids": [id] })).unwrap();
        let copy = s.execute("edit.paste", &json!({})).unwrap()["ids"][0].as_u64().unwrap();
        let (m, orig) = (s.scene.model(copy).unwrap(), s.scene.model(id).unwrap());
        assert!((m.bounds.min.z - orig.bounds.min.z).abs() < 1e-9, "kept its height: {:?} {:?}", m.bounds, orig.bounds);
        assert!(!m.lifted);
        for (t, o) in s.scene.supports().iter().filter(|t| t.model == copy).zip(s.scene.supports().iter().filter(|t| t.model == id)) {
            assert!((t.tip.z - o.tip.z).abs() < 1e-9, "the tip kept its height: {:?} {:?}", t.tip, o.tip);
        }
    }
    assert_eq!(s.scene.supports().iter().filter(|t| t.model != held).count(), 1, "the support came with the copy");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn undo_and_redo_walk_the_history() {
    let dir = temp_dir("history");
    let path = write_cube_stl(&dir);
    let mut s = Session::new();
    assert!(matches!(s.execute("edit.undo", &json!({})), Err(EngineError::Failed(_))));
    assert!(matches!(s.execute("edit.redo", &json!({})), Err(EngineError::Failed(_))));

    let a = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].as_u64().unwrap();
    s.execute("model.move", &json!({ "ids": [a], "by": [10, 0, 0] })).unwrap();
    // Selecting, listing and the view make no step; the camera is not part of one.
    s.execute("model.select", &json!({ "ids": [a] })).unwrap();
    s.execute("model.list", &json!({})).unwrap();
    s.execute("view.standard", &json!({ "view": "top" })).unwrap();
    let cam = s.camera;
    assert_eq!(s.undo_depth(), 2);
    // A delete that removes nothing is no step either, nor placing a model where it is.
    s.execute("support.delete", &json!({})).unwrap();
    s.execute("model.place", &json!({ "models": [{ "id": a }] })).unwrap();
    assert_eq!(s.undo_depth(), 2);

    let rev = s.scene.revision();
    assert_eq!(s.execute("edit.undo", &json!({})).unwrap(), json!({ "undone": "Move", "command": "model.move" }));
    assert_eq!(s.scene.models()[0].bounds.min, Vec3::ZERO);
    assert_eq!(s.camera, cam);
    assert!(s.scene.revision() > rev, "a restored scene must not reuse a revision a cache has seen");
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(s.scene.models().is_empty());
    assert!(matches!(s.execute("edit.undo", &json!({})), Err(EngineError::Failed(_))));
    s.execute("edit.redo", &json!({})).unwrap();
    assert_eq!(s.redo_command(), Some("model.move"));

    // A new change drops what could be redone; an id is never given out twice.
    let b = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].as_u64().unwrap();
    assert_eq!(s.redo_command(), None);
    assert_ne!(a, b);
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    let c = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].as_u64().unwrap();
    assert!(c > b);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_step_groups_commands_and_a_tool_can_forget_its_own() {
    let dir = temp_dir("steps");
    let f = fixture(&dir);
    let (mut s, a, b) = (f.session, f.a, f.b);
    let depth = s.undo_depth();
    let before = fingerprint(&s);

    // A drag: one step, however many frames.
    s.begin_step();
    for x in 1..=5 {
        s.execute("model.place", &json!({ "models": [{ "id": a, "position": [x, 0, 0] }] })).unwrap();
    }
    s.end_step();
    assert_eq!(s.undo_depth(), depth + 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(fingerprint(&s), before);

    // A tool's Cancel: it puts the placements back, then its steps go.
    let mark = s.history_mark();
    let start: Vec<Value> = s.scene.models().iter().map(|m| json!({ "id": m.id, "position": m.placement.position })).collect();
    s.execute("model.place", &json!({ "models": [{ "id": a, "position": [1, 1, 1] }] })).unwrap();
    s.execute("model.place", &json!({ "models": [{ "id": b, "position": [2, 2, 2] }] })).unwrap();
    s.execute("model.place", &json!({ "models": start })).unwrap();
    assert!(s.forget_since(mark, "model.place"));
    assert_eq!(s.undo_depth(), depth);
    assert_eq!(fingerprint(&s), before);
    // Another command's step since the mark keeps them all.
    let mark = s.history_mark();
    s.execute("model.place", &json!({ "models": [{ "id": a, "position": [3, 3, 3] }] })).unwrap();
    s.execute("model.delete", &json!({ "id": b })).unwrap();
    assert!(!s.forget_since(mark, "model.place"));
    assert_eq!(s.undo_depth(), depth + 2);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_history_keeps_the_last_max_undo_steps() {
    let dir = temp_dir("max_undo");
    let f = fixture(&dir);
    let mut s = f.session;
    let mark = s.history_mark();
    for i in 0..crate::session::MAX_UNDO + 5 {
        s.execute("model.place", &json!({ "models": [{ "id": f.a, "position": [i, 0, 0] }] })).unwrap();
    }
    assert_eq!(s.undo_depth(), crate::session::MAX_UNDO);
    // The marks still find the steps made since, though the oldest have gone.
    assert!(s.forget_since(mark, "model.place"));
    assert_eq!(s.undo_depth(), 0);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn support_settings_merge_validate_and_round_trip() {
    use crate::{PillarShape, PresetId, SupportSettings};
    let mut s = Session::new();
    let all = s.execute("support.settings", &json!({})).unwrap();
    assert_eq!(all["active"], "medium");
    assert_eq!(all["light"]["tip"]["contact_shape"], "cone");
    // What the command lists is what storage reads back, unchanged.
    let (back, problems) = SupportSettings::from_stored(&all);
    assert_eq!((back, problems), (*s.support_settings(), vec![]));

    // A partial merge into the active preset touches only what it names.
    s.execute("support.configure", &json!({ "tip": { "length": 2.5 }, "pillar": { "shape": "prism", "segments": 6 } })).unwrap();
    let m = s.support_settings().medium;
    assert_eq!((m.tip.length, m.pillar.shape, m.pillar.segments), (2.5, PillarShape::Prism, 6));
    assert_eq!(m.tip.contact_diameter, PresetId::Medium.defaults().tip.contact_diameter);
    assert_eq!(s.support_settings().light, PresetId::Light.defaults().sizes());
    // `preset` defaults to the new active one; the raft is every preset's.
    s.execute("support.configure", &json!({ "active": "light", "raft": { "margin": 3 } })).unwrap();
    assert_eq!((s.support_settings().active, s.support_settings().raft.margin), (PresetId::Light, 3.0));
    assert_eq!(s.support_settings().preset(PresetId::Heavy).raft.margin, 3.0);
    s.execute("support.configure", &json!({ "raft": { "edge_angle": 60, "rim_height": 1.5, "merge_distance": 8 } })).unwrap();
    let raft = s.support_settings().raft;
    assert_eq!((raft.edge_angle, raft.rim_height, raft.merge_distance), (60.0, 1.5, 8.0));
    // 60° from vertical: tan 60° = 1.73 mm in per millimetre down, within the 3 mm margin.
    assert!((raft.slope() + 3f64.sqrt()).abs() < 1e-12, "an undercut widens going up: {}", raft.slope());
    // Negative leans the other way, wider on the plate, whatever the margin; 0 is straight.
    s.execute("support.configure", &json!({ "raft": { "edge_angle": -60 } })).unwrap();
    assert!((s.support_settings().raft.slope() - 3f64.sqrt()).abs() < 1e-12);
    s.execute("support.configure", &json!({ "raft": { "edge_angle": 0 } })).unwrap();
    assert_eq!(s.support_settings().raft.slope(), 0.0);
    // The 1 mm raft, undercut at 30° from vertical, would reach tan 30° = 0.58 mm in: under a 0.5 mm
    // margin it goes steeper and reaches in 0.5 mm; with none it is a straight wall.
    s.execute("support.configure", &json!({ "raft": { "edge_angle": 30, "margin": 0.5 } })).unwrap();
    let raft = s.support_settings().raft;
    assert!((raft.thickness * -raft.slope() - 0.5).abs() < 1e-12, "{}", raft.slope());
    s.execute("support.configure", &json!({ "raft": { "margin": 0 } })).unwrap();
    assert_eq!(s.support_settings().raft.slope(), 0.0);
    let (back, problems) = SupportSettings::from_stored(&s.execute("support.settings", &json!({})).unwrap());
    assert_eq!((back, problems), (*s.support_settings(), vec![]));

    // Rejections change nothing: bad types, ranges, names, and sizes that don't fit together.
    let before = *s.support_settings();
    for bad in [
        json!({ "tip": { "contact_diameter": -1 } }),
        json!({ "tip": { "contact_diameter": 1.0 } }),
        json!({ "tip": { "penetration": 0.8, "length": 0.5 } }),
        json!({ "pillar": { "diameter": 9.0 } }),
        json!({ "pillar": { "segments": 2 } }),
        json!({ "pillar": { "segments": 6.5 } }),
        json!({ "pillar": { "shape": "cube" } }),
        json!({ "tip": { "lenght": 2 } }),
        json!({ "raft": { "enabled": 1 } }),
        json!({ "raft": { "edge_angle": -70 } }),
        json!({ "raft": { "edge_angle": 70 } }),
        json!({ "raft": "on" }),
        json!({ "preset": "huge" }),
        json!({ "elevation": 5 }),
        json!([1]),
    ] {
        assert!(matches!(s.execute("support.configure", &bad), Err(EngineError::BadParams(_))), "{bad}");
        assert_eq!(*s.support_settings(), before, "{bad}");
    }
    assert!(s.set_support_settings(SupportSettings { light: PresetId::Heavy.defaults().sizes(), ..before }).is_ok());
    let mut broken = before;
    broken.heavy.tip.length = f64::NAN;
    assert!(s.set_support_settings(broken).is_err());

    // Restore defaults: one preset only, and not the raft; the raft's alone.
    s.execute("support.configure", &json!({ "preset": "heavy", "pillar_base": { "height": 2 }, "raft": { "thickness": 2 } })).unwrap();
    s.execute("support.reset_preset", &json!({ "preset": "heavy" })).unwrap();
    assert_eq!(s.support_settings().heavy, PresetId::Heavy.defaults().sizes());
    assert_eq!(s.support_settings().medium.tip.length, 2.5);
    assert_eq!(s.support_settings().raft.thickness, 2.0);
    s.execute("support.reset_raft", &json!({})).unwrap();
    assert_eq!(s.support_settings().raft, crate::Raft::default());
    assert_eq!(s.support_settings().medium.tip.length, 2.5);
    assert!(matches!(s.execute("support.reset_preset", &json!({ "preset": 3 })), Err(EngineError::BadParams(_))));
}

#[test]
fn stored_support_settings_fall_back_field_by_field() {
    use crate::{PresetId, SupportSettings};
    let stored = json!({
        "active": "heavy",
        "light": { "tip": { "length": 3.0, "contact_diameter": "big", "from_the_future": 1 }, "pillar": { "segments": 1000 } },
        "medium": { "tip": { "contact_diameter": 1.3 } },
        "heavy": 7,
        "extra": true,
    });
    let (s, mut problems) = SupportSettings::from_stored(&stored);
    problems.sort();
    assert_eq!(problems, ["heavy", "light.pillar.segments", "light.tip.contact_diameter", "medium"]);
    assert_eq!(s.active, PresetId::Heavy);
    assert_eq!(s.light.tip.length, 3.0);
    assert_eq!(s.light.tip.contact_diameter, PresetId::Light.defaults().tip.contact_diameter);
    assert_eq!(s.medium, PresetId::Medium.defaults().sizes(), "fields that read but don't fit together: the whole preset");
    assert!(s.validate().is_ok());
    // Through serde too, which is how preferences read it; nothing makes it fail.
    let s2: SupportSettings = serde_json::from_value(stored).unwrap();
    assert_eq!(s2, s);
    assert_eq!(serde_json::from_value::<SupportSettings>(json!("junk")).unwrap(), SupportSettings::default());
}

/// Each support follows the preset in use when it was made, a branch its parent's; editing a
/// preset resizes its supports alone, and assigning one is an undo step for a whole pillar. A tip
/// pointing straight down has its head `tip.length` below its contact: Medium's 2 mm, Light's
/// set to 1.5 mm.
#[test]
fn supports_follow_their_own_preset() {
    use crate::{PresetId, Scene};
    let mut s = Session::new();
    let m = s.scene.add("slab".into(), boxes(&[([0.0, 0.0, 10.0], [40.0, 20.0, 12.0])]));
    let add = |s: &mut Session, x: f64, parent: Option<u64>| {
        let p = json!({ "model": m, "point": [x, 10, 10], "normal": [0, 0, -1], "parent": parent });
        s.execute("support.add", &p).unwrap()["id"].as_u64().unwrap()
    };
    let a = add(&mut s, 5.0, None);
    s.execute("support.configure", &json!({ "active": "light", "tip": { "length": 1.5 } })).unwrap();
    let b = add(&mut s, 20.0, None);
    let c = add(&mut s, 8.0, Some(a));
    let listed = |s: &mut Session| -> Vec<(String, f64)> {
        let l = s.execute("support.list", &json!({})).unwrap();
        l["supports"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["preset"].as_str().unwrap().to_string(), t["path"][0][2].as_f64().unwrap() - t["path"][1][2].as_f64().unwrap()))
            .collect()
    };
    let near = |got: &[(String, f64)], want: &[(&str, f64)]| {
        got.len() == want.len() && got.iter().zip(want).all(|((p, l), (wp, wl))| p == wp && (l - wl).abs() < 1e-9)
    };
    // The branch's tip runs to its parent's head, 2 mm under the slab, whatever its own place.
    let got = listed(&mut s);
    assert!(near(&got, &[("medium", 2.0), ("light", 1.5), ("medium", 2.0)]), "{got:?}");

    // Editing Light resizes Light's supports alone, and is no step; the slice is stale. Picking
    // another preset to use leaves every placed support, and the slice, as they are.
    let depth = s.undo_depth();
    let stamp = s.slice_stamp();
    s.execute("support.configure", &json!({ "active": "heavy" })).unwrap();
    assert_eq!(s.slice_stamp(), stamp);
    s.execute("support.configure", &json!({ "preset": "light", "tip": { "length": 1.8 }, "active": "light" })).unwrap();
    assert_ne!(s.slice_stamp(), stamp);
    let got = listed(&mut s);
    assert!(near(&got, &[("medium", 2.0), ("light", 1.8), ("medium", 2.0)]), "{got:?}");
    assert_eq!(s.undo_depth(), depth);

    // Assigning the selected support takes its branch along: one step, undone and redone.
    s.execute("support.select", &json!({ "ids": [a] })).unwrap();
    let r = s.execute("support.assign_preset", &json!({})).unwrap();
    assert_eq!((r["changed"].clone(), r["preset"].clone()), (json!([a, c]), json!("light")));
    let got = listed(&mut s);
    assert!(near(&got, &[("light", 1.8), ("light", 1.8), ("light", 1.8)]), "{got:?}");
    assert_eq!((s.undo_depth(), s.undo_command()), (depth + 1, Some("support.assign_preset")));
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(near(&listed(&mut s), &[("medium", 2.0), ("light", 1.8), ("medium", 2.0)]));
    s.execute("edit.redo", &json!({})).unwrap();
    // Nothing to change: no step. A branch named stands for its whole pillar.
    assert_eq!(s.execute("support.assign_preset", &json!({ "ids": [b] })).unwrap()["changed"], json!([]));
    assert_eq!(s.undo_depth(), depth + 1);
    assert_eq!(s.execute("support.assign_preset", &json!({ "ids": [c], "preset": "heavy" })).unwrap()["changed"], json!([a, c]));
    for bad in [json!({ "preset": "huge" }), json!({ "ids": [999] }), json!({ "ids": "all" }), json!({ "preset": 1 })] {
        assert!(matches!(s.execute("support.assign_preset", &bad), Err(EngineError::BadParams(_))), "{bad}");
    }
    let presets = |scene: &Scene| scene.supports().iter().map(|t| t.preset).collect::<Vec<_>>();
    assert_eq!(presets(&s.scene), [PresetId::Heavy, PresetId::Light, PresetId::Heavy]);
    // Shared by several presets: a raft is sized by the widest base, a brace by the thicker pillar,
    // both on the one raft.
    let set = *s.support_settings();
    let raft = set.raft_preset([PresetId::Light, PresetId::Heavy, PresetId::Medium]);
    assert_eq!((raft.pillar_base, raft.raft), (set.heavy.pillar_base, set.raft));
    assert_eq!(set.brace_preset(PresetId::Light, PresetId::Medium).pillar, set.medium.pillar);
    assert_eq!(set.raft_preset([]).pillar_base, set.current().pillar_base, "none: the one in use");

    // A project keeps them; one from before names none and its supports follow the one given.
    let mut back = Scene::default();
    back.adopt(s.scene.project(), PresetId::Medium).unwrap();
    assert_eq!(presets(&back), presets(&s.scene));
    let mut old = s.scene.project();
    for t in &mut old.supports {
        t.preset = None;
    }
    back.adopt(old, PresetId::Light).unwrap();
    assert_eq!(presets(&back), [PresetId::Light; 3]);
    // A branch follows its parent's, whatever the file says.
    let mut odd = s.scene.project();
    odd.supports[2].preset = Some("medium".into());
    back.adopt(odd, PresetId::Light).unwrap();
    assert_eq!(presets(&back), presets(&s.scene));
    let mut junk = s.scene.project();
    junk.supports[1].preset = Some("huge".into());
    assert!(back.adopt(junk, PresetId::Light).is_err());
}

/// Settings stored when each preset had its own raft keep what was built: the raft of the preset
/// in use, as stored over that preset's old defaults (Heavy's: 1.4 mm thick, 2.5 mm margin).
#[test]
fn settings_stored_with_a_raft_per_preset_take_the_one_in_use() {
    use crate::{Raft, SupportSettings};
    let (s, problems) = SupportSettings::from_stored(
        &json!({ "active": "heavy", "heavy": { "raft": { "margin": 4.0 } }, "light": { "raft": { "thickness": 3.0 } } }),
    );
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!((s.raft.thickness, s.raft.margin, s.raft.merge_distance), (1.4, 4.0, 6.0));
    let (s, _) = SupportSettings::from_stored(&json!({ "active": "light" }));
    assert_eq!((s.raft.thickness, s.raft.margin, s.raft.merge_distance), (0.6, 1.5, 4.0));
    // Stored since: the one raft, whatever the presets say.
    let (s, problems) = SupportSettings::from_stored(
        &json!({ "active": "heavy", "heavy": { "raft": { "margin": 4.0 } }, "raft": { "thickness": 2.0, "edge_angle": "steep" } }),
    );
    assert_eq!(problems, ["raft.edge_angle"]);
    assert_eq!(s.raft, Raft { thickness: 2.0, ..Raft::default() });
    assert_eq!(SupportSettings::from_stored(&json!(null)).0.raft, Raft::default());
}

#[test]
fn support_settings_are_never_an_undo_step() {
    let dir = temp_dir("settings_undo");
    let f = fixture(&dir);
    let mut s = f.session;
    s.execute("support.add", &json!({ "model": f.a, "point": [2, 2, 0] })).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    let (undo, redo) = (s.undo_depth(), s.redo_depth());
    s.execute("support.configure", &json!({ "tip": { "length": 2.2 } })).unwrap();
    s.execute("support.reset_preset", &json!({ "preset": "light" })).unwrap();
    assert_eq!((s.undo_depth(), s.redo_depth()), (undo, redo), "no step, and redo is kept");
    let settings = *s.support_settings();
    s.execute("edit.redo", &json!({})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("support.delete", &json!({ "ids": [f.tip] })).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(*s.support_settings(), settings, "undoing support edits leaves the settings alone");
    // A failing command leaves them as they were.
    assert!(s.execute("support.configure", &json!({ "tip": { "length": 2.4 }, "pillar": { "segments": 0 } })).is_err());
    assert_eq!(*s.support_settings(), settings);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn print_config_merges_validates_and_round_trips() {
    use crate::PrintConfig;
    use resin_slice::PrinterProfile;
    let mut s = Session::new();
    let all = s.execute("print.settings", &json!({})).unwrap();
    assert_eq!((&all["printer"]["name"], &all["printer"]["mirror_x"]), (&json!("Elegoo Saturn 2"), &json!(true)), "the bundled Saturn 2");
    assert_eq!(all["printer"]["resolution_x"], 7680);
    assert_eq!(all["layers"]["height"], 0.05);
    assert_eq!(all["exposure"]["bottom"], 30.0);
    // What the command lists is what storage reads back, unchanged.
    assert_eq!(PrintConfig::from_stored(&all), (s.print_config().clone(), vec![]));

    // A partial patch changes only what it names.
    s.execute("print.configure", &json!({ "exposure": { "normal": 2.5 } })).unwrap();
    let mut expected = PrintConfig::default();
    expected.settings.exposure.normal = 2.5;
    assert_eq!(*s.print_config(), expected);
    s.execute(
        "print.configure",
        &json!({ "printer": { "name": "Mars 4", "mirror_y": true, "display_x": 200, "ctb_format": "v2" }, "slicing": { "anti_aliasing": 8, "exact": true, "gamma": 0.6, "anti_aliasing_z": 4, "blur_radius": 2, "blur_passes": 3, "dither_z": true, "dither_xy": true, "dither_floor": 90, "dither_max_angle": 12.5 } }),
    )
    .unwrap();
    let c = s.print_config();
    assert_eq!((c.printer.name.as_str(), c.printer.mirror_y, c.printer.display_x), ("Mars 4", true, 200.0));
    assert_eq!((c.printer.mirror_x, c.printer.display_y, c.printer.ctb_format), (true, 123.12, resin_slice::CtbFormat::V2));
    assert_eq!((c.settings.slicing.anti_aliasing, c.settings.exposure.normal), (8, 2.5));
    assert_eq!((c.settings.slicing.exact, c.settings.slicing.gamma), (true, 0.6));
    assert_eq!((c.settings.slicing.anti_aliasing_z, c.settings.slicing.blur_radius, c.settings.slicing.blur_passes), (4, 2, 3));
    assert_eq!((c.settings.slicing.dither_z, c.settings.slicing.dither_xy, c.settings.slicing.dither_floor), (true, true, 90));
    assert_eq!(c.settings.slicing.dither_max_angle, 12.5);
    s.execute("print.configure", &json!({ "motion": { "dynamic_lift": true, "lift_area_small": 5, "lift_area_large": 250, "lift_distance_slow_small": 1.5, "lift_speed_slow_small": 200 } })).unwrap();
    let m = s.print_config().settings.motion;
    assert_eq!(
        (m.dynamic_lift, m.lift_area_small, m.lift_area_large, m.lift_distance_slow_small, m.lift_speed_slow_small),
        (true, 5.0, 250.0, 1.5, 200.0)
    );

    // A bad patch leaves everything as it was and names the field.
    let before = s.print_config().clone();
    for (bad, names) in [
        (json!({ "exposure": { "normal": 0 } }), "exposure.normal"),
        (json!({ "exposure": { "normal": 2.0, "bottom": 1e9 } }), "exposure.bottom"),
        (json!({ "exposure": { "power": 255.5 } }), "exposure.power"),
        (json!({ "layers": { "height": 0.5 } }), "layers.height"),
        (json!({ "layers": { "bottom_count": -1 } }), "layers.bottom_count"),
        (json!({ "slicing": { "anti_aliasing": 3 } }), "slicing.anti_aliasing"),
        (json!({ "slicing": { "exact": "yes" } }), "slicing.exact"),
        (json!({ "slicing": { "gamma": 1.5 } }), "slicing.gamma"),
        (json!({ "slicing": { "anti_aliasing_z": 3 } }), "slicing.anti_aliasing_z"),
        (json!({ "slicing": { "blur_radius": 0 } }), "slicing.blur_radius"),
        (json!({ "slicing": { "blur_passes": 9 } }), "slicing.blur_passes"),
        (json!({ "slicing": { "dither_z": 1 } }), "slicing.dither_z"),
        (json!({ "slicing": { "dither_xy": "on" } }), "slicing.dither_xy"),
        (json!({ "motion": { "dynamic_lift": 1 } }), "motion.dynamic_lift"),
        (json!({ "motion": { "lift_area_small": -1 } }), "motion.lift_area_small"),
        (json!({ "motion": { "lift_area_small": 300 } }), "motion.lift_area_small"),
        (json!({ "motion": { "lift_speed_slow_small": 0 } }), "motion.lift_speed_slow_small"),
        (json!({ "slicing": { "dither_floor": 0 } }), "slicing.dither_floor"),
        (json!({ "slicing": { "dither_floor": 101 } }), "slicing.dither_floor"),
        (json!({ "slicing": { "dither_max_angle": 91 } }), "slicing.dither_max_angle"),
        (json!({ "slicing": { "dither_max_angle": -1 } }), "slicing.dither_max_angle"),
        (json!({ "estimates": { "bottle_cost": -1 } }), "estimates.bottle_cost"),
        (json!({ "estimates": { "resin_density": "1.1" } }), "estimates.resin_density"),
        (json!({ "printer": { "resolution_x": 0 } }), "printer.resolution_x"),
        (json!({ "printer": { "mirror_x": 1 } }), "printer.mirror_x"),
        (json!({ "printer": { "ctb_format": "v3" } }), "printer.ctb_format"),
        (json!({ "printer": { "file_version": 6 } }), "printer.file_version"),
        (json!({ "printer": { "file_version": "5" } }), "printer.file_version"),
        (json!({ "printer": { "file_format": "goo", "file_version": 5 } }), "printer.file_version"),
        (json!({ "printer": { "name": "n".repeat(65) } }), "printer.name"),
        (json!({ "printer": { "colour": "red" } }), "printer.colour"),
        (json!({ "layers": "thin" }), "layers"),
        (json!({ "elevation": 5 }), "elevation"),
        // Each fits alone; together they don't: 2 mm hold 40 layers of 0.05 mm.
        (json!({ "printer": { "build_height": 2 }, "layers": { "bottom_count": 40, "transition_count": 1 } }), "build height"),
        (json!({ "printer": { "display_x": 1, "resolution_x": 32768 } }), "µm"),
    ] {
        match s.execute("print.configure", &bad) {
            Err(EngineError::BadParams(why)) => assert!(why.contains(names), "{bad}: {why}"),
            other => panic!("{bad}: {other:?}"),
        }
        assert_eq!(*s.print_config(), before, "{bad}");
    }
    assert!(matches!(s.execute("print.configure", &json!([1])), Err(EngineError::BadParams(_))));
    assert!(
        s.set_print_config(PrintConfig { printer: PrinterProfile { build_height: f64::NAN, ..PrinterProfile::default() }, ..before.clone() })
            .is_err()
    );
    assert_eq!(*s.print_config(), before);
}

/// The bundled printers: listed beside the user's, picked like them, never changed, renamed or
/// deleted, their names no preset's; a duplicate is the user's own. Stored copies of one are
/// dropped, and a stored printer under a bundled name with other values becomes its own.
#[test]
fn bundled_printers_are_picked_and_duplicated_but_never_changed() {
    use crate::PrintConfig;
    let mut s = Session::new();
    let run = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).unwrap();
    let bad = |s: &mut Session, id: &str, p: Value| matches!(s.execute(id, &p), Err(EngineError::BadParams(_)));
    let listed = run(&mut s, "printer.preset.list", json!({}));
    assert_eq!((listed["presets"].as_array().map(Vec::len), listed["bundled"].as_array().map(Vec::len)), (Some(0), Some(154)));
    assert_eq!(s.print_config().bundled_printer().map(|p| p.name.as_str()), Some("Elegoo Saturn 2"), "the default printer");

    run(&mut s, "print.configure", json!({ "presets": { "printer": "elegoo mars 4" } }));
    let c = s.print_config().clone();
    assert_eq!((c.printer.name.as_str(), c.printer.resolution_x, c.printer.file_format.id()), ("Elegoo Mars 4", 8520, "goo"));
    assert!(bad(&mut s, "print.configure", json!({ "printer": { "build_height": 100 } })), "read-only");
    assert!(bad(&mut s, "print.configure", json!({ "printer": { "name": "Elegoo Saturn 2", "mirror_x": false } })));
    assert!(bad(&mut s, "printer.preset.rename", json!({ "name": "Elegoo Mars 4", "to": "Mine" })));
    assert!(bad(&mut s, "printer.preset.delete", json!({ "name": "Elegoo Mars 4" })));
    assert_eq!(*s.print_config(), c, "refused: nothing changed");
    // The same values again is no change.
    run(&mut s, "print.configure", json!({ "printer": { "resolution_x": 8520 } }));

    run(&mut s, "printer.preset.save", json!({ "name": "My Mars 4" }));
    run(&mut s, "print.configure", json!({ "printer": { "build_height": 100 } }));
    assert_eq!(s.presets().printer.find("My Mars 4").map(|p| (p.settings.build_height, p.settings.resolution_x)), Some((100.0, 8520)));
    assert!(bad(&mut s, "printer.preset.save", json!({ "name": "ELEGOO MARS 4" })), "a bundled printer's name");
    assert!(bad(&mut s, "printer.preset.rename", json!({ "name": "My Mars 4", "to": "Elegoo Mars 4" })));

    let mut same = serde_json::to_value(&crate::presets::bundled::<crate::PrinterPresetKind>("Elegoo Mars 4").unwrap().settings).unwrap();
    same["name"] = json!("Elegoo Mars 4");
    let mut other = same.clone();
    other["build_height"] = json!(100.0);
    let (stored, problems) = crate::PresetLibraries::from_stored(&json!({ "printer": [same, other] }));
    let names: Vec<&str> = stored.printer.presets().iter().map(|p| p.name.as_str()).collect();
    assert_eq!((names, problems), (vec!["Elegoo Mars 4 (copy)"], vec![]), "the same dropped, the other kept as a copy");

    let mut old = serde_json::to_value(PrintConfig::default()).unwrap();
    old["printer"]["name"] = json!("ELEGOO SATURN 2");
    old["printer"]["mirror_x"] = json!(false);
    let (read, _) = PrintConfig::from_stored(&old);
    assert_eq!((read.printer.name.as_str(), read.printer.mirror_x), ("ELEGOO SATURN 2 (custom)", false), "keeps what it prints");
    assert!(read.bundled_printer().is_none());
    let (same, _) = PrintConfig::from_stored(&serde_json::to_value(PrintConfig::default()).unwrap());
    assert_eq!(same, PrintConfig::default());
    // Stored before printers had a file version: a bundled printer still follows its preset.
    let saturn = crate::presets::bundled::<crate::PrinterPresetKind>("Elegoo Saturn").unwrap();
    assert_eq!(saturn.settings.file_version, Some(3));
    let mut before = serde_json::to_value(PrintConfig::default()).unwrap();
    before["printer"] = serde_json::to_value(saturn.settings.applied(&saturn.name)).unwrap();
    before["printer"].as_object_mut().unwrap().remove("file_version");
    let (read, problems) = PrintConfig::from_stored(&before);
    assert_eq!((read.printer.name.as_str(), read.printer.file_version, problems), ("Elegoo Saturn", Some(3), vec![]));
    assert!(read.bundled_printer().is_some());
}

/// The print settings card's presets. Saved from the print settings, which then follow them (the
/// printer by its name); picked through `print.configure`, each taking its own part and leaving
/// the rest; edited live by the groups they hold, not by the others; renamed and deleted, the
/// settings keeping their values and the name. None of it is an undo step.
#[test]
fn print_presets_are_saved_picked_followed_and_deleted() {
    let mut s = Session::new();
    let depth = s.undo_depth();
    let run = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).unwrap();
    let names = |s: &Session| s.presets().printer.presets().iter().map(|p| p.name.clone()).collect::<Vec<_>>();

    // The printer: its name is the preset's. The default one is bundled and mirrored, so an
    // unmirrored printer of its own first.
    run(&mut s, "print.configure", json!({ "printer": { "name": "Mine", "resolution_x": 3840, "mirror_x": false } }));
    run(&mut s, "printer.preset.save", json!({ "name": "Small" }));
    assert_eq!(s.print_config().printer.name, "Small");
    // A name given is another printer: Small is left alone.
    run(&mut s, "print.configure", json!({ "printer": { "name": "Big", "resolution_x": 7680 } }));
    assert_eq!(s.presets().printer.find("small").map(|p| p.settings.resolution_x), Some(3840));
    run(&mut s, "printer.preset.save", json!({ "name": "Big" }));
    run(&mut s, "print.configure", json!({ "presets": { "printer": "small" } }));
    assert_eq!((s.print_config().printer.name.as_str(), s.print_config().printer.resolution_x), ("Small", 3840));
    run(&mut s, "print.configure", json!({ "printer": { "mirror_x": true } }));
    let mirrored = |s: &Session, n: &str| s.presets().printer.find(n).map(|p| p.settings.mirror_x);
    assert_eq!((mirrored(&s, "Small"), mirrored(&s, "Big")), (Some(true), Some(false)), "edited live, the other not");
    // Naming a preset's printer picks it: an edit then goes to that preset with its own profile,
    // never Small's.
    run(&mut s, "print.configure", json!({ "printer": { "name": "big" } }));
    assert_eq!((s.print_config().printer.name.as_str(), s.print_config().printer.resolution_x), ("Big", 7680));
    run(&mut s, "print.configure", json!({ "printer": { "mirror_x": false } }));
    assert_eq!(s.presets().printer.find("Big").map(|p| p.settings.resolution_x), Some(7680));
    run(&mut s, "print.configure", json!({ "printer": { "name": "Small", "display_x": 200 } }));
    let small = s.presets().printer.find("Small").map(|p| (p.settings.resolution_x, p.settings.display_x));
    assert_eq!(small, Some((3840, 200.0)), "picked, then edited");
    run(&mut s, "printer.preset.rename", json!({ "name": "small", "to": "Tiny" }));
    assert_eq!((s.print_config().printer.name.as_str(), names(&s)), ("Tiny", vec!["Big".to_string(), "Tiny".to_string()]));
    run(&mut s, "printer.preset.delete", json!({ "name": "Tiny" }));
    assert_eq!((s.print_config().printer.name.as_str(), s.print_config().printer.resolution_x), ("Tiny", 3840), "kept");
    let before = s.print_config().clone();
    assert!(s.execute("print.configure", &json!({ "presets": { "printer": "Tiny" } })).is_err());
    assert!(s.execute("print.configure", &json!({ "presets": { "printer": null } })).is_err(), "a printer always has a name");
    assert!(s.execute("print.configure", &json!({ "presets": { "nozzle": "x" } })).is_err());
    assert_eq!(*s.print_config(), before);

    // Slicing: the layers, exposure, motion and slicing groups; the estimates are not its.
    run(&mut s, "print.configure", json!({ "layers": { "bottom_height": 0.1 } }));
    run(&mut s, "slicing.preset.save", json!({ "name": "Fine" }));
    assert_eq!(run(&mut s, "print.settings", json!({}))["presets"], json!({ "slicing": "Fine" }));
    run(&mut s, "print.configure", json!({ "exposure": { "normal": 2.5 }, "estimates": { "bottle_cost": 30 } }));
    let fine = |s: &Session| s.presets().slicing.find("Fine").map(|p| p.settings).unwrap();
    assert_eq!((fine(&s).exposure.normal, fine(&s).layers.bottom_height), (2.5, 0.1));
    run(&mut s, "print.configure", json!({ "presets": { "slicing": null }, "layers": { "height": 0.03 } }));
    assert_eq!(fine(&s).layers.height, 0.05, "followed no more");
    run(&mut s, "print.configure", json!({ "presets": { "slicing": "fine" } }));
    let c = s.print_config();
    assert_eq!((c.settings.layers.height, c.settings.estimates.bottle_cost), (0.05, 30.0), "the estimates stay");

    // Resin: the estimates alone.
    run(&mut s, "resin.preset.save", json!({ "name": "Grey" }));
    run(&mut s, "print.configure", json!({ "estimates": { "bottle_cost": 45 } }));
    assert_eq!(s.presets().resin.find("Grey").map(|p| p.settings.bottle_cost), Some(45.0));
    assert_eq!(fine(&s).exposure.normal, 2.5);

    assert_eq!(s.undo_depth(), depth, "never an undo step");
}

#[test]
fn stored_layers_and_presets_followed_read_back() {
    use crate::PrintConfig;
    // Stored before the bottom layers had a height of their own: they take the regular one.
    let (c, problems) = PrintConfig::from_stored(&json!({ "layers": { "height": 0.03 } }));
    assert_eq!((c.settings.layers.bottom_height, problems), (0.03, vec![]));
    let (c, _) = PrintConfig::from_stored(&json!({ "layers": { "height": 0.03, "bottom_height": 0.08 } }));
    assert_eq!(c.settings.layers.bottom_height, 0.08);
    let (c, problems) = PrintConfig::from_stored(&json!({ "presets": { "slicing": "Fine", "resin": 5 } }));
    assert_eq!((c.presets.slicing.as_deref(), c.presets.resin.as_deref(), problems), (Some("Fine"), None, vec!["presets.resin".to_string()]));
    let back = PrintConfig::from_stored(&serde_json::to_value(&c).unwrap());
    assert_eq!(back, (c, vec![]));
}

#[test]
fn stored_print_config_falls_back_field_by_field() {
    use crate::PrintConfig;
    use resin_slice::{PrintSettings, PrinterProfile};
    let stored = json!({
        "printer": { "name": "Mine", "resolution_x": "many", "mirror_x": true, "from_the_future": 1 },
        "layers": { "height": 0.1, "bottom_count": 1e9 },
        "exposure": { "normal": f64::NAN, "bottom": 20 },
        "motion": 7,
        "extra": true,
    });
    let (c, mut problems) = PrintConfig::from_stored(&stored);
    problems.sort();
    assert_eq!(problems, ["exposure.normal", "layers.bottom_count", "motion", "printer.resolution_x"]);
    let (p, d) = (PrinterProfile::default(), PrintSettings::default());
    assert_eq!((c.printer.name.as_str(), c.printer.mirror_x, c.printer.resolution_x), ("Mine", true, p.resolution_x));
    assert_eq!((c.settings.layers.height, c.settings.layers.bottom_count), (0.1, d.layers.bottom_count));
    assert_eq!((c.settings.exposure.normal, c.settings.exposure.bottom), (d.exposure.normal, 20.0));
    assert_eq!(c.settings.motion, d.motion);
    assert!(c.validate().is_ok());

    // Fields that read but don't fit together: the layers' group, then the printer's.
    let crowded = json!({ "printer": { "build_height": 1 }, "layers": { "bottom_count": 100, "height": 0.01 } });
    let (c, problems) = PrintConfig::from_stored(&crowded);
    assert_eq!(problems, ["layers"]);
    assert_eq!((c.printer.build_height, c.settings.layers), (1.0, d.layers));
    let tiny = json!({ "printer": { "display_x": 1, "resolution_x": 32768, "name": "Tiny" } });
    let (c, problems) = PrintConfig::from_stored(&tiny);
    assert_eq!((problems, c.printer), (vec!["printer".to_string()], p.clone()));

    // Through serde too, which is how preferences read it; nothing makes it fail.
    let c2: PrintConfig = serde_json::from_value(stored.clone()).unwrap();
    assert_eq!(c2, PrintConfig::from_stored(&stored).0);
    assert_eq!(serde_json::from_value::<PrintConfig>(json!("junk")).unwrap(), PrintConfig::default());
    assert_eq!(PrintConfig::from_stored(&json!(3)).1, ["print_config"]);
}

#[test]
fn a_shorter_lift_shortens_the_slow_retract_unless_it_is_given() {
    let mut s = Session::new();
    s.execute("print.configure", &json!({ "motion": { "lift_distance_fast": 3, "retract_distance_slow": 6, "bottom_retract_distance_slow": 4 } }))
        .unwrap();
    // 2 mm less lift: the slow retract fits the 6 mm left; the bottom's lift is unchanged.
    s.execute("print.configure", &json!({ "motion": { "lift_distance_fast": 1 } })).unwrap();
    let m = s.print_config().settings.motion;
    assert_eq!((m.retract_distance_slow, m.regular().retract_distance_fast()), (6.0, 0.0));
    assert_eq!(m.bottom_retract_distance_slow, 4.0);
    s.execute("print.configure", &json!({ "motion": { "lift_distance_slow": 2, "bottom_lift_distance_slow": 1 } })).unwrap();
    let m = s.print_config().settings.motion;
    assert_eq!((m.retract_distance_slow, m.bottom_retract_distance_slow), (3.0, 1.0));

    // Given outright, a slow retract longer than its lift is refused, and nothing changes.
    let before = s.print_config().clone();
    for (bad, names) in [
        (json!({ "motion": { "retract_distance_slow": 3.5 } }), "motion.retract_distance_slow"),
        (json!({ "motion": { "bottom_lift_distance_slow": 0.5, "bottom_retract_distance_slow": 1 } }), "motion.bottom_retract_distance_slow"),
    ] {
        match s.execute("print.configure", &bad) {
            Err(EngineError::BadParams(why)) => assert!(why.contains(names), "{bad}: {why}"),
            other => panic!("{bad}: {other:?}"),
        }
        assert_eq!(*s.print_config(), before, "{bad}");
    }
}

#[test]
fn stored_single_phase_motion_reads_as_one_phase_each_way() {
    use crate::PrintConfig;
    use resin_slice::PrintSettings;
    let stored = json!({
        "motion": { "lift_height": 6, "bottom_lift_height": 8, "lift_speed": 90, "bottom_lift_speed": 60, "retract_speed": 150 },
    });
    let (c, problems) = PrintConfig::from_stored(&stored);
    assert!(problems.is_empty(), "{problems:?}");
    let m = c.settings.motion;
    for (t, lift, speed) in [(m.regular(), 6.0, 90.0), (m.bottom(), 8.0, 60.0)] {
        assert_eq!((t.lift_distance_slow, t.lift_distance_fast, t.lift_speed_slow), (lift, 0.0, speed));
        assert_eq!((t.retract_distance_fast(), t.retract_distance_slow, t.retract_speed_fast), (lift, 0.0, 150.0));
    }
    // A new key stored beside an old one wins; a bad old one is named as stored.
    let (c, problems) = PrintConfig::from_stored(&json!({ "motion": { "lift_speed_slow": 45, "lift_speed": 90, "retract_speed": -1 } }));
    assert_eq!((c.settings.motion.lift_speed_slow, problems), (45.0, vec!["motion.retract_speed".to_string()]));

    // Motion that reads but does not fit together falls back on its own, the rest kept.
    let crossed = json!({ "exposure": { "bottom": 20 }, "motion": { "lift_distance_slow": 1, "retract_distance_slow": 4 } });
    let (c, problems) = PrintConfig::from_stored(&crossed);
    assert_eq!(problems, ["motion"]);
    assert_eq!((c.settings.motion, c.settings.exposure.bottom), (PrintSettings::default().motion, 20.0));
}

#[test]
fn print_config_is_never_an_undo_step() {
    let dir = temp_dir("print_undo");
    let f = fixture(&dir);
    let mut s = f.session;
    s.execute("support.add", &json!({ "model": f.a, "point": [2, 2, 0] })).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    let (undo, redo, revision) = (s.undo_depth(), s.redo_depth(), s.scene.revision());
    s.execute("print.configure", &json!({ "layers": { "height": 0.025 } })).unwrap();
    s.execute("print.configure", &json!({ "exposure": { "normal": 4 } })).unwrap();
    assert_eq!((s.undo_depth(), s.redo_depth(), s.scene.revision()), (undo, redo, revision), "no step, redo kept, scene untouched");
    let config = s.print_config().clone();
    s.execute("edit.redo", &json!({})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(*s.print_config(), config, "undo leaves the print settings alone");
    std::fs::remove_dir_all(dir).ok();
}

/// A lifted model's lowest point stays at the lift height through import, rotation, scaling,
/// moves across the plate and a new height; moving it up or down lets it go, and the flag and
/// height come back with undo.
#[test]
fn lifted_models_keep_to_the_lift_height() {
    let dir = temp_dir("lift");
    let path = write_cube_stl(&dir);
    let mut s = Session::new();
    let a = s.execute("file.import_stl", &json!({ "path": path, "lifted": true })).unwrap()["id"].as_u64().unwrap();
    let b = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].as_u64().unwrap();
    let model = |s: &Session, id: u64| s.scene.models().iter().find(|m| m.id == id).unwrap().clone();
    assert_eq!(model(&s, a).bounds.min.z, crate::DEFAULT_LIFT_HEIGHT);
    assert!(model(&s, a).lifted);
    assert_eq!(model(&s, b).bounds.min.z, 0.0, "imports stay as they are unless asked");

    // Turned onto an edge, the cube's lowest corner is back at the lift height.
    s.execute("model.rotate", &json!({ "ids": [a], "degrees": [45, 0, 0] })).unwrap();
    assert!((model(&s, a).bounds.min.z - 5.0).abs() < 1e-9);
    s.execute("model.scale", &json!({ "ids": [a], "factors": 2 })).unwrap();
    assert!((model(&s, a).bounds.min.z - 5.0).abs() < 1e-9);
    s.execute("model.move", &json!({ "ids": [a], "by": [10, 3, 0] })).unwrap();
    assert!(model(&s, a).lifted);
    // The gizmo and panel send placements: X and Y alone keep it lifted, and a turn re-lifts.
    let pl = model(&s, a).placement;
    let at = |x: f64, z: f64| json!({ "models": [{ "id": a, "position": [x, pl.position.y, z] }] });
    s.execute("model.place", &at(pl.position.x + 1.0, pl.position.z)).unwrap();
    assert!(model(&s, a).lifted);
    s.execute("model.place", &json!({ "models": [{ "id": a, "rotation": [0, 0, 0], "position": [0, 0, 50] }] })).unwrap();
    assert!(model(&s, a).lifted);
    assert!((model(&s, a).bounds.min.z - 5.0).abs() < 1e-9);

    s.execute("scene.lift_height", &json!({ "height": 2.5 })).unwrap();
    assert!((model(&s, a).bounds.min.z - 2.5).abs() < 1e-9);
    assert_eq!(model(&s, b).bounds.min.z, 0.0, "a model that isn't lifted stays");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.scene.lift_height(), 5.0);
    assert!((model(&s, a).bounds.min.z - 5.0).abs() < 1e-9);
    s.execute("edit.redo", &json!({})).unwrap();

    // Up or down is the user's height: the model stays where it is put.
    s.execute("model.move", &json!({ "ids": [a], "by": [0, 0, 4] })).unwrap();
    assert!(!model(&s, a).lifted);
    assert!((model(&s, a).bounds.min.z - 6.5).abs() < 1e-9);
    s.execute("model.rotate", &json!({ "ids": [a], "degrees": [0, 0, 90] })).unwrap();
    assert!((model(&s, a).bounds.min.z - 6.5).abs() < 1e-9);
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(model(&s, a).lifted);

    // A Z typed in the panel lets it go too, and `lifted` given wins over that.
    let z = model(&s, a).placement.position.z;
    s.execute("model.place", &json!({ "models": [{ "id": a, "position": [0, 0, z + 1.0] }] })).unwrap();
    assert!(!model(&s, a).lifted);
    s.execute("model.place", &json!({ "models": [{ "id": a, "position": [0, 0, z + 2.0], "lifted": true }] })).unwrap();
    assert!(model(&s, a).lifted);
    assert!((model(&s, a).bounds.min.z - 2.5).abs() < 1e-9);

    s.execute("model.lift", &json!({ "ids": [b], "lifted": true })).unwrap();
    assert!((model(&s, b).bounds.min.z - 2.5).abs() < 1e-9);
    s.execute("model.lift", &json!({ "ids": [b], "lifted": false })).unwrap();
    assert!(!model(&s, b).lifted);
    assert!((model(&s, b).bounds.min.z - 2.5).abs() < 1e-9, "let go, it stays where it was");
    let depth = s.undo_depth();
    s.execute("model.lift", &json!({ "ids": [b], "lifted": false })).unwrap();
    s.execute("scene.lift_height", &json!({ "height": 2.5 })).unwrap();
    assert_eq!(s.undo_depth(), depth, "no change, no step");
    for bad in [json!({ "height": -1 }), json!({ "height": 501 }), json!({ "height": "5" })] {
        assert!(matches!(s.execute("scene.lift_height", &bad), Err(EngineError::BadParams(_))), "{bad}");
    }
    assert_eq!(s.scene.lift_height(), 2.5);
    std::fs::remove_dir_all(dir).ok();
}

/// Supports as `support.list` describes them, routes included, without ids or the selection.
fn supports_seen(s: &mut Session) -> Vec<Value> {
    let mut list = s.execute("support.list", &json!({})).unwrap()["supports"].as_array().unwrap().clone();
    for t in &mut list {
        let t = t.as_object_mut().unwrap();
        // Ids change on opening; the parent's index is in `Scene::project`.
        for key in ["id", "model", "parent", "selected", "selected_joints", "selected_segments"] {
            t.remove(key);
        }
    }
    list
}

#[test]
fn a_saved_project_opens_as_it_was_saved_unlifted() {
    let dir = temp_dir("project-round-trip");
    let Fixture { session: mut s, a, b, tip, .. } = fixture(&dir);
    s.execute("support.add", &json!({ "model": b, "point": [35, 5, 0] })).unwrap();
    s.execute("support.add", &json!({ "model": b, "point": [36, 6, 0], "parent": tip })).unwrap();
    s.execute("model.place", &json!({ "models": [{ "id": b, "rotation": [0, 0, 30], "scale": [2, 1, 0.5] }] })).unwrap();
    s.execute("model.lift", &json!({ "ids": [a], "lifted": true })).unwrap();
    s.execute("support.place_joints", &json!({ "joints": [{ "support": tip, "joint": 0, "position": [6, 4, 3] }] })).unwrap();
    let path = dir.join("round.rsup");
    assert!(s.modified());
    let saved = s.execute("file.save", &json!({ "path": path })).unwrap();
    assert!(saved["bytes"].as_u64().unwrap() > 0);
    assert_eq!(s.file(), path.to_str());
    assert!(!s.modified());

    let mut o = Session::new();
    let r = o.execute("file.open", &json!({ "path": path })).unwrap();
    assert_eq!((r["models"].as_u64(), r["supports"].as_u64()), (Some(3), Some(5)));
    assert_eq!(o.scene.project(), s.scene.project());
    let placements = |s: &Session| s.scene.models().iter().map(|m| (m.name.clone(), m.placement, m.bounds)).collect::<Vec<_>>();
    assert_eq!(placements(&o), placements(&s));
    assert!(o.scene.models().iter().all(|m| !m.lifted), "the lift is a model setting: not in the file");
    assert_eq!(supports_seen(&mut o), supports_seen(&mut s));
    assert!(!o.modified());
    assert_eq!(o.file(), path.to_str());
    assert!(!dir.join("round.rsup.bak").exists(), "nothing to back up on a first save");
    s.execute("file.save", &json!({})).unwrap();
    assert!(dir.join("round.rsup.bak").exists());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_recovered_project_is_still_unsaved() {
    let dir = temp_dir("project-recovered");
    let Fixture { session: mut s, project, .. } = fixture(&dir);
    let scene = s.scene.project();
    let file = dir.join("mine.rsup");
    s.execute("file.recover", &json!({ "path": project, "file": file })).unwrap();
    assert_eq!(s.scene.project(), scene);
    assert!(s.modified());
    assert_eq!((s.file(), s.undo_depth()), (file.to_str(), 0));
    s.execute("file.save", &json!({})).unwrap();
    assert!(file.exists() && !s.modified());
    // Never saved, it has no file to save to.
    s.execute("file.recover", &json!({ "path": project })).unwrap();
    assert!(s.modified() && s.file().is_none());
    // A failed one changes nothing.
    assert!(s.execute("file.recover", &json!({ "path": dir.join("missing.rsup"), "file": file })).is_err());
    assert!(s.execute("file.recover", &json!({ "path": project, "file": 3 })).is_err());
    assert!(s.file().is_none());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn opening_starts_a_fresh_history() {
    let dir = temp_dir("project-history");
    let Fixture { session: mut s, project, .. } = fixture(&dir);
    s.execute("model.move", &json!({ "by": [1, 0, 0] })).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(s.undo_depth() > 0 && s.redo_depth() > 0);
    let mark = s.history_mark();
    s.execute("file.open", &json!({ "path": project })).unwrap();
    assert_eq!((s.undo_depth(), s.redo_depth()), (0, 0), "undo never brings back the scene the project replaced");
    assert!(s.execute("edit.undo", &json!({})).is_err());
    assert_eq!(s.file(), project.to_str());
    assert!(!s.modified());
    s.execute("model.move", &json!({ "by": [1, 0, 0], "ids": [s.scene.models()[0].id] })).unwrap();
    assert!(s.modified());
    assert_eq!(s.undo_command(), Some("model.move"));
    assert!(s.history_mark() > mark, "marks taken before the open never name a later step");

    // A failed open keeps the history it found.
    let depth = s.undo_depth();
    let bad = dir.join("bad.rsup");
    std::fs::write(&bad, b"PK\x03\x04 broken").unwrap();
    assert!(s.execute("file.open", &json!({ "path": bad })).is_err());
    assert_eq!((s.undo_depth(), s.undo_command()), (depth, Some("model.move")));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn saving_refuses_other_file_kinds_and_opening_refuses_broken_files() {
    let dir = temp_dir("project-refused");
    let Fixture { session: mut s, path: stl, .. } = fixture(&dir);
    let stl_bytes = std::fs::read(&stl).unwrap();
    assert!(matches!(s.execute("file.save", &json!({ "path": stl })), Err(EngineError::BadParams(_))));
    assert_eq!(std::fs::read(&stl).unwrap(), stl_bytes, "the STL is untouched");
    let (before, depth) = (fingerprint(&s), s.undo_depth());
    for bytes in [&b""[..], b"PK\x03\x04 broken", &stl_bytes] {
        let bad = dir.join("bad.rsup");
        std::fs::write(&bad, bytes).unwrap();
        assert!(s.execute("file.open", &json!({ "path": bad })).is_err());
        assert_eq!(fingerprint(&s), before);
    }
    assert!(s.execute("file.open", &json!({ "path": dir.join("missing.rsup") })).is_err());
    assert_eq!(s.undo_depth(), depth);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn supports_reach_the_plate_in_the_slice() {
    let dir = temp_dir("slice");
    let path = write_cube_stl(&dir);
    let mut s = Session::new();
    let m = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].as_u64().unwrap();
    // On the plate, alone: its 10 mm.
    let alone = s.execute("print.slice", &json!({})).unwrap();
    assert_eq!(alone["layers"], 200);
    assert_eq!(alone["unreachable_supports"], 0);
    // Lifted 5 mm and held up by a support from the plate: 15 mm.
    s.execute("model.lift", &json!({ "lifted": true, "ids": [m] })).unwrap();
    let bottom = s.scene.model(m).unwrap().bounds.min;
    s.execute("support.add", &json!({ "model": m, "point": [bottom.x + 5.0, bottom.y + 5.0, bottom.z], "normal": [0, 0, -1] })).unwrap();
    let held = s.execute("print.slice", &json!({})).unwrap();
    assert!(held["layers"].as_u64().unwrap() > alone["layers"].as_u64().unwrap());
    assert_eq!(held["layers"], 300);
    assert!(held["volume_ml"].as_f64().unwrap() > alone["volume_ml"].as_f64().unwrap(), "the support is printed");
    assert_eq!((held["clipped"].as_u64(), held["open_rows"].as_u64()), (Some(0), Some(0)));
    // The first layers: empty without the support, lit with it, its raft wider than its base.
    let first_lit = s.job().unwrap().sliced.layers[0].lit;
    assert!(first_lit > 0, "the support's base is on the plate");
    s.execute("support.configure", &json!({ "raft": { "enabled": false } })).unwrap();
    s.execute("print.slice", &json!({})).unwrap();
    let base_lit = s.job().unwrap().sliced.layers[0].lit;
    // Medium, halfway up the first 0.05 mm layer: the raft's disc 2 mm past the 4.2 mm base and
    // 0.975 mm in from there, undercut at 45°; the base a 12-sided cone from 2.1 mm to the
    // pillar's 0.6 mm over 0.8 mm, already narrowed to 2.053 mm.
    let (raft, base) = (std::f64::consts::PI * 3.125f64.powi(2), 3.0 * 2.053f64.powi(2));
    let ratio = first_lit as f64 / base_lit as f64;
    assert!((ratio / (raft / base) - 1.0).abs() < 0.01, "{first_lit} {base_lit}");
    s.execute("support.configure", &json!({ "raft": { "enabled": true } })).unwrap();
    s.execute("print.slice", &json!({})).unwrap();
    assert!(s.job_is_current());
    // Moved off the plate's edge, the cube is clipped.
    s.execute("model.move", &json!({ "ids": [m], "by": [200, 0, 0] })).unwrap();
    assert!(!s.job_is_current(), "a scene change makes the job stale");
    let off = s.execute("print.slice", &json!({})).unwrap();
    assert!(off["clipped"].as_u64().unwrap() >= 1);
    std::fs::remove_dir_all(dir).ok();
}

/// The news a task tells, run here as the browser's worker runs it.
fn news_of(task: &[u8]) -> Vec<crate::offload::News> {
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let into = std::sync::Arc::clone(&told);
    let tell: crate::offload::Tell = std::sync::Arc::new(move |kind, bytes| into.lock().unwrap().push((kind, bytes)));
    crate::offload::run(task, &tell);
    let told = std::mem::take(&mut *told.lock().unwrap());
    told.into_iter().map(|(kind, bytes)| crate::offload::News::read(kind, bytes).unwrap()).collect()
}

/// A scene with every kind of thing a slice is built from: lifted, turned, hidden and labelled
/// models, one with slicing settings of its own, two sharing a mesh, a branch, a placed joint, braces, presets.
fn sliceable(dir: &std::path::Path) -> Session {
    let Fixture { session: mut s, a, b, tip, .. } = fixture(dir);
    s.execute("support.add", &json!({ "model": b, "point": [36, 6, 0], "parent": tip })).unwrap();
    s.execute("model.place", &json!({ "models": [{ "id": b, "rotation": [10, 0, 30], "scale": [2, 1, 0.5] }] })).unwrap();
    s.execute("model.lift", &json!({ "ids": [a], "lifted": true })).unwrap();
    s.execute("support.place_joints", &json!({ "joints": [{ "support": tip, "joint": 0, "position": [6, 4, 3] }] })).unwrap();
    s.execute("model.slicing", &json!({ "ids": [a], "set": { "anti_aliasing": 2 } })).unwrap();
    let copies = s.execute("model.duplicate", &json!({ "ids": [a, b] })).unwrap()["ids"].clone();
    s.execute("model.visibility", &json!({ "ids": [copies[1]], "visible": false })).unwrap();
    s
}

#[test]
fn a_slice_in_the_worker_is_the_same_job() {
    let dir = temp_dir("offload-slice");
    let mut s = sliceable(&dir);
    s.execute("print.slice", &json!({})).unwrap();
    let here = s.job().unwrap().clone();
    let source = s.slice_source();
    let shown = 7;
    let news = news_of(&crate::offload::Task::slice(&source, shown).unwrap());
    assert!(matches!(news[0], crate::offload::News::Layers(n) if n == here.sliced.layers.len()));
    assert!(matches!(news[1], crate::offload::News::Layer(7, _)), "the layer on screen comes first");
    let (page, progress) = (crate::offload::Slicing::new(&source), resin_slice::Progress::default());
    let mut outcome = None;
    for n in news {
        assert!(outcome.is_none(), "nothing after the end");
        outcome = page.receive(n, &progress);
    }
    let (sliced, left_out) = outcome.unwrap().unwrap();
    assert_eq!((left_out, progress.get()), (here.unreachable_supports, (here.sliced.layers.len(), here.sliced.layers.len())));
    assert!(sliced == *here.sliced, "layer for layer, statistics included");
    assert!(s.adopt_job(sliced, left_out), "it is stamped for the page's scene");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_file_written_in_the_worker_is_the_same_file() {
    use resin_slice::FileFormat;
    let dir = temp_dir("offload-write");
    let mut s = sliceable(&dir);
    s.execute("print.slice", &json!({})).unwrap();
    let job = std::sync::Arc::clone(&s.job().unwrap().sliced);
    let options = resin_io::WriteOptions { modified_minutes: 5, ..Default::default() };
    for format in [FileFormat::CTB, FileFormat::from_id("goo").unwrap()] {
        let sizes = resin_io::printer_file::spec(format).previews;
        let plain = resin_io::Previews::plain(&job, sizes);
        let drawn =
            resin_io::Previews(sizes.iter().map(|&(w, h)| resin_io::Preview { width: w, height: h, rgb: vec![77; (w * h * 3) as usize] }).collect());
        for (given, used) in [(None, &plain), (Some(&drawn), &drawn)] {
            let (progress, cancel) = Default::default();
            let here = resin_io::printer_file::write(&job, used, format, &options, &progress, &cancel).unwrap();
            let mut news = news_of(&crate::offload::Task::write(&job, given, format, &options).unwrap());
            assert!(matches!(news.pop(), Some(crate::offload::News::File(bytes)) if bytes == here));
            assert!(matches!(news.last(), Some(&crate::offload::News::Writing(done, total)) if done <= total && total == job.layers.len()));
            assert!(news.len() <= 400, "{} steps told", news.len());
        }
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_project_written_in_the_worker_is_the_same_file() {
    let dir = temp_dir("offload-project");
    let s = sliceable(&dir);
    let here = resin_io::write_project(&s.scene.project()).unwrap();
    let news = news_of(&crate::offload::Task::project(s.scene.project()).unwrap());
    // The archive's own dates may differ: what it holds may not.
    let [crate::offload::News::File(there)] = &news[..] else { panic!("{} news", news.len()) };
    assert_eq!(resin_io::read_project(there).unwrap(), resin_io::read_project(&here).unwrap());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_broken_task_fails_without_a_panic() {
    use crate::offload::{News, Task};
    let dir = temp_dir("offload-broken");
    let mut s = Session::new();
    let path = write_cube_stl(&dir);
    s.execute("file.import_stl", &json!({ "path": path })).unwrap();
    // Two layers: each cut is tried.
    s.execute("model.place", &json!({ "models": [{ "id": s.scene.models()[0].id, "scale": [0.1, 0.1, 0.01] }] })).unwrap();
    s.execute("print.slice", &json!({})).unwrap();
    let options = resin_io::WriteOptions::default();
    let write = Task::write(&s.job().unwrap().sliced, None, resin_slice::FileFormat::CTB, &options).unwrap();
    for task in [Task::slice(&s.slice_source(), 0).unwrap(), Task::project(s.scene.project()).unwrap(), write] {
        for cut in (0..task.len()).step_by(7) {
            assert!(matches!(news_of(&task[..cut])[..], [News::Failed(_)]), "{cut} of {}", task.len());
        }
    }
    assert!(matches!(news_of(&[9, 9, 9])[..], [News::Failed(_)]));
    for kind in 0..8 {
        let _ = News::read(kind, vec![0xFF; 40]);
        let _ = News::read(kind, Vec::new());
    }
    // A slice the settings refuse says why.
    let refused = crate::offload::Slicing::new(&s.slice_source()).receive(News::Failed("no".into()), &resin_slice::Progress::default());
    assert_eq!(refused, Some(Err("no".into())));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn exporting_writes_the_job_as_ctb() {
    let dir = temp_dir("export_ctb");
    let mut f = fixture(&dir);
    let s = &mut f.session;
    let out = dir.join("plate.ctb");
    assert!(matches!(s.execute("file.export_ctb", &json!({ "path": dir.join("plate.rsup") })), Err(EngineError::BadParams(_))));
    assert!(matches!(s.execute("file.export_ctb", &json!({ "path": out, "encryption_key": 1u64 << 32 })), Err(EngineError::BadParams(_))));
    assert!(matches!(s.execute("file.export_ctb", &json!({ "path": out, "format": "v3" })), Err(EngineError::BadParams(_))));
    assert!(!out.exists(), "bad parameters write nothing");
    // Stale: sliced first.
    assert!(!s.job_is_current());
    let exported = s.execute("file.export_ctb", &json!({ "path": out })).unwrap();
    assert!(s.job_is_current());
    let sliced = s.execute("print.slice", &json!({})).unwrap();
    assert_eq!(exported["layers"], sliced["layers"]);
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(exported["bytes"].as_u64(), Some(bytes.len() as u64));
    let file = resin_io::read_ctb(&bytes).unwrap();
    assert_eq!((file.format, exported["format"].as_str()), (resin_io::CtbFormat::Encrypted, Some("encrypted")), "the printer's format");
    assert_eq!(Some(file.layers.len() as u64), sliced["layers"].as_u64());
    assert_eq!(file.header.encryption_key, resin_io::ctb::DEFAULT_KEY);
    assert_eq!(file.machine_name, s.print_config().printer.name);
    assert!(file.large_preview.is_some() && file.small_preview.is_some());
    // Current: written from the kept job, key as asked; the encrypted format, as UVtools writes
    // it, puts its own key in place of 0.
    s.execute("file.export_ctb", &json!({ "path": out, "encryption_key": 5 })).unwrap();
    assert_eq!(resin_io::read_ctb(&std::fs::read(&out).unwrap()).unwrap().header.encryption_key, 5);
    s.execute("file.export_ctb", &json!({ "path": out, "encryption_key": 0 })).unwrap();
    assert_eq!(resin_io::read_ctb(&std::fs::read(&out).unwrap()).unwrap().header.encryption_key, resin_io::ctb::ENCRYPTED_UNSET_KEY);
    s.execute("file.export_ctb", &json!({ "path": out, "encryption_key": 0, "format": "v2" })).unwrap();
    assert_eq!(resin_io::read_ctb(&std::fs::read(&out).unwrap()).unwrap().header.encryption_key, 0, "v2 keeps the layers unciphered");
    // The format as asked, else the printer's; changing it leaves the job current.
    s.execute("file.export_ctb", &json!({ "path": out, "format": "v2" })).unwrap();
    assert_eq!(resin_io::read_ctb(&std::fs::read(&out).unwrap()).unwrap().format, resin_io::CtbFormat::V2);
    s.execute("print.configure", &json!({ "printer": { "ctb_format": "v2" } })).unwrap();
    assert!(s.job_is_current(), "the CTB format is not a slicing input");
    assert_eq!(s.execute("file.export_ctb", &json!({ "path": out })).unwrap()["format"], "v2");
    assert_eq!(resin_io::read_ctb(&std::fs::read(&out).unwrap()).unwrap().format, resin_io::CtbFormat::V2);
    // A printer that reads another kind of file gets no CTB; the file format is no slicing input.
    s.execute("print.configure", &json!({ "printer": { "file_format": "goo" } })).unwrap();
    assert!(s.job_is_current(), "the file format is not a slicing input");
    std::fs::remove_file(&out).unwrap();
    assert!(matches!(s.execute("file.export_ctb", &json!({ "path": out })), Err(EngineError::BadParams(_))));
    assert!(!out.exists());
    assert!(matches!(s.execute("print.configure", &json!({ "printer": { "file_format": "stl" } })), Err(EngineError::BadParams(_))));
    s.execute("print.configure", &json!({ "printer": { "file_format": "ctb" } })).unwrap();
    // An empty scene has no layers to write.
    s.execute("scene.clear", &json!({})).unwrap();
    assert!(s.execute("file.export_ctb", &json!({ "path": dir.join("empty.ctb") })).is_err());
    assert!(!dir.join("empty.ctb").exists());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn exporting_writes_the_file_the_printer_reads() {
    let dir = temp_dir("export_print");
    let mut f = fixture(&dir);
    let s = &mut f.session;
    let out = dir.join("plate.ctb");
    let refused = |s: &mut Session, p: Value| matches!(s.execute("file.export_print", &p), Err(EngineError::BadParams(_)));
    let refused_configure = |s: &mut Session, p: Value| matches!(s.execute("print.configure", &p), Err(EngineError::BadParams(_)));
    assert!(refused(s, json!({ "path": dir.join("plate.goo") })), "the printer's format is CTB");
    assert!(refused(s, json!({ "path": dir.join("plate.gktwo.ctb") })), "GKtwo's CTB, not plain CTB");
    assert!(refused(s, json!({ "path": out, "format": "stl" })));
    assert!(refused(s, json!({ "path": out, "format": "goo" })), "the format named");
    assert!(!out.exists(), "bad parameters write nothing");
    let exported = s.execute("file.export_print", &json!({ "path": out })).unwrap();
    assert_eq!(exported["format"], "ctb");
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(exported["bytes"].as_u64(), Some(bytes.len() as u64));
    let summary = resin_io::printer_file::read(&bytes, FileFormat::CTB).unwrap();
    assert_eq!(Some(summary.layers as u64), exported["layers"].as_u64());
    assert_eq!(summary.previews, resin_io::ctb::PREVIEWS, "the format's previews");
    assert_eq!(summary.version, 5, "the printer's CTB, encrypted");
    // Plain CTB in the printer's version; v2 without one.
    let version_of = |path: &std::path::Path, f: &str| {
        resin_io::printer_file::read(&std::fs::read(path).unwrap(), FileFormat::from_id(f).unwrap()).unwrap().version
    };
    s.execute("print.configure", &json!({ "printer": { "ctb_format": "v2", "file_version": 3 } })).unwrap();
    assert!(s.job_is_current(), "the file's version is not a slicing input");
    assert_eq!(s.print_config().printer.file_version, Some(3));
    s.execute("file.export_print", &json!({ "path": dir.join("upper.CTB") })).unwrap();
    assert_eq!(version_of(&dir.join("upper.CTB"), "ctb"), 3);
    // The same CTB named is the printer's, in its version; the encrypted one takes its own.
    assert_eq!(s.execute("file.export_ctb", &json!({ "path": out, "format": "v2" })).unwrap()["format"], "v2");
    assert_eq!(version_of(&out, "ctb"), 3);
    assert_eq!(s.execute("file.export_ctb", &json!({ "path": out, "format": "encrypted" })).unwrap()["format"], "encrypted");
    assert_eq!(version_of(&out, "ctb"), 5);
    s.execute("print.configure", &json!({ "printer": { "ctb_format": "v2" } })).unwrap();
    assert_eq!(s.print_config().printer.file_version, Some(3), "the CTB sent again as it is keeps its version");
    s.execute("print.configure", &json!({ "printer": { "file_version": 5 } })).unwrap();
    s.execute("file.export_print", &json!({ "path": out })).unwrap();
    assert_eq!(version_of(&out, "ctb"), 5);
    s.execute("print.configure", &json!({ "printer": { "file_version": null } })).unwrap();
    s.execute("file.export_print", &json!({ "path": out })).unwrap();
    assert_eq!(version_of(&out, "ctb"), 2);
    // An encrypted CTB is version 5: switching to it drops a plain one's version.
    s.execute("print.configure", &json!({ "printer": { "file_version": 4 } })).unwrap();
    assert!(refused_configure(s, json!({ "printer": { "ctb_format": "encrypted", "file_version": 4 } })));
    s.execute("print.configure", &json!({ "printer": { "ctb_format": "encrypted" } })).unwrap();
    assert_eq!(s.print_config().printer.file_version, None);
    s.execute("print.configure", &json!({ "printer": { "ctb_format": "v2" } })).unwrap();
    // The bundled Photon, GKtwo, Saturn 3 (GOO V3.0) and Jupiter 2 (GOO V5.1) get their own files.
    for (printer, file, format, version) in [
        ("Anycubic Photon", "plate.photon", "photon", 2),
        ("UniFormation GKtwo", "plate.gktwo.ctb", "gktwo.ctb", 4),
        ("Elegoo Saturn 3", "plate.goo", "goo", 30),
        ("Elegoo Jupiter 2", "jupiter.goo", "goo", 51),
    ] {
        s.execute("print.configure", &json!({ "presets": { "printer": printer } })).unwrap();
        let path = dir.join(file);
        assert!(refused(s, json!({ "path": dir.join("plate.ctb") })), "{printer}: a .ctb is not its file");
        assert_eq!(s.execute("file.export_print", &json!({ "path": path })).unwrap()["format"], format);
        assert_eq!(version_of(&path, format), version, "{printer}");
        assert!(resin_io::printer_file::read(&std::fs::read(&path).unwrap(), FileFormat::CTB).is_err(), "{printer}: not a CTB to the CTB reader");
    }
    s.execute("print.configure", &json!({ "printer": { "name": "Mine", "file_format": "ctb", "ctb_format": "v2" } })).unwrap();
    // A printer that reads a file nothing writes yet is refused with its format's name; another
    // format's version is dropped with the format.
    s.execute("print.configure", &json!({ "printer": { "file_format": "cxdlp" } })).unwrap();
    assert_eq!(s.print_config().printer.file_version, None);
    match s.execute("file.export_print", &json!({ "path": dir.join("plate.cxdlp") })) {
        Err(EngineError::BadParams(why)) => assert!(why.contains(".cxdlp"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(!dir.join("plate.cxdlp").exists());
    s.execute("print.configure", &json!({ "printer": { "file_version": 3 } })).unwrap();
    // Asked for by name, CTB is still written for it.
    std::fs::remove_file(&out).unwrap();
    assert_eq!(s.execute("file.export_print", &json!({ "path": out, "format": "ctb" })).unwrap()["format"], "ctb");
    assert!(out.exists());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_stale_job_is_refused() {
    let dir = temp_dir("stale");
    let path = write_cube_stl(&dir);
    let mut s = Session::new();
    let m = s.execute("file.import_stl", &json!({ "path": path })).unwrap()["id"].clone();
    let (input, unreachable) = s.slice_input();
    let job = resin_slice::slice(&input, &Default::default(), &Default::default()).unwrap();
    // Each of the three a job depends on, changed while it was sliced.
    let mut moved = s.clone();
    moved.execute("model.move", &json!({ "by": [1, 0, 0], "ids": [m] })).unwrap();
    assert!(!moved.adopt_job(job.clone(), unreachable));
    let mut reprinted = s.clone();
    reprinted.execute("print.configure", &json!({ "exposure": { "normal": 4 } })).unwrap();
    assert!(!reprinted.adopt_job(job.clone(), unreachable));
    let mut resupported = s.clone();
    resupported.execute("support.configure", &json!({ "pillar": { "diameter": 1.3 } })).unwrap();
    assert!(!resupported.adopt_job(job.clone(), unreachable));
    assert!(moved.job().is_none() && !moved.job_is_current());
    assert!(s.adopt_job(job, unreachable));
    assert!(s.job_is_current());
    std::fs::remove_dir_all(dir).ok();
}

/// H's command: the selected supports (a selected segment standing for its support) braced in
/// pairs, as one step; asking again as braced makes no step; editing a braced support removes its
/// braces, moving its model keeps them; a model in the way leaves struts out; braces are saved,
/// selected, deleted and printed.
#[test]
fn braces_join_selected_supports_until_one_is_edited() {
    let mut s = Session::new();
    let slab = s.scene.add("slab".into(), boxes(&[([0.0, 0.0, 20.0], [40.0, 20.0, 22.0])]));
    let under = |s: &mut Session, x: f64| s.execute("support.add", &json!({ "model": slab, "point": [x, 10, 20] })).unwrap()["id"].as_u64().unwrap();
    let (a, b, c) = (under(&mut s, 4.0), under(&mut s, 12.0), under(&mut s, 20.0));
    let branch = s.execute("support.add", &json!({ "model": slab, "point": [14, 12, 20], "parent": b })).unwrap()["id"].as_u64().unwrap();
    assert!(s.execute("support.add_braces", &json!({ "ids": [a] })).is_err(), "one support has nothing to brace to");
    assert!(s.execute("support.add_braces", &json!({ "ids": [b, branch] })).is_err(), "a branch shares its support's pillar");

    // A segment of `a`, the branch for `b`, and `c`: a tree joins neighbours 8 mm apart, not the ends 16 mm apart.
    s.execute("support.select", &json!({ "ids": [branch, c], "parts": [{ "support": a, "segment": 0 }] })).unwrap();
    let depth = s.undo_depth();
    let made = s.execute("support.add_braces", &json!({ "angle": 50 })).unwrap();
    assert_eq!((made["ids"].as_array().map(Vec::len), made["skipped"].as_u64()), (Some(2), Some(0)), "{made}");
    assert_eq!(s.undo_depth(), depth + 1);
    let pairs: Vec<(u64, u64)> = s.scene.braces().iter().map(|x| (x.a, x.b)).collect();
    assert_eq!(pairs, vec![(a, b), (b, c)]);
    let list = s.execute("support.list", &json!({})).unwrap();
    let struts = list["braces"][0]["struts"].as_array().unwrap().clone();
    assert!(!struts.is_empty());
    for st in &struts {
        let (p, q) = (&st[0], &st[1]);
        let rise = q[2].as_f64().unwrap() - p[2].as_f64().unwrap();
        let run = (q[0].as_f64().unwrap() - p[0].as_f64().unwrap()).hypot(q[1].as_f64().unwrap() - p[1].as_f64().unwrap());
        assert!(rise.atan2(run).to_degrees() >= 50.0 - 1e-9, "{st}");
    }
    // As braced already: the same braces, no step. Other settings replace them.
    let again = s.execute("support.add_braces", &json!({ "angle": 50 })).unwrap();
    assert_eq!((again["ids"].clone(), s.undo_depth()), (made["ids"].clone(), depth + 1));
    s.execute("support.add_braces", &json!({ "angle": 30, "pattern": "cross", "pairing": "all", "max_distance": 20 })).unwrap();
    assert_eq!(s.scene.braces().len(), 3);
    assert!(s.scene.braces().iter().all(|x| x.params.pattern == crate::BracePattern::Cross));
    // Another pairing rebuilds the braces among them rather than adding to them, in one step.
    let rebuilt = s.execute("support.add_braces", &json!({ "angle": 50 })).unwrap();
    assert_eq!(rebuilt["replaced"].as_u64(), Some(3));
    assert_eq!(s.scene.braces().iter().map(|x| (x.a, x.b)).collect::<Vec<_>>(), vec![(a, b), (b, c)]);
    // Only braces joining two of the supports given: `a`'s brace to `b` stays.
    s.execute("support.add_braces", &json!({ "ids": [b, c], "angle": 55 })).unwrap();
    let kept: Vec<(u64, u64, f64)> = s.scene.braces().iter().map(|x| (x.a, x.b, x.params.angle)).collect();
    assert_eq!(kept, vec![(a, b, 50.0), (b, c, 55.0)]);
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.scene.braces().len(), 3);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.scene.braces().len(), 2);

    // Printed with the supports.
    let solids = |s: &Session| s.slice_input().0.solids.len();
    let with = solids(&s);
    // Moving the model carries the braces; moving a branch's tip leaves its support's pillar, and braces, alone.
    s.execute("model.move", &json!({ "ids": [slab], "by": [5, 0, 0] })).unwrap();
    s.execute("support.move_tip", &json!({ "support": branch, "model": slab, "point": [20, 14, 20] })).unwrap();
    assert_eq!(s.scene.braces().len(), 2);
    // Editing a braced support removes its braces in the same step.
    s.execute("support.move_tip", &json!({ "support": a, "model": slab, "point": [10, 8, 20] })).unwrap();
    assert_eq!(s.scene.braces().iter().map(|x| (x.a, x.b)).collect::<Vec<_>>(), vec![(b, c)]);
    assert_eq!(solids(&s), with - 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.scene.braces().len(), 2);
    s.execute("support.place_joints", &json!({ "joints": [{ "support": c, "joint": 0, "position": [25, 10, 17] }] })).unwrap();
    assert_eq!(s.scene.braces().iter().map(|x| (x.a, x.b)).collect::<Vec<_>>(), vec![(a, b)]);
    s.execute("edit.undo", &json!({})).unwrap();

    // Saved and opened again.
    let dir = temp_dir("braces");
    let file = dir.join("braced.rsup");
    s.execute("file.save", &json!({ "path": file })).unwrap();
    let mut t = Session::new();
    t.execute("file.open", &json!({ "path": file })).unwrap();
    assert_eq!(t.scene.braces().len(), 2);
    assert_eq!(t.scene.braces().iter().map(|x| x.params).collect::<Vec<_>>(), s.scene.braces().iter().map(|x| x.params).collect::<Vec<_>>());
    std::fs::remove_dir_all(dir).ok();

    // Selected and deleted alone; a deleted support takes its braces.
    let first = s.scene.braces()[0].id;
    s.execute("support.select", &json!({ "braces": [first] })).unwrap();
    assert!(s.scene.selected.is_empty() && s.scene.selected_braces.contains(&first));
    let gone = s.execute("support.delete", &json!({})).unwrap();
    assert_eq!((gone["removed"].clone(), gone["removed_braces"].clone()), (json!([]), json!([first])));
    s.execute("support.delete", &json!({ "ids": [c] })).unwrap();
    assert!(s.scene.braces().is_empty());
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(s.scene.braces().len(), 1);
    // Cleared: every support and brace, with nothing selected, in one step; again is no step.
    let (depth, supports, models) = (s.undo_depth(), s.scene.supports().len(), s.scene.models().len());
    s.execute("support.select", &json!({ "ids": [] })).unwrap();
    assert_eq!(s.execute("support.clear", &json!({})).unwrap()["removed"], json!(supports));
    assert_eq!(s.execute("support.clear", &json!({})).unwrap()["removed"], json!(0));
    assert!(s.scene.supports().is_empty() && s.scene.braces().is_empty());
    assert_eq!((s.scene.models().len(), s.undo_depth()), (models, depth + 1));
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!((s.scene.supports().len(), s.scene.braces().len()), (supports, 1));

    // A wall between two supports leaves out the struts that would cross it.
    let mut s = Session::new();
    let slab = s.scene.add("slab".into(), boxes(&[([0.0, 0.0, 20.0], [40.0, 20.0, 22.0]), ([7.5, 0.0, 0.0], [8.5, 20.0, 10.0])]));
    let a = s.execute("support.add", &json!({ "model": slab, "point": [4, 10, 20] })).unwrap()["id"].as_u64().unwrap();
    let b = s.execute("support.add", &json!({ "model": slab, "point": [12, 10, 20] })).unwrap()["id"].as_u64().unwrap();
    let r = s.execute("support.add_braces", &json!({ "ids": [a, b], "angle": 15, "foot_gap": 0 })).unwrap();
    let list = s.execute("support.list", &json!({})).unwrap();
    let preset = s.support_settings().current();
    let all = crate::brace_struts(&routes(&s)[0], &routes(&s)[1], &crate::BraceParams { angle: 15.0, foot_gap: 0.0, ..Default::default() }, &preset);
    let kept = list["braces"][0]["struts"].as_array().map_or(0, Vec::len);
    assert!(r["ids"].as_array().map(Vec::len) == Some(1) && kept > 0 && kept < all.len(), "{r} {kept} of {}", all.len());
}

/// Renaming trims the name and refuses an empty one, an overlong one or a control character,
/// changing nothing; the same name again is no step.
#[test]
fn a_model_is_renamed_with_a_name_that_makes_sense() {
    let dir = temp_dir("rename");
    let f = fixture(&dir);
    let (mut s, a) = (f.session, f.a);
    let name = |s: &Session| s.scene.model(a).unwrap().name.clone();
    let r = s.execute("model.rename", &json!({ "id": a, "name": "  Bracket é  " })).unwrap();
    assert_eq!(r["name"], "Bracket é");
    assert_eq!(name(&s), "Bracket é");
    let depth = s.undo_depth();
    s.execute("model.rename", &json!({ "id": a, "name": "Bracket é" })).unwrap();
    assert_eq!(s.undo_depth(), depth, "the same name is no step");
    for bad in [json!(""), json!("   "), json!("a\tb"), json!("\u{7}"), json!("x".repeat(crate::MAX_NAME_CHARS + 1)), json!(3)] {
        assert!(matches!(s.execute("model.rename", &json!({ "id": a, "name": bad })), Err(EngineError::BadParams(_))), "{bad}");
    }
    s.execute("model.rename", &json!({ "id": a, "name": "é".repeat(crate::MAX_NAME_CHARS) })).unwrap();
    assert!(s.execute("model.rename", &json!({ "id": 999, "name": "x" })).is_err());
    assert!(s.execute("model.rename", &json!({ "id": a, "name": "x", "to": "y" })).is_err(), "an unknown parameter");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(name(&s), "Bracket é");
    std::fs::remove_dir_all(dir).ok();
}

/// Duplicating adds copies with their supports, selected, as one step, and leaves the clipboard
/// as it was.
#[test]
fn duplicated_models_come_with_their_supports_and_leave_the_clipboard_alone() {
    let dir = temp_dir("duplicate");
    let f = fixture(&dir);
    let (mut s, a, b) = (f.session, f.a, f.b);
    s.execute("edit.copy", &json!({ "ids": [b] })).unwrap();
    let depth = s.undo_depth();
    let r = s.execute("model.duplicate", &json!({})).unwrap();
    assert_eq!(s.undo_depth(), depth + 1);
    let [copy] = r["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect::<Vec<_>>()[..] else { panic!("{r}") };
    assert_eq!(s.scene.selected_models.iter().copied().collect::<Vec<_>>(), vec![copy]);
    assert_eq!(s.scene.model(copy).unwrap().name, s.scene.model(a).unwrap().name);
    assert_eq!(s.scene.supports().iter().filter(|t| t.model == copy).count(), 1, "the selected model's tip came along");
    let pasted = s.execute("edit.paste", &json!({})).unwrap()["ids"][0].as_u64().unwrap();
    assert_eq!(s.scene.supports().iter().filter(|t| t.model == pasted).count(), 0, "still the copied model b, which has none");
    assert!(s.execute("model.duplicate", &json!({ "ids": [] })).is_err());
    assert!(s.execute("model.duplicate", &json!({ "ids": [999] })).is_err());
    std::fs::remove_dir_all(dir).ok();
}

/// Duplicating several times adds every copy with its supports in one step, apart from everything
/// on the plate. The other models stay put unless asked to rearrange, which keeps their height.
#[test]
fn a_model_is_duplicated_several_times_with_or_without_rearranging_the_plate() {
    let dir = temp_dir("duplicate-many");
    let f = fixture(&dir);
    let (mut s, a, b) = (f.session, f.a, f.b);
    // Out of the middle and off the plate, so that rearranging has something to move.
    s.execute("model.move", &json!({ "ids": [b], "by": [20, 30, 7] })).unwrap();
    let bounds = |s: &Session| s.scene.models().iter().map(|m| (m.id, m.bounds)).collect::<Vec<_>>();
    let apart = |s: &Session| {
        let all = bounds(s);
        all.iter().enumerate().all(|(i, (_, p))| {
            all.iter().skip(i + 1).all(|(_, q)| p.max.x <= q.min.x || q.max.x <= p.min.x || p.max.y <= q.min.y || q.max.y <= p.min.y)
        })
    };
    let (before, depth) = (bounds(&s), s.undo_depth());

    let r = s.execute("model.duplicate.many", &json!({ "ids": [a], "count": 4 })).unwrap();
    let ids: Vec<u64> = r["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    assert_eq!((ids.len(), r["beside"].clone()), (4, json!([])));
    assert_eq!(s.undo_depth(), depth + 1, "one step");
    assert!(s.scene.selected_models.iter().eq(&ids), "the copies are selected");
    assert_eq!(bounds(&s)[..before.len()], before[..], "the others stay put");
    assert!(apart(&s));
    for id in &ids {
        let (copy, original) = (s.scene.model(*id).unwrap(), s.scene.model(a).unwrap());
        assert!(std::sync::Arc::ptr_eq(&copy.mesh, &original.mesh) && std::sync::Arc::ptr_eq(&copy.index, &original.index));
        assert_eq!(s.scene.supports().iter().filter(|t| t.model == *id).count(), 1, "with its support");
    }
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(bounds(&s), before);

    let r = s.execute("model.duplicate.many", &json!({ "ids": [a, b], "count": 2, "rearrange": true })).unwrap();
    assert_eq!((r["ids"].as_array().map(Vec::len), r["beside"].clone()), (Some(4), json!([])));
    let after = bounds(&s);
    let moved = after[1].1;
    assert!((moved.min.x, moved.min.y) != (before[1].1.min.x, before[1].1.min.y), "the others are arranged too");
    assert!(after.iter().zip(&before).all(|(x, y)| (x.1.min.z - y.1.min.z).abs() < 1e-9), "each at its own height");
    assert!(apart(&s));

    let content = bounds(&s);
    let max = crate::MAX_COPIES;
    for bad in [
        json!({}),
        json!({ "count": 0 }),
        json!({ "count": 2.5 }),
        json!({ "count": max + 1 }),
        json!({ "ids": [a, b], "count": max / 2 + 1 }),
        json!({ "ids": [], "count": 1 }),
        json!({ "ids": [999], "count": 1 }),
        json!({ "ids": [a], "count": 1, "rearrange": "yes" }),
        json!({ "ids": [a], "count": 1, "times": 2 }),
    ] {
        assert!(matches!(s.execute("model.duplicate.many", &bad), Err(EngineError::BadParams(_))), "{bad}");
    }
    assert_eq!(bounds(&s), content, "a refused one changes nothing");
    std::fs::remove_dir_all(dir).ok();
}

/// A hidden model and its supports leave the selection and are never selected again while
/// hidden; nothing picks them; they are left out of the slice; the project keeps them hidden; a
/// copy of one is shown.
#[test]
fn a_hidden_model_is_out_of_sight_and_out_of_the_print() {
    let dir = temp_dir("hidden");
    let f = fixture(&dir);
    let (mut s, a, b, tip) = (f.session, f.a, f.b, f.tip);
    let (models_before, unreachable_before) = {
        let (input, unreachable) = s.slice_input();
        (input.solids.iter().filter(|x| x.kind == SolidKind::Model).count(), unreachable)
    };
    assert_eq!(unreachable_before, 1, "a's tip, on the plate");
    assert!(s.scene.selected_models.contains(&a) && s.scene.selected.contains(&tip));
    let over_a = s.scene.model(a).unwrap().bounds.center() + Vec3::Z * 100.0;
    assert_eq!(s.scene.ray_hit(over_a, -Vec3::Z).map(|(id, _)| id), Some(a));

    let depth = s.undo_depth();
    let (revision, shape) = (s.scene.revision(), s.scene.shape_revision());
    s.execute("model.visibility", &json!({ "visible": false })).unwrap();
    assert_eq!(s.undo_depth(), depth + 1);
    assert!(s.scene.revision() != revision && s.scene.shape_revision() == shape, "a step, and no shape changed");
    assert!(s.scene.model(a).unwrap().hidden && !s.scene.shows(a) && !s.scene.shows_support(tip));
    assert!(s.scene.selected_models.is_empty() && s.scene.selected.is_empty() && s.scene.selected_parts.is_empty());
    assert!(s.scene.ray_hit(over_a, -Vec3::Z).is_none(), "passed through");
    let tip_at = s.scene.supports().iter().find(|t| t.id == tip).unwrap().tip;
    assert!(s.scene.support_hit(tip_at + Vec3::Z * 50.0, -Vec3::Z, |_| 1.0).is_none());
    s.execute("model.select", &json!({ "ids": [a, b] })).unwrap();
    assert_eq!(s.scene.selected_models.iter().copied().collect::<Vec<_>>(), vec![b], "a hidden model is not selected");
    s.execute("support.select", &json!({ "ids": [tip] })).unwrap();
    assert!(s.scene.selected.is_empty());
    assert!(s.execute("model.visibility", &json!({ "ids": [a] })).is_err(), "`visible` is required");
    assert!(s.execute("model.visibility", &json!({ "ids": [a, 999], "visible": true })).is_err());
    assert!(s.scene.model(a).unwrap().hidden, "all or nothing");

    let (input, unreachable) = s.slice_input();
    assert_eq!(input.solids.iter().filter(|x| x.kind == SolidKind::Model).count(), models_before - 1);
    assert_eq!(unreachable, 0, "its support is left out, not counted as unprinted");

    let back = resin_io::read_project(&resin_io::write_project(&s.scene.project()).unwrap()).unwrap();
    assert_eq!(back.models.iter().map(|m| m.hidden).collect::<Vec<_>>(), vec![true, false, false]);
    let copy = s.execute("model.duplicate", &json!({ "ids": [a] })).unwrap()["ids"][0].as_u64().unwrap();
    assert!(s.scene.shows(copy), "a copy is shown");
    s.execute("edit.undo", &json!({})).unwrap();

    s.execute("model.visibility", &json!({ "ids": [a], "visible": true })).unwrap();
    assert!(s.scene.shows(a) && s.scene.selected_models.iter().copied().eq([b]), "shown again, not selected again");
    let depth = s.undo_depth();
    s.execute("model.visibility", &json!({ "ids": [a], "visible": true })).unwrap();
    assert_eq!(s.undo_depth(), depth, "showing a shown model is no step");
    let shape = s.scene.shape_revision();
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(s.scene.model(a).unwrap().hidden);
    s.execute("edit.redo", &json!({})).unwrap();
    assert!(s.scene.shows(a));
    assert_eq!(s.scene.shape_revision(), shape, "nor undone and redone");
    s.execute("edit.undo", &json!({})).unwrap();
    std::fs::remove_dir_all(dir).ok();
}
