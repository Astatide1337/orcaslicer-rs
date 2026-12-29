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
