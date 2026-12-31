use super::*;
use crate::operations::Operation;

/// The choice of the panel that takes away the selected ears.
pub(super) const REMOVE_SELECTED: usize = usize::MAX;

pub(super) fn remove(o: &mut orca_model::ModelObject, selected: &mut Vec<usize>) {
    let mut at = 0;
    o.brim_points.retain(|_| {
        at += 1;
        !selected.contains(&(at - 1))
    });
    selected.clear();
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    point: usize,
    local: [f32; 3],
}

impl App {
    /// Delete takes away the selected ears, not the object.
    pub(super) fn delete_selected_ears(&mut self) -> bool {
        let Some((i, revision, Operation::Ears { selected, .. })) = &mut self.prepare.operation else { return false };
        if selected.is_empty() {
            return false;
        }
        let i = *i;
        let result = self.editor.edit(|s| {
            remove(&mut s.model.objects[i], selected);
            Ok::<_, String>(())
        });
        *revision = self.editor.revision;
        if let Err(e) = result {
            self.message = e;
        }
        true
    }
    pub(super) fn ear_canvas(&mut self, ui: &mut Ui, r: &Response, m: glam::Mat4) {
        let Some((index, revision, Operation::Ears { radius, xy, selected, .. })) = &mut self.prepare.operation else {
            return;
        };
        let i = *index;
        if self.editor.revision != *revision {
            return;
        }
        let s = &self.editor.scene;
        let o = &s.model.objects[i];
        let inst = o.instances[0].transform;
        let rect = r.rect;
        let project = |w: Vec3| {
            let p = m.project_point3(w);
            rect.center() + vec2(p.x, -p.y) * rect.size() * 0.5
        };
        let painter = ui.painter_at(rect);
        let drag = &mut self.prepare.ear_drag;
        let start = ui.input(|i| i.pointer.press_origin());
        let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
        let mut on_ear = false;
        for (j, ear) in o.brim_points.iter().enumerate() {
            let local = drag.filter(|d| d.point == j).map_or(ear.pos, |d| d.local);
            let world = Vec3::from(inst.transform_point_f32(local));
            let pos = project(world);
            if r.clicked() && r.interact_pointer_pos().is_some_and(|p| p.distance(pos) <= 9.) {
                let was = selected.contains(&j);
                if !shift && !alt {
                    selected.clear();
                } else {
                    selected.retain(|&s| s != j);
                }
                // Shift adds or takes out, Alt takes out.
                if !alt && !(shift && was) {
                    selected.push(j);
                }
                on_ear = true;
                ui.ctx().request_repaint();
            }
            let colour = if selected.contains(&j) { Color32::WHITE } else { Color32::YELLOW };
            let ring = (0..48)
                .map(|k| {
                    let a = k as f32 * std::f32::consts::TAU / 48.;
                    project(world + ear.head_front_radius * Vec3::new(a.cos(), a.sin(), 0.))
                })
                .collect();
            painter.add(Shape::closed_line(ring, Stroke::new(2., colour)));
            painter.circle_filled(pos, 5., colour);
            if r.drag_started_by(PointerButton::Primary) && start.is_some_and(|p| p.distance(pos) <= 9.) {
                *drag = Some(Drag { point: j, local });
            }
        }
        if on_ear {
            return;
        }
        // A click beside the ears drops the selection before it adds one.
        if r.clicked() && !selected.is_empty() {
            selected.clear();
            ui.ctx().request_repaint();
            return;
        }
        if let Some(pos) = r.interact_pointer_pos() {
            let p = (pos - rect.center()) / rect.size();
            if let Some(hit) =
                painting::hit(s, m, V2::new(2. * p.x, -2. * p.y)).filter(|h| h.object == i && h.instance == 0)
            {
                let [x, y, _] = inst.inverse().transform_point_f32(hit.world.into());
                if let Some(d) = drag {
                    d.local[0] = x;
                    d.local[1] = y;
                    ui.ctx().request_repaint();
                } else if r.clicked() {
                    *xy = [hit.world.x.into(), hit.world.y.into()];
                    let local = inst.inverse().transform_point([xy[0], xy[1], -0.0001]).map(|x| x as f32);
                    let ear = orca_model::BrimPoint { pos: local, head_front_radius: *radius };
                    if let Err(e) = self.editor.edit(|s| {
                        if orca_edit::add_brim_ear(&mut s.model.objects[i], ear) {
                            Ok(())
                        } else {
                            Err("Point already exists".into())
                        }
                    }) {
                        self.message = e;
                    }
                    *revision = self.editor.revision;
                    return;
                }
            }
        }
        if r.drag_stopped_by(PointerButton::Primary)
            && let Some(d) = drag.take()
            && d.local != o.brim_points[d.point].pos
        {
            if let Err(e) = self.editor.edit(|s| {
                s.model.objects[i].brim_points[d.point].pos = d.local;
                Ok(())
            }) {
                self.message = e;
            }
            *revision = self.editor.revision;
        }
    }
}

impl App {
    /// `GLGizmoBrimEars::on_render_input_window`. Says which of the choices of the tool was taken, and
    /// whether it is to close.
    pub(super) fn ears_panel(
        &mut self,
        ctx: &Context,
        anchor: Pos2,
        object: usize,
        [radius, angle, detection]: [&mut f32; 3],
        selected: usize,
    ) -> (Option<usize>, bool) {
        let mut choice = None;
        let mut done = false;
        let canvas = ctx.content_rect();
        crate::panel::show(ctx, "ears_panel", anchor, canvas, |ui| {
            let row = |ui: &mut Ui, name: String, value: &mut f32, range| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(130., 24.), Sense::hover());
                    let font = FontId::proportional(crate::panel::TEXT);
                    let ink = crate::look::Look::of(ui).text;
                    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, name, font, ink);
                    crate::panel::slider(ui, value, range, 1);
                });
            };
            row(ui, self.tr("Brim ear radius"), radius, 0.1..=100.);
            crate::panel::separator(ui);
            row(ui, self.tr("Max angle"), angle, 0.0..=180.);
            row(ui, self.tr("Detection radius"), detection, 0.0..=100.);
            crate::panel::separator(ui);
            let points = !self.editor.scene.model.objects[object].brim_points.is_empty();
            let name = |ui: &mut Ui, text: String| {
                ui.allocate_ui_with_layout(vec2(130., 24.), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_width(130.);
                    ui.label(text);
                });
            };
            ui.horizontal(|ui| {
                name(ui, self.tr("Create"));
                if ui.button(self.tr("Auto-generate")).clicked() {
                    choice = Some(1);
                }
            });
            ui.horizontal(|ui| {
                name(ui, self.tr("Remove"));
                if ui.add_enabled(selected > 0, Button::new(self.tr("Selected"))).clicked() {
                    choice = Some(REMOVE_SELECTED);
                }
                if ui.add_enabled(points, Button::new(self.tr("All"))).clicked() {
                    choice = Some(0);
                }
            });
            crate::panel::separator(ui);
            let width = ui.min_rect().width();
            let icon = self.icon("toolbar_tooltip");
            ui.horizontal(|ui| {
                crate::panel::help(ui, icon, &[]);
                done = crate::panel::right(ui, width, |ui| ui.button(self.tr("Done")).clicked());
            });
            self.brim_type_warning(ui, object);
        });
        (choice, done)
    }

    fn brim_type_warning(&mut self, ui: &mut Ui, object: usize) {
        let own = &self.editor.scene.model.objects[object].config;
        let now = own.get("brim_type").or_else(|| self.editor.scene.config.get("brim_type"));
        if now.and_then(|v| v.serialize().ok()).as_deref() == Some("painted") {
            return;
        }
        crate::panel::separator(ui);
        ui.set_max_width(ui.min_rect().width());
        let warning = self.tr("Warning: The brim type is not set to \"painted\", the brim ears will not take effect!");
        let colour = ui.visuals().warn_fg_color;
        ui.add(Label::new(RichText::new(warning).color(colour)).wrap());
        let link = self.tr("Set the brim type of this object to \"painted\"");
        let link = RichText::new(link).color(crate::look::TEAL).underline();
        if ui.add(Label::new(link).sense(Sense::click()).wrap()).clicked() {
            let result = self.editor.edit(|s| {
                let value = orca_config::Value::Enum(orca_config::enums::BrimType::Painted as i32);
                s.model.objects[object].config.insert("brim_type", value);
                Ok::<_, String>(())
            });
            if let Err(e) = result {
                self.message = e;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_one_ear_in_one_edit() -> Result<(), String> {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path());
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        app.editor.scene.selected = [0].into();
        let o = &mut app.editor.scene.model.objects[0];
        let center = Vec3::from(o.bounding_box_exact().center().map(|x| x as f32));
        let pos = o.instances[0].transform.inverse().transform_point_f32([center.x, center.y, 0.]);
        o.brim_points.push(orca_model::BrimPoint { pos, head_front_radius: 2. });
        app.begin_operation("gizmo_brim_ears");
        app.camera.view("view_top");
        app.camera.target = center;
        app.camera.zoom = 10.;
        let ctx = Context::default();
        let frame = |app: &mut App, events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 500.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let (_, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                        let m = app.camera.matrix(V2::new(r.rect.width(), r.rect.height()));
                        app.ear_canvas(ui, &r, m);
                    });
                },
            );
        };
        let p = pos2(250., 250.);
        let end = p + vec2(40., -20.);
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![]);
        frame(&mut app, vec![Event::PointerMoved(p)]);
        frame(&mut app, vec![press(p, true)]);
        frame(&mut app, vec![Event::PointerMoved(p + vec2(18., 0.))]);
        frame(&mut app, vec![Event::PointerMoved(end)]);
        frame(&mut app, vec![press(end, false)]);
        let after = app.editor.scene.model.objects[0].brim_points[0].pos;
        assert!((after[0] - pos[0] - 4.).abs() < 0.001 && (after[1] - pos[1] - 2.).abs() < 0.001, "{pos:?} {after:?}");
        assert_eq!(after[2], pos[2]);
        app.editor.command("undo")?;
        assert_eq!(app.editor.scene.model.objects[0].brim_points[0].pos, pos);
        Ok(())
    }

    #[test]
    fn selected_ears_are_removed() {
        let mut app = App::new(tempfile::tempdir().unwrap().path());
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        let o = &mut app.editor.scene.model.objects[0];
        for x in 0..3 {
            o.brim_points.push(orca_model::BrimPoint { pos: [x as f32, 0., 0.], head_front_radius: 1. });
        }
        let mut selected = vec![0, 2];
        remove(o, &mut selected);
        assert_eq!(o.brim_points.len(), 1);
        assert_eq!(o.brim_points[0].pos[0], 1.);
        assert!(selected.is_empty());
    }
}
