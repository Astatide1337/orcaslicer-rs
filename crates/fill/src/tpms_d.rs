//! FillTpmsD.cpp, uniform density.
use super::*;
use std::f64::consts::{PI, TAU};

fn waves(z: f64, factor: f64, tolerance: f64, w: f64, h: f64) -> Vec<Polyline> {
    let (s, c) = (z / factor).sin_cos();
    let (a, b) = (s - c, s + c);
    // Follow the continuous root by interchanging x-y and x+y.
    let swap = a.abs() > b.abs();
    let (ratio, min_u, max_u, min_v, max_v) = if swap { (b / a, 0., w + h, -h, w) } else { (a / b, -h, w, 0., w + h) };
    let v = |u: f64| (ratio * u.cos()).acos();
    let mut wave: Vec<_> = (0..=16)
        .map(|i| {
            let u = min_u + TAU * i as f64 / 16.;
            (u, v(u))
        })
        .collect();
    let mut i = 0;
    while i + 1 < wave.len() {
        let (x, y) = wave[i];
        let (u, t) = wave[i + 1];
        let mid = (x + u) / 2.;
        let val = v(mid);
        if (val - (y + t) / 2.).abs() > tolerance { wave.insert(i + 1, (mid, val)) } else { i += 1 }
    }
    let mut i = 1;
    while wave.last().unwrap().0 < max_u {
        let (u, t) = wave[i];
        wave.push((u + TAU, t));
        i += 1;
    }
    let mut paths = vec![];
    let mut shift = (min_v / TAU).floor() * TAU;
    while shift < max_v + TAU {
        for sign in [-1., 1.] {
            paths.push(Polyline::new(
                wave.iter()
                    .map(|&(u, t)| {
                        let v = sign * t + shift;
                        let x = (u + v) / 2.;
                        let y = (v - u) / 2. * if swap { -1. } else { 1. };
                        Point::rounded(x * factor, y * factor)
                    })
                    .collect(),
            ));
        }
        shift += TAU;
    }
    paths
}
impl Fill {
    pub fn tpms_d(&self, surface: &ExPolygon, params: FillParams, angle: f32, z: f64, origin: Point) -> Vec<Polyline> {
        self.tpms_d_regions(self.regions(surface), params, angle, z, origin)
    }
    pub(super) fn tpms_d_regions(
        &self,
        regions: Vec<ExPolygon>,
        params: FillParams,
        angle: f32,
        z: f64,
        origin: Point,
    ) -> Vec<Polyline> {
        let angle = ((angle as f64 - 90. * PI / 360.) as f32) as f64;
        let density = params.density as f64 * 2.1 / params.multiline as f64;
        if density <= 0. {
            return vec![];
        }
        let factor = self.scale.scale(self.spacing) / density;
        let d = factor as Coord;
        if d <= 0 {
            return vec![];
        }
        let grid = (TAU * d as f64).round() as Coord;
        let tolerance = (self.spacing / 2.).min(0.1) / (factor * self.scale.factor());
        let mut out = vec![];
        for mut region in regions {
            region.translate(-origin);
            if angle.abs() >= EPSILON {
                region.rotate(-angle, Point::new(0, 0))
            }
            let mut bounds = region.extents();
            bounds.merge(Point::new(align_to_grid(bounds.min.x, grid, 0), align_to_grid(bounds.min.y, grid, 0)));
            let size = bounds.size();
            let mut paths =
                waves(self.scale.scale(z), factor, tolerance, (size.x / d) as f64 + 1., (size.y / d) as f64 + 1.);
            for p in &mut paths {
                p.translate(bounds.min)
            }
            multiline_fill(&mut paths, params.multiline, self.spacing as f32, self.scale);
            let mut paths = intersection_pl(&paths, &region);
            join_close_ends(&mut paths, self.scale.scaled_epsilon(), true, self.scale);
            paths.retain(|l| l.length() >= self.scale.scale(0.8 * self.spacing));
            if paths.is_empty() {
                continue;
            }
            let paths = if params.anchor_length_max < 0.05 {
                chain_polylines(paths, None, self.scale)
            } else {
                self.connect_infill(paths, &region, params)
            };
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
