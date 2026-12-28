//! GCode/SpiralVase.cpp
use crate::{Axis::*, EPSILON, GCodeReader};
use orca_config::static_config::PrintConfig;
use std::fmt::Write;

type Point = [f32; 2];
fn distance(a: Point, b: Point) -> f32 {
    let x = f64::from(a[0] - b[0]);
    let y = f64::from(a[1] - b[1]);
    (x * x + y * y).sqrt() as f32
}
fn nearest(p: Point, points: &[Point], limit: f32) -> Option<Point> {
    let mut min = f32::MAX;
    let mut result = None;
    for pair in points.windows(2) {
        let [x, y] = pair[0];
        let dx = pair[1][0] - x;
        let dy = pair[1][1] - y;
        let t = (((p[0] - x) * dx + (p[1] - y) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
        let q = [x + dx * t, y + dy * t];
        let d = distance(p, q);
        if d < min && d < limit {
            min = d;
            result = Some(q);
        }
    }
    result
}
pub struct SpiralVase<'a> {
    config: &'a PrintConfig,
    reader: GCodeReader,
    enabled: bool,
    transition: bool,
    previous: Vec<Point>,
    pub max_xy_smoothing: f32,
}
impl<'a> SpiralVase<'a> {
    pub fn new(config: &'a PrintConfig) -> Self {
        let mut reader = GCodeReader::new(config);
        reader.position[Z as usize] = config.z_offset as f32;
        Self { config, reader, enabled: false, transition: false, previous: Vec::new(), max_xy_smoothing: 0. }
    }
    pub fn enable(&mut self, enabled: bool) {
        self.transition = enabled && !self.enabled;
        self.enabled = enabled;
    }
    pub fn process_layer(&mut self, gcode: &str, last_layer: bool) -> String {
        if !self.enabled {
            self.reader.parse_buffer(gcode, |_, _| {});
            return gcode.to_owned();
        }
        let mut total = 0.;
        let mut height = 0.;
        let mut first_z = None;
        self.reader.clone().parse_buffer(gcode, |r, l| {
            if l.cmd() == "G1" {
                if l.extruding(r) {
                    total += l.dist_xy(r);
                } else if l.has(Z) {
                    height += l.dist(r, Z);
                    first_z.get_or_insert(l.value(Z));
                }
            }
        });
        let z = first_z.unwrap_or(0.) - height;
        let c = self.config;
        let start = self.transition && c.use_relative_e_distances;
        let finish = last_layer && c.use_relative_e_distances;
        let low = c.spiral_starting_flow_ratio as f32;
        let high = c.spiral_finishing_flow_ratio as f32;
        let min = (EPSILON as f32).max(2. * c.resolution as f32);
        let digits = 3 + usize::from(c.high_precision_gcode);
        let mut out = String::with_capacity(gcode.len());
        let mut tail = String::new();
        let mut points = Vec::new();
        let mut last = self.previous.last().copied().unwrap_or_default();
        let mut len = 0.;
        self.reader.parse_buffer(gcode, |r, line| {
            // Modify a copy. Subsequent distances refer to the original G-code.
            let mut l = line.clone();
            if l.cmd() == "G1" {
                let d = l.dist_xy(r);
                let extrude = l.extruding(r);
                if l.retracting(r) || (extrude && d < min) {
                    return;
                }
                if l.has(X) || l.has(Y) {
                    if !extrude || d <= 0. {
                        return;
                    }
                    len += d;
                    let f = len / total;
                    if start {
                        l.set(E, l.value(E) * (low + f * (1. - low)), digits + 2);
                    } else if finish {
                        let mut t = l.clone();
                        t.set(E, l.value(E) * (high + (1. - f) * (1. - high)), digits + 2);
                        writeln!(tail, "{}", t.raw).unwrap();
                    }
                    l.set(Z, z + f * height, digits);
                    if c.spiral_mode_smooth {
                        let p = [l.value(X), l.value(Y)];
                        points.push(p);
                        if let Some(q) = nearest(p, &self.previous, self.max_xy_smoothing) {
                            let target = std::array::from_fn(|i| q[i] * (1. - f) + p[i] * f);
                            let modified = distance(last, target);
                            if modified < min {
                                out.push('\n');
                                return;
                            }
                            l.set(X, target[0], digits);
                            l.set(Y, target[1], digits);
                            l.set(E, l.value(E) * modified / d, digits + 2);
                            last = target;
                        } else {
                            last = p;
                        }
                    }
                    writeln!(out, "{}", l.raw).unwrap();
                    return;
                }
                if l.has(Z) {
                    l.set(Z, z, digits);
                    writeln!(out, "{}", l.raw).unwrap();
                    return;
                }
            }
            writeln!(out, "{}", l.raw).unwrap();
            if finish {
                writeln!(tail, "{}", l.raw).unwrap();
            }
        });
        self.previous = points;
        out += &tail;
        out
    }
}
