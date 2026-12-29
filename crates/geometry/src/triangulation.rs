//! Triangulation.cpp, CGAL 6.2.1 planar constrained Delaunay ordering.
use crate::{ExPolygon, Point, orient};
use std::collections::{HashMap, HashSet};

fn hilbert(ids: &mut [usize], pts: &[Point], axis: usize, x: bool, y: bool) {
    if ids.len() <= 4 {
        return;
    }
    let split = |slice: &mut [usize], axis: usize, rev: bool| {
        let mid = slice.len() / 2;
        orca_clipper2::libstdcxx_sort::nth_element_by(slice, mid, |&i, &j| {
            let k = |p: Point| if axis == 0 { p.x } else { p.y };
            let cmp = k(pts[i]).cmp(&k(pts[j]));
            if rev { cmp.reverse() } else { cmp }
        });
    };
    split(ids, axis, x);
    let (l, r) = ids.split_at_mut(ids.len() / 2);
    split(l, 1 - axis, y);
    split(r, 1 - axis, !y);
    let (a, b) = l.split_at_mut(l.len() / 2);
    let (c, d) = r.split_at_mut(r.len() / 2);
    hilbert(a, pts, 1 - axis, y, x);
    hilbert(b, pts, axis, x, y);
    hilbert(c, pts, axis, x, y);
    hilbert(d, pts, 1 - axis, !y, !x);
}
fn spatial_sort(pts: &[Point]) -> Vec<usize> {
    fn multiscale(ids: &mut [usize], pts: &[Point]) {
        let m = if ids.len() >= 16 { ids.len() / 4 } else { 0 };
        if m != 0 {
            multiscale(&mut ids[..m], pts);
        }
        hilbert(&mut ids[m..], pts, 0, false, false);
    }
    let mut ids: Vec<_> = (0..pts.len()).collect();
    let mut state = 0x1330eu64;
    for i in 1..ids.len() {
        let bucket = (1usize << 31) / (i + 1);
        loop {
            state = state.wrapping_mul(0x5deece66d).wrapping_add(11) & 0xffffffffffff;
            let j = (state >> 17) as usize / bucket;
            if j <= i {
                ids.swap(i, j);
                break;
            }
        }
    }
    multiscale(&mut ids, pts);
    ids
}

type Tri = [usize; 3];
const INF: usize = usize::MAX;
fn pos(t: Tri, v: usize) -> usize {
    t.iter().position(|&x| x == v).unwrap()
}
fn edge(t: Tri, i: usize) -> (usize, usize) {
    (t[(i + 1) % 3], t[(i + 2) % 3])
}

fn incircle(t: [Point; 3], p: Point) -> bool {
    let v = t.map(|q| [q.x as i128 - p.x as i128, q.y as i128 - p.y as i128]);
    let sign = if v.iter().flatten().all(|x| x.abs() < 1 << 30) {
        let mut s = 0i128;
        for i in 0..3 {
            let [[a, b], [c, d], [e, f]] = [v[i], v[(i + 1) % 3], v[(i + 2) % 3]];
            s += (a * a + b * b) * (c * f - d * e);
        }
        s.signum() as i8
    } else {
        use num_bigint::BigInt;
        let mut s = BigInt::from(0);
        for i in 0..3 {
            let [[a, b], [c, d], [e, f]] = [v[i], v[(i + 1) % 3], v[(i + 2) % 3]].map(|v| v.map(BigInt::from));
            s += (&a * &a + &b * &b) * (c * f - d * e);
        }
        s.cmp(&BigInt::from(0)) as i8
    };
    if sign != 0 {
        return sign > 0;
    }
    let mut order = [0, 1, 2, 3];
    order.sort_by_key(|&i| if i == 3 { p } else { t[i] });
    for i in order.into_iter().rev() {
        if i == 3 {
            return false;
        }
        let mut q = t;
        q[i] = p;
        let s = orient(q[0], q[1], q[2]);
        if s != 0 {
            return s > 0;
        }
    }
    false
}
#[derive(Default)]
struct Faces {
    slots: Vec<Tri>,
    free: Vec<usize>,
    links: HashMap<(usize, usize), (usize, usize)>,
}
impl Faces {
    fn set(&mut self, f: usize, t: Tri) {
        self.slots[f] = t;
        for i in 0..3 {
            self.links.insert(edge(t, i), (f, i));
        }
    }
    fn add(&mut self, t: Tri) -> usize {
        let f = self.free.pop().unwrap_or_else(|| {
            self.slots.push([INF; 3]);
            self.slots.len() - 1
        });
        self.set(f, t);
        f
    }
    fn adjacent(&self, f: usize, i: usize) -> (usize, usize) {
        let (a, b) = edge(self.slots[f], i);
        self.links[&(b, a)]
    }
    fn flip(&mut self, f: usize, i: usize) {
        let (g, j) = self.adjacent(f, i);
        let (mut a, mut b) = (self.slots[f], self.slots[g]);
        self.links.remove(&edge(a, i));
        self.links.remove(&edge(b, j));
        a[(i + 2) % 3] = b[j];
        b[(j + 2) % 3] = a[i];
        self.set(f, a);
        self.set(g, b);
    }
    fn split(&mut self, f: usize, v: usize) {
        let [a, b, c] = self.slots[f];
        self.add([a, v, c]);
        self.add([a, b, v]);
        self.set(f, [v, b, c]);
    }
    fn illegal(&self, f: usize, i: usize, pts: &[Point]) -> bool {
        let t = self.slots[f];
        if t.contains(&INF) {
            return false;
        }
        let other = self.slots[self.adjacent(f, i).0];
        !other.contains(&INF) && incircle(other.map(|i| pts[i]), pts[t[i]])
    }
    fn legalize(&mut self, f: usize, v: usize, pts: &[Point]) {
        let i = pos(self.slots[f], v);
        if self.illegal(f, i, pts) {
            let (g, _) = self.adjacent(f, i);
            self.flip(f, i);
            self.legalize(f, v, pts);
            self.legalize(g, v, pts);
        }
    }
    fn insert(&mut self, v: usize, mut f: usize, pts: &[Point]) -> usize {
        let side = |t: Tri, i: usize| {
            let (a, b) = edge(t, i);
            orient(pts[a], pts[b], pts[v])
        };
        // Exact location restarts the walk on the finite side of a hull edge.
        for exact in [false, true] {
            if self.slots[f].contains(&INF) {
                f = self.adjacent(f, pos(self.slots[f], INF)).0;
            }
            let mut state = 0x1330eu64;
            let mut from = None;
            let mut remaining = if exact { usize::MAX } else { 2500 };
            while !self.slots[f].contains(&INF) && remaining > 0 {
                remaining -= 1;
                state = state.wrapping_mul(0x5deece66d).wrapping_add(11) & 0xffffffffffff;
                let order = match from {
                    Some(j) if exact => {
                        if (state >> 17) & 1 == 1 {
                            [(j + 2) % 3, (j + 1) % 3, j]
                        } else {
                            [(j + 1) % 3, (j + 2) % 3, j]
                        }
                    }
                    Some(2) => [1, 0, 2],
                    _ => [2, 0, 1],
                };
                let Some(i) = order.into_iter().find(|&i| side(self.slots[f], i) < 0) else { break };
                let (g, j) = self.adjacent(f, i);
                f = g;
                from = Some(j);
            }
        }
        let t = self.slots[f];
        if t.contains(&INF) {
            let mut flips = vec![];
            for delta in [2, 1] {
                let mut g = f;
                loop {
                    g = self.adjacent(g, (pos(self.slots[g], INF) + delta) % 3).0;
                    let i = pos(self.slots[g], INF);
                    if side(self.slots[g], i) <= 0 {
                        break;
                    }
                    flips.push((g, (i + 3 - delta) % 3));
                }
            }
            self.split(f, v);
            for (g, j) in flips {
                self.flip(g, j);
            }
        } else {
            let on = (0..3).find(|&i| side(t, i) == 0).map(|i| self.adjacent(f, i));
            self.split(f, v);
            if let Some((g, j)) = on {
                self.flip(g, j);
            }
        }
        let mut g = f;
        loop {
            let next = self.adjacent(g, (pos(self.slots[g], v) + 1) % 3).0;
            self.legalize(g, v, pts);
            if next == f {
                break;
            }
            g = next;
        }
        f
    }
    fn build(pts: &[Point]) -> Option<Self> {
        let order = spatial_sort(pts);
        let &[a, b, ref rest @ ..] = order.as_slice() else { return None };
        // The first non-collinear vertex raises the dimension. The two flat
        // faces reclaimed here are reused by the next split, last freed first.
        let mut line = vec![(b, INF), (a, b), (INF, INF), (INF, a)];
        let mut rest = rest.iter().copied();
        let before = |i: usize, j: usize| (pts[i] < pts[j]) == (pts[a] < pts[b]);
        let c = loop {
            let v = rest.next()?;
            if orient(pts[a], pts[b], pts[v]) != 0 {
                break v;
            }
            let i = line
                .iter()
                .position(|&(l, r)| (l, r) != (INF, INF) && (l == INF || before(l, v)) && (r == INF || before(v, r)))?;
            let r = std::mem::replace(&mut line[i].1, v);
            if line[2] == (INF, INF) {
                line[2] = (v, r)
            } else {
                line.push((v, r));
            }
        };
        let mut s = Self::default();
        let forward = orient(pts[a], pts[b], pts[c]) > 0;
        for &(a, b) in &line {
            if a == INF && b == INF {
                s.free.push(s.slots.len());
                s.slots.push([INF; 3]);
                continue;
            }
            let f = s.slots.len();
            s.slots.push([INF; 3]);
            s.set(f, if forward { [a, b, c] } else { [b, a, c] });
        }
        let mut free = Vec::new();
        for &(a, b) in &line {
            if (a, b) == (INF, INF) {
                continue;
            }
            let f = s.free.pop().unwrap_or_else(|| {
                s.slots.push([INF; 3]);
                s.slots.len() - 1
            });
            if a != INF && b != INF {
                s.set(f, if forward { [b, a, INF] } else { [a, b, INF] });
            }
            if a == INF || b == INF {
                free.push(f);
            }
        }
        for f in free {
            s.slots[f] = [INF; 3];
            s.free.push(f);
        }
        let mut f = 0;
        for v in rest {
            f = s.insert(v, f, pts);
        }
        Some(s)
    }
}
type Edge = (usize, usize);
impl Faces {
    fn half_hole(&mut self, chain: Vec<usize>, pts: &[Point], new: &mut Vec<usize>) {
        let mut stack = Vec::new();
        for c in chain {
            while stack.len() >= 2 {
                let n = stack.len();
                let (a, b) = (stack[n - 2], stack[n - 1]);
                if orient(pts[a], pts[b], pts[c]) >= 0 {
                    break;
                }
                new.push(self.add([a, c, b]));
                stack.pop();
            }
            stack.push(c);
        }
    }

    fn constrain(&mut self, a: usize, b: usize, pts: &[Point], fixed: &mut HashSet<Edge>) {
        if a == b {
            return;
        }
        if self.links.contains_key(&(a, b)) {
            fixed.insert((a, b));
            return;
        }
        let side = |v: usize| orient(pts[a], pts[b], pts[v]);
        let Some((mut f, mut i)) = self.slots.iter().enumerate().find_map(|(f, &t)| {
            if t.contains(&INF) || !t.contains(&a) {
                return None;
            }
            let i = pos(t, a);
            let (r, l) = edge(t, i);
            (side(r) < 0 && side(l) > 0).then_some((f, i))
        }) else {
            return;
        };
        let (r, l) = edge(self.slots[f], i);
        let mut left = vec![a, l];
        let mut right = vec![a, r];
        let mut crossed = vec![f];
        let end = loop {
            let (g, j) = self.adjacent(f, i);
            crossed.push(g);
            let v = self.slots[g][j];
            match side(v).cmp(&0) {
                std::cmp::Ordering::Greater => {
                    left.push(v);
                    i = (j + 1) % 3;
                }
                std::cmp::Ordering::Less => {
                    right.push(v);
                    i = (j + 2) % 3;
                }
                _ => break v,
            }
            f = g;
        };
        left.push(end);
        right.push(end);
        right.reverse();
        fixed.insert((a, end));
        // CGAL creates both halves before freeing the crossed faces.
        let mut new = Vec::new();
        self.half_hole(left, pts, &mut new);
        self.half_hole(right, pts, &mut new);
        for f in crossed.into_iter().rev() {
            for i in 0..3 {
                let e = edge(self.slots[f], i);
                if self.links.get(&e) == Some(&(f, i)) {
                    self.links.remove(&e);
                }
            }
            self.free.push(f);
            self.slots[f] = [INF; 3];
        }
        let mut candidates: Vec<_> = new.iter().map(|&f| (f, 2)).collect();
        loop {
            let mut best = None;
            for &(f, i) in &candidates {
                let (a, b) = edge(self.slots[f], i);
                if fixed.contains(&(a, b)) || fixed.contains(&(b, a)) || !self.illegal(f, i, pts) {
                    continue;
                }
                let key =
                    if pts[a] < pts[b] { (pts[a], pts[b], (f, i)) } else { (pts[b], pts[a], self.adjacent(f, i)) };
                best = Some(best.map_or(key, |x| std::cmp::min(x, key)));
            }
            let Some((_, _, (f, i))) = best else { break };
            let (g, _) = self.adjacent(f, i);
            self.flip(f, i);
            for h in [f, g] {
                for k in 0..3 {
                    candidates.push((h, k));
                }
            }
        }
        if end != b {
            self.constrain(end, b, pts, fixed);
        }
    }
}
pub fn triangulate(poly: &ExPolygon) -> Vec<Tri> {
    triangulate_expolygons(std::slice::from_ref(poly))
}
pub fn triangulate_expolygons(polys: &[ExPolygon]) -> Vec<Tri> {
    triangulate_polygons(polys.iter().flat_map(|p| std::iter::once(&p.contour).chain(&p.holes)))
}

/// Index in the compact point list, assigned in order of first appearance.
pub fn create_changes(points: &[Point]) -> Vec<usize> {
    let mut map = HashMap::new();
    points
        .iter()
        .map(|&p| {
            let next = map.len();
            *map.entry(p).or_insert(next)
        })
        .collect()
}

pub fn triangulate_polygons<'a>(rings: impl IntoIterator<Item = &'a crate::Polygon>) -> Vec<Tri> {
    let mut points = Vec::new();
    let mut edges = Vec::new();
    for ring in rings {
        let start = points.len();
        points.extend_from_slice(&ring.points);
        for i in start..points.len() {
            edges.push((i, if i + 1 == points.len() { start } else { i + 1 }));
        }
    }
    let changes = create_changes(&points);
    let mut original = vec![];
    let mut pts = vec![];
    for (i, &id) in changes.iter().enumerate() {
        if id == pts.len() {
            pts.push(points[i]);
            original.push(i);
        }
        original[id] = i;
    }
    for (a, b) in &mut edges {
        *a = changes[*a];
        *b = changes[*b];
    }
    edges.sort_unstable();
    triangulate_edges(&pts, &edges).into_iter().map(|t| t.map(|x| original[x])).collect()
}

/// Unique points and sorted, directed, non-intersecting half edges.
pub fn triangulate_edges(pts: &[Point], edges: &[Edge]) -> Vec<Tri> {
    let Some(mut s) = Faces::build(pts) else { return vec![] };
    let mut fixed = HashSet::new();
    for &(a, b) in edges {
        s.constrain(a, b, pts, &mut fixed);
    }
    let mut inside = vec![false; s.slots.len()];
    let mut todo = vec![];
    for (f, &t) in s.slots.iter().enumerate() {
        if !t.contains(&INF) && (0..3).any(|i| fixed.contains(&edge(t, i))) {
            todo.push(f);
        }
    }
    while let Some(f) = todo.pop() {
        if inside[f] {
            continue;
        }
        // An open boundary (e.g. coincident SVG edges) may leak into
        // the infinite face. Its sentinel is never a caller's point.
        if s.slots[f].contains(&INF) {
            return vec![];
        }
        inside[f] = true;
        for i in 0..3 {
            let (a, b) = edge(s.slots[f], i);
            if !fixed.contains(&(a, b)) && !fixed.contains(&(b, a)) {
                todo.push(s.adjacent(f, i).0);
            }
        }
    }
    s.slots.into_iter().zip(inside).filter(|&(_, ok)| ok).map(|(t, _)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_constraint_cannot_emit_infinite_vertex() {
        let pts = [Point::new(0, 0), Point::new(10, 0), Point::new(0, 10)];
        assert!(triangulate_edges(&pts, &[(0, 1)]).is_empty());
    }
}
