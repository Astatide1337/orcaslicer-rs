//! Brim.cpp, automatic corner detection and painted ears.
use super::*;
use std::f64::consts::PI;

fn circle(center: Point, radius: Coord) -> ExPolygon {
    let points = (0..24)
        .map(|i| {
            let a = 2. * PI * i as f64 / 24.;
            center + Point::rounded(radius as f64 * a.cos(), radius as f64 * a.sin())
        })
        .collect();
    ExPolygon { contour: Polygon::new(points), holes: vec![] }
}

pub(super) fn automatic(
    polys: &[ExPolygon],
    radius: Coord,
    length: Coord,
    max_angle: f64,
    outer: bool,
) -> Vec<ExPolygon> {
    if radius <= 0 {
        return vec![];
    }
    let threshold = (180. - max_angle) * PI / 180.;
    let mut ears = vec![];
    for poly in polys {
        let mut ring = poly.contour.clone();
        if length > 0 {
            ring.douglas_peucker(length as f64);
        }
        let p = if ring.points.len() > 3 { &ring.points } else { &poly.contour.points };
        let n = p.len();
        for i in 0..n {
            let at = p[(i + n - 1) % n];
            let a = at - p[(i + n - 2) % n];
            let b = p[i] - at;
            let unit = |v: Point| {
                let d = v.norm_squared().sqrt();
                (v.x as f64 / d, v.y as f64 / d)
            };
            let (x, y) = unit(a);
            let (u, v) = unit(b);
            let cross = a.x as f64 * b.y as f64 - a.y as f64 * b.x as f64;
            if (if outer { cross > 0. } else { cross < 0. })
                && (threshold <= EPSILON || x * u + y * v < threshold.next_up().cos())
            {
                ears.push(circle(at, radius));
            }
        }
    }
    ears
}

pub(super) fn painted(o: &Object<'_>, outline: &[ExPolygon], scale: Scale) -> Vec<ExPolygon> {
    let mut local = o.transform;
    local.set_offset([-scale.unscaled(o.center.x), -scale.unscaled(o.center.y), 0.]);
    o.ears
        .iter()
        .filter(|p| p.transform(o.transform)[2] <= 0.)
        .map(|p| {
            let [x, y, _] = p.transform(local);
            let mut at = Point::new(scale.scaled(x.into()), scale.scaled(y.into()));
            if o.use_efc() {
                let island = o
                    .raw
                    .iter()
                    .find(|e| e.contains(at, false))
                    .map(|e| intersection_ex(outline, e))
                    .unwrap_or_default();
                let target = if island.is_empty() { outline } else { &island };
                if let Some((_, q)) = target
                    .iter()
                    .flat_map(ExPolygon::lines)
                    .map(|l| l.closest(at, false))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                {
                    at = q;
                }
            }
            circle(at, scale.scaled(p.head_front_radius.into()))
        })
        .collect()
}
