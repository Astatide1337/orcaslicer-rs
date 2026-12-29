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
    pub fn navigate(
        &mut self,
        ui: &eframe::egui::Ui,
        r: &eframe::egui::Response,
        scene: &crate::scene::Scene,
        reset: &mut bool,
        previous_fit: &mut Option<f64>,
        desktop: &crate::desktop::Desktop,
    ) {
        use eframe::egui::PointerButton;
        let rect = r.rect;
        let [w, h, _] = scene.plates.size;
        let fit = 0.7 * (rect.width() as f64 / w).min(rect.height() as f64 / h);
        let cam = self;
        if *reset || r.double_clicked() {
            cam.target = Vec3::from_array(scene.center().map(|x| x as f32));
            cam.zoom = fit;
            *reset = false;
        } else if let Some(previous) = *previous_fit {
            // Preserve the user's zoom relative to the available canvas when
            // translated labels wrap or the sidebar is resized.
            cam.zoom *= fit / previous;
        }
        *previous_fit = Some(fit);
        let d = r.drag_delta();
        let action = if r.dragged_by(PointerButton::Primary) {
            desktop.number("left_mouse_drag_action", 2)
        } else if r.dragged_by(PointerButton::Middle) {
            desktop.number("middle_mouse_drag_action", 1)
        } else {
            desktop.number("right_mouse_drag_action", 1)
        };
        if r.dragged() && action == 2 {
            let speed = desktop.text("camera_orbit_mult").parse::<f32>().unwrap_or(1.) * 0.5;
            cam.yaw += d.x * speed;
            cam.zenith += d.y * speed;
            if !desktop.flag("use_free_camera") {
                cam.zenith = cam.zenith.clamp(0., 180.);
            }
        } else if r.dragged() && action == 1 {
            cam.pan(d.x, d.y);
        }
        if r.hovered() {
            let old = cam.zoom;
            cam.wheel(
                ui.input(|i| i.raw_scroll_delta.y) as f64
                    / if desktop.flag("reverse_mouse_wheel_zoom") { -40. } else { 40. },
                0.2 * fit,
            );
            if desktop.flag("zoom_to_mouse")
                && old != cam.zoom
                && let Some(cursor) = r.hover_pos()
            {
                let offset = cursor - rect.center();
                let factor = 1. - (cam.zoom / old) as f32;
                cam.pan(offset.x * factor, offset.y * factor);
            }
        }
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
