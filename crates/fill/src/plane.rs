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
    /// InfillPolylineOutput: the generated grid points scaled by the line distance, with the
    /// corners of the two cornered patterns rounded.
    fn points(
        self,
        raw: Vec<[f64; 2]>,
        smooth_factor: f64,
        resolution: f64,
        distance: f64,
        scale: Scale,
    ) -> Vec<Point> {
        if self != Self::ArchimedeanChords && smooth_factor.is_finite() && smooth_factor > 0. {
            let unit = distance * scale.factor();
            let resolution = (resolution * unit).max(0.005) / unit;
            smooth::rounded(&raw, false, smooth_factor, resolution, 0., |_, _| true, distance)
        } else {
            raw.into_iter()
                .map(|[x, y]| Point::new((x * distance + 0.5).floor() as Coord, (y * distance + 0.5).floor() as Coord))
                .collect()
        }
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
            let mut points = pattern.points(raw, params.smooth_factor, resolution, distance, self.scale);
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

#[cfg(test)]
mod tests {
    //! tests/libslic3r/test_fill_plane_path.cpp
    use super::*;

    const OUTPUT: f64 = 1_000_000.;

    fn generate(pattern: PlanePath, resolution: f64, smooth: f64, max: Coord, distance: f64) -> Vec<Point> {
        let min = if pattern == PlanePath::HilbertCurve { 0 } else { -max };
        let raw = pattern.generate(Point::new(min, min), Point::new(max, max), resolution);
        pattern.points(raw, smooth, resolution, distance, Scale::Standard)
    }
    fn hilbert_path(resolution: f64, smooth: f64) -> Vec<Point> {
        generate(PlanePath::HilbertCurve, resolution, smooth, 7, OUTPUT)
    }
    fn spiral(smooth: f64) -> Vec<Point> {
        generate(PlanePath::OctagramSpiral, 0.005, smooth, 7, OUTPUT)
    }
    fn segments(points: &[Point]) -> Vec<[f64; 2]> {
        points.windows(2).map(|w| [(w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64]).collect()
    }
    /// (sine, cosine) of every turn.
    fn turns(points: &[Point]) -> Vec<(f64, f64)> {
        segments(points)
            .windows(2)
            .map(|w| {
                let (a, b) = (w[0], w[1]);
                let norm = a[0].hypot(a[1]) * b[0].hypot(b[1]);
                ((a[0] * b[1] - a[1] * b[0]) / norm, (a[0] * b[0] + a[1] * b[1]) / norm)
            })
            .collect()
    }
    fn sharpest(points: &[Point]) -> f64 {
        turns(points).iter().fold(1., |m, t| m.min(t.1))
    }
    fn length(points: &[Point]) -> f64 {
        segments(points).iter().map(|s| s[0].hypot(s[1])).sum()
    }
    fn distinct(points: &[Point]) -> bool {
        points.windows(2).all(|w| w[0] != w[1])
    }

    #[test]
    fn the_smoothing_factor_is_a_percentage_defaulting_to_zero() {
        let def = orca_config::defs::PRINT_CONFIG.get("sparse_infill_smooth_factor").unwrap();
        assert_eq!(def.option_type, orca_config::OptionType::Percent);
        assert_eq!((def.min, def.max), (0., 100.));
        let config = orca_config::static_config::PrintRegionConfig::default();
        assert_eq!(config.sparse_infill_smooth_factor, 0.);
    }

    #[test]
    fn hilbert_smoothing_rounds_right_angle_turns() {
        let (sharp, smooth) = (hilbert_path(0.005, 0.), hilbert_path(0.005, 1.));
        assert_eq!((smooth[0], smooth.last()), (sharp[0], sharp.last()));
        assert!(smooth.len() > sharp.len());
        assert!(distinct(&smooth));
        assert!(turns(&smooth).iter().all(|t| t.1 > 0.));
        assert!(turns(&smooth).iter().any(|t| t.0 != 0.));
        let max = 7 * OUTPUT as Coord;
        assert!(smooth.iter().all(|p| (0..=max).contains(&p.x) && (0..=max).contains(&p.y)));
    }

    #[test]
    fn a_smoothed_hilbert_curve_honors_the_resolution() {
        let (coarse, fine) = (hilbert_path(0.1, 1.), hilbert_path(0.001, 1.));
        assert!(fine.len() > coarse.len());
        assert_eq!((fine[0], fine.last()), (coarse[0], coarse.last()));
    }

    #[test]
    fn smoothed_hilbert_corners_turn_evenly_and_ease_into_the_turn() {
        let angles: Vec<_> = turns(&generate(PlanePath::HilbertCurve, 0.0035, 1., 1, OUTPUT))
            .iter()
            .map(|&(sin, cos)| sin.abs().atan2(cos))
            .filter(|&a| a > 1e-6)
            .collect();
        assert!(angles.len() > 2);
        let (low, high) = angles.iter().fold((f64::MAX, 0f64), |(l, h), &a| (l.min(a), h.max(a)));
        assert!((high - low) / high <= 0.02, "{low} {high}");

        // The edges of the first rounded corner of the order 1 curve, between x = 0 and y = 1.
        let distance = 25. * OUTPUT;
        let points = generate(PlanePath::HilbertCurve, 0.0002, 1., 1, distance);
        let y = distance as Coord;
        let edges: Vec<_> = points
            .windows(2)
            .filter(|w| !(w[0].x == 0 && w[1].x == 0))
            .take_while(|w| !(w[0].y == y && w[1].y == y))
            .map(length)
            .collect();
        assert!(edges.len() >= 16);
        assert!(edges[0] / edges[1] > 1.1);
    }

    #[test]
    fn smoothed_hilbert_corners_are_split_no_finer_than_5_microns() {
        assert_eq!(hilbert_path(0.001, 1.), hilbert_path(0.005, 1.));
        assert!(hilbert_path(0.0125, 1.).len() < hilbert_path(0.005, 1.).len());
    }

    #[test]
    fn octagram_smoothing_rounds_the_turns_of_the_spiral() {
        let (sharp, smooth) = (spiral(0.), spiral(1.));
        assert!(smooth.len() > sharp.len());
        assert_eq!((smooth[0], smooth.last()), (sharp[0], sharp.last()));
        assert!(sharpest(&sharp) < -0.7);
        assert!(sharpest(&smooth) > 0.9);
        assert!(distinct(&smooth));
    }

    #[test]
    fn the_smooth_factor_controls_corner_curvature() {
        for path in [spiral, |smooth| hilbert_path(0.005, smooth)] {
            let (sharp, half, full) = (path(0.), path(0.5), path(1.));
            assert_eq!((full[0], full.last()), (half[0], half.last()));
            assert!(length(&full) < length(&half));
            assert!(length(&half) < length(&sharp));
            assert_eq!(path(f64::NAN), sharp);
            assert!(distinct(&full));
        }
    }
}
