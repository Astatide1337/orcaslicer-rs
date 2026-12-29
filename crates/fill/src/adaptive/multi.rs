//! Re-route crossing bundles in three sweep directions, then trim the
//! terminal arms in dependency order to leave room for their neighbors.
use super::*;
use crate::smooth::V;
use orca_clipper2::libstdcxx_sort::sort_by;
mod profile;
struct Stroke {
    a: V,
    b: V,
    family: usize,
    lin: V,
    j: Vec<usize>,
}
struct Joint {
    p: V,
    lines: Vec<usize>,
    pairs: Vec<(usize, usize)>,
    bends: Vec<Option<(usize, usize)>>,
}
#[derive(Default)]
struct Path {
    pts: Vec<V>,
    lines: Vec<usize>,
    j: Vec<usize>,
    turn: Vec<f64>,
    cuts: Vec<Vec<V>>,
    pushes: Vec<(V, usize)>,
    start: Option<usize>,
    end: Option<usize>,
}
fn dir(i: usize) -> V {
    match i {
        0 => V(1., 0.),
        1 => V(0.5, 0.5 * 3f64.sqrt()),
        _ => V(0.5, -0.5 * 3f64.sqrt()),
    }
}
fn clipped(l: Line, bb: BoundingBox) -> Option<(V, V)> {
    let a = V(l.a.x as f64, l.a.y as f64);
    let v = V(l.b.x as f64, l.b.y as f64) - a;
    let (mut lo, mut hi) = (0f64, 1f64);
    for (p, q) in [
        (-v.0, a.0 - bb.min.x as f64),
        (v.0, bb.max.x as f64 - a.0),
        (-v.1, a.1 - bb.min.y as f64),
        (v.1, bb.max.y as f64 - a.1),
    ] {
        if p == 0. {
            if q < 0. {
                return None;
            }
        } else if p < 0. {
            lo = lo.max(q / p)
        } else {
            hi = hi.min(q / p)
        }
    }
    (lo <= hi).then(|| (a + v * lo, a + v * hi))
}
impl Stroke {
    fn along(&self, p: V) -> f64 {
        dir(self.family).dot(p - self.a)
    }
    fn len(&self) -> f64 {
        (self.b - self.a).norm()
    }
    fn crosses(&self, p: V, eps: f64) -> bool {
        let t = self.along(p);
        t > eps && t < self.len() - eps
    }
}
fn joints(lines: &mut [Stroke], eps: f64) -> Vec<Joint> {
    let mut hits = vec![];
    let mut order: Vec<_> = (0..lines.len()).collect();
    sort_by(&mut order, |&a, &b| lines[a].a.0.partial_cmp(&lines[b].a.0).unwrap());
    for (k, &i) in order.iter().enumerate() {
        let a = &lines[i];
        for &j in &order[k + 1..] {
            let b = &lines[j];
            if b.a.0 > a.b.0 + eps {
                break;
            }
            if a.family == b.family {
                continue;
            }
            let x = (b.lin.1 - a.lin.1) / (a.lin.0 - b.lin.0);
            let p = V(x, a.lin.0 * x + a.lin.1);
            if [a, b].iter().all(|l| l.along(p) > -eps && l.along(p) < l.len() + eps) {
                hits.push((p, i, j))
            }
        }
    }
    sort_by(&mut hits, |a, b| a.0.0.partial_cmp(&b.0.0).unwrap());
    let mut out: Vec<Joint> = vec![];
    for (p, i, j) in hits {
        let k = out
            .iter()
            .enumerate()
            .rev()
            .take_while(|(_, v)| v.p.0 > p.0 - eps)
            .find(|(_, v)| (v.p.1 - p.1).abs() < eps)
            .map(|(k, _)| k)
            .unwrap_or_else(|| {
                out.push(Joint { p, lines: vec![], pairs: vec![], bends: vec![] });
                out.len() - 1
            });
        for n in [i, j] {
            if !out[k].lines.contains(&n) {
                out[k].lines.push(n)
            }
        }
    }
    for l in lines.iter_mut() {
        l.j.clear()
    }
    for (k, v) in out.iter().enumerate() {
        for &i in &v.lines {
            lines[i].j.push(k)
        }
    }
    out
}
fn routes(lines: &mut [Stroke], eps: f64, width: f64) -> (Vec<Joint>, Vec<Path>) {
    let mut js = joints(lines, eps);
    for _ in 0..3 {
        let mut touched = vec![false; lines.len()];
        let mut changed = false;
        for (ji, j) in js.iter().enumerate() {
            if j.lines.len() != 2 || j.lines.iter().any(|&i| touched[i] || !lines[i].crosses(j.p, eps)) {
                continue;
            }
            let mut dead = (f64::MAX, 0, false, 0);
            for &i in &j.lines {
                let l = &lines[i];
                let at = l.j.iter().position(|&x| x == ji).unwrap();
                let t = l.along(j.p);
                if let Some(&next) = l.j.get(at + 1)
                    && l.len() - l.along(js[next].p) < eps
                    && l.len() - t < dead.0
                {
                    dead = (l.len() - t, i, true, next)
                }
                if at > 0 && l.along(js[l.j[at - 1]].p) < eps && t < dead.0 {
                    dead = (t, i, false, l.j[at - 1])
                }
            }
            if dead.0 >= 2. * width {
                continue;
            }
            if dead.2 {
                lines[dead.1].b = j.p
            } else {
                lines[dead.1].a = j.p
            }
            for &i in &js[dead.3].lines {
                touched[i] = true
            }
            changed = true
        }
        if !changed {
            break;
        }
        js = joints(lines, eps)
    }
    for j in &mut js {
        let mut left: Vec<_> = j.lines.iter().copied().filter(|&i| lines[i].crosses(j.p, eps)).collect();
        let mut right = left.clone();
        sort_by(&mut left, |&a, &b| lines[b].lin.0.partial_cmp(&lines[a].lin.0).unwrap());
        sort_by(&mut right, |&a, &b| lines[a].lin.0.partial_cmp(&lines[b].lin.0).unwrap());
        j.pairs = left.into_iter().zip(right).collect();
        j.bends.resize(j.pairs.len(), None)
    }
    let mut paths = vec![];
    for (i, l) in lines.iter().enumerate() {
        let start = l.j.first().copied().filter(|&j| l.along(js[j].p) <= eps);
        let mut path = Path { start, ..Default::default() };
        let mut cur = i;
        let p = start.map_or(l.a, |j| js[j].p);
        let mut x = p.0;
        path.pts.push(p);
        path.lines.push(i);
        loop {
            let Some(&ji) = lines[cur].j.iter().find(|&&j| js[j].p.0 > x + 0.25 * eps) else {
                path.pts.push(lines[cur].b);
                break;
            };
            let j = &mut js[ji];
            let Some(k) = j.pairs.iter().position(|v| v.0 == cur) else {
                path.pts.push(j.p);
                path.end = Some(ji);
                break;
            };
            let next = j.pairs[k].1;
            if next != cur {
                j.bends[k] = Some((paths.len(), path.j.len()));
                path.pts.push(j.p);
                path.lines.push(next);
                path.j.push(ji);
                path.turn.push(if lines[next].lin.0 > lines[cur].lin.0 { 1. } else { -1. });
                cur = next
            }
            x = j.p.0
        }
        path.cuts.resize(path.j.len(), vec![]);
        paths.push(path)
    }
    for j in &js {
        if j.pairs.len() < 2 {
            continue;
        }
        let (Some((lo, lb)), Some((hi, hb))) = (j.bends[0], *j.bends.last().unwrap()) else { continue };
        let &(a, b) = j.pairs.last().unwrap();
        let n = dir(lines[b].family) - dir(lines[a].family);
        let n = n / n.norm();
        let cut = |d| {
            let q = j.p + n * d;
            let s = -n.0 / n.1;
            V(s, q.1 - s * q.0)
        };
        if j.pairs.len() == 3 {
            paths[lo].cuts[lb].push(cut(-width));
            paths[hi].cuts[hb].push(cut(width));
            continue;
        }
        let sharp = lines[a].family != 0 && lines[b].family != 0;
        let room = |p: &Path, b: usize, sign: f64| {
            let mut c = f64::MAX;
            for k in [b.wrapping_sub(1), b + 1] {
                if sharp && k < p.j.len() && p.turn[k] == -sign {
                    c = c.min(sign * n.dot(js[p.j[k]].p - j.p))
                }
            }
            if b == 0 && p.start.is_some() {
                c = c.min(sign * n.dot(p.pts[0] - j.p))
            }
            if b + 1 == p.j.len() && p.end.is_some() {
                c = c.min(sign * n.dot(*p.pts.last().unwrap() - j.p))
            }
            c.max(0.)
        };
        let l = room(&paths[lo], lb, -1.);
        let h = room(&paths[hi], hb, 1.);
        let mut dl = 0.5 * width;
        if width - h <= l {
            dl = dl.clamp(width - h, l)
        } else if l + h > 0. {
            dl = width * l / (l + h)
        }
        let dh = width - dl;
        paths[lo].cuts[lb].push(cut(-dl));
        paths[hi].cuts[hb].push(cut(dh));
        if sharp {
            for (p, b, step, d) in [(lo, lb, -1isize, -dl - width), (hi, hb, 1, dh + width)] {
                for k in [b.wrapping_sub(1), b + 1] {
                    if k >= paths[p].j.len() || paths[p].turn[k] != -(step as f64) {
                        continue;
                    }
                    let w = &js[paths[p].j[k]];
                    let at = w
                        .pairs
                        .iter()
                        .position(|v| v.0 == paths[p].lines[k])
                        .unwrap_or(w.pairs.len())
                        .wrapping_add_signed(step);
                    if let Some(&Some((id, bend))) = w.bends.get(at) {
                        paths[id].pushes.push((cut(d), bend))
                    }
                }
            }
        }
    }
    (js, paths)
}
fn length(p: &[V]) -> f64 {
    p.windows(2).map(|w| (w[1] - w[0]).norm()).sum()
}
fn along(p: &[V], mut t: f64) -> (V, usize) {
    for (i, w) in p.windows(2).enumerate() {
        let d = w[1] - w[0];
        let len = d.norm();
        if t <= len {
            return (w[0] + d * if len > 0. { t / len } else { 0. }, i + 1);
        }
        t -= len
    }
    (*p.last().unwrap(), p.len() - 1)
}
fn trim_front(p: &mut Vec<V>, step: f64, blocked: impl Fn(V) -> bool) -> f64 {
    let total = length(p);
    let mut t = 0.;
    while t <= total && blocked(along(p, t).0) {
        t += step
    }
    if t > total {
        p.clear();
        return total;
    }
    if t == 0. {
        return t;
    }
    let mut lo = (t - step).max(0.);
    while t - lo > step / 256. {
        let mid = 0.5 * (lo + t);
        if blocked(along(p, mid).0) { lo = mid } else { t = mid }
    }
    let (q, i) = along(p, t);
    p.drain(..i - 1);
    p[0] = q;
    t
}
fn visit(i: usize, children: &[Vec<usize>], seen: &mut [bool], out: &mut Vec<usize>) {
    if seen[i] {
        return;
    }
    seen[i] = true;
    for &child in &children[i] {
        visit(child, children, seen, out)
    }
    out.push(i)
}
pub(super) fn multiline(
    input: &[Line],
    width: f64,
    overlap: f64,
    sweep: usize,
    bb: BoundingBox,
    scale: Scale,
) -> Vec<Polyline> {
    let eps = scale.scale(0.002);
    let angle = -(sweep as f64) * std::f64::consts::PI / 3.;
    let (s, c) = angle.sin_cos();
    let rotate = |p: V, s: f64| V(c * p.0 - s * p.1, s * p.0 + c * p.1);
    let mut pieces = [vec![], vec![], vec![]];
    for &line in input {
        let Some((a, b)) = clipped(line, bb) else { continue };
        if (b - a).norm() < 10. * eps {
            continue;
        }
        let (a, b) = (rotate(a, s), rotate(b, s));
        let angle = (b.1 - a.1).atan2(b.0 - a.0) / std::f64::consts::FRAC_PI_3;
        if (angle - angle.round()).abs() > 0.01 {
            return vec![];
        }
        let family = (angle.round() as i32).rem_euclid(3) as usize;
        let d = dir(family);
        let n = V(-d.1, d.0);
        pieces[family].push((n.dot(a), d.dot(a).min(d.dot(b)), d.dot(a).max(d.dot(b))))
    }
    let mut lines = vec![];
    for (family, ps) in pieces.iter_mut().enumerate() {
        let d = dir(family);
        let n = V(-d.1, d.0);
        let slope = d.1 / d.0;
        sort_by(ps, |a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut i = 0;
        while i < ps.len() {
            let mut j = i + 1;
            while j < ps.len() && ps[j].0 - ps[i].0 < eps {
                j += 1
            }
            sort_by(&mut ps[i..j], |a, b| a.1.partial_cmp(&b.1).unwrap());
            let c = ps[i..j].iter().map(|v| v.0 / (j - i) as f64).sum::<f64>();
            let (_, mut lo, mut hi) = ps[i];
            for next in ps[i + 1..j].iter().map(Some).chain([None]) {
                if let Some(p) = next
                    && p.1 <= hi + eps
                {
                    hi = hi.max(p.2);
                    continue;
                }
                let a = d * lo + n * c;
                lines.push(Stroke { a, b: d * hi + n * c, family, lin: V(slope, a.1 - slope * a.0), j: vec![] });
                if let Some(p) = next {
                    lo = p.1;
                    hi = p.2
                }
            }
            i = j;
        }
    }
    let (js, paths) = routes(&mut lines, eps, width);
    let geometry: Vec<_> = paths.iter().map(|p| p.profile(&lines, 4. * width)).collect();
    let mut segments = vec![];
    let mut starts = vec![];
    let mut carried = vec![vec![]; lines.len()];
    for (i, p) in geometry.iter().enumerate() {
        let mut total = 0.;
        for w in p.windows(2) {
            starts.push((i, total));
            segments.push(Linef { a: [w[0].0, w[0].1], b: [w[1].0, w[1].1] });
            total += (w[1] - w[0]).norm()
        }
        for (k, &line) in paths[i].lines.iter().enumerate() {
            carried[line].push((paths[i].pts[k].0, paths[i].pts[k + 1].0, i))
        }
    }
    let tree = AabbTreeLines::new(&segments);
    let mut children = vec![vec![]; paths.len()];
    for (i, p) in paths.iter().enumerate() {
        for (j, own) in [(p.start, p.lines[0]), (p.end, *p.lines.last().unwrap())] {
            let Some(j) = j else { continue };
            for &l in &js[j].lines {
                if l == own {
                    continue;
                }
                for &(x, y, k) in &carried[l] {
                    if k != i && x - eps <= js[j].p.0 && js[j].p.0 <= y + eps {
                        children[k].push(i)
                    }
                }
            }
        }
    }
    let mut seen = vec![false; paths.len()];
    let mut order = vec![];
    for i in 0..paths.len() {
        visit(i, &children, &mut seen, &mut order)
    }
    let mut kept: Vec<_> = geometry.iter().map(|p| (0., length(p))).collect();
    let mut trimmed = vec![vec![]; paths.len()];
    for pass in 0..3 {
        for &i in &order {
            let pts = &mut trimmed[i];
            if pass < 2 {
                pts.clone_from(&geometry[i]);
                kept[i] = (0., length(pts))
            } else if pts.is_empty() {
                continue;
            }
            for reverse in [false, true] {
                if pts.is_empty() || if reverse { paths[i].end.is_none() } else { paths[i].start.is_none() } {
                    continue;
                }
                if reverse {
                    pts.reverse()
                }
                let t = trim_front(pts, width / 32., |q| {
                    let xy = [q.0, q.1];
                    tree.all_in_radius_squared(xy, width * width).into_iter().any(|idx| {
                        let (k, start) = starts[idx];
                        if k == i {
                            return false;
                        }
                        let l = segments[idx];
                        let a = V(l.a[0], l.a[1]);
                        let d = V(l.b[0], l.b[1]) - a;
                        let len = d.norm();
                        let t0 = (kept[k].0 - start).max(0.);
                        let t1 = (kept[k].1 - start).min(len);
                        if len == 0. || t0 > t1 {
                            return false;
                        }
                        let point = |t| {
                            let p = a + d * (t / len);
                            [p.0, p.1]
                        };
                        Linef { a: point(t0), b: point(t1) }.closest_point(xy).0.sqrt() < width - overlap
                    })
                });
                if reverse {
                    kept[i].1 -= t;
                    pts.reverse()
                } else {
                    kept[i].0 += t
                }
            }
            if pts.len() < 2 || length(pts) < width {
                pts.clear();
                kept[i] = (0., -1.)
            }
        }
    }
    trimmed
        .into_iter()
        .filter(|v| !v.is_empty())
        .map(|pts| {
            Polyline::new(
                pts.into_iter()
                    .map(|p| {
                        let q = rotate(p, -s);
                        Point::rounded(q.0, q.1)
                    })
                    .collect(),
            )
        })
        .collect()
}

#[cfg(test)]
mod upstream_fill {
    //! OrcaSlicer v2.5.5, tests/fff_print/test_fill.cpp, adaptive cubic multiline junctions.
    use super::*;
    use std::{collections::BTreeMap, f64::consts::PI};

    fn point(x: f64, y: f64) -> Point {
        Point::new_scale(Scale::Standard, x, y)
    }

    fn bounds(half: f64) -> BoundingBox {
        BoundingBox::new(point(-half, -half), point(half, half))
    }

    fn assert_no_crossings(lines: &[Line]) {
        for (i, a) in lines.iter().enumerate() {
            for b in &lines[i + 1..] {
                if [a.a, a.b].iter().all(|p| ![b.a, b.b].contains(p)) {
                    assert!(a.intersection(*b).is_none(), "{a:?} crosses {b:?}");
                }
            }
        }
    }

    #[test]
    fn adaptive_cubic_paths_touch_where_they_bounce_off_each_other() {
        let scale = Scale::Standard;
        let (width, pitch, inner) = (scale.scale(0.8), scale.scale(8.), scale.scale(12.));
        let inside = |p: Point| (p.x.abs() as f64) < inner && (p.y.abs() as f64) < inner;
        for sweep in 0..3 {
            for shift in [0., 0.1, 0.5, 1., 2.5, -0.5, -1.] {
                for starting in [false, true] {
                    let mut lines = vec![];
                    for k in 0..3 {
                        let (sin, cos) = (f64::from(k) * PI / 3.).sin_cos();
                        let direction = V(cos, sin);
                        let normal = V(-sin, cos);
                        for i in -6..=6 {
                            let mid = normal * (f64::from(i) * pitch + if k == 2 { shift * width } else { 0. });
                            let start = if k == 1 && starting { -mid.1 / sin } else { -10. * pitch };
                            let to_point = |p: V| Point::new(p.0 as Coord, p.1 as Coord);
                            lines.push(Line::new(
                                to_point(mid + direction * start),
                                to_point(mid + direction * (10. * pitch)),
                            ));
                        }
                    }
                    let paths = multiline(&lines, width, 0., sweep, bounds(20.), scale);
                    assert!(!paths.is_empty());
                    let mut pieces = vec![];
                    let mut owner = vec![];
                    for (i, path) in paths.iter().enumerate() {
                        for line in path.lines() {
                            pieces.push(line);
                            owner.push(i);
                        }
                    }
                    assert_no_crossings(&pieces);
                    let tree = ScaledLines::new(pieces.iter().copied());
                    let clearance = |i| {
                        let a: Line = pieces[i];
                        tree.all_in_radius_squared(a.midpoint(), (0.5 * a.length() + 2. * width).powi(2))
                            .into_iter()
                            .filter(|&j| owner[j] != owner[i])
                            .flat_map(|j| {
                                let b: Line = pieces[j];
                                [a.distance_to(b.a), a.distance_to(b.b), b.distance_to(a.a), b.distance_to(a.b)]
                            })
                            .fold(f64::INFINITY, f64::min)
                    };
                    let closest = (0..pieces.len())
                        .filter(|&i| inside(pieces[i].midpoint()))
                        .map(clearance)
                        .fold(f64::INFINITY, f64::min);
                    assert!(closest > 0.99 * width, "{sweep} {shift} {starting}: {}", closest / width);
                    let mut widest = 0_f64;
                    for (i, a) in lines.iter().enumerate() {
                        for b in &lines[i + 1..] {
                            let Some(crossing) = a.intersection(*b).filter(|&p| inside(p)) else { continue };
                            let mut nearby: BTreeMap<_, _> = tree
                                .all_in_radius_squared(crossing, (1.2 * width).powi(2))
                                .into_iter()
                                .map(|k| (owner[k], f64::INFINITY))
                                .collect();
                            for k in tree.all_in_radius_squared(crossing, (2. * width).powi(2)) {
                                if let Some(distance) = nearby.get_mut(&owner[k]) {
                                    *distance = distance.min(clearance(k));
                                }
                            }
                            widest = nearby.into_values().fold(widest, f64::max);
                        }
                    }
                    assert!(widest < 1.02 * width, "{sweep} {shift} {starting}: {}", widest / width);
                }
            }
        }
    }

    #[test]
    fn adaptive_cubic_paths_reach_the_line_when_another_path_ends_on_them() {
        let scale = Scale::Standard;
        let width = scale.scale(0.8);
        let sin = 0.5 * 3_f64.sqrt();
        for sweep in 0..3 {
            for start in [0.3, 0.6, 1., 2.] {
                let lines = [
                    Line::new(point(-15., -30. * sin), point(15., 30. * sin)),
                    Line::new(point(0., 0.), point(30., 0.)),
                    Line::new(point(start * 0.8, 0.), point(start * 0.8 + 15., -30. * sin)),
                ];
                let paths = multiline(&lines, width, 0.1 * width, sweep, bounds(40.), scale);
                let end_along = |line: Line| {
                    paths
                        .iter()
                        .find_map(|path| {
                            let [a, b] = [path.points[0], *path.points.last().unwrap()];
                            (line.distance_to(a) < scale.scaled_epsilon()
                                && line.distance_to(b) < scale.scaled_epsilon())
                            .then(|| if a.distance_to(line.a) < b.distance_to(line.a) { a } else { b })
                        })
                        .unwrap_or_else(|| panic!("missing path end: {sweep} {start} {line:?}"))
                };
                let horizontal = end_along(lines[1]);
                let steep = end_along(lines[2]);
                let distance = lines[0].vector().cross(horizontal - lines[0].a).abs() / lines[0].length();
                assert!((distance / width - 0.9).abs() <= 0.01, "{sweep} {start}: {}", distance / width);
                assert!(lines[1].distance_to(steep) / width < 0.91, "{sweep} {start}");
                assert_no_crossings(&paths.iter().flat_map(MultiPoint::lines).collect::<Vec<_>>());
            }
        }
    }
}
