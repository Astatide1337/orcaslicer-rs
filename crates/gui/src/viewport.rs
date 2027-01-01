//! Prepare camera, selection, overlays and gizmo interaction.
use super::*;
impl App {
    pub(super) fn canvas(&mut self, ui: &mut Ui, rs: Option<&RenderState>) {
        if self.prepare.panels.assembly {
            self.assembly(ui, rs);
            return;
        }
        let bar = self.prepare.brush.as_ref().is_some_and(|b| b.channel.is_none());
        if bar {
            self.brush_bar(ui);
        }
        // A click that closes an open menu or list does nothing else, as the system's menus have it.
        let covered = Id::new("press under a menu");
        if ui.input(|i| i.pointer.any_pressed()) {
            let open = Popup::is_any_open(ui.ctx());
            ui.data_mut(|d| d.insert_temp(covered, open));
        }
        let covered = ui.data(|d| d.get_temp::<bool>(covered)) == Some(true);
        let sense = if covered { Sense::hover() } else { Sense::click_and_drag() };
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), sense);
        self.scene_canvas(ui, rs, rect, &r);
        self.paint_panel(ui.ctx(), rect);
        if !bar {
            self.toolbar(ui, rect);
        }
        self.collapse_button(ui, rect);
        self.corner(ui, rect);
    }
    fn scene_canvas(&mut self, ui: &mut Ui, rs: Option<&RenderState>, rect: Rect, r: &Response) {
        if r.clicked() || r.drag_started() {
            self.prepare.object_focus = false;
        }
        if rect.width() < 1. || rect.height() < 1. {
            return;
        }
        let focus = self.desktop.flag("focus_mode");
        let scene = &mut self.editor.scene;
        let size = V2::new(rect.width(), rect.height());
        let fit = self.camera.bed_zoom(size, scene);
        let cam = &mut self.camera;
        if let Some(what) = self.fit.take() {
            cam.fit(what, size, scene);
        }
        self.previous_size = Some(size);
        let ears = matches!(self.prepare.operation, Some((_, _, operations::Operation::Ears(_))));
        if !ears
            && self.prepare.window().is_none()
            && self.prepare.brush.is_none()
            && r.drag_started_by(PointerButton::Primary)
            && ui.input(|i| i.modifiers.shift)
        {
            self.prepare.start = ui.input(|i| i.pointer.press_origin());
        }
        let plane = if let Some((_, rev, operations::Operation::Window(g))) = &mut self.prepare.operation
            && *rev == self.editor.revision
            && g.plane_input(scene, cam, r)
        {
            self.view = None;
            ui.ctx().request_repaint();
            true
        } else {
            false
        };
        let held = !plane
            && !ears
            && self.prepare.start.is_none()
            && self.prepare.window().is_none()
            && self.prepare.brush.is_none()
            && {
                let m = cam.matrix(size);
                self.drag_parts(ui, r, m)
            };
        let cut = {
            let m = self.camera.matrix(V2::new(rect.width(), rect.height()));
            self.grab_tool(ui, r, m)
        };
        let cam = &mut self.camera;
        if !plane
            && !held
            && !cut
            && self.prepare.start.is_none()
            && (r.dragged_by(PointerButton::Middle)
                || self.prepare.brush.as_ref().is_none_or(|b| b.stroke.is_none())
                    && !(ears && self.prepare.ears.busy())
                    && r.dragged())
        {
            cam.drag(r, &mut self.desktop);
        }
        // Ctrl and Alt turn the wheel to the brush and its section, as in `GLGizmoPainterBase::gizmo_event`.
        let wheel = self.prepare.brush.as_ref().is_some() && r.hovered() && {
            ui.input(|i| i.modifiers.command || i.modifiers.alt)
        };
        if wheel {
            self.brush_wheel(ui);
        } else if ears && r.hovered() && ui.input(|i| i.modifiers.command) {
            self.ear_wheel(ui);
        } else {
            self.camera.scroll(ui, r, 0.2 * fit, &self.desktop);
        }
        let cam = &mut self.camera;
        let m = cam.matrix(V2::new(rect.width(), rect.height()));
        let ghost =
            !ears && self.prepare.brush.is_none() && self.prepare.window().is_none() && self.imex_picker(ui, r, m);
        let quiet = !ears && self.prepare.brush.is_none() && self.prepare.window().is_none();
        if let Some(at) = r.hover_pos().filter(|_| ui.input(|i| i.pointer.is_moving())) {
            self.prepare.pointer = Some(at);
        }
        let ghost = ghost || quiet && self.prepare.menu.over;
        let tool = self.prepare.brush.is_some()
            || ears && self.prepare.ears.removed
            || self.prepare.window().is_some_and(|g| g.id == "gizmo_cut");
        self.drop_drawing(ui, rect, m, focus);
        if !tool && r.secondary_clicked() {
            self.prepare.context = r.interact_pointer_pos().map(|pos| {
                let p = (pos - rect.center()) / rect.size();
                self.pick_for_menu(m, V2::new(2. * p.x, -2. * p.y), focus)
            });
        }
        if !tool && let Some(target) = self.prepare.context {
            self.context_menu(r, target);
        }
        let faces = if ears { self.ear_faces(m) } else { self.text_guides().unwrap_or_default() };
        let scene = &mut self.editor.scene;
        if let Some(brush) = &mut self.prepare.brush {
            // A press on the object starts a stroke. One beside it or with Ctrl moves the view instead.
            let (pressed, down, moved, keys, secondary) = ui.input(|i| {
                let p = &i.pointer;
                let secondary = p.secondary_down() || p.secondary_pressed();
                (p.any_pressed(), p.primary_down() || secondary, p.is_moving(), i.modifiers, secondary)
            });
            if pressed {
                brush.start = r.interact_pointer_pos();
            }
            let paints = !secondary || brush.channel != Some(orca_edit::PaintChannel::Colour);
            // A quick click goes down and up again within a frame.
            let pressed_here = r.is_pointer_button_down_on() || r.clicked() || r.secondary_clicked();
            let begins = pressed && pressed_here && brush.stroke.is_none() && paints;
            if !down && !pressed || keys.command {
                (brush.stroke, brush.previous) = (None, None);
            } else if (begins || moved && brush.stroke.is_some())
                && let Some(pos) = r.interact_pointer_pos()
            {
                // A vertical or horizontal brush stays on the line where the button went down.
                let pos = match brush.start {
                    Some(start) if brush.vertical => pos2(start.x, pos.y),
                    Some(start) if brush.horizontal => pos2(pos.x, start.y),
                    _ => pos,
                };
                let p = (pos - rect.center()) / rect.size();
                let only = scene.active_instance();
                let hit = painting::section_hit(scene, m, V2::new(2. * p.x, -2. * p.y), brush.section, only);
                brush.previous = brush.previous.filter(|_| hit.is_some());
                if let Some(hit) = hit {
                    let secondary = *brush.stroke.get_or_insert(secondary);
                    match self.editor.stroke(true, |s| brush.apply(s, hit, keys.shift, secondary)) {
                        Ok(_) => brush.previous = Some(hit),
                        Err(e) => {
                            self.message = e;
                            brush.previous = None;
                        }
                    }
                }
                brush.stroke = brush.stroke.filter(|_| down);
            }
        } else if !ghost
            && !ears
            && self.prepare.window().is_none()
            && r.clicked()
            && let Some(pos) = r.interact_pointer_pos()
        {
            let p = (pos - rect.center()) / rect.size();
            let keys = ui.input(|i| i.modifiers);
            let p = V2::new(2. * p.x, -2. * p.y);
            let hit =
                painting::hit(scene, m, p).filter(|h| !focus || render::focused_instance(scene, h.object, h.instance));
            if hit.is_none()
                && !focus
                && let Some(plate) = plate_at(scene, m, p)
            {
                scene.current = plate;
            }
            // Alt selects a part. Ctrl adds to the parts or copies of one object that are selected already.
            let part = hit.filter(|h| {
                let o = &scene.model.objects[h.object];
                let parts = scene.selected.contains(&h.object) && o.volumes.iter().any(|v| scene.picks(v.id));
                o.volumes.len() > 1 && (keys.alt || keys.command && parts)
            });
            if !keys.command && part.is_none() {
                scene.focus = None;
                scene.selected.clear();
            }
            if let Some(hit) = part {
                let o = &scene.model.objects[hit.object];
                let (object, id) = (o.id, o.volumes[hit.volume].id);
                scene.choose(hit.object, id, keys.command);
                self.settings.scope = scene
                    .focus()
                    .map_or(crate::fields::Scope::Object(object), |v| crate::fields::Scope::Part(object, v));
            } else if let Some(hit) = hit {
                let i = hit.object;
                let o = &scene.model.objects[i];
                scene.focus = (o.instances.len() > 1).then_some(o.instances[hit.instance].id);
                if !scene.selected.insert(i) {
                    scene.selected.remove(&i);
                }
            }
            if r.double_clicked() {
                let one = scene.selected.len() == 1;
                if self.prepare.object_settings != one {
                    self.show_objects(one);
                }
            }
            self.view = None;
        }
        let tool = self.editor.dragging();
        let section = self.prepare.brush.as_ref().and_then(|b| b.section).or_else(|| self.view_section());
        let shown = self.shown_parts();
        let window = self.prepare.window();
        let boolean = window.is_some_and(|g| g.id == "gizmo_mesh_boolean");
        let cutting = window.is_some_and(|g| g.id == "gizmo_cut");
        let preview_wireframe = window.and_then(|g| g.simplify_wireframe());
        let scene = &mut self.editor.scene;
        // After an undo the tool may still hold an object that is gone.
        let fresh = self.prepare.operation.as_ref().is_some_and(|(_, rev, _)| *rev == self.editor.revision);
        let cut = self.prepare.window().filter(|_| fresh).and_then(|g| g.look(scene, &self.camera, m));
        let only = scene.active_instance().filter(|_| ears || cutting || boolean || self.prepare.brush.is_some());
        let copies: usize = scene.model.objects.iter().map(|o| o.instances.len()).sum();
        self.notices.hiding(only.is_some() && copies > 1, &self.cat);
        if !boolean {
            self.notices.dismiss(self.cat.tr(crate::gizmo::BOOLEAN_WARNING));
        }
        ui.painter().rect_filled(rect, 0., look::Look::of(ui).canvas);
        // A tool that is being dragged leaves them as they are until it lets go.
        let settled = self.notices.clearance(self.editor.revision, scene.current);
        if !tool && crate::clearance::update(scene, self.editor.revision, self.prepare.drag.is_some(), settled) {
            self.view = None;
        }
        if let Some(rs) = rs {
            let preview = self.prepare.window().and_then(|g| g.preview());
            let revision = if preview.is_some() { !self.editor.revision } else { self.editor.revision };
            let halves = preview.is_some();
            let only = only.filter(|_| !halves);
            let alone = self.prepare.window().is_some_and(|g| g.measures());
            let wanted = (revision, scene.current, only, alone);
            if self.view.as_ref().is_none_or(|v| (v.revision, v.plate, v.only, v.alone) != wanted) {
                self.view = Some(Arc::new(render::View::build_scene(
                    rs,
                    preview.unwrap_or(scene),
                    revision,
                    false,
                    self.prepare.brush.as_ref(),
                    render::PrepareView {
                        wireframe: self.prepare.wireframe,
                        axes: shown.axes,
                        focus,
                        only,
                        alone,
                        native: boolean || cutting,
                        halves,
                        preview_wireframe,
                    },
                )));
            }
            if let Some(view) = &self.view {
                let free =
                    !ears && self.tool.is_none() && self.prepare.window().is_none() && self.prepare.brush.is_none();
                let lines = match self.prepare.window().zip(only) {
                    Some((g, at)) if boolean => g.operand_boxes(scene, at),
                    _ if free => vec![(Vec3::ONE, selection_box(scene))],
                    _ => vec![],
                };
                let (section, faces, split) = match cut {
                    Some(c) => (c.section.or(section), c.faces, c.split),
                    None => (section, faces, [0.; 4]),
                };
                view.paint(
                    rs,
                    ui.painter(),
                    rect,
                    m,
                    render::Extra { section, shown, lines: &lines, faces: &faces, split },
                );
            }
        }
        self.prepare.menu.over = self.plate_icons(ui, r, m);
        let scene = &mut self.editor.scene;
        let project = |p| {
            let q = m.project_point3(p);
            rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
        };
        if self.prepare.collisions {
            let painter = ui.painter_at(rect);
            for edge in prepare::collision_edges(scene) {
                painter.line_segment(edge.map(project), Stroke::new(1.5, Color32::from_rgb(225, 89, 42)));
            }
        }
        if ears {
            self.ear_canvas(ui, r, m);
            return;
        }
        if self.prepare.window().is_some() {
            self.gizmo_canvas(ui, r, m);
            return;
        }
        if self.prepare.brush.is_some() {
            return;
        }
        if self.prepare.labels {
            for o in &scene.model.objects {
                let center = Vec3::from_array(o.bounding_box_exact().center().map(|x| x as f32));
                let pos = project(center);
                let painter = ui.painter_at(rect);
                let galley = painter.layout_no_wrap(o.name.clone(), FontId::proportional(14.), Color32::WHITE);
                let label = Rect::from_center_size(pos, galley.size());
                painter.rect_filled(label.expand(4.), 3., Color32::from_black_alpha(196));
                painter.galley(label.min, galley, Color32::WHITE);
            }
        }
        if let Some(start) = self.prepare.start {
            if let Some(pos) = r.interact_pointer_pos() {
                let bounds = Rect::from_two_pos(start, pos).intersect(rect);
                ui.painter().rect_stroke(
                    bounds,
                    0.,
                    Stroke::new(1.5, Color32::from_rgb(0, 150, 136)),
                    StrokeKind::Inside,
                );
                if r.drag_stopped() {
                    let a = (bounds.min - rect.center()) / rect.size() * 2.;
                    let b = (bounds.max - rect.center()) / rect.size() * 2.;
                    prepare::select_rect(scene, m, V2::new(a.x, -b.y), V2::new(b.x, -a.y));
                    self.view = None;
                }
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.prepare.start = None;
            }
        }
        self.tool_canvas(ui, rect, m);
        self.tool_window(ui.ctx(), rect);
    }
}

/// `Selection::render_bounding_box`: the corners of the box around the selection.
fn selection_box(scene: &scene::Scene) -> Vec<[Vec3; 2]> {
    let Some(around) = scene.frame(manipulation::Space::World) else { return vec![] };
    let [low, high] = [around.center - around.half, around.center + around.half].map(|p| p.as_vec3());
    let mut lines = box_corners(low, high);
    // Parts that may float have an arrow below each corner.
    if !scene.selected.iter().all(|&i| scene.model.objects[i].auto_drop) {
        for (x, y) in [(low.x, low.y), (high.x, low.y), (high.x, high.y), (low.x, high.y)] {
            let tip = Vec3::new(x, y, low.z - 1.);
            let inward = |v: f32, low: f32| if v == low { 2. } else { -2. };
            let ends =
                [Vec3::new(0., 0., -5.), Vec3::new(inward(x, low.x), 0., -2.), Vec3::new(0., inward(y, low.y), -2.)];
            lines.extend(ends.map(|end| [tip, tip + end]));
        }
    }
    lines
}

pub(super) fn box_corners(low: Vec3, high: Vec3) -> Vec<[Vec3; 2]> {
    let mut lines = vec![];
    for corner in 0..8 {
        let upper = [corner & 1 != 0, corner & 2 != 0, corner & 4 != 0];
        let at = Vec3::from_array(std::array::from_fn(|k| if upper[k] { high[k] } else { low[k] }));
        for (k, up) in upper.into_iter().enumerate() {
            let step = 0.2 * (high[k] - low[k]) * if up { -1. } else { 1. };
            lines.push([at, at + Vec3::AXES[k] * step]);
        }
    }
    lines
}

/// The object under a point of the canvas, and where it is hit.
fn spot_at(scene: &scene::Scene, m: glam::Mat4, p: V2, focus: bool) -> Option<(usize, operations::Spot)> {
    let h = painting::hit(scene, m, p).filter(|h| !focus || render::focused_instance(scene, h.object, h.instance))?;
    let o = &scene.model.objects[h.object];
    let v = &o.volumes[h.volume];
    let t = o.instances[h.instance].transform.compose(v.transform);
    let [a, b, c] =
        v.mesh.indices()[h.facet].map(|i| glam::DVec3::from(t.transform_point(v.mesh.vertices()[i].map(f64::from))));
    let normal = (b - a).cross(c - a) * if operations::mirrored(t) { -1. } else { 1. };
    Some((h.object, operations::Spot { instance: h.instance, point: h.world.as_dvec3(), normal }))
}

impl App {
    /// `emboss_svg`: a drawing that was dropped goes on the object under the pointer, or on the bed.
    fn drop_drawing(&mut self, ui: &Ui, rect: Rect, m: glam::Mat4, focus: bool) {
        let Some((path, since)) = self.prepare.dropped.take() else { return };
        // The window learns where the pointer is just after the drop.
        let wait = std::time::Duration::from_millis(100);
        if since.elapsed() < wait {
            self.prepare.dropped = Some((path, since));
            return ui.ctx().request_repaint_after(wait);
        }
        let at = ui.input(|i| i.pointer.latest_pos()).filter(|at| rect.contains(*at)).unwrap_or(rect.center());
        let p = (at - rect.center()) / rect.size();
        let p = V2::new(2. * p.x, -2. * p.y);
        self.close_text();
        let spot = spot_at(&self.editor.scene, m, p, focus);
        let position = operations::emboss_position(&self.editor.scene, bed_at(m, p));
        let (object, spot) = (spot.map(|s| s.0), spot.map(|s| s.1));
        if let Err(e) = self.add_svg_at(path, object, orca_model::ModelVolumeType::ModelPart, spot, position) {
            self.connection_error(self.tr(&e));
        }
    }

    /// The right button selects what it is pressed on, like `GLCanvas3D::on_mouse`.
    fn pick_for_menu(&mut self, m: glam::Mat4, p: V2, focus: bool) -> crate::menus::Target {
        use crate::menus::Target;
        self.prepare.clicked = spot_at(&self.editor.scene, m, p, focus);
        let scene = &mut self.editor.scene;
        if let Some((object, _)) = self.prepare.clicked {
            if !scene.selected.contains(&object) {
                (scene.selected, scene.focus) = ([object].into(), None);
                self.view = None;
            }
            return Target::Objects;
        }
        match plate_at(scene, m, p) {
            Some(plate) => {
                scene.current = plate;
                if !scene.selected.is_empty() {
                    (scene.selected, scene.focus) = (Default::default(), None);
                    self.view = None;
                }
                Target::Plate(plate)
            }
            None => Target::Empty,
        }
    }
}
/// The point of the bed under one of the canvas.
fn bed_at(m: glam::Mat4, p: V2) -> Option<Vec3> {
    let inverse = m.inverse();
    // The far plane of the perspective view is at infinity.
    let [near, middle] = [0., 0.5].map(|z| inverse.project_point3(p.extend(z)));
    let t = near.z / (near.z - middle.z);
    (0.0..f32::INFINITY).contains(&t).then(|| near + (middle - near) * t)
}

fn plate_at(scene: &scene::Scene, m: glam::Mat4, p: V2) -> Option<usize> {
    let at = bed_at(m, p)?;
    scene.plates.plates.iter().position(|plate| {
        let b = plate.get_build_volume(false);
        (b.min[0]..=b.max[0]).contains(&f64::from(at.x)) && (b.min[1]..=b.max[1]).contains(&f64::from(at.y))
    })
}

#[test]
fn a_click_on_the_bed_finds_its_plate() {
    let mut scene = scene::Scene::default();
    scene.refresh_bed().unwrap();
    let second = scene.plates.create_plate(&mut scene.model, true).unwrap();
    let camera = camera::Camera::default();
    let m = camera.matrix(V2::new(800., 600.));
    let at = |x: f64, y: f64| {
        let q = m.project_point3(Vec3::new(x as f32, y as f32, 0.));
        plate_at(&scene, m, q.truncate())
    };
    for (i, plate) in scene.plates.plates.iter().enumerate() {
        let b = plate.get_build_volume(false);
        assert_eq!(at((b.min[0] + b.max[0]) / 2., (b.min[1] + b.max[1]) / 2.), Some(i), "{b:?}");
        assert_eq!(at(b.min[0] - 1., b.min[1] - 1.), None);
    }
    assert_eq!(second, 1);
}
