//! GLGizmoBrimEars.cpp
use super::*;
use crate::operations::Operation;
use crate::panel::im::{self, Im};
use crate::render::Corner;
use orca_geometry::{ExPolygon, Transformation};
use orca_model::{BrimPoint, ModelObject, ModelVolumeType};

/// `BRIM_EAR_RADIUS_MIN` and `BRIM_EAR_RADIUS_MAX`
const RADIUS: std::ops::RangeInclusive<f32> = 0.1..=100.;

/// The settings of the panel, and the ears that are selected.
#[derive(Clone)]
pub(super) struct Tool {
    pub radius: f32,
    pub detection: f32,
    pub angle: f32,
    pub selected: Vec<usize>,
}

/// What the first layer was made of.
type Source = (Transformation, Vec<(usize, Transformation, ModelVolumeType)>);
struct Layer {
    source: Source,
    outline: Vec<ExPolygon>,
    limit: f32,
}

#[derive(Default)]
pub(super) struct Ears {
    /// The ear that is moved, and where it is now.
    drag: Option<(usize, [f32; 3])>,
    /// The ear under the pointer, and the point of the object there.
    over: Option<usize>,
    hover: Option<Vec3>,
    /// Where a selection rectangle began, and whether it selects.
    frame: Option<(Pos2, bool)>,
    /// An ear was placed and the button is still down.
    placed: bool,
    /// The right button took an ear away, so it opens no menu.
    pub removed: bool,
    /// The radius of the selected ears is changing, which is one step of undo.
    turning: bool,
    layer: Option<Layer>,
    loose: Option<(Vec<BrimPoint>, Vec<bool>)>,
}
impl Ears {
    /// The pointer moves an ear or a rectangle, and not the camera.
    pub fn busy(&self) -> bool {
        self.drag.is_some() || self.frame.is_some() || self.placed
    }
    /// Follows the first layer of the object and the ears that stand free of it.
    fn follow(&mut self, o: &ModelObject) {
        let source = (
            o.instances[0].transform,
            o.volumes.iter().map(|v| (Arc::as_ptr(&v.mesh) as usize, v.transform, v.kind)).collect(),
        );
        if self.layer.as_ref().is_none_or(|l| l.source != source) {
            let outline = orca_edit::first_layer(o, 0, |_, _| true).unwrap_or_default();
            let limit = orca_edit::ear_detection_limit(&outline) as f32;
            self.layer = Some(Layer { source, outline, limit });
            self.loose = None;
        }
        let mut ears = o.brim_points.clone();
        if let Some((j, local)) = self.drag
            && let Some(ear) = ears.get_mut(j)
        {
            ear.pos = local;
        }
        if self.loose.as_ref().is_none_or(|(of, _)| *of != ears) {
            let outline = self.layer.as_ref().map_or(&[][..], |l| &l.outline);
            let loose = orca_edit::loose_brim_ears(&ears, o.instances[0].transform, outline);
            self.loose = Some((ears, loose));
        }
    }
}

pub(super) fn remove(o: &mut ModelObject, selected: &mut Vec<usize>) {
    let mut at = 0;
    o.brim_points.retain(|_| {
        at += 1;
        !selected.contains(&(at - 1))
    });
    selected.clear();
}

/// The ear under a point of the canvas, unless something is in front of it.
fn pick(ears: &[BrimPoint], instance: Transformation, m: glam::Mat4, p: V2, front: f32) -> Option<usize> {
    let back = m.inverse();
    let [near, far] = [0., 1.].map(|z| back.project_point3(p.extend(z)));
    let mut found = (front, None);
    for (j, ear) in ears.iter().enumerate() {
        let foot = Vec3::from(ear.transform(instance));
        let top = foot.z + if near.z > far.z { 0.2 } else { 0. };
        let at = near + (far - near) * ((top - near.z) / (far.z - near.z));
        let depth = m.project_point3(at).z;
        if at.truncate().distance(foot.truncate()) <= ear.head_front_radius && depth < found.0 {
            found = (depth, Some(j));
        }
    }
    found.1
}

impl App {
    fn ear_tool(&mut self) -> Option<(usize, &mut u64, &mut Tool)> {
        match &mut self.prepare.operation {
            Some((i, revision, Operation::Ears(tool))) => Some((*i, revision, tool)),
            _ => None,
        }
    }
    /// One step of undo for the ears of the object, which leaves the tool open.
    fn edit_ears(&mut self, f: impl FnOnce(&mut ModelObject, &mut Vec<usize>) -> Result<(), String>) {
        self.prepare.ears.turning = false;
        let Some((i, _, tool)) = self.ear_tool() else { return };
        let mut selected = std::mem::take(&mut tool.selected);
        if let Err(e) = self.editor.edit(|s| f(&mut s.model.objects[i], &mut selected)) {
            self.message = e;
        }
        let now = self.editor.revision;
        if let Some((_, revision, tool)) = self.ear_tool() {
            tool.selected = selected;
            *revision = now;
        }
    }
    /// Delete takes away the selected ears, not the object.
    pub(super) fn delete_selected_ears(&mut self) -> bool {
        if self.ear_tool().is_none_or(|(_, _, t)| t.selected.is_empty()) {
            return false;
        }
        self.edit_ears(|o, selected| {
            remove(o, selected);
            Ok(())
        });
        true
    }
    pub(super) fn select_all_ears(&mut self) -> bool {
        self.prepare.ears.turning = false;
        let Some((i, ..)) = self.ear_tool() else { return false };
        let ears = &self.editor.scene.model.objects[i].brim_points;
        let (count, first) = (ears.len(), ears.first().map(|e| e.head_front_radius));
        if let (Some((_, _, tool)), Some(radius)) = (self.ear_tool(), first) {
            tool.selected = (0..count).collect();
            tool.radius = radius;
        }
        true
    }
    /// `GLGizmoBrimEars::update_cache_radius`: the selected ears take the radius.
    fn set_ear_radius(&mut self, radius: f32) {
        let Some((i, _, tool)) = self.ear_tool() else { return };
        tool.radius = radius;
        let selected = tool.selected.clone();
        if selected.is_empty() {
            return;
        }
        let apply = |s: &mut scene::Scene| {
            for (j, ear) in s.model.objects[i].brim_points.iter_mut().enumerate() {
                if selected.contains(&j) {
                    ear.head_front_radius = radius;
                }
            }
        };
        if self.prepare.ears.turning {
            self.editor.amend(apply);
            let now = self.editor.revision;
            if let Some((_, revision, _)) = self.ear_tool() {
                *revision = now;
            }
        } else {
            self.edit_ears(|o, _| {
                for &j in &selected {
                    o.brim_points[j].head_front_radius = radius;
                }
                Ok(())
            });
            self.prepare.ears.turning = true;
        }
    }
    pub(super) fn ear_wheel(&mut self, ui: &Ui) {
        let turn = ui.input(|i| i.raw_scroll_delta.y);
        if turn != 0.
            && let Some((_, _, tool)) = self.ear_tool()
        {
            let radius = (tool.radius + 0.1_f32.copysign(turn)).clamp(*RADIUS.start(), *RADIUS.end());
            self.set_ear_radius(radius);
            ui.ctx().request_repaint();
        }
    }
    /// `GLGizmoBrimEars::render_points`
    pub(super) fn ear_faces(&mut self, m: glam::Mat4) -> Vec<Corner> {
        let Some((i, _, tool)) = self.ear_tool() else { return vec![] };
        let (radius, selected) = (tool.radius, tool.selected.clone());
        let Some(o) = self.editor.scene.model.objects.get(i) else { return vec![] };
        let state = &mut self.prepare.ears;
        state.follow(o);
        let Some((ears, loose)) = &state.loose else { return vec![] };
        let place = o.instances[0].transform;
        let mut faces = vec![];
        for (j, ear) in ears.iter().enumerate() {
            let colour = if state.over == Some(j) {
                [0., 1., 1., 1.]
            } else if selected.contains(&j) {
                [0., 0.5, 0.5, 1.]
            } else if loose[j] {
                [1., 0.3, 0.3, 0.5]
            } else {
                [0.7, 0.7, 0.7, 1.]
            };
            faces.extend(render::disc(m, ear.transform(place).into(), ear.head_front_radius, colour));
        }
        if let Some(at) = state.hover {
            faces.extend(render::disc(m, at, radius, [0.7, 0.7, 0.7, 0.5]));
        }
        faces
    }

    /// `GLGizmoBrimEars::gizmo_event`
    pub(super) fn ear_canvas(&mut self, ui: &mut Ui, r: &Response, m: glam::Mat4) {
        let current = self.editor.revision;
        let Some((i, revision, tool)) = self.ear_tool() else { return };
        if current != *revision {
            return;
        }
        let (radius, mut selected) = (tool.radius, tool.selected.clone());
        let mut state = std::mem::take(&mut self.prepare.ears);
        let rect = r.rect;
        let flat = |pos: Pos2| {
            let p = (pos - rect.center()) / rect.size();
            V2::new(2. * p.x, -2. * p.y)
        };
        let (primary, secondary, down, modifiers) = ui
            .input(|i| (i.pointer.primary_pressed(), i.pointer.secondary_pressed(), i.pointer.any_down(), i.modifiers));
        let scene = &self.editor.scene;
        let o = &scene.model.objects[i];
        let place = o.instances[0].transform;
        let local = |world: Vec3| place.inverse().transform_point_f32(world.into());
        let pos = ui.input(|i| i.pointer.latest_pos()).filter(|_| r.contains_pointer() || state.busy());
        let moved = primary || secondary || ui.input(|i| i.pointer.delta() != Vec2::ZERO);
        let hit = pos.filter(|_| moved).and_then(|pos| painting::hit(scene, m, flat(pos)));
        let on = hit.filter(|h| h.object == i && h.instance == 0).map(|h| h.world);
        let before = (state.over, state.hover);
        if pos.is_none() {
            (state.over, state.hover) = (None, None);
        } else if let Some(pos) = pos.filter(|_| moved && (!down || primary || secondary)) {
            let front = hit.map_or(1., |h| m.project_point3(h.world).z);
            state.over = pick(&o.brim_points, place, m, flat(pos), front);
            state.hover = on;
        }
        // What is to be done to the ears once nothing of them is borrowed any more.
        enum Act {
            Add(BrimPoint),
            Move(usize, [f32; 3]),
            Remove(usize),
        }
        let mut act = None;
        let mut take = None;
        let on_canvas = r.contains_pointer();
        if (primary || secondary) && on_canvas {
            state.turning = false;
        }
        if secondary && on_canvas {
            state.removed = state.over.is_some() && !modifiers.command;
            if state.removed {
                act = state.over.map(Act::Remove);
            }
        } else if primary && on_canvas {
            match state.over {
                Some(j) if modifiers.shift || modifiers.alt || modifiers.command => {
                    if selected.contains(&j) {
                        selected.retain(|&s| s != j);
                    } else if !modifiers.alt {
                        selected.push(j);
                        take = Some(j);
                    }
                }
                Some(j) => {
                    selected = vec![j];
                    take = Some(j);
                    state.drag = Some((j, o.brim_points[j].pos));
                }
                None if modifiers.shift || modifiers.alt => {
                    state.frame = pos.map(|pos| (pos, modifiers.shift));
                }
                None if modifiers.command => {}
                None if !selected.is_empty() => selected.clear(),
                None => {
                    if let Some(world) = on {
                        // An ear lies on the plate, below the point that was clicked.
                        let foot = [world.x.into(), world.y.into(), -0.0001];
                        let pos = place.inverse().transform_point(foot).map(|x| x as f32);
                        act = Some(Act::Add(BrimPoint { pos, head_front_radius: radius }));
                        state.placed = true;
                    }
                }
            }
        } else if down {
            if let (Some((_, to)), Some(world)) = (&mut state.drag, on) {
                let [x, y, _] = local(world);
                (to[0], to[1]) = (x, y);
            }
        } else {
            state.placed = false;
            if let Some((j, to)) = state.drag.take()
                && o.brim_points.get(j).is_some_and(|ear| ear.pos != to)
            {
                act = Some(Act::Move(j, to));
            }
            if let (Some((from, adds)), Some(to)) = (state.frame.take(), pos) {
                let area = Rect::from_two_pos(from, to);
                for (j, ear) in o.brim_points.iter().enumerate() {
                    let foot = Vec3::from(ear.transform(place));
                    let at = m.project_point3(foot);
                    if !area.contains(rect.center() + vec2(at.x, -at.y) * rect.size() * 0.5) {
                        continue;
                    }
                    // `MeshRaycaster::get_unobscured_idxs` for the ear and a point above it.
                    let seen = [foot, foot + Vec3::Z].into_iter().any(|p| {
                        let p = m.project_point3(p);
                        painting::hit(scene, m, p.truncate())
                            .is_none_or(|h| m.project_point3(h.world).z >= p.z - 2.5e-5)
                    });
                    if !seen {
                        continue;
                    }
                    selected.retain(|&s| s != j);
                    if adds {
                        selected.push(j);
                        take = Some(j);
                    }
                }
            }
        }
        if let (Some((from, _)), Some(to)) = (state.frame, pos) {
            let b = Rect::from_two_pos(from, to);
            let ring = [b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom(), b.left_top()];
            ui.painter_at(rect).extend(Shape::dashed_line(
                &ring,
                Stroke::new(1., Color32::from_rgb(0, 150, 136)),
                4.,
                3.,
            ));
        }
        if act.is_some() || down || before != (state.over, state.hover) {
            ui.ctx().request_repaint();
        }
        let taken = take.and_then(|j| o.brim_points.get(j)).map(|ear| ear.head_front_radius);
        self.prepare.ears = state;
        if let Some((_, _, tool)) = self.ear_tool() {
            tool.radius = taken.unwrap_or(tool.radius);
            tool.selected = selected;
        }
        match act {
            None => {}
            Some(Act::Add(ear)) => {
                if !self.editor.scene.model.objects[i].brim_points.contains(&ear) {
                    self.edit_ears(|o, _| {
                        orca_edit::add_brim_ear(o, ear);
                        Ok(())
                    });
                }
            }
            Some(Act::Move(j, to)) => self.edit_ears(|o, _| {
                o.brim_points[j].pos = to;
                Ok(())
            }),
            Some(Act::Remove(j)) => {
                self.prepare.ears.over = None;
                self.edit_ears(|o, selected| {
                    *selected = vec![j];
                    remove(o, selected);
                    Ok(())
                });
            }
        }
    }
}

/// What was pressed in the panel.
enum Press {
    Generate,
    RemoveSelected,
    RemoveAll,
    Done,
}

impl App {
    /// `GLGizmoBrimEars::on_render_input_window`. Says whether the tool stays open.
    pub(super) fn ears_panel(&mut self, ctx: &Context) -> bool {
        let current = self.editor.revision;
        let one = self.editor.scene.selected.len() == 1;
        let Some((object, revision, tool)) = self.ear_tool() else { return false };
        if *revision != current {
            // The ears stay open over undo, and which of them were selected is not known any more.
            tool.selected.clear();
            *revision = current;
            self.prepare.ears.turning = false;
            self.prepare.ears.drag = None;
        }
        if !one || !self.editor.scene.selected.contains(&object) {
            return false;
        }
        let Some((_, _, tool)) = self.ear_tool() else { return false };
        let mut tool = tool.clone();
        self.prepare.ears.follow(&self.editor.scene.model.objects[object]);
        let limit = self.prepare.ears.layer.as_ref().map_or(100., |l| l.limit);
        let loose = self.prepare.ears.loose.as_ref().map_or(0, |l| l.1.iter().filter(|&&l| l).count());
        let mut press = None;
        let (mut turned, mut stopped) = (false, false);
        let anchor = self.tool_anchor(ctx.available_rect());
        let canvas = ctx.content_rect();
        let names = ["Brim ear radius", "Max angle", "Detection radius", "Create", "Remove"].map(|t| self.tr(t));
        im::show(ctx, "ears_panel", anchor, canvas, |im| {
            let caption = im.widest(names.iter().map(String::as_str)) + 28.;
            const SLIDER: f32 = 188.;
            let row = |im: &mut Im<'_>, name: &str, value: &mut f32, [low, high, most]: [f32; 3]| {
                im.align();
                im.text(name);
                im.same_line(caption);
                let slide = im.slider(name, value, low..=high, SLIDER);
                im.same_line(caption + SLIDER + 8.);
                if im.drag(name, value, im::NUMBER, 1, "") {
                    *value = value.clamp(low, most);
                }
                slide
            };
            let radius = row(im, &names[0], &mut tool.radius, [*RADIUS.start(), *RADIUS.end(), *RADIUS.end()]);
            (turned, stopped) = (radius.changed, radius.stopped);
            im.separator();
            row(im, &names[1], &mut tool.angle, [0., 180., 180.]);
            row(im, &names[2], &mut tool.detection, [0., limit.trunc(), limit]);
            im.separator();
            im.align();
            im.text(&names[3]);
            im.same_line(caption);
            let auto = im.button(&self.tr("Auto-generate"), true);
            crate::panel::tip(&auto, canvas, &self.tr("Generate brim ears using Max angle and Detection radius"));
            if auto.clicked() {
                press = Some(Press::Generate);
            }
            im.align();
            im.text(&names[4]);
            im.same_line(caption);
            if im.button(&self.tr("Selected"), !tool.selected.is_empty()).clicked() {
                press = Some(Press::RemoveSelected);
            }
            im.same_line(0.);
            let points = !self.editor.scene.model.objects[object].brim_points.is_empty();
            if im.button(&self.tr("All"), points).clicked() {
                press = Some(Press::RemoveAll);
            }
            im.separator();
            let rows = [
                (self.tr("Left mouse button"), self.tr("Add or Select")),
                (self.tr("Right mouse button"), self.tr("Remove")),
                (format!("Ctrl+{}", self.tr("Mouse wheel")), names[0].clone()),
            ];
            im.help(self.icon("toolbar_tooltip"), &rows);
            im.same_line(0.);
            let text = self.tr("Done");
            im.right_aligned([text.as_str()]);
            if im.button(&text, true).clicked() {
                press = Some(Press::Done);
            }
            self.ear_warnings(im, object, loose);
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) && !crate::panel::typing(ctx) {
            return false;
        }
        let radius = tool.radius;
        let (detection, angle) = (tool.detection, tool.angle);
        if let Some((_, _, kept)) = self.ear_tool() {
            *kept = tool;
        }
        if turned {
            self.set_ear_radius(radius);
        }
        if stopped {
            self.prepare.ears.turning = false;
        }
        match press {
            None => {}
            Some(Press::Done) => return false,
            Some(Press::RemoveSelected) => {
                self.delete_selected_ears();
            }
            Some(Press::RemoveAll) => self.edit_ears(|o, selected| {
                o.brim_points.clear();
                selected.clear();
                Ok(())
            }),
            Some(Press::Generate) => {
                let layer = self.prepare.ears.layer.as_ref().map(|l| l.outline.clone()).unwrap_or_default();
                self.edit_ears(|o, _| {
                    orca_edit::add_corner_ears(o, 0, layer, [detection, angle, radius])?;
                    Ok(())
                });
            }
        }
        true
    }

    fn ear_warnings(&mut self, im: &mut Im<'_>, object: usize, loose: usize) {
        let own = &self.editor.scene.model.objects[object].config;
        let now = own.get("brim_type").or_else(|| self.editor.scene.config.get("brim_type"));
        let painted = now.and_then(|v| v.serialize().ok()).as_deref() == Some("painted");
        if painted && loose == 0 {
            return;
        }
        im.separator();
        if !painted {
            let warning =
                self.tr("Warning: The brim type is not set to \"painted\", the brim ears will not take effect!");
            if im.repair(&warning, 0., &self.tr("Set the brim type of this object to \"painted\"")) {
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
        if loose > 0 {
            let text = self.cat.plural("%d invalid brim ear", "%d invalid brim ears", loose as u32);
            let text = format!("{}: {}", self.tr("Warning"), text.replace("%d", &loose.to_string()));
            im.wrapped(&text, im.available(), im::WARNING);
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
        o.brim_points.push(BrimPoint { pos, head_front_radius: 2. });
        app.begin_operation("gizmo_brim_ears");
        app.camera.view("view_bottom");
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
        assert!((after[0] - pos[0] - 4.).abs() < 0.001 && (after[1] - pos[1] + 2.).abs() < 0.001, "{pos:?} {after:?}");
        assert_eq!(after[2], pos[2]);
        app.editor.command("undo")?;
        assert_eq!(app.editor.scene.model.objects[0].brim_points[0].pos, pos);
        frame(&mut app, vec![]);
        let now = app.editor.revision;
        *app.ear_tool().unwrap().1 = now;
        // Beside the ear a click makes another one, unless one is selected: then it only lets go of it.
        let ears = |app: &App| app.editor.scene.model.objects[0].brim_points.len();
        let click = |app: &mut App, pos, button| {
            frame(app, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(app, vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
            }
        };
        let beside = p + vec2(60., 60.);
        for (at, count) in [(beside, 1), (beside, 2), (p, 2), (beside, 2)] {
            click(&mut app, at, PointerButton::Primary);
            assert_eq!(ears(&app), count);
        }
        // The selected ear takes the radius in one step, and the right button takes it away.
        assert!(app.select_all_ears());
        for radius in [3., 4., 5.] {
            app.set_ear_radius(radius);
        }
        assert!(app.editor.scene.model.objects[0].brim_points.iter().all(|e| e.head_front_radius == 5.));
        app.editor.command("undo")?;
        assert_eq!(app.editor.scene.model.objects[0].brim_points[0].head_front_radius, 2.);
        let now = app.editor.revision;
        *app.ear_tool().unwrap().1 = now;
        click(&mut app, p, PointerButton::Secondary);
        assert_eq!(ears(&app), 1);
        assert!(app.prepare.ears.removed);
        Ok(())
    }

    #[test]
    fn selected_ears_are_removed() {
        let mut app = App::new(tempfile::tempdir().unwrap().path());
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        let o = &mut app.editor.scene.model.objects[0];
        for x in 0..3 {
            o.brim_points.push(BrimPoint { pos: [x as f32, 0., 0.], head_front_radius: 1. });
        }
        let mut selected = vec![0, 2];
        remove(o, &mut selected);
        assert_eq!(o.brim_points.len(), 1);
        assert_eq!(o.brim_points[0].pos[0], 1.);
        assert!(selected.is_empty());
    }
}
