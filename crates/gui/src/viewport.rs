//! Prepare camera, selection, overlays and gizmo interaction.
use super::*;
impl App {
    pub(super) fn canvas(&mut self, ui: &mut Ui, rs: Option<&RenderState>) {
        if self.prepare.panels.assembly {
            self.assembly(ui, rs);
            return;
        }
        let bar = self.prepare.brush.is_some();
        if bar {
            self.brush_bar(ui);
        }
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.scene_canvas(ui, rs, rect, &r);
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
        if self.prepare.brush.is_none() && self.prepare.window().is_none_or(|g| g.id != "gizmo_cut") {
            r.context_menu(|ui| {
                ui.menu_button(self.tr("View"), |ui| {
                    for (id, label, chord) in shortcuts().filter(|(id, _, _)| id.starts_with("view_")) {
                        if ui.add(Button::new(self.cat.tr(label)).shortcut_text(chord)).clicked() {
                            self.action(id, ui.ctx());
                            ui.close();
                        }
                    }
                });
                let mut perspective = self.camera.perspective;
                if ui.checkbox(&mut perspective, self.cat.tr("Perspective")).changed() {
                    self.camera.set_type(perspective, &mut self.desktop);
                }
                let mut zoom = self.desktop.flag("zoom_to_mouse");
                if ui.checkbox(&mut zoom, self.cat.tr("Zoom to mouse position")).changed() {
                    self.desktop.config.settings["app"]["zoom_to_mouse"] = zoom.into();
                    self.desktop.dirty = true;
                }
                let mut labels = self.prepare.labels;
                if ui.checkbox(&mut labels, self.cat.tr("Show Labels")).changed() {
                    self.action("show_labels", ui.ctx());
                }
                if ui.checkbox(&mut self.prepare.wireframe, self.cat.tr("Show wireframe")).changed() {
                    self.view = None;
                }
                if ui.button(self.cat.tr("Plate Settings")).clicked() {
                    self.prepare.panels.request = Some(self.editor.scene.current);
                    ui.close();
                }
            });
        }
        let focus = self.desktop.flag("focus_mode");
        let scene = &mut self.editor.scene;
        let [w, h, _] = scene.plates.size;
        let size = V2::new(rect.width(), rect.height());
        let span = Vec3::new(w as f32, h as f32, 0.);
        let fit = self.camera.fit_box(size, span, camera::BED_FIT_MARGIN);
        let cam = &mut self.camera;
        if self.fit || r.double_clicked() {
            cam.target = Vec3::from_array(scene.center().map(|x| x as f32));
            cam.zoom = fit;
            self.fit = false;
        } else if let Some(previous) = self.previous_size
            && previous != size
        {
            // Preserve the user's zoom relative to the available canvas when
            // translated labels wrap or the sidebar is resized.
            cam.zoom *= fit / cam.fit_box(previous, span, camera::BED_FIT_MARGIN);
        }
        self.previous_size = Some(size);
        let ears = matches!(self.prepare.operation, Some((_, _, operations::Operation::Ears { .. })));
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
            && g.plane_input(scene, cam.matrix(size), r)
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
        let cam = &mut self.camera;
        if !plane
            && !held
            && self.prepare.start.is_none()
            && (r.dragged_by(PointerButton::Middle) || self.prepare.brush.is_none() && !ears && r.dragged())
        {
            cam.drag(r, &mut self.desktop);
        }
        cam.scroll(ui, r, 0.2 * fit, &self.desktop);
        let m = cam.matrix(V2::new(rect.width(), rect.height()));
        let ghost =
            !ears && self.prepare.brush.is_none() && self.prepare.window().is_none() && self.imex_picker(ui, r, m);
        let quiet = !ears && self.prepare.brush.is_none() && self.prepare.window().is_none();
        let ghost = ghost || quiet && self.prepare.menu.over;
        let scene = &mut self.editor.scene;
        if let Some(brush) = &mut self.prepare.brush {
            if !r.dragged() || r.drag_started() {
                brush.previous = None;
            }
            if (r.clicked()
                || r.secondary_clicked()
                || r.dragged_by(PointerButton::Primary)
                || r.dragged_by(PointerButton::Secondary))
                && let Some(pos) = r.interact_pointer_pos()
            {
                let p = (pos - rect.center()) / rect.size();
                if let Some(hit) = painting::section_hit(scene, m, V2::new(2. * p.x, -2. * p.y), brush.section)
                    && scene.selected.contains(&hit.object)
                {
                    let erase = ui.input(|i| i.modifiers.shift);
                    let secondary = r.secondary_clicked() || r.dragged_by(PointerButton::Secondary);
                    if let Err(e) = self.editor.stroke(r.dragged(), |s| brush.apply(s, hit, erase, secondary)) {
                        self.message = e;
                        brush.previous = None;
                    } else {
                        brush.previous = r.dragged().then_some(hit);
                    }
                } else {
                    brush.previous = None;
                }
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
            self.view = None;
        }
        let tool = self.editor.dragging();
        let section = self.prepare.brush.as_ref().and_then(|b| b.section).or_else(|| self.view_section());
        let shown = self.shown_parts();
        let scene = &mut self.editor.scene;
        ui.painter().rect_filled(rect, 0., look::Look::of(ui).canvas);
        // A tool that is being dragged leaves them as they are until it lets go.
        let settled = self.notices.clearance(self.editor.revision, scene.current);
        if !tool && crate::clearance::update(scene, self.editor.revision, self.prepare.drag.is_some(), settled) {
            self.view = None;
        }
        if let Some(rs) = rs {
            let preview = self.prepare.window().and_then(|g| g.preview());
            let revision = if preview.is_some() { !self.editor.revision } else { self.editor.revision };
            if self.view.as_ref().is_none_or(|v| v.revision != revision || v.plate != scene.current) {
                self.view = Some(Arc::new(render::View::build_scene(
                    rs,
                    preview.unwrap_or(scene),
                    revision,
                    false,
                    self.prepare.brush.as_ref(),
                    render::PrepareView { wireframe: self.prepare.wireframe, axes: shown.axes, focus },
                )));
            }
            if let Some(view) = &self.view {
                view.paint(rs, ui.painter(), rect, m, section, shown);
            }
        }
        self.prepare.menu.over = false;
        if quiet {
            self.prepare.menu.over = self.plate_icons(ui, r, m);
        }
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
        if let Some(around) = scene.frame(manipulation::Space::World) {
            // `Selection::render_bounding_box`: the corners of the box around the selection.
            let [low, high] = [around.center - around.half, around.center + around.half].map(|p| p.as_vec3());
            let painter = ui.painter_at(rect);
            for corner in 0..8 {
                let upper = [corner & 1 != 0, corner & 2 != 0, corner & 4 != 0];
                let at = Vec3::from_array(std::array::from_fn(|k| if upper[k] { high[k] } else { low[k] }));
                for (k, up) in upper.into_iter().enumerate() {
                    let step = 0.2 * (high[k] - low[k]) * if up { -1. } else { 1. };
                    let line = [at, at + Vec3::AXES[k] * step].map(project);
                    painter.line_segment(line, Stroke::new(1., Color32::WHITE));
                }
            }
            // Parts that may float have an arrow below each corner.
            if !scene.selected.iter().all(|&i| scene.model.objects[i].auto_drop) {
                for (x, y) in [(low.x, low.y), (high.x, low.y), (high.x, high.y), (low.x, high.y)] {
                    let tip = Vec3::new(x, y, low.z - 1.);
                    let inward = |v: f32, low: f32| if v == low { 2. } else { -2. };
                    let ends = [
                        Vec3::new(0., 0., -5.),
                        Vec3::new(inward(x, low.x), 0., -2.),
                        Vec3::new(0., inward(y, low.y), -2.),
                    ];
                    for end in ends {
                        painter.line_segment([tip, tip + end].map(project), Stroke::new(1., Color32::WHITE));
                    }
                }
            }
        }
        self.tool_canvas(ui, rect, m);
        self.tool_window(ui.ctx(), rect);
    }
}

/// The plate under a point of the canvas.
fn plate_at(scene: &scene::Scene, m: glam::Mat4, p: V2) -> Option<usize> {
    let inverse = m.inverse();
    // The far plane of the perspective view is at infinity.
    let [near, middle] = [0., 0.5].map(|z| inverse.project_point3(p.extend(z)));
    let t = near.z / (near.z - middle.z);
    if !(0.0..f32::INFINITY).contains(&t) {
        return None;
    }
    let at = near + (middle - near) * t;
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
