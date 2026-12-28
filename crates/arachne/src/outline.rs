//! Outline cleanup in WallToolPaths.cpp, with SquareGrid.cpp line traversal.
use crate::extrusion::{cross, length, squared};
use orca_geometry::{Join, Line, Point, Polygon, Scale, offset, union};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

fn simplify(p: &mut Polygon, small: i64, error: i64, scale: Scale) {
    let v = &p.points;
    let n = v.len();
    if n <= 3 {
        return;
    }
    let tol = scale.scaled_epsilon() as i64;
    let mut out = Vec::new();
    let mut prev = v[n - 1];
    let mut prior = v[n - 2];
    let mut area = cross(prev, v[0]);
    for (i, &q) in v.iter().enumerate() {
        let mut cur = q;
        let next = if i + 1 == n && out.len() > 1 { out[0] } else { v[(i + 1) % n] };
        let blade = cross(cur, next);
        area += blade;
        let len = squared(cur, prev);
        let base = squared(next, prev);
        if len < scale.scaled(0.005).pow(2) || base == 0 {
            continue;
        }
        let cut = (area + cross(next, prev)) as f64;
        let height = (cut * cut / base as f64) as i64;
        if height <= tol * tol && Line::new(prev, next).closest(cur, true).0.sqrt() <= tol as f64 {
            continue;
        }
        if len < small && height <= error {
            if squared(cur, next) <= 4 * small {
                continue;
            }
            if let Some(pt) = Line::new(prior, prev).intersection_infinite(Line::new(cur, next))
                && Line::new(prev, cur).closest(pt, true).0 <= error as f64
                && (pt - prev).norm_squared() <= small as f64
                && (pt - next).norm_squared() <= small as f64
            {
                cur = pt;
                if out.pop().is_some() {
                    prev = prior
                }
            }
        }
        area = blade;
        prior = prev;
        prev = cur;
        out.push(cur)
    }
    p.points = out;
}
fn line_cells(mut a: Point, mut b: Point, size: i64, mut visit: impl FnMut((i64, i64))) {
    if b.x < a.x {
        std::mem::swap(&mut a, &mut b)
    }
    let dy = b.y - a.y;
    let dir = if dy < 0 { -1 } else { 1 };
    let mut left = a.x / size;
    let mut y = a.y / size;
    while y * dir <= b.y / size * dir {
        let border = (if y * dir >= 0 { y + dir } else { y }) * size;
        let right = if dy == 0 {
            b.x / size
        } else {
            let area = (b.x - a.x) * (border - a.y);
            let x = a.x + area / dy;
            let end = (x + i64::from(x < 0 && area % dy != 0)) / size;
            if end < a.x / size { left } else { end }
        };
        for x in left..=right {
            visit((x, y));
            if x == b.x / size && y == b.y / size {
                return;
            }
        }
        left = right;
        y += dir;
    }
}
fn fix(polys: &mut [Polygon], eps: i64, scale: Scale) {
    if eps < 1 {
        return;
    }
    let size = scale.scaled(2.);
    let mut grid = HashMap::<_, Vec<_>>::new();
    for (i, p) in polys.iter().enumerate() {
        for (j, &a) in p.points.iter().enumerate() {
            line_cells(a, p.points[(j + 1) % p.points.len()], size, |key| grid.entry(key).or_default().push((i, j)))
        }
    }
    let half = (eps + 1) / 2;
    let step = (half - 2).max(2);
    for i in 0..polys.len() {
        let n = polys[i].points.len();
        for j in 0..n {
            let q = polys[i].points[j];
            for y in (q.y - eps) / size..=(q.y + eps) / size {
                for x in (q.x - eps) / size..=(q.x + eps) / size {
                    let Some(entries) = grid.get(&(x, y)) else { continue };
                    for &(k, h) in entries.iter().rev() {
                        let v = &polys[k].points;
                        let end = (h + 1) % v.len();
                        if i == k && (j == h || j == end) {
                            continue;
                        }
                        let (a, b) = (v[h], v[end]);
                        let p = polys[i].points[j];
                        if squared(p, Line::new(a, b).closest(p, false).1) <= half * half {
                            let other = polys[i].points[(j + 1) % n];
                            let dir = if cross(b - a, other - a) > 0 { b - a } else { a - b };
                            let len = length(a, b);
                            if len > 0 {
                                polys[i].points[j] += Point::new(-dir.y * step / len, dir.x * step / len)
                            }
                        }
                    }
                }
            }
        }
    }
}
fn degenerate(p: &mut Polygon) {
    let v = &p.points;
    let n = v.len();
    let backtrack = |a: Point, b: Point, c: Point| {
        let u = b - a;
        let v = c - b;
        u.x * v.x + u.y * v.y == -length(a, b) * length(b, c)
    };
    let mut out = Vec::new();
    for (i, &q) in v.iter().enumerate() {
        if i + 1 == n && out.is_empty() {
            break;
        }
        let prev = *out.last().unwrap_or(&v[n - 1]);
        let next = if i + 1 == n { out[0] } else { v[i + 1] };
        if backtrack(prev, q, next) {
            while out.len() > 1 && backtrack(out[out.len() - 2], out[out.len() - 1], next) {
                out.pop();
            }
        } else {
            out.push(q)
        }
    }
    p.points = out
}
fn collinear(p: &mut Polygon) {
    loop {
        let initial = p.points.len();
        let mut check = vec![true; initial];
        loop {
            let v = &p.points;
            let n = v.len();
            if n <= 3 {
                return;
            }
            let mut out = Vec::new();
            let mut skip = vec![false; n];
            let mut more = false;
            let mut i = 0;
            while i < n {
                let b = v[i];
                if !check[i] {
                    out.push(b);
                    i += 1;
                    continue;
                }
                if i + 1 == n && skip[0] {
                    skip[out.len()] = true;
                    more = true;
                    out.push(b);
                    break;
                }
                let a = v[(i + n - 1) % n] - b;
                let c = v[(i + 1) % n] - b;
                let mut angle = (-(cross(a, c) as f64).atan2((a.x * c.x + a.y * c.y) as f64)) as f32;
                if angle < 0. {
                    angle = (TAU + angle as f64) as f32
                }
                if angle >= PI as f32 {
                    angle -= PI as f32
                }
                if angle as f64 > 0.005 && (angle as f64) < PI - 0.005 {
                    out.push(b)
                } else if i + 1 < n {
                    skip[out.len()] = true;
                    more = true;
                    i += 1;
                    out.push(v[i])
                }
                i += 1
            }
            p.points = out;
            check = skip;
            if !more {
                break;
            }
        }
        if p.points.len() == initial {
            break;
        }
    }
}
pub(crate) fn prepare(input: &[Polygon], res: i64, dev: i64, width: i64, scale: Scale) -> Vec<Polygon> {
    let eps = dev / 2 - 1;
    let shift = |p: &[Polygon], d: i64| offset(p, d as f32, Join::default());
    let mut p = shift(&shift(&shift(input, -eps), 2 * eps), -eps);
    for ring in &mut p {
        simplify(ring, res * res, dev * dev, scale)
    }
    p.retain(|v| v.points.len() >= 3);
    for pass in 0..2 {
        fix(&mut p, eps, scale);
        for ring in &mut p {
            degenerate(ring);
            if pass == 0 {
                collinear(ring)
            }
        }
        p.retain(|v| v.points.len() >= 3);
    }
    let threshold = (width as f64 / 2.).powi(2);
    let mut holes = Vec::new();
    let mut end = p.len();
    let mut i = 0;
    while i < end {
        let area = p[i].area();
        if area.abs() < threshold {
            if area >= 0. {
                end -= 1;
                p.swap(i, end);
                continue;
            }
            holes.push(p[i].points[0])
        }
        i += 1
    }
    // Upstream moves the last kept polygon into a copy of the small hole.
    let removed = end;
    for h in holes.into_iter().rev() {
        if p[removed..].iter().any(|r| r.contains(h, false)) && end > 0 {
            end -= 1;
            p[end].points.clear()
        }
    }
    p.truncate(end);
    union(&p)
}
