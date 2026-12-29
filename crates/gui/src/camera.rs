//! Camera.cpp select_view, set_default_orientation and Camera.hpp update_zoom.
use glam::{Mat4, Vec2, Vec3, Vec4};

pub struct Camera {
    pub target: Vec3,
    pub yaw: f32,
    pub zenith: f32,
    pub perspective: bool,
    pub zoom: f64,
}
impl Default for Camera {
    fn default() -> Self {
        Self { target: Vec3::ZERO, yaw: 45., zenith: 45., perspective: true, zoom: 1. }
    }
}
impl Camera {
    pub fn view(&mut self, name: &str) {
        (self.yaw, self.zenith) = match name {
            "view_top" => (0., 0.),
            "view_bottom" => (0., 180.),
            "view_left" => (90., 90.),
            "view_right" => (-90., 90.),
            "view_front" => (0., 90.),
            "view_rear" => (180., 90.),
            "view_plate" => (0., 45.),
            _ => (45., 45.),
        };
        self.perspective = self.zenith == 45.;
    }
    pub fn wheel(&mut self, steps: f64, min: f64) {
        self.zoom = (self.zoom / (1. - steps.clamp(-4., 4.) * 0.1)).max(min).min(250.);
    }
    fn rotation(&self) -> Mat4 {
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
