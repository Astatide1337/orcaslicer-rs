//! T-junctions keep their original line IDs while paths are joined in place.
use super::*;
use crate::smooth::V;
use orca_clipper2::libstdcxx_sort::sort_by;

fn v(p: Point) -> V {
    V(p.x as f64, p.y as f64)
}
fn unit(p: Point) -> V {
    let a = v(p);
    a / a.norm()
}
fn trunc(p: V) -> Point {
    Point::new(p.0 as Coord, p.1 as Coord)
}
fn segment(p: &Polyline) -> Line {
    Line::new(p.points[0], *p.points.last().unwrap())
}
// Boost.Geometry stores the index endpoints as floats, including for collision tests.
fn indexed(l: Line) -> Line {
    let q = |p: Point| Point::new(p.x as f32 as Coord, p.y as f32 as Coord);
    Line::new(q(l.a), q(l.b))
}
fn distance(p: Point, l: Line) -> f64 {
    let p = v(indexed(Line::new(p, p)).a);
    let a = v(l.a);
    let d = v(l.vector());
    let t = (p - a).dot(d) / d.dot(d);
    let r = p - (a + d * t.clamp(0., 1.));
    r.dot(r)
}
fn d2(a: Point, b: Point) -> f64 {
    let d = v(a - b);
    d.dot(d)
}
fn ends(l: Line, p: Point) -> f64 {
    d2(l.a, p).min(d2(l.b, p))
}
fn root(parent: &[usize], mut i: usize) -> usize {
    while parent[i] != i {
        i = parent[i]
    }
    i
}
#[derive(Clone, Copy)]
struct Joint {
    base: usize,
    src: usize,
    path: usize,
    p: Point,
    front: bool,
    left: bool,
    used: bool,
}
impl Joint {
    fn update(&mut self, paths: &[Polyline], parent: &[usize]) {
        self.path = root(parent, self.path);
        self.front = paths[self.path].points.first() == Some(&self.p)
    }
    fn fresh(self, paths: &[Polyline]) -> bool {
        !self.used && !paths[self.path].points.is_empty()
    }
    fn other(self, paths: &[Polyline]) -> Option<Line> {
        let p = &paths[self.path].points;
        let n = p.len();
        (n >= 3).then(|| if self.front { Line::new(p[1], p[2]) } else { Line::new(p[n - 2], p[n - 3]) })
    }
    fn shift(self, l: Line, dir: V, d: f64) -> Line {
        let delta = trunc(V(-dir.1, dir.0) * if self.left { d } else { -d });
        Line::new(l.a + delta, l.b + delta)
    }
}
struct Hooks {
    src: Vec<Line>,
    index: Vec<(usize, Line)>,
    offset: f64,
    trim: f64,
    eps: f64,
    length: f64,
    max: f64,
}
impl Hooks {
    fn offset_line(&self, j: Joint, l: Line) -> Line {
        let mut l = j.shift(l, unit(self.src[j.base].vector()), self.offset);
        l.extend((self.offset * 1.16).trunc());
        l
    }
    fn add(&self, j: Joint, paths: &mut [Polyline]) {
        if self.length < self.eps {
            return;
        }
        let base = self.src[j.base];
        let Some(start) = self.src[j.src].intersection(self.offset_line(j, base)) else { return };
        let other = j.other(paths);
        let dir = unit(base.vector());
        let delta = trunc(dir * (self.length + 1.16 * self.trim));
        let limit = |end: Point, dir: V| {
            let hook = Line::new(start, end);
            let query = indexed(hook);
            let mut len = self.length;
            for &(id, l) in &self.index {
                if id == j.src || query.intersection(l).is_none() {
                    continue;
                }
                let mut t = v(l.a - start).cross(v(l.vector())) / dir.cross(v(l.vector()));
                if id < self.src.len() {
                    t -= self.trim * dir.cross(unit(l.vector())).abs()
                }
                len = len.min(t);
            }
            if let Some(l) = other
                && let Some(p) = l.intersection(hook)
            {
                len = len.min(v(p - start).dot(dir) - self.trim * dir.cross(unit(l.vector())).abs())
            }
            len.max(0.)
        };
        let f = limit(start + delta, dir);
        let b = if f < self.length - self.eps { limit(start - delta, dir * -1.) } else { 0. };
        let end = start + trunc(dir * if f > b { f } else { -b });
        let p = &mut paths[j.path].points;
        if j.front {
            p[0] = start;
            p.insert(0, end)
        } else {
            *p.last_mut().unwrap() = start;
            p.push(end)
        }
    }
    fn join(&self, a: Joint, b: Joint, paths: &mut [Polyline], parent: &mut [usize]) -> bool {
        let offset = self.offset_line(a, Line::new(a.p, b.p));
        let (Some(mut p), Some(mut q)) = (self.src[a.src].intersection(offset), self.src[b.src].intersection(offset))
        else {
            return false;
        };
        let link = Line::new(p, q);
        let query = indexed(link);
        if d2(p, q) > self.max * self.max
            || self.index.iter().any(|&(i, l)| i != a.src && i != b.src && query.intersection(l).is_some())
        {
            return false;
        }
        if a.path == b.path {
            if !a.front {
                std::mem::swap(&mut p, &mut q)
            }
            let pts = &mut paths[a.path].points;
            pts[0] = p;
            *pts.last_mut().unwrap() = q;
            pts.insert(0, q);
        } else {
            if [a, b].iter().any(|j| j.other(paths).and_then(|l| l.intersection(link)).is_some()) {
                return false;
            }
            let cut = a.shift(link, unit(self.src[a.base].vector()), self.trim);
            let trim =
                |j: Joint| if paths[j.path].points.len() == 3 { j.other(paths)?.intersection(cut) } else { None };
            let (x, y) = (trim(a), trim(b));
            let mut first = std::mem::take(&mut paths[a.path].points);
            let mut second = std::mem::take(&mut paths[b.path].points);
            if a.front {
                first.reverse()
            }
            if !b.front {
                second.reverse()
            }
            if let Some(x) = x {
                first[0] = x
            }
            *first.last_mut().unwrap() = p;
            second[0] = q;
            first.append(&mut second);
            if let Some(y) = y {
                *first.last_mut().unwrap() = y
            }
            let lo = a.path.min(b.path);
            paths[lo].points = first;
            parent[a.path.max(b.path)] = lo;
        }
        true
    }
    fn process(&self, group: &mut [Joint], paths: &mut [Polyline], parent: &mut [usize]) {
        let dir = v(self.src[group[0].base].vector());
        let at = |j: &Joint| dir.dot(v(j.p));
        sort_by(group, |a, b| at(a).total_cmp(&at(b)));
        for i in 0..group.len() {
            let n = group.len();
            for j in &mut group[i.saturating_sub(1)..n.min(i + 2)] {
                j.update(paths, parent)
            }
            let a = group[i];
            if !a.fresh(paths) {
                continue;
            }
            if n > 1 {
                let next = i == 0
                    || i + 1 < n
                        && group[i + 1].fresh(paths)
                        && (!group[i - 1].fresh(paths) || at(&group[i + 1]) - at(&a) < at(&a) - at(&group[i - 1]));
                let k = if next { i + 1 } else { i - 1 };
                if group[k].fresh(paths) && self.join(a, group[k], paths, parent) {
                    group[k].used = true;
                    group[i].used = true;
                    continue;
                }
            }
            self.add(a, paths);
            group[i].used = true
        }
    }
}
pub(super) fn connect(paths: &mut Vec<Polyline>, region: &ExPolygon, f: &Fill, params: FillParams) {
    let width = f.scale.scale(f.spacing);
    let offset = (width * 0.81) as f32 as f64;
    let trim = (width * 0.375) as f32 as f64;
    let eps = f.scale.scaled_epsilon();
    let mut touching = vec![];
    let mut index: Vec<(usize, Line)> = vec![];
    for i in 0..paths.len() {
        let l = segment(&paths[i]);
        for (e, p, q) in [(0, l.a, l.b), (1, l.b, l.a)] {
            let Some((k, &(j, _))) = index.iter().enumerate().min_by_key(|(_, (_, l))| distance(p, *l).to_bits())
            else {
                continue;
            };
            let other = segment(&paths[j]);
            let d = ends(other, p);
            if d < 1200. * 1200. && ends(other, q) > d {
                if unit(q - p).dot(unit(other.vector())).abs() > 0.99f32 as f64 {
                    index.remove(k);
                    paths[i].points[e] = if d == d2(other.a, p) { other.b } else { other.a };
                    paths[j].points.clear()
                } else {
                    touching.push((j, i))
                }
            }
        }
        index.push((i, indexed(segment(&paths[i]))))
    }
    touching.sort_unstable();
    touching.dedup();
    let src: Vec<_> = paths.iter().map(|p| if p.points.is_empty() { Line::default() } else { segment(p) }).collect();
    let mut joints = vec![];
    for (i, &l) in src.iter().enumerate() {
        if paths[i].points.is_empty() {
            continue;
        }
        let lookup = |p: Point| {
            let &(j, _) = index
                .iter()
                .filter(|&&(j, _)| {
                    let d = v(src[j].vector());
                    let t = v(p - src[j].a).dot(d);
                    j != i && t > eps && t < d.dot(d) - eps
                })
                .min_by_key(|&&(_, s)| distance(p, s).to_bits())?;
            (!paths[j].points.is_empty()
                && segment(&paths[j]).distance_to_squared(p) <= 1e6
                && touching.binary_search(&(i.min(j), i.max(j))).is_err())
            .then_some(j)
        };
        let pair = [lookup(l.a), lookup(l.b)];
        let count = pair.iter().flatten().count();
        if count == 0 {
            continue;
        }
        let threshold =
            offset * (count as f64 / (std::f64::consts::PI / 6.).cos() + if count == 1 { 1.5 } else { 0.5 }) + eps;
        if l.length() < threshold {
            paths[i].points.clear();
            continue;
        }
        for (k, base) in pair.into_iter().enumerate() {
            let Some(base) = base else { continue };
            let p = paths[i].points[k];
            let dir = paths[i].points[1 - k] - p;
            if l.length() > threshold + offset {
                joints.push(Joint {
                    base,
                    src: i,
                    path: i,
                    p,
                    front: k == 0,
                    left: v(src[base].vector()).cross(v(dir)) > 0.,
                    used: false,
                })
            } else {
                paths[i].points[k] += trunc(unit(dir) * (trim * 1.155))
            }
        }
    }
    let mut i = 0;
    while i < joints.len() {
        if paths[joints[i].base].points.is_empty() {
            joints.swap_remove(i);
        } else {
            i += 1
        }
    }
    let key = |j: &Joint| (j.base, j.left);
    sort_by(&mut joints, |a, b| key(a).cmp(&key(b)));
    index.extend(region.lines().enumerate().map(|(i, l)| (i + src.len(), indexed(l))));
    let hooks = Hooks {
        src,
        index,
        offset,
        trim,
        eps,
        length: f.scale.scale(params.anchor_length as f64),
        max: f.scale.scale(params.anchor_length_max as f64),
    };
    let mut parent: Vec<_> = (0..paths.len()).collect();
    for (a, b) in touching.into_iter().rev() {
        let b = root(&parent, b);
        if a == b || paths[a].points.is_empty() || paths[b].points.is_empty() {
            continue;
        }
        let x = segment(&paths[a]);
        let y = segment(&paths[b]);
        if ends(y, x.a) < ends(y, x.b) {
            paths[a].points.reverse()
        }
        let p = *paths[a].points.last().unwrap();
        let mut tail = std::mem::take(&mut paths[b].points);
        if d2(p, y.b) <= d2(p, y.a) {
            tail.reverse()
        }
        let sum = p + tail[0];
        *paths[a].points.last_mut().unwrap() = Point::new(sum.x / 2, sum.y / 2);
        paths[a].points.extend_from_slice(&tail[1..]);
        parent[b] = a;
    }
    for group in joints.chunk_by_mut(|a, b| key(a) == key(b)) {
        hooks.process(group, paths, &mut parent)
    }
    paths.retain(|p| !p.points.is_empty())
}
