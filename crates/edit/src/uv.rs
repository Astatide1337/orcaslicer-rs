//! TextureDisplacement.cpp planar charts and island transforms.
use orca_mesh::IndexedTriangleSet as Mesh;
use std::collections::HashMap;
type V = [f32; 3];
type U = [f32; 2];
type Face = [usize; 3];
fn diff(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn cross(a: V, b: V) -> V {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn length(p: V) -> f32 {
    (p[0] * p[0] + (p[1] * p[1] + p[2] * p[2])).sqrt()
}
fn unit(p: V) -> V {
    let n = length(p);
    if n > 1e-12 { p.map(|x| x / n) } else { [0., 0., 1.] }
}
fn axes(n: V) -> (V, V) {
    let [x, y, z] = n.map(f32::abs);
    let sign = |x: f32| if x >= 0. { 1. } else { -1. };
    let u = if x >= y && x >= z {
        [0., sign(n[0]), 0.]
    } else if y >= x && y >= z {
        [-sign(n[1]), 0., 0.]
    } else {
        [sign(n[2]), 0., 0.]
    };
    let u = unit(diff(u, n.map(|x| x * dot(n, u))));
    (u, unit(cross(u, n)))
}
fn edges([a, b, c]: Face) -> [[usize; 2]; 3] {
    [[a, b], [b, c], [c, a]]
}
fn key([a, b]: [usize; 2]) -> [usize; 2] {
    [a.min(b), a.max(b)]
}
#[derive(Clone, Copy, Debug)]
pub struct Island {
    pub offset: U,
    pub rotation: f32,
    pub scale: f32,
}
impl Default for Island {
    fn default() -> Self {
        Self { offset: [0.; 2], rotation: 0., scale: 1. }
    }
}
impl Island {
    pub fn matrix(&self, [x, y]: U) -> [[f32; 3]; 2] {
        let (s, c) = (self.rotation * std::f32::consts::PI / 180.).sin_cos();
        let (s, c) = (s * self.scale, c * self.scale);
        [[c, -s, x + self.offset[0] - (c * x - s * y)], [s, c, y + self.offset[1] - (s * x + c * y)]]
    }
    pub fn apply(&self, center: U, [x, y]: U) -> U {
        self.matrix(center).map(|[a, b, c]| a * x + b * y + c)
    }
}
#[derive(Default, Clone)]
pub struct Layout {
    pub uvs: Vec<U>,
    pub vertex: Vec<usize>,
    pub chart: Vec<usize>,
    pub centers: Vec<U>,
    pub triangles: Vec<Face>,
    pub faces: Vec<usize>,
    pub boundary: Vec<[usize; 2]>,
}
impl Layout {
    pub fn planar(mesh: &Mesh, angle: f32, padding: f32) -> Result<Self, &'static str> {
        let faces = mesh.indices();
        let points = mesh.vertices();
        if faces.is_empty() || faces.len() > 1_000_000 {
            return Err("Select a smaller, nonempty patch");
        }
        let raw: Vec<_> = faces
            .iter()
            .map(|f| {
                let [a, b, c] = f.map(|i| points[i]);
                cross(diff(b, a), diff(c, a))
            })
            .collect();
        let normals: Vec<_> = raw.iter().copied().map(unit).collect();
        let mut seen = HashMap::new();
        let mut links = vec![Vec::new(); faces.len()];
        let limit = (angle.clamp(0., 180.) * std::f32::consts::PI / 180.).cos();
        for (i, &f) in faces.iter().enumerate() {
            for e in edges(f) {
                let j = *seen.entry(key(e)).or_insert(i);
                if i != j && dot(normals[i], normals[j]) >= limit {
                    links[i].push(j);
                    links[j].push(i)
                }
            }
        }
        let mut visited = vec![false; faces.len()];
        let mut layout = Self::default();
        let mut sizes = vec![];
        let mut total = 0.;
        let mut widest = 0f32;
        for seed in 0..faces.len() {
            if visited[seed] {
                continue;
            }
            let mut stack = vec![seed];
            visited[seed] = true;
            let mut group = vec![];
            while let Some(i) = stack.pop() {
                group.push(i);
                for &j in &links[i] {
                    if !visited[j] {
                        visited[j] = true;
                        stack.push(j)
                    }
                }
            }
            group.sort_unstable();
            let start = layout.uvs.len();
            let id = sizes.len();
            let mut sum = [0.; 3];
            let mut area = 0.;
            for &i in &group {
                sum = std::array::from_fn(|k| sum[k] + raw[i][k]);
                area += 0.5 * length(raw[i]);
            }
            let n = unit(sum);
            if group.iter().any(|&i| dot(normals[i], n) < 0.9998) {
                return Err("Curved UV charts require LSCM. Lower the seam angle.");
            }
            let (u, v) = axes(n);
            let mut ids = HashMap::new();
            let mut uv_area = 0.;
            for i in group {
                let f = faces[i].map(|j| {
                    *ids.entry(j).or_insert_with(|| {
                        layout.vertex.push(j);
                        layout.chart.push(id);
                        layout.uvs.push([dot(points[j], u), dot(points[j], v)]);
                        layout.uvs.len() - 1
                    })
                });
                let [a, b, c] = f.map(|j| layout.uvs[j]);
                uv_area += 0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
                layout.triangles.push(f);
                layout.faces.push(i);
            }
            let scale = if area > 1e-12 && uv_area > 1e-12 { (area / uv_area).sqrt() } else { 1. };
            let mut lo = [f32::MAX; 2];
            let mut hi = [f32::MIN; 2];
            for p in &mut layout.uvs[start..] {
                for j in 0..2 {
                    p[j] *= scale;
                    lo[j] = lo[j].min(p[j]);
                    hi[j] = hi[j].max(p[j]);
                }
            }
            let size = [hi[0] - lo[0], hi[1] - lo[1]];
            widest = widest.max(size[0]);
            total += size[0] * size[1];
            sizes.push((lo, size, start..layout.uvs.len()));
        }
        let width = widest.max(total.sqrt() * 1.4);
        let gap = if padding >= 0. { padding } else { (width * 0.02).max(1e-4) };
        let mut order: Vec<_> = (0..sizes.len()).collect();
        order.sort_by(|&a, &b| sizes[b].1[1].total_cmp(&sizes[a].1[1]));
        let (mut x, mut y, mut row) = (0., 0., 0f32);
        layout.centers.resize(sizes.len(), [0.; 2]);
        for i in order {
            let (lo, [w, h], range) = sizes[i].clone();
            if x > 0. && x + w > width {
                x = 0.;
                y += row + gap;
                row = 0.;
            }
            let mut sum = [0.; 2];
            let len = range.len();
            for p in &mut layout.uvs[range] {
                for j in 0..2 {
                    p[j] += [x, y][j] - lo[j];
                    sum[j] += p[j]
                }
            }
            layout.centers[i] = sum.map(|v| v / len as f32);
            x += w + gap;
            row = row.max(h);
        }
        let mut count = HashMap::new();
        for e in layout.triangles.iter().copied().flat_map(edges) {
            *count.entry(key(e)).or_insert(0) += 1;
        }
        layout.boundary = layout.triangles.iter().copied().flat_map(edges).filter(|&e| count[&key(e)] == 1).collect();
        Ok(layout)
    }
}

#[derive(Clone)]
pub struct Edits {
    pub transforms: Vec<Island>,
    pub overrides: HashMap<usize, U>,
}
impl Edits {
    pub fn new(layout: &Layout) -> Self {
        Self { transforms: vec![Island::default(); layout.centers.len()], overrides: HashMap::new() }
    }
    pub fn uv(&self, l: &Layout, i: usize) -> U {
        let c = l.chart[i];
        self.transforms[c].apply(l.centers[c], *self.overrides.get(&i).unwrap_or(&l.uvs[i]))
    }
    pub fn per_vertex(&self, l: &Layout, count: usize) -> Vec<U> {
        let mut out = vec![[0.; 2]; count];
        let mut assigned = vec![false; count];
        for edited in [true, false] {
            for (i, &v) in l.vertex.iter().enumerate() {
                if v < count && !assigned[v] && self.overrides.contains_key(&i) == edited {
                    out[v] = self.uv(l, i);
                    assigned[v] = true
                }
            }
        }
        out
    }
}
