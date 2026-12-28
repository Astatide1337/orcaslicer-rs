//! FillBase.cpp, mark only overlaps beyond the two free ends of each stroke.
use super::*;
use crate::smooth::V;
pub(super) fn xy(p: Point) -> V {
    V(p.x as f64, p.y as f64)
}
fn truncate(v: V) -> Point {
    Point::new(v.0 as Coord, v.1 as Coord)
}
fn clip(pts: &[Point], mut length: f64, back: bool) -> Option<(usize, f64, V)> {
    for i in 0..pts.len() - 1 {
        let j = if back { pts.len() - 2 - i } else { i };
        let a = xy(pts[j + usize::from(back)]);
        let v = xy(pts[j + usize::from(!back)]) - a;
        let l = v.norm();
        if l > length {
            let t = length / l;
            return Some((j, if back { 1. - t } else { t }, a + v * t));
        }
        length -= l;
    }
    None
}
pub(super) fn interval(a: V, b: V, p: V, q: V, r: f64, eps: f64) -> Option<(f64, f64)> {
    let v = b - a;
    let len2 = v.dot(v);
    let u = q - p;
    let len = u.norm();
    if len2 < eps * eps {
        let mid = (a + b) * 0.5;
        let d = if len > eps {
            let w = mid - p;
            w - u * (w.dot(u) / u.dot(u)).clamp(0., 1.)
        } else {
            (p + q) * 0.5 - mid
        };
        return (d.dot(d) < r * r).then(|| (0., len2.sqrt()));
    }
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    let mut circle = |center: V, r2: f64| {
        let w = a - center;
        let c = -v.1 * w.0 + v.0 * w.1;
        let d2 = r2 * len2 - c * c;
        if d2 < 0. {
            return;
        }
        let d = d2.sqrt();
        let base = V(-v.1 * c, v.0 * c);
        let x = ((base - v * d) / len2 - w).dot(v) / len2;
        let y = ((base + v * d) / len2 - w).dot(v) / len2;
        let (x, y) = (x.min(y).max(0.), x.max(y).min(1.));
        if x <= y {
            lo = lo.min(x);
            hi = hi.max(y)
        }
    };
    if len > eps {
        circle(p, r * r);
        circle(q, r * r);
        let x = u / len;
        let y = V(-x.1, x.0);
        let w = a - p;
        let mut l = 0f64;
        let mut h = 1f64;
        let mut hit = true;
        for (p, q) in
            [(-v.dot(x), w.dot(x)), (v.dot(x), len - w.dot(x)), (-v.dot(y), r + w.dot(y)), (v.dot(y), r - w.dot(y))]
        {
            if p == 0. {
                if q < 0. {
                    hit = false;
                    break;
                }
            } else if p < 0. {
                l = l.max(q / p)
            } else {
                h = h.min(q / p)
            }
        }
        if hit && l <= h {
            lo = lo.min(l);
            hi = hi.max(h)
        }
    } else {
        // The degenerate branch passes the radius itself as the squared radius.
        circle((p + q) * 0.5, r);
    }
    (lo <= hi).then(|| (lo * len2.sqrt(), hi * len2.sqrt()))
}

impl Graph {
    pub(super) fn mark(&mut self, lines: &[Polyline], mut bbox: BoundingBox, s: Scale) {
        let cut = 1.7 * self.width;
        let radius = 0.8 * self.width;
        bbox.offset(radius * 1.43);
        let contours: Vec<_> = self.rings.iter().map(|r| r.pts.clone()).collect();
        let grid = EdgeGrid::with_bounds(&contours, (cut + s.scale(10.)) as Coord, false, bbox).unwrap();
        for line in lines {
            let pts = &line.points;
            let Some((i, t, start)) = clip(pts, cut, false) else { continue };
            let Some((j, u, end)) = clip(pts, cut, true) else { continue };
            if i > j || i == j && t >= u {
                continue;
            }
            for k in i..=j {
                let a = if k == i { start } else { xy(pts[k]) };
                let b = if k == j { end } else { xy(pts[k + 1]) };
                let d = b - a;
                let v = if d.norm() > 0. { d / d.norm() * radius } else { d };
                let perp = V(-v.1, v.0);
                let margin = radius + self.eps;
                for delta in [perp * (-1.), perp] {
                    grid.visit_line(Line::new(truncate(a - v + delta), truncate(b + v + delta)), |row, col| {
                        for &(c, m) in grid.cell(row, col).unwrap() {
                            let ring = &self.rings[c];
                            if ring.ends.is_empty() {
                                continue;
                            }
                            let p = xy(ring.pts[m]);
                            let q = xy(ring.pts[(m + 1) % ring.pts.len()]);
                            if p.0.min(q.0) > a.0.max(b.0) + margin
                                || p.0.max(q.0) < a.0.min(b.0) - margin
                                || p.1.min(q.1) > a.1.max(b.1) + margin
                                || p.1.max(q.1) < a.1.min(b.1) - margin
                            {
                                continue;
                            }
                            if let Some((l, h)) = interval(p, q, a, b, radius, self.eps) {
                                let l = ring.param[m + 1].min(ring.param[m] + l);
                                let h = ring.param[m + 1].min(ring.param[m] + h);
                                let find = |t| {
                                    ring.ends[ring.ends.partition_point(|&i| self.nodes[i].param < t) % ring.ends.len()]
                                };
                                let mut low = find(l);
                                let high = find(h);
                                if self.nodes[low].param != l {
                                    low = self.nodes[low].adj[0]
                                }
                                let mut e = self.nodes[low].adj[1];
                                while e != high {
                                    self.nodes[e].consume(0);
                                    self.nodes[e].consume(1);
                                    e = self.nodes[e].adj[1];
                                }
                                let dl = ring.distance(self.nodes[low].param, l);
                                let dh = ring.distance(h, self.nodes[high].param);
                                self.nodes[low].trim(1, dl);
                                self.nodes[high].trim(0, dh);
                            }
                        }
                        true
                    });
                }
            }
        }
    }
}
