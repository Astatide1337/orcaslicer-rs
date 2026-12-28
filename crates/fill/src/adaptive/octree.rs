//! FillAdaptive.cpp. Input mesh vertices are in octree coordinates.
use super::*;
use std::{
    array::from_fn,
    f64::consts::{PI, SQRT_2},
};
fn add(a: Vec3d, b: Vec3d) -> Vec3d {
    from_fn(|i| a[i] + b[i])
}
fn sub(a: Vec3d, b: Vec3d) -> Vec3d {
    from_fn(|i| a[i] - b[i])
}
fn dot(a: Vec3d, b: Vec3d) -> f64 {
    (a[0] * b[0] + a[2] * b[2]) + a[1] * b[1]
}
fn cross(a: Vec3d, b: Vec3d) -> Vec3d {
    from_fn(|i| {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        a[j] * b[k] - a[k] * b[j]
    })
}
type Quaternion = [f64; 4];
fn rotation(inverse: bool) -> Quaternion {
    let mul = |[x, y, z, w]: Quaternion, [a, b, c, d]: Quaternion| {
        [
            w * a + x * d + y * c - z * b,
            w * b + y * d + z * a - x * c,
            w * c + z * d + x * b - y * a,
            w * d - x * a - y * b - z * c,
        ]
    };
    let factor = if inverse { -0.5 } else { 0.5 };
    let [(x, a), (y, b), (z, c)] = [5. * PI / 4., PI * 215.264 / 180., PI / 6.].map(|v| (v * factor).sin_cos());
    let (u, v, w) = ([x, 0., 0., a], [0., y, 0., b], [0., 0., z, c]);
    if inverse { mul(mul(u, v), w) } else { mul(mul(w, v), u) }
}
pub fn to_octree(p: Vec3d) -> Vec3d {
    let [x, y, z, w] = rotation(true);
    let v = [x, y, z];
    let uv = cross(v, p).map(|q| 2. * q);
    add(add(p, uv.map(|q| w * q)), cross(v, uv))
}
pub fn to_world(p: Vec3d) -> Vec3d {
    let [x, y, z, w] = rotation(false);
    let rows = [
        [1. - (2. * y * y + 2. * z * z), 2. * x * y - 2. * z * w, 2. * x * z + 2. * y * w],
        [2. * x * y + 2. * z * w, 1. - (2. * x * x + 2. * z * z), 2. * y * z - 2. * x * w],
        [2. * x * z - 2. * y * w, 2. * y * z + 2. * x * w, 1. - (2. * x * x + 2. * y * y)],
    ];
    rows.map(|r| r[0] * p[0] + (r[1] * p[1] + r[2] * p[2]))
}
pub fn triangle_intersects([a, b, c]: [Vec3d; 3], lo: Vec3d, hi: Vec3d) -> bool {
    if (0..3).any(|i| a[i].min(b[i]).min(c[i]) >= hi[i] || a[i].max(b[i]).max(c[i]) <= lo[i]) {
        return false;
    }
    let center = add(lo, hi).map(|q| q * 0.5);
    let h = sub(hi, center);
    let edges = [sub(b, a), sub(c, a), sub(c, b)];
    let ac = sub(a, center);
    let n = cross(edges[0], edges[1]);
    if dot(n, ac).abs() >= dot(h, n.map(f64::abs)).abs() {
        return false;
    }
    for (i, e) in edges.into_iter().enumerate() {
        let u = cross(e, ac);
        let v = cross(e, sub(if i == 0 { c } else { b }, center));
        for k in 0..3 {
            let (s, t) = ((k + 1) % 3, (k + 2) % 3);
            let mid = (u[k] + v[k]) * 0.5;
            let r = h[s] * e[t].abs() + h[t] * e[s].abs();
            if r + (mid - u[k]).abs() < mid.abs() {
                return false;
            }
        }
    }
    true
}
#[derive(Default)]
struct Cube {
    center: Vec3d,
    children: [Option<Box<Cube>>; 8],
}
impl Cube {
    fn insert(&mut self, tri: [Vec3d; 3], lo: Vec3d, hi: Vec3d, edge: f64, depth: usize) {
        for (k, slot) in self.children.iter_mut().enumerate() {
            let pos = |i: usize| k & (1 << i) != 0;
            let min = from_fn(|i| if pos(i) { self.center[i] - EPSILON } else { lo[i] });
            let max = from_fn(|i| if pos(i) { hi[i] } else { self.center[i] + EPSILON });
            if triangle_intersects(tri, min, max) {
                let child = slot.get_or_insert_with(|| {
                    Box::new(Cube {
                        center: from_fn(|i| self.center[i] + if pos(i) { edge * 0.25 } else { -edge * 0.25 }),
                        ..Default::default()
                    })
                });
                if depth > 1 {
                    child.insert(tri, min, max, edge * 0.5, depth - 1)
                }
            }
        }
    }
    fn rotate(&mut self) {
        self.center = to_world(self.center);
        for c in self.children.iter_mut().flatten() {
            c.rotate()
        }
    }
}
pub struct Octree {
    root: Cube,
    levels: usize,
    edge: f64,
}
impl Octree {
    pub fn build(
        vertices: &[[f32; 3]],
        indices: &[[usize; 3]],
        overhangs: &[[Vec3d; 3]],
        spacing: f64,
        support: bool,
    ) -> Self {
        assert!(spacing > 0. && !vertices.is_empty());
        let min: [f32; 3] = from_fn(|i| vertices.iter().map(|p| p[i]).fold(f32::MAX, f32::min));
        let max: [f32; 3] = from_fn(|i| vertices.iter().map(|p| p[i]).fold(f32::MIN, f32::max));
        let center = from_fn(|i| ((min[i] + max[i]) * 0.5) as f64);
        let size = (0..3).map(|i| max[i] - min[i]).fold(0f32, f32::max) as f64 + EPSILON;
        let mut edge = spacing * 4.;
        let mut levels = 2;
        while edge <= size {
            edge *= 2.;
            levels += 1
        }
        let mut root = Cube { center, ..Default::default() };
        let up = to_octree([0., 0., 1.]);
        let triangles = indices.iter().map(|idx| idx.map(|i| vertices[i].map(f64::from))).filter(|&[a, b, c]| {
            let n = cross(sub(b, a), sub(c, b));
            !support || dot(n, up) > 0.707 * dot(n, n).sqrt()
        });
        for tri in triangles.chain(overhangs.iter().copied()) {
            root.insert(tri, center.map(|v| v - edge * 0.5), center.map(|v| v + edge * 0.5), edge, levels - 1)
        }
        root.rotate();
        Self { root, levels, edge }
    }
    pub fn lines(&self, z: f64, s: Scale) -> Vec<Line> {
        let mut result = vec![];
        for (angle, order) in [
            (0., [2, 3, 0, 1, 6, 7, 4, 5]),
            (2. * PI / 3., [4, 0, 6, 2, 5, 1, 7, 3]),
            (-2. * PI / 3., [1, 5, 0, 4, 3, 7, 2, 6]),
        ] {
            let (sin, cos) = angle.sin_cos();
            let mut ctx =
                Sweep { z, sin, cos, order, s, pending: vec![None; (1 << self.levels) - 1], out: &mut result };
            ctx.visit(&self.root, 0, self.edge);
            ctx.out.extend(ctx.pending.into_iter().flatten())
        }
        result
    }
}
struct Sweep<'a> {
    z: f64,
    sin: f64,
    cos: f64,
    order: [usize; 8],
    s: Scale,
    pending: Vec<Option<Line>>,
    out: &'a mut Vec<Line>,
}
impl Sweep<'_> {
    fn visit(&mut self, cube: &Cube, index: usize, edge: f64) {
        let [x, y, z] = cube.center;
        let delta = self.z - z;
        if delta.abs() > edge * 3f64.sqrt() / 2. {
            return;
        }
        let h = edge / 3f64.sqrt();
        if delta.abs() < h {
            let u = 0.5 * (edge * SQRT_2) * (h - delta.abs()) / h;
            let v = edge / 6f64.sqrt() - (h + delta) / SQRT_2;
            let pt = |u| Point::new_scale(self.s, self.cos * u - self.sin * v + x, self.sin * u + self.cos * v + y);
            let mut line = Line::new(pt(u), pt(-u));
            if let Some(last) = self.pending[index] {
                let d = line.a - last.b;
                if d.x.abs().max(d.y.abs()) > 1000 { self.out.push(last) } else { line.a = last.a }
            }
            self.pending[index] = Some(line)
        }
        for (k, i) in self.order.into_iter().enumerate() {
            if let Some(child) = &cube.children[i] {
                self.visit(child, 2 * index + 1 + k / 4, edge * 0.5)
            }
        }
    }
}
