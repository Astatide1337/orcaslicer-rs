//! TextureBakeMesh and TextureBakeSubdivide. Coordinates are welded before
//! marking edges, while each side of a crease keeps an independent normal.
mod decimate;
mod pipeline;
mod regularize;
use orca_mesh::IndexedTriangleSet as Mesh;
pub use pipeline::pipeline;
pub(crate) use pipeline::refine;
use std::collections::{HashMap, HashSet};
type Point = [f64; 3];
type Key = [i64; 3];
type Face = [usize; 3];
type Edge = [usize; 2];
pub(crate) fn key(p: Point) -> Key {
    p.map(|x| (f64::from(x as f32) * 1e5 + 0.5).floor() as i64)
}
fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: Point, default: Point) -> Point {
    let len = dot(a, a).sqrt();
    if len > 0. { a.map(|x| x / len) } else { default }
}
fn normal(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}
const Z: Point = [0., 0., 1.];
struct Vertex {
    p: Point,
    n: Point,
    canon: usize,
}
pub struct Subdivision {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub parent: Vec<usize>,
    pub excluded: Vec<f32>,
    pub capped: bool,
    pub moved: bool,
}
impl Subdivision {
    pub fn welded(&self) -> Result<Mesh, &'static str> {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut map = HashMap::new();
        for points in self.positions.chunks_exact(3) {
            let f: Face = std::array::from_fn(|i| {
                *map.entry(key(points[i].map(f64::from))).or_insert_with(|| {
                    vertices.push(points[i]);
                    vertices.len() - 1
                })
            });
            if f[0] != f[1] && f[1] != f[2] && f[2] != f[0] {
                indices.push(f)
            }
        }
        Mesh::new(vertices, indices).map_err(|_| "Invalid welded mesh")
    }
}
struct Store {
    vertices: Vec<Vertex>,
    canon: HashMap<Key, usize>,
    fast: bool,
}
impl Store {
    fn index(&mut self, mesh: &Mesh) -> Vec<Face> {
        let mut clusters: HashMap<usize, Vec<(usize, Point)>> = HashMap::new();
        let mut faces = Vec::new();
        for face in mesh.indices() {
            let [a, b, c] = face.map(|i| mesh.vertices()[i].map(f64::from));
            let raw = normal(sub(b, a), sub(c, a));
            let u = unit(raw, Z);
            let n = if self.fast {
                let [a, b, c] = face.map(|i| mesh.vertices()[i]);
                let r = super::texture::cross(super::texture::sub(b, a), super::texture::sub(c, a));
                let l = super::texture::sq(r).sqrt();
                if l > 0. { r.map(|x| f64::from(x / l)) } else { Z }
            } else {
                raw
            };
            faces.push([a, b, c].map(|p| {
                let id = self.vertices.len();
                let canon = *self.canon.entry(key(p)).or_insert(id);
                let group = clusters.entry(canon).or_default();
                for (i, avg) in group.iter_mut() {
                    if self.fast || dot(*avg, u) >= 30f64.to_radians().cos() {
                        self.vertices[*i].n = add(self.vertices[*i].n, n);
                        *avg = unit(add(*avg, u), [0.; 3]);
                        return *i;
                    }
                }
                self.vertices.push(Vertex { p, n, canon });
                group.push((id, u));
                id
            }));
        }
        for v in &mut self.vertices {
            v.n = unit(v.n, Z)
        }
        faces
    }
    fn midpoint(&mut self, cache: &mut HashMap<Edge, usize>, a: usize, b: usize) -> usize {
        *cache.entry([a.min(b), a.max(b)]).or_insert_with(|| {
            let x = &self.vertices[a];
            let y = &self.vertices[b];
            let p = add(x.p, y.p).map(|c| c * 0.5);
            let n = unit(add(x.n, y.n), x.n);
            let id = self.vertices.len();
            let canon = if self.fast { id } else { *self.canon.entry(key(p)).or_insert(id) };
            self.vertices.push(Vertex { p, n, canon });
            id
        })
    }
    fn edge(&self, [a, b]: Edge) -> Edge {
        let [x, y] = [a, b].map(|i| self.vertices[i].canon);
        [x.min(y), x.max(y)]
    }
}
fn edges([a, b, c]: Face) -> [Edge; 3] {
    [[a, b], [b, c], [c, a]]
}
pub fn subdivide(
    mesh: &Mesh,
    length: f64,
    excluded: &[bool],
    fast: bool,
    cap: usize,
    mut progress: impl FnMut(usize) -> bool,
) -> Result<Subdivision, &'static str> {
    if !length.is_finite()
        || length <= 0.
        || (!excluded.is_empty() && excluded.len() != mesh.indices().len())
        || mesh.indices().len() > 4_000_000
    {
        return Err("Invalid subdivision input");
    }
    let mut store = Store { vertices: vec![], canon: HashMap::new(), fast };
    let mut faces = store.index(mesh);
    let mut parent: Vec<_> = (0..faces.len()).collect();
    let mut capped = false;
    for _ in 0..12 {
        if faces.len() >= cap {
            capped = true;
            break;
        }
        if !progress(faces.len()) {
            return Err("Subdivision cancelled");
        }
        let mut marked = HashSet::new();
        for (&f, &pid) in faces.iter().zip(&parent) {
            if excluded.get(pid) == Some(&true) {
                continue;
            }
            for [a, b] in edges(f) {
                let d = sub(store.vertices[a].p, store.vertices[b].p);
                if dot(d, d) > length * length {
                    marked.insert(store.edge([a, b]));
                }
            }
        }
        if marked.is_empty() {
            break;
        }
        let masks: Vec<_> = faces.iter().map(|&f| edges(f).map(|e| marked.contains(&store.edge(e)))).collect();
        let count = faces.len() + masks.iter().flatten().filter(|&&b| b).count();
        if count > cap {
            capped = true;
            break;
        }
        if count > 4_000_000 {
            return Err("Subdivision exceeds memory budget");
        }
        drop(marked);
        let mut cache = HashMap::new();
        let mut next = Vec::with_capacity(count);
        let mut ids = Vec::with_capacity(count);
        for (([a, b, c], pid), [ab, bc, ca]) in faces.into_iter().zip(parent).zip(masks) {
            let mut mid = |i, j| store.midpoint(&mut cache, i, j);
            let x = if ab { mid(a, b) } else { 0 };
            let y = if bc { mid(b, c) } else { 0 };
            let z = if ca { mid(c, a) } else { 0 };
            match (ab, bc, ca) {
                (false, false, false) => next.push([a, b, c]),
                (true, true, true) => next.extend([[a, x, z], [x, b, y], [z, y, c], [x, y, z]]),
                (true, false, false) => next.extend([[a, x, c], [x, b, c]]),
                (false, true, false) => next.extend([[a, b, y], [a, y, c]]),
                (false, false, true) => next.extend([[a, b, z], [z, b, c]]),
                (false, true, true) => next.extend([[a, b, y], [a, y, z], [c, z, y]]),
                (true, false, true) => next.extend([[a, x, z], [x, b, c], [x, c, z]]),
                (true, true, false) => next.extend([[b, y, x], [a, x, y], [a, y, c]]),
            }
            ids.resize(next.len(), pid);
        }
        faces = next;
        parent = ids;
        capped = faces.len() >= cap;
    }
    let mut out = Subdivision {
        parent,
        positions: Vec::with_capacity(3 * faces.len()),
        normals: Vec::with_capacity(3 * faces.len()),
        excluded: vec![],
        capped,
        moved: false,
    };
    for (f, &pid) in faces.into_iter().zip(&out.parent) {
        for i in f {
            let v = &store.vertices[i];
            out.positions.push(v.p.map(|x| x as f32));
            out.normals.push(v.n.map(|x| x as f32));
            if let Some(&b) = excluded.get(pid) {
                out.excluded.push(u8::from(b) as f32)
            }
        }
    }
    Ok(out)
}
#[derive(Clone, Copy)]
pub struct Displace {
    pub amplitude: f32,
    pub symmetric: bool,
    pub bottom_angle: f32,
    pub top_angle: f32,
    pub no_downward: bool,
    pub min_z: f32,
    pub blend_iterations: u8,
    pub falloff: f32,
}
impl Default for Displace {
    fn default() -> Self {
        Self {
            amplitude: 0.4,
            symmetric: false,
            bottom_angle: 5.,
            top_angle: 0.,
            no_downward: false,
            min_z: 0.,
            blend_iterations: 32,
            falloff: 0.,
        }
    }
}
impl Subdivision {
    pub fn displace(&mut self, settings: Displace, mut sample: impl FnMut([f32; 3], [f32; 3], [f32; 3]) -> f32) {
        use super::texture::{cross, sq, sub as diff};
        let mut map = HashMap::new();
        let mut pos = vec![];
        let ids: Vec<_> = self
            .positions
            .iter()
            .map(|&p| {
                *map.entry(key(p.map(f64::from))).or_insert_with(|| {
                    pos.push(p);
                    pos.len() - 1
                })
            })
            .collect();
        let n = pos.len();
        drop(map);
        let mut smooth = vec![[0.; 3]; n];
        let mut area = vec![0.; n];
        let mut mask = vec![0.; n];
        let mut sealed = vec![false; n];
        let mut neighbors = vec![vec![]; n];
        for t in (0..ids.len()).step_by(3) {
            let [a, b, c] = [t, t + 1, t + 2].map(|i| self.positions[i].map(f64::from));
            let raw = normal(sub(b, a), sub(c, a));
            let weight = dot(raw, raw).sqrt();
            let nz = if weight > 1e-12 { raw[2] / weight } else { 0. };
            let angle = nz.abs().min(1.).acos().to_degrees();
            let limit = if nz < 0. { settings.bottom_angle } else { settings.top_angle };
            let excluded = !self.excluded.is_empty()
                && (self.excluded[t] + self.excluded[t + 1] + self.excluded[t + 2]) / 3. > 0.99;
            for i in t..t + 3 {
                let id = ids[i];
                sealed[id] |= excluded;
                smooth[id] = add(smooth[id], self.normals[i].map(|v| v as f64 * weight));
                area[id] += weight;
                if limit > 0. && angle <= limit as f64 {
                    mask[id] += weight
                }
                let j = ids[t + (i + 1) % 3];
                if j != id && settings.blend_iterations > 0 {
                    neighbors[id].push(j);
                    neighbors[j].push(id)
                }
            }
        }
        let mut boundary = vec![];
        for i in 0..n {
            smooth[i] = unit(smooth[i], Z);
            if area[i] > 0. {
                mask[i] /= area[i]
            }
            if settings.falloff > 0. && (sealed[i] || (mask[i] > 0. && mask[i] < 1.)) {
                boundary.push(pos[i])
            }
        }
        let mut blend = smooth.clone();
        for _ in 0..settings.blend_iterations {
            blend = neighbors
                .iter()
                .enumerate()
                .map(|(i, adj)| {
                    if adj.is_empty() {
                        return blend[i];
                    }
                    let sum = adj.iter().fold([0.; 3], |a, &j| add(a, blend[j])).map(|x| x / adj.len() as f64);
                    if dot(sum, sum).sqrt() > 1e-12 { unit(sum, Z) } else { blend[i] }
                })
                .collect();
        }
        let mut disp = vec![0.; n];
        for i in 0..n {
            let grey = sample(pos[i], smooth[i].map(|x| x as f32), blend[i].map(|x| x as f32)) as f64;
            if sealed[i] {
                continue;
            }
            let centered = if settings.symmetric { grey - 0.5 } else { grey };
            let ramp = boundary
                .iter()
                .map(|&q| sq(diff(q, pos[i])).sqrt() as f64 / settings.falloff as f64)
                .fold(1., f64::min);
            disp[i] = ramp * (1. - mask[i]) * centered * settings.amplitude as f64;
        }
        for (p, i) in self.positions.iter_mut().zip(ids) {
            let source = p.map(f64::from);
            let mut q = add(source, smooth[i].map(|x| x * disp[i]));
            if (mask[i] > 0.
                && ((settings.bottom_angle > 0. && q[2] < source[2]) || (settings.top_angle > 0. && q[2] > source[2])))
                || (settings.no_downward && (q[2] < source[2] || source[2] <= settings.min_z as f64 + 1e-5))
            {
                q[2] = source[2];
            }
            self.moved |= *p != q.map(|x| x as f32);
            *p = q.map(|x| x as f32);
        }
        for (p, ns) in self.positions.chunks_exact(3).zip(self.normals.chunks_exact_mut(3)) {
            let raw = cross(diff(p[1], p[0]), diff(p[2], p[0]));
            let l = sq(raw).sqrt();
            ns.fill(if l > 0. { raw.map(|x| x / l) } else { raw });
        }
    }
}
