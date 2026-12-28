//! FillGyroid.cpp, analytic waves.
use super::*;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

fn period(s: f64, c: f64, vertical: bool, flip: bool, tolerance: f64) -> Vec<(f64, f64)> {
    let wave = |x: f64| {
        let (a, b, res, offset) = if vertical {
            let x = x + (if c < 0. { PI } else { 0. } + PI);
            (x.sin(), -c, s * (x + if flip { PI } else { 0. }).cos(), PI)
        } else {
            let x = x + if s < 0. { PI } else { 0. };
            (x.cos(), -s, c * (x + if flip { 0. } else { PI }).sin(), FRAC_PI_2)
        };
        let r = (a * a + b * b).sqrt();
        (a / r).asin() + (res / r).asin() + offset
    };
    let mut points: Vec<_> = (0..=4)
        .map(|i| {
            let x = FRAC_PI_2 * i as f64;
            (x, wave(x))
        })
        .collect();
    // Distinct x coordinates allow inserting midpoints in order.
    let mut i = 1;
    while i < points.len() {
        let (a, b) = points[i - 1];
        let (u, v) = points[i];
        let x = a + (u - a) / 2.;
        let y = wave(x);
        if ((x - a) * (y - v) - (y - b) * (x - u)).abs() > tolerance * tolerance {
            points.insert(i, (x, y))
        } else {
            i += 1
        }
    }
    points
}

fn waves(z: f64, factor: f64, tolerance: f64, bb: BoundingBox, origin: Point) -> Vec<Polyline> {
    let (s, c) = (z / factor).sin_cos();
    let vertical = s.abs() <= c.abs();
    let bound = if vertical { -PI } else { 0. };
    let relative = |p: Point| {
        let p = p - origin;
        let (x, y) = (p.x as f64 / factor, p.y as f64 / factor);
        if vertical { (y, x) } else { (x, y) }
    };
    let (xmin, ymin) = relative(bb.min);
    let (xmax, ymax) = relative(bb.max);
    let periods = [period(s, c, vertical, !vertical, tolerance), period(s, c, vertical, vertical, tolerance)];
    let (mut low, mut high) = (f64::MAX, f64::MIN);
    for &(_, y) in periods.iter().flatten() {
        low = low.min(y);
        high = high.max(y)
    }
    let mut i = ((ymin - high - bound) / PI).ceil() as i32;
    let mut lines = vec![];
    while bound + i as f64 * PI + low <= ymax {
        let period = &periods[(i & 1) as usize];
        let n = period.len() - 1;
        let mut base = (xmin / TAU).floor() * TAU;
        let mut j = 0;
        while j + 1 < n && base + period[j + 1].0 <= xmin {
            j += 1
        }
        let mut pts = vec![];
        loop {
            let (x, y) = period[j];
            let x = base + x;
            let y = y + (bound + i as f64 * PI);
            let (u, v) = if vertical { (y, x) } else { (x, y) };
            pts.push(origin + Point::new((u * factor) as Coord, (v * factor) as Coord));
            if x >= xmax {
                break;
            }
            j += 1;
            if j == n {
                j = 0;
                base += TAU
            }
        }
        lines.push(Polyline::new(pts));
        i += 1;
    }
    lines
}

impl Fill {
    pub fn gyroid(&self, surface: &ExPolygon, params: FillParams, angle: f32, z: f64, origin: Point) -> Vec<Polyline> {
        self.gyroid_regions(self.regions(surface), params, angle, z, origin)
    }
    pub(super) fn gyroid_regions(
        &self,
        regions: Vec<ExPolygon>,
        params: FillParams,
        angle: f32,
        z: f64,
        origin: Point,
    ) -> Vec<Polyline> {
        let angle = ((angle as f64 - 90. * PI / 360.) as f32) as f64;
        let density = params.density as f64 * 2.44 / params.multiline as f64;
        if density <= 0. {
            return vec![];
        }
        let factor = self.scale.scale(self.spacing) / density;
        let grid = (TAU * (factor as Coord) as f64).round() as Coord;
        if grid <= 0 {
            return vec![];
        }
        let tolerance = (self.spacing / 2.).min(0.2) / (factor * self.scale.factor());
        let shift = (10. * self.scale.scale(self.spacing)) as Coord;
        let mut out = vec![];
        for mut region in regions {
            region.translate(-origin);
            if angle.abs() >= EPSILON {
                region.rotate(-angle, Point::new(0, 0))
            }
            let mut bb = region.extents();
            let base = Point::new(align_to_grid(bb.min.x, grid, 0) - shift, align_to_grid(bb.min.y, grid, 0) - shift);
            bb.offset(self.scale.scale(self.spacing * params.multiline as f64));
            let mut paths = waves(self.scale.scale(z), factor, tolerance, bb, base);
            multiline_fill(&mut paths, params.multiline, self.spacing as f32, self.scale);
            let mut paths = intersection_pl(&paths, &region);
            join_close_ends(&mut paths, self.scale.scaled_epsilon(), true, self.scale);
            paths.retain(|l| l.length() >= self.scale.scale(0.8 * self.spacing));
            paths = self.chain_or_connect(paths, &region, params);
            for mut p in paths {
                if angle.abs() >= EPSILON {
                    p.rotate(angle, Point::new(0, 0))
                }
                p.translate(origin);
                out.push(p)
            }
        }
        out
    }
}
