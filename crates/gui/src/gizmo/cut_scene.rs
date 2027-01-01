//! What the cut tool shows in the scene, and the handles that move and turn its plane: `GLGizmoCut3D::on_render`.
use super::*;
use crate::manipulation::grabber::{self, Side};
use crate::render::Corner;
use crate::section::Section;
use glam::{DMat3, DMat4};
use orca_edit::ConnectorStyle;
use orca_mesh::IndexedTriangleSet;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// `GrabberID`, and a connector.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Grip {
    /// Around the X or the Y axis of the plane.
    Turn(usize),
    Lift,
    Plane,
    /// The handles of the dovetails: around the normal of the plane, and along its X or Y axis.
    Spin,
    Slide(usize),
    Pin(usize),
}

/// A handle that is being dragged.
pub(super) struct Hold {
    grip: Grip,
    /// Where the pointer last was on the plane.
    at: DVec3,
    /// `m_start_dragging_m`
    turn: DMat3,
    /// `m_angle`
    angle: f64,
}

const X: Color32 = Color32::from_rgb(255, 60, 91);
const Y: Color32 = Color32::from_rgb(100, 200, 24);
const Z: Color32 = Color32::from_rgb(47, 136, 233);
/// `CUT_PLANE_DEF_COLOR` and `CUT_PLANE_ERR_COLOR`
const PLANE: [f32; 4] = [0.9, 0.9, 0.9, 0.5];
const WRONG: [f32; 4] = [1., 0.8, 0.8, 0.5];

/// How the scene looks while the tool is open.
#[derive(Default)]
pub(crate) struct Look {
    /// The normal of the plane, and where it is on it. The sides have the colours of the pieces.
    pub split: [f32; 4],
    pub section: Option<Section>,
    pub faces: Vec<Corner>,
}

/// A handle with its middle and its colour.
struct Handle {
    grip: Grip,
    middle: DVec3,
    sides: Vec<Side>,
    colour: Color32,
}

impl Gizmo {
    fn base(&self, scene: &Scene) -> DVec3 {
        scene.model.objects[self.selected].instances[0].transform.offset().into()
    }
    fn turn(&self) -> DMat3 {
        DMat3::from_cols_array_2d(&self.cut_plane().linear()).transpose()
    }
    fn set_turn(&mut self, turn: DMat3) {
        let (z, y, x) = DQuat::from_mat3(&turn).to_euler(glam::EulerRot::ZYX);
        self.angles = [x, y, z].map(|a| if a.abs() < 1e-12 { 0. } else { a.to_degrees() });
    }
    /// `m_transformed_bounding_box`: the corners of the box of the object as the plane sees it.
    pub(super) fn seen_box(&self, bounds: &orca_geometry::BoundingBoxf3) -> [DVec3; 2] {
        let inverse = self.cut_plane().inverse();
        let corners = (0..8).map(|i| {
            let corner = std::array::from_fn(|j| if i & (1 << j) == 0 { bounds.min[j] } else { bounds.max[j] });
            DVec3::from(inverse.transform_point(corner))
        });
        corners.fold([DVec3::MAX, DVec3::MIN], |[low, high], p| [low.min(p), high.max(p)])
    }
    /// `is_looking_forward`: the camera sees the upper side of the plane.
    fn sees_top(&self, m: Mat4) -> bool {
        let back = m.row(0).truncate().cross(m.row(1).truncate()).normalize_or_zero();
        back.as_dvec3().dot(self.turn().z_axis) > -0.05
    }
    /// `can_perform_cut`, which also gives the plane its colour.
    pub(super) fn can_cut(&self, o: &orca_model::ModelObject, sound: bool) -> bool {
        sound
            && (!self.joinery.placed.is_empty() || self.cut.upper.keep || self.cut.lower.keep)
            && !self.joinery.editing
            && if self.joinery.mode == Joint::Groove {
                connectors::groove_fits(o, self.cut_plane(), self.joinery.groove)
            } else {
                self.parts.as_ref().is_none_or(|p| p.both_sides())
            }
    }
    pub(crate) fn look(&self, scene: &Scene, camera: &camera::Camera, m: Mat4) -> Option<Look> {
        if self.measures() {
            return Some(Look { faces: self.measure_faces(scene, camera), ..Default::default() });
        }
        if self.id != "gizmo_cut" {
            return None;
        }
        let zoom = camera.zoom;
        let o = &scene.model.objects[self.selected];
        let groove = self.joinery.mode == Joint::Groove;
        let center = self.base(scene) + DVec3::from(self.center);
        let (turn, above) = (self.turn(), self.sees_top(m));
        let normal = turn.z_axis.as_vec3();
        let distance = turn.z_axis.dot(center) as f32;
        let mut out = Look::default();
        if self.parts.is_none() {
            // A longer normal tells the shader that both sides are grey.
            out.split = (normal * if groove { 2. } else { 1. }).extend(distance).to_array();
        }
        let flat = |out: &mut Look, points: [DVec3; 3], [r, g, b, a]: [f32; 4]| {
            out.faces.extend(points.map(|p| [p.x as f32, p.y as f32, p.z as f32, r, g, b, 4. + a, 0., 0.]));
        };
        let invalid = self.joinery.invalid(o, self.cut_plane());
        if self.joinery.editing {
            let side = if above { 1. } else { -1. };
            out.section = Some(Section { normal: normal * side, distance: distance * side, ratio: 1. });
            let inside = self.joinery.slice(o, self.cut_plane());
            let scale = orca_geometry::Scale::Standard;
            let place = |p: [f32; 2]| center + turn * DVec3::new(p[0].into(), p[1].into(), 0.);
            for (list, colour) in [
                (orca_geometry::triangulate_expolygons_2f(&inside, false, scale), [0.25, 0.25, 0.25, 1.]),
                (crate::section::ring(&inside), [1.; 4]),
            ] {
                for t in list.chunks_exact(3) {
                    flat(&mut out, [place(t[0]), place(t[1]), place(t[2])], colour);
                }
            }
        }
        if !groove && self.line.is_none() {
            let [shown, _] = grabber::light(Vec3::ZERO, 0.2);
            for (i, c) in self.joinery.placed.iter().enumerate() {
                self.pin(i, above, |at, mesh| {
                    let (at, colour) = (DMat4::from_translation(center) * at, self.pin_colour(i, c, &invalid));
                    for f in mesh.indices() {
                        let p = f.map(|k| at.transform_point3(glam::Vec3::from(mesh.vertices()[k]).as_dvec3()));
                        let [r, g, b] = colour.map(|v| v * shown);
                        flat(&mut out, p, [r, g, b, 1.]);
                    }
                });
            }
        }
        if !self.joinery.editing && self.line.is_none() {
            let sound = invalid.which.is_empty();
            let mut colour = if self.can_cut(o, sound) { PLANE } else { WRONG };
            let place = |p: [f32; 3]| center + turn * Vec3::from(p).as_dvec3();
            if groove {
                colour[3] -= 0.1;
                for t in groove_plane::triangles(&self.joinery.groove) {
                    flat(&mut out, t.map(place), colour);
                }
            } else {
                let radius = 1.5 * f64::from(self.joinery.groove.radius);
                let mesh = orca_mesh::its_make_frustum_dowel(radius, 0.02 * 32. / zoom, 4);
                for f in mesh.indices() {
                    flat(&mut out, f.map(|k| place(mesh.vertices()[k])), colour);
                }
            }
        }
        Some(out)
    }
    fn pin_colour(&self, i: usize, c: &orca_edit::Connector, invalid: &connectors::Invalid) -> [f32; 3] {
        let dowel = c.kind == ConnectorKind::Dowel;
        let hovered = self.hover == Some(Grip::Pin(i));
        if !self.joinery.editing || invalid.which.contains(&i) {
            [1., 0.3, 0.3]
        } else if hovered {
            if dowel { [0., 0.5, 0.5] } else { [0., 1., 1.] }
        } else if self.joinery.selected.get(i) == Some(&true) {
            [if dowel { 0.25 } else { 0.5 }; 3]
        } else if dowel {
            [0.5, 0.5, 0.]
        } else {
            [1., 1., 0.]
        }
    }
    /// Gives the mesh of a connector and where it stands, from the middle of the plane.
    fn pin(&self, i: usize, above: bool, mut add: impl FnMut(DMat4, &IndexedTriangleSet)) {
        let c = &self.joinery.placed[i];
        let (mut height, mut lift) = (f64::from(c.height), 0.);
        if c.kind == ConnectorKind::Dowel && c.style == ConnectorStyle::Prism {
            if self.joinery.editing {
                height = 0.05;
                lift = if above { 0. } else { -0.05 };
            } else {
                lift = -height;
                height *= 2.;
            }
        } else if !above {
            lift = -0.05;
        }
        let radius = f64::from(c.radius);
        let at = DMat4::from_mat3(self.turn())
            * DMat4::from_translation(DVec3::new(c.position[0], c.position[1], lift))
            * DMat4::from_rotation_z(-f64::from(c.z_angle))
            * DMat4::from_scale(DVec3::new(radius, radius, height));
        add(at, &c.mesh(self.joinery.snap_space, self.joinery.snap_bulge));
    }

    /// `render_cut_plane_grabbers` and its raycasters: each handle with where it is drawn.
    fn handles(&self, scene: &Scene, zoom: f64, all: bool) -> (Vec<Handle>, Vec<[DVec3; 2]>) {
        let (hover, held) = (self.hover.filter(|_| !all), self.hold.is_some() && !all);
        let center = self.base(scene) + DVec3::from(self.center);
        let place = DMat4::from_translation(center) * DMat4::from_mat3(self.turn());
        let long = 0.5 * f64::from(self.joinery.groove.radius);
        let half = (0.35 * 32. / zoom).max(0.05);
        let size = |grip| if held && hover == Some(grip) { 1.25 * half } else { half };
        let big = if held { 1.25 * half } else { half };
        let groove = self.joinery.mode == Joint::Groove;
        // Without a handle under the pointer all of them show, and else only the one.
        let none = !held && matches!(hover, None | Some(Grip::Plane | Grip::Pin(_)));
        let shown = |grip| all || none || hover == Some(grip);
        let grey = Color32::from_gray(128);
        // The colour of the plane, which the sides of the dovetail handles have
        let pale = Color32::from_gray(230);
        let (mut out, mut lines) = (vec![], vec![]);
        let mut add = |grip, mesh: &IndexedTriangleSet, at: DMat4, colour| {
            let at = place * at;
            out.push(Handle {
                grip,
                middle: at.transform_point3(DVec3::ZERO),
                sides: grabber::solid(mesh, at),
                colour,
            });
        };
        let ball = orca_mesh::its_make_sphere(1., PI / 12.);
        let cone = orca_mesh::its_make_cone(1., 1., PI / 12.);
        let cube = orca_mesh::its_make_cube(1., 1., 1.);
        let moved = DMat4::from_translation;
        let sized = DMat4::from_scale;
        let point = |from: DVec3, towards: DVec3, wide: f64, s: f64| {
            moved(from)
                * DMat4::from_quat(DQuat::from_rotation_arc(DVec3::Z, towards))
                * sized(DVec3::new(wide * s, wide * s, 1.8 * s))
        };
        let plane_held = held && hover == Some(Grip::Plane);
        if all || !plane_held && !matches!(hover, Some(Grip::Spin | Grip::Slide(_))) {
            lines.push([DVec3::ZERO, DVec3::Z * long]);
            let colour = match hover {
                Some(Grip::Turn(0)) => X,
                Some(Grip::Turn(_)) => Y,
                Some(Grip::Lift) => Color32::from_rgb(255, 255, 0),
                _ => grey,
            };
            add(Grip::Lift, &ball, moved(DVec3::Z * long) * sized(DVec3::splat(big)), colour);
        }
        for (axis, along, colour) in [(0, DVec3::Y, X), (1, DVec3::X, Y)] {
            let grip = Grip::Turn(axis);
            if shown(grip) {
                let s = size(grip);
                for along in [along, -along] {
                    add(grip, &cone, point(DVec3::Z * long + along * 1.25 * s, along, 0.75, s), colour);
                }
            }
        }
        if groove {
            if shown(Grip::Spin) {
                let s = 0.75 * big;
                let active = hover == Some(Grip::Spin);
                let at = DVec3::Y * -1.75 * long;
                add(Grip::Spin, &ball, moved(at) * sized(DVec3::splat(s)), if active { Z } else { pale });
                if active || all {
                    lines.push([DVec3::ZERO, at]);
                    for along in [DVec3::X, -DVec3::X] {
                        add(Grip::Spin, &cone, point(at + along * 1.25 * s, along, 0.75, s), Z);
                    }
                }
            }
            for (axis, along, colour) in [(0, DVec3::X, X), (1, DVec3::Y, Y)] {
                let grip = Grip::Slide(axis);
                if shown(grip) && (axis == 0 || self.joinery.groove.angle > 0.) {
                    let out = along * 0.75 * long;
                    lines.push([DVec3::ZERO, out]);
                    let colour = if hover == Some(grip) { colour } else { pale };
                    add(grip, &cube, moved(out - DVec3::splat(0.5 * big)) * sized(DVec3::splat(big)), colour);
                    add(grip, &cone, point(out + along * big, along, 0.5, big), colour);
                }
            }
        }
        (out, lines.into_iter().map(|l| l.map(|p| place.transform_point3(p))).collect())
    }

    /// What of the tool is under the pointer.
    pub(super) fn grip_at(&self, scene: &Scene, camera: &camera::Camera, rect: Rect, pos: Pos2) -> Option<Grip> {
        let m = camera.matrix(V2::new(rect.width(), rect.height()));
        let place = |p: DVec3| project(m, rect, p);
        let depth = |p: DVec3| m.project_point3(p.as_vec3()).z;
        let center = self.base(scene) + DVec3::from(self.center);
        if self.joinery.editing {
            let above = self.sees_top(m);
            let mut found: Option<(f32, usize)> = None;
            for i in 0..self.joinery.placed.len() {
                self.pin(i, above, |at, mesh| {
                    let at = DMat4::from_translation(center) * at;
                    let far = depth(at.transform_point3(DVec3::ZERO));
                    if grabber::covers(&grabber::solid(mesh, at), &place, pos) && found.is_none_or(|f| far < f.0) {
                        found = Some((far, i));
                    }
                });
            }
            return found.map(|f| Grip::Pin(f.1));
        }
        let mut handles = self.handles(scene, camera.zoom, true).0;
        handles.sort_by(|a, b| depth(a.middle).total_cmp(&depth(b.middle)));
        if let Some(h) = handles.iter().find(|h| grabber::covers(&h.sides, &place, pos)) {
            return Some(h.grip);
        }
        let turn = self.turn();
        let inside = |t: [DVec3; 3]| {
            let [a, b, c] = t.map(|p| place(center + turn * p));
            let side = |a: Pos2, b: Pos2| (b - a).rot90().dot(pos - a);
            let s = [side(a, b), side(b, c), side(c, a)];
            s.iter().all(|v| *v >= 0.) || s.iter().all(|v| *v <= 0.)
        };
        let on = if self.joinery.mode == Joint::Groove {
            let all = groove_plane::triangles(&self.joinery.groove);
            all.into_iter().any(|t| inside(t.map(|p| Vec3::from(p).as_dvec3())))
        } else {
            let half = 1.5 * f64::from(self.joinery.groove.radius) * std::f64::consts::FRAC_1_SQRT_2;
            let corner = |x: f64, y: f64| DVec3::new(x * half, y * half, 0.);
            let [a, b, c, d] = [corner(-1., -1.), corner(1., -1.), corner(1., 1.), corner(-1., 1.)];
            inside([a, b, c]) || inside([a, c, d])
        };
        on.then_some(Grip::Plane)
    }

    /// The left button on the plane and its handles. Gives whether it is for them, so that the view stays.
    pub(crate) fn plane_input(&mut self, scene: &Scene, camera: &camera::Camera, r: &Response) -> bool {
        if self.id != "gizmo_cut" || self.joinery.editing || self.line.is_some() {
            return false;
        }
        let rect = r.rect;
        let m = camera.matrix(V2::new(rect.width(), rect.height()));
        let keys = r.ctx.input(|i| i.modifiers);
        let began = r.drag_started_by(PointerButton::Primary);
        if (began || r.clicked_by(PointerButton::Primary)) && !keys.command {
            self.hold = None;
            let Some(from) = r.ctx.input(|i| i.pointer.press_origin()).or_else(|| r.interact_pointer_pos()) else {
                return false;
            };
            let Some(grip) = self.grip_at(scene, camera, rect, from) else { return false };
            // With Shift a line over the plane says where to cut.
            if keys.shift && grip == Grip::Plane {
                return false;
            }
            let Some(at) = self.on_plane(scene, m, ndc(rect, from)) else { return false };
            if !began {
                // A click on what is cut is for choosing parts.
                if grip == Grip::Plane && !self.on_slice(scene, at) {
                    self.flip_plane();
                }
                return true;
            }
            self.hold = Some(Hold { grip, at, turn: self.turn(), angle: 0. });
            self.hover = Some(grip);
        }
        if !r.dragged_by(PointerButton::Primary) {
            self.hold = None;
            return false;
        }
        let Some(mut hold) = self.hold.take() else { return false };
        if let Some(pos) = r.interact_pointer_pos().filter(|_| began || r.drag_delta() != Vec2::ZERO) {
            self.pull(scene, m, ndc(rect, pos), keys.shift, &mut hold);
            if let Some(at) = self.on_plane(scene, m, ndc(rect, pos)) {
                hold.at = at;
            }
        }
        self.hold = Some(hold);
        true
    }
    /// Where the pointer is on the plane, in the world.
    fn on_plane(&self, scene: &Scene, m: Mat4, p: V2) -> Option<DVec3> {
        let base = self.base(scene);
        let [x, y] = connectors::plane_hit(m, p, base, self.cut_plane())?;
        Some(base + DVec3::from(self.cut_plane().transform_point([x, y, 0.])))
    }
    fn on_slice(&self, scene: &Scene, at: DVec3) -> bool {
        let plane = self.cut_plane();
        let p = plane.inverse().transform_point((at - self.base(scene)).to_array());
        let scale = orca_geometry::Scale::Standard;
        let q = orca_geometry::Point::new(scale.scaled(p[0]), scale.scaled(p[1]));
        self.joinery.slice(&scene.model.objects[self.selected], plane).iter().any(|e| e.contains(q, true))
    }
    /// `dragging_grabber_move` and `dragging_grabber_rotation`
    fn pull(&mut self, scene: &Scene, m: Mat4, p: V2, snap: bool, hold: &mut Hold) {
        let center = self.base(scene) + DVec3::from(self.center);
        let long = 0.5 * f64::from(self.joinery.groove.radius);
        let inverse = m.inverse();
        let [a, b] = [0., 1.].map(|z| inverse.project_point3(p.extend(z)).as_dvec3());
        let turn = self.turn();
        let axis = match hold.grip {
            Grip::Turn(axis) => axis,
            Grip::Spin => 2,
            Grip::Lift | Grip::Plane | Grip::Slide(_) => {
                let axis = if let Grip::Slide(k) = hold.grip { turn.col(k) } else { turn.z_axis };
                let start = if hold.grip == Grip::Lift { center + turn.z_axis * long } else { hold.at };
                let by = plane::shift(start, axis, a, b, snap);
                let old = self.center;
                self.move_center(&scene.model.objects[self.selected], (DVec3::from(old) + by).to_array());
                if self.center != old {
                    self.parts = None;
                }
                return;
            }
            Grip::Pin(_) => return,
        };
        // `mouse_position_in_local_plane`
        let local = match axis {
            0 => DMat3::from_rotation_z(FRAC_PI_2) * DMat3::from_rotation_y(-FRAC_PI_2),
            1 => DMat3::from_rotation_y(FRAC_PI_2) * DMat3::from_rotation_z(FRAC_PI_2),
            _ => DMat3::IDENTITY,
        } * hold.turn.transpose();
        let [a, b] = [a, b].map(|p| local * (p - center));
        let hit = a + (b - a) * (-a.z / (b.z - a.z));
        let far = hit.truncate().length();
        if !far.is_finite() {
            return;
        }
        let mut theta = hit.y.atan2(hit.x).rem_euclid(TAU);
        // Near the middle it snaps to each eighth, and at the scale to its marks.
        let dial = 0.85 * long;
        if (dial / 3.0..=2. * dial / 3.).contains(&far) {
            theta = (theta / (TAU / 8.)).round() * (TAU / 8.);
        } else if (0.85 * long..=1.15 * long).contains(&far) {
            theta = (theta / (TAU / 72.)).round() * (TAU / 72.);
        }
        if (theta - TAU).abs() < 1e-4 {
            theta = 0.;
        }
        if axis != 1 {
            theta += FRAC_PI_2;
        }
        hold.angle = theta.rem_euclid(TAU);
        let around = match axis {
            0 => DMat3::from_rotation_x(theta),
            1 => DMat3::from_rotation_y(theta),
            _ => DMat3::from_rotation_z(theta),
        };
        if theta.abs() > 1e-4 {
            self.parts = None;
        }
        self.set_turn(hold.turn * around);
    }

    /// Draws the handles over the scene, with the line around what is cut.
    pub(super) fn draw_handles(&self, painter: &Painter, scene: &Scene, camera: &camera::Camera, rect: Rect) {
        let m = camera.matrix(V2::new(rect.width(), rect.height()));
        let place = |p: DVec3| project(m, rect, p);
        let center = self.base(scene) + DVec3::from(self.center);
        let turn = self.turn();
        if self.joinery.editing || self.line.is_some() {
            return;
        }
        if self.joinery.mode == Joint::Plane {
            let ring = crate::section::ring(&self.joinery.slice(&scene.model.objects[self.selected], self.cut_plane()));
            let mut mesh = Mesh::default();
            for p in ring {
                mesh.indices.push(mesh.vertices.len() as u32);
                let p = center + turn * DVec3::new(p[0].into(), p[1].into(), 0.);
                mesh.colored_vertex(place(p), Color32::WHITE);
            }
            painter.add(mesh);
        }
        let long = 0.5 * f64::from(self.joinery.groove.radius);
        let line = |line: [DVec3; 2], colour| painter.line_segment(line.map(place), Stroke::new(1., colour));
        let dial = match self.hover {
            Some(Grip::Turn(0)) => Some((DMat3::from_rotation_y(FRAC_PI_2) * DMat3::from_rotation_z(-PI), X)),
            Some(Grip::Turn(_)) => Some((DMat3::from_rotation_z(-FRAC_PI_2) * DMat3::from_rotation_y(-FRAC_PI_2), Y)),
            Some(Grip::Spin) => Some((DMat3::from_rotation_z(-FRAC_PI_2), Z)),
            _ => None,
        };
        if let Some((side, colour)) = dial {
            // `render_rotation_snapping`
            let hold = self.hold.as_ref();
            let side = hold.map_or(turn, |h| h.turn) * side;
            let on = |angle: f64, far: f64| center + side * DVec3::new(angle.cos() * far, angle.sin() * far, 0.);
            let radius = 0.85 * long;
            for i in 0..72 {
                let angle = f64::from(i) * TAU / 72.;
                line([on(angle, radius), on(angle + TAU / 72., radius)], Color32::WHITE);
                let tooth = if i % 2 == 0 { 1.1 } else { 1.05 };
                line([on(angle, radius), on(angle, tooth * radius)], Color32::WHITE);
            }
            for i in 0..8 {
                let angle = f64::from(i) * TAU / 8.;
                line([on(angle, radius / 3.), on(angle, 2. * radius / 3.)], Color32::WHITE);
            }
            line([center, on(0., long)], Color32::WHITE);
            if let Some(h) = hold {
                let arc = (0..=64).map(|i| place(on(h.angle * f64::from(i) / 64., long))).collect();
                painter.add(Shape::line(arc, Stroke::new(1.5, colour)));
            }
        }
        let (mut handles, lines) = self.handles(scene, camera.zoom, false);
        for l in lines {
            line(l, Color32::from_rgb(255, 255, 0));
        }
        if let Some((_, colour)) = dial.filter(|_| self.hover != Some(Grip::Spin)) {
            line([center, center + turn.z_axis * long], colour);
        }
        let depth = |p: DVec3| m.project_point3(p.as_vec3()).z;
        handles.sort_by(|a, b| depth(b.middle).total_cmp(&depth(a.middle)));
        for h in handles {
            grabber::paint(painter, &h.sides, h.colour, (None, 0.2), &place);
        }
    }
}

impl App {
    /// `GLGizmoCut3D::get_tooltip`
    pub(super) fn cut_tip(&self, g: &Gizmo) -> Option<String> {
        let held = g.hold.as_ref();
        Some(match g.hover? {
            Grip::Lift => self.piece_heights(g)?,
            Grip::Plane if held.is_some() => self.piece_heights(g)?,
            Grip::Plane if g.joinery.mode == Joint::Groove => {
                self.tr("Click to flip the cut plane\nDrag to move the cut plane")
            }
            Grip::Plane => self.tr(
                "Click to flip the cut plane\nDrag to move the cut plane\nRight-click a part to assign it to the other side",
            ),
            grip @ (Grip::Turn(_) | Grip::Spin) => {
                let axis = if let Grip::Turn(k) = grip { ["X", "Y"][k] } else { "Z" };
                format!("{axis}: {:.1}°", held.map_or(0., |h| h.angle).to_degrees())
            }
            Grip::Slide(_) | Grip::Pin(_) => return None,
        })
    }
    /// How high the pieces above and below the plane are.
    fn piece_heights(&self, g: &Gizmo) -> Option<String> {
        let bounds = self.editor.scene.model.objects[g.selected].raw_bounding_box()?;
        let [low, high] = g.seen_box(&bounds).map(|p| p.z);
        let inches = self.desktop.flag("use_inches");
        let unit = if inches { self.cat.context("inches", "in").to_owned() } else { self.tr("mm") };
        let per_unit = if inches { 25.4 } else { 1. };
        let name = self.tr(if g.cut.as_parts { "Part" } else { "Object" });
        let line = |v: f64, piece| format!("{:.2}  {unit} ({name} {piece})", v / per_unit);
        let upper = (high >= 0.).then(|| line(if low <= 0. { high } else { high - low }, "A"));
        let lower = (low <= 0.).then(|| line(if high <= 0. { high - low } else { -low }, "B"));
        Some(upper.into_iter().chain(lower).collect::<Vec<_>>().join("\n"))
    }
}

pub(super) fn project(m: Mat4, rect: Rect, p: DVec3) -> Pos2 {
    let q = m.project_point3(p.as_vec3());
    rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
}
pub(super) fn ndc(rect: Rect, pos: Pos2) -> V2 {
    let q = (pos - rect.center()) / rect.size();
    V2::new(2. * q.x, -2. * q.y)
}
