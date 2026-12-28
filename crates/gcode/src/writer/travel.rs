//! GCodeWriter.cpp, travel and Z lift state.
use super::*;
use orca_config::{enums::ArcFittingMode, option::get_at};
use orca_geometry::{MultiPoint, Point, Polygon, intersection};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiftType {
    Normal,
    Spiral,
    Slope,
}

fn norm(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

impl GCodeWriter {
    fn physical(&self) -> usize {
        self.current.map_or(0, |i| self.tools.extruder_id(i))
    }
    fn travel_speed(&self, point: Option<[f64; 3]>) -> f64 {
        let i = self.physical();
        let normal = *get_at(&self.config().travel_speed, i);
        let first = match (&self.first_layer_test, point) {
            (Some(test), Some(p)) => test(p),
            _ => self.first_layer,
        };
        if first { get_at(&self.config().initial_layer_travel_speed, i).abs_value(normal) } else { normal }
    }
    fn z_speed(&self, p: Option<[f64; 3]>) -> f64 {
        let speed = *get_at(&self.config().travel_speed_z, self.physical());
        if speed == 0. { self.travel_speed(p) } else { speed }
    }
    fn skip_lift(&self) -> bool {
        !self.position_clear && self.kinematics.suppress_lift_at_unknown_position()
    }
    fn target_lift(&self) -> f64 {
        let i = self.tools.config_index(self.active());
        let c = self.config();
        let above = *get_at(&c.retract_lift_above, i);
        let below = *get_at(&c.retract_lift_below, i);
        if self.position[2] >= above && (self.position[2] <= below || below == 0.) { *get_at(&c.z_hop, i) } else { 0. }
    }
    pub fn lazy_lift(&mut self, kind: LiftType, vase: bool) -> String {
        let target = self.target_lift();
        if self.lifted == 0. && self.pending == 0. && target > 0. {
            if vase {
                if self.skip_lift() {
                    return String::new();
                }
                self.lifted = target;
                return self.move_z(self.position[2] + target, "lift Z");
            }
            self.pending = target;
            self.lift_type = if self.force_normal_lift { LiftType::Normal } else { kind };
        }
        String::new()
    }
    pub fn eager_lift(&mut self, kind: LiftType) -> String {
        let mut target = self.target_lift();
        let mut out = String::new();
        if target > 0. {
            let z = self.position[2] + target;
            if kind == LiftType::Spiral && !self.force_normal_lift && self.position_clear {
                out = self.spiral(z, target, [1., 0.]);
            } else if self.skip_lift() {
                target = 0.;
            } else {
                out = self.move_z(z, "normal lift Z");
            }
        }
        self.lifted = target;
        self.pending = 0.;
        out
    }
    pub fn unlift(&mut self) -> String {
        self.pending = 0.;
        if self.lifted <= 0. {
            return String::new();
        }
        let z = self.position[2] - self.lifted;
        self.lifted = 0.;
        self.move_z(z, "restore layer Z")
    }
    pub fn will_move_z(&self, z: f64) -> bool {
        let current = self.position[2];
        if self.lifted > 0. { z < current - self.lifted || z > current } else { (current - z).abs() >= EPSILON }
    }
    pub fn planned_travel_z(&self, p: [f64; 3], force: bool) -> (f64, f64) {
        let z = self.position[2];
        let dest = if self.pending.abs() > EPSILON {
            if (!self.position_clear || self.position != p) && self.pending + z > p[2] {
                self.pending + z
            } else {
                p[2]
            }
        } else if !force && !self.will_move_z(p[2]) {
            z
        } else {
            p[2]
        };
        (z, dest)
    }
    fn reduce_lift(&mut self, z: f64) {
        self.lifted -= z - (self.position[2] - self.lifted);
        if self.lifted.abs() < EPSILON {
            self.lifted = 0.;
        }
    }
    pub fn travel_to_z(&mut self, z: f64, text: &str, force: bool) -> String {
        if !force && !self.will_move_z(z) {
            self.reduce_lift(z);
            return String::new();
        }
        self.lifted = 0.;
        self.move_z(z, text)
    }
    fn move_z(&mut self, z: f64, text: &str) -> String {
        self.position[2] = z;
        let mut out = String::from("G1");
        let high = self.config().high_precision_gcode;
        if self.kinematics.must_emit_all_axes() {
            self.axes(&mut out, true, high);
        } else {
            emit_axis(&mut out, 'Z', z, 3 + usize::from(high));
        }
        self.feed(&mut out, self.z_speed(Some(self.plate())), text);
        out
    }
    fn feed(&self, out: &mut String, speed: f64, text: &str) {
        emit_axis(out, 'F', speed * 60., 3);
        comment(out, self.note(text));
        out.push('\n');
    }
    pub fn travel_to_xy(&mut self, p: [f64; 2], text: &str) -> String {
        self.position[..2].copy_from_slice(&p);
        self.position_clear = true;
        let mut out = String::from("G1");
        self.axes(&mut out, false, self.high_precision());
        self.feed(&mut out, self.travel_speed(Some(self.plate())), text);
        out
    }
    fn travel_line(&self, out: &mut String, p: [f64; 3], z: bool, speed: f64, text: &str) {
        let p = self.kinematics.to_machine(p);
        let digits = 3 + usize::from(self.config().high_precision_gcode);
        out.push_str("G1");
        emit_axis(out, 'X', p[0], digits);
        emit_axis(out, 'Y', p[1], digits);
        if z || self.kinematics.must_emit_all_axes() {
            emit_axis(out, 'Z', p[2], digits);
        }
        self.feed(out, speed, text);
    }
    pub fn travel_to_xyz(&mut self, p: [f64; 3], text: &str, force: bool) -> String {
        let [x, y, z] = p;
        let mut target = [x - self.offset[0], y - self.offset[1], z];
        let speed = self.travel_speed(Some(target));
        let mapped = self.kinematics.must_emit_all_axes();
        let mut out = String::new();
        if self.pending.abs() > EPSILON {
            target[2] = self.planned_travel_z(p, force).1;
            if target[2] > z {
                self.lifted = target[2] - z;
            }
            self.pending = 0.;
            let [sx, sy, sz] = self.plate();
            let (dx, dy, dz) = (target[0] - sx, target[1] - sy, target[2] - sz);
            let len = norm(dx, dy);
            if dz > 0. && len != 0. {
                match self.lift_type {
                    LiftType::Spiral if self.position_clear => {
                        out = self.spiral(target[2], dz, [-(dy / len), dx / len])
                    }
                    LiftType::Slope if self.position_clear => {
                        let slope = self.tools.travel_slope(self.active());
                        if dz.atan2(len) < slope {
                            let top = [dx / len * dz / slope.tan() + sx, dy / len * dz / slope.tan() + sy, dz + sz];
                            self.travel_line(&mut out, top, true, speed, text);
                        }
                    }
                    LiftType::Normal if !self.skip_lift() => out = self.move_z(target[2], "normal lift Z"),
                    _ => (),
                }
            }
            self.travel_line(&mut out, target, self.position_clear, speed, text);
            if !mapped && !self.position_clear {
                out += &self.move_z(target[2], text);
            }
        } else if !force && !self.will_move_z(z) {
            self.reduce_lift(z);
            return self.travel_to_xy([x, y], "");
        } else {
            let [sx, sy, sz] = self.position;
            let descend =
                self.lifted > EPSILON && z < sz - EPSILON && self.position_clear && norm(x - sx, y - sy) > EPSILON;
            self.lifted = 0.;
            // The final XYZ move ignores the layer flag unless a pointwise test is installed.
            let speed = if self.first_layer_test.is_some() {
                speed
            } else {
                *get_at(&self.config().travel_speed, self.physical())
            };
            if descend || (!mapped && !self.position_clear) {
                self.travel_line(&mut out, [target[0], target[1], sz], false, speed, text);
                self.position = [x, y, sz];
                out += &self.move_z(z, text);
            } else {
                self.travel_line(&mut out, target, true, speed, text);
            }
        }
        self.position = [x, y, target[2]];
        self.position_clear = true;
        out
    }
    fn spiral_fits(&self, center: [f64; 2], radius: f64) -> bool {
        let polygon = |v: &[[f64; 2]]| {
            let mut poly = Polygon::new(v.iter().map(|p| Point::new_scale(self.scale, p[0], p[1])).collect());
            if v.len() >= 3 {
                poly.set_counter_clockwise(true);
            }
            poly
        };
        let mut area = polygon(&self.config().printable_area);
        if let Some(v) = self.config().extruder_printable_area.get(self.physical()).filter(|v| v.len() >= 3) {
            let tool = polygon(v);
            if area.points.len() < 3 {
                area = tool;
            } else {
                let mut best = 0.;
                let clipped = intersection(&tool, &area);
                area = tool;
                for p in clipped {
                    let size = p.area().abs();
                    if size > best {
                        best = size;
                        area = p;
                    }
                }
            }
        }
        if area.points.len() < 3 {
            return true;
        }
        let p = Point::new_scale(self.scale, center[0], center[1]);
        let r = self.scale.scale(radius);
        area.contains(p, true) && area.lines().all(|line| line.distance_to_squared(p) >= r * r)
    }
    fn spiral(&mut self, z: f64, height: f64, dir: [f64; 2]) -> String {
        let r = height / (TAU * self.tools.travel_slope(self.active()).atan());
        let (i, j) = (r * dir[0], r * dir[1]);
        let [x, y, start] = self.plate();
        let (cx, cy) = (x + i, y + j);
        if !self.spiral_fits([cx, cy], r) {
            return self.move_z(z, "normal lift Z");
        }
        if self.kinematics.must_emit_all_axes() {
            return self.move_z(z, "spiral lift Z");
        }
        let speed = self.z_speed(None);
        let digits = 3 + usize::from(self.config().high_precision_gcode);
        let mut out = String::new();
        if self.config().enable_arc_fitting == ArcFittingMode::Disabled {
            let radius = norm(i, j);
            let resolution = self.config().resolution;
            let d = radius - resolution;
            let n = if resolution <= 0. {
                128
            } else if d < EPSILON {
                8
            } else {
                ((TAU / (2. * (d / radius).acos())).ceil() as usize).clamp(8, 128)
            };
            let a0 = (y - cy).atan2(x - cx);
            out.push_str("G1");
            self.feed(&mut out, speed, "spiral lift Z");
            for k in 1..=n {
                let t = k as f64 / n as f64;
                let a = a0 + TAU * t;
                let point = if k == n {
                    [x, y, z]
                } else {
                    [cx + radius * a.cos(), cy + radius * a.sin(), start + (z - start) * t]
                };
                out.push_str("G1");
                for (axis, v) in ['X', 'Y', 'Z'].into_iter().zip(point) {
                    emit_axis(&mut out, axis, v, digits);
                }
                out.push('\n');
            }
        } else {
            out.push_str(if self.full_gcode_comment { "G17 ; XY plane for arc\nG3" } else { "G17\nG3" });
            for (axis, v) in [('Z', z), ('I', i), ('J', j)] {
                emit_axis(&mut out, axis, v, digits);
            }
            out.push_str(" P1 ");
            self.feed(&mut out, speed, "spiral lift Z");
        }
        self.position[2] = z;
        out
    }
}
