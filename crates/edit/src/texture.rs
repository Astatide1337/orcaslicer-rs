//! TextureDisplacement.cpp. Topology-preserving bake in the mesh's local frame.
mod palette;
pub use palette::quantizer;
mod adaptive;
mod refined;
pub use adaptive::*;
pub use refined::refined;
mod adjust;
pub use adjust::Adjustments;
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
    ModelUv,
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
    pub adjustments: Adjustments,
    pub color_enabled: bool,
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
    rgb: Vec<u8>,
}
impl Image {
    fn decode(data: &[u8], adjustments: Adjustments) -> Option<Self> {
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
        let mut rgb = vec![];
        match info.color_type {
            png::ColorType::Grayscale => {}
            png::ColorType::Rgb | png::ColorType::Rgba => {
                rgb = pixels.chunks_exact(info.color_type.samples()).flat_map(|c| c[..3].iter().copied()).collect();
                pixels = pixels
                    .chunks_exact(info.color_type.samples())
                    .map(|c| (0.299 * c[0] as f64 + 0.587 * c[1] as f64 + 0.114 * c[2] as f64).round() as u8)
                    .collect()
            }
            _ => return None,
        }
        adjustments.apply(info.width as usize, info.height as usize, &mut pixels, &mut rgb).ok()?;
        Some(Self { w: info.width as usize, h: info.height as usize, pixels, rgb })
    }
    fn sample(&self, [u, v]: [f32; 2], tile: Tile, channel: Option<usize>) -> f32 {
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
        let at = |x: usize, y: usize| {
            let i = y * self.w + x;
            let byte = if let Some(k) = channel { self.rgb[i * 3 + k] } else { self.pixels[i] };
            f32::from(byte) / 255.
        };
        let row = |y| at(x, y) * (1. - tx) + at(x1, y) * tx;
        row(y) * (1. - ty) + row(y1) * ty
    }
    fn taps(&self, l: &Layer<'_>, [x, y, z]: V, n: V, frame: &Frame, uv: Option<[f32; 2]>) -> [([f32; 2], f32); 3] {
        let normalized = matches!(l.projection, Projection::ModelUv) && uv.is_some();
        let scale = if normalized || l.tile_mm <= 1e-6 { 1. } else { 1. / l.tile_mm };
        let aspect = if normalized { 1. } else { self.w as f32 / self.h as f32 };
        let (s, c) = (l.rotation_deg * std::f32::consts::PI / 180.).sin_cos();
        let project = |u: f32, v: f32| {
            let (a, b) = (u * scale, v * scale);
            [a * c - b * s + l.offset[0], (a * s + b * c) * aspect + l.offset[1]]
        };
        let single = |uv| [(uv, 1.), ([0.; 2], 0.), ([0.; 2], 0.)];
        let sample = |u, v| single(project(u, v));
        if let Some([u, v]) = uv {
            return sample(u, v);
        }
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
                return if w > 1e-6 { single([a / w, b / w]) } else { [([0.; 2], 0.); 3] };
            }
            Projection::Triplanar | Projection::ModelUv => {}
        }
        let sign = |v: f32| if v >= 0. { 1. } else { -1. };
        let w = n.map(|v| (v * v) * (v * v));
        let sum = w[0] + w[1] + w[2];
        let xy = project(sign(n[2]) * x, -y);
        if sum < 1e-8 {
            return single(xy);
        }
        let [a, b, c] = w.map(|v| v / sum);
        [(project(sign(n[0]) * y, -z), a), (project(-sign(n[1]) * x, -z), b), (xy, c)]
    }
    fn color(&self, taps: [([f32; 2], f32); 3], tile: Tile) -> Option<V> {
        let mut sum = [0.; 3];
        let mut total = 0.;
        for (uv, w) in taps {
            if w <= 0. || matches!(tile, Tile::Off) && uv.iter().any(|x| !(0.0..1.).contains(x)) {
                continue;
            }
            for (i, value) in sum.iter_mut().enumerate() {
                *value += w * self.sample(uv, tile, Some(i));
            }
            total += w;
        }
        (total > 0.).then(|| sum.map(|x| x / total))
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
    progress: impl FnMut(usize) -> bool,
) -> Result<Mesh, &'static str> {
    bake(volume, layers, opt, None, |_| None, progress).map(|b| b.mesh)
}
pub struct Bake {
    pub mesh: Mesh,
    /// Zero preserves the original material. Positive entries are one-based.
    pub colors: Vec<u8>,
}
/// Classic topology-preserving bake. Model UVs are normalized, one per
/// base triangle corner. A missing channel falls back to triplanar sampling.
pub fn bake(
    volume: &ModelVolume,
    layers: &[Layer<'_>],
    opt: Options,
    model_uv: Option<&[[f32; 2]]>,
    quantize: impl FnMut(V) -> Option<u8>,
    progress: impl FnMut(usize) -> bool,
) -> Result<Bake, &'static str> {
    bake_slots(volume, layers, opt, model_uv, &HashMap::new(), quantize, progress)
}
/// One unwrapped coordinate per compact vertex per edited slot. Hand-edited seam copies take priority.
pub fn bake_slots(
    volume: &ModelVolume,
    layers: &[Layer<'_>],
    opt: Options,
    model_uv: Option<&[[f32; 2]]>,
    layouts: &HashMap<usize, Vec<[f32; 2]>>,
    mut quantize: impl FnMut(V) -> Option<u8>,
    mut progress: impl FnMut(usize) -> bool,
) -> Result<Bake, &'static str> {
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
    let mut colors = vec![0; mesh.indices().len()];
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
        let Some(image) = Image::decode(l.png, l.adjustments) else { continue };
        let selector = TriangleSelector::new(&mesh, &paint[l.slot]);
        let (patch, sources) = selector.get_facets_strict(1);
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
        let corners = model_uv
            .filter(|uv| matches!(l.projection, Projection::ModelUv) && uv.len() == 3 * mesh.indices().len())
            .map(|uv| model_corners(&mesh, uv, &patch, &sources));
        let mut vertex_uv: Vec<Option<[f32; 2]>> =
            layouts.get(&l.slot).map(|uv| uv.iter().copied().map(Some).collect()).unwrap_or_default();
        if let Some(c) = &corners {
            vertex_uv.resize(patch.vertices().len(), None);
            for (&v, &p) in patch.indices().iter().flatten().zip(c) {
                vertex_uv[v].get_or_insert(p);
            }
        }
        if l.color_enabled && !image.rgb.is_empty() {
            let mut sums = vec![([0.; 3], 0.); colors.len()];
            for (j, &source) in sources.iter().enumerate() {
                let [a, b, c] = patch.triangle(j);
                let area = sq(cross(sub(b, a), sub(c, a))).sqrt();
                if area <= 0. {
                    continue;
                }
                let center = add(add(a, b), c).map(|v| v / 3.);
                let normal = patch.indices()[j].iter().filter_map(|&i| ns.get(i)).copied().fold([0.; 3], add);
                let len = sq(normal).sqrt();
                let normal = if len > 1e-8 { normal.map(|v| v / len) } else { frame.average };
                let uv = corners
                    .as_ref()
                    .map(|p| std::array::from_fn(|i| (p[3 * j][i] + p[3 * j + 1][i] + p[3 * j + 2][i]) / 3.));
                if let Some(rgb) = image.color(image.taps(l, center, normal, &frame, uv), l.tile) {
                    let (sum, weight) = &mut sums[source];
                    *sum = add(*sum, mul(rgb, area));
                    *weight += area;
                }
            }
            for (color, (sum, weight)) in colors.iter_mut().zip(sums) {
                if weight > 0.
                    && let Some(index) = quantize(sum.map(|v| v / weight))
                {
                    *color = index.saturating_add(1);
                }
            }
        }
        let weights = edge_weights(&patch, &boundary, l.edge_smoothing);
        for &v in patch.indices().iter().flatten() {
            if v >= n || skip[v] {
                continue;
            }
            skip[v] = true;
            let taps = image.taps(l, mesh.vertices()[v], ns[v], &frame, vertex_uv.get(v).copied().flatten());
            let h = taps
                .into_iter()
                .filter(|(_, w)| *w > 0.)
                .map(|(uv, w)| w * image.sample(uv, l.tile, None))
                .sum::<f32>();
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
    if !moved.contains(&true) {
        return Ok(Bake { mesh, colors: vec![] });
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
    let mesh = Mesh::new(vertices, mesh.indices().to_vec()).map_err(|_| "invalid displaced mesh")?;
    Ok(Bake { mesh, colors })
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
struct Frame {
    average: V,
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
        Self { center, axis, average: if len > 1e-8 { sum.map(|v| v / len) } else { [0., 0., 1.] } }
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

fn model_corners(mesh: &Mesh, uv: &[[f32; 2]], patch: &Mesh, sources: &[usize]) -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(sources.len() * 3);
    for (j, &source) in sources.iter().enumerate() {
        let [a, b, c] = mesh.triangle(source);
        let (u, v) = (sub(b, a), sub(c, a));
        let product = |p: V, q: V| p[0] * q[0] + (p[1] * q[1] + p[2] * q[2]);
        let (xx, xy, yy) = (product(u, u), product(u, v), product(v, v));
        let den = xx * yy - xy * xy;
        for p in patch.triangle(j) {
            let d = sub(p, a);
            let (x, y) = (product(d, u), product(d, v));
            let (s, t) = if den.abs() <= 1e-20 {
                (1. / 3., 1. / 3.)
            } else {
                ((yy * x - xy * y) / den, (xx * y - xy * x) / den)
            };
            out.push(std::array::from_fn(|i| {
                (1. - s - t) * uv[3 * source][i] + s * uv[3 * source + 1][i] + t * uv[3 * source + 2][i]
            }));
        }
    }
    out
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
        assert!(Image::decode(&bytes[..bytes.len() / 2], Adjustments::default()).is_none());
        assert_eq!(Image::decode(&bytes, Adjustments::default()).is_none(), depth == png::BitDepth::Sixteen);
    }
}
