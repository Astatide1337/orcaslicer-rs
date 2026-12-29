//! Prepare camera, selection, overlays and gizmo interaction.
use super::*;
impl App {
    pub(super) fn canvas(&mut self, ui: &mut Ui, rs: Option<&RenderState>) {
        if self.prepare.panels.assembly {
            self.assembly(ui, rs);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (id, name, icon) in [
                ("import_model", "Add", "open"),
                ("add_plate", "Add plate", "add_plate"),
                ("orient", "Auto orientation", "orient"),
                ("arrange", "Arrange", "arrange"),
                ("gizmo_move", "Move", "move"),
                ("gizmo_rotate", "Rotate", "rotate"),
                ("gizmo_scale", "Scale", "scale"),
            ] {
                let image = self.icon(&format!("toolbar_{icon}{}", if self.dark { "_dark" } else { "" }));
                if ui
                    .add_enabled(
                        self.enabled(id),
                        Button::opt_image_and_text(image, Some(self.tr(name).into())).min_size(vec2(0., 32.)),
                    )
                    .clicked()
                {
                    self.action(id, ui.ctx());
                }
            }
            self.placement_controls(ui);
        });
        self.brush_bar(ui);
        if self.prepare.measure.is_some()
            && (ui.input(|i| i.key_pressed(Key::Escape)) || ui.button(self.tr("Done")).clicked())
        {
            self.prepare.measure = None;
        }
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if r.clicked() || r.drag_started() {
            self.prepare.object_focus = false;
        }
        if rect.width() < 1. || rect.height() < 1. {
            return;
        }
        if self.prepare.brush.is_none() {
            r.context_menu(|ui| {
                ui.menu_button(self.cat.tr("View"), |ui| {
                    for (id, label, chord) in shortcuts().filter(|(id, _, _)| id.starts_with("view_")) {
                        if ui.add(Button::new(self.cat.tr(label)).shortcut_text(chord)).clicked() {
                            self.action(id, ui.ctx());
                            ui.close();
                        }
                    }
                });
                if ui.checkbox(&mut self.camera.perspective, self.cat.tr("Perspective")).changed() {
                    self.desktop.config.settings["app"]["use_perspective_camera"] = self.camera.perspective.into();
                    self.desktop.dirty = true;
                }
                ui.checkbox(&mut self.prepare.zoom_to_mouse, self.cat.tr("Zoom to mouse position"));
                ui.checkbox(&mut self.prepare.labels, self.cat.tr("Show labels"));
                if ui.checkbox(&mut self.prepare.wireframe, self.cat.tr("Show wireframe")).changed() {
                    self.view = None;
                }
                if ui.button(self.cat.tr("Plate Settings")).clicked() {
                    self.prepare.panels.request = Some(self.editor.scene.current);
                    ui.close();
                }
            });
        }
        let scene = &mut self.editor.scene;
        let [w, h, _] = scene.plates.size;
        let size = V2::new(rect.width(), rect.height());
        let span = Vec3::new(w as f32, h as f32, 0.);
        let fit = self.camera.fit_box(size, span, 1.25);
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
            cam.zoom *= fit / cam.fit_box(previous, span, 1.25);
        }
        self.previous_size = Some(size);
        let d = r.drag_delta();
        if self.prepare.brush.is_none() && r.drag_started_by(PointerButton::Primary) && ui.input(|i| i.modifiers.shift)
        {
            self.prepare.start = ui.input(|i| i.pointer.press_origin());
        }
        let action = if r.dragged_by(PointerButton::Primary) {
            self.desktop.number("left_mouse_drag_action", 2)
        } else if r.dragged_by(PointerButton::Middle) {
            self.desktop.number("middle_mouse_drag_action", 1)
        } else {
            self.desktop.number("right_mouse_drag_action", 1)
        };
        if r.dragged()
            && self.prepare.start.is_none()
            && (self.prepare.brush.is_none() || r.dragged_by(PointerButton::Middle))
        {
            if action == 2 {
                let speed = self.desktop.text("camera_orbit_mult").parse::<f32>().unwrap_or(1.) * 0.5;
                cam.yaw += d.x * speed;
                cam.zenith += d.y * speed;
                if !self.desktop.flag("use_free_camera") {
                    cam.zenith = cam.zenith.clamp(0., 180.);
                }
            } else if action == 1 {
                cam.pan(d.x, d.y);
            }
        }
        if r.hovered() {
            let offset = if self.prepare.zoom_to_mouse {
                r.hover_pos().unwrap_or(rect.center()) - rect.center()
            } else {
                Vec2::ZERO
            };
            cam.wheel_at(
                ui.input(|i| i.raw_scroll_delta.y) as f64
                    / if self.desktop.flag("reverse_mouse_wheel_zoom") { -40. } else { 40. },
                0.2 * fit,
                V2::new(offset.x, offset.y),
            );
        }
        let m = cam.matrix(V2::new(rect.width(), rect.height()));
        if let Some(brush) = &self.prepare.brush {
            if (r.clicked()
                || r.secondary_clicked()
                || r.dragged_by(PointerButton::Primary)
                || r.dragged_by(PointerButton::Secondary))
                && let Some(pos) = r.interact_pointer_pos()
            {
                let p = (pos - rect.center()) / rect.size();
                if let Some(hit) = painting::hit(scene, m, V2::new(2. * p.x, -2. * p.y))
                    && scene.selected.contains(&hit.object)
                {
                    let erase = ui.input(|i| i.modifiers.shift);
                    let secondary = r.secondary_clicked() || r.dragged_by(PointerButton::Secondary);
                    if let Err(e) = self.editor.stroke(r.dragged(), |s| brush.apply(s, hit, erase, secondary)) {
                        self.message = e;
                    }
                }
            }
        } else if let Some(points) = self.prepare.measure.as_mut() {
            if r.clicked()
                && let Some(pos) = r.interact_pointer_pos()
            {
                let p = (pos - rect.center()) / rect.size();
                if let Some(hit) = painting::hit(scene, m, V2::new(2. * p.x, -2. * p.y)) {
                    if points.len() == 2 {
                        points.clear();
                    }
                    points.push(hit.world);
                }
            }
        } else if r.clicked()
            && let Some(pos) = r.interact_pointer_pos()
        {
            let p = (pos - rect.center()) / rect.size();
            if !ui.input(|i| i.modifiers.command) {
                scene.focus = None;
                scene.selected.clear();
            }
            if let Some(hit) = painting::hit(scene, m, V2::new(2. * p.x, -2. * p.y)) {
                let i = hit.object;
                let o = &scene.model.objects[i];
                scene.focus = (o.instances.len() > 1).then_some(o.instances[hit.instance].id);
                if !scene.selected.insert(i) {
                    scene.selected.remove(&i);
                }
            }
            self.view = None;
        }
        let scene = &mut self.editor.scene;
        ui.painter().rect_filled(
            rect,
            0.,
            if self.dark { Color32::from_gray(55) } else { Color32::from_rgb(230, 234, 236) },
        );
        if let Some(rs) = rs {
            if self.view.as_ref().is_none_or(|v| v.revision != self.editor.revision) {
                self.view = Some(Arc::new(render::View::build(
                    rs,
                    scene,
                    self.editor.revision,
                    false,
                    self.prepare.wireframe,
                    self.prepare.brush.as_ref(),
                )));
            }
            if let Some(view) = &self.view {
                view.paint(rs, ui.painter(), rect, m);
            }
        }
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
        if let Some(points) = &self.prepare.measure {
            let painter = ui.painter_at(rect);
            for p in points {
                painter.circle_filled(project(*p), 4., Color32::RED);
            }
            if let [a, b] = points[..] {
                painter.line_segment([project(a), project(b)], Stroke::new(2., Color32::RED));
                painter.text(
                    project(a.midpoint(b)),
                    Align2::CENTER_BOTTOM,
                    format!("{:.3} mm", a.distance(b)),
                    FontId::proportional(16.),
                    Color32::RED,
                );
            }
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
        if let Some(&i) = scene.selected.first() {
            let bounds = scene.model.objects[i].bounding_box_exact();
            let center = Vec3::from_array(bounds.center().map(|x| x as f32));
            let start = project(center);
            let mut edit = None;
            for (axis, color) in [Color32::RED, Color32::from_rgb(29, 165, 65), Color32::BLUE].into_iter().enumerate() {
                let direction = project(center + Vec3::AXES[axis]) - start;
                if direction.length() < 0.05 {
                    continue;
                }
                let unit = direction.normalized();
                let end =
                    project(center + Vec3::AXES[axis] * (bounds.size()[axis] as f32 * 0.5 + 20. / cam.zoom as f32));
                let handle =
                    ui.interact(Rect::from_center_size(end, Vec2::splat(20.)), Id::new(("axis", axis)), Sense::drag());
                let painter = ui.painter_at(rect);
                painter.line_segment([start, end], Stroke::new(2., color));
                match self.tool {
                    Tool::Move => painter.arrow(end - unit * 18., unit * 18., Stroke::new(3., color)),
                    Tool::Rotate => {
                        painter.circle_stroke(end, 7., Stroke::new(3., color));
                    }
                    Tool::Scale => {
                        painter.rect_filled(Rect::from_center_size(end, Vec2::splat(13.)), 1., color);
                    }
                }
                if handle.dragged() {
                    let scale = if self.tool == Tool::Move { direction.length() } else { 1. };
                    edit = Some((axis, (handle.drag_delta().dot(unit) / scale) as f64));
                }
            }
            if let Some((axis, delta)) = edit
                && let Err(e) = self.editor.transform(self.tool, axis, delta, true)
            {
                self.message = e;
            }
        }
    }
}
