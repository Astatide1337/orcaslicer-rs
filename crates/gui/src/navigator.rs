//! `GLCanvas3D::_render_3d_navigator` and `ImGuizmo::ViewManipulate`: a cube that turns with the camera and turns it.
use super::*;
use crate::canvas_controls::{inside, plane_text};
use crate::look::Look;
use eframe::egui::*;
use glam::{Mat4, Vec3};

/// The six faces: the name, the direction out of the cube and the directions of the text.
const FACES: [(&str, Vec3, Vec3, Vec3); 6] = [
    ("Front", Vec3::NEG_Y, Vec3::X, Vec3::Z),
    ("Back", Vec3::Y, Vec3::NEG_X, Vec3::Z),
    ("Top", Vec3::Z, Vec3::X, Vec3::Y),
    ("Bottom", Vec3::NEG_Z, Vec3::X, Vec3::NEG_Y),
    ("Left", Vec3::NEG_X, Vec3::NEG_Y, Vec3::Z),
    ("Right", Vec3::X, Vec3::Y, Vec3::Z),
];

/// The nine fields of a face: the piece of the cube that each belongs to and its corners.
fn fields((_, out, right, up): (&str, Vec3, Vec3, Vec3)) -> impl Iterator<Item = (Vec3, [Vec3; 4])> {
    let span = |i: i32| [[-1., -0.5], [-0.5, 0.5], [0.5, 1.]][(i + 1) as usize];
    (0..9).map(move |i| {
        let (x, y) = (i % 3 - 1, i / 3 - 1);
        let ([left, far], [low, high]) = (span(x), span(y));
        let corners = [(left, low), (far, low), (far, high), (left, high)].map(|(x, y)| out + right * x + up * y);
        (out + right * x as f32 + up * y as f32, corners)
    })
}
fn faces_the_eye(turn: Mat4, face: &(&str, Vec3, Vec3, Vec3)) -> bool {
    turn.transform_vector3(face.1).z > 1e-4
}
/// The direction of the piece under the pointer, which counts from the centre of the cube in half sides.
fn piece_at(turn: Mat4, pointer: Pos2) -> Option<Vec3> {
    FACES.into_iter().filter(|face| faces_the_eye(turn, face)).flat_map(fields).find_map(|(piece, corners)| {
        let quad = corners.map(|p| turn.transform_vector3(p)).map(|q| pos2(q.x, -q.y));
        inside(&quad, pointer).then_some(piece)
    })
}
/// The other half of an axis is behind the cube.
fn axis_shows(turn: Mat4, axis: usize) -> bool {
    let middle = Vec3::NEG_ONE + Vec3::AXES[axis];
    (1..=2).any(|j| turn.transform_vector3(middle + Vec3::AXES[(axis + j) % 3]).z > 1e-4)
}

impl App {
    pub(crate) fn navigator(&mut self, ui: &mut Ui, area: Rect) {
        const HALF: f32 = 32.;
        if self.camera.step_turn() {
            ui.ctx().request_repaint();
        }
        let turn = self.camera.rotation();
        let place = |p: Vec3| {
            let q = turn.transform_vector3(p);
            area.center() + vec2(q.x, -q.y) * HALF
        };
        let id = Id::new("cube");
        let dragged = ui.ctx().is_being_dragged(id);
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| ui.clip_rect().contains(*p));
        let mut over = pointer.and_then(|p| piece_at(turn, ((p - area.center()) / HALF).to_pos2()));
        let r = (over.is_some() || dragged).then(|| ui.interact(area, id, Sense::click_and_drag()));
        if r.as_ref().is_none_or(|r| r.dragged() || !r.hovered()) {
            over = None;
        }

        let look = Look::of(ui);
        let paint = ui.painter();
        for face in FACES.into_iter().filter(|face| faces_the_eye(turn, face)) {
            let (_, out, right, up) = face;
            let whole = [out - right - up, out + right - up, out + right + up, out - right + up].map(place);
            paint.add(Shape::convex_polygon(whole.to_vec(), look.cube_face(), Stroke::NONE));
            for (_, corners) in fields(face).filter(|(piece, _)| over == Some(*piece)) {
                let marked = Color32::from_rgba_unmultiplied(0xF0, 0xA0, 0x60, 0x80);
                paint.add(Shape::convex_polygon(corners.map(place).to_vec(), marked, Stroke::NONE));
            }
            let word = self.cat.context("Camera View", face.0).to_owned();
            let text = paint.layout_no_wrap(word, FontId::proportional(crate::look::CANVAS), look.cube_text());
            let half = text.size() / 2.;
            plane_text(ui, &text, |v| {
                let v = (v - half) / HALF;
                place(out + right * v.x - up * v.y)
            });
        }
        // `ColorRGBA::Y`, `Z` and `X`, in the order of the original.
        for (axis, word, [red, green, blue]) in
            [(1, "Y", [100, 200, 24]), (2, "Z", [47, 136, 233]), (0, "X", [255, 60, 91])]
        {
            let mut colour = Color32::from_rgb(red, green, blue);
            if !axis_shows(turn, axis) {
                colour = colour.gamma_multiply(0.35);
            }
            let along = |by: f32| place(Vec3::NEG_ONE + Vec3::AXES[axis] * by);
            paint.line_segment([along(0.), along(2.)], Stroke::new(3., colour));
            let word = self.cat.context("Axis", word);
            paint.text(along(2.4), Align2::CENTER_CENTER, word, FontId::proportional(15.), colour);
        }

        let Some(r) = r else { return };
        if r.clicked() {
            if let Some(piece) = over {
                self.camera.turn_to(piece, &mut self.desktop);
                ui.ctx().request_repaint();
            }
        } else if r.dragged() {
            self.camera.turn_by(camera::drag(&r), &mut self.desktop);
        }
    }
}

#[test]
fn every_piece_of_the_cube_turns_the_camera_to_it() {
    let mut desktop = crate::desktop::Desktop::default();
    desktop.config.settings["app"]["auto_perspective"] = true.into();
    let mut found = vec![];
    for (yaw, zenith) in [(45., 45.), (225., 45.), (45., 135.), (225., 135.), (135., 100.), (315., 100.)] {
        let camera = camera::Camera { yaw, zenith, ..Default::default() };
        for i in 0..160 {
            for j in 0..160 {
                let at = pos2(i as f32 / 40. - 2., j as f32 / 40. - 2.);
                let Some(piece) = piece_at(camera.rotation(), at) else { continue };
                if found.contains(&piece) {
                    continue;
                }
                found.push(piece);
                let mut camera = camera.clone();
                camera.turn_to(piece, &mut desktop);
                let steps = (0..100).take_while(|_| camera.step_turn()).count();
                assert_eq!(steps, 40);
                let seen = camera.rotation().transform_vector3(piece.normalize());
                assert!(seen.abs_diff_eq(Vec3::Z, 1e-3), "{piece} {seen}");
                // The centre of a face shows it without perspective.
                assert_eq!(camera.perspective, piece.abs().element_sum() > 1.);
            }
        }
    }
    assert_eq!(found.len(), 26);
}
#[test]
fn dragging_the_cube_down_raises_the_eye() {
    let mut camera = camera::Camera { yaw: 0., zenith: 90., ..Default::default() };
    camera.turn_by(vec2(100., 100.), &mut Default::default());
    let angle = 1_f32.to_degrees();
    assert_eq!((camera.yaw, camera.zenith), (angle, 90. - angle));
}
#[test]
fn axes_behind_the_cube_are_faint() {
    let front = camera::Camera { yaw: 0., zenith: 90., ..Default::default() }.rotation();
    assert_eq!([0, 1, 2].map(|i| axis_shows(front, i)), [true, false, true]);
}
