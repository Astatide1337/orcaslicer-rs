//! Layer intersections with painted mesh patches in GCode/SeamPlacer.cpp.
use crate::{Candidate, Paint, wall};
use orca_geometry::{AabbTreeTriangles, Polygon, Scale, Vec3d, Vec3f};
use orca_mesh::IndexedTriangleSet as Mesh;
use orca_model::{ModelVolumeType, TriangleSelector};
use orca_slicer::print::PrintObject;
use std::{array::from_fn, collections::HashMap};

type P = [f64; 2];
fn sub<const N: usize>(a: [f64; N], b: [f64; N]) -> [f64; N] {
    from_fn(|i| a[i] - b[i])
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn norm(a: P) -> f64 {
    dot(a, a).sqrt()
}
fn cross(a: Vec3d, b: Vec3d) -> Vec3d {
    from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}
struct Edge {
    a: Vec3d,
    b: Vec3d,
    inward: P,
}
#[derive(Default)]
pub struct Facets {
    mesh: [Mesh; 3],
    edges: [Vec<Edge>; 2],
}
pub struct Index<'a> {
    trees: [AabbTreeTriangles<'a>; 3],
    edges: &'a [Vec<Edge>; 2],
    empty: [bool; 3],
}
impl Facets {
    pub fn new(o: &PrintObject, s: Scale) -> Self {
        let mut result = Self::default();
        if !o.model.volumes.iter().any(|v| !v.seam_facets.is_empty()) {
            return result;
        }
        for v in &o.model.volumes {
            if !matches!(v.kind, ModelVolumeType::ModelPart | ModelVolumeType::NegativeVolume) {
                continue;
            }
            let transform = o.trafo_centered(s).compose(v.transform);
            let selector = TriangleSelector::new(&v.mesh, &v.seam_facets);
            for state in 0..=2 {
                let mut m = selector.get_facets(state);
                m.transform(transform, true);
                result.mesh[state as usize].merge(&m);
                if state == 2 {
                    result.mesh[0].merge(&m)
                }
                if state == 0 {
                    continue;
                }
                let (mut strict, _) = selector.get_facets_strict(state);
                strict.transform(transform, true);
                let mut uses = HashMap::<_, usize>::new();
                let key = |a: usize, b: usize| (a.min(b), a.max(b));
                for f in strict.indices() {
                    for i in 0..3 {
                        *uses.entry(key(f[i], f[(i + 1) % 3])).or_default() += 1
                    }
                }
                for f in strict.indices() {
                    let p = f.map(|i| strict.vertices()[i].map(f64::from));
                    let normal = cross(sub(p[1], p[0]), sub(p[2], p[0]));
                    for i in 0..3 {
                        let j = (i + 1) % 3;
                        if uses[&key(f[i], f[j])] != 1 {
                            continue;
                        }
                        let d = cross(normal, sub(p[j], p[i]));
                        let length = d.iter().map(|x| x * x).sum::<f64>().sqrt();
                        if length > 0. {
                            result.edges[state as usize - 1].push(Edge {
                                a: p[i],
                                b: p[j],
                                inward: [d[0] / length, d[1] / length],
                            })
                        }
                    }
                }
            }
        }
        result
    }
    pub fn index(&self) -> Index<'_> {
        Index {
            trees: self.mesh.each_ref().map(|m| AabbTreeTriangles::new_f32(m.vertices(), m.indices(), 0.).unwrap()),
            edges: &self.edges,
            empty: self.mesh.each_ref().map(|m| m.indices().is_empty()),
        }
    }
}
const EPS: f64 = 1e-3;
const STEP: f32 = 0.2;
struct Ring {
    p: Vec<P>,
    arc: Vec<f64>,
    z: f64,
    min: P,
    max: P,
}
impl Ring {
    fn new(poly: &Polygon, s: Scale, z: f32) -> Self {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        let p: Vec<_> = poly
            .points
            .iter()
            .map(|q| {
                let v = [s.unscaled(q.x), s.unscaled(q.y)];
                for j in 0..2 {
                    min[j] = min[j].min(v[j]);
                    max[j] = max[j].max(v[j])
                }
                v
            })
            .collect();
        let mut arc = vec![0.];
        for i in 0..p.len() {
            arc.push(arc[i] + norm(sub(p[(i + 1) % p.len()], p[i])))
        }
        Self { p, arc, z: z.into(), min, max }
    }
    fn len(&self) -> f64 {
        self.arc[self.p.len()]
    }
    fn at(&self, t: f64) -> Vec3f {
        let i = self.arc.partition_point(|&v| v <= t).min(self.p.len()) - 1;
        let d = self.arc[i + 1] - self.arc[i];
        let u = if d > 0. { (t - self.arc[i]) / d } else { 0. };
        let a = self.p[i];
        let b = self.p[(i + 1) % self.p.len()];
        [(a[0] + u * (b[0] - a[0])) as f32, (a[1] + u * (b[1] - a[1])) as f32, self.z as f32]
    }
    fn dir(&self, mut i: usize, forward: bool) -> P {
        let n = self.p.len();
        for _ in 0..n {
            let d = sub(self.p[(i + 1) % n], self.p[i]);
            let l = norm(d);
            if l >= EPS {
                return d.map(|v| v / l);
            }
            i = (i + if forward { 1 } else { n - 1 }) % n;
        }
        [0.; 2]
    }
    fn intervals(&self, edges: &[Edge], r: f64) -> Vec<(f64, f64)> {
        let n = self.p.len();
        if n < 3 {
            return vec![];
        }
        let mut ends = vec![];
        for e in edges {
            if (e.a[2] < self.z) == (e.b[2] < self.z)
                || (0..2).any(|i| e.a[i].min(e.b[i]) > self.max[i] + r || e.a[i].max(e.b[i]) < self.min[i] - r)
            {
                continue;
            }
            let u = (self.z - e.a[2]) / (e.b[2] - e.a[2]);
            let q = from_fn(|i| e.a[i] + u * (e.b[i] - e.a[i]));
            let mut best = f64::INFINITY;
            let mut pos = 0.;
            let mut tangent = [0.; 2];
            for i in 0..n {
                let a = self.p[i];
                let d = sub(self.p[(i + 1) % n], a);
                let l = dot(d, d);
                let t = if l > 0. { (dot(sub(q, a), d) / l).clamp(0., 1.) } else { 0. };
                let diff: P = from_fn(|j| a[j] + t * d[j] - q[j]);
                let dist = dot(diff, diff);
                if dist < best {
                    best = dist;
                    let along = t * (self.arc[i + 1] - self.arc[i]);
                    pos = self.arc[i] + along;
                    let vertex = if along < EPS {
                        i
                    } else if self.arc[i + 1] - pos < EPS {
                        (i + 1) % n
                    } else {
                        n
                    };
                    tangent = if vertex < n {
                        let a = self.dir((vertex + n - 1) % n, false);
                        let b = self.dir(vertex, true);
                        [a[0] + b[0], a[1] + b[1]]
                    } else {
                        self.dir(i, true)
                    };
                }
            }
            if best > r * r {
                continue;
            }
            let side = dot(e.inward, tangent);
            if side.abs() < 1e-6 {
                return vec![];
            }
            ends.push((pos, side > 0.))
        }
        let m = ends.len();
        if m == 0 || m % 2 != 0 {
            return vec![];
        }
        ends.sort_by(|a, b| a.partial_cmp(b).unwrap());
        if (0..m).any(|i| ends[i].1 == ends[(i + 1) % m].1) {
            return vec![];
        }
        let first = usize::from(!ends[0].1);
        (first..first + m)
            .step_by(2)
            .map(|i| {
                let a = ends[i % m].0;
                let b = ends[(i + 1) % m].0;
                (a, if b < a { b + self.len() } else { b })
            })
            .collect()
    }
}
impl Index<'_> {
    fn near(&self, state: usize, p: Vec3f, r: f32) -> bool {
        !self.empty[state] && self.trees[state].any_in_radius_squared(p.map(f64::from), f64::from(r * r))
    }
    fn covered(&self, ring: &Ring, r: f64) -> bool {
        if ring.p.len() < 3 || self.empty[1] {
            return false;
        }
        if self.empty[0] {
            return true;
        }
        let [x, y] = ring.min;
        let [u, v] = ring.max;
        let rounded = |v: f64| f64::from(v as f32);
        if r <= EPS
            || !self.trees[0]
                .intersecting_boxes([x - r, y - r, ring.z - r].map(rounded), [u + r, v + r, ring.z + r].map(rounded))
                .is_empty()
        {
            return false;
        }
        fn check(index: &Index<'_>, a: P, b: P, z: f32, r: f64, depth: u8) -> bool {
            let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
            let reach = r - 0.5 * norm(sub(b, a)) - EPS;
            reach > 0. && index.near(1, [mid[0] as f32, mid[1] as f32, z], reach as f32)
                || depth < 8 && check(index, a, mid, z, r, depth + 1) && check(index, mid, b, z, r, depth + 1)
        }
        (0..ring.p.len()).all(|i| check(self, ring.p[i], ring.p[(i + 1) % ring.p.len()], ring.z as f32, r, 0))
    }
    pub fn process(
        &self,
        poly: Polygon,
        z: f32,
        nozzle: f32,
        width: f32,
        s: Scale,
        modified: bool,
    ) -> (Vec<Candidate>, bool, bool, Vec<(Vec3f, f64)>) {
        let base = wall::candidates(poly.clone(), z, nozzle, s);
        if self.empty[1] && self.empty[2] || base.len() < 2 {
            return (base, false, false, vec![]);
        }
        let mut poly = poly;
        poly.set_counter_clockwise(true);
        let ring = Ring::new(&poly, s, z);
        let length = ring.len();
        if length <= 0. {
            return (base, false, false, vec![]);
        }
        let [green, red] = self.edges.each_ref().map(|edges| ring.intervals(edges, width.into()));
        let ignore = !modified && green.is_empty() && self.covered(&ring, width.into());
        let mut marks = vec![];
        let mut middles = vec![];
        for (color, ranges) in [&green, &red].into_iter().enumerate() {
            for (k, &(a, b)) in ranges.iter().enumerate() {
                let mid = 0.5 * (a + b);
                let next = ranges.get(k + 1).map_or(ranges[0].0 + length, |v| v.0);
                marks.extend([a, b, mid, 0.5 * (b + next)]);
                if color == 0 {
                    let mut t = a + f64::from(STEP);
                    while t < b - EPS {
                        marks.push(t);
                        t += f64::from(STEP)
                    }
                    middles.push((ring.at(mid % length), b - a));
                } else {
                    let guard = (2. * EPS).min(0.25 * (next - b));
                    marks.extend([b + guard, next - guard])
                }
            }
        }
        let exact = !marks.is_empty();
        if !red.is_empty() && green.is_empty() && !ignore {
            for pair in ring.arc.windows(2) {
                let len = (pair[1] - pair[0]) as f32;
                if self.near(1, ring.at(pair[0]), len) {
                    let mut t = STEP;
                    while t < len {
                        marks.push(pair[0] + f64::from(t));
                        t += STEP
                    }
                }
            }
        }
        for m in &mut marks {
            *m %= length
        }
        marks.sort_by(f64::total_cmp);
        marks.dedup_by(|b, a| *b - *a < EPS);
        let mut out = vec![];
        let mut emit = |mut p: Candidate, t: f64| {
            let within = |v: &[(f64, f64)]| {
                v.is_empty() || v.iter().any(|&(a, b)| [t, t + length].iter().any(|&u| u >= a - EPS && u <= b + EPS))
            };
            if !ignore && within(&green) && self.near(1, p.position, width) {
                p.paint = Paint::Enforced
            }
            if within(&red) && self.near(2, p.position, width) {
                p.paint = Paint::Blocked
            }
            out.push(p);
        };
        for (i, &p) in base.iter().enumerate() {
            let a = ring.arc[i];
            let b = ring.arc[i + 1];
            emit(p, a);
            if exact {
                for &t in marks[marks.partition_point(|&t| t <= a + EPS)..].iter().take_while(|&&t| t < b - EPS) {
                    emit(Candidate { position: ring.at(t), angle: 0., ..p }, t)
                }
            } else if !ignore {
                let q = base[(i + 1) % base.len()].position;
                let d: [f32; 3] = from_fn(|j| q[j] - p.position[j]);
                let len = d.iter().map(|x| x * x).sum::<f32>().sqrt();
                if self.near(1, p.position, len) {
                    let mut t = STEP;
                    while t < len {
                        emit(Candidate { position: from_fn(|j| p.position[j] + d[j] / len * t), angle: 0., ..p }, 0.);
                        t += STEP
                    }
                }
            }
        }

        (out, !green.is_empty(), !red.is_empty(), middles)
    }
}
