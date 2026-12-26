//! The 3D view: models, origin grid and axes, the plate's outline, the axis gizmo, and camera
//! input. In Slice edition with a job, the layer slider over it, the solids cut at the shown
//! layer, or the 2D layer view in its place.

use std::collections::BTreeSet;
use std::sync::Arc;

use egui::{Align2, FontId, Pos2, Rect, Sense, Stroke, pos2, vec2};
use resin_engine::SupportSettings;
use resin_engine::geom::Vec3;
use resin_engine::render::{Line, Overlay, StandardView, plate_surface};

use crate::gpu::{Cap, Clip, Lens, ModelDraw, PlateDraw, Sphere, ViewFrame, ViewportCallback};
use crate::support_routes::{Selection, SupportMesh};
use crate::supports::Hover;
use crate::theme::{Tokens, linear};
use crate::{
    EditMode, ResinApp, box_select, gizmo, i18n, layer_preview, layer_view, navigation, objects, support_brace, support_line, supports, transform,
};

/// The see-through lens round the pointer while X is held: its radius, in tip contact radii at
/// the depth under the pointer, and how opaque the supports are over its inner half (they fade
/// back to opaque at its edge).
const LENS_TIPS: f64 = 20.0;
const LENS_ALPHA: f32 = 0.0;

pub fn show(app: &mut ResinApp, ui: &mut egui::Ui, tokens: &Tokens) {
    let rect = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_role(egui::accesskit::Role::Canvas);
        node.set_label(i18n::tr("viewport.name"));
    });
    app.viewport_rect = Some(rect);
    app.step_view_animation(ui.ctx());
    if !layer_preview::active(app) {
        app.preview.release();
    }
    layer_preview::slider(app, ui.ctx(), rect, tokens);
    if layer_preview::active(app) && app.preview.flat {
        layer_view::show(app, ui, rect, &resp, tokens);
        return;
    }
    app.preview.probe = None;
    // The models are drawn into this slot once the gizmo has moved them, and the gizmo over them.
    let painter = ui.painter_at(rect);
    let scene_slot = painter.add(egui::Shape::Noop);
    let gizmo_id = egui::Id::unique("transform_gizmo");
    // A press on a gizmo handle belongs to it: neither the camera nor picking may take it.
    let pressed_triad = triad(app);
    let pressed_on = ui.input(|i| i.pointer.press_origin().filter(|_| i.pointer.primary_pressed()));
    let proj = navigation::Proj { cam: app.session.camera, rect };
    app.gizmo_grab = gizmo::dragging(ui.ctx(), gizmo_id)
        || pressed_triad.zip(pressed_on).is_some_and(|(t, p)| resp.contains_pointer() && gizmo::contains_pointer(&proj, &t, p));
    support_line::wheel(app, ui, &resp);
    navigation::handle(app, ui, rect, &resp);
    let proj = navigation::Proj { cam: app.session.camera, rect };
    if let Some(t) = triad(app) {
        let free = ui.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt);
        let step = gizmo::snap_step(app.session.camera.half_height());
        if let Some(g) = gizmo::show(ui, &painter, &proj, gizmo_id, &t, step, free, tokens) {
            match app.mode {
                EditMode::Object => transform::drag(app, g),
                EditMode::Support => supports::drag(app, g),
                EditMode::Slice => {}
            }
        }
    } else {
        gizmo::cancel(ui.ctx(), gizmo_id);
    }
    match app.mode {
        EditMode::Object => {
            app.supports.clear();
            objects::handle(app, ui, &proj, &resp);
        }
        EditMode::Support => supports::handle(app, ui, &proj, &resp),
        EditMode::Slice => {
            app.supports.clear();
            objects::handle(app, ui, &proj, &resp);
        }
    }
    support_line::refresh(app);
    support_brace::refresh(app);
    box_select::track(app, ui, &proj);

    let (frame, step) = frame(app, ui.ctx(), rect, tokens);
    let (right, up, back) = app.session.camera.basis();
    let cam = app.session.camera;
    painter.set(scene_slot, egui_wgpu::Callback::new_paint_callback(rect, ViewportCallback { rect, frame }));

    axis_gizmo(&painter, rect, right, up, back, tokens);
    box_select::paint(app, &painter, tokens);
    painter.text(
        rect.right_bottom() + vec2(-10.0, -8.0),
        Align2::RIGHT_BOTTOM,
        i18n::format(
            "viewport.caption",
            &[("step", &fmt_step(step)), ("projection", &i18n::tr(if cam.fov > 0.0 { "viewport.perspective" } else { "viewport.orthographic" }))],
        ),
        FontId::proportional(12.0),
        tokens.text_dim,
    );
    if app.session.scene.models().is_empty() {
        painter.text(rect.center(), Align2::CENTER_CENTER, i18n::tr("viewport.empty"), FontId::proportional(16.0), tokens.text_dim);
    }
    if ui.input(|i| !i.raw.hovered_files.is_empty()) {
        painter.rect_stroke(rect.shrink(3.0), 4.0, Stroke::new(3.0, tokens.axis_z), egui::StrokeKind::Inside);
    }
}

/// This frame of the 3D view over `rect`, and the grid's step.
pub(crate) fn frame(app: &mut ResinApp, ctx: &egui::Context, rect: Rect, tokens: &Tokens) -> (ViewFrame, f64) {
    let cam = app.session.camera;
    let aspect = f64::from(rect.width().max(1.0)) / f64::from(rect.height().max(1.0));
    let printer = &app.session.print_config().printer;
    let (px, py) = (printer.display_x, printer.display_y);
    let style = tokens.overlay();
    let shown = app.prefs.build_plate.then(|| Overlay::plate(px, py, &style).zip(plate_surface(px, py))).flatten();
    let (mut overlay, plate, outline) = match shown {
        Some((overlay, surface)) => (overlay, Some(PlateDraw { surface, color: linear(tokens.plate), arrow: linear(tokens.plate_arrow) }), None),
        None => (Overlay::build(&cam, aspect, &style), None, Some(plate_outline(px, py, linear(tokens.grid_major)))),
    };
    overlay.lines.extend(outline.iter().flatten());
    let r = overlay.radius;
    // The axis an amount is typed along, across the grid.
    let typed_axis = transform::typed_axis(app).map(|(c, dir, axis)| {
        let color = linear(tokens.axes().get(axis).copied().unwrap_or(tokens.axis_x));
        Line { a: c - dir * r, b: c + dir * r, color }
    });
    overlay.lines.extend(typed_axis);
    let branch = supports::tip_preview(app).map(|(a, b)| Line { a, b, color: linear(tokens.support_preview) });
    overlay.lines.extend(branch);
    let line = support_line::guide(app).map(|(a, b, _)| Line { a, b, color: linear(tokens.support_preview) });
    overlay.lines.extend(line);
    let struts: Vec<Line> = support_brace::preview_struts(app).map(|(a, b)| Line { a, b, color: linear(tokens.support_preview) }).collect();
    overlay.lines.extend(struts.iter().copied());
    let preset = *app.session.support_settings();
    if !hold_supports(app, &preset) {
        ctx.request_repaint();
    }
    let objects = selected_objects(app);
    let moving = supports::moving(app);
    let braced = support_brace::tool(app).map(|t| t.supports.clone());
    let selection = match &braced {
        Some(roots) => Selection::Pillars(roots),
        None if app.mode == EditMode::Support => Selection::Supports,
        None => Selection::Models(&objects),
    };
    let support_mesh = app.routes.mesh(&app.session.scene, &preset, selection, moving);
    let hidden = app.session.scene.hidden_models();
    let supports_hidden: BTreeSet<u64> = hidden.union(&app.held_supports).copied().collect();
    let colors = [tokens.support, tokens.support_selected, tokens.support_unreachable].map(linear);
    let spheres = support_spheres(app, tokens);
    let joints = joint_spheres(&support_mesh, &supports_hidden, &colors, supports::pillar_alpha(app));
    let handles = joint_handles(app, &support_mesh, &supports_hidden, tokens);
    let mut solid = app.session.scene.bounds().union(&support_mesh.bounds);
    for s in spheres.iter().chain(&joints).chain(&handles) {
        let r = f64::from(s.radius);
        solid.add(s.center - Vec3::new(r, r, r));
        solid.add(s.center + Vec3::new(r, r, r));
    }
    let mut bounds = solid;
    bounds.add(overlay.center + Vec3::new(-r, -r, 0.0));
    bounds.add(overlay.center + Vec3::new(r, r, overlay.step * 10.0));
    for l in outline.iter().flatten().chain(&typed_axis).chain(&branch).chain(&struts) {
        bounds.add(l.a);
        bounds.add(l.b);
    }
    for p in plate.iter().flat_map(|p| p.surface.plate.iter().chain(&p.surface.arrow)).flatten() {
        bounds.add(*p);
    }
    let (right, up, back) = cam.basis();
    // A key light from the viewer's upper left, so faces read apart; a fill from the eye.
    let light = (right * -0.45 + up * 0.65 + back * 0.6).normalized().unwrap_or(back);
    let image = clip_plane(app).and_then(|_| app.preview.image(app.session.job()?, &app.slicer, app.max_texture));
    // A layer of the running job may have a new layer height: the cut follows its top.
    let clip = clip_plane(app).map(|c| Clip { above: image.as_ref().map_or(c.above, |i| i.z), ..c });
    let cap = image.zip(clip).map(|(image, c)| {
        let dim = layer_preview::image_dimmed(app, &image);
        Cap { image, z: c.above, color: linear(tokens.model), edge: linear(tokens.cap_edge), dim }
    });
    let frame = ViewFrame {
        view_proj: cam.view_proj_bounds(aspect, &bounds, &solid).to_f32(),
        light,
        back,
        bg_top: linear(tokens.viewport_top),
        bg_bottom: linear(tokens.viewport_bottom),
        grid_center: overlay.center,
        grid_radius: overlay.radius,
        lines: overlay.lines,
        plate,
        spheres,
        joints,
        handles,
        models: model_draws(app, tokens, &objects),
        hidden,
        supports_hidden,
        supports: Some(support_mesh),
        support_colors: colors,
        pillar_alpha: supports::pillar_alpha(app),
        lens: app.supports.lens.and_then(|p| {
            let ppp = ctx.pixels_per_point();
            Some(Lens { center: [p.x * ppp, p.y * ppp], radius: lens_radius(app, rect, p)? * ppp, alpha: LENS_ALPHA })
        }),
        overhang: linear(tokens.overhang),
        clip,
        cap,
    };
    (frame, overlay.step)
}

/// Bring the routes towards the scene, but not while a transform gesture moves models: theirs
/// are held out of sight until the gesture is over and every route and raft is redone. Whether
/// routing is done for now.
fn hold_supports(app: &mut ResinApp, preset: &SupportSettings) -> bool {
    if let Some(moving) = transform::moving(app).cloned() {
        app.held_supports.extend(moving);
        return true;
    }
    let pending = app.routes.update(&app.session.scene, preset) || app.routes.raft_pending();
    if !pending {
        app.held_supports.clear();
    }
    !pending
}

/// The scene for a printer file's preview: seen from the iso view, fitted to the models and
/// supports, every model in its plain colour, without the grid, the plate's outline, the
/// selection or any handle.
pub(crate) fn preview_frame(app: &mut ResinApp, tokens: &Tokens, aspect: f64) -> ViewFrame {
    let preset = *app.session.support_settings();
    app.routes.update(&app.session.scene, &preset);
    app.routes.wait_raft();
    let support_mesh = app.routes.mesh(&app.session.scene, &preset, Selection::None, None);
    let hidden = app.session.scene.hidden_models();
    let colors = [tokens.support, tokens.support_selected, tokens.support_unreachable].map(linear);
    let joints = joint_spheres(&support_mesh, &hidden, &colors, 1.0);
    let mut solid = app.session.scene.bounds().union(&support_mesh.bounds);
    for s in &joints {
        let r = f64::from(s.radius);
        solid.add(s.center - Vec3::new(r, r, r));
        solid.add(s.center + Vec3::new(r, r, r));
    }
    let mut cam = app.session.camera;
    cam.set_view(StandardView::Iso);
    cam.fit_aspect(&solid, aspect);
    let (right, up, back) = cam.basis();
    let light = (right * -0.45 + up * 0.65 + back * 0.6).normalized().unwrap_or(back);
    let model = linear(tokens.model);
    let models = app
        .session
        .scene
        .models()
        .iter()
        .map(|m| ModelDraw { id: m.id, mesh: Arc::clone(&m.mesh), transform: m.transform, color: model, overhang: false })
        .collect();
    ViewFrame {
        view_proj: cam.view_proj_bounds(aspect, &solid, &solid).to_f32(),
        light,
        back,
        bg_top: linear(tokens.viewport_top),
        bg_bottom: linear(tokens.viewport_bottom),
        grid_center: solid.center(),
        grid_radius: 0.0,
        lines: Vec::new(),
        plate: None,
        spheres: Vec::new(),
        joints,
        handles: Vec::new(),
        models,
        supports_hidden: hidden.clone(),
        hidden,
        supports: Some(support_mesh),
        support_colors: colors,
        pillar_alpha: 1.0,
        lens: None,
        overhang: linear(tokens.overhang),
        clip: None,
        cap: None,
    }
}

/// What is kept of the solids: in Slice edition with a job, up to the shown layer's top, and from
/// the lowest shown layer's bottom once that is raised.
pub(crate) fn clip_plane(app: &ResinApp) -> Option<Clip> {
    if !layer_preview::active(app) {
        return None;
    }
    let layers = &app.session.job()?.sliced.layers;
    let above = layers.get(app.preview.top)?.z;
    let below = match app.preview.bottom.checked_sub(1) {
        Some(i) => layers.get(i)?.z,
        None => f32::MIN,
    };
    Some(Clip { below, above })
}

/// The gizmo of the edit mode: the transform tool's, or the arrows on selected support joints.
fn triad(app: &ResinApp) -> Option<gizmo::Triad> {
    match app.mode {
        EditMode::Object => transform::triad(app),
        EditMode::Support => supports::triad(app),
        EditMode::Slice => None,
    }
}

/// The printer's display, `x` by `y` mm centred on the origin, on the ground: what fits on the
/// plate is inside it.
fn plate_outline(x: f64, y: f64, color: [f32; 4]) -> [Line; 4] {
    let (hx, hy) = (x / 2.0, y / 2.0);
    let c = [Vec3::new(-hx, -hy, 0.0), Vec3::new(hx, -hy, 0.0), Vec3::new(hx, hy, 0.0), Vec3::new(-hx, hy, 0.0)];
    [0, 1, 2, 3].map(|i| Line { a: c[i], b: c[(i + 1) % 4], color })
}

/// The models lit as selected objects, each with its supports, braces and raft: the selected
/// models in Object and Slice mode, none in Support mode, where supports are selected apart.
fn selected_objects(app: &ResinApp) -> BTreeSet<u64> {
    if app.mode == EditMode::Support { BTreeSet::new() } else { app.session.scene.selected_models.clone() }
}

/// Every model, hidden ones too, so their meshes stay uploaded; the `objects` in their own
/// colour; in Support mode, with the faces that need supports tinted.
fn model_draws(app: &ResinApp, tokens: &Tokens, objects: &BTreeSet<u64>) -> Vec<ModelDraw> {
    let scene = &app.session.scene;
    let (plain, selected) = (linear(tokens.model), linear(tokens.model_selected));
    scene
        .models()
        .iter()
        .map(|m| {
            let picked = objects.contains(&m.id);
            ModelDraw {
                id: m.id,
                mesh: Arc::clone(&m.mesh),
                transform: m.transform,
                color: if picked { selected } else { plain },
                overhang: app.mode == EditMode::Support,
            }
        })
        .collect()
}

/// The supports' round joints but the `hidden` models', in their look's colour, the pillars' as
/// opaque as `pillar_alpha`.
fn joint_spheres(mesh: &SupportMesh, hidden: &BTreeSet<u64>, colors: &[[f32; 4]; 3], pillar_alpha: f32) -> Vec<Sphere> {
    mesh.joints
        .iter()
        .filter(|j| !hidden.contains(&j.4))
        .filter_map(|&(center, radius, look, tip, _)| {
            let [r, g, b, _] = *colors.get(look.index())?;
            Some(Sphere { center, radius, color: [r, g, b, if tip { 1.0 } else { pillar_alpha }] })
        })
        .collect()
}

/// The lens's radius in points: `LENS_TIPS` contact radii at the depth under `p`, so it covers as
/// much of the model at any zoom. Capped at the view's size, which it covers whole by then.
fn lens_radius(app: &ResinApp, rect: Rect, p: Pos2) -> Option<f32> {
    let proj = navigation::Proj { cam: app.session.camera, rect };
    let at = match app.supports.hover {
        Some(Hover::Surface { point, .. }) => point,
        _ => navigation::zoom_point(app, rect, p),
    };
    let world = LENS_TIPS * app.session.support_settings().current().tip.contact_diameter / 2.0;
    let (a, b) = (proj.to_screen(at)?, proj.to_screen(at + app.session.camera.up_dir() * world)?);
    Some(a.distance(b).min(rect.size().length()))
}

/// Where a tip would go under the pointer, and a tip line's points.
fn support_spheres(app: &ResinApp, tokens: &Tokens) -> Vec<Sphere> {
    let mut out = Vec::new();
    if let Some(Hover::Surface { point, .. }) = app.supports.hover {
        let radius = app.session.support_settings().current().tip.contact_diameter / 2.0;
        out.push(Sphere { center: point, radius: radius as f32, color: linear(tokens.support_preview) });
    }
    // The line's points: green where they land, in the warning colour where they hang in the air.
    let radius = (app.session.support_settings().current().tip.contact_diameter / 2.0) as f32;
    let (landed, off) = (linear(tokens.support_preview), linear(tokens.warning));
    let points = support_line::points(app).iter().map(|p| match p.hit {
        Some((_, at, _)) => Sphere { center: at, radius, color: landed },
        None => Sphere { center: p.at, radius, color: off },
    });
    out.extend(points);
    out.extend(support_line::guide(app).and_then(|(.., end)| end).map(|center| Sphere { center, radius, color: landed }));
    out
}

/// The selected joints' handles and the selected supports' contact handles, in Support edition
/// only: the joints and tips are what it edits.
fn joint_handles(app: &ResinApp, mesh: &SupportMesh, hidden: &BTreeSet<u64>, tokens: &Tokens) -> Vec<Sphere> {
    if app.mode != EditMode::Support {
        return Vec::new();
    }
    let color = linear(tokens.support_selected);
    let joints =
        mesh.handles.iter().filter(|h| h.selected && !hidden.contains(&h.model)).map(|h| Sphere { center: h.center, radius: h.radius, color });
    let contact = linear(tokens.support_preview);
    let tips = supports::tip_handles(app).into_iter().map(|(_, center, r)| Sphere { center, radius: r as f32, color: contact });
    joints.chain(tips).collect()
}

fn fmt_step(step: f64) -> String {
    if step >= 1.0 { format!("{step:.0}") } else { format!("{step}") }
}

/// The world axes as seen from the camera, in the view's lower-left corner; nearer axes drawn
/// last.
fn axis_gizmo(painter: &egui::Painter, rect: Rect, right: Vec3, up: Vec3, back: Vec3, t: &Tokens) {
    let size = 36.0;
    let centre = pos2(rect.left() + size + 18.0, rect.bottom() - size - 18.0);
    let mut axes = [(Vec3::X, t.axis_x, "X"), (Vec3::Y, t.axis_y, "Y"), (Vec3::Z, t.axis_z, "Z")];
    axes.sort_by(|a, b| a.0.dot(back).total_cmp(&b.0.dot(back)));
    for (axis, colour, label) in axes {
        let tip: Pos2 = centre + vec2(axis.dot(right) as f32, -(axis.dot(up) as f32)) * size;
        painter.line_segment([centre, tip], Stroke::new(2.5, colour));
        painter.circle_filled(tip, 8.0, colour);
        painter.text(tip, Align2::CENTER_CENTER, label, FontId::proportional(11.0), egui::Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;
    use serde_json::json;

    /// A cube of side `a` on the plate, as ASCII STL.
    pub(crate) fn cube_stl(a: f32) -> String {
        let quads = [
            [(0., 0., 0.), (0., 1., 0.), (1., 1., 0.), (1., 0., 0.)],
            [(0., 0., 1.), (1., 0., 1.), (1., 1., 1.), (0., 1., 1.)],
            [(0., 0., 0.), (1., 0., 0.), (1., 0., 1.), (0., 0., 1.)],
            [(0., 1., 0.), (0., 1., 1.), (1., 1., 1.), (1., 1., 0.)],
            [(0., 0., 0.), (0., 0., 1.), (0., 1., 1.), (0., 1., 0.)],
            [(1., 0., 0.), (1., 1., 0.), (1., 1., 1.), (1., 0., 1.)],
        ];
        let v = |p: (f32, f32, f32)| format!("vertex {} {} {}", p.0 * a, p.1 * a, p.2 * a);
        let mut text = String::from("solid cube\n");
        for [a, b, c, d] in quads {
            for [p, q, r] in [[a, b, c], [a, c, d]] {
                text += &format!("facet normal 0 0 0\nouter loop\n{}\n{}\n{}\nendloop\nendfacet\n", v(p), v(q), v(r));
            }
        }
        text + "endsolid cube\n"
    }

    /// A model moved by the Move tool's gizmo has its supports and raft out of sight while the
    /// drag runs, and none rerouted; once the button is up they show again where it left them.
    /// The other model's supports stay drawn throughout.
    #[test]
    fn supports_wait_for_a_transform_gesture_to_end() {
        let mut app = ResinApp::build(Prefs::default(), &[]);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let tokens = Tokens::for_dark(true);
        let path = std::env::temp_dir().join(format!("resin-ui-held-{}.stl", std::process::id()));
        let text = "solid p\nfacet normal 0 0 0\nouter loop\nvertex 0 0 10\nvertex 0 20 10\nvertex 20 20 10\nendloop\nendfacet\nendsolid p\n";
        std::fs::write(&path, text).unwrap();
        let mut ids = Vec::new();
        for _ in 0..2 {
            let m = app.run("file.import_stl", json!({ "path": path, "fit": false })).unwrap()["id"].as_u64().unwrap();
            let at = app.session.scene.model(m).unwrap().bounds.min;
            app.run("support.add", json!({ "model": m, "point": [at.x + 5.0, at.y + 10.0, at.z], "normal": [0, 0, -1] })).unwrap();
            ids.push(m);
        }
        std::fs::remove_file(&path).ok();
        let [a, b] = ids[..] else { panic!("two models") };
        let support = app.session.scene.supports().iter().find(|s| s.model == a).unwrap().id;
        let settle = |app: &mut ResinApp| {
            for _ in 0..1000 {
                app.routes.wait_raft();
                let (f, _) = frame(app, &ctx, rect, &tokens);
                if app.held_supports.is_empty() && !app.routes.update(&app.session.scene, app.session.support_settings()) {
                    return f;
                }
            }
            panic!("routing never settled");
        };
        settle(&mut app);
        let head = app.routes.route(support).unwrap().head;

        app.run("model.select", json!({ "ids": [a] })).unwrap();
        transform::open(&mut app, transform::Op::Move);
        let shift = Vec3::new(30.0, 0.0, 0.0);
        let drag = |started, done| gizmo::Drag { handle: gizmo::Handle::Axis(0), change: gizmo::Change::Translate(shift), started, done };
        transform::drag(&mut app, drag(true, false));
        let (f, _) = frame(&mut app, &ctx, rect, &tokens);
        assert!(f.supports_hidden.contains(&a) && !f.supports_hidden.contains(&b), "the moved model's supports alone are held");
        assert!(!f.hidden.contains(&a), "the model itself is drawn");
        let mesh = f.supports.unwrap();
        assert!(mesh.runs.iter().any(|r| r.models == [b; 2] && r.shown(&f.supports_hidden)), "the other model's supports are drawn");
        assert!(mesh.runs.iter().filter(|r| r.models.contains(&a)).all(|r| !r.shown(&f.supports_hidden)), "no run of the moved model");
        assert_eq!(f.joints.len(), mesh.joints.iter().filter(|j| j.4 != a).count(), "no joint of the moved model");
        assert_eq!(app.routes.route(support).unwrap().head, head, "nothing rerouted during the drag");

        transform::drag(&mut app, drag(false, true));
        let (f, _) = frame(&mut app, &ctx, rect, &tokens);
        assert!(f.supports_hidden.contains(&a), "still held while the button is down");
        app.session.end_step();
        let f = settle(&mut app);
        assert!(f.supports_hidden.is_empty(), "shown again once the gesture is over and rerouted");
        let moved = app.routes.route(support).unwrap().head;
        assert!((moved - head - shift).len() < 1e-6, "the support followed the model: {moved:?} from {head:?}");
    }

    #[test]
    fn the_cut_follows_the_shown_layer_in_slice_edition_only() {
        let mut app = ResinApp::build(Prefs::default(), &[]);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let tokens = Tokens::for_dark(true);
        let dir = std::env::temp_dir().join(format!("resin-ui-cut-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stl = dir.join("cube.stl");
        std::fs::write(&stl, cube_stl(10.0)).unwrap();
        app.run("file.import_stl", json!({ "path": stl, "fit": false })).unwrap();
        std::fs::remove_dir_all(dir).ok();
        app.run("print.slice", json!({})).unwrap();
        assert!(app.session.job().is_some(), "sliced");
        app.preview.sync(app.session.job());

        let (f, _) = frame(&mut app, &ctx, rect, &tokens);
        assert!(f.clip.is_none() && f.cap.is_none(), "Object edition cuts nothing");

        app.mode = EditMode::Slice;
        app.preview.set_top(50);
        let (f, _) = frame(&mut app, &ctx, rect, &tokens);
        let z = app.session.job().unwrap().sliced.layers[50].z;
        assert_eq!(f.clip.map(|c| (c.above, c.below)), Some((z, f32::MIN)));
        let cap = f.cap.expect("capped");
        assert_eq!(cap.z, z);
        assert_eq!(cap.image.key.1, 50);

        app.preview.set_bottom(10);
        let below = app.session.job().unwrap().sliced.layers[9].z;
        assert_eq!(clip_plane(&app).map(|c| c.below), Some(below), "the lowest shown layer's bottom");

        app.mode = EditMode::Support;
        assert!(frame(&mut app, &ctx, rect, &tokens).0.clip.is_none());
    }

    /// The build plate by default; with the preference off, the ground grid following the zoom
    /// and the plate's outline, as before.
    #[test]
    fn the_build_plate_preference_keeps_the_old_ground_grid() {
        let mut app = ResinApp::build(Prefs::default(), &[]);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let tokens = Tokens::for_dark(true);
        app.session.camera.distance = 5000.0;
        let printer = app.session.print_config().printer.clone();
        let (hx, hy) = (printer.display_x / 2.0, printer.display_y / 2.0);

        let (f, step) = frame(&mut app, &ctx, rect, &tokens);
        assert_eq!(step, 10.0, "10 mm at any zoom");
        assert_eq!(f.plate.map(|p| p.surface), plate_surface(printer.display_x, printer.display_y));
        let on_plate = |l: &Line| [l.a, l.b].iter().all(|p| p.x.abs() <= hx && p.y.abs() <= hy);
        assert!(f.lines.iter().all(on_plate));

        app.prefs.build_plate = false;
        let (f, step) = frame(&mut app, &ctx, rect, &tokens);
        let aspect = 800.0 / 600.0;
        let mut old = Overlay::build(&app.session.camera, aspect, &tokens.overlay());
        old.lines.extend(plate_outline(printer.display_x, printer.display_y, linear(tokens.grid_major)));
        assert!(f.plate.is_none());
        assert_eq!((f.lines, step), (old.lines, old.step));
    }
}
