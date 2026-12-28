use orca_geometry::{Point, Polyline};
const MIN_STEP: f64 = 0.1 / 1e-6;

// Intersect the next edge leaving the disk with its boundary.
fn next(points: &[Point], start: Point, index: usize, distance: f64) -> Option<(Point, usize)> {
    let r2 = distance * distance;
    for (i, edge) in points.windows(2).enumerate().skip(index) {
        let (a, b) = (edge[0], edge[1]);
        if (b - start).norm_squared() < r2.trunc() {
            continue;
        }
        let v = b - a;
        let len2 = v.norm_squared();
        if len2 < 1e8 {
            let center = (a + b).mul_trunc(0.5);
            if (center.distance_to(start) - distance).abs() < 10000. {
                return Some((center, i));
            }
            continue;
        }
        let u = start - a;
        let t = u.dot(v) / len2;
        let (x, y) = (v.x as f64, v.y as f64);
        let (fx, fy) = (x * t, y * t);
        let d2 = r2 - ((u.x as f64 - fx).powi(2) + (u.y as f64 - fy).powi(2));
        if d2 > -100. && (x - fx).powi(2) + (y - fy).powi(2) >= d2.max(0.) {
            let dt = (d2.max(0.) / len2).sqrt();
            return Some((a + Point::new((fx + x * dt) as i64, (fy + y * dt) as i64), i));
        }
    }
    None
}

pub(super) fn tips(mut points: Vec<Point>, distance: f64, min: usize) -> Vec<Point> {
    if points.is_empty() {
        return vec![];
    }
    let len = points.windows(2).map(|p| p[0].distance_to(p[1])).sum::<f64>();
    if len < 2. * distance && min <= 1 {
        let mut line = Polyline::new(points);
        line.clip_end(len * 0.5);
        return line.points.last().copied().into_iter().collect();
    }
    let mut end = points.len() - 1;
    if end > 0 && points[0] == points[end] {
        let n = end;
        let mut begin = 0;
        let mut max = 0.;
        for (i, a) in points[..n].iter().enumerate() {
            for (j, b) in points[..n].iter().enumerate() {
                let d = (*a - *b).norm_squared();
                if d > max {
                    max = d.trunc();
                    begin = i;
                    end = j
                }
            }
        }
        points[..n].rotate_left(begin);
        points[n] = points[0];
        end = (n + end - begin) % n;
    }
    let mut spacing = distance.max(MIN_STEP);
    let mut line = vec![];
    while line.len() < min && spacing >= MIN_STEP {
        line.clear();
        line.push(points[0]);
        if min > 1 || points[0].distance_to(points[end]) > spacing {
            line.push(points[end])
        }
        let (mut p, mut idx, mut step) = (points[0], 0, spacing);
        while let Some((q, j)) = next(&points, p, idx, step) {
            let nearest = line.iter().map(|a| a.distance_to(q)).fold(f64::MAX, f64::min);
            if nearest >= spacing {
                line.push(q);
                step = spacing
            } else if p == q {
                if step > 2. * spacing {
                    break;
                }
                step += spacing;
                continue;
            } else {
                step = (spacing - nearest).max(MIN_STEP)
            }
            (p, idx) = (q, j);
        }
        spacing *= 0.9;
    }
    line
}

pub(super) fn overhang(
    s: &super::TreeSettings,
    q: &crate::SupportParameters,
    paths: &[orca_geometry::Polygon],
    layer: usize,
    roof: bool,
    distance: f64,
    continuous: bool,
) -> Vec<Point> {
    use orca_geometry::MultiPoint;
    let spacing = if continuous { (s.tip / 2) as f64 } else { distance };
    let lines = crate::toolpaths::organic_lines(q, paths, roof, layer, s.branch_distance);
    let points: Vec<_> = lines.into_iter().flat_map(|l| tips(l.points, spacing, 1)).collect();
    let min = ((paths.iter().map(MultiPoint::length).sum::<f64>() / distance) as usize).clamp(1, 3);
    if points.len() > min {
        return points;
    }
    paths
        .iter()
        .flat_map(|p| {
            let mut ring = p.points.clone();
            ring.push(ring[0]);
            tips(ring, distance, min)
        })
        .collect()
}
