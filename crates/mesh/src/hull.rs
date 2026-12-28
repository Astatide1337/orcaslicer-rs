//! TriangleMesh.cpp its_convex_hull. Follow Qhull's 3D initial simplex,
//! outside sets and breadth-first horizon order. Facets list newest vertex first.
use crate::{Face, IndexedTriangleSet, cross, sub};
use orca_geometry::{Vec3d, Vec3f};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HullMergeRequired;

fn minus(a: Vec3d, b: Vec3d) -> Vec3d {
    std::array::from_fn(|i| a[i] - b[i])
}
fn normal([a, b, c]: Vec3d, [x, y, z]: Vec3d) -> Vec3d {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}
fn dot(a: Vec3d, b: Vec3d) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

struct Facet {
    ids: Face,
    n: Vec3d,
    offset: f64,
    outside: Vec<usize>,
    active: bool,
}
impl Facet {
    fn new(ids: Face, pts: &[Vec3d], inside: Vec3d) -> Self {
        let [a, b, c] = ids.map(|i| pts[i]);
        let n = normal(minus(b, a), minus(c, a));
        let len = dot(n, n).sqrt().copysign(-dot(n, minus(inside, a)));
        let n = n.map(|v| v / len);
        Self { ids, n, offset: -dot(a, n), outside: vec![], active: true }
    }
    fn distance(&self, [x, y, z]: Vec3d) -> f64 {
        self.offset + x * self.n[0] + y * self.n[1] + z * self.n[2]
    }
    fn edges(&self) -> [[usize; 2]; 3] {
        let [a, b, c] = self.ids;
        [[b, c], [a, c], [a, b]]
    }
    fn assign(&mut self, p: usize, pts: &[Vec3d]) {
        let n = self.outside.len();
        if let Some(&best) = self.outside.last() {
            let farther = self.distance(pts[p]) > self.distance(pts[best]);
            if !farther {
                self.outside.insert(n - 1, p);
                return;
            }
        }
        self.outside.push(p);
    }
}

fn simplex(pts: &[Vec3d]) -> Option<([usize; 4], f64)> {
    if pts.len() < 4 {
        return None;
    }
    let mut extrema = [0; 6];
    let mut sum = [0.; 3];
    let mut max_coord = 0f64;
    for j in 0..3 {
        let [mut lo, mut hi] = [0; 2];
        for (i, p) in pts.iter().enumerate() {
            if p[j] < pts[lo][j] {
                lo = i;
            }
            if p[j] > pts[hi][j] {
                hi = i;
            }
        }
        extrema[2 * j] = lo;
        extrema[2 * j + 1] = hi;
        let magnitude = pts[lo][j].abs().max(pts[hi][j].abs());
        max_coord = max_coord.max(magnitude);
        sum[j] = if j == 0 { magnitude } else { sum[j - 1] + magnitude };
    }
    if extrema[0] == extrema[1] {
        return None;
    }
    let mut ids = [extrema[0], extrema[1], 0, 0];
    let mut previous = pts[ids[1]][0] - pts[ids[0]][0];
    let width = (0..3).map(|j| pts[extrema[2 * j + 1]][j] - pts[extrema[2 * j]][j]).fold(0f64, f64::max);
    for dim in 2..4 {
        let target = previous * width;
        let near = 10. * (80. * sum[dim - 1] * f64::EPSILON);
        let mut best = -1.;
        for group in [&extrema[..], &[][..]] {
            let count = if group.is_empty() { pts.len() } else { group.len() };
            for j in 0..count {
                let i = group.get(j).copied().unwrap_or(j);
                if ids[..dim].contains(&i) {
                    continue;
                }
                let [a, b, c, _] = ids.map(|k| minus(pts[k], pts[i]));
                let det = if dim == 2 { a[0] * b[1] - a[1] * b[0] } else { dot(a, normal(b, c)) }.abs();
                if det > best {
                    ids[dim] = i;
                    best = det;
                    if group.is_empty() && best >= near && best > 0.01 * target {
                        break;
                    }
                }
            }
            if best >= near && best / target >= 0.001 {
                break;
            }
        }
        previous = best;
        if best <= 0. {
            return None;
        }
    }
    let round = f64::EPSILON * (3. * (3f64.sqrt() * max_coord).min(sum[2]) * 1.01 + max_coord);
    ids.reverse();
    Some((ids, round))
}

// On a simplicial hull, the two incident faces share the same ordered edge.
// XOR permits removing one incidence before adding its replacement.
#[derive(Default)]
struct Hull {
    faces: Vec<Facet>,
    incidence: HashMap<[usize; 2], usize>,
}
impl Hull {
    fn register(&mut self, i: usize) {
        for edge in self.faces[i].edges() {
            *self.incidence.entry(edge).or_default() ^= i;
        }
    }
    fn append(&mut self, f: Facet) {
        self.faces.push(f);
        self.register(self.faces.len() - 1);
    }
    fn neighbors(&self, i: usize) -> Face {
        self.faces[i].edges().map(|edge| self.incidence[&edge] ^ i)
    }
    fn assign(&mut self, p: usize, pts: &[Vec3d], first: usize, mut seed: usize, round: f64, scan: &mut bool) {
        while !*scan {
            let d = self.faces[seed].distance(pts[p]);
            if d >= 4. * round {
                self.faces[seed].assign(p, pts);
                return;
            }
            if let Some(j) =
                self.neighbors(seed).into_iter().find(|&j| j >= first && self.faces[j].distance(pts[p]) > d)
            {
                seed = j;
            } else {
                let signs = self.faces[first].n.map(|x| x > 0.);
                if d >= -round || self.faces[first..].iter().all(|f| f.n.map(|x| x > 0.) == signs) {
                    return;
                }
                *scan = true;
            }
        }
        let threshold = 8. * round;
        // qh_findbestnew wraps once, beginning with the replacement facet.
        if let Some(i) =
            (seed..self.faces.len()).chain(first..seed).find(|&i| self.faces[i].distance(pts[p]) >= threshold)
        {
            self.faces[i].assign(p, pts);
        }
    }
}
pub fn its_convex_hull(points: &[Vec3f]) -> Result<IndexedTriangleSet, HullMergeRequired> {
    let pts: Vec<_> = points.iter().map(|p| p.map(f64::from)).collect();
    let Some((ids, round)) = simplex(&pts) else {
        return Ok(IndexedTriangleSet::default());
    };
    let inside = std::array::from_fn(|i| ids.iter().map(|&j| pts[j][i]).sum::<f64>() / 4.);
    let mut hull = Hull::default();
    for i in 0..4 {
        let mut ids = ids.to_vec();
        ids.remove(i);
        hull.append(Facet::new(ids.try_into().unwrap(), &pts, inside));
    }
    for (i, &p) in pts.iter().enumerate() {
        if ids.contains(&i) {
            continue;
        }
        if let Some(f) = hull.faces.iter_mut().find(|f| f.distance(p) >= 8. * round) {
            f.assign(i, &pts);
        }
    }
    let mut start = 0;
    let mut far = 0.;
    for (i, f) in hull.faces.iter().enumerate() {
        if let Some(&p) = f.outside.last() {
            let d = f.distance(pts[p]);
            if d > far {
                far = d;
                start = i;
            }
        }
    }
    let mut initial = true;
    while start < hull.faces.len() {
        let f = &mut hull.faces[start];
        if !f.active || f.outside.is_empty() {
            start += 1;
            continue;
        }
        let apex = f.outside.pop().unwrap();

        f.active = false;
        let mut visible = vec![start];
        if initial {
            initial = false;
            start = 0;
        }
        let mut j = 0;
        while j < visible.len() {
            for k in hull.neighbors(visible[j]) {
                let neighbor = &mut hull.faces[k];
                if !neighbor.active {
                    continue;
                }
                let d = neighbor.distance(pts[apex]);
                if d > 2. * round {
                    neighbor.active = false;
                    visible.push(k);
                } else if d >= -2. * round {
                    return Err(HullMergeRequired);
                }
            }
            j += 1;
        }
        let first = hull.faces.len();
        let mut pending = vec![];
        let mut cone = vec![];
        for &i in &visible {
            let old = cone.len();
            for ([a, b], k) in hull.faces[i].edges().into_iter().zip(hull.neighbors(i)) {
                if hull.faces[k].active {
                    cone.push([apex, a, b]);
                }
            }
            pending.push((
                std::mem::take(&mut hull.faces[i].outside),
                if old == cone.len() { first } else { first + cone.len() - 1 },
            ));
        }
        for i in visible {
            hull.register(i);
        }
        for face in cone {
            hull.append(Facet::new(face, &pts, inside));
        }
        let mut scan = false;
        for (outside, seed) in pending {
            for p in outside {
                hull.assign(p, &pts, first, seed, round, &mut scan);
            }
        }
    }
    let mut lookup = vec![None; points.len()];
    let mut vertices = vec![];
    let mut faces = vec![];
    for f in hull.faces.iter().filter(|f| f.active) {
        let mut face = f.ids.map(|i| {
            *lookup[i].get_or_insert_with(|| {
                vertices.push(points[i]);
                vertices.len() - 1
            })
        });
        let [a, b, c] = f.ids.map(|i| points[i]);
        if dot(cross(sub(b, a), sub(c, b)).map(f64::from), f.n) < 0. {
            face.swap(1, 2);
        }
        faces.push(face);
    }
    Ok(IndexedTriangleSet::new(vertices, faces).unwrap())
}
