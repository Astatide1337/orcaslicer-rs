//! The Move, Rotate and Scale tools: GLGizmoMove.cpp, GLGizmoRotate.cpp, GLGizmoScale.cpp and
//! GizmoObjectManipulation.cpp.
use super::{Edit, Frame, LARGEST, Picked, Places, Space, Values, extent};
use crate::controls::{ComboBox, Tip};
use crate::{
    App,
    prime_tower::ray,
    scene::{Editor, Scene, Tool},
};
use eframe::egui::*;
use glam::{DVec3, Mat4, Vec2 as V2};
use orca_edit::Alignment;
use orca_geometry::{Transformation, Vec3d};
use std::collections::BTreeSet;
use std::f64::consts::TAU;

const TEAL: Color32 = Color32::from_rgb(0, 150, 136);
const COLORS: [Color32; 3] =
    [Color32::from_rgb(255, 60, 91), Color32::from_rgb(100, 200, 24), Color32::from_rgb(47, 136, 233)];
const NAMES: [&str; 3] = ["X", "Y", "Z"];
const MM_PER_INCH: f64 = 25.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Grip {
    Move(usize),
    Turn(usize),
    /// Two for each axis, then the corners.
    Size(usize),
}

/// A handle that is being dragged.
struct Hold {
    grip: Grip,
    places: Places,
    frame: Frame,
    sphere: (DVec3, f64),
    now: Values,
    /// One side stays in its place.
    one_sided: bool,
    /// Millimetres or radians.
    value: f64,
}

/// What the tools keep between frames.
pub(crate) struct Tools {
    space: Space,
    uniform: bool,
    to_parent: bool,
    within: bool,
    hover: Option<(usize, Alignment)>,
    pressed: Option<Edit>,
    hold: Option<Hold>,
    seen: Option<(Option<Tool>, BTreeSet<usize>, Vec<orca_model::ObjectId>)>,
    /// The place at the time the Rotate tool opened.
    initial: Option<Transformation>,
    sphere: Option<(u64, (DVec3, f64))>,
    #[cfg(test)]
    pub fields: Vec<Id>,
}
impl Default for Tools {
    fn default() -> Self {
        Self {
            space: Space::World,
            uniform: true,
            to_parent: false,
            within: false,
            hover: None,
            pressed: None,
            hold: None,
            seen: None,
            initial: None,
            sphere: None,
            #[cfg(test)]
            fields: vec![],
        }
    }
}

impl Scene {
    fn several(&self) -> bool {
        self.selected.len() > 1
    }
    fn resizes_by_axis(&self) -> bool {
        match self.picked() {
            Some(Picked::Copies(all)) => all.len() == 1,
            Some(Picked::Parts { parts, .. }) => parts.len() == 1,
            None => false,
        }
    }
}

/// The directions in the plane of a ring. Its angle starts at the first.
fn ring(frame: &Frame, axis: usize) -> [DVec3; 2] {
    let [x, y, z] = frame.axes;
    match axis {
        0 => [-y, -z],
        1 => [z, x],
        _ => [x, y],
    }
}

/// Where the handles for sizing are, from the center of the box.
fn corner(half: DVec3, i: usize) -> DVec3 {
    let at = |x: f64, y: f64, z: f64| half * DVec3::new(x, y, z);
    match i {
        0 => at(-1., 0., -1.),
        1 => at(1., 0., -1.),
        2 => at(0., -1., -1.),
        3 => at(0., 1., -1.),
        4 => at(0., 0., -1.),
        5 => at(0., 0., 1.),
        6 => at(-1., -1., -1.),
        7 => at(1., -1., -1.),
        8 => at(1., 1., -1.),
        _ => at(-1., 1., -1.),
    }
}

/// `GLGizmoScale3D::calc_ratio`
fn ratio(hold: &Hold, i: usize, from: DVec3, direction: DVec3, snap: bool) -> f64 {
    let f = &hold.frame;
    let grabbed = f.at(corner(f.half, i));
    let bottom = f.at(corner(f.half, 4));
    let pivot = if hold.one_sided && i < 6 { f.at(corner(f.half, i ^ 1)) } else { bottom };
    let start = grabbed - pivot;
    let length = start.length();
    let mut out = 0.;
    if length != 0. {
        let up = f.axes[2];
        let normal = if i == 5 { direction.cross(up).cross(up) } else { up }.normalize_or_zero();
        let along = normal.dot(direction);
        if (85. ..95.).contains(&along.clamp(-1., 1.).acos().to_degrees()) {
            return 1.;
        }
        let hit = from + direction * ((grabbed - from).dot(normal) / along);
        out = (length + (hit - grabbed).dot(start / length)) / length;
    }
    if snap { 0.05 * (out / 0.05).round() } else { out }
}

impl Hold {
    /// Applies the way of the pointer from where the handle was grabbed.
    fn pull(&mut self, s: &mut Scene, tools: Space, from: DVec3, to: DVec3, keys: Modifiers) {
        let direction = (to - from).normalize_or_zero();
        let f = self.frame;
        match self.grip {
            Grip::Move(axis) => {
                let start = f.at(DVec3::AXES[axis] * f.half);
                let hit = from + direction * (start - from).dot(direction);
                let mut by = (hit - start).dot(f.axes[axis]);
                if keys.shift {
                    by = by.round();
                }
                self.value = by;
                s.translate(&self.places, DVec3::AXES[axis] * by, tools);
            }
            Grip::Turn(axis) => {
                let [u, v] = ring(&f, axis);
                let normal = f.axes[axis];
                let along = direction.dot(normal);
                if along.abs() < 1e-4 {
                    return;
                }
                let p = from + direction * ((self.sphere.0 - from).dot(normal) / along) - self.sphere.0;
                let mut angle = p.dot(v).atan2(p.dot(u)).rem_euclid(TAU);
                let (radius, length) = (self.sphere.1 + 5., p.length());
                let step = if (radius / 3. ..=radius / 1.5).contains(&length) {
                    Some(TAU / 8.)
                } else {
                    (radius..=radius * 1.1).contains(&length).then_some(TAU / 72.)
                };
                if let Some(step) = step {
                    angle = step * (angle / step).round();
                }
                self.value = angle % TAU;
                s.rotate(&self.places, (DVec3::AXES[axis] * self.value).into(), tools, keys.alt);
            }
            Grip::Size(i) => {
                let r = ratio(self, i, from, direction, keys.shift);
                if r <= 0. {
                    return;
                }
                let mut factors = [r; 3];
                if i < 6 {
                    factors = std::array::from_fn(|k| if k == i / 2 { r } else { 1. });
                }
                let one_sided = self.one_sided && (r - 1.).abs() > 0.001;
                if one_sided && i >= 6 {
                    factors[2] = 1.;
                }
                let shown = self.now.scale.map(|v| v / 100.);
                let limited = self.now.limit(std::array::from_fn(|k| factors[k] * shown[k]));
                factors = std::array::from_fn(|k| limited[k] / shown[k]);
                let mut by = DVec3::ZERO;
                if one_sided {
                    let side = corner(DVec3::ONE, i);
                    for k in (0..3).filter(|&k| i >= 6 && k < 2 || k == i / 2 && i < 6) {
                        by += f.axes[k] * side[k] * (factors[k] - 1.) * f.half[k];
                    }
                }
                self.value = r;
                s.resize(&self.places, factors, by, tools);
            }
        }
    }
}

impl Editor {
    /// Changes the parts as a handle is dragged. They land when it is let go.
    fn pull(&mut self, tool: Tool, hold: &mut Hold, f: impl FnOnce(&mut Hold, &mut Scene)) -> Result<(), String> {
        self.stroke(true, |s| {
            f(hold, s);
            Ok(())
        })?;
        self.landing = Some((hold.places.clone(), tool));
        Ok(())
    }
}

impl App {
    /// Turns a tool on, or off when it is on.
    pub(crate) fn toggle_tool(&mut self, tool: Tool) {
        self.tool = (self.tool != Some(tool)).then_some(tool);
        if self.tool.is_some() && self.prepare.window().is_some() {
            self.prepare.operation = None;
        }
    }
    /// The axes in use follow the tool and the selection.
    fn settle_tool(&mut self) {
        let s = &self.editor.scene;
        if s.selected.is_empty() {
            self.tool = None;
        }
        let seen = Some((self.tool, s.selected.clone(), s.chosen()));
        let t = &mut self.prepare.tools;
        if t.seen == seen {
            return;
        }
        let part = matches!(s.picked(), Some(Picked::Parts { parts, .. }) if parts.len() == 1);
        let opened = t.seen.as_ref().is_none_or(|k| k.0 != self.tool);
        match self.tool {
            Some(Tool::Move) => {
                t.space = if part && !s.several() { Space::Object } else { Space::World };
                if opened {
                    t.within = s.can_align(0, Alignment::Min, false);
                    t.to_parent = !t.within;
                }
            }
            Some(Tool::Rotate) => {
                t.space = Space::World;
                t.initial = s.body();
            }
            Some(Tool::Scale) if s.several() => t.space = Space::World,
            Some(Tool::Scale) if part => t.space = Space::Part,
            _ => (),
        }
        t.hover = None;
        t.seen = seen;
    }

    /// Draws the handles of the open tool and lets the pointer drag them.
    pub(crate) fn tool_canvas(&mut self, ui: &mut Ui, rect: Rect, m: Mat4) {
        self.settle_tool();
        let Some(tool) = self.tool else {
            self.prepare.tools.hold = None;
            return;
        };
        if ui.input(|i| i.key_pressed(Key::Escape)) && !ui.ctx().wants_keyboard_input() {
            self.tool = None;
            return;
        }
        let space = self.prepare.tools.space;
        let Some(frame) = self.editor.scene.frame(space) else { return };
        let revision = self.editor.revision;
        let known = self.prepare.tools.sphere.filter(|s| s.0 == revision).map(|s| s.1);
        let sphere = match &self.prepare.tools.hold {
            _ if tool != Tool::Rotate => (frame.center, 0.),
            Some(h) => h.sphere,
            None => {
                let sphere = known.or_else(|| self.editor.scene.sphere()).unwrap_or((frame.center, 0.));
                self.prepare.tools.sphere = Some((revision, sphere));
                sphere
            }
        };
        let place = |p: DVec3| {
            let q = m.project_point3(p.as_vec3());
            rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
        };
        let painter = ui.painter_at(rect);
        let line = |a: DVec3, b: DVec3, width: f32, color: Color32| {
            painter.line_segment([place(a), place(b)], Stroke::new(width, color));
        };
        let zoom = self.camera.zoom;
        let radius = sphere.1 + 5.;
        let hold = self.prepare.tools.hold.as_ref();
        let angle = hold.map_or(0., |h| h.value);
        let grips: Vec<(Grip, DVec3, Color32)> = match tool {
            Tool::Move => (0..3)
                .map(|k| (Grip::Move(k), frame.at(DVec3::AXES[k] * (frame.half[k] + 20. / zoom)), COLORS[k]))
                .collect(),
            Tool::Rotate => (0..3)
                .map(|k| {
                    let [u, v] = ring(&frame, k);
                    let turn = if hold.is_some_and(|h| h.grip == Grip::Turn(k)) { angle } else { 0. };
                    let at = sphere.0 + (u * turn.cos() + v * turn.sin()) * radius * 1.15;
                    (Grip::Turn(k), at, COLORS[k])
                })
                .collect(),
            Tool::Scale => {
                let by_axis = self.editor.scene.resizes_by_axis();
                (0..10)
                    .filter(|&i| i != 4 && (by_axis || i > 5))
                    .map(|i| {
                        let color = if i < 6 { COLORS[i / 2] } else { Color32::from_rgb(0, 255, 255) };
                        (Grip::Size(i), frame.at(corner(frame.half, i)), color)
                    })
                    .collect()
            }
        };
        let held = hold.map(|h| h.grip);
        let mut responses = vec![];
        for &(grip, at, _) in &grips {
            if held.is_some_and(|h| h != grip) {
                continue;
            }
            let id = match grip {
                Grip::Move(k) | Grip::Turn(k) => Id::new(("axis", k)),
                Grip::Size(i) => Id::new(("size", i)),
            };
            let area = Rect::from_center_size(place(at), Vec2::splat(20.)).intersect(rect);
            if area.is_positive() {
                responses.push((grip, ui.interact(area, id, Sense::drag())));
            }
        }
        let hovered = held.or(responses.iter().find(|r| r.1.hovered()).map(|r| r.0));
        let light = |c: Color32| c.lerp_to_gamma(Color32::WHITE, 0.35);
        // The lines between the handles.
        match tool {
            Tool::Move => {
                for (grip, at, color) in &grips {
                    line(frame.center, *at, if hovered == Some(*grip) { 2.5 } else { 1.5 }, *color);
                }
            }
            Tool::Rotate => {
                for (k, color) in COLORS.into_iter().enumerate() {
                    let active = hovered == Some(Grip::Turn(k));
                    if hovered.is_some() && !active {
                        continue;
                    }
                    let [u, v] = ring(&frame, k);
                    let on = |angle: f64, r: f64| sphere.0 + (u * angle.cos() + v * angle.sin()) * r;
                    let color = if active { Color32::WHITE } else { color };
                    let circle: Vec<_> = (0..72).map(|i| place(on(TAU * f64::from(i) / 72., radius))).collect();
                    painter.add(Shape::closed_line(circle, Stroke::new(1.5, color)));
                    let turn = if held == Some(Grip::Turn(k)) { angle } else { 0. };
                    if active {
                        for i in 0..72 {
                            let a = TAU * f64::from(i) / 72.;
                            line(on(a, radius), on(a, radius * if i % 2 == 0 { 1.1 } else { 1.05 }), 1., color);
                        }
                        for i in 0..8 {
                            let a = TAU * f64::from(i) / 8.;
                            line(on(a, radius / 3.), on(a, radius / 1.5), 1., color);
                        }
                        line(sphere.0, on(0., radius * 1.15), 1., color);
                        let arc = (0..=64).map(|i| place(on(turn * f64::from(i) / 64., radius * 1.15))).collect();
                        painter.add(Shape::line(arc, Stroke::new(2., COLORS[k])));
                    }
                    let spoke = if active { color } else { Color32::from_gray(153) };
                    line(sphere.0, on(turn, radius * 1.15), 1.5, spoke);
                }
            }
            Tool::Scale => {
                for (a, b, k) in [(6, 7, 1), (7, 8, 1), (8, 9, 0), (9, 6, 0)] {
                    line(frame.at(corner(frame.half, a)), frame.at(corner(frame.half, b)), 1.5, COLORS[k]);
                }
            }
        }
        for (grip, at, color) in &grips {
            if tool == Tool::Rotate && hovered.is_some_and(|h| h != *grip) {
                continue;
            }
            let color = if hovered == Some(*grip) { light(*color) } else { *color };
            let at = place(*at);
            match grip {
                Grip::Move(k) => {
                    let step = place(frame.center + frame.axes[*k]) - place(frame.center);
                    if step.length() < 0.05 {
                        painter.circle_filled(at, 7., color);
                        continue;
                    }
                    let (along, across) = (step.normalized(), step.normalized().rot90());
                    let head = vec![at + along * 9., at - along * 7. + across * 6., at - along * 7. - across * 6.];
                    painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
                }
                Grip::Turn(_) => {
                    painter.rect_filled(Rect::from_center_size(at, Vec2::splat(13.)), 2., color);
                }
                Grip::Size(i) => {
                    let fixed = held.is_some_and(|h| {
                        ui.input(|k| k.modifiers.command)
                            && matches!(h, Grip::Size(h) if if h < 6 { h ^ 1 == *i } else { (h - 4) % 4 + 6 == *i })
                    });
                    let color = if fixed { Color32::GRAY } else { color };
                    painter.rect_filled(Rect::from_center_size(at, Vec2::splat(13.)), 1., color);
                }
            }
        }
        self.align_preview(&painter, &place);
        let mut error = None;
        for (grip, r) in responses {
            if r.drag_started()
                && let (Some(places), Some(now)) = (self.editor.scene.places(), self.editor.scene.values(space))
            {
                let one_sided = ui.input(|i| i.modifiers.command);
                self.prepare.tools.hold = Some(Hold { grip, places, frame, sphere, now, one_sided, value: 0. });
            }
            if (r.dragged() || r.hovered())
                && let Some(text) = self.grip_text(grip)
                && let Some(at) = ui.input(|i| i.pointer.hover_pos())
            {
                let galley = painter.layout_no_wrap(text, FontId::proportional(13.), Color32::WHITE);
                let back = Rect::from_min_size(at + vec2(16., 16.), galley.size()).expand(4.);
                painter.rect_filled(back, 3., Color32::from_black_alpha(200));
                painter.galley(back.min + Vec2::splat(4.), galley, Color32::WHITE);
            }
            let Some(mut hold) = self.prepare.tools.hold.take_if(|h| h.grip == grip) else { continue };
            if !r.dragged() {
                ui.ctx().request_repaint();
                continue;
            }
            // The handle keeps its distance to the pointer.
            if r.drag_delta() != Vec2::ZERO
                && let (Some(start), Some(now)) = (ui.input(|i| i.pointer.press_origin()), r.interact_pointer_pos())
            {
                let start_grip = match grip {
                    Grip::Move(k) => hold.frame.at(DVec3::AXES[k] * hold.frame.half),
                    Grip::Turn(k) => hold.sphere.0 + ring(&hold.frame, k)[0] * radius * 1.15,
                    Grip::Size(i) => hold.frame.at(corner(hold.frame.half, i)),
                };
                let at = if tool == Tool::Rotate { now } else { place(start_grip) + (now - start) };
                let p = (at - rect.center()) / rect.size();
                let (from, to) = ray(m, V2::new(2. * p.x, -2. * p.y));
                let keys = ui.input(|i| i.modifiers);
                let result = self.editor.pull(tool, &mut hold, |hold, s| {
                    hold.pull(s, space, from.as_dvec3(), to.as_dvec3(), keys);
                });
                error = result.err();
                ui.ctx().request_repaint();
            }
            self.prepare.tools.hold = Some(hold);
        }
        if let Some(e) = error {
            self.message = e;
        }
    }
    /// What a handle says about itself.
    fn grip_text(&self, grip: Grip) -> Option<String> {
        let s = &self.editor.scene;
        let value = self.prepare.tools.hold.as_ref().map_or(0., |h| h.value);
        Some(match grip {
            Grip::Move(k) => {
                let Picked::Copies(all) = s.picked()? else { return Some(format!("{}: {value:.2}", NAMES[k])) };
                let middle = extent(&s.bodies(&s.picked()?), DVec3::AXES).center()[k];
                format!("{}: {:.2}", NAMES[k], if all.len() == 1 { middle } else { value })
            }
            Grip::Turn(k) => format!("{}: {:.2}", NAMES[k], value.to_degrees()),
            Grip::Size(i) => {
                let scale = s.body().and_then(|t| t.decompose()).map_or([1.; 3], |d| d.scaling_factor());
                if i < 6 {
                    format!("{}: {:.4}%", NAMES[i / 2], scale[i / 2] * 100.)
                } else {
                    let all: Vec<_> = (0..3).map(|k| format!("{}: {:.2}%", NAMES[k], scale[k] * 100.)).collect();
                    all.join("\n")
                }
            }
        })
    }
    /// The planes that the button under the pointer aligns to.
    fn align_preview(&self, painter: &Painter, place: &impl Fn(DVec3) -> Pos2) {
        let t = &self.prepare.tools;
        let Some((axis, how)) = t.hover.filter(|_| self.tool == Some(Tool::Move)) else { return };
        let Some(b) = self.editor.scene.align_target(t.space, t.to_parent) else { return };
        let axes = self.editor.scene.align_axes(t.space, t.to_parent);
        let world = |p: Vec3d| axes[0] * p[0] + axes[1] * p[1] + axes[2] * p[2];
        let (low, size) = (b.min, b.size());
        for i in 0..8usize {
            let at: Vec3d = std::array::from_fn(|k| if i >> k & 1 == 1 { b.max[k] } else { low[k] });
            for k in 0..3 {
                let mut to = at;
                to[k] += size[k] * if i >> k & 1 == 1 { -0.2 } else { 0.2 };
                painter.line_segment([place(world(at)), place(world(to))], Stroke::new(1.5, TEAL));
            }
        }
        let steps = match how {
            Alignment::Min => vec![0.],
            Alignment::Max => vec![1.],
            Alignment::Center => vec![0.5],
            Alignment::Distribute => {
                let n = self.editor.scene.align_count(axis, false).unwrap_or(0).min(6);
                (1..=n).map(|i| i as f64 / (n + 1) as f64).collect()
            }
        };
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for step in steps {
            let plane = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]].map(|[a, c]| {
                let mut p = low;
                p[axis] += step * size[axis];
                p[u] += a * size[u];
                p[v] += c * size[v];
                place(world(p))
            });
            painter.add(Shape::convex_polygon(plane.to_vec(), Color32::from_white_alpha(128), Stroke::NONE));
        }
    }

    /// The panel of the open tool, below the toolbar.
    pub(crate) fn tool_window(&mut self, ctx: &Context, rect: Rect) {
        let Some(tool) = self.tool else { return };
        let space = self.prepare.tools.space;
        let Some(now) = self.editor.scene.values(space) else { return };
        let inches = self.desktop.flag("use_inches");
        let per_unit = if inches { MM_PER_INCH } else { 1. };
        let unit = if inches { self.cat.context("inches", "in").to_owned() } else { self.tr("mm") };
        let mut out: Option<Edit> = None;
        let mut close = false;
        let mut hover = None;
        #[cfg(test)]
        let fields = std::cell::RefCell::new(vec![]);
        let title = self.tr(now.title);
        Window::new(title)
            .id(Id::new("tool_window"))
            .fixed_pos(rect.min + vec2(8., 8.))
            .constrain(false)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.spacing_mut().interact_size.x = 56.;
                Grid::new("tool_values").num_columns(6).spacing([6., 6.]).show(ui, |ui| {
                    self.space_choice(ui, tool);
                    for (name, color) in NAMES.into_iter().zip(COLORS) {
                        ui.vertical_centered(|ui| ui.colored_label(color, name));
                    }
                    ui.end_row();
                    let row = |ui: &mut Ui, name: String, values: Vec3d, unit: &str| {
                        ui.label(name);
                        let mut typed = None;
                        for (axis, v) in values.into_iter().enumerate() {
                            let mut next = v;
                            let field =
                                DragValue::new(&mut next).speed(0.).fixed_decimals(2).update_while_editing(false);
                            let r = ui.add_sized([60., 20.], field);
                            #[cfg(test)]
                            fields.borrow_mut().push(r.id);
                            if r.changed() && next != v {
                                typed = Some((axis, next.clamp(-LARGEST, LARGEST)));
                            }
                        }
                        ui.label(unit);
                        typed
                    };
                    match tool {
                        Tool::Move => {
                            let copy =
                                matches!(self.editor.scene.picked(), Some(Picked::Copies(all)) if all.len() == 1);
                            let name = if copy && space == Space::Object { "Relative" } else { "Position" };
                            let shown = now.position.map(|v| v / per_unit);
                            if let Some((i, v)) = row(ui, self.tr(name), shown, &unit) {
                                out = Some(Edit::Position(i, v * per_unit));
                            }
                            ui.end_row();
                        }
                        Tool::Rotate => {
                            if let Some((i, v)) = row(ui, self.tr("Relative"), [0.; 3], "°") {
                                out = Some(Edit::Turn(i, v));
                            }
                            let body = self.editor.scene.body();
                            let initial = self.prepare.tools.initial;
                            let turned = body.zip(initial).is_some_and(|(a, b)| {
                                let [a, b] = [a, b].map(|t| t.decompose().map_or([0.; 3], |d| d.angles()));
                                (0..3).any(|i| (a[i] - b[i]).abs() > 1e-9)
                            });
                            let hint = "Reset current rotation to the value when open the rotation tool.";
                            if self.reset_button(ui, "toolbar_reset", turned, hint) {
                                out = Some(Edit::ResetTurn(initial));
                            }
                            ui.end_row();
                            if let Some((i, v)) = row(ui, self.tr("Absolute"), now.angles, "°") {
                                out = Some(Edit::Angle(i, v));
                            }
                            let angles = body.and_then(|t| t.decompose()).map_or([0.; 3], |d| d.angles());
                            let turned = angles.iter().any(|v| v.abs() > 1e-9);
                            let hint = "Reset current rotation to real zeros.";
                            if self.reset_button(ui, "toolbar_reset_zero", turned, hint) {
                                out = Some(Edit::ResetTurn(None));
                            }
                            ui.end_row();
                        }
                        Tool::Scale => {
                            let name = self.cat.context("Noun", "Scale").to_owned();
                            if let Some((i, v)) = row(ui, name, now.scale, "%") {
                                out = Some(Edit::Scale(i, v));
                            }
                            let changed = (DVec3::from(now.scale) / 100. - DVec3::ONE).length() > 0.001;
                            if self.reset_button(
                                ui,
                                "toolbar_reset",
                                changed && self.editor.scene.resizes_by_axis(),
                                "",
                            ) {
                                out = Some(Edit::ResetScale);
                            }
                            ui.end_row();
                            let shown = now.size.map(|v| v / per_unit);
                            if let Some((i, v)) = row(ui, self.tr("Size"), shown, &unit) {
                                out = Some(Edit::Size(i, v * per_unit));
                            }
                            ui.end_row();
                        }
                    }
                });
                if tool == Tool::Scale {
                    let mut uniform = self.prepare.tools.uniform;
                    crate::controls::tick(ui, &mut uniform, self.tr("Uniform scale"));
                    self.prepare.tools.uniform = uniform;
                }
                if tool == Tool::Move {
                    ui.separator();
                    hover = self.align_controls(ui);
                    out = out.or(self.prepare.tools.pressed.take());
                }
                ui.separator();
                ui.horizontal(|ui| {
                    self.tool_help(ui, tool);
                    if tool == Tool::Move {
                        let hint = "Move the selection along Z so that its lowest point touches the bed.";
                        let hint = self.tr(hint);
                        let drop = Button::new(self.tr("Drop"));
                        let drop = ui.add_enabled(self.editor.scene.can_drop(), drop);
                        if drop.tip(hint.clone()).tip_disabled(hint).clicked() {
                            out = Some(Edit::Drop);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = ui.button(self.tr("Done")).clicked();
                    });
                });
            });
        #[cfg(test)]
        self.prepare.tools.fields.splice(.., fields.into_inner());
        if self.prepare.tools.hover != hover {
            self.prepare.tools.hover = hover;
            ctx.request_repaint();
        }
        let t = &self.prepare.tools;
        let (uniform, to_parent) = (t.uniform, t.to_parent);
        if let Some(edit) = out {
            match self.editor.change(edit, space, uniform, to_parent) {
                Ok(()) => self.message.clear(),
                Err(e) => self.message = e,
            }
            ctx.request_repaint();
        }
        if close {
            self.tool = None;
        }
    }
    fn reset_button(&mut self, ui: &mut Ui, icon: &str, shown: bool, hint: &str) -> bool {
        let Some(image) = self.icon(icon) else { return false };
        let button = Button::image(image.fit_to_exact_size(Vec2::splat(16.))).frame(false);
        let r = ui.add_visible(shown, button);
        let r = if hint.is_empty() { r } else { r.tip(self.tr(hint)) };
        shown && r.clicked()
    }
    /// The axes that values and handles follow.
    fn space_choice(&mut self, ui: &mut Ui, tool: Tool) {
        let hint = self.tr("Coordinate system used for transform actions.");
        let s = &self.editor.scene;
        let part = matches!(s.picked(), Some(Picked::Parts { .. }));
        let mut choices = vec![(Space::World, "World")];
        if !s.several() && tool != Tool::Rotate {
            choices.push((Space::Object, "Object"));
            if part && tool == Tool::Scale {
                choices.push((Space::Part, "Part"));
            }
        }
        if tool == Tool::Rotate {
            ui.label(self.tr("World")).tip(hint);
            return;
        }
        let mut space = self.prepare.tools.space;
        if !choices.iter().any(|c| c.0 == space) {
            space = Space::World;
        }
        let name = |space| choices.iter().find(|c| c.0 == space).map_or("World", |c| c.1);
        let combo = ComboBox::from_id_salt("tool_space").width(70.).selected_text(self.tr(name(space)));
        let r = combo.show_ui(ui, |ui| {
            for (value, name) in &choices {
                crate::controls::row_value(ui, &mut space, *value, self.tr(name));
            }
        });
        r.response.tip(hint);
        self.prepare.tools.space = space;
    }
    /// The buttons that align and distribute. Says which one the pointer is on.
    fn align_controls(&mut self, ui: &mut Ui) -> Option<(usize, Alignment)> {
        let s = &self.editor.scene;
        let within = s.can_align(0, Alignment::Min, false);
        let part = matches!(s.picked(), Some(Picked::Parts { .. }));
        let t = &mut self.prepare.tools;
        if within != t.within {
            t.within = within;
            t.to_parent = !within;
        }
        if !within {
            t.to_parent = true;
        }
        let mut to_parent = t.to_parent;
        let [selection, parent] = ["Selection", if part { "Object" } else { "Plate" }].map(|s| self.tr(s));
        let mut hover = None;
        Grid::new("tool_align").num_columns(4).spacing([6., 6.]).show(ui, |ui| {
            let shown = if to_parent { &parent } else { &selection };
            let combo = ComboBox::from_id_salt("tool_align").width(70.).selected_text(shown);
            let r = combo.show_ui(ui, |ui| {
                if within {
                    crate::controls::row_value(ui, &mut to_parent, false, &selection);
                }
                crate::controls::row_value(ui, &mut to_parent, true, &parent);
            });
            r.response.tip(self.tr("Reference for alignment"));
            self.prepare.tools.to_parent = to_parent;
            const NAMES: [[(&str, &str); 3]; 3] = [
                [("Align left", "-X"), ("Align left-right center", "X"), ("Align right", "+X")],
                [("Align front", "-Y"), ("Align front-back center", "Y"), ("Align back", "+Y")],
                [("Align bottom", "-Z"), ("Align top-bottom center", "Z"), ("Align top", "+Z")],
            ];
            for (axis, names) in NAMES.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let ways = [("min", Alignment::Min), ("center", Alignment::Center), ("max", Alignment::Max)];
                    for ((name, side), (icon, how)) in names.iter().zip(ways) {
                        let axis_name = ["x", "y", "z"][axis];
                        let text = format!("{} ({side})", self.tr(name));
                        self.align_button(ui, axis, how, &format!("align_{axis_name}_{icon}"), text, &mut hover);
                    }
                });
            }
            ui.end_row();
            if !to_parent {
                ui.label(self.tr("Distribute"));
                let names = ["Distribute left-right", "Distribute front-back", "Distribute top-bottom"];
                for (axis, name) in names.into_iter().enumerate() {
                    let text = format!("{} ({})", self.tr(name), ["X", "Y", "Z"][axis]);
                    let icon = format!("distribute_{}", ["x", "y", "z"][axis]);
                    self.align_button(ui, axis, Alignment::Distribute, &icon, text, &mut hover);
                }
                ui.end_row();
            }
        });
        hover
    }
    fn align_button(
        &mut self,
        ui: &mut Ui,
        axis: usize,
        how: Alignment,
        icon: &str,
        mut text: String,
        hover: &mut Option<(usize, Alignment)>,
    ) {
        let to_parent = self.prepare.tools.to_parent;
        let icon = format!("{icon}{}", if self.dark { "_dark" } else { "" });
        let Some(image) = self.icon(&icon) else { return };
        let on = self.editor.scene.can_align(axis, how, to_parent);
        if !on {
            // Too few things are the reason when there are any to move.
            let why = match self.editor.scene.align_count(axis, to_parent) {
                Ok(0) => "",
                Ok(_) => "Select at least 3 parts or objects",
                Err(why) => why,
            };
            if !why.is_empty() {
                text = format!("{text}\n{}", self.tr(why));
            }
        }
        let button = Button::image(image.fit_to_exact_size(Vec2::splat(16.))).frame(false);
        let r = ui.add_enabled(on, button);
        if r.hovered() && on {
            *hover = Some((axis, how));
        }
        if r.tip(&text).tip_disabled(&text).clicked() {
            self.prepare.tools.pressed = Some(Edit::Align(axis, how));
        }
    }
    /// The question mark that lists what the pointer does.
    fn tool_help(&self, ui: &mut Ui, tool: Tool) {
        let click = self.tr("Left mouse button");
        let menu = self.tr("Context Menu");
        let mut rows = vec![(format!("Alt+{click}"), "Part selection")];
        match tool {
            Tool::Move => rows.extend([
                (format!("Ctrl+{click}"), "Select multiple objects"),
                (format!("Shift+{click}"), "Fixed step drag"),
            ]),
            Tool::Rotate => (),
            Tool::Scale => rows.extend([
                (format!("Shift+{click}"), "Fixed step drag"),
                (format!("Ctrl+{click}"), "Single sided scaling"),
            ]),
        }
        rows.push((menu, "Toggle Auto-Drop"));
        let r = ui.add(Button::new(RichText::new("?").color(Color32::WHITE)).fill(TEAL).corner_radius(11.));
        r.on_hover_ui(|ui| {
            Grid::new("tool_help").num_columns(2).show(ui, |ui| {
                for (keys, what) in rows {
                    ui.colored_label(TEAL, format!("{keys}:"));
                    ui.label(self.tr(what));
                    ui.end_row();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn the_panel_takes_typed_numbers() {
        let ctx = Context::default();
        let mut app = App::new(Path::new("."));
        app.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
        let frame = |app: &mut App, events| {
            let raw = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 820.))),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| app.draw(ctx, None));
        };
        let key =
            |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        frame(&mut app, vec![]);
        frame(&mut app, vec![key(Key::M)]);
        assert_eq!(app.tool, Some(Tool::Move));
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        let pos = ctx.read_response(app.prepare.tools.fields[0]).expect("a field").rect.center();
        let button =
            |pressed| Event::PointerButton { pos, pressed, button: PointerButton::Primary, modifiers: Modifiers::NONE };
        frame(&mut app, vec![Event::PointerMoved(pos)]);
        frame(&mut app, vec![button(true)]);
        frame(&mut app, vec![button(false)]);
        frame(&mut app, vec![]);
        frame(&mut app, vec![Event::Text("33.25".into())]);
        let place = |app: &App| app.editor.scene.model.objects[0].instances[0].transform.offset()[0];
        assert_ne!(place(&app), 33.25);
        frame(&mut app, vec![key(Key::Enter)]);
        frame(&mut app, vec![]);
        assert_eq!(place(&app), 33.25);
        app.editor.command("undo").unwrap();
        assert_ne!(place(&app), 33.25);
        app.toggle_tool(Tool::Move);
        assert_eq!(app.tool, None);
    }
}
