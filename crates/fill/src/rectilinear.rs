//! Vertical slicing and the shifted sweeps in FillRectilinear.cpp.
mod graph;
mod trapezoid;
use super::*;
use orca_config::enums::InfillPattern::{self, *};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_3};

#[derive(Clone, Copy, Debug)]
pub struct SweepLayer {
    pub pattern: InfillPattern,
    pub angle: f32,
    pub layer: usize,
    pub z: f64,
    pub bounds: BoundingBox,
    pub lattice_angles: [f64; 2],
    pub overhang_angle: f32,
    pub link_max_length: Coord,
    pub horizontal_move: f32,
    pub symmetry_axis: Option<Coord>,
}

#[derive(Clone, Copy)]
struct Hit {
    segment: usize,
    ring: usize,
    p: i64,
    q: i64,
    low: bool,
}
impl Hit {
    fn y(self) -> Coord {
        (self.p + self.p.signum() * (self.q / 2)) / self.q
    }
}
fn slice(rings: &[Polygon], x0: Coord, step: Coord, count: usize) -> Vec<Vec<Hit>> {
    let mut slices = vec![vec![]; count];
    for (ring, r) in rings.iter().enumerate() {
        let pts = &r.points;
        let n = pts.len();
        for i in 0..n {
            let a = pts[(i + n - 1) % n];
            let b = pts[i];
            let dx = b.x - a.x;
            if dx == 0 {
                continue;
            }
            let first = (a.x.min(b.x) - x0 + step - 1).div_euclid(step).max(0) as usize;
            let end = ((a.x.max(b.x) - x0).div_euclid(step) + 1).max(0) as usize;
            for (j, hits) in slices.iter_mut().enumerate().take(end).skip(first) {
                let x = x0 + j as Coord * step;
                let (p, q) = if x == a.x {
                    if (pts[(i + n - 2) % n].x - x) * dx > 0 {
                        continue;
                    }
                    (a.y, 1)
                } else if x == b.x {
                    if (pts[(i + 1) % n].x - x) * dx < 0 {
                        continue;
                    }
                    (b.y, 1)
                } else {
                    let q = dx.abs();
                    ((x - a.x).abs() * (b.y - a.y) + a.y * q, q)
                };
                hits.push(Hit { segment: i, ring, p, q, low: dx > 0 })
            }
        }
    }
    for hits in &mut slices {
        orca_clipper2::libstdcxx_sort::sort_by(hits, |a, b| {
            (a.p as i128 * b.q as i128).cmp(&(b.p as i128 * a.q as i128))
        });
        hits.dedup_by(|next, last| {
            if next.ring != last.ring || next.q != 1 || last.q != 1 {
                return false;
            }
            if next.p == last.p {
                return true;
            }
            if next.low != last.low {
                return false;
            }
            if !next.low {
                *last = *next
            }
            true
        });
    }
    slices
}

impl Fill {
    pub fn rectilinear(&mut self, surface: &ExPolygon, params: FillParams, l: SweepLayer) -> Vec<Polyline> {
        self.sweep(surface, params, l, false)
    }

    /// Layer::generate_sparse_infill_polylines_for_anchoring leaves FillParams::pattern
    /// at Rectilinear. The virtual filler still knows the requested pattern.
    pub fn rectilinear_anchors(&mut self, surface: &ExPolygon, params: FillParams, mut l: SweepLayer) -> Vec<Polyline> {
        if params.multiline > 1 && params.density <= 0.9999 && matches!(l.pattern, ZigZag | CrossZag | LockedZag) {
            l.pattern = Rectilinear
        }
        self.sweep(surface, params, l, true)
    }
    fn sweep(&mut self, surface: &ExPolygon, mut params: FillParams, l: SweepLayer, anchors: bool) -> Vec<Polyline> {
        let s = self.scale;
        let width = s.scale(self.spacing) as Coord;
        let m = params.multiline;
        if matches!(l.pattern, ZigZag | CrossZag | LockedZag | Monotonic | MonotonicLine)
            || (matches!(l.pattern, Rectilinear | AlignedRectilinear) && (m == 1 || params.density > 0.9999))
        {
            return self.by_lines(surface, params, l, false);
        }
        if m > 1 && matches!(l.pattern, Grid | Triangles | Stars | Cubic) {
            return self.trapezoids(surface, params, l);
        }
        let lateral = matches!(l.pattern, LateralHoneycomb | LateralLattice);
        let sweeps = match l.pattern {
            Grid => vec![(0., 0.), (FRAC_PI_2, 0.)],
            Triangles | Stars | Cubic => {
                let d = if l.pattern == Cubic { (std::f64::consts::FRAC_1_SQRT_2 * l.z) as f32 } else { 0. };
                let last =
                    if l.pattern == Stars { (1.5 * self.spacing * m as f64 / params.density as f64) as f32 } else { d };
                vec![(0., d), (FRAC_PI_3, -d), (2. * FRAC_PI_3, last)]
            }
            QuarterCubic => {
                let period = (s.scale(self.spacing) * m as f64 / params.density as f64) as Coord * 4;
                let half = width * m as Coord / 2;
                let shift = |extra: Coord| {
                    let d = (std::f32::consts::FRAC_1_SQRT_2 as f64 * (s.scale(l.z) + extra as f64)) as Coord % period;
                    s.unscaled(d.min(period - d).min(period / 2 - half).max(half)) as f32
                };
                let a = shift(0);
                let b = shift(period);
                vec![(0., a), (0., -a), (FRAC_PI_2, b), (FRAC_PI_2, -b)]
            }
            LateralLattice => l.lattice_angles.map(|a| (FRAC_PI_2, (a.to_radians().tan() * l.z) as f32)).to_vec(),
            LateralHoneycomb => {
                let half = (2. / 3.) * self.spacing as f32 * m as f32 / params.density;
                let period = 3. * half / l.overhang_angle.to_radians().tan();
                let t = 3. * l.z as f32 / period;
                let i = t as i32;
                let offset = if ((i + 1) / 3) % 2 == 1 { half } else { 0. };
                if (i + 1) % 3 != 0 {
                    params.density *= 0.75;
                    vec![(FRAC_PI_2, offset)]
                } else {
                    params.density *= 1.5;
                    let d = (1. - (t - i as f32)) * half;
                    vec![(FRAC_PI_2, offset - d), (FRAC_PI_2, offset + d)]
                }
            }
            Rectilinear | AlignedRectilinear => vec![(0., 0.)],
            _ => unreachable!(),
        };
        let density = (params.density as f64 / sweeps.len() as f64) as f32;
        let step = (s.scale(self.spacing) * m as f64 / density as f64) as Coord;
        let mut src = surface.clone();
        src.remove_sticks();
        let mut outer =
            offset(&src, s.scale(self.overlap + 0.5 * m as f64 * self.spacing) as f32 as Coord as f32, Join::MITER);
        for r in &mut outer {
            r.remove_sticks();
            r.remove_duplicate_points();
        }
        let mut lines = vec![];
        let margin = width + s.scaled_epsilon() as Coord;
        let base = l.pattern.direction(l.angle, l.layer);
        for (delta, shift) in sweeps {
            let a = (base + delta) as f64;
            let mut rotated = src.contour.clone();
            rotated.rotate(-a, Point::new(0, 0));
            let bb = BoundingBox::from_points(&rotated.points, true);
            let mut rings = outer.clone();
            for r in &mut rings {
                r.rotate(-a, Point::new(0, 0))
            }
            let reference = l.bounds.center().rotated(-a).x - (s.scale(shift as f64) as Coord).rem_euclid(step);
            let x0 = align_to_grid(bb.min.x, step, reference);
            let count = ((bb.max.x - x0 + step - 1) / step) as usize;
            let (sin, cos) = a.sin_cos();
            for (i, hits) in slice(&rings, x0, step, count).into_iter().enumerate() {
                let x = x0 + i as Coord * step;
                if x < bb.min.x + margin || x > bb.max.x - margin {
                    continue;
                }
                for pair in hits.windows(2) {
                    if pair[0].low && !pair[1].low {
                        lines.push(Polyline::new(
                            pair.iter().map(|h| Point::new(x, h.y()).rotated_cs(cos, sin)).collect(),
                        ))
                    }
                }
            }
        }
        multiline_fill(&mut lines, m, self.spacing as f32, s);
        let mut regions = offset_ex(surface, -(s.scale(0.5 * self.spacing) as f32), Join::MITER);
        if regions.is_empty() {
            regions.push(surface.clone())
        }
        let mut lines = intersection_pl(&lines, &regions);
        if lateral && m > 1 && !anchors {
            let tol = (0.75 * width as f64) as Coord;
            let mut midpoints = vec![];
            lines.retain(|line| {
                let p = line.points[0] + *line.points.last().unwrap();
                let mid = Point::new(p.x / 2, p.y / 2);
                if midpoints.iter().any(|&other| mid.distance_to(other) < tol as f64) {
                    return false;
                }
                midpoints.push(mid);
                true
            });
        }
        if m > 1 {
            join_close_ends(&mut lines, s.scaled_epsilon(), true, s)
        }
        let mut lines = self.finish_sweeps(lines, &regions, surface.extents(), params);
        if (lateral || l.pattern == Grid) && l.layer % 2 == 1 {
            for line in &mut lines {
                line.points.reverse()
            }
        }
        lines
    }
}
impl Fill {
    pub fn support_base(&self, surface: &ExPolygon, params: FillParams, angle: f32, center: Point) -> Vec<Polyline> {
        let a = (angle + FRAC_PI_2) as f64;
        let zero = Point::new(0, 0);
        let mut src = surface.clone();
        src.rotate(-a, zero);
        src.remove_sticks();
        let delta = self.scale.scale(self.overlap - 0.5 * self.spacing) as f32 as Coord;
        let mut rings = if delta == 0 {
            src.paths().map(|p| Polygon::new(p.to_vec())).collect()
        } else {
            offset(&src, delta as f32, Join::MITER)
        };
        if rings.is_empty() {
            return vec![];
        }
        for r in &mut rings {
            r.remove_sticks();
            r.remove_duplicate_points();
        }
        let bb = src.extents();
        let step = (self.scale.scale(self.spacing) / params.density as f64) as Coord;
        let x0 = align_to_grid(bb.min.x, step, center.rotated(-a).x);
        let count = ((bb.max.x - x0 + step - 1) / step) as usize;
        let mut lines = vec![];
        for (i, hits) in slice(&rings, x0, step, count).into_iter().enumerate() {
            let x = x0 + i as Coord * step;
            if x < bb.min.x {
                continue;
            }
            for pair in hits.windows(2) {
                if pair[0].low && !pair[1].low {
                    lines.push(Polyline::new(vec![Point::new(x, pair[0].y()), Point::new(x, pair[1].y())]))
                }
            }
        }
        let mut lines = self.connect_support(lines, &rings, params);
        for line in &mut lines {
            let (sin, cos) = (a as f32).sin_cos();
            for p in &mut line.points {
                *p = p.rotated_cs(cos as f64, sin as f64)
            }
        }
        lines
    }
}

/// Align every island to the same grid to keep lightning samples separated.
pub fn sample_grid_pattern(region: &ExPolygon, step: Coord, bounds: BoundingBox) -> Vec<Point> {
    let mut region = region.clone();
    region.remove_sticks();
    let rings: Vec<_> = region.paths().map(|p| Polygon::new(p.to_vec())).collect();
    let count = ((bounds.size().x + step - 1) / step) as usize;
    let mut out = vec![];
    for (i, hits) in slice(&rings, bounds.min.x, step, count).into_iter().enumerate() {
        let x = bounds.min.x + i as Coord * step;
        for pair in hits.chunks_exact(2) {
            let (a, b) = (pair[0].y(), pair[1].y());
            for y in (a - a % step - step..b).step_by(step as usize) {
                if y > a {
                    out.push(Point::new(x, y))
                }
            }
        }
    }
    out
}

/// Pass density and flow groups in the order of their upstream std::map keys.
pub struct LockedRegions<'a> {
    pub densities: &'a [(f32, Vec<ExPolygon>)],
    pub flows: &'a [(Flow, Vec<ExPolygon>)],
}
impl Fill {
    /// Depths are scaled coordinates. Skeleton lines run perpendicular to the skin.
    pub fn locked_zag(
        &mut self,
        surface: &ExPolygon,
        params: FillParams,
        mut l: SweepLayer,
        depths: [f32; 2],
        groups: [LockedRegions<'_>; 2],
    ) -> Vec<(Vec<Polyline>, Flow)> {
        l.pattern = LockedZag;
        let inner = offset_ex(surface, -depths[0], Join::MITER);
        let skin = diff_ex(surface, &inner);
        let mut out = vec![];
        for (k, g) in groups.into_iter().enumerate() {
            let mut lines = vec![];
            let skeleton = k == 0;
            for (density, regions) in g.densities {
                let mut exps = intersection_ex(&union_safety_offset_ex(regions), if skeleton { &inner } else { &skin });
                let mut layer = l;
                if skeleton {
                    exps = intersection_ex(&offset_ex(&exps, depths[1], Join::MITER), surface);
                    layer.horizontal_move = 0.;
                }
                for exp in exps {
                    lines.extend(self.by_lines(&exp, FillParams { density: *density, ..params }, layer, skeleton))
                }
            }
            for (flow, regions) in g.flows {
                out.push((intersection_pl(&lines, &union_safety_offset_ex(regions)), *flow))
            }
        }
        out
    }
    pub fn locked_extrusion(
        &self,
        groups: Vec<(Vec<Polyline>, Flow)>,
        params: FillExtrusion,
    ) -> Result<Option<ExtrusionEntityCollection>, FlowError> {
        if groups.is_empty() {
            return Ok(None);
        }
        let mut out = ExtrusionEntityCollection::default();
        for (paths, flow) in groups {
            let adjusted = if params.using_internal_flow { flow } else { flow.with_spacing(self.spacing as f32)? };
            ExtrusionAttributes {
                role: params.role,
                width: adjusted.width,
                height: flow.height,
                mm3_per_mm: adjusted.mm3_per_mm()?,
            }
            .append_paths(&mut out.entities, &paths, params.can_reverse)
        }
        Ok(Some(out))
    }
}
