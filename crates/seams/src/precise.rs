//! GCode/PreciseSeam.cpp. Bind clipped fragments to occurrences of perimeter edges.
use orca_geometry::{ExPolygon, MultiPoint, Point, Polygon, Polyline, intersection_pl};

#[derive(Debug, Clone, Copy)]
struct Interval {
    edge: usize,
    begin: f64,
    end: f64,
    first: Point,
    last: Point,
}
fn interval(p: &[Point], edge: usize, mut first: Point, mut last: Point) -> Option<Interval> {
    let a = p[edge];
    let b = p[(edge + 1) % p.len()];
    let d = b - a;
    let parameter = |q: Point| {
        if q == a {
            return Some(0.);
        }
        if q == b {
            return Some(1.);
        }
        let v = q - a;
        let t = (v.dot(d) / d.norm_squared()).clamp(0., 1.);
        let x = v.x as f64 - t * d.x as f64;
        let y = v.y as f64 - t * d.y as f64;
        (x * x + y * y <= 2.5).then_some(t)
    };
    let mut begin = parameter(first)?;
    let mut end = parameter(last)?;
    if begin == end {
        return None;
    }
    if begin > end {
        std::mem::swap(&mut begin, &mut end);
        std::mem::swap(&mut first, &mut last)
    }
    if begin == 0. {
        first = a
    }
    if end == 1. {
        last = b
    }
    Some(Interval { edge, begin, end, first, last })
}

fn bind(p: &[Point], f: &[Point]) -> Option<Vec<Interval>> {
    let n = p.len();
    if f.len() >= 3 && f.len() <= n + 2 {
        for anchor in (0..n).filter(|&i| p[i] == f[1]) {
            for step in [1, n - 1] {
                let at = |j: usize| (anchor + j * step) % n;
                if !f[1..f.len() - 1].iter().enumerate().all(|(j, &q)| p[at(j)] == q) {
                    continue;
                }
                let first = if step == 1 { (anchor + n - 1) % n } else { anchor };
                if let Some(v) = f
                    .windows(2)
                    .enumerate()
                    .map(|(j, pair)| interval(p, (first + j * step) % n, pair[0], pair[1]))
                    .collect::<Option<Vec<_>>>()
                {
                    return Some(v);
                }
            }
        }
    }
    let mut out = Vec::<Interval>::new();
    let mut forward = true;
    for pair in f.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a == b {
            continue;
        }
        let orientation = |e: usize| (b - a).dot(p[(e + 1) % n] - p[e]) > 0.;
        let item = if let Some(prev) = out.last() {
            let edge = prev.edge;
            let end = if forward { prev.end } else { prev.begin };
            if let Some(mut seg) = interval(p, edge, a, b).filter(|_| orientation(edge) == forward) {
                if forward {
                    seg.begin = end
                } else {
                    seg.end = end
                }
                seg
            } else {
                let vertex = if forward { (edge + 1) % n } else { edge };
                if end != if forward { 1. } else { 0. } || a != p[vertex] {
                    return None;
                }
                let adjacent = if forward { vertex } else { (edge + n - 1) % n };
                interval(p, adjacent, a, b).filter(|_| orientation(adjacent) == forward)?
            }
        } else {
            let item = (0..n).find_map(|i| interval(p, i, a, b))?;
            forward = orientation(item.edge);
            item
        };
        out.push(item)
    }
    (!out.is_empty()).then_some(out)
}
fn snap(p: &[Point], cut: Point, neighbor: Point) -> Option<Point> {
    if p.contains(&cut) || !p.contains(&neighbor) {
        return None;
    }
    if cut.distance_to(neighbor) < 1000. {
        return Some(neighbor);
    }
    let mut target = None;
    for i in (0..p.len()).filter(|&i| p[i] == neighbor) {
        for q in [p[(i + p.len() - 1) % p.len()], p[(i + 1) % p.len()]] {
            if cut.distance_to(q) < 1000. {
                if target.is_some_and(|v| v != q) {
                    return None;
                }
                target = Some(q)
            }
        }
    }
    target
}

#[derive(Default, Debug)]
pub struct Extraction {
    pub valid: bool,
    pub full: bool,
    pub discarded: usize,
    pub recovered: usize,
    runs: Vec<Vec<Interval>>,
}
impl Extraction {
    pub fn segments(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        self.runs.iter().map(|r| (r[0].first, r.last().unwrap().last))
    }
}
pub fn extract(polygon: &Polygon, regions: &[ExPolygon]) -> Extraction {
    let p = &polygon.points;
    let n = p.len();
    let mut out = Extraction::default();
    if n < 3 || (0..n).any(|i| p[i] == p[(i + 1) % n]) {
        return out;
    }
    out.valid = true;
    let mut line = Polyline::new(p.clone());
    line.points.push(p[0]);
    let mut intervals = vec![];
    for region in regions {
        for fragment in intersection_pl(&line, region) {
            let mut f = fragment.points.clone();
            if f.len() < 2 {
                continue;
            }
            if let Some(v) = bind(p, &f) {
                intervals.extend(v);
                continue;
            }
            for _ in 0..2 {
                if f.len() >= 2
                    && let Some(q) = snap(p, f[0], f[1])
                {
                    if q == f[1] {
                        f.remove(0);
                    } else {
                        f[0] = q
                    }
                }
                f.reverse()
            }
            if let Some(v) = bind(p, &f) {
                intervals.extend(v);
                out.recovered += 1
            } else if f.len() < 2 || fragment.length() < 1000. {
                out.recovered += 1
            } else {
                out.discarded += 1
            }
        }
    }
    intervals.sort_by(|a, b| a.edge.cmp(&b.edge).then(a.begin.total_cmp(&b.begin)).then(a.end.total_cmp(&b.end)));
    let mut merged = Vec::<Interval>::new();
    for item in intervals {
        if let Some(prev) = merged.last_mut()
            && prev.edge == item.edge
            && (item.begin <= prev.end || item.first == prev.last)
        {
            if item.end > prev.end {
                prev.end = item.end;
                prev.last = item.last
            }
        } else {
            merged.push(item)
        }
    }
    let position = |edge: usize, t: f64| if t == 1. { ((edge + 1) % n, 0.) } else { (edge, t) };
    let joins = |a: &Interval, b: &Interval| position(a.edge, a.end) == position(b.edge, b.begin);
    out.full = merged.len() == n && merged.iter().enumerate().all(|(i, m)| m.edge == i && m.begin == 0. && m.end == 1.);
    for item in merged {
        if let Some(run) = out.runs.last_mut()
            && joins(run.last().unwrap(), &item)
        {
            run.push(item)
        } else {
            out.runs.push(vec![item])
        }
    }
    if out.runs.len() > 1 && joins(out.runs.last().unwrap().last().unwrap(), &out.runs[0][0]) {
        let mut tail = out.runs.pop().unwrap();
        tail.append(&mut out.runs[0]);
        out.runs[0] = tail;
    }
    if !out.full && out.runs.len() == 1 {
        let a = out.runs[0][0];
        let b = *out.runs[0].last().unwrap();
        if a.first.distance_to(b.last) < 2000. {
            let (i, t) = position(b.edge, b.end);
            let (j, u) = position(a.edge, a.begin);
            let len = |i: usize| p[i].distance_to(p[(i + 1) % n]);
            let gap = if i == j && t <= u {
                (u - t) * len(i)
            } else {
                let mut d = (1. - t) * len(i);
                let mut k = (i + 1) % n;
                while d < 1000. && k != j {
                    d += len(k);
                    k = (k + 1) % n
                }
                d + u * len(j)
            };
            out.full = gap < 1000.
                || (i + 1) % n == j && a.first.distance_to(p[j]) < 1000. && b.last.distance_to(p[j]) < 1000.;
        }
    }
    out
}
#[derive(Clone, Copy, PartialEq)]
pub enum Strong {
    Left,
    Center,
    Right,
}
pub fn insert_strong(polygon: &mut Polygon, regions: &[ExPolygon], mode: Strong) -> Option<Point> {
    let result = extract(polygon, regions);
    if result.full {
        return None;
    }
    let n = polygon.points.len();
    let mut longest = -1.;
    let mut target = Point::default();
    let mut edge = 0;
    for run in result.runs {
        let length = run.iter().map(|m| m.first.distance_to(m.last)).sum::<f64>();
        let last = run.last().unwrap();
        let mut q = last.last;
        let mut e = if last.end == 1. { (last.edge + 1) % n } else { last.edge };
        if mode == Strong::Left {
            q = run[0].first;
            e = run[0].edge
        }
        if mode == Strong::Center {
            let mut left = length * 0.5;
            for m in &run {
                let d = m.first.distance_to(m.last);
                if left <= d && d > 0. {
                    q = m.first + (m.last - m.first).mul_trunc(left / d);
                    e = m.edge;
                    break;
                }
                left -= d;
            }
        }
        if length > longest || length == longest && (q.y > target.y || q.y == target.y && q.x < target.x) {
            target = q;
            longest = length;
            edge = e
        }
    }
    if longest < 0. {
        return None;
    }
    let i = crate::paint::insert(polygon, edge, target);
    let p = &mut polygon.points;
    let q = p[i];
    for forward in [true, false] {
        let e = if forward { i } else { (i + p.len() - 1) % p.len() };
        let d = p[(e + 1) % p.len()] - p[e];
        let len = d.norm_squared().sqrt();
        if len >= 2000. {
            let off = Point::new((1000. * (d.x as f64 / len)) as i64, (1000. * (d.y as f64 / len)) as i64);
            p.insert(e + 1, if forward { q + off } else { q - off });
        }
    }
    Some(q)
}
