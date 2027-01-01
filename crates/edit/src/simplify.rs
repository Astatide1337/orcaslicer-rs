//! QuadricEdgeCollapse.cpp. Equal error values follow the traversal and
//! replacement order of MutablePriorityQueue.hpp's 32-slot miniheaps.
use orca_mesh::{Face, IndexedTriangleSet as Mesh};
use orca_model::{ModelVolume, ObjectId, TriangleSelector};
use std::array::from_fn;
type Point = [f32; 3];
type Double = [f64; 3];
type Quadric = [f64; 10];

struct Heap {
    ids: Vec<usize>,
    positions: Vec<usize>,
    values: Vec<f32>,
}
impl Heap {
    fn swap(&mut self, i: usize, j: usize) {
        self.ids.swap(i, j);
        self.positions[self.ids[i]] = i;
        self.positions[self.ids[j]] = j;
    }
    fn less(&self, i: usize, j: usize) -> bool {
        self.values[self.ids[i]] < self.values[self.ids[j]]
    }
    fn up(&mut self, mut i: usize) {
        while i > 1 {
            let offset = i % 32;
            let parent = if offset != 1 {
                i - offset + offset / 2
            } else {
                let block = i / 32 - 1;
                block / 32 * 32 + 16 + block % 32 / 2
            };
            if !self.less(parent, i) {
                self.swap(i, parent);
            }
            i = parent;
        }
    }
    fn push(&mut self, id: usize, value: f32) {
        if self.ids.len().is_multiple_of(32) {
            self.ids.push(usize::MAX);
        }
        let i = self.ids.len();
        self.ids.push(id);
        self.positions[id] = i;
        self.values[id] = value;
        self.up(i);
    }
    fn remove(&mut self, id: usize) {
        let pos = self.positions[id];
        let last = self.ids.pop().unwrap();
        if self.ids.len() % 32 == 1 {
            self.ids.pop();
        }
        if last == id {
            return;
        }
        self.ids[pos] = last;
        self.positions[last] = pos;
        let mut i = pos;
        loop {
            let k = i % 32;
            let mut child = if k < 16 { i + k } else { (i - k + 1 + (k - 16) * 2) * 32 + 1 };
            if child >= self.ids.len() {
                break;
            }
            let right = child + if k < 16 { 1 } else { 32 };
            if right < self.ids.len() && !self.less(child, right) {
                child = right;
            }
            if self.less(i, child) {
                break;
            }
            self.swap(i, child);
            i = child;
        }
        self.up(pos);
    }
}
fn normal(f: Face, v: &[Point]) -> Double {
    let [a, b, c] = f.map(|i| v[i].map(f64::from));
    let n: Double = from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        (b[j] - a[j]) * (c[k] - a[k]) - (b[k] - a[k]) * (c[j] - a[j])
    });
    let [x, y, z] = n;
    let len = (x * x + y * y + z * z).sqrt();
    if len > 0. { n.map(|x| x / len) } else { n }
}
fn determinant(q: Quadric, [a, b, c, d, e, f, g, h, i]: [usize; 9]) -> f64 {
    q[a] * q[e] * q[i] + q[c] * q[d] * q[h] + q[b] * q[f] * q[g]
        - q[c] * q[e] * q[g]
        - q[a] * q[f] * q[h]
        - q[b] * q[d] * q[i]
}
fn error(q: Quadric, [x, y, z]: Double) -> f64 {
    q[0] * x * x
        + 2. * q[1] * x * y
        + 2. * q[2] * x * z
        + 2. * q[3] * x
        + q[4] * y * y
        + 2. * q[5] * y * z
        + 2. * q[6] * y
        + q[7] * z * z
        + 2. * q[8] * z
        + q[9]
}
fn candidate(q: Quadric, a: Point, b: Point) -> (f64, Point) {
    let d = determinant(q, [0, 1, 2, 1, 4, 5, 2, 5, 7]);
    let p = if d.abs() < f64::EPSILON {
        let a = a.map(f64::from);
        let b = b.map(f64::from);
        let mid = from_fn(|i| (a[i] + b[i]) / 2.);
        [a, b, mid].into_iter().reduce(|x, y| if error(q, y) < error(q, x) { y } else { x }).unwrap()
    } else {
        let r = -1. / d;
        [
            r * determinant(q, [1, 2, 3, 4, 5, 6, 5, 7, 8]),
            -r * determinant(q, [0, 2, 3, 1, 5, 6, 2, 7, 8]),
            r * determinant(q, [0, 1, 3, 1, 4, 6, 2, 5, 8]),
        ]
    };
    (error(q, p), p.map(|v| v as f32))
}
fn sum(a: Quadric, b: Quadric) -> Quadric {
    from_fn(|i| a[i] + b[i])
}
fn rank(f: Face, v: &[Point], q: &[Quadric]) -> [(usize, f64); 3] {
    let mut edges = [2, 1, 0].map(|i| {
        let (a, b) = (f[i], f[(i + 1) % 3]);
        (i, candidate(sum(q[a], q[b]), v[a], v[b]).0)
    });
    edges.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    edges
}
fn unit(n: Point) -> Point {
    let [x, y, z] = n;
    let length = (x * x + (y * y + z * z)).sqrt();
    if length > 0. { n.map(|x| x / length) } else { n }
}
fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn flipped(p: Point, corner: usize, f: Face, v: &[Point], n: Point) -> bool {
    let [a, b] = [1, 2].map(|d| unit(from_fn(|i| v[f[(corner + d) % 3]][i] - p[i])));
    if dot(a, b).abs() > 1. - f32::EPSILON {
        return true;
    }
    let next = unit(from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    }));
    dot(next, n) < 0.2
}
type Links = Vec<(usize, usize)>;

fn reorder(edges: &mut Links, t: usize, u: usize) {
    let end = edges.len() - 2;
    for i in 0..end {
        for _ in 0..2 {
            let id = edges[i].0;
            if id == t {
                edges.swap(i, end)
            } else if id == u {
                edges.swap(i, end + 1)
            } else {
                break;
            }
        }
    }
}

struct Surface {
    points: Vec<Point>,
    faces: Vec<Face>,
    normals: Vec<Point>,
    quadrics: Vec<Quadric>,
    links: Vec<Links>,
}
impl Surface {
    fn new(mesh: &Mesh) -> Self {
        let mut s = Self {
            points: mesh.vertices().to_vec(),
            faces: mesh.indices().to_vec(),
            normals: Vec::with_capacity(mesh.indices().len()),
            quadrics: vec![[0.; 10]; mesh.vertices().len()],
            links: vec![vec![]; mesh.vertices().len()],
        };
        for (i, &f) in s.faces.iter().enumerate() {
            let [x, y, z] = normal(f, &s.points);
            s.normals.push([x as f32, y as f32, z as f32]);
            let [a, b, c] = s.points[f[0]].map(f64::from);
            let d = -(x * a + y * b + z * c);
            let q = [x * x, x * y, x * z, x * d, y * y, y * z, y * d, z * z, z * d, d * d];
            for (j, v) in f.into_iter().enumerate() {
                s.quadrics[v] = sum(s.quadrics[v], q);
                s.links[v].push((i, j));
            }
        }
        s
    }
    fn valid(&self, a: usize, b: usize, p: Point) -> bool {
        let remaining = |i: usize| &self.links[i][..self.links[i].len() - 2];
        for (i, j) in [(a, b), (b, a)] {
            for &(t, k) in remaining(i) {
                if self.faces[t].contains(&j) || flipped(p, k, self.faces[t], &self.points, self.normals[t]) {
                    return false;
                }
            }
        }
        for &(t, _) in remaining(a) {
            for &(u, _) in remaining(b) {
                if self.faces[t].iter().all(|&v| v == a || self.faces[u].contains(&v)) {
                    return false;
                }
            }
        }
        true
    }
    fn collapse(&mut self, t: usize, edge: usize) -> Option<(usize, usize)> {
        let f = self.faces[t];
        let mut a = f[edge];
        let mut b = f[(edge + 1) % 3];
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        let (i, j) = if self.links[a].len() < self.links[b].len() { (a, b) } else { (b, a) };
        let u = self.links[i].iter().find(|&&(id, _)| id != t && self.faces[id].contains(&j))?.0;
        reorder(&mut self.links[a], t, u);
        reorder(&mut self.links[b], t, u);
        let q = sum(self.quadrics[a], self.quadrics[b]);
        let p = candidate(q, self.points[a], self.points[b]).1;
        if !self.valid(a, b, p) {
            return None;
        }
        for id in [t, u] {
            let top = self.faces[id].into_iter().find(|&v| v != a && v != b)?;
            let links = &mut self.links[top];
            let k = links.iter().position(|&(x, _)| x == id)?;
            links.swap_remove(k);
            self.faces[id] = [usize::MAX; 3];
        }
        for i in [a, b] {
            let links = &mut self.links[i];
            links.truncate(links.len() - 2);
        }
        let moved = std::mem::take(&mut self.links[b]);
        for &(id, k) in &moved {
            self.faces[id][k] = a;
        }
        self.links[a].extend(moved);
        self.quadrics[a] = q;
        self.points[a] = p;
        Some((u, a))
    }
    fn compact(mut self) -> Result<Mesh, &'static str> {
        let mut points = vec![];
        for (p, links) in self.points.into_iter().zip(self.links) {
            if links.is_empty() {
                continue;
            }
            for (id, k) in links {
                self.faces[id][k] = points.len();
            }
            points.push(p);
        }
        self.faces.retain(|f| f[0] != usize::MAX);
        Mesh::new(points, self.faces).map_err(|_| "invalid simplified mesh")
    }
}

pub fn simplify_mesh(
    mesh: &Mesh,
    target: usize,
    max_error: f32,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<(Mesh, f32), &'static str> {
    let n = mesh.indices().len();
    if target >= n || max_error <= 0. {
        return Ok((mesh.clone(), max_error));
    }
    if max_error.is_nan() || mesh.indices().iter().any(|[a, b, c]| a == b || b == c || c == a) {
        return Err("invalid simplification input");
    }
    if !progress(0, n - target) {
        return Err("simplification cancelled");
    }
    let mut surface = Surface::new(mesh);
    let mut heap = Heap { ids: vec![], positions: vec![0; n], values: vec![0.; n] };
    let mut edges = vec![0; n];
    for (i, &f) in surface.faces.iter().enumerate() {
        let (edge, cost) = rank(f, &surface.points, &surface.quadrics)[0];
        edges[i] = edge;
        heap.push(i, cost as f32);
    }
    let mut remaining = n;
    let mut last = 0.;
    while remaining > target && !heap.ids.is_empty() {
        let t = heap.ids[1];
        let cost = heap.values[t];
        if cost >= max_error {
            break;
        }
        if !progress(n - remaining, n - target) {
            return Err("simplification cancelled");
        }
        heap.remove(t);
        if let Some((u, a)) = surface.collapse(t, edges[t]) {
            last = cost;
            heap.remove(u);
            remaining -= 2;
            for &(id, _) in &surface.links[a] {
                let f = surface.faces[id];
                surface.normals[id] = normal(f, &surface.points).map(|x| x as f32);
                let (edge, error) = rank(f, &surface.points, &surface.quadrics)[0];
                edges[id] = edge;
                heap.remove(id);
                heap.push(id, error as f32);
            }
        } else {
            let order = rank(surface.faces[t], &surface.points, &surface.quadrics);
            let next = order.iter().position(|e| e.0 == edges[t]).unwrap() + 1;
            let (edge, value) = order.get(next).copied().unwrap_or((3, max_error as f64));
            edges[t] = edge;
            heap.push(t, value as f32);
        }
    }
    if !progress(n - target, n - target) {
        return Err("simplification cancelled");
    }
    Ok((surface.compact()?, last))
}

pub fn simplify(
    volume: &mut ModelVolume,
    target: usize,
    max_error: f32,
    keep_paint: bool,
    progress: impl FnMut(usize, usize) -> bool,
) -> Result<f32, &'static str> {
    let (mesh, error) = simplify_mesh(&volume.mesh, target, max_error, progress)?;
    apply_simplified_mesh(volume, mesh.into(), keep_paint);
    Ok(error)
}

/// Installs the mesh shown in the simplify preview and remaps the original painting.
pub fn apply_simplified_mesh(volume: &mut ModelVolume, mesh: std::sync::Arc<Mesh>, keep_paint: bool) {
    for paint in [
        &mut volume.supported_facets,
        &mut volume.seam_facets,
        &mut volume.mmu_segmentation_facets,
        &mut volume.fuzzy_skin_facets,
    ] {
        *paint = if keep_paint && !mesh.indices().is_empty() {
            TriangleSelector::remap_painting(&volume.mesh, paint, &mesh, Default::default(), None)
        } else {
            Default::default()
        };
    }
    volume.texture_displacement_facets = Default::default();
    volume.mesh = mesh;
    volume.loaded_stats = None;
    volume.id = ObjectId::allocate(14);
}
