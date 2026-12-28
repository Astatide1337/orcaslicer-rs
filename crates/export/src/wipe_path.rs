//! GCode/WipePathHelpers.cpp
use orca_geometry::*;
use orca_toolpath::{ExtrusionEntity, ExtrusionPath, ExtrusionRole};

#[derive(Default)]
pub struct WipeInwardSupport {
    pub printed_lines: Vec<Line>,
    pub inner_lines: Vec<Line>,
    pub inner_lines_complete: bool,
}
impl WipeInwardSupport {
    pub fn append(&mut self, e: &ExtrusionEntity) {
        if let Some(p) = e.as_polyline() {
            self.printed_lines.extend(p.lines());
            if !self.inner_lines_complete && e.paths().iter().any(|p| p.role == ExtrusionRole::Perimeter) {
                self.inner_lines.extend(p.lines())
            }
        }
    }
}

type V = [f64; 2];
fn v(p: Point) -> V {
    [p.x as f64, p.y as f64]
}
fn point([x, y]: V) -> Point {
    Point::new(x as Coord, y as Coord)
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1]]
}
fn mul(a: V, t: f64) -> V {
    [a[0] * t, a[1] * t]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn norm(a: V) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: V) -> V {
    let n = norm(a);
    if n == 0. { a } else { [a[0] / n, a[1] / n] }
}
fn left(a: V) -> V {
    [-a[1], a[0]]
}
fn shift(p: Point, d: V) -> Point {
    point(add(v(p), d))
}

pub fn sample_path_at_distance(paths: &[ExtrusionPath], forward: bool, mut distance: f64, scale: Scale) -> Point {
    let mut result = None;
    for i in 0..paths.len() {
        let p = &paths[if forward { i } else { paths.len() - 1 - i }].polyline.points;
        let at = |j: usize| p[if forward { j } else { p.len() - 1 - j }].xy();
        if !p.is_empty() {
            result.get_or_insert(at(0));
        }
        for j in 1..p.len() {
            if distance <= 0. {
                return result.unwrap();
            }
            let (a, b) = (at(j - 1), at(j));
            let l = a.distance_to(b);
            if l < scale.scaled_epsilon() {
                continue;
            }
            if distance <= l {
                return shift(a, mul(v(b - a), distance / l));
            }
            distance -= l;
            result = Some(b)
        }
    }
    result.unwrap_or_default()
}
pub fn wipe_offset_direction(ccw: bool, hole: bool) -> i32 {
    if ccw == hole { -1 } else { 1 }
}
pub fn wipe_on_loops_destination(
    paths: &[ExtrusionPath],
    diameter: f64,
    ccw: bool,
    hole: bool,
    scale: Scale,
) -> Option<Point> {
    let seam = paths.first()?.polyline.points.first()?.xy();
    if diameter <= 0. {
        return None;
    }
    let d = diameter.min(paths.iter().map(ExtrusionPath::length).sum::<f64>() * 0.25);
    let a = sample_path_at_distance(paths, ccw != hole, d, scale);
    let b = sample_path_at_distance(paths, ccw == hole, d, scale);
    if a == b || a == seam || b == seam {
        return None;
    }
    let angle = seam.ccw_angle(a, b) / 3.;
    if !(0.01..=std::f64::consts::TAU / 3. - 0.01).contains(&angle) {
        return None;
    }
    Some(
        sample_path_at_distance(paths, true, d.min(0.2 * diameter), scale)
            .rotated_about(angle * wipe_offset_direction(ccw, hole) as f64, seam),
    )
}

fn backtracks(p: &[Point], start: Point, e: f64) -> bool {
    p.len() >= 3 && (p[1] - start).dot(p[2] - p[1]) < -4. * e * p[2].distance_to(p[1])
}
fn stored(mut path: Polyline, seam: Point, max: f64, e: f64) -> Option<Polyline> {
    let len = path.length();
    if len <= e || max <= e {
        return None;
    }
    if len - max > e {
        path.clip_end(len - max)
    }
    let n = path.points.len();
    if n < 2 || path.lines().any(|l| l.a == l.b) {
        return None;
    }
    path.points[0] = seam;
    path.fitting_result = vec![PathFittingData { start: 0, end: n - 1, arc: None }];
    Some(path)
}
fn offset(source: &Polyline, start: Point, end: Point, wipe: Point, d: f64, max: f64, e: f64) -> Option<Polyline> {
    if source.points.first() != Some(&start) || max <= e {
        return None;
    }
    let prev = if start == end { *source.points.iter().rev().find(|&&p| p != start)? } else { end };
    let length = source.length();
    if length <= e {
        return None;
    }
    let mut take = max.min(length);
    loop {
        let mut s = source.clone();
        if length - take > e {
            s.clip_end(length - take)
        }
        s.points.insert(0, prev);
        s.points.dedup();
        if s.points.len() < 3 {
            return None;
        }
        let mut out = vec![wipe];
        let normal = |a: V| if norm(a) > e { mul(left(a), d / norm(a)) } else { [0.; 2] };
        for (i, w) in s.points.windows(3).enumerate() {
            let (a, b) = (v(w[1] - w[0]), v(w[2] - w[1]));
            if dot(a, b) / (norm(a) * norm(b)) < -0.99 {
                return None;
            }
            let den = 1. + dot(unit(a), unit(b));
            let join = mul(left(add(unit(a), unit(b))), d / den);
            if den <= EPSILON || norm(join) > 3. * d.abs() {
                let (x, y) = (shift(w[1], normal(a)), shift(w[1], normal(b)));
                if i > 0 && x != y {
                    out.push(x)
                }
                out.push(y)
            } else {
                out.push(shift(w[1], join))
            }
        }
        let n = s.points.len();
        out.push(shift(s.points[n - 1], normal(v(s.points[n - 1] - s.points[n - 2]))));
        if start != end && backtracks(&out, wipe, e) {
            if wipe == end {
                return None;
            }
            if wipe != start && !backtracks(&out, end, e) {
                let mut i = 1;
                while i + 1 < out.len() {
                    let edge = out[i + 1] - out[i];
                    let proj = (wipe - out[i]).dot(edge);
                    if proj <= 0. {
                        break;
                    }
                    if proj < edge.norm_squared() {
                        out[i] = shift(out[i], mul(v(edge), proj / edge.norm_squared()));
                        break;
                    }
                    i += 1;
                }
                out.drain(1..i);
            }
        }
        let actual = Polyline::new(out);
        let len = actual.length();
        if len + e < max && length - take > e {
            let next = length.min(take + (max - len).max(2. * e));
            if next - take <= e {
                return None;
            }
            take = next;
        } else {
            return stored(actual, start, max, e);
        }
    }
}

#[derive(Clone, Copy)]
pub struct Wipe {
    pub seam_start: Point,
    pub seam_end: Point,
    pub wipe_start: Point,
    pub direction: i32,
    pub offset: f64,
    pub max_length: f64,
    pub scale: Scale,
}
pub fn offset_wipe_path(p: &mut Polyline, w: Wipe) -> bool {
    if let Some(q) = offset(
        p,
        w.seam_start,
        w.seam_end,
        w.wipe_start,
        w.direction as f64 * w.offset,
        w.max_length,
        w.scale.scaled_epsilon(),
    ) {
        *p = q;
        true
    } else {
        false
    }
}

pub struct Walls<'a> {
    lines: &'a [Line],
    tree: ScaledLines,
}
impl<'a> Walls<'a> {
    pub fn new(lines: &'a [Line]) -> Self {
        Self { lines, tree: ScaledLines::new(lines.iter().copied()) }
    }
    fn nearest(&self, p: Point) -> Option<(usize, f64, V)> {
        let i = self.tree.closest(p)?;
        let l = self.lines[i];
        let (d, q) = l.closest(p, false);
        Some((i, d.sqrt(), v(q)))
    }
    fn distance(&self, p: Point) -> f64 {
        self.nearest(p).map_or(f64::INFINITY, |x| x.1)
    }
    fn supported(&self, a: Point, b: Point, r: f64, e: f64) -> bool {
        let m = point(mul(add(v(a), v(b)), 0.5));
        let Some((i, d, _)) = self.nearest(m) else { return false };
        if d > r {
            return false;
        }
        let l = self.lines[i];
        (l.distance_to(a) <= r && l.distance_to(b) <= r)
            || (self.distance(a) <= r
                && self.distance(b) <= r
                && a.distance_to(b) > e
                && self.supported(a, m, r, e)
                && self.supported(m, b, r, e))
    }
    fn direction(&self, p: &[Point], origin: Point, gap: bool, r: f64, e: f64) -> Option<V> {
        let mut q = p[0];
        if gap {
            let mut rem = 2. * r;
            for &b in &p[1..] {
                let l = q.distance_to(b);
                if l <= e {
                    continue;
                }
                if rem <= l {
                    q = shift(q, mul(v(b - q), rem / l));
                    break;
                }
                rem -= l;
                q = b
            }
        }
        let (i, _, near) = self.nearest(q)?;
        let line = self.lines[i];
        let mut d = sub(near, v(q));
        if gap && line.length() > e {
            let t = unit(v(line.vector()));
            let normal = sub(d, mul(t, dot(d, t)));
            if norm(normal) > e {
                d = normal
            }
        }
        if norm(d) <= e {
            return None;
        }
        if !gap {
            return Some(d);
        }
        let limit = 3. * r + 4. * e;
        let local = v(line.closest(origin, false).1 - origin);
        let mut best = (norm(local) > e && norm(local) <= limit).then_some(local);
        let mut score = f64::INFINITY;
        for i in self.tree.all_in_radius_squared(origin, limit * limit) {
            let (dist, b) = self.lines[i].closest(origin, false);
            let delta = v(b - origin);
            let alignment = dot(unit(delta), unit(d));
            if dist.sqrt() > e && alignment >= 0.5 && dist.sqrt() / alignment < score {
                score = dist.sqrt() / alignment;
                best = Some(delta)
            }
        }
        best
    }
}
pub fn wipe_path_support_score(
    p: &Polyline,
    wipe: Point,
    target: &Walls,
    all: &Walls,
    r: f64,
    scale: Scale,
) -> Option<f64> {
    let e = scale.scaled_epsilon();
    if p.points.len() < 2 || r <= 0. || target.distance(wipe) > 3. * r + 4. * e {
        return None;
    }
    let mut a = wipe;
    for &b in &p.points[1..] {
        if !all.supported(a, b, r + 4. * e, e) {
            return None;
        }
        a = b
    }
    Some(target.distance(p.points[1]))
}
#[allow(clippy::too_many_arguments)]
pub fn wipe_path_stays_on_material_side(
    p: &Polyline,
    start: Point,
    dir: V,
    target: &Walls,
    current: &Walls,
    d: f64,
    clear: bool,
    scale: Scale,
) -> bool {
    let e = scale.scaled_epsilon();
    let lines = current.lines;
    if p.points.len() < 2 || norm(dir) <= EPSILON || d <= e {
        return false;
    }
    let mut a = p.points[1];
    let initial = v(a - start);
    if norm(initial) <= e || dot(unit(initial), unit(dir)) < 0.5 {
        return false;
    }
    let normal = |l: Line| if l.length() <= e { [0.; 2] } else { unit(left(v(l.vector()))) };
    let valid = |q: Point| {
        let Some((i, dist, near)) = current.nearest(q) else { return false };
        let l = lines[i];
        let prev = lines[(i + lines.len() - 1) % lines.len()];
        let next = lines[(i + 1) % lines.len()];
        let mut n = normal(l);
        if norm(sub(near, v(l.a))) <= e && prev.b == l.a {
            n = add(n, normal(prev))
        }
        if norm(sub(near, v(l.b))) <= e && next.a == l.b {
            n = add(n, normal(next))
        }
        if norm(n) <= EPSILON {
            return false;
        }
        let Some((_, _, s)) = target.nearest(point(near)) else { return false };
        let side = dot(sub(s, near), unit(n));
        side.abs() > 4. * e
            && dot(sub(v(q), near), unit(n)) * side.signum() >= -4. * e
            && (!clear || dist + 4. * e >= d - (4. * e).max(0.25 * d))
    };
    if !valid(a) {
        return false;
    }
    for &b in &p.points[2..] {
        let steps = ((a.distance_to(b) / d).ceil() as usize).max(1);
        for j in 1..=steps {
            if !valid(shift(a, mul(v(b - a), j as f64 / steps as f64))) {
                return false;
            }
        }
        a = b;
    }
    true
}
struct Candidate {
    path: Polyline,
    score: f64,
    len: f64,
}
pub fn offset_wipe_path_toward_support(
    p: &mut Polyline,
    w: Wipe,
    target: &[Line],
    printed: &[Line],
    current: &[Line],
    r: f64,
) -> bool {
    let Wipe { seam_start: a, seam_end: b, wipe_start: q, direction, offset: dist, max_length: max, scale } = w;
    let e = scale.scaled_epsilon();
    let gap = a != b;
    if p.points.len() < 2 || current.is_empty() || r <= e || max <= e || dist <= e {
        return false;
    }
    let tol = |x: f64| (4. * e).max(0.1 * x);
    let pad = (max + 6. * r) as Coord;
    let close = |l: &&Line| {
        l.a.x.max(l.b.x) >= a.x.min(b.x).min(q.x) - pad
            && l.a.x.min(l.b.x) <= a.x.max(b.x).max(q.x) + pad
            && l.a.y.max(l.b.y) >= a.y.min(b.y).min(q.y) - pad
            && l.a.y.min(l.b.y) <= a.y.max(b.y).max(q.y) + pad
    };
    let mut targets: Vec<_> = target.iter().filter(close).copied().collect();
    if !gap {
        let pts = &p.points;
        if pts.len() < 4 || pts.first() != pts.last() {
            return false;
        }
        let Some(&x) = pts[1..].iter().find(|&&x| x != a) else { return false };
        let Some(&y) = pts[..pts.len() - 1].iter().rev().find(|&&x| x != a) else { return false };
        let n = mul(left(add(unit(v(x - a)), unit(v(a - y)))), direction as f64);
        if norm(n) <= EPSILON {
            return false;
        }
        targets.retain(|l| dot(v(l.closest(a, false).1 - a), n) > e);
    }
    let target = Walls::new(&targets);
    let Some(t) = target.direction(&p.points, b, gap, r, e) else { return false };
    let d = dist.min(norm(t));
    if d <= e {
        return false;
    }
    let all: Vec<_> = printed.iter().filter(close).chain(current).copied().collect();
    let all = Walls::new(&all);
    let wall = Walls::new(current);
    let validate = |path: Polyline, origin: Point, t: V, clear: bool| {
        let d = dist.min(norm(t));
        let pts = &path.points;
        if gap && backtracks(pts, q, e)
            || !wipe_path_stays_on_material_side(&path, q, unit(t), &target, &wall, d, clear && !gap, scale)
        {
            return None;
        }
        if origin != q {
            let l = Line::new(q, pts[1]);
            let (ds, x) = l.closest(origin, false);
            if ds <= tol(d) * tol(d) && x.distance_to(q) > tol(d)
                || wall.tree.intersections(l).iter().any(|x| x.distance_to(q) > tol(d))
            {
                return None;
            }
        }
        let score = wipe_path_support_score(&path, q, &target, &all, r, scale)?;
        let len = pts[1..].windows(2).fold(q.distance_to(pts[1]), |s, w| s + w[0].distance_to(w[1]));
        Some(Candidate { path, score, len })
    };
    let translated = |src: &Polyline, start: Point, t: V| {
        let delta = mul(t, dist.min(norm(t)) / norm(t));
        if norm(delta) <= e {
            return None;
        }
        let mut pts = vec![q, shift(start, delta)];
        pts.extend(src.points.iter().map(|&x| shift(x, delta)));
        pts.dedup();
        if start != b && q == b && backtracks(&pts, q, e) {
            pts = vec![q, shift(b, delta)];
            pts.dedup()
        }
        validate(stored(Polyline::new(pts), start, max, e)?, start, t, true)
    };
    let regular = |dir: i32| validate(offset(p, a, b, q, dir as f64 * d, max, e)?, a, t, true);
    let mut selected = regular(direction);
    if let Some(c) = translated(p, a, t)
        && selected.as_ref().is_none_or(|s| c.score + tol(d) < s.score)
    {
        selected = Some(c)
    }
    if selected.is_none() {
        let dest = shift(b, mul(unit(t), d));
        selected = stored(Polyline::new(vec![q, dest]), a, max, e)
            .and_then(|p| validate(p, b, t, false))
            .or_else(|| regular(-direction));
    }
    let better = |c: &Candidate, s: &Candidate, d: f64| c.len > s.len + tol(max) && c.score <= s.score + tol(d);
    if gap && p.points.last() == Some(&b) {
        let mut rev = p.clone();
        rev.reverse();
        if let Some(rt) = target.direction(&rev.points, b, true, r, e) {
            let mut reverse = translated(&rev, b, rt);
            let rd = dist.min(norm(rt));
            if reverse.as_ref().is_none_or(|s| s.len + tol(max) < max)
                && rd > e
                && let Some(mut path) = offset(&rev, b, a, q, -(direction as f64) * rd, max, e)
            {
                path.points[0] = a;
                if let Some(c) = validate(path, b, rt, true)
                    && reverse.as_ref().is_none_or(|s| better(&c, s, rd))
                {
                    reverse = Some(c)
                }
            }
            if let Some(c) = reverse
                && selected.as_ref().is_none_or(|s| better(&c, s, d))
            {
                selected = Some(c)
            }
        }
    }
    if let Some(c) = selected {
        *p = c.path;
        true
    } else {
        false
    }
}
