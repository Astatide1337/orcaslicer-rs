//! TriangleSelector::remap_painting. All cursor predicates use mesh precision.
use super::{FacetsAnnotation, TriangleSelector};
use orca_geometry::{AabbTreeTriangles, Transformation, Vec3f as V};
use orca_mesh::IndexedTriangleSet;
type Tri = [V; 3];
const TOL: f32 = 0.01;
pub(super) fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(super) fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
pub(super) fn mul(a: V, k: f32) -> V {
    a.map(|x| x * k)
}
pub(super) fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
/// Eigen adds the squares of a float triple as `x + (y + z)`, unlike its dot product.
pub(super) fn squared(a: V) -> f32 {
    a[0] * a[0] + (a[1] * a[1] + a[2] * a[2])
}
pub(super) fn unit(a: V) -> V {
    let l = squared(a).sqrt();
    if l > 0. { a.map(|x| x / l) } else { a }
}
pub(super) fn cross(a: V, b: V) -> V {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}
pub(super) fn normals(m: &IndexedTriangleSet) -> Vec<V> {
    (0..m.indices().len())
        .map(|i| {
            let [a, b, c] = m.triangle(i);
            unit(unit(cross(sub(b, a), sub(c, b))))
        })
        .collect()
}
pub(super) fn edges([a, b, c]: Tri) -> [(V, V); 3] {
    [(a, b), (b, c), (c, a)]
}
fn inside(v: V) -> bool {
    v.into_iter().all(|x| (0.0..=1.).contains(&x))
}
pub(super) fn contains([a, b, c]: Tri, p: V) -> bool {
    let (x, y, z) = (sub(b, a), sub(c, a), sub(p, a));
    let (xx, xy, yy, xz, yz) = (dot(x, x), dot(x, y), dot(y, y), dot(x, z), dot(y, z));
    let det = xx * yy - xy * xy;
    let v = (yy * xz - xy * yz) / det;
    let w = (xx * yz - xy * xz) / det;
    inside([1. - v - w, v, w])
}
fn intersects((a, b): (V, V), (c, d): (V, V), axis: usize) -> bool {
    let (i, j) = ((axis + 1) % 3, (axis + 2) % 3);
    let det = |p: V, q: V| p[i] * q[j] - p[j] * q[i];
    let (r, s, t) = (sub(b, a), sub(d, c), sub(c, a));
    let den = det(r, s);
    den.abs() >= 1e-10 && (0.0..=1.).contains(&(det(t, s) / den)) && (0.0..=1.).contains(&(det(t, r) / den))
}
fn overlap(a: Tri, b: Tri) -> bool {
    if a.iter().any(|&v| contains(b, v)) || b.iter().any(|&v| contains(a, v)) {
        return true;
    }
    let normal = |[a, b, c]: Tri| cross(sub(b, a), sub(c, a)).map(f32::abs);
    let [x, y, z] = add(normal(a), normal(b));
    let axis = if x >= y && x >= z {
        0
    } else if y >= z {
        1
    } else {
        2
    };
    edges(a).iter().any(|&e| edges(b).iter().any(|&f| intersects(e, f, axis)))
}
struct Cursor {
    origin: V,
    x: V,
    y: V,
    center: V,
    dir: V,
    limit: f32,
}
impl Cursor {
    fn new([a, b, c]: Tri, n: V) -> Self {
        let center = add(add(a, b), c).map(|x| x / 3.);
        let dir = unit(sub(center, add(center, n)));
        let dist = |(p, q)| {
            let v = unit(sub(q, p));
            let r = sub(center, p);
            let d = sub(r, mul(v, dot(r, v)));
            squared(d).sqrt()
        };
        let radius = edges([a, b, c]).map(dist).into_iter().fold(f32::INFINITY, f32::min).max(0.1);
        let limit = ((radius * radius).sqrt() / 5.).min(0.05);
        let (u, v) = (sub(b, a), sub(c, a));
        let (uu, uv, vv) = (dot(u, u), dot(u, v), dot(v, v));
        let inv = 1. / (uu * vv - uv * uv);
        Self {
            origin: a,
            x: mul(sub(mul(u, vv), mul(v, uv)), inv),
            y: mul(sub(mul(v, uu), mul(u, uv)), inv),
            center,
            dir,
            limit: limit * limit,
        }
    }
    fn barycentric(&self, p: V) -> V {
        let d = sub(p, self.origin);
        let (v, w) = (dot(d, self.x), dot(d, self.y));
        [1. - v - w, v, w]
    }
    fn pointer(&self, [a, b, c]: Tri) -> bool {
        let sign = |a, b, c, d| dot(cross(sub(b, a), sub(c, a)), sub(d, a)) > 0.;
        let (p, q) = (add(self.center, self.dir), sub(self.center, self.dir));
        sign(p, a, b, c) != sign(q, a, b, c)
            && sign(p, q, a, b) == sign(p, q, b, c)
            && sign(p, q, a, b) == sign(p, q, c, a)
    }
    fn touches(&self, t: Tri) -> bool {
        let d = t.map(|p| dot(sub(p, self.center), self.dir));
        let p: Tri = std::array::from_fn(|i| sub(t[i], mul(self.dir, d[i])));
        let clip = |i: usize, j: usize| {
            let v = if d[i].abs() > TOL { add(mul(sub(p[i], p[j]), (TOL - d[j]) / (d[i] - d[j])), p[j]) } else { p[i] };
            self.barycentric(v)
        };
        (0..3).any(|i| {
            let j = (i + 1) % 3;
            if d[i].min(d[j]) > TOL || d[i].max(d[j]) < -TOL {
                return false;
            }
            let (a, b) = (clip(i, j), clip(j, i));
            let [u, v, w] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
            inside(a) || inside(b) || [(u, v), (u, w), (v, w)].iter().any(|&e| intersects((a, b), e, 2))
        })
    }
}
impl TriangleSelector {
    pub(super) fn collapse(&mut self, i: usize, state: u8) {
        let t = &mut self.triangles[i];
        t.children = 0..0;
        t.state = Some(state);
    }
    pub(super) fn simplify(&mut self, i: usize) {
        let children = self.triangles[i].children.clone();
        if children.is_empty() {
            return;
        }
        for k in children.clone() {
            self.simplify(k);
        }
        if let Some(state) = self.triangles[children.start].state
            && children.into_iter().all(|k| self.triangles[k].state == Some(state))
        {
            self.collapse(i, state);
        }
    }
    fn apply(&mut self, i: usize, cursor: &Cursor, state: u8) -> bool {
        let tri = self.triangles[i].face.map(|v| self.vertices[v]);
        let n = tri.iter().filter(|&&v| inside(cursor.barycentric(v))).count();
        if n == 0 && !cursor.pointer(tri) && !cursor.touches(tri) {
            return false;
        }
        if n == 3 {
            self.collapse(i, state);
            return true;
        }
        if let Some(old) = self.triangles[i].state {
            if old == state {
                return true;
            }
            let long: [bool; 3] = std::array::from_fn(|i| {
                let edge = sub(tri[(i + 1) % 3], tri[(i + 2) % 3]);
                squared(edge) > cursor.limit
            });
            let count = long.iter().filter(|&&x| x).count();
            if count == 0 {
                self.collapse(i, state);
                return true;
            }
            let side = long.iter().position(|&v| v == (count != 2)).unwrap();
            self.divide(i, count, side);
        }
        for child in self.triangles[i].children.clone() {
            self.apply(child, cursor, state);
        }
        true
    }
    pub fn remap_painting(
        source: &IndexedTriangleSet,
        paint: &FacetsAnnotation,
        target: &IndexedTriangleSet,
        transform: Transformation,
        existing: Option<&FacetsAnnotation>,
    ) -> FacetsAnnotation {
        if paint.is_empty() {
            return FacetsAnnotation::default();
        }
        let src = Self::new(source, paint);
        let mut roots: Vec<_> = (0..src.triangles.len()).collect();
        for (i, tr) in src.triangles.iter().enumerate() {
            let root = roots[i];
            roots[tr.children.clone()].fill(root);
        }
        let mut target = target.clone();
        target.transform(transform, false);
        let tree = AabbTreeTriangles::new_f32(target.vertices(), target.indices(), 0.).unwrap();
        let neighbors = target.face_neighbors();
        let (from, to) = (normals(source), normals(&target));
        let mut dst = Self::new(&target, existing.unwrap_or(&FacetsAnnotation::default()));
        let mut any = false;
        let visible = |a, b| f64::from(dot(a, b)) >= 5f64.to_radians().cos();
        for (i, tr) in src.triangles.iter().enumerate() {
            let Some(state @ 1..) = tr.state else { continue };
            any = true;
            let tri = tr.face.map(|j| src.vertices[j]);
            let n = from[roots[i]];
            let min = std::array::from_fn(|k| f64::from(tri[0][k].min(tri[1][k]).min(tri[2][k]) - TOL));
            let max = std::array::from_fn(|k| f64::from(tri[0][k].max(tri[1][k]).max(tri[2][k]) + TOL));
            let cursor = Cursor::new(tri, n);
            for start in tree.intersecting_boxes(min, max) {
                if !visible(n, to[start]) || !overlap(tri, target.triangle(start)) {
                    continue;
                }
                let mut visited = std::collections::HashSet::new();
                let mut queue = std::collections::VecDeque::from([start]);
                while let Some(j) = queue.pop_front() {
                    if visited.insert(j) && dst.apply(j, &cursor, state) {
                        dst.simplify(j);
                        queue.extend(
                            neighbors[j].iter().flatten().copied().filter(|&k| visible(to[k], cursor.dir.map(|x| -x))),
                        );
                    }
                }
            }
        }
        if any { dst.serialize() } else { FacetsAnnotation::default() }
    }
}
