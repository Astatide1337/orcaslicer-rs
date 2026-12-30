//! Refine a triangulated disk before projecting its new vertices back
//! onto the unmodified shell. Each stored face starts at the target of
//! its chosen halfedge, which determines split and flip order.
use super::Face;
use std::collections::{HashMap, HashSet};

type V = [f64; 3];

fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn len(a: V) -> f64 {
    dot(a, a).sqrt()
}
fn angle(a: V, b: V, c: V) -> f64 {
    let (u, v) = (sub(a, b), sub(c, b));
    (dot(u, v) / (len(u) * len(v))).clamp(-1., 1.).acos().to_degrees()
}
fn sides([a, b, c]: Face) -> [(usize, usize, usize); 3] {
    [(c, a, b), (a, b, c), (b, c, a)]
}
struct Patch {
    vertices: Vec<V>,
    faces: Vec<Face>,
    edges: HashMap<(usize, usize), (usize, usize)>,
}
impl Patch {
    fn insert(&mut self, i: usize, f: Face) {
        if i == self.faces.len() {
            self.faces.push(f);
        } else {
            self.faces[i] = f;
        }
        for (a, b, c) in sides(f) {
            self.edges.insert((a, b), (i, c));
        }
    }
    fn relax(&mut self, a: usize, b: usize) -> bool {
        let (Some(&(i, c)), Some(&(j, d))) = (self.edges.get(&(a, b)), self.edges.get(&(b, a))) else { return false };
        if self.edges.contains_key(&(c, d)) || self.edges.contains_key(&(d, c)) {
            return false;
        }
        let [p, q, r, s] = [a, b, c, d].map(|v| self.vertices[v]);
        if angle(p, r, q) + angle(p, s, q) <= 180. {
            return false;
        }
        for v in [p, q] {
            let (m, n) = (sub(r, v), sub(s, v));
            if (0..3).all(|k| m[k] * n[(k + 1) % 3] == n[k] * m[(k + 1) % 3]) {
                return false;
            }
        }
        self.edges.remove(&(a, b));
        self.edges.remove(&(b, a));
        self.insert(i, [d, b, c]);
        self.insert(j, [c, a, d]);
        true
    }
    fn refine(&mut self) -> Option<()> {
        // CGAL refine_impl initializes each boundary scale from its two
        // incident rim edges. New vertices inherit the mean parent scale.
        let mut scale = vec![0.; self.vertices.len()];
        let mut degree = vec![0; scale.len()];
        for &(a, b) in self.edges.keys() {
            if !self.edges.contains_key(&(b, a)) {
                let l = len(sub(self.vertices[a], self.vertices[b]));
                for i in [a, b] {
                    scale[i] += l;
                    degree[i] += 1;
                }
            }
        }
        for (s, n) in scale.iter_mut().zip(degree) {
            if n != 2 {
                return None;
            }
            *s /= n as f64;
        }
        let mut all: Vec<_> = (0..self.faces.len()).collect();
        let original = self.faces.len();
        for _ in 0..10 {
            let mut new = vec![];
            for &i in &all {
                let f = self.faces[i];
                let [a, b, c] = f;
                let center =
                    std::array::from_fn(|k| (self.vertices[a][k] + self.vertices[b][k] + self.vertices[c][k]) / 3.);
                let avg = (scale[a] + scale[b] + scale[c]) / 3.;
                if !f.iter().all(|&v| std::f64::consts::SQRT_2 * len(sub(center, self.vertices[v])) > scale[v].max(avg))
                {
                    continue;
                }
                // Reject explosive subdivision before quadratic patch checks.
                if self.vertices.len() >= 4096 {
                    return None;
                }
                let p = self.vertices.len();
                self.vertices.push(center);
                scale.push(avg);
                let n = self.faces.len();
                self.insert(i, [a, p, c]);
                self.insert(n, [b, p, a]);
                self.insert(n + 1, [c, p, b]);
                new.extend([n + 1, n]);
                for (x, y, _) in sides(f) {
                    self.relax(x, y);
                }
            }
            if new.is_empty() {
                break;
            }
            let mut seen = HashSet::new();
            let mut order = vec![];
            for i in (0..original).chain(new.iter().copied()) {
                for (a, b, _) in sides(self.faces[i]) {
                    if self.edges.contains_key(&(b, a)) && seen.insert((a.min(b), a.max(b))) {
                        order.push((a, b));
                    }
                }
            }
            let mut changed = false;
            for (a, b) in order {
                changed |= self.relax(a, b);
            }
            if !changed {
                break;
            }
            all.extend(new);
        }
        Some(())
    }
}

pub(super) fn adapt(
    faces: &mut Vec<Face>,
    points: &mut Vec<[f32; 3]>,
    tree: &orca_geometry::AabbTreeTriangles<'_>,
) -> Result<(), &'static str> {
    let mut patch = Patch { vertices: vec![], faces: vec![], edges: HashMap::new() };
    let mut ids = vec![];
    let mut index = HashMap::new();
    for (i, face) in faces.iter().enumerate() {
        let mut f = face.map(|v| {
            *index.entry(v).or_insert_with(|| {
                ids.push(v);
                patch.vertices.push(points[v].map(f64::from));
                ids.len() - 1
            })
        });
        f.rotate_right(1);
        patch.insert(i, f);
    }
    patch.refine().ok_or("refinement limit exceeded")?;
    if patch.vertices.len() == ids.len() {
        return Ok(());
    }
    let start = points.len();
    for p in &mut patch.vertices[ids.len()..] {
        let (_, _, q) = tree.closest(*p, f64::INFINITY).ok_or("patch projection failed")?;
        *p = q;
        ids.push(points.len());
        points.push(q.map(|v| v as f32));
    }
    // Check projection in double precision before the mesh rounds to f32.
    let valid = super::local::valid(&patch.faces, &patch.vertices);
    let refined: Vec<_> = patch.faces.into_iter().map(|[a, b, c]| [ids[b], ids[c], ids[a]]).collect();
    if valid {
        *faces = refined;
    } else {
        points.truncate(start);
    }
    Ok(())
}
