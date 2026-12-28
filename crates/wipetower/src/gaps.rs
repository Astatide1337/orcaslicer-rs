//! WipeTower.cpp, opening a wall at the tool-change entries.
use super::*;

fn mid(a: Pos, b: Pos) -> Pos {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
}
fn squared(a: Pos, b: Pos) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}
fn towards(a: Pos, b: Pos, d: f32) -> Pos {
    let len = distance(a, b);
    [a[0] + (b[0] - a[0]) / len * d, a[1] + (b[1] - a[1]) / len * d]
}
fn anchor(poly: &Polygon) -> Point {
    let b = BoundingBox::from_points(&poly.points, false);
    Point::new(b.center().x, b.min.y)
}
fn split_bottom(poly: &mut Polygon, range: f32) {
    let xy = |p: Point| [p.x as f32, p.y as f32];
    let target = xy(anchor(poly));
    let pts = &mut poly.points;
    let edge = |i: usize| (xy(pts[i]), xy(pts[(i + 1) % pts.len()]));
    let idx = (0..pts.len())
        .min_by(|&i, &j| {
            let d = |k| {
                let (a, b) = edge(k);
                squared(target, mid(a, b))
            };
            d(i).total_cmp(&d(j))
        })
        .unwrap();
    let (a, b) = edge(idx);
    let m = mid(a, b);
    let len = distance(m, a).min(distance(m, b));
    if (len as f64) < EPSILON {
        return;
    }
    let r = range.min(len * 0.9);
    pts.splice(
        idx + 1..idx + 1,
        [towards(m, a, r), m, towards(m, b, r)].map(|[x, y]| Point::new(x.round() as i64, y.round() as i64)),
    );
}
fn ray(a: Pos, b: Pos, c: Pos, sign: f32) -> Option<Pos> {
    let dx = c[0] - b[0];
    let dy = c[1] - b[1];
    let denom = (sign * dy) as f64;
    if denom.abs() < EPSILON {
        return None;
    }
    let x = a[0] - b[0];
    let y = a[1] - b[1];
    let t = (dx * y - dy * x) as f64 / denom;
    let u = (sign * y) as f64 / denom;
    (t >= 0. && (0. ..=1.).contains(&u)).then_some([a[0] + sign * t as f32, a[1]])
}
fn along(pts: &[Pos], p: Pos, i: usize, offset: f32, forward: bool) -> (usize, f32, Pos) {
    let n = pts.len();
    let a = pts[i];
    let b = pts[(i + 1) % n];
    let mut left = offset - distance(if forward { b } else { a }, p);
    if left <= 0. {
        let q = if forward {
            towards(p, b, offset)
        } else {
            let len = distance(a, b);
            [p[0] - (b[0] - a[0]) / len * offset, p[1] - (b[1] - a[1]) / len * offset]
        };
        return (i, distance(a, q), q);
    }
    for step in 1..n {
        let k = if forward { (i + step) % n } else { (i + n - step) % n };
        let [x, y] = pts[k];
        let [u, v] = pts[(k + 1) % n];
        let len = distance([x, y], [u, v]);
        if left <= len {
            let r = left / len;
            return if forward {
                (k, left, [x + r * (u - x), y + r * (v - y)])
            } else {
                (k, len - left, [u - r * (u - x), v - r * (v - y)])
            };
        }
        left -= len;
    }
    if forward { ((i + n - 1) % n, distance(pts[(i + n - 1) % n], a), a) } else { (i, 0., a) }
}

/// Return the complete outline for the brim and the separated wall paths.
pub(super) fn paths(mut poly: Polygon, skip: &[Pos], width: f32, range: f32, s: Scale) -> (Polygon, Vec<Vec<Point>>) {
    if skip.is_empty() {
        let mut pts = poly.points.clone();
        pts.push(pts[0]);
        return (poly, vec![pts]);
    }
    split_bottom(&mut poly, s.scaled(range as f64) as f32);
    let target = anchor(&poly);
    let start = poly.points.iter().enumerate().min_by_key(|(_, p)| (**p - target).norm_squared() as i64).unwrap().0;
    poly.points.rotate_left(start);
    let pts = poly.points.iter().map(|p| [s.unscaled(p.x) as f32, s.unscaled(p.y) as f32]).collect::<Vec<_>>();
    let mut gaps = vec![];
    for (pair, &p) in skip.iter().enumerate() {
        let sign = if p[0].abs() < width / 2. { -1. } else { 1. };
        for j in 0..pts.len() {
            if let Some(q) = ray(p, pts[j], pts[(j + 1) % pts.len()], sign) {
                for f in [false, true] {
                    let (i, d, v) = along(&pts, q, j, range, f);
                    gaps.push((i, d, v, pair, f));
                }
                break;
            }
        }
    }
    let mut marks = pts.iter().map(|&p| (p, None)).collect::<Vec<_>>();
    // Equal positions overwrite each other. Match the reference tie order.
    libstdcxx_sort::sort(&mut gaps, |g| (g.0, g.1.to_bits()));
    for (i, _, p, pair, f) in gaps.into_iter().rev() {
        let j = (i + 1) % marks.len();
        let tag = Some((pair, f));
        if (squared(p, marks[i].0) as f64) < EPSILON {
            marks[i].1 = tag
        } else if (squared(p, marks[j].0) as f64) < EPSILON {
            marks[j].1 = tag
        } else {
            marks.insert(i + 1, (p, tag))
        }
    }
    poly.points = marks.iter().map(|([x, y], _)| Point::new(s.scaled_f32(*x), s.scaled_f32(*y))).collect();
    let mut out = vec![];
    let mut line = vec![];
    let mut i = 0;
    let n = marks.len();
    loop {
        line.push(poly.points[i]);
        if let Some((mut pair, _)) = marks[i].1
            && line.len() > 1
        {
            out.push(std::mem::take(&mut line));
            i = (i + 1) % n;
            while i != 0 {
                if let Some((k, f)) = marks[i].1 {
                    if k == pair {
                        break;
                    }
                    if !f {
                        pair = k
                    }
                }
                i = (i + 1) % n;
            }
        } else {
            i = (i + 1) % n
        }
        if i == 0 {
            break;
        }
    }
    if !line.is_empty() {
        if marks[0].1.is_none() {
            line.push(poly.points[0])
        }
        out.push(line);
    }
    (poly, out)
}

/// Approximate each rounded corner with the 20 segments used by both tower writers.
pub(super) fn rounded(poly: Polygon, s: Scale) -> Polygon {
    let n = poly.points.len();
    let xy = |i: usize| {
        let p = poly.points[i % n];
        [s.unscaled(p.x), s.unscaled(p.y)]
    };
    let scale = |[x, y]: [f64; 2]| Point::new_scale(s, x, y);
    let norm = |x: f64, y: f64| (x * x + y * y).sqrt();
    let mut points = vec![];
    for i in 0..n {
        let [a, b] = xy(i + n - 1);
        let [x, y] = xy(i);
        let [u, v] = xy(i + 1);
        let before = norm(x - a, y - b);
        let after = norm(u - x, v - y);
        let (dx, dy) = ((x - a) / before, (y - b) / before);
        let (ex, ey) = ((u - x) / after, (v - y) / after);
        let cos = ((dx * ex + dy * ey) as f32).clamp(-1., 1.);
        if cos.abs() as f64 >= (30. / 180. * PI).cos() {
            points.push(poly.points[i]);
            continue;
        }
        let ccw = dx * ey - dy * ex > 0.;
        let d = 2f64.min(before / 2.1).min(after / 2.1) as f32;
        let left = [x - dx * d as f64, y - dy * d as f64];
        let right = [x + ex * d as f64, y + ey * d as f64];
        let (nx, ny) = (left[1] - right[1], right[0] - left[0]);
        let len = norm(nx, ny);
        let dist = (d / (cos.acos() / 2.).sin()) as f64 * if ccw { 1. } else { -1. };
        let center = [x + nx / len * dist, y + ny / len * dist];
        let radius = s.scaled(norm(left[0] - center[0], left[1] - center[1])) as f64;
        let center = scale(center);
        let theta = |p: Point| {
            let d = p - center;
            let t = (d.y as f64).atan2(d.x as f64);
            if t < 0. { t + 2. * PI } else { t }
        };
        let start = theta(scale(left));
        let mut angle = theta(scale(right)) - start;
        if ccw && angle < 0. {
            angle += 2. * PI
        } else if !ccw && angle > 0. {
            angle -= 2. * PI
        }
        for j in 0..20 {
            let mut t = (start + (j as f32 / 20.) as f64 * angle) as f32;
            if t as f64 > 2. * PI {
                t = (t as f64 - 2. * PI) as f32
            } else if t < 0. {
                t = (t as f64 + 2. * PI) as f32
            }
            points.push(center + Point::rounded(radius * t.cos() as f64, radius * t.sin() as f64));
        }
        points.push(scale(right))
    }
    let mut result = Polygon::new(points);
    result.remove_duplicate_points();
    result
}
