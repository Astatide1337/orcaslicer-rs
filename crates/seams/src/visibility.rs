//! TriangleSetSampling.cpp and GCode/SeamPlacer.cpp.
use crate::{Candidate, Mode};
use orca_fill::random::Random;
use orca_geometry::{AabbTreeTriangles, KDTreeIndirect, Vec3f as V};
use rayon::prelude::*;
use std::array::from_fn;

fn sub(a: V, b: V) -> V {
    from_fn(|i| a[i] - b[i])
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
/// Eigen adds the squares of a float triple as `x + (y + z)`, unlike its dot product.
fn squared(a: V) -> f32 {
    a[0] * a[0] + (a[1] * a[1] + a[2] * a[2])
}
fn norm(a: V) -> f32 {
    squared(a).sqrt()
}
fn unit(a: V) -> V {
    let n = norm(a);
    if n > 0. { a.map(|x| x / n) } else { a }
}
fn cross(a: V, b: V) -> V {
    from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}

pub struct Sample {
    pub position: V,
    pub normal: V,
    pub face: usize,
    pub visibility: f32,
}
pub struct Samples {
    pub samples: Vec<Sample>,
    pub radius: f32,
}
impl Samples {
    pub fn apply<'a>(&self, points: impl ParallelIterator<Item = &'a mut Candidate>) {
        let positions: Vec<_> = self.samples.iter().map(|s| s.position.map(f64::from)).collect();
        let tree = KDTreeIndirect::new(&positions);
        points.for_each(|p| {
            let ids = tree.nearby(p.position.map(f64::from), self.radius.into());
            if ids.is_empty() {
                p.visibility = 1.;
                return;
            }
            let mut sum = 0.;
            let mut weight = 0.;
            for i in ids {
                let sample = &self.samples[i];
                let delta = sub(p.position, sample.position);
                let w = (self.radius - dot(delta, sample.normal).abs()) + (self.radius - norm(delta));
                sum += w * sample.visibility;
                weight += w;
            }
            p.visibility = sum / weight;
        });
    }
}
pub const SAMPLE_COUNT: usize = 30000;
/// Faces from negative volumes follow all solid faces.
pub fn sample(
    vertices: &[V],
    faces: &[[usize; 3]],
    negative_start: usize,
    mode: Mode,
    count: usize,
) -> Option<Samples> {
    let tree = AabbTreeTriangles::new_f32(vertices, faces, 0.)?;
    let mut total = 0f32;
    let mut areas = Vec::with_capacity(faces.len());
    let mut normals = Vec::with_capacity(faces.len());
    for face in faces {
        let [a, b, c] = face.map(|i| vertices[i]);
        let n = cross(sub(b, a), sub(c, a));
        total += 0.5 * norm(n);
        areas.push(total);
        normals.push(unit(n));
    }
    if total <= 0. || count == 0 {
        return None;
    }
    let mut rng = Random::new(27644437);
    let mut random = || ((rng.draw() as f64) / 18446744073709551616.).min(1f64.next_down());
    let directions: [V; 25] = from_fn(|i| {
        let x = (i / 5) as f32 * 0.2 + 0.1;
        let y = (i % 5) as f32 * 0.2 + 0.1;
        let theta = std::f32::consts::TAU * x;
        let r = 2. * (y - y * y).sqrt();
        [theta.cos() * r, theta.sin() * r, (1. - 2. * y).abs()]
    });
    // The draws depend on each other; the rays do not.
    let draws: Vec<_> = (0..count).map(|_| [random(), random(), random()]).collect();
    let samples = draws
        .into_par_iter()
        .map(|[t, u, v]| {
            let t = t * f64::from(total);
            let mut face = areas.partition_point(|&a| f64::from(a) <= t);
            while face + 1 < areas.len() && areas[face + 1] == areas[face] {
                face += 1
            }
            let u = u.sqrt();
            let [a, b, c] = faces[face].map(|i| vertices[i]);
            let position: V =
                from_fn(|i| a[i] * ((1. - u) as f32) + b[i] * ((u * (1. - v)) as f32) + c[i] * ((v * u) as f32));
            let normal = unit(cross(sub(b, a), sub(c, b)));
            let mut visibility = 1.;
            if mode == Mode::AlignedBack {
                visibility += ((-normal[1] + 1.2) * 0.5).clamp(0., 1.)
            }
            let z = unit(normal);
            let axis = if z[0].abs() > 0.99 { [0., 1., 0.] } else { [1., 0., 0.] };
            let y = unit(cross(z, axis));
            let x = cross(y, z);
            let sign = if face >= negative_start { -1. } else { 1. };
            let origin = from_fn(|i| f64::from(position[i] + sign * normal[i] * 0.01));
            for [u, v, w] in directions {
                let dir: V = from_fn(|i| sign * (u * x[i] + v * y[i] + w * z[i]));
                let ray = dir.map(f64::from);
                let occluded = if negative_start >= faces.len() {
                    tree.first_hit(origin, ray, 1e-6).is_some_and(|h| dot(normals[h.face], dir) <= 0.)
                } else {
                    let hits = tree.all_hits(origin, ray, 1e-6);
                    !hits.is_empty()
                        && hits
                            .iter()
                            .map(|h| {
                                let d = dot(normals[h.face], dir);
                                let side = i32::from(d > 0.) - i32::from(d < 0.);
                                if h.face >= negative_start { -side } else { side }
                            })
                            .sum::<i32>()
                            == 0
                };
                if occluded {
                    visibility -= 1. / 25.
                }
            }
            Sample { position, normal, face, visibility }
        })
        .collect();
    let area = 4. / (-0.9f32.ln() * (count as f32 / total));
    Some(Samples { samples, radius: (f64::from(area) / std::f64::consts::PI).sqrt() as f32 })
}

// libstdc++ draws two positions at a time for a forward shuffle.
fn shuffle(ids: &mut [usize], rng: &mut Random) {
    let mut i = 1;
    if ids.len().is_multiple_of(2) {
        ids.swap(i, rng.index(2));
        i += 1;
    }
    while i < ids.len() {
        let n = i + 2;
        let x = rng.index((i + 1) * n);
        ids.swap(i, x / n);
        ids.swap(i + 1, x % n);
        i += 2;
    }
}

fn root(parent: &mut [usize], mut v: usize) -> usize {
    while parent[v] != v {
        parent[v] = parent[parent[v]];
        v = parent[v];
    }
    v
}

fn remove(neighbors: &mut [orca_mesh::Neighbors], removed: &mut [bool], face: usize, other: Option<usize>) {
    removed[face] = true;
    let [a, b, c] = neighbors[face];
    let left = if a == other { b } else { a };
    let right = if c == other { b } else { c };
    for (from, to) in [(left, right), (right, left)] {
        // Upstream skips face zero when reconnecting neighbors.
        if let Some(i) = from.filter(|&i| i > 0)
            && let Some(slot) = neighbors[i].iter_mut().find(|x| **x == Some(face))
        {
            *slot = to;
        }
    }
}

fn scores(mesh: &orca_mesh::IndexedTriangleSet) -> Vec<f32> {
    let mut normals = vec![[0.; 3]; mesh.vertices().len()];
    let mut weights = vec![0.; normals.len()];
    for (i, face) in mesh.indices().iter().enumerate() {
        let [a, b, c] = mesh.triangle(i);
        let n = unit(cross(sub(b, a), sub(c, a)));
        let (x, y, z) = (norm(sub(a, b)), norm(sub(b, c)), norm(sub(c, a)));
        for (&v, w) in face.iter().zip([x * z, x * y, y * z]) {
            normals[v] = from_fn(|j| normals[v][j] + n[j] * w);
            weights[v] += w;
        }
    }
    let mut score = vec![1f32; normals.len()];
    for (i, face) in mesh.indices().iter().enumerate() {
        let n = mesh.face_normal(i);
        for &v in face {
            score[v] = score[v].min(dot(n, normals[v].map(|x| x / weights[v])));
        }
    }
    score
}

/// ShortEdgeCollapse.cpp. Keep the sharper endpoint of each short edge.
pub fn collapse(mesh: &mut orca_mesh::IndexedTriangleSet, target: usize) {
    let vertices = mesh.vertices();
    let faces = mesh.indices();
    let mut ids: Vec<_> = (0..faces.len()).collect();
    let mut parent: Vec<_> = (0..vertices.len()).collect();
    if ids.len() > target {
        let mut neighbors = mesh.face_neighbors();
        let mut removed = vec![false; ids.len()];
        let score = scores(mesh);
        let mut rng = Random::new(27644437);
        let mut ratio = 1f32;
        let mut length = 0.2f32;
        while ids.len() > target {
            length = (f64::from(length) * (2. - f64::from(ratio))) as f32;
            shuffle(&mut ids, &mut rng);
            let mut remaining = ids.len() - target;
            for &i in &ids {
                if removed[i] {
                    continue;
                }
                for j in 0..3 {
                    let mut keep = root(&mut parent, faces[i][j]);
                    let mut drop = root(&mut parent, faces[i][(j + 1) % 3]);
                    let d = sub(vertices[keep], vertices[drop]);
                    if squared(d) > length * length {
                        continue;
                    }
                    if score[drop] < score[keep] {
                        std::mem::swap(&mut keep, &mut drop)
                    }
                    parent[drop] = keep;
                    let other = neighbors[i][j];
                    remove(&mut neighbors, &mut removed, i, other);
                    if let Some(next) = other {
                        remove(&mut neighbors, &mut removed, next, Some(i))
                    }
                    remaining = remaining.saturating_sub(2);
                    break;
                }
                if remaining == 0 {
                    break;
                }
            }
            let before = ids.len();
            ids.retain(|&i| !removed[i]);
            ratio = (before - ids.len()) as f32 / before as f32;
        }
    }
    let mut index = vec![None; vertices.len()];
    let mut points = vec![];
    let mut triangles = vec![];
    for i in ids {
        let face = faces[i].map(|v| root(&mut parent, v));
        let [a, b, c] = face;
        if a != b && a != c && b != c {
            triangles.push(face.map(|v| {
                *index[v].get_or_insert_with(|| {
                    points.push(vertices[v]);
                    points.len() - 1
                })
            }));
        }
    }
    *mesh = orca_mesh::IndexedTriangleSet::new(points, triangles).expect("mesh is a subset of the input");
}
