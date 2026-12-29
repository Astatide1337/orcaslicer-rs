//! TextureDisplacement.cpp. Topology-preserving bake in the mesh's local frame.
use orca_mesh::IndexedTriangleSet as Mesh;
use orca_model::{ModelVolume, TriangleSelector};
use std::collections::HashMap;
type V = [f32; 3];
pub(super) fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(super) fn sq([x, y, z]: V) -> f32 {
    x * x + (y * y + z * z)
}
pub(super) fn cross(a: V, b: V) -> V {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}
fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
fn mul(a: V, k: f32) -> V {
    a.map(|x| x * k)
}

pub fn subdivide_uniform(
    mesh: &Mesh,
    max_edge: f32,
    iterations: usize,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Mesh, &'static str> {
    let mut vertices = mesh.vertices().to_vec();
    let mut faces = mesh.indices().to_vec();
    for pass in 0..iterations {
        if !progress(pass, iterations) {
            return Err("subdivision cancelled");
        }
        let mut cache = HashMap::new();
        let mut next = Vec::with_capacity(faces.len());
        for &[a, b, c] in &faces {
            if next.len() > 8_000_000 {
                return Err("subdivision exceeds triangle budget");
            }
            if [(a, b), (b, c), (c, a)].iter().all(|&(i, j)| sq(sub(vertices[i], vertices[j])) <= max_edge * max_edge) {
                next.push([a, b, c]);
                continue;
            }
            let mut midpoint = |i: usize, j: usize| {
                *cache.entry((i.min(j), i.max(j))).or_insert_with(|| {
                    let id = vertices.len();
                    vertices.push(mul(add(vertices[i], vertices[j]), 0.5));
                    id
                })
            };
            let (p, q, r) = (midpoint(a, b), midpoint(b, c), midpoint(c, a));
            next.extend([[a, p, r], [p, b, q], [r, q, c], [p, q, r]]);
        }
        if cache.is_empty() {
            break;
        }
        faces = next;
    }
    Mesh::new(vertices, faces).map_err(|_| "invalid subdivision")
}

#[derive(Clone, Copy, Debug)]
pub enum Blend {
    Add,
    Subtract,
    Multiply,
    Divide,
    Override,
}
impl Blend {
    fn apply(self, a: f32, b: f32) -> f32 {
        match self {
            Self::Add => a + b,
            Self::Subtract => a - b,
            Self::Multiply => a * b,
            Self::Divide => a / if b.abs() < 0.05 { if b < 0. { -0.05 } else { 0.05 } } else { b },
            Self::Override => b,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Tile {
    Off,
    Repeat,
    Mirror,
}
#[derive(Clone, Copy, Debug)]
pub enum Projection {
    Triplanar,
    Cylindrical,
    Spherical,
    View { right: V, up: V },
    Projective([[f32; 4]; 3]),
}
pub struct Layer<'a> {
    pub projection: Projection,
    pub edge_smoothing: f32,
    pub slot: usize,
    pub png: &'a [u8],
    pub depth_mm: f32,
    pub tile_mm: f32,
    pub rotation_deg: f32,
    pub offset: [f32; 2],
    pub invert: bool,
    pub midlevel: f32,
    pub tile: Tile,
    pub blend: Blend,
}
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub displace_border: bool,
    pub smooth_strength: f32,
    pub smooth_iterations: usize,
    pub smooth_skip_border: bool,
    pub resting_drop: f32,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            displace_border: true,
            smooth_strength: 0.3,
            smooth_iterations: 0,
            smooth_skip_border: true,
            resting_drop: 0.,
        }
    }
}
struct Image {
    w: usize,
    h: usize,
    pixels: Vec<u8>,
}
impl Image {
    fn decode(data: &[u8]) -> Option<Self> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(data)).read_info().ok()?;
        let size = reader.output_buffer_size()?;
        if size > 64 << 20 {
            return None;
        }
        let mut pixels = vec![0; size];
        let info = reader.next_frame(&mut pixels).ok()?;
        if info.bit_depth != png::BitDepth::Eight {
            return None;
        }
        match info.color_type {
            png::ColorType::Grayscale => {}
            png::ColorType::Rgb | png::ColorType::Rgba => {
                pixels = pixels
                    .chunks_exact(info.color_type.samples())
                    .map(|c| (0.299 * c[0] as f64 + 0.587 * c[1] as f64 + 0.114 * c[2] as f64).round() as u8)
                    .collect()
            }
            _ => return None,
        }
        Some(Self { w: info.width as usize, h: info.height as usize, pixels })
    }
    fn sample(&self, [u, v]: [f32; 2], tile: Tile) -> f32 {
        let tap = |x: f32, n: usize| {
            let x = match tile {
                Tile::Off => {
                    if (0.0..1.0).contains(&x) {
                        x
                    } else {
                        return None;
                    }
                }
                Tile::Mirror => {
                    let r = x.abs() % 2.;
                    if r > 1. { 2. - r } else { r }
                }
                Tile::Repeat => {
                    let r = x % 1.;
                    if r < 0. { r + 1. } else { r }
                }
            };
            let f = x * n as f32;
            let i = (f.floor() as usize).min(n - 1);
            Some((i, if matches!(tile, Tile::Off) { (i + 1).min(n - 1) } else { (i + 1) % n }, f - f.floor()))
        };
        let (Some((x, x1, tx)), Some((y, y1, ty))) = (tap(u, self.w), tap(v, self.h)) else { return 0. };
        let at = |x: usize, y: usize| self.pixels[y * self.w + x] as f32 / 255.;
        let row = |y| at(x, y) * (1. - tx) + at(x1, y) * tx;
        row(y) * (1. - ty) + row(y1) * ty
    }
    fn height(&self, l: &Layer<'_>, [x, y, z]: V, n: V, frame: &Frame) -> f32 {
        let scale = if l.tile_mm <= 1e-6 { 1. } else { 1. / l.tile_mm };
        let angle = l.rotation_deg * std::f32::consts::PI / 180.;
        let (s, c) = angle.sin_cos();
        let sample = |u: f32, v: f32| {
            let (a, b) = (u * scale, v * scale);
            self.sample(
                [a * c - b * s + l.offset[0], (a * s + b * c) * (self.w as f32 / self.h as f32) + l.offset[1]],
                l.tile,
            )
        };
        let p = [x, y, z];
        let rel = sub(p, frame.center);
        match l.projection {
            Projection::Cylindrical => {
                let u = frame.axis;
                let right = cross(u, if u[2].abs() < 0.9 { [0., 0., 1.] } else { [1., 0., 0.] });
                let x = dot(rel, right);
                let y = dot(rel, cross(u, right));
                return sample(y.atan2(x) * (x * x + y * y).sqrt(), -dot(rel, u));
            }
            Projection::Spherical => {
                let r = sq(rel).sqrt();
                if r < 1e-8 {
                    return sample(0., 0.);
                }
                let [x, y, z] = rel.map(|v| v / r);
                return sample(y.atan2(x) * r, -z.clamp(-1., 1.).asin() * r);
            }
            Projection::View { right, up } => return sample(dot(p, right), -dot(p, up)),
            Projection::Projective(m) => {
                let [a, b, w] = m.map(|[i, j, k, t]| i * x + j * y + k * z + t);
                return if w > 1e-6 { self.sample([a / w, b / w], l.tile) } else { 0. };
            }
            Projection::Triplanar => {}
        }
        let sign = |v: f32| if v >= 0. { 1. } else { -1. };
        let w = n.map(|v| (v * v) * (v * v));
        let sum = w[0] + w[1] + w[2];
        let xy = sample(sign(n[2]) * x, -y);
        if sum < 1e-8 {
            return xy;
        }
        let [a, b, c] = w.map(|v| v / sum);
        a * sample(sign(n[0]) * y, -z) + b * sample(-sign(n[1]) * x, -z) + c * xy
    }
}
fn normals(mesh: &Mesh, painted: &[bool]) -> Vec<V> {
    let mut full = vec![[0.; 3]; mesh.vertices().len()];
    let mut patch = full.clone();
    for (i, f) in mesh.indices().iter().enumerate() {
        let [a, b, c] = mesh.triangle(i);
        let d = cross(sub(b, a), sub(c, a));
        for &v in f {
            full[v] = add(full[v], d);
            if painted[i] {
                patch[v] = add(patch[v], d)
            }
        }
    }
    for (f, p) in full.iter_mut().zip(patch) {
        let v = if sq(p).sqrt() > 1e-8 { p } else { *f };
        let len = sq(v).sqrt();
        *f = if len > 1e-8 { v.map(|k| k / len) } else { [0., 0., 1.] }
    }
    full
}
fn smooth(
    mesh: &Mesh,
    vertices: &mut [V],
    movable: &[bool],
    opt: Options,
    progress: &mut impl FnMut(usize) -> bool,
) -> Result<(), &'static str> {
    let strength = opt.smooth_strength.clamp(0., 1.);
    if opt.smooth_iterations == 0 || strength == 0. {
        return Ok(());
    }
    let mut adjacent = vec![vec![]; vertices.len()];
    for f in mesh.indices() {
        for j in 0..3 {
            let (a, b) = (f[j], f[(j + 1) % 3]);
            adjacent[a].push(b);
            adjacent[b].push(a)
        }
    }
    for pass in 0..opt.smooth_iterations {
        let prev = vertices.to_vec();
        for (i, nb) in adjacent.iter().enumerate() {
            if !movable[i] || nb.is_empty() {
                continue;
            }
            let avg = nb.iter().map(|&j| prev[j]).fold([0.; 3], add).map(|x| x / nb.len() as f32);
            vertices[i] = add(prev[i], mul(sub(avg, prev[i]), strength));
        }
        if !progress(70 + 29 * (pass + 1) / opt.smooth_iterations) {
            return Err("texture cancelled");
        }
    }
    Ok(())
}
/// Bake the classic pipeline. The input and its paint remain untouched on cancellation.
pub fn displace(
    volume: &ModelVolume,
    layers: &[Layer<'_>],
    opt: Options,
    mut progress: impl FnMut(usize) -> bool,
) -> Result<Mesh, &'static str> {
    if !progress(0) {
        return Err("texture cancelled");
    }
    let mut mesh = (*volume.mesh).clone();
    mesh.compactify_vertices();
    let mut layers: Vec<_> = layers.iter().filter(|l| l.slot < 8 && !l.png.is_empty()).collect();
    layers.sort_by_key(|l| l.slot);
    let paint = &volume.texture_displacement_facets;
    let painted: Vec<_> = (0..mesh.indices().len())
        .map(|i| layers.iter().any(|l| !paint[l.slot].get_triangle_as_string(i).is_empty()))
        .collect();
    let ns = normals(&mesh, &painted);
    let n = ns.len();
    let mut delta = vec![0.; n];
    let mut moved = vec![false; n];
    let mut border = vec![false; n];
    for (k, l) in layers.iter().enumerate() {
        if !progress(5 + 60 * k / layers.len()) {
            return Err("texture cancelled");
        }
        if paint[l.slot].is_empty() {
            continue;
        }
        let Some(image) = Image::decode(l.png) else { continue };
        let selector = TriangleSelector::new(&mesh, &paint[l.slot]);
        let (patch, _) = selector.get_facets_strict(1);
        if patch.indices().is_empty() {
            continue;
        }
        let (rest, _) = selector.get_facets_strict(0);
        let mut skip = vec![false; n];
        let mut boundary = vec![false; patch.vertices().len()];
        for &v in rest.indices().iter().flatten() {
            boundary[v] = true;
            if v < n {
                border[v] = true;
                skip[v] = !opt.displace_border
            }
        }
        let frame = Frame::new(&patch, &ns);
        let weights = edge_weights(&patch, &boundary, l.edge_smoothing);
        for &v in patch.indices().iter().flatten() {
            if v >= n || skip[v] {
                continue;
            }
            skip[v] = true;
            let h = image.height(l, mesh.vertices()[v], ns[v], &frame);
            let value = (h - l.midlevel) * l.depth_mm * if l.invert { -1. } else { 1. };
            let a = delta[v];
            let b = if moved[v] { l.blend } else { Blend::Add }.apply(a, value);
            delta[v] = a + (b - a) * weights.as_ref().map_or(1., |w| w[v]);
            moved[v] = true;
        }
    }
    if !progress(65) {
        return Err("texture cancelled");
    }
    let mut vertices = mesh.vertices().to_vec();
    let floor = vertices.iter().map(|v| v[2]).fold(f32::MAX, f32::min) - opt.resting_drop;
    let mut movable = moved.clone();
    for i in 0..n {
        if moved[i] {
            vertices[i] = add(vertices[i], mul(ns[i], delta[i]));
            movable[i] = !(opt.smooth_skip_border && border[i])
        }
    }
    smooth(&mesh, &mut vertices, &movable, opt, &mut progress)?;
    for i in 0..n {
        if moved[i] && vertices[i][2] < floor {
            vertices[i][2] = floor
        }
    }
    if !progress(99) {
        return Err("texture cancelled");
    }
    Mesh::new(vertices, mesh.indices().to_vec()).map_err(|_| "invalid displaced mesh")
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
struct Frame {
    center: V,
    axis: V,
}
impl Frame {
    fn new(patch: &Mesh, ns: &[V]) -> Self {
        let mut center = [0.; 3];
        let mut sum = [0.; 3];
        for &v in patch.indices().iter().flatten() {
            center = add(center, patch.vertices()[v]);
            if let Some(&n) = ns.get(v) {
                sum = add(sum, n)
            }
        }
        let center = center.map(|x| x / (3 * patch.indices().len()) as f32);
        let len = sq(sum).sqrt();
        let [x, y, z] = if len > 1e-8 { sum.map(|x| (x / len).abs()) } else { [0., 0., 1.] };
        let axis = if x <= y && x <= z {
            [1., 0., 0.]
        } else if y <= x && y <= z {
            [0., 1., 0.]
        } else {
            [0., 0., 1.]
        };
        Self { center, axis }
    }
}
// All distances are nonnegative. Their bit patterns have the same order as the floats.
fn edge_weights(patch: &Mesh, boundary: &[bool], amount: f32) -> Option<Vec<f32>> {
    use std::{cmp::Reverse, collections::BinaryHeap};
    if amount <= 0. {
        return None;
    }
    let mut edges = vec![vec![]; boundary.len()];
    for t in patch.indices() {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            let len = sq(sub(patch.vertices()[a], patch.vertices()[b])).sqrt();
            edges[a].push((b, len));
            edges[b].push((a, len));
        }
    }
    let mut queue = BinaryHeap::new();
    let mut d = vec![f32::INFINITY; boundary.len()];
    for (i, &b) in boundary.iter().enumerate() {
        if b {
            d[i] = 0.;
            queue.push(Reverse((0u32, i)))
        }
    }
    while let Some(Reverse((bits, i))) = queue.pop() {
        let value = f32::from_bits(bits);
        if value > d[i] {
            continue;
        }
        for &(j, len) in &edges[i] {
            let nd = value + len;
            if nd < d[j] {
                d[j] = nd;
                queue.push(Reverse((nd.to_bits(), j)))
            }
        }
    }
    let max = d.iter().copied().filter(|x| x.is_finite()).fold(0., f32::max);
    if max <= 1e-6 {
        return None;
    }
    let a = amount.min(1.);
    let k = (1. - a) / a.max(1e-3);
    for v in &mut d {
        *v = ((*v).min(max) / max * k).clamp(0., 1.)
    }
    Some(d)
}

/// Use the refined pipeline for whole painted faces. A split triangle or
/// another annotation needs its original indices until it can be reprojected.
pub fn refined(
    volume: &ModelVolume,
    layer: &Layer<'_>,
    edge: f64,
    mut running: impl FnMut() -> bool,
) -> Result<Option<Mesh>, &'static str> {
    let mesh = &volume.mesh;
    if layer.slot >= 8
        || !volume.mmu_segmentation_facets.is_empty()
        || !volume.supported_facets.is_empty()
        || !volume.seam_facets.is_empty()
        || !volume.fuzzy_skin_facets.is_empty()
        || volume.texture_displacement_facets.iter().enumerate().any(|(i, m)| i != layer.slot && !m.is_empty())
    {
        return Ok(None);
    }
    let mut flags = Vec::with_capacity(mesh.indices().len());
    let paint = &volume.texture_displacement_facets[layer.slot];
    for i in 0..mesh.indices().len() {
        match paint.get_triangle_as_string(i).as_str() {
            "" | "0" => flags.push(true),
            "4" => flags.push(false),
            _ => return Ok(None),
        }
    }
    let img = Image::decode(layer.png).ok_or("Cannot decode texture")?;
    let frame = Frame::new(mesh, &normals(mesh, &flags.iter().map(|v| !*v).collect::<Vec<_>>()));
    let settings = crate::bake::Displace {
        amplitude: 1.,
        bottom_angle: 0.,
        min_z: mesh.vertices().iter().map(|p| p[2]).fold(f32::MAX, f32::min),
        ..Default::default()
    };
    let mut result = crate::bake::pipeline(
        mesh,
        &flags,
        edge,
        1_000_000,
        settings,
        |p, _, blend| {
            (img.height(layer, p, blend, &frame) - layer.midlevel)
                * layer.depth_mm
                * if layer.invert { -1. } else { 1. }
        },
        &mut running,
    )?;
    if !result.moved {
        return Ok(Some((**mesh).clone()));
    }
    let locked: Vec<_> = result.excluded.chunks_exact(3).map(|f| f[0] > 0.99).collect();
    result.decimate(
        250_000 + locked.iter().filter(|&&x| x).count(),
        true,
        (edge / 32.).clamp(0.005, 0.05),
        &locked,
        &[],
        |_| running(),
    )?;
    if !running() {
        return Err("Texture bake cancelled");
    }
    result.welded().map(Some)
}

#[test]
fn reject_truncated_and_high_depth_images() {
    // test_texture_displacement.cpp, damaged and unsupported project images.
    for (color, depth, n) in [
        (png::ColorType::Rgb, png::BitDepth::Eight, 12),
        (png::ColorType::Grayscale, png::BitDepth::Eight, 4),
        (png::ColorType::Rgb, png::BitDepth::Sixteen, 24),
    ] {
        let mut bytes = vec![];
        let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
        encoder.set_color(color);
        encoder.set_depth(depth);
        encoder.write_header().unwrap().write_image_data(&vec![128; n]).unwrap();
        assert!(Image::decode(&bytes[..bytes.len() / 2]).is_none());
        assert_eq!(Image::decode(&bytes).is_none(), depth == png::BitDepth::Sixteen);
    }
}
