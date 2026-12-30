use super::*;
use orca_geometry::Point;
type V = [f64; 2];
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}
fn shift(a: V, d: V, t: f64) -> V {
    [a[0] + t * d[0], a[1] + t * d[1]]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn len(a: V) -> f64 {
    dot(a, a).sqrt()
}
fn mm(p: Point) -> V {
    [p.x as f64 * 1e-6, p.y as f64 * 1e-6]
}
fn single(p: V) -> V {
    p.map(|x| x as f32 as f64)
}

/// Neighbouring edges of a contour, which are skipped together when all are out of reach.
struct Edges {
    min: V,
    max: V,
    /// Start and vector to the end, in mm.
    lines: Vec<(V, V)>,
}
impl Edges {
    fn of_layer(paths: &Paths) -> Vec<Self> {
        let mut out = vec![];
        for poly in paths {
            let points: Vec<V> = poly.points.iter().chain(poly.points.first()).copied().map(mm).collect();
            for start in (0..poly.points.len()).step_by(16) {
                let part = &points[start..(start + 17).min(points.len())];
                let bound = |f: fn(f64, f64) -> f64| [0, 1].map(|k| part.iter().map(|p| p[k]).reduce(f).unwrap());
                let lines = part.windows(2).map(|w| (w[0], sub(w[1], w[0]))).collect();
                out.push(Self { min: bound(f64::min), max: bound(f64::max), lines })
            }
        }
        out
    }
    /// The margin is far more than what rounding could change.
    fn out_of_reach(&self, p: V, r: f64) -> bool {
        (0..2).any(|k| p[k] < self.min[k] - r - 1e-3 || p[k] > self.max[k] + r + 1e-3)
    }
}

pub(super) fn smooth(s: &TreeSettings, p: &SlicingParameters, collision: &[Paths], nodes: &mut [route::Node]) {
    let mut centers: Vec<_> = nodes.iter().map(|n| [n.point.x, n.point.y].map(|v| (v as f32 * 1e-6) as f64)).collect();
    let radius = |i: usize| nodes[i].radius;
    let mut tops = Vec::<f32>::new();
    let mut ends = vec![];
    for (i, n) in nodes.iter().enumerate() {
        let z = s.layer_z(p, n.layer) as f32;
        let top = n.parents.iter().map(|&j| tops[j]).reduce(f32::min).unwrap_or(z);
        tops.push(top);
        let top = top.min(z + radius(i) as f32 * 1e-6);
        ends.push(s.layer_index(p, top as f64, false).max(n.layer));
    }
    let last = ends.iter().max().map_or(0, |&end| (end + 1).min(collision.len()));
    let edges: Vec<_> = collision[..last].par_iter().map(Edges::of_layer).collect();
    let mut prev = centers.clone();
    for _ in 0..100 {
        prev.copy_from_slice(&centers);
        // Every node only looks at where the others were before this round.
        let step = |(i, (n, out)): (usize, (&route::Node, &mut V))| {
            if n.parents.is_empty() || (n.child.is_none() && n.layer > 0) {
                return false;
            }
            let mut moved = false;
            let r = radius(i) as f32 * 1e-6;
            let mut depth = 0.;
            let mut hit = [0.; 2];
            let mut center = prev[i];
            for (j, layer) in edges.iter().enumerate().take(ends[i] + 1).skip(n.layer) {
                let r2 = (r * r) as f64 - ((j - n.layer) as f64 * p.layer_height).powi(2);
                if r2 <= 0. {
                    break;
                }
                let reach = r2.sqrt();
                for part in layer.iter().filter(|part| !part.out_of_reach(center, reach)) {
                    for &(a, d) in &part.lines {
                        let t = (dot(sub(center, a), d) / dot(d, d)).clamp(0., 1.);
                        let q = shift(a, d, t);
                        let overlap = reach - len(sub(center, q));
                        if overlap > depth {
                            depth = overlap;
                            hit = single(q)
                        }
                    }
                }
            }
            let limit = |current: V, mut candidate: V| {
                for j in n.child.into_iter().chain(n.parents.iter().copied()) {
                    let allowed = ((if n.child == Some(j) { radius(j) - radius(i) } else { radius(i) - radius(j) })
                        .max(0)
                        + s.slow) as f64
                        * 1e-6;
                    let allowed = allowed.max(len(sub(current, prev[j])));
                    let delta = sub(candidate, prev[j]);
                    let dist = len(delta);
                    if dist > allowed && dist > EPSILON {
                        candidate = shift(prev[j], delta, allowed / dist)
                    }
                }
                single(candidate)
            };
            if depth > 0. {
                moved |= depth > EPSILON;
                let nudge = (depth + 0.1).min(0.5);
                let d = single(sub(center, hit));
                let l = len(d);
                if l > 0. {
                    center = limit(center, shift(center, d.map(|x| x / l * nudge), nudge))
                }
            }
            let w = r as f64;
            let avg = std::array::from_fn(|k| {
                let mut accum = 0.;
                let mut weight = 0.;
                for &j in &n.parents {
                    accum += w * prev[j][k];
                    weight += w;
                }
                if let Some(j) = n.child {
                    accum += weight * prev[j][k];
                    weight += weight
                }
                accum / weight
            });
            let d = sub(shift(center.map(|x| x * 0.5), avg, 0.5), center);
            let length = len(d);
            *out = if length > 0. { limit(center, shift(center, d, length.min(0.2) / length)) } else { center };
            moved
        };
        let moved =
            nodes.par_iter().zip(&mut centers).enumerate().with_min_len(16).map(step).reduce(|| false, |a, b| a | b);
        if !moved {
            break;
        }
    }
    for (node, c) in nodes.iter_mut().zip(centers) {
        let [x, y] = c.map(|v| (v as f32 / 1e-6) as i64);
        node.point = Point::new(x, y);
    }
}

use orca_mesh::{
    IndexedTriangleSet,
    slicer::{MeshSlicingParams, SlicingMode, slice_mesh},
};
use std::{array::from_fn, ops::Range};
type F = [f32; 3];
fn norm2([x, y, z]: F) -> f32 {
    x * x + (y * y + z * z)
}
fn normalize(v: F) -> F {
    let l = norm2(v).sqrt();
    v.map(|x| x / l)
}
fn unit(v: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = v;
    let l = ((x * x + y * y) + z * z).sqrt();
    v.map(|a| a / l)
}
fn steps(r: f32, arc: f64) -> usize {
    let step = (2. * (1. - (0.015f32 / r) as f64).acos()) as f32;
    (arc / step as f64).ceil() as usize
}
#[derive(Default)]
struct Tube {
    vertices: Vec<F>,
    faces: Vec<[usize; 3]>,
    ring: Range<usize>,
}
impl Tube {
    fn add_ring(&mut self, center: F, n: F, r: f32) {
        let count = steps(r, 2. * PI).max(3);
        let step = (2. * PI / count as f64) as f32;
        let x = normalize([n[2], 0., -n[0]]);
        let y = normalize([n[1] * x[2], n[2] * x[0] - n[0] * x[2], -n[1] * x[0]]);
        let mut angle = 0_f32;
        let start = self.vertices.len();
        for _ in 0..count {
            let (sin, cos) = angle.sin_cos();
            self.vertices.push(from_fn(|k| center[k] + x[k] * r * cos + y[k] * r * sin));
            angle += step;
        }
        let ring = start..self.vertices.len();
        if self.ring.is_empty() {
            for v in ring.clone() {
                self.faces.push([0, v, if v == start { ring.end - 1 } else { v - 1 }])
            }
        } else {
            let d = |i: usize, j: usize| norm2(from_fn(|k| self.vertices[i][k] - self.vertices[j][k]));
            let mut a = self.ring.start;
            let mut b = ring.clone().min_by(|&i, &j| d(i, a).partial_cmp(&d(j, a)).unwrap()).unwrap();
            let (mut m, mut n) = (self.ring.len(), ring.len());
            while m + n > 0 {
                let u = if a + 1 == self.ring.end { self.ring.start } else { a + 1 };
                let v = if b + 1 == ring.end { start } else { b + 1 };
                if n == 0 || m > 0 && d(u, b) < d(v, a) {
                    self.faces.push([a, u, b]);
                    a = u;
                    m -= 1;
                } else {
                    self.faces.push([a, v, b]);
                    b = v;
                    n -= 1;
                }
            }
        }
        self.ring = ring;
    }
    fn cap(mut self, center: F) -> IndexedTriangleSet {
        let i = self.vertices.len();
        self.vertices.push(center);
        for v in self.ring.clone() {
            self.faces.push([i, if v == self.ring.start { self.ring.end - 1 } else { v - 1 }, v])
        }
        IndexedTriangleSet::new(self.vertices, self.faces).expect("finite branch with adjacent rings")
    }
}

pub(super) fn slices(
    s: &TreeSettings,
    p: &SlicingParameters,
    path: &[(Point, i64)],
    start: usize,
    root: bool,
    tip: bool,
) -> (usize, Vec<Paths>) {
    let pos = |i: usize| {
        let [x, y] = mm(path[i].0);
        [x, y, s.layer_z(p, start + i)]
    };
    let r = |i: usize| path[i].1 as f32 * 1e-6;
    let dir = |i| unit(from_fn(|k| pos(i + 1)[k] - pos(i)[k]));
    let mut tube = Tube::default();
    let mut first = start;
    if start == 0 && root {
        let mut bottom = pos(0).map(|x| x as f32);
        bottom[2] = 0.;
        tube.vertices.push(bottom);
        tube.add_ring(bottom, [0., 0., 1.], r(0));
        tube.add_ring(pos(0).map(|x| x as f32), [0., 0., 1.], r(0));
    } else {
        let n = dir(0);
        let count = steps(r(0), FRAC_PI_2);
        let step = (FRAC_PI_2 / count as f64) as f32;
        let at = |cos: f32| from_fn(|k| (pos(0)[k] - n[k] * r(0) as f64 * cos as f64) as f32);
        tube.vertices.push(at(1.));
        if !root {
            first = first.min(s.layer_index(p, at(1.)[2] as f64, true))
        }
        let mut angle = step;
        for _ in 1..count {
            tube.add_ring(at(angle.cos()), n.map(|v| v as f32), r(0) * angle.sin());
            angle += step;
        }
    }
    let end = path.len() - 1;
    for i in 1..end {
        let (prev, next) = (dir(i - 1), dir(i));
        let norm = unit(from_fn(|k| prev[k] + next[k]));
        tube.add_ring(pos(i).map(|x| x as f32), norm.map(|x| x as f32), r(i));
    }
    let norm = dir(end - 1);
    let count = steps(r(end), FRAC_PI_2);
    let step = (FRAC_PI_2 / count as f64) as f32;
    let mut angle = FRAC_PI_2 as f32;
    let at = |cos: f32| from_fn(|k| (pos(end)[k] + norm[k] * r(end) as f64 * cos as f64) as f32);
    for _ in 0..count {
        tube.add_ring(at(angle.cos()), norm.map(|x| x as f32), r(end) * angle.sin());
        angle -= step;
    }
    let mesh = tube.cap(at(1.));
    let mut last = start + end;
    if !tip {
        last = last.max(s.layer_index(p, at(1.)[2] as f64, false))
    }
    let z: Vec<_> = (first..=last)
        .map(|i| ((s.layer_z(p, i) + if i > 0 { s.layer_z(p, i - 1) } else { 0. }) * 0.5) as f32)
        .collect();
    (first, slice_mesh(&mesh, &z, MeshSlicingParams { mode: SlicingMode::Positive, ..Default::default() }))
}
