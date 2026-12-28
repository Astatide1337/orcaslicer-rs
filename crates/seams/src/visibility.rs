//! TriangleSetSampling.cpp and GCode/SeamPlacer.cpp.
use crate::{Candidate, Mode};
use orca_fill::random::Random;
use orca_geometry::{AabbTreeTriangles, KDTreeIndirect, Vec3f as V};
use std::array::from_fn;

fn sub(a: V, b: V) -> V {
    from_fn(|i| a[i] - b[i])
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: V) -> f32 {
    dot(a, a).sqrt()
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
    pub fn apply(&self, points: &mut [Candidate]) {
        let positions: Vec<_> = self.samples.iter().map(|s| s.position.map(f64::from)).collect();
        let tree = KDTreeIndirect::new(&positions);
        for p in points {
            let ids = tree.nearby(p.position.map(f64::from), self.radius.into());
            if ids.is_empty() {
                p.visibility = 1.;
                continue;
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
        }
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
    let mut samples = Vec::with_capacity(count);
    for _ in 0..count {
        let t = random() * f64::from(total);
        let mut face = areas.partition_point(|&a| f64::from(a) <= t);
        while face + 1 < areas.len() && areas[face + 1] == areas[face] {
            face += 1
        }
        let u = random().sqrt();
        let v = random();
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
        samples.push(Sample { position, normal, face, visibility })
    }
    let area = 4. / (-0.9f32.ln() * (count as f32 / total));
    Some(Samples { samples, radius: (f64::from(area) / std::f64::consts::PI).sqrt() as f32 })
}
