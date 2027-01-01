//! Camera.cpp select_view, set_default_orientation and Camera.hpp update_zoom.
use crate::desktop::Desktop;
use glam::{Mat4, Vec2, Vec3, Vec4};

pub(crate) const BED_FIT_MARGIN: f32 = 2.;
const BOX_FIT_MARGIN: f32 = 1.25;

/// What the next frame shows whole.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fit {
    /// The current plate: `GLCanvas3D::zoom_to_bed`.
    Bed,
    /// `REQUIRES_ZOOM_TO_ALL_PLATE`
    Plates,
}

/// How far the pointer went since the last frame. egui leaves out the first pixels, which tell a drag from a click.
pub(crate) fn drag(r: &eframe::egui::Response) -> eframe::egui::Vec2 {
    let start = r.drag_started().then(|| r.ctx.input(|i| i.pointer.press_origin()));
    match start.flatten().zip(r.interact_pointer_pos()) {
        Some((from, to)) => to - from,
        None => r.drag_delta(),
    }
}

#[derive(Clone)]
pub struct Camera {
    pub target: Vec3,
    pub yaw: f32,
    pub zenith: f32,
    pub perspective: bool,
    pub(super) prevent_auto_type: bool,
    pub zoom: f64,
    /// Where the navigator turns the camera, and the frames that are left.
    pub(super) turning: Option<(Vec3, u8)>,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            yaw: 0.,
            zenith: 45.,
            perspective: true,
            prevent_auto_type: true,
            zoom: 1.,
            turning: None,
        }
    }
}
impl Camera {
    // Geometric picking fixtures use the canonical projection of each view.
    #[cfg(test)]
    pub fn view(&mut self, name: &str) {
        let mut desktop = Desktop::default();
        desktop.config.settings["app"]["auto_perspective"] = true.into();
        self.select_view(name, &mut desktop);
    }
    pub fn select_view(&mut self, name: &str, desktop: &mut Desktop) {
        self.turning = None;
        (self.yaw, self.zenith) = match name {
            "view_top" => (0., 0.),
            "view_bottom" => (0., 180.),
            "view_left" => (90., 90.),
            "view_right" => (-90., 90.),
            "view_front" => (0., 90.),
            "view_rear" => (180., 90.),
            "view_plate" => (0., 45.),
            // The Design tab's own iso view: a true isometric from the front-right corner.
            "view_cad_iso" => (-45., 54.73561),
            _ => (45., 45.),
        };
        self.auto_type(self.zenith == 45. || name == "view_cad_iso", desktop);
    }
    /// Looks from one of the 26 pieces of the navigator's cube, after `step_turn` has moved the camera there.
    pub(crate) fn turn_to(&mut self, piece: Vec3, desktop: &mut Desktop) {
        self.turning = Some((piece.normalize(), 40));
        self.auto_type(piece.abs().element_sum() > 1., desktop);
    }
    pub(crate) fn turn_by(&mut self, pixels: eframe::egui::Vec2, desktop: &mut Desktop) {
        self.turning = None;
        let angle = pixels * 0.01_f32.to_degrees();
        self.yaw += angle.x;
        self.zenith = (self.zenith - angle.y).clamp(0., 180.);
        self.auto_type(true, desktop);
    }
    /// One frame of the way to the chosen view. False if there is nothing to do.
    pub(crate) fn step_turn(&mut self) -> bool {
        let Some((goal, left)) = self.turning else { return false };
        let eye = self.rotation().transpose().transform_vector3(Vec3::Z);
        let next = if left > 1 { eye.lerp(goal, 0.2).normalize_or(goal) } else { goal };
        self.zenith = next.z.clamp(-1., 1.).acos().to_degrees();
        let upright = goal.truncate() == Vec2::ZERO;
        self.yaw = if upright { 0. } else { (-next.x).atan2(-next.y).to_degrees() };
        self.turning = (left > 1).then_some((goal, left - 1));
        true
    }
    /// `PartPlateList::select_plate_view`: from the usual side, with the zoom that it has.
    pub fn look_at_plate(&mut self, scene: &crate::scene::Scene, desktop: &mut Desktop) {
        self.target = Vec3::from_array(scene.center().map(|x| x as f32));
        self.select_view("view_plate", desktop);
    }
    pub fn set_type(&mut self, perspective: bool, desktop: &mut Desktop) {
        if self.perspective != perspective {
            self.perspective = perspective;
            self.prevent_auto_type = true;
            desktop.config.settings["app"]["use_perspective_camera"] = perspective.into();
            desktop.dirty = true;
        }
    }
    // A manual projection survives orbiting until the next axial view.
    fn auto_type(&mut self, perspective: bool, desktop: &mut Desktop) {
        if desktop.flag("auto_perspective") && (!perspective || !self.prevent_auto_type) {
            self.set_type(perspective, desktop);
            self.prevent_auto_type = false;
        }
    }
    pub fn wheel(&mut self, steps: f64, min: f64) {
        self.zoom = (self.zoom / (1. - steps.clamp(-4., 4.) * 0.1)).max(min).min(250.);
    }
    pub fn navigate(
        &mut self,
        ui: &eframe::egui::Ui,
        r: &eframe::egui::Response,
        scene: &crate::scene::Scene,
        reset: &mut bool,
        previous_size: &mut Option<Vec2>,
        desktop: &mut Desktop,
    ) {
        let size = Vec2::new(r.rect.width(), r.rect.height());
        if std::mem::take(reset) {
            self.fit(Fit::Bed, size, scene);
        }
        *previous_size = Some(size);
        self.drag(r, desktop);
        let min = 0.2 * self.bed_zoom(size, scene);
        self.scroll(ui, r, min, desktop);
    }
    pub fn bed_zoom(&self, size: Vec2, scene: &crate::scene::Scene) -> f64 {
        let [w, h, _] = scene.plates.size;
        self.fit_box(size, Vec3::new(w as f32, h as f32, 0.), BED_FIT_MARGIN)
    }
    pub fn fit(&mut self, what: Fit, size: Vec2, scene: &crate::scene::Scene) {
        if what == Fit::Bed {
            self.zoom = self.bed_zoom(size, scene);
            self.target = Vec3::from_array(scene.center().map(|x| x as f32));
            return;
        }
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for plate in 0..scene.plates.plates.len() {
            let [[x0, y0], [x1, y1]] = scene.plate_box(plate).map(|p| p.map(|v| v as f32));
            // `PartPlate::calc_bounding_boxes` counts the grabber in front of the plate.
            low = low.min(Vec3::new(x0, y0 - 2. * 0.03 * (y1 - y0), 0.));
            high = high.max(Vec3::new(x1, y1, 0.));
        }
        self.show_box((low + high) / 2., high - low, size);
    }
    /// `GLCanvas3D::_zoom_to_box`
    pub fn show_box(&mut self, center: Vec3, span: Vec3, size: Vec2) {
        self.target = center;
        self.zoom = self.fit_box(size, span, BOX_FIT_MARGIN);
    }
    /// Orbits or pans with the action that Preferences gives to the held button.
    pub fn drag(&mut self, r: &eframe::egui::Response, desktop: &mut Desktop) {
        use eframe::egui::PointerButton;
        let d = drag(r);
        let action = if r.dragged_by(PointerButton::Primary) {
            desktop.number("left_mouse_drag_action", 2)
        } else if r.dragged_by(PointerButton::Middle) {
            desktop.number("middle_mouse_drag_action", 1)
        } else {
            desktop.number("right_mouse_drag_action", 1)
        };
        if r.dragged() && action == 2 {
            self.turning = None;
            self.auto_type(true, desktop);
            let speed = desktop.text("camera_orbit_mult").parse::<f32>().unwrap_or(1.) * 0.5;
            self.yaw += d.x * speed;
            self.zenith += d.y * speed;
            if !desktop.flag("use_free_camera") {
                self.zenith = self.zenith.clamp(0., 180.);
            }
        } else if r.dragged() && action == 1 {
            self.pan(d.x, d.y);
        }
    }
    pub fn scroll(
        &mut self,
        ui: &eframe::egui::Ui,
        r: &eframe::egui::Response,
        min: f64,
        desktop: &crate::desktop::Desktop,
    ) {
        if !r.hovered() {
            return;
        }
        let center = r.rect.center();
        let offset = match r.hover_pos() {
            Some(pos) if desktop.flag("zoom_to_mouse") => pos - center,
            _ => eframe::egui::Vec2::ZERO,
        };
        let notch = if desktop.flag("reverse_mouse_wheel_zoom") { -40. } else { 40. };
        self.wheel_at(ui.input(|i| i.raw_scroll_delta.y) as f64 / notch, min, Vec2::new(offset.x, offset.y));
    }
    /// Where the middle of the view meets the bed.
    pub fn middle(&self) -> Option<Vec3> {
        let dir = self.rotation().transpose().transform_vector3(Vec3::Z);
        (dir.z.abs() >= 1e-4).then(|| self.target - dir * (self.target.z / dir.z))
    }
    pub fn rotation(&self) -> Mat4 {
        Mat4::from_rotation_x(-self.zenith.to_radians()) * Mat4::from_rotation_z(self.yaw.to_radians())
    }
    pub fn pan(&mut self, x: f32, y: f32) {
        self.target += self.rotation().transpose().transform_vector3(Vec3::new(-x, y, 0.)) / self.zoom as f32;
    }
    pub fn matrix(&self, size: Vec2) -> Mat4 {
        let s = 2. * self.zoom as f32 / size;
        let projection = Mat4::from_cols(
            Vec4::X * s.x,
            Vec4::Y * s.y,
            if self.perspective { Vec4::new(0., 0., -0.001, -0.001) } else { Vec4::new(0., 0., -0.0005, 0.) },
            Vec4::new(0., 0., 0.5, 1.),
        );
        projection * self.rotation() * Mat4::from_translation(-self.target)
    }
}
impl Camera {
    /// Camera::calc_zoom_to_bounding_box_factor, evaluated in camera space.
    pub fn fit_box(&self, viewport: Vec2, span: Vec3, margin: f32) -> f64 {
        let r = self.rotation();
        let projected = r.x_axis.truncate().truncate().abs() * span.x
            + r.y_axis.truncate().truncate().abs() * span.y
            + r.z_axis.truncate().truncate().abs() * span.z;
        (viewport / (projected * margin)).min_element() as f64
    }
    pub fn step(&self, direction: Vec3, slow: bool, camera_space: bool) -> [f64; 3] {
        let d = if camera_space { self.rotation().transpose().transform_vector3(direction) } else { direction };
        let multiplier = if slow { 1. } else { 10. };
        [d.x as f64 * multiplier, d.y as f64 * multiplier, 0.]
    }
    pub fn wheel_at(&mut self, steps: f64, min: f64, offset: Vec2) {
        let old = self.zoom;
        self.wheel(steps, min);
        let delta = offset * ((self.zoom / old - 1.) as f32);
        self.pan(-delta.x, -delta.y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orthogonal_views_and_cursor_anchor() {
        let mut c = Camera::default();
        let size = Vec2::new(800., 600.);
        for (view, eye) in [
            ("view_front", -Vec3::Y),
            ("view_rear", Vec3::Y),
            ("view_left", -Vec3::X),
            ("view_right", Vec3::X),
            ("view_top", Vec3::Z),
            ("view_bottom", -Vec3::Z),
        ] {
            c.view(view);
            assert!(c.rotation().transform_vector3(eye).abs_diff_eq(Vec3::Z, 1e-5));
        }
        c.view("view_top");
        let point = Vec3::new(50., -80., 0.);
        let old = c.matrix(size).project_point3(point);
        c.wheel_at(2., 0.2, Vec2::new(50., 80.));
        assert!(old.abs_diff_eq(c.matrix(size).project_point3(point), 1e-5));
        let span = Vec3::new(100., 200., 20.);
        let zoom = c.fit_box(size, span, 1.025);
        assert!((zoom * 200. * 1.025 - 600.).abs() < 1e-3);
    }
}
