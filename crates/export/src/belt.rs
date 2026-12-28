//! Belt distances in the centered slicing frame, before machine kinematics.
use crate::exporter::Exporter;
use orca_geometry::{Coord, EPSILON, Point3, Polyline3, Scale};
use orca_slicer::slicing::BeltAxis;
use orca_toolpath::{ExtrusionPath, ExtrusionRole};

#[derive(Clone, Copy)]
pub(crate) struct Floor {
    axis: usize,
    shear: f64,
    shift: f64,
    first: f64,
    scale: Scale,
    z: f64,
}
impl Floor {
    fn height(self, path: &ExtrusionPath, p: Point3) -> f64 {
        if path.role == ExtrusionRole::Brim {
            return 0.;
        }
        let z = self.z + if path.z_contoured { self.scale.unscaled(p.z) } else { 0. };
        self.distance(self.scale.unscaled([p.x, p.y][self.axis]), z, path.width)
    }
    fn distance(self, u: f64, z: f64, width: f32) -> f64 {
        z - (self.shear * u + self.shift) - 0.5 * f64::from(width) * self.shear.abs()
    }
    fn index(self, h: f64) -> i32 {
        (h.max(0.) / self.first).floor() as i32
    }
    pub fn layer(self, path: &ExtrusionPath) -> i32 {
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for &p in &path.polyline.points {
            let h = self.height(path, p);
            lo = lo.min(h);
            hi = hi.max(h);
        }
        if hi <= self.first + EPSILON { 0 } else { self.index((lo + hi) * 0.5).max(1) }
    }
    pub fn split(self, path: &ExtrusionPath, last: i32) -> Vec<(ExtrusionPath, Vec<f64>)> {
        let band = |h| if h <= self.first + EPSILON { 0 } else { self.index(h).clamp(1, last.max(1)) };
        let mut pieces = vec![];
        let mut points = vec![path.polyline.points[0]];
        let mut lengths = vec![];
        let mut finish = |points: &mut Vec<Point3>, lengths: &mut Vec<f64>| {
            if points.len() > 1 {
                let mut part = path.clone();
                part.polyline = Polyline3::new(std::mem::take(points));
                pieces.push((part, std::mem::take(lengths)));
            }
        };
        for line in path.polyline.lines() {
            let (a, b) = (line.a, line.b);
            let (ha, hb) = (self.height(path, a), self.height(path, b));
            let (mut k, end) = (band(ha), band(hb));
            let length = line.length() * self.scale.factor();
            while k != end {
                let next = k + (end - k).signum();
                let edge = f64::from(k.max(next)) * self.first;
                let t = ((edge - ha) / (hb - ha)).clamp(0., 1.);
                let cut = |x: Coord, y: Coord| (x as f64 + t * (y - x) as f64).round() as Coord;
                let p = Point3::new(cut(a.x, b.x), cut(a.y, b.y), cut(a.z, b.z));
                if points.last() != Some(&p) {
                    points.push(p);
                    lengths.push(length);
                }
                finish(&mut points, &mut lengths);
                points.clear();
                points.push(p);
                k = next;
            }
            if points.last() != Some(&b) {
                points.push(b);
                lengths.push(length);
            }
        }
        finish(&mut points, &mut lengths);
        pieces
    }
}
impl Exporter<'_> {
    pub(crate) fn floor(&self) -> Option<Floor> {
        if !self.c.belt_printer {
            return None;
        }
        let l = self.current?;
        let s = &self.print.objects[l.object].slicing;
        (s.belt_floor_shear_factor.abs() > EPSILON).then_some(Floor {
            axis: usize::from(s.belt_floor_from_axis == BeltAxis::Y),
            shear: s.belt_floor_shear_factor,
            shift: s.belt_floor_z_shift,
            first: self.c.initial_layer_print_height,
            scale: self.scale,
            z: l.print_z,
        })
    }
    pub(crate) fn belt_travel(&mut self, path: &ExtrusionPath) {
        let Some(f) = self.floor() else { return };
        let i = f.axis;
        let offset = self.origin[i]
            - self.writer.offset[i]
            - orca_config::option::get_at(&self.c.extruder_offset, self.tool())[i];
        let width = path.width;
        let brim = path.role == ExtrusionRole::Brim;
        self.writer.first_layer_test =
            Some(Box::new(move |p| brim || f.distance(p[i] - offset, p[2], width) <= f.first + EPSILON));
    }
    pub(crate) fn belt_tag(&mut self, out: &mut String, path: &ExtrusionPath, p: Point3) {
        if !self.c.belt_printer || !self.cooling_markers {
            return;
        }
        let layer = self.floor().map_or_else(|| self.layer_id(), |f| f.index(f.height(path, p)));
        let active = layer < *orca_config::option::get_at(&self.c.close_fan_the_first_x_layers, self.fi());
        if self.state.belt_in_band != active {
            self.state.belt_in_band = active;
            out.push_str(if active { ";_BELT_BAND_START\n" } else { ";_BELT_BAND_END\n" });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_boundary_rounds_both_signs_away_from_zero() {
        let scale = Scale::Standard;
        let floor = Floor { axis: 1, shear: 1., shift: 0., first: 0.25, scale, z: 0.625 };
        for sign in [-1, 1] {
            let a = Point3::new(0, 0, 0);
            let b = Point3::new(sign * 3, scale.scaled(0.5), 0);
            let path = ExtrusionPath::new(Polyline3::new(vec![a, b]), ExtrusionRole::SupportMaterial, 0.1, 0.25, 0.25);
            let parts = floor.split(&path, 1);
            assert_eq!(parts.len(), 2);
            assert_eq!(parts[0].0.polyline.points[1], Point3::new(sign * 2, scale.scaled(0.25), 0));
        }
    }

    #[test]
    fn crossing_the_belt_changes_speed_without_shortening_the_input_line() {
        let scale = Scale::Standard;
        let floor = Floor { axis: 1, shear: 1., shift: 10., first: 0.25, scale, z: 11. };
        let a = Point3::new(0, 0, 0);
        let b = Point3::new(0, scale.scaled(1.), 0);
        for (from, to, expected) in [(a, b, [3, 2, 1, 0]), (b, a, [0, 1, 2, 3])] {
            let path =
                ExtrusionPath::new(Polyline3::new(vec![from, to]), ExtrusionRole::ExternalPerimeter, 0.1, 0.25, 0.25);
            let parts = floor.split(&path, 3);
            assert_eq!(parts.iter().map(|(p, _)| floor.layer(p)).collect::<Vec<_>>(), expected);
            assert!(parts.iter().all(|(_, lengths)| lengths == &[1.]));
            assert_eq!(parts[0].0.polyline.points[0], from);
            assert_eq!(parts[3].0.polyline.points[1], to);
            for pair in parts.windows(2) {
                assert_eq!(pair[0].0.polyline.points[1], pair[1].0.polyline.points[0]);
            }
        }
    }
}
