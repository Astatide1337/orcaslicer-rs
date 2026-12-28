//! Multiline layouts avoid overlapping bundles at grid crossings.
use super::*;
use std::f64::consts::{PI, SQRT_2};
fn upper(t: f64, h: f64, p: f64, d: f64) -> Vec<[f64; 2]> {
    let s = 3f64.sqrt();
    let cut = (t - 0.5 * d).max(0.).min(h - d) + d;
    let flat = h.min(h + cut - 2. * d);
    let x2 = (h - t) / s + d;
    let x3 = (h + t) / s - d;
    let lines = [(s, t), (1. / s, h - x2 / s), (0., flat), (-1. / s, h + x3 / s), (-s, t + s * p)];
    let mut xs = vec![];
    for (i, &(m, b)) in lines.iter().enumerate() {
        if m != 0. {
            xs.push((cut - b) / m)
        }
        for &(k, c) in &lines[i + 1..] {
            xs.push((c - b) / (m - k))
        }
    }
    xs.retain(|&x| x > 1. && x < p - 1.);
    xs.extend([0., p]);
    xs.sort_unstable_by(f64::total_cmp);
    xs.dedup_by(|b, a| *b - *a < 1.);
    let mut out: Vec<[f64; 2]> = vec![];
    for x in xs {
        let y = lines.iter().map(|(a, b)| a * x + b).fold(f64::MAX, f64::min).max(cut);
        if let [.., [a, b], [c, d]] = out.as_slice()
            && ((d - b) / (c - a) - (y - d) / (x - c)).abs() < EPSILON
        {
            out.pop();
        }
        out.push([x, y]);
    }
    out
}
fn cubic(bb: BoundingBox, p: Coord, d: Coord, shift: f64) -> Vec<Polyline> {
    let period = p as f64;
    let h = 0.5 * 3f64.sqrt() * period;
    let tau = (-3. * shift).rem_euclid(h);
    let y0 = (-2. * shift).rem_euclid(2. * h);
    let mut levels = [upper(h - tau, h, period, d as f64), upper(tau, h, period, d as f64)];
    for v in &mut levels[0] {
        v[1] = h - v[1]
    }
    let mut out = vec![];
    let min = ((bb.min.y as f64 - y0) / h).floor() as Coord - 1;
    let max = ((bb.max.y as f64 - y0) / h).ceil() as Coord + 1;
    for row in min..=max {
        let dx = if row % 2 != 0 { 0.5 * period } else { 0. };
        let y = y0 + row as f64 * h - tau;
        let left = ((bb.min.x as f64 - dx) / period).floor() as Coord - 1;
        let right = ((bb.max.x as f64 - dx) / period).ceil() as Coord;
        for level in &levels {
            let mut pts = vec![];
            for j in left..=right {
                for &[a, b] in &level[usize::from(j != left)..] {
                    pts.push(Point::new((dx + (j * p) as f64 + a).round() as Coord, (y + b).round() as Coord))
                }
            }
            out.push(Polyline::new(pts))
        }
    }
    out
}
fn rows(bb: BoundingBox, p: Coord, d: Coord, l: SweepLayer) -> Vec<Polyline> {
    let mut out = vec![];
    let s = 3f64.sqrt();
    let grid = l.pattern == Grid;
    let star = l.pattern == Stars;
    let mut origin = Point::new(0, 0);
    let mut cover = bb;
    let transpose = |v: Point, c: Point| Point::new(c.x + v.y - c.y, c.y + v.x - c.x);
    let swap = grid && l.layer % 2 == 1;
    let mut center = l.bounds.center();
    let h = if grid {
        let mut b = l.bounds;
        b.translate(-center);
        b.merge(Point::new(b.min.y, b.min.x));
        b.merge(Point::new(b.max.y, b.max.x));
        b = b.scaled(SQRT_2);
        b.translate(center);
        center = b.center();
        origin = Point::new(align_to_grid(b.min.x, p, center.x), align_to_grid(b.min.y, p, center.y));
        if swap {
            cover.min = transpose(bb.min, center);
            cover.max = transpose(bb.max, center)
        }
        p / 2
    } else {
        (0.5 * s * p as f64) as Coord
    };
    if star {
        origin.y = h / 2 - 2 * (h / 2) / 3
    }
    let a = d / 2;
    let template = if grid {
        let b = (0.5 * p as f64 - d as f64) as Coord;
        vec![(0, a), (a, a), (a + b, a + b), (a + b + d, a + b), (p - a, a)]
    } else if star {
        let u = (s * a as f64) as Coord;
        let v = (a as f64 / s) as Coord;
        vec![
            (0, h),
            (p / 4 - d, h),
            (p / 4 + a, h - u),
            (p / 2 - v, h / 2 + a),
            (p / 2 + v, h / 2 + a),
            (3 * p / 4 - a, h - u),
            (3 * p / 4 + d, h),
        ]
    } else {
        let b = (2. / s * d as f64) as Coord / 2;
        vec![(b, d), (p / 2 - b, h - d), (p / 2 + b, h - d), (p - b, d), (p, d)]
    };
    let left = (cover.min.x - origin.x).div_euclid(p) - 1;
    let right = -(origin.x - cover.max.x).div_euclid(p) + 1;
    let low = (cover.min.y - origin.y).div_euclid(h) - 1;
    let high = -(origin.y - cover.max.y).div_euclid(h) + 1;
    for i in low..=high {
        let odd = i % 2 != 0;
        let y = origin.y + i * h;
        if l.pattern == Triangles {
            out.push(Polyline::new(vec![Point::new(left * p, y), Point::new(right * p, y)]))
        }
        for flip in if star { &[false, true][..] } else { std::slice::from_ref(&odd) } {
            let mut pts = Vec::with_capacity((right - left) as usize * template.len());
            for j in left..right {
                let x = origin.x + j * p + if star && odd { p / 2 } else { 0 };
                for &(u, v) in &template {
                    let pt = Point::new(x + u, y + if *flip { h - v } else { v });
                    pts.push(if swap { transpose(pt, center) } else { pt })
                }
            }
            out.push(Polyline::new(pts))
        }
    }
    out
}
impl Fill {
    pub(super) fn trapezoids(&self, surface: &ExPolygon, params: FillParams, l: SweepLayer) -> Vec<Polyline> {
        let grid = l.pattern == Grid;
        let d = self.scale.scaled(self.spacing) * params.multiline as Coord;
        let p = (2. * d as f64 / params.density as f64 * if grid { SQRT_2 } else { 3f64.sqrt() }) as Coord;
        let base = (l.angle + FRAC_PI_2) as f64 + if grid { PI / 4. } else { PI / 2. };
        let center = l.bounds.center();
        let mut region = surface.clone();
        if base.abs() >= EPSILON {
            region.rotate(-base, center)
        }
        let angle = (l.layer % 3) as f64 * 2. * PI / 3.;
        let zero = Point::new(0, 0);
        let mut local = region.contour.clone();
        if !grid {
            local.translate(-center);
            local.rotate(-angle, zero)
        }
        let mut bb = BoundingBox::from_points(&local.points, true);
        bb.offset(p as f64);
        let mut lines = if l.pattern == Cubic {
            cubic(bb, p, d, self.scale.scale(std::f64::consts::FRAC_1_SQRT_2 * l.z))
        } else {
            rows(bb, p, d, l)
        };
        for line in &mut lines {
            if !grid {
                line.rotate(angle, zero);
                line.translate(center)
            }
            smooth_corners(
                &mut line.points,
                false,
                params.smooth_factor,
                self.scale.scale(params.resolution.max(0.005)),
                0.,
                |_, _| true,
            )
        }
        let mut lines = intersection_pl(&lines, &offset(&region, (d / 2) as f32, Join::MITER));
        multiline_fill(&mut lines, params.multiline, self.spacing as f32, self.scale);
        let (dy, dx) = if !grid {
            angle.sin_cos()
        } else if l.layer % 2 == 1 {
            (1., 0.)
        } else {
            (0., 1.)
        };
        let dot = |q: &Point| dx * q.x as f64 + dy * q.y as f64;
        for line in &mut lines {
            let pts = &mut line.points;
            if pts.len() > 3 && pts.first() == pts.last() {
                pts.pop();
                let idx = pts.iter().enumerate().min_by(|a, b| dot(a.1).partial_cmp(&dot(b.1)).unwrap()).unwrap().0;
                pts.rotate_left(idx);
                pts.push(pts[0])
            }
        }
        let mut regions = offset_ex(&region, -(self.scale.scale(0.5 * self.spacing) as f32), Join::MITER);
        if regions.is_empty() {
            regions.push(region)
        }
        let mut lines = intersection_pl(&lines, &regions);
        let min = self.scale.scale(0.8 * self.spacing);
        lines.retain(|p| p.length() >= min);
        let mut lines = self.finish_sweeps(lines, &regions, regions.extents(), params);
        if base.abs() >= EPSILON {
            for line in &mut lines {
                line.rotate(base, center)
            }
        }
        lines
    }
}
