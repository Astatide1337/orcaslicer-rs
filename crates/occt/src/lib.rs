//! BRepMesh_Delaun, BRepMesh_CircleTool and BRepMesh_DataStructureOfDelaun.
//! Derived from Open CASCADE Technology 8.0.1, © 1993-1999 Matra Datavision, © 1999-2014 OPEN CASCADE SAS.
//! LGPL-2.1 with the Open CASCADE exception, see the files in this crate.
use std::collections::{BTreeMap, HashMap, VecDeque};
pub type Point = [f64; 2];
pub type Face = [usize; 3];
const EPS: f64 = 1e-7 * 0.01;
fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn norm2(a: Point) -> f64 {
    a[0] * a[0] + a[1] * a[1]
}
fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
struct Circle {
    center: Point,
    r2: f64,
}
impl Circle {
    fn new([a, b, c]: [Point; 3]) -> Option<Self> {
        let [x, y, z] = [sub(c, b), sub(a, c), sub(b, a)];
        if [x, y, z].into_iter().any(|e| norm2(e) < EPS * EPS) {
            return None;
        }
        let d = 2. * (a[0] * -x[1] + b[0] * -y[1] + c[0] * -z[1]);
        if d.abs() < f64::MIN_POSITIVE {
            return None;
        }
        let [u, v, w] = [a, b, c].map(norm2);
        let center = [(u * -x[1] + v * -y[1] + w * -z[1]) * (1. / d), (u * x[0] + v * y[0] + w * z[0]) * (1. / d)];
        let r = [a, b, c].into_iter().map(|p| norm2(sub(p, center))).fold(0., f64::max).sqrt() + 2. * f64::EPSILON;
        Some(Self { center, r2: r * r })
    }
    fn hits(&self, p: Point) -> bool {
        norm2(sub(p, self.center)) - self.r2 <= EPS * EPS
    }
}
// std::make_heap and sort_heap choose the right child on equal projections.
fn order(points: &[Point]) -> Vec<usize> {
    let mut ids: Vec<_> = (0..points.len()).collect();
    let less = |a: usize, b: usize| points[a][0] + points[a][1] < points[b][0] + points[b][1];
    let adjust = |ids: &mut [usize], top: usize, v: usize| {
        let mut i = top;
        while 2 * i + 1 < ids.len() {
            let mut child = 2 * i + 1;
            if child + 1 < ids.len() && !less(ids[child + 1], ids[child]) {
                child += 1
            }
            ids[i] = ids[child];
            i = child;
        }
        while i > top && less(ids[(i - 1) / 2], v) {
            ids[i] = ids[(i - 1) / 2];
            i = (i - 1) / 2
        }
        ids[i] = v;
    };
    for i in (0..ids.len() / 2).rev() {
        let v = ids[i];
        adjust(&mut ids, i, v)
    }
    for i in (1..ids.len()).rev() {
        let v = ids[i];
        ids[i] = ids[0];
        adjust(&mut ids[..i], 0, v)
    }
    ids
}
struct Triangle {
    nodes: Face,
    links: Face,
    circle: Circle,
}
struct Mesh {
    points: Vec<Point>,
    links: HashMap<[usize; 2], usize>,
    free: VecDeque<usize>,
    last: usize,
    triangles: BTreeMap<usize, Triangle>,
    count: usize,
    n: usize,
}
fn key(a: usize, b: usize) -> [usize; 2] {
    [a.min(b), a.max(b)]
}
impl Mesh {
    fn link(&mut self, a: usize, b: usize) -> usize {
        *self.links.entry(key(a, b)).or_insert_with(|| {
            self.free.pop_front().unwrap_or_else(|| {
                self.last += 1;
                self.last
            })
        })
    }
    fn create(&mut self, i: usize, mut edges: Vec<(usize, usize, usize)>) {
        edges.reverse();
        edges.sort_by_key(|e| e.0 % 101);
        for (id, a, b) in edges {
            let [u, v, w] = [a, i, b].map(|k| self.points[k]);
            let dir = sub(w, u);
            let len = norm2(dir).sqrt();
            if len < EPS {
                continue;
            }
            let dir = dir.map(|x| x / len);
            if cross(sub(u, v), dir) < EPS || cross(dir, sub(v, w)) < EPS {
                continue;
            }
            let links = [self.link(i, a), id, self.link(b, i)];
            self.count += 1;
            if let Some(circle) = Circle::new([u, v, w]) {
                self.triangles.insert(self.count, Triangle { nodes: [i, a, b], links, circle });
            }
        }
    }
    fn insert(&mut self, i: usize) {
        let p = self.points[i];
        let mut hits: Vec<_> = self.triangles.iter().rev().filter(|(_, t)| t.circle.hits(p)).map(|(&k, _)| k).collect();
        let Some(mut j) = hits.iter().position(|id| {
            let a = self.triangles[id].nodes.map(|k| self.points[k]);
            (0..3).all(|k| cross(sub(a[(k + 1) % 3], a[k]), sub(p, a[k])) >= 0.)
        }) else {
            return;
        };
        let mut edges = vec![];
        loop {
            let Some(t) = self.triangles.remove(&hits.remove(j)) else { return };
            for k in 0..3 {
                let (link, a, b) = (t.links[k], t.nodes[k], t.nodes[(k + 1) % 3]);
                if let Some(pos) = edges.iter().position(|&(id, _, _)| id == link) {
                    edges.remove(pos);
                    if link > self.n {
                        self.free.push_back(link);
                        self.links.remove(&key(a, b));
                    }
                } else {
                    edges.push((link, a, b))
                }
            }
            let Some(next) =
                hits.iter().position(|id| self.triangles[id].links.iter().any(|l| edges.iter().any(|e| e.0 == *l)))
            else {
                break;
            };
            j = next;
        }
        self.create(i, edges)
    }
}
/// One counter-clockwise wire. Return the OCCT element numbers as well as the triangle nodes.
pub fn triangulate(points: &[Point]) -> Option<Vec<(usize, Face)>> {
    let n = points.len();
    if !(3..=4096).contains(&n) || points.iter().flatten().any(|x| !x.is_finite() || x.abs() > 1e12) {
        return None;
    }
    let mut m = Mesh {
        points: points.to_vec(),
        links: HashMap::new(),
        free: VecDeque::new(),
        last: 0,
        triangles: BTreeMap::new(),
        count: 0,
        n,
    };
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for (i, p) in points.iter().enumerate() {
        for k in 0..2 {
            low[k] = low[k].min(p[k]);
            high[k] = high[k].max(p[k]);
        }
        m.link(i, (i + 1) % n);
    }
    let [x, y] = low.map(|x| x - EPS);
    let [u, v] = high.map(|x| x + EPS);
    let (dx, dy) = (u - x, v - y);
    let d = dx + dy;
    m.points.extend([[(x + u) / 2., v + dx.max(dy)], [x - d, y - dx.min(dy)], [u + d, y - dx.min(dy)]]);
    let mut edges = vec![];
    for k in 0..3 {
        let (a, b) = (n + k, n + (k + 1) % 3);
        edges.push((m.link(a, b), a, b))
    }
    let ids = order(points);
    m.create(ids[0], edges);
    for i in ids {
        m.insert(i);
        if m.triangles.len() > 4 * n + 10 {
            return None;
        }
    }
    let mut result: Vec<_> =
        m.triangles.into_iter().filter(|(_, t)| t.nodes.iter().all(|&i| i < n)).map(|(id, t)| (id, t.nodes)).collect();
    // frontierAdjust / meshElementaryPolygon. An auxiliary triangle can
    // span a narrow boundary and leave an empty triangular loop.
    if result.is_empty() && n == 3 && cross(sub(points[1], points[0]), sub(points[2], points[0])) > EPS * EPS {
        result.push((m.count + 1, [0, 1, 2]));
    }
    (result.len() == n - 2).then_some(result)
}

// DefaultRangeSplitter computes a physical distance along three isocurves,
// even for a plane. The rounding in these additions decides cocircular ties.
fn axis_delta(origin: Point, dir: Point, first: f64, last: f64) -> f64 {
    let d = (last - first) * 0.05;
    let eval = |x: f64| [origin[0] + x * dir[0], origin[1] + x * dir[1]];
    let mut p = eval(first);
    let mut length = 0.;
    let mut x = first + d;
    for _ in 0..20 {
        let q = eval(x);
        let distance = norm2(sub(p, q)).sqrt();
        length += distance + distance + distance;
        p = q;
        x += d;
    }
    (last - first) / (length / 3.)
}

/// The two parameter axes on a straight prism wall are distance along the
/// generating edge and minus the height. TopExp visits walls before caps.
pub fn prism(points: &[Point], height: f64) -> Option<Vec<Face>> {
    let n = points.len();
    if !(3..=4096).contains(&n) || !height.is_finite() || height <= 0. {
        return None;
    }
    let mut center = [0.; 2];
    let mut area = 0.;
    let mut faces = Vec::with_capacity(4 * n);
    for (i, &p) in points.iter().enumerate() {
        let q = points[(i + 1) % n];
        area += cross(p, q);
        center[0] += p[0];
        center[1] += p[1];
        let d = norm2(sub(q, p)).sqrt();
        if d < EPS {
            return None;
        }
        let ids = [2 * i, 2 * i + 1, (2 * i + 3) % (2 * n), (2 * i + 2) % (2 * n)];
        let tangent = sub(q, p).map(|x| x / d);
        let width = d / axis_delta(p, tangent, 0., d);
        for (_, f) in triangulate(&[[0., height], [0., 0.], [width, 0.], [width, height]])? {
            faces.push(f.map(|k| ids[k]))
        }
    }
    if area.abs() < EPS * EPS {
        return None;
    }
    let u = if area < 0. { -1. } else { 1. };
    let [x, y] = center.map(|c| c / n as f64);
    let uv: Vec<_> = points.iter().map(|p| [(p[0] - x) * u, p[1] - y]).collect();
    let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for p in &uv {
        for k in 0..2 {
            bounds[k][0] = bounds[k][0].min(p[k]);
            bounds[k][1] = bounds[k][1].max(p[k]);
        }
    }
    let [[lo, hi], [bottom, top]] = bounds;
    let dx = axis_delta([x, y], [u, 0.], lo, hi);
    let dy = axis_delta([x, y], [0., 1.], bottom, top);
    let scaled: Vec<_> = uv.iter().map(|p| [(p[0] - lo) / dx, (p[1] - bottom) / dy]).collect();
    let caps = triangulate(&scaled)?;
    for z in 0..2 {
        for &(_, [a, b, c]) in &caps {
            let mut f = [a, b, c].map(|i| 2 * i + z);
            if z == 1 {
                f.swap(1, 2)
            }
            faces.push(f);
        }
    }
    if area > 0. {
        for f in &mut faces {
            f.swap(1, 2)
        }
    }
    Some(faces)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_wire() {
        assert_eq!(
            triangulate(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]),
            Some(vec![(15, [2, 0, 1]), (16, [2, 3, 0])])
        );
        assert_eq!(
            triangulate(&[[0., 0.], [2., 0.], [2., 1.], [0., 1.]]),
            Some(vec![(14, [2, 0, 1]), (15, [2, 3, 0])])
        );
    }
}
