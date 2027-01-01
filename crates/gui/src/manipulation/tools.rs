//! The Move, Rotate and Scale tools: GLGizmoMove.cpp, GLGizmoRotate.cpp, GLGizmoScale.cpp and
//! GizmoObjectManipulation.cpp.
use super::grabber;
use super::{Edit, Frame, LARGEST, Picked, Places, Space, Values, extent};
use crate::{
    App, panel,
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
        let busy = ui.ctx().wants_keyboard_input() || panel::typing(ui.ctx()) || Popup::is_any_open(ui.ctx());
        if ui.input(|i| i.key_pressed(Key::Escape)) && !busy {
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
        let mut grips: Vec<(Grip, DVec3, Color32)> = match tool {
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
        // The nearest is the last, which gets the pointer.
        let far = |at: DVec3| m.project_point3(at.as_vec3()).z;
        grips.sort_by(|a, b| far(b.1).total_cmp(&far(a.1)));
        let held = hold.map(|h| h.grip);
        let mut responses = vec![];
        let mut shapes = vec![];
        for &(grip, at, _) in &grips {
            if held.is_some_and(|h| h != grip) {
                continue;
            }
            let sides = match grip {
                Grip::Move(k) => vec![(at, grabber::cone(at, frame.axes[k], 2., zoom))],
                Grip::Size(_) => vec![(at, grabber::cube(at, frame.axes, zoom))],
                Grip::Turn(k) => {
                    let out = (at - sphere.0).normalize_or_zero();
                    let along = frame.axes[k].cross(out);
                    let [a, b] = grabber::arrows(at, along, zoom);
                    let step = along * 24. / zoom;
                    vec![(at, grabber::cube(at, [out, along, frame.axes[k]], zoom)), (at + step, a), (at - step, b)]
                }
            };
            let area = grabber::area(sides.iter().flat_map(|s| &s.1), &place).intersect(rect);
            shapes.push((grip, sides));
            let id = match grip {
                Grip::Move(k) | Grip::Turn(k) => Id::new(("axis", k)),
                Grip::Size(i) => Id::new(("size", i)),
            };
            if area.is_positive() {
                responses.push((grip, ui.interact(area, id, Sense::drag())));
            }
        }
        let hovered = held.or(responses.iter().find(|r| r.1.hovered()).map(|r| r.0));
        // The lines between the handles.
        match tool {
            Tool::Move => {
                for (grip, at, color) in &grips {
                    line(frame.center, *at, if hovered == Some(*grip) { 2.5 } else { 1.5 }, *color);
                }
            }
            Tool::Rotate => {
                // The near half of a ring lies in front of the spokes.
                for k in 0..3 {
                    let active = hovered == Some(Grip::Turn(k));
                    if hovered.is_some() && !active {
                        continue;
                    }
                    let [u, v] = ring(&frame, k);
                    let turn = if held == Some(Grip::Turn(k)) { angle } else { 0. };
                    let end = sphere.0 + (u * turn.cos() + v * turn.sin()) * radius * 1.15;
                    line(sphere.0, end, 1.5, if active { Color32::WHITE } else { Color32::from_gray(153) });
                }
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
                            line(on(a, radius), on(a, radius * if i % 2 == 0 { 1.1 } else { 1.05 }), 1.5, color);
                        }
                        for i in 0..8 {
                            let a = TAU * f64::from(i) / 8.;
                            line(on(a, radius / 3.), on(a, radius / 1.5), 1.5, color);
                        }
                        line(sphere.0, on(0., radius * 1.15), 1., color);
                        let arc = (0..=64).map(|i| place(on(turn * f64::from(i) / 64., radius * 1.15))).collect();
                        painter.add(Shape::line(arc, Stroke::new(2., COLORS[k])));
                    }
                }
            }
            Tool::Scale => {
                for (a, b, k) in [(6, 7, 1), (7, 8, 1), (8, 9, 0), (9, 6, 0)] {
                    line(frame.at(corner(frame.half, a)), frame.at(corner(frame.half, b)), 1.5, COLORS[k]);
                }
            }
        }
        // The nearest last, as the depth buffer would have it.
        let mut order = vec![];
        for (grip, sides) in shapes {
            if tool == Tool::Rotate && hovered.is_some_and(|h| h != grip) {
                continue;
            }
            let (axis, color) = match grip {
                Grip::Move(k) | Grip::Turn(k) => (Some(k), COLORS[k]),
                Grip::Size(i) if i < 6 => (Some(i / 2), COLORS[i / 2]),
                Grip::Size(_) => (None, Color32::from_rgb(0, 255, 255)),
            };
            // The side across stays where it is while Ctrl is held.
            let across = |a: usize, b: usize| if a < 6 { a ^ 1 == b } else { (a - 4) % 4 + 6 == b };
            let fixed = matches!((held, grip), (Some(Grip::Size(a)), Grip::Size(b)) if across(a, b));
            let color = if hovered == Some(grip) {
                grabber::hovered(axis)
            } else if fixed && ui.input(|i| i.modifiers.command) {
                Color32::GRAY
            } else {
                color
            };
            order.extend(sides.into_iter().map(|(at, sides)| (far(at), color, sides)));
        }
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, color, sides) in order {
            grabber::paint(&painter, &sides, color, (Some(self.camera.rotation()), 0.1), &place);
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
            {
                crate::canvas_controls::canvas_tip(&r, &text);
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
        let anchor = self.tool_anchor(rect);
        panel::show(ctx, "tool_window", anchor, rect, |ui| {
            let corner = ui.cursor().min - vec2(20., 10.);
            let line = |i: usize| corner + vec2(20., 10. + 30. * i as f32);
            let aligns = tool == Tool::Move;
            let texts =
                |ui: &Ui, names: &[&str]| names.iter().map(|s| panel::width(ui, &self.tr(s))).fold(0., f32::max);
            let spaces =
                ["World", "Object", if aligns { "Selection" } else { "Part" }, if aligns { "Plate" } else { "" }];
            let box_width = texts(ui, &spaces) + panel::width(ui, "xxx") + 3.5 * 18.;
            let noun = self.cat.context("Noun", "Scale").to_owned();
            let caption = match tool {
                Tool::Move => texts(ui, &["Position", "Relative", "Distribute"]).max(box_width - 24.),
                Tool::Rotate => texts(ui, &["Relative", "Absolute", "World"]) + 24.,
                Tool::Scale => panel::width(ui, &noun).max(texts(ui, &["Size"])).max(box_width - 24.),
            };
            let box_width = box_width - 48.;
            let mut field = panel::width(ui, "9999.99") + 8.;
            if aligns {
                // Three buttons stand below each field.
                field = field.max(72.).round();
            }
            let column = |i: usize| (corner.x + caption + 8. + (field + 8.) * i as f32).round();
            self.space_choice(ui, tool, Rect::from_min_size(line(0), vec2(box_width, 24.)), rect);
            let letter = panel::width(ui, "O");
            for (i, (name, color)) in NAMES.into_iter().zip(COLORS).enumerate() {
                let at = pos2(column(i) + (field - letter) / 2., line(0).y + 12.);
                ui.painter().text(at, Align2::LEFT_CENTER, name, FontId::proportional(panel::TEXT), color);
            }
            let row = |ui: &mut Ui, y: usize, name: &str, values: Vec3d, unit: &str| {
                panel::write(ui, line(y), name);
                let mut typed = None;
                for (axis, v) in values.into_iter().enumerate() {
                    let place = Rect::from_min_size(pos2(column(axis), line(y).y), vec2(field, 24.));
                    let (r, next) = panel::number(ui, place, Id::new(("tool field", tool.id(), y, axis)), v);
                    #[cfg(test)]
                    fields.borrow_mut().push(r.id);
                    let _ = r;
                    typed = typed.or(next.map(|v| (axis, v.clamp(-LARGEST, LARGEST))));
                }
                panel::write(ui, pos2(column(3), line(y).y), unit);
                typed
            };
            let unit_width = panel::width(ui, if tool == Tool::Rotate { "°" } else { &unit });
            let mut right = column(3) + unit_width;
            // One more space comes before the button to turn back than before the one to size back.
            let reset = pos2(right + if tool == Tool::Rotate { 8. } else { 0. }, line(1).y);
            match tool {
                Tool::Move => {
                    let copy = matches!(self.editor.scene.picked(), Some(Picked::Copies(all)) if all.len() == 1);
                    let name = if copy && space == Space::Object { "Relative" } else { "Position" };
                    let shown = now.position.map(|v| v / per_unit);
                    if let Some((i, v)) = row(ui, 1, &self.tr(name), shown, &unit) {
                        out = Some(Edit::Position(i, v * per_unit));
                    }
                }
                Tool::Rotate => {
                    right += 32.;
                    if let Some((i, v)) = row(ui, 1, &self.tr("Relative"), [0.; 3], "°") {
                        out = Some(Edit::Turn(i, v));
                    }
                    let body = self.editor.scene.body();
                    let initial = self.prepare.tools.initial;
                    let turned = body.zip(initial).is_some_and(|(a, b)| {
                        let [a, b] = [a, b].map(|t| t.decompose().map_or([0.; 3], |d| d.angles()));
                        (0..3).any(|i| (a[i] - b[i]).abs() > 1e-9)
                    });
                    let hint = "Reset current rotation to the value when open the rotation tool.";
                    if self.reset_button(ui, "toolbar_reset", turned, hint, reset, rect) {
                        out = Some(Edit::ResetTurn(initial));
                    }
                    if let Some((i, v)) = row(ui, 2, &self.tr("Absolute"), now.angles, "°") {
                        out = Some(Edit::Angle(i, v));
                    }
                    let angles = body.and_then(|t| t.decompose()).map_or([0.; 3], |d| d.angles());
                    let turned = angles.iter().any(|v| v.abs() > 1e-9);
                    let hint = "Reset current rotation to real zeros.";
                    if self.reset_button(ui, "toolbar_reset_zero", turned, hint, reset + vec2(0., 30.), rect) {
                        out = Some(Edit::ResetTurn(None));
                    }
                }
                Tool::Scale => {
                    right += 24.;
                    if let Some((i, v)) = row(ui, 1, &noun, now.scale, "%").filter(|t| t.1 > 0.) {
                        out = Some(Edit::Scale(i, v));
                    }
                    let changed = (DVec3::from(now.scale) / 100. - DVec3::ONE).length() > 0.001;
                    let changed = changed && self.editor.scene.resizes_by_axis();
                    if self.reset_button(ui, "toolbar_reset", changed, "", reset, rect) {
                        out = Some(Edit::ResetScale);
                    }
                    let shown = now.size.map(|v| v / per_unit);
                    if let Some((i, v)) = row(ui, 2, &self.tr("Size"), shown, &unit).filter(|t| t.1 > 0.) {
                        out = Some(Edit::Size(i, v * per_unit));
                    }
                    let mut uniform = self.prepare.tools.uniform;
                    panel::tick(ui, line(3), &mut uniform, &self.tr("Uniform scale"));
                    self.prepare.tools.uniform = uniform;
                }
            }
            let wide = Rangef::new(line(0).x, right);
            // Where the last separator is, and the row of buttons below it.
            let (rule, bottom) = match tool {
                Tool::Move => {
                    let y = corner.y + 76.;
                    panel::rule(ui, wide, y);
                    let columns = [0, 1, 2].map(|i| column(i).floor());
                    hover = self.align_controls(ui, pos2(line(0).x, y + 12.), box_width, columns, rect);
                    out = out.or(self.prepare.tools.pressed.take());
                    let rows = if self.prepare.tools.to_parent { 1. } else { 2. };
                    (y + 18. + 30. * rows, y + 30. + 30. * rows)
                }
                Tool::Rotate => (corner.y + 106., corner.y + 118.),
                Tool::Scale => (corner.y + 134., corner.y + 144.),
            };
            panel::rule(ui, wide, rule);
            let help = Rect::from_min_size(pos2(wide.min, bottom), Vec2::splat(21.));
            ui.scope_builder(UiBuilder::new().max_rect(help), |ui| self.tool_help(ui, tool));
            let button = |ui: &Ui, x: f32, text: &str| {
                Rect::from_min_size(pos2(x, bottom), vec2(panel::width(ui, text) + 12., 26.))
            };
            if tool == Tool::Move {
                let hint = self.tr("Move the selection along Z so that its lowest point touches the bed.");
                let text = self.tr("Drop");
                let place = button(ui, help.right() + 12., &text);
                let on = self.editor.scene.can_drop();
                let mut row = ui.new_child(UiBuilder::new().max_rect(place));
                let r = row.add_enabled(on, Button::new(text).min_size(place.size()));
                panel::tip(&r, rect, &hint);
                if r.clicked() {
                    out = Some(Edit::Drop);
                }
            }
            let text = self.tr("Done");
            let place = button(ui, 0., &text);
            let place = place.translate(vec2(wide.max - place.right(), 0.));
            close = ui.put(place, Button::new(text).min_size(place.size())).clicked();
            ui.expand_to_include_rect(Rect::from_min_max(line(0), pos2(wide.max, bottom + 26.)));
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
    fn reset_button(&mut self, ui: &mut Ui, icon: &str, shown: bool, hint: &str, at: Pos2, canvas: Rect) -> bool {
        if !shown {
            return false;
        }
        let r = ui.interact(Rect::from_min_size(at, vec2(24., 22.)), ui.id().with(icon), Sense::click());
        let name = format!("{icon}{}", if r.hovered() { "_hover" } else { "" });
        if let Some(image) = self.icon(&name) {
            image.paint_at(ui, Rect::from_min_size(at + vec2(4., 3.), Vec2::splat(16.)));
        }
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, icon));
        panel::tip(&r, canvas, &self.tr(hint));
        r.clicked()
    }
    /// The axes that values and handles follow.
    fn space_choice(&mut self, ui: &mut Ui, tool: Tool, place: Rect, canvas: Rect) {
        let hint = self.tr("Coordinate system used for transform actions.");
        if tool == Tool::Rotate {
            let world = self.tr("World");
            panel::write(ui, place.min, &world);
            let text = place.with_max_x(place.left() + panel::width(ui, &world));
            panel::tip(&ui.interact(text, ui.id().with("world"), Sense::hover()), canvas, &hint);
            return;
        }
        let s = &self.editor.scene;
        let part = matches!(s.picked(), Some(Picked::Parts { .. }));
        let mut choices = vec![(Space::World, "World")];
        if !s.several() {
            choices.push((Space::Object, "Object"));
            if part && tool == Tool::Scale {
                choices.push((Space::Part, "Part"));
            }
        }
        let now = choices.iter().position(|c| c.0 == self.prepare.tools.space).unwrap_or(0);
        let names: Vec<_> = choices.iter().map(|c| self.tr(c.1)).collect();
        let (r, picked) = panel::combo(ui, place, "tool_space", &names, now);
        panel::tip(&r, canvas, &hint);
        self.prepare.tools.space = choices[picked.unwrap_or(now)].0;
    }
    /// The buttons that align and distribute. Says which one the pointer is on.
    fn align_controls(
        &mut self,
        ui: &mut Ui,
        at: Pos2,
        width: f32,
        columns: [f32; 3],
        canvas: Rect,
    ) -> Option<(usize, Alignment)> {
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
        let mut names = vec!["Selection", if part { "Object" } else { "Plate" }];
        if !within {
            names.remove(0);
        }
        let now = if t.to_parent { names.len() - 1 } else { 0 };
        let names: Vec<_> = names.into_iter().map(|s| self.tr(s)).collect();
        let (r, picked) = panel::combo(ui, Rect::from_min_size(at, vec2(width, 24.)), "tool_align", &names, now);
        panel::tip(&r, canvas, &self.tr("Reference for alignment"));
        if let Some(i) = picked {
            self.prepare.tools.to_parent = i + 1 == names.len();
        }
        let mut hover = None;
        const NAMES: [[(&str, &str); 3]; 3] = [
            [("Align left", "-X"), ("Align left-right center", "X"), ("Align right", "+X")],
            [("Align front", "-Y"), ("Align front-back center", "Y"), ("Align back", "+Y")],
            [("Align bottom", "-Z"), ("Align top-bottom center", "Z"), ("Align top", "+Z")],
        ];
        for (axis, names) in NAMES.iter().enumerate() {
            let ways = [("min", Alignment::Min), ("center", Alignment::Center), ("max", Alignment::Max)];
            for (i, ((name, side), (icon, how))) in names.iter().zip(ways).enumerate() {
                let icon = format!("align_{}_{icon}", ["x", "y", "z"][axis]);
                let text = format!("{} ({side})", self.tr(name));
                let place = Rect::from_min_size(pos2(columns[axis] + 24. * i as f32, at.y + 1.), vec2(24., 22.));
                hover = hover.or(self.align_button(ui, (axis, how), &icon, text, place, canvas));
            }
        }
        if !self.prepare.tools.to_parent {
            panel::write(ui, at + vec2(0., 30.), &self.tr("Distribute"));
            let names = ["Distribute left-right", "Distribute front-back", "Distribute top-bottom"];
            for (axis, name) in names.into_iter().enumerate() {
                let text = format!("{} ({})", self.tr(name), ["X", "Y", "Z"][axis]);
                let icon = format!("distribute_{}", ["x", "y", "z"][axis]);
                let place = Rect::from_min_size(pos2(columns[axis], at.y + 31.), vec2(24., 22.));
                let how = (axis, Alignment::Distribute);
                hover = hover.or(self.align_button(ui, how, &icon, text, place, canvas));
            }
        }
        hover
    }
    /// Gives what it does while the pointer is on it.
    fn align_button(
        &mut self,
        ui: &mut Ui,
        (axis, how): (usize, Alignment),
        icon: &str,
        mut text: String,
        place: Rect,
        canvas: Rect,
    ) -> Option<(usize, Alignment)> {
        let to_parent = self.prepare.tools.to_parent;
        let icon = format!("{icon}{}", if self.dark { "_dark" } else { "" });
        let image = self.icon(&icon)?;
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
        let r = ui.interact(place, ui.id().with(&icon), if on { Sense::click() } else { Sense::hover() });
        if on && r.hovered() {
            let look = crate::look::Look::of(ui);
            let fill = if r.is_pointer_button_down_on() { look.pick(0xACACAC, 0x49494E) } else { look.hover };
            ui.painter().rect_filled(place, 2., fill);
        }
        let at = Rect::from_min_size(place.min + vec2(4., 3.), Vec2::splat(16.));
        image.tint(Color32::from_white_alpha(if on { 255 } else { 77 })).paint_at(ui, at);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, &text));
        panel::tip(&r, canvas, &text);
        if r.clicked() {
            self.prepare.tools.pressed = Some(Edit::Align(axis, how));
        }
        (on && r.hovered()).then_some((axis, how))
    }
    /// The question mark that lists what the pointer does.
    fn tool_help(&mut self, ui: &mut Ui, tool: Tool) {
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
        let rows: Vec<_> = rows.into_iter().map(|(keys, what)| (keys, self.tr(what))).collect();
        let icon = self.icon("toolbar_tooltip");
        panel::help(ui, icon, &rows);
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
        // The cursor back in the field changes nothing, also when undo moves the object meanwhile.
        let click = |app: &mut App, field: usize| {
            let pos = ctx.read_response(app.prepare.tools.fields[field]).expect("a field").rect.center();
            let button = |pressed| Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            for events in [vec![Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![], vec![]] {
                frame(app, events);
            }
        };
        click(&mut app, 0);
        app.editor.command("undo").unwrap();
        let before = place(&app);
        assert_ne!(before, 33.25);
        for _ in 0..2 {
            frame(&mut app, vec![]);
        }
        click(&mut app, 1);
        assert_eq!(place(&app), before);
        // A number counts when another field is clicked, in either order.
        for (from, to, value) in [(1, 0, 41.5), (0, 1, 42.5)] {
            click(&mut app, from);
            frame(&mut app, vec![Event::Text(value.to_string())]);
            click(&mut app, to);
            assert_eq!(app.editor.scene.model.objects[0].instances[0].transform.offset()[from], value);
        }
        // Escape leaves it as it was.
        frame(&mut app, vec![Event::Text("7".into())]);
        frame(&mut app, vec![key(Key::Escape)]);
        frame(&mut app, vec![]);
        assert_eq!(app.editor.scene.model.objects[0].instances[0].transform.offset()[1], 41.5);
        app.toggle_tool(Tool::Move);
        assert_eq!(app.tool, None);
    }
}
