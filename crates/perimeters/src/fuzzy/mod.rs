//! Feature/FuzzySkin/FuzzySkin.cpp. Keep the caller's generator across paths.
mod regions;
mod split;
pub use regions::FuzzyInput;
pub(crate) use regions::FuzzyLayer;
mod noise;
mod vectors;
use orca_arachne::Junction;
use orca_config::{
    enums::{FuzzySkinMode, FuzzySkinType, NoiseType},
    placeholder::Mt19937,
};
use orca_geometry::{Coord, EPSILON, Point, Scale};
use std::f64::consts::{FRAC_PI_4, TAU};

#[derive(Clone, Copy, PartialEq)]
pub struct FuzzySkin {
    pub kind: FuzzySkinType,
    pub first_layer: bool,
    pub layer: i32,
    pub thickness: Coord,
    pub distance: Coord,
    pub mode: FuzzySkinMode,
    pub noise: NoiseType,
    pub noise_scale: f64,
    pub octaves: i32,
    pub persistence: f64,
    pub ripples: i32,
    pub offset: f64,
    pub layers_between: i32,
    pub scale: Scale,
}
impl FuzzySkin {
    pub fn should_fuzzify(&self, inset: usize, contour: bool) -> bool {
        use FuzzySkinType::*;
        if matches!(self.kind, None | DisabledFuzzy) || (!self.first_layer && self.layer <= 0) {
            return false;
        }
        self.kind == AllWalls || inset == 0 && if contour { self.kind != Hole } else { matches!(self.kind, Hole | All) }
    }
    pub fn polyline(&self, points: &mut Vec<Point>, closed: bool, z: f64, rng: &mut Mt19937) {
        let mut line: Vec<_> = points.iter().map(|&p| Junction { p, width: 0, perimeter_index: 0 }).collect();
        self.apply(&mut line, closed, z, None, rng);
        *points = line.into_iter().map(|j| j.p).collect();
    }
    pub fn extrusion(&self, line: &mut Vec<Junction>, closed: bool, z: f64, height: f64, rng: &mut Mt19937) {
        self.apply(line, closed, z, Some(height), rng)
    }
    fn apply(&self, line: &mut Vec<Junction>, closed: bool, z: f64, height: Option<f64>, rng: &mut Mt19937) {
        let n = line.len();
        if n < 2 || self.distance <= 0 {
            return;
        }
        let mut out = Vec::new();
        let ripple = self.noise == NoiseType::Ripple;
        if ripple {
            if n < 3 {
                return;
            }
            self.ripple(line, height.is_none(), &mut out);
            if out.is_empty() {
                return;
            }
        } else {
            let min = self.distance as f64 * 3. / 4.;
            let range = self.distance as f64 / 2.;
            let floor = self.scale.scale(height.unwrap_or_default() * (1. - FRAC_PI_4) * 1.05);
            let mut left = rng.real(0., 1.) * (min / 2.);
            let mut prev = if height.is_none() && closed { line[n - 1].p } else { line[0].p };
            for &end in line.iter() {
                if height.is_some() && closed && prev == end.p {
                    out.push(end);
                    continue;
                }
                let d = end.p - prev;
                let len = d.norm_squared().sqrt();
                while left < len {
                    let pa = prev + mul(d, left / len);
                    let signal = if self.noise == NoiseType::Classic {
                        rng.real(0., 1.) * 2. - 1.
                    } else {
                        noise::sample(self, [self.scale.unscaled(pa.x), self.scale.unscaled(pa.y), z])
                    };
                    let r = signal * self.thickness as f64;
                    let w = end.width as f64;
                    let rad = (w + r + floor).max(floor);
                    let (disp, width) = match (height, self.mode) {
                        (Some(_), FuzzySkinMode::Combined) => ((rad - w) / 2., rad as Coord),
                        (Some(_), FuzzySkinMode::Extrusion) => (0., rad as Coord),
                        _ => (r, end.width),
                    };
                    out.push(Junction { p: pa + normal(d, len, disp), width, ..end });
                    left += min + rng.real(0., 1.) * range;
                }
                left -= len;
                prev = end.p;
            }
        }
        // Upstream resets the fallback index on every iteration.
        while out.len() < 3 {
            out.push(line[n - 2]);
            if n == 2 {
                break;
            }
        }
        if !ripple && height.is_some() && line[0].p == line[n - 1].p {
            let last = *out.last().unwrap();
            out[0].p = last.p;
            out[0].width = last.width;
        }
        if out.len() >= 3 {
            *line = out
        }
    }
    fn ripple(&self, line: &[Junction], polygon: bool, out: &mut Vec<Junction>) {
        let step = self.scale.unscaled(self.distance);
        if self.ripples <= 0 || step < 1e-6 {
            return;
        }
        let segments = || line.iter().zip(line.iter().cycle().skip(1)).take(line.len() - usize::from(!polygon));
        let perimeter: f64 = segments().map(|(a, b)| a.p.distance_to(b.p) * self.scale.factor()).sum();
        if perimeter < 1e-6 {
            return;
        }
        let anchor = anchor_arc(line, self.scale);
        let shift = if self.layers_between > 0 {
            ((self.layer.max(0) / self.layers_between) as f64 * (self.offset / 100.) * TAU) % TAU
        } else {
            0.
        };
        let mut arc = 0.;
        for (a, b) in segments() {
            let d = b.p - a.p;
            let len = d.norm_squared().sqrt();
            if len < EPSILON {
                continue;
            }
            let mm = len * self.scale.factor();
            let mut s = (arc / step).ceil() * step;
            while s < arc + mm {
                let phase = self.ripples as f64 * TAU * (s - anchor) / perimeter + (TAU + shift);
                let disp = self.scale.scale(phase.sin() * self.scale.unscaled(self.thickness));
                let p = a.p + mul(d, (s - arc) / mm) + normal(d, len, disp);
                out.push(Junction { p, ..*b });
                s += step;
            }
            arc += mm;
        }
    }
}
fn mul(p: Point, t: f64) -> Point {
    Point::new((p.x as f64 * t) as Coord, (p.y as f64 * t) as Coord)
}
fn normal(p: Point, len: f64, t: f64) -> Point {
    Point::new((-(p.y as f64) / len * t) as Coord, (p.x as f64 / len * t) as Coord)
}
fn anchor_arc(line: &[Junction], scale: Scale) -> f64 {
    let points = || line.iter().map(|j| [scale.unscaled(j.p.x), scale.unscaled(j.p.y)]);
    let segments = || points().zip(points().cycle().skip(1));
    let mut anchor = points().min_by(|a, b| a[1].abs().total_cmp(&b[1].abs())).unwrap();
    let mut crossing = false;
    for ([x, y], [u, v]) in segments() {
        if (y <= 0. && v >= 0.) || (y >= 0. && v <= 0.) {
            let t = if (v - y).abs() < 1e-9 { 0. } else { (y / (y - v)).clamp(0., 1.) };
            let at = x + t * (u - x);
            if !crossing || at < anchor[0] {
                anchor = [at, 0.];
                crossing = true
            }
        }
    }
    let (mut best, mut arc, mut result) = (f64::MAX, 0., 0.);
    for ([x, y], [u, v]) in segments() {
        let (a, b) = (u - x, v - y);
        let len = (a * a + b * b).sqrt();
        if len > 1e-9 {
            let t = (((anchor[0] - x) * a + (anchor[1] - y) * b) / (len * len)).clamp(0., 1.);
            let dx = x + a * t - anchor[0];
            let dy = y + b * t - anchor[1];
            let dist = dx * dx + dy * dy;
            if dist < best {
                best = dist;
                result = arc + t * len
            }
        }
        arc += len;
    }
    result
}
