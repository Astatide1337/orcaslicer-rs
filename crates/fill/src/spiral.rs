//! FillSpiralInset.cpp, constant-width insets.
use super::*;
use std::f64::consts::PI;

fn corner(loop_: &Polygon) -> usize {
    let pts = &loop_.points;
    let n = pts.len();
    let turn = if loop_.is_counter_clockwise() { 1. } else { -1. };
    let (mut best_right, mut best_wide) = (0.08716, 1.);
    let (mut right, mut wide) = (None, 0);
    for i in 0..n {
        let a = pts[i] - pts[(i + n - 1) % n];
        let b = pts[(i + 1) % n] - pts[i];
        if turn * a.cross(b) <= 0. {
            continue;
        }
        let cos = -a.dot(b) / (a.norm_squared().sqrt() * b.norm_squared().sqrt());
        if cos.abs() < best_right {
            best_right = cos.abs();
            right = Some(i)
        }
        if cos > -0.99985 && cos < best_wide {
            best_wide = cos;
            wide = i
        }
    }
    right.unwrap_or(wide)
}
fn clip_length(path: &Polyline, gap: f64) -> f64 {
    let pts = &path.points;
    let a = pts[0] - pts[pts.len() - 2];
    let b = pts[1] - pts[0];
    let angle = a.cross(b).abs().atan2(a.dot(b));
    if angle > PI / 4. && angle < 2. * PI / 3. { gap / angle.sin() } else { gap }
}

fn spirals(loops: &[Polygon], distance: f64, inward: bool) -> Vec<Polyline> {
    let mut out = vec![];
    let mut spiral = Polyline::default();
    let mut inner: Option<&Polygon> = None;
    // The reference has already moved the region into the offset accumulator.
    // Its empty contour rejects hops longer than the unconditional free hop.
    let reachable = |a: Point, b: Point| a.distance_to(b) <= 1.5 * distance;
    let mut flush = |spiral: &mut Polyline, inner: Option<&Polygon>| {
        if let Some(ring) = inner
            && let Some(&last) = spiral.points.last()
        {
            if let Some(c) = ring.centroid()
                && c != last
                && reachable(last, c)
                && ring.contains(c, true)
                && !offset_polygon(ring, -((0.5 * distance) as f32), Join::MITER).is_empty()
            {
                spiral.points.push(c)
            }
            out.push(std::mem::take(spiral));
        }
    };
    for (i, ring) in loops.iter().enumerate() {
        if !ring.is_valid() {
            continue;
        }
        let mut start = corner(ring);
        if let Some(&last) = spiral.points.last() {
            let j = last.nearest_point_index(&ring.points).unwrap();
            let next = ring.points[j];
            if inner.is_some_and(|p| p.contains(next, true)) && reachable(last, next) {
                start = j
            } else {
                flush(&mut spiral, inner.take())
            }
        }
        let mut path = ring.split_at_index(start).unwrap();
        let gap = if i + 1 == loops.len() { 0.5 * distance } else { distance };
        path.clip_end(clip_length(&path, gap));
        if !path.is_valid() {
            continue;
        }
        let skip = usize::from(spiral.points.last() == path.points.first());
        spiral.points.extend_from_slice(&path.points[skip..]);
        inner = Some(ring);
    }
    flush(&mut spiral, inner);
    if !inward {
        for p in &mut out {
            p.reverse()
        }
        out.reverse()
    }
    out
}
impl Fill {
    pub fn spiral_inset(&mut self, surface: &ExPolygon, params: FillParams) -> Vec<Polyline> {
        let mut out = vec![];
        for region in self.regions(surface) {
            let min = self.scale.scaled(self.spacing);
            let mut step = (min as f32 / params.density) as Coord;
            if min <= 0 || step <= 0 || params.density <= 0. {
                continue;
            }
            if params.density > 0.9999 && !params.dont_adjust {
                step = adjust_solid_spacing(region.extents().size().x, step);
                self.spacing = self.scale.unscaled(step);
            }
            let mut rings = vec![];
            let mut last = vec![region];
            while !last.is_empty() {
                rings.extend(last.paths().map(|p| Polygon::new(p.to_vec())));
                last = offset2_ex(&last, -((step + min / 2) as f32), (min / 2) as f32, Join::MITER);
            }
            out.extend(spirals(
                &union_pt_chained_outside_in(&rings),
                step as f64,
                params.order == SurfaceFillOrder::Inward,
            ));
        }
        out
    }
}
