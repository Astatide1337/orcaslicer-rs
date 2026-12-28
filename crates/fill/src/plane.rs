//! FillPlanePath.cpp.
use super::*;
use std::f64::consts::{SQRT_2, TAU};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlanePath {
    HilbertCurve,
    OctagramSpiral,
    ArchimedeanChords,
}

#[derive(Clone, Copy)]
pub enum PlaneBounds {
    Surface,
    Model(BoundingBox),
    Assembly(BoundingBox),
    Sparse(BoundingBox),
}
fn hilbert(n: usize) -> Point {
    const NEXT: [usize; 16] = [4, 0, 0, 12, 0, 4, 4, 8, 12, 8, 8, 4, 8, 12, 12, 0];
    const X: [Coord; 16] = [0, 1, 1, 0, 0, 0, 1, 1, 1, 0, 0, 1, 1, 1, 0, 0];
    const Y: [Coord; 16] = [0, 0, 1, 1, 0, 1, 1, 0, 1, 1, 0, 0, 1, 0, 0, 1];
    let digits = (usize::BITS - n.leading_zeros()).div_ceil(2);
    let mut state = if digits % 2 == 1 { 4 } else { 0 };
    let mut p = Point::new(0, 0);
    for i in (0..digits).rev() {
        state += (n >> (2 * i)) & 3;
        p.x |= X[state] << i;
        p.y |= Y[state] << i;
        state = NEXT[state];
    }
    p
}
impl PlanePath {
    fn generate(self, min: Point, max: Point, res: f64) -> Vec<[f64; 2]> {
        if self == Self::HilbertCurve {
            let span = max - min;
            let size = ((span.x.max(span.y) + 1) as usize).max(2).next_power_of_two();
            return (0..size * size)
                .map(|n| {
                    let p = hilbert(n) + min;
                    [p.x as f64, p.y as f64]
                })
                .collect();
        }
        let limit = max.norm_squared().sqrt() * SQRT_2 + 1.5;
        let mut out = vec![[0., 0.]];
        if self == Self::ArchimedeanChords {
            let mut r = 1.;
            let mut angle = 0.;
            out.push([1., 0.]);
            while r < limit {
                angle += 2. * (1. - res / r).acos();
                r = 1. + (1. / TAU) * angle;
                out.push([r * angle.cos(), r * angle.sin()]);
            }
        } else {
            let mut r = 0.;
            while r < limit {
                r += SQRT_2;
                let x = r / SQRT_2;
                let b = r + x;
                out.extend([
                    [r, 0.],
                    [b, x],
                    [x, x],
                    [x, b],
                    [0., r],
                    [-x, b],
                    [-x, x],
                    [-b, x],
                    [-r, 0.],
                    [-b, -x],
                    [-x, -x],
                    [-x, -b],
                    [0., -r],
                    [x, -b],
                    [x, -x],
                    [b + SQRT_2, -x],
                ]);
            }
        }
        out
    }
}

fn clip_run(points: Vec<Point>, bb: BoundingBox) -> Vec<Point> {
    let sides = |p: Point| {
        u8::from(p.x < bb.min.x)
            + 2 * u8::from(p.x > bb.max.x)
            + 4 * u8::from(p.y > bb.max.y)
            + 8 * u8::from(p.y < bb.min.y)
    };
    let mut out = Vec::with_capacity(points.len());
    for p in points {
        if let [.., a, b] = out.as_slice()
            && sides(*a) & sides(*b) & sides(p) != 0
        {
            out.pop();
        }
        out.push(p)
    }
    out
}

impl Fill {
    /// A model box aligns sparse infill. Surface patterns use each region's own box.
    pub fn plane_path(
        &self,
        surface: &ExPolygon,
        params: FillParams,
        pattern: PlanePath,
        angle: f32,
        model: Option<BoundingBox>,
    ) -> Vec<Polyline> {
        self.plane_path_centered(
            surface,
            params,
            pattern,
            angle,
            model.map_or(PlaneBounds::Surface, PlaneBounds::Sparse),
            false,
        )
    }
    pub fn plane_path_centered(
        &self,
        surface: &ExPolygon,
        params: FillParams,
        pattern: PlanePath,
        angle: f32,
        bounds: PlaneBounds,
        calibration: bool,
    ) -> Vec<Polyline> {
        let angle = (angle + std::f32::consts::FRAC_PI_2) as f64;
        let mut out = vec![];
        let distance = self.scale.scale(self.spacing) * params.multiline as f64 / params.density as f64;
        let resolution = self.scale.scale(params.resolution) / distance;
        if !distance.is_finite() || distance <= 0. || resolution <= 0. {
            return out;
        }
        for mut region in self.regions(surface) {
            region.rotate(-angle, Point::new(0, 0));
            let mut snug = region.extents();
            snug.offset(self.scale.scaled_epsilon());
            snug.offset(self.scale.scale(self.spacing) * params.multiline as f64);
            let mut bb = match bounds {
                PlaneBounds::Surface => snug,
                PlaneBounds::Sparse(b) | PlaneBounds::Model(b) => b.rotated(-angle, None),
                PlaneBounds::Assembly(mut b) => {
                    let center = b.center();
                    b.translate(-center);
                    b.merge(Point::new(b.min.y, b.min.x));
                    b.merge(Point::new(b.max.y, b.max.x));
                    b = b.scaled(std::f64::consts::SQRT_2);
                    b.translate(center);
                    b
                }
            };
            let shift = if pattern == PlanePath::HilbertCurve { bb.min } else { bb.center() };
            region.translate(-shift);
            bb.translate(-shift);
            snug.translate(-shift);
            let grid =
                |p: Point| Point::new((p.x as f64 / distance).ceil() as Coord, (p.y as f64 / distance).ceil() as Coord);
            let raw = pattern.generate(grid(bb.min), grid(bb.max), resolution);
            let mut points = if pattern != PlanePath::ArchimedeanChords
                && params.smooth_factor.is_finite()
                && params.smooth_factor > 0.
            {
                let unit = distance * self.scale.factor();
                smooth::rounded(
                    &raw,
                    false,
                    params.smooth_factor,
                    (resolution * unit).max(0.005) / unit,
                    0.,
                    |_, _| true,
                    distance,
                )
            } else {
                raw.into_iter()
                    .map(|[x, y]| {
                        Point::new((x * distance + 0.5).floor() as Coord, (y * distance + 0.5).floor() as Coord)
                    })
                    .collect()
            };
            if matches!(bounds, PlaneBounds::Sparse(_)) {
                points = clip_run(points, snug)
            }
            let source = Polyline::new(points);
            let mut paths = vec![source.clone()];
            multiline_fill(&mut paths, params.multiline, self.spacing as f32, self.scale);
            let mut paths = intersection_pl(&paths, &region);
            if params.multiline > 1 {
                join_close_ends(&mut paths, self.scale.scaled_epsilon(), true, self.scale)
            }
            if paths.is_empty() {
                continue;
            }
            if params.anchor_length_max >= 0.05 && params.density <= 0.5 {
                paths = self.connect_infill(paths, &region, params)
            } else if calibration
                && params.order == SurfaceFillOrder::Default
                && pattern == PlanePath::ArchimedeanChords
            {
                let i = paths.iter().enumerate().rev().max_by(|a, b| a.1.length().total_cmp(&b.1.length())).unwrap().0;
                let mut center = paths.remove(i);
                if center.points[0].norm_squared() > center.points.last().unwrap().norm_squared() {
                    center.reverse()
                }
                paths = chain_polylines(paths, None, self.scale);
                paths.push(center);
            } else if params.order != SurfaceFillOrder::Default {
                restore_source_path_order(&source, &mut paths);
                if params.order == SurfaceFillOrder::Inward {
                    paths.reverse();
                    for p in &mut paths {
                        p.reverse()
                    }
                }
            } else {
                paths = chain_polylines(paths, None, self.scale)
            }
            for mut p in paths {
                p.translate(shift);
                p.rotate(angle, Point::new(0, 0));
                out.push(p)
            }
        }
        out
    }
}
