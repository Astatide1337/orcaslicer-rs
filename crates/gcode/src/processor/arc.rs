use super::*;
use orca_config::enums::GCodeFlavor::MarlinFirmware;
use std::f64::consts::TAU;
fn center(start: [f64; 4], end: [f64; 4], r: f32, cw: bool) -> [f32; 2] {
    let [x, y, ..] = start.map(|x| x as f32);
    let [u, v, ..] = end.map(|x| x as f32);
    let dx = u - x;
    let dy = v - y;
    let t = (r * r / (dx * dx + dy * dy) - 0.25).max(0.).sqrt();
    let sign = if (r > 0.) != cw { 1. } else { -1. };
    [
        ((0.5 * (x + u) - sign * dy * t) as f64 - start[0]) as f32,
        ((0.5 * (y + v) + sign * dx * t) as f64 - start[1]) as f32,
    ]
}
fn steps(radius: f64, angle: f64) -> usize {
    let d = radius - 0.0125;
    if d < EPSILON {
        if angle < PI || radius * (1. + (PI - 0.5 * angle).cos()) < 0.0125 { 1 } else { 2 }
    } else {
        (angle / (2. * (d / radius).acos())).ceil() as usize
    }
}
impl GCodeProcessor {
    pub(super) fn arc(&mut self, line: &GCodeLine<'_>, cw: bool) {
        let start = self.pos.start;
        let mut end = start;
        for (i, &a) in AXES[..4].iter().enumerate() {
            if line.has(a) {
                end[i] = self.pos.absolute(i, line.precise_value(a));
            }
        }
        let rel = if line.axis_pos('R').is_some() {
            let Some(r) = line.has_value('R').filter(|r| *r != 0.) else { return };
            center(start, end, r, cw)
        } else {
            if !line.has(Axis::I) && !line.has(Axis::J) {
                return;
            }
            [line.has_value('I').unwrap_or(0.), line.has_value('J').unwrap_or(0.)]
        };
        let [i, j] = rel.map(|v| v * self.pos.scale());
        let cx = start[0] + i as f64;
        let cy = start[1] + j as f64;
        let x = start[0] - cx;
        let y = start[1] - cy;
        let u = end[0] - cx;
        let v = end[1] - cy;
        let radius = (x * x + y * y).sqrt();
        let dz = end[2] - start[2];
        let angle = if (end[0] - start[0]).abs() < EPSILON && (end[1] - start[1]).abs() < EPSILON {
            TAU
        } else {
            let mut a = (x * v - y * u).atan2(x * u + y * v);
            if a < 0. {
                a += TAU;
            }
            if cw {
                a -= TAU;
            }
            a
        };
        if ((angle * radius).powi(2) + dz * dz).sqrt() < 0.001 {
            return;
        }
        let feed = line.has(Axis::F).then(|| line.value(Axis::F) * (1. / 60.));
        let de = (end[3] - start[3]) as f32;
        let marlin = self.config.gcode_flavor == MarlinFirmware;
        let segments = if marlin {
            let r = (i * i + j * j).sqrt();
            let length = (8. * r * 0.02).sqrt().min(feed.unwrap_or(self.current.feedrate) * (1. / 50.)).clamp(0.1, 2.);
            (((r as f64 * angle.abs()) as f32 / length + 0.8) as usize).max(1)
        } else {
            steps(radius, angle.abs())
        };
        let tangent = |x: f64, y: f64| {
            let [x, y] = if cw { [y as f32, -x as f32] } else { [-y as f32, x as f32] };
            let n = (x * x + y * y).sqrt();
            if n > 0. { [x / n, y / n, 0.] } else { [0.; 3] }
        };
        let smooth = self.bbl && self.config.gcode_flavor != Klipper;
        let inv = 1. / segments as f64;
        let inv_f = 1. / segments as f32;
        let theta = angle * inv;
        let theta_f = angle as f32 * inv_f;
        let (sin_f, cos_f) = theta_f.sin_cos();
        let cos = 1. - 0.5 * (theta * theta);
        let sin = theta - theta * theta * theta / 6.;
        let mut prev = start;
        let mut target = start;
        let (mut rx, mut ry) = (x, y);
        let (mut a, mut b) = (-i, -j);
        for n in 1..=segments.max(1) {
            let last = n >= segments;
            if last {
                target = end;
            } else if marlin {
                if n % 25 == 0 {
                    let (s, c) = (n as f32 * theta_f).sin_cos();
                    a = -i * c + j * s;
                    b = -i * s - j * c;
                } else {
                    (a, b) = (a * cos_f - b * sin_f, a * sin_f + b * cos_f);
                }
                target[0] = cx + a as f64;
                target[1] = cy + b as f64;
                target[2] += (dz * inv_f as f64) as f32 as f64;
                target[3] += (de * inv_f) as f64;
            } else {
                // The non-Marlin counter is post-decremented and only Y rounds to float.
                if n % 26 == 0 {
                    let (s, c) = (n as f64 * theta).sin_cos();
                    rx = -(i as f64) * c + j as f64 * s;
                    ry = -(i as f64) * s - j as f64 * c;
                } else {
                    (rx, ry) = (rx * cos - ry * sin, (rx * sin + ry * cos) as f32 as f64);
                }
                target[0] = cx + rx;
                target[1] = cy + ry;
                target[2] += dz * inv;
                target[3] += de as f64 * inv;
            }
            self.pos.start = self.pos.end;
            let axes = std::array::from_fn(|k| {
                if k == 2 && dz == 0. || k == 3 && !line.has(Axis::E) {
                    return None;
                }
                let mut val = target[k];
                if self.pos.relative || k == 3 && self.pos.relative_e {
                    val -= prev[k];
                }
                Some(val / self.pos.scale() as f64)
            });
            let rate = if n == 1 && segments > 0 { feed.map(|x| x as f64 / (1f32 / 60.) as f64) } else { None };
            let chord = smooth.then(|| ArcChord {
                radius: radius as f32,
                start: (n == 1).then(|| tangent(x, y)),
                end: last.then(|| tangent(u, v)),
            });
            self.linear(axes, rate, Some(segments.saturating_sub(n) as u32), chord);
            prev = target;
        }
        if !self.pos.relative {
            for (i, &axis) in AXES[..3].iter().enumerate() {
                if line.has(axis) {
                    self.pos.known[i] = self.pos.origin_known[i];
                }
            }
        }
    }
}
