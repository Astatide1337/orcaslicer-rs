//! TriangleMeshSlicer.cpp. Plane intersections, polygon loops and filled layers.
use crate::{Face, IndexedTriangleSet};
use orca_geometry::libstdcxx_sort::sort;
use orca_geometry::{ExPolygon, FillRule, Join, offset_ex, offset2_ex, union_ex_filled};
use orca_geometry::{Point, Polygon, Scale, Transformation, Vec3d, Vec3f};
use rayon::prelude::*;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlicingMode {
    #[default]
    Regular,
    EvenOdd,
    Positive,
    PositiveLargestContour,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct MeshSlicingParams {
    pub mode: SlicingMode,
    pub mode_below: SlicingMode,
    pub slicing_mode_normal_below_layer: usize,
    pub trafo: Transformation,
    pub scale: Scale,
}

impl IndexedTriangleSet {
    pub fn face_edge_ids(&self) -> Vec<Face> {
        let mut edges = Vec::with_capacity(3 * self.indices.len());
        for (i, f) in self.indices.iter().enumerate() {
            for j in 0..3 {
                let (a, b) = (f[j], f[(j + 1) % 3]);
                edges.push(((a.min(b), a.max(b)), a > b, i, j))
            }
        }
        sort(&mut edges, |e| e.0);
        let mut ids = vec![[usize::MAX; 3]; self.indices.len()];
        let mut id = 0;
        for group in edges.chunk_by(|a, b| a.0 == b.0) {
            for (i, &(_, rev, f, j)) in group.iter().enumerate() {
                if ids[f][j] != usize::MAX {
                    continue;
                }
                ids[f][j] = id;
                let mut free = group[i + 1..].iter().filter(|e| ids[e.2][e.3] == usize::MAX);
                if let Some(&(_, _, g, k)) = free.clone().find(|e| e.1 != rev).or_else(|| free.next()) {
                    ids[g][k] = id
                }
                id += 1
            }
        }
        ids
    }
}
fn diff(a: Vec3d, b: Vec3d) -> Vec3d {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Vec3d, b: Vec3d) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn normal([a, b, c]: [Vec3d; 3]) -> Vec3d {
    let [x, y, z] = diff(b, a);
    let [u, v, w] = diff(c, a);
    let n = [y * w - z * v, z * u - x * w, x * v - y * u];
    let len = dot(n, n).sqrt();
    if len > 0. { n.map(|x| x / len) } else { n }
}
fn coplanar(mesh: &IndexedTriangleSet, ids: &[Face], params: MeshSlicingParams) -> Vec<bool> {
    let count = ids.iter().flatten().max().map_or(0, |n| n + 1);
    let mut flat = vec![false; count];
    let mut first: Vec<Option<(usize, usize)>> = vec![None; count];
    let v: Vec<_> = mesh.vertices.iter().map(|p| params.trafo.transform_point(p.map(f64::from))).collect();
    let planes: Vec<_> = mesh.indices.iter().map(|f| normal(f.map(|i| v[i]))).collect();
    for (f, face) in ids.iter().enumerate() {
        for (j, &id) in face.iter().enumerate() {
            if let Some((g, k)) = first[id] {
                let near = |a: usize, b: usize, i: usize| {
                    dot(planes[a], diff(v[mesh.indices[b][(i + 2) % 3]], v[mesh.indices[a][0]])).abs()
                        <= params.scale.factor()
                };
                flat[id] = dot(planes[f], planes[g]) > 0. && near(f, g, k) && near(g, f, j)
            } else {
                first[id] = Some((f, j))
            }
        }
    }
    flat
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hit {
    edge: Option<usize>,
    vertex: Option<usize>,
    p: Point,
}
impl Hit {
    fn vertex(i: usize, p: Vec3f) -> Self {
        Self { edge: None, vertex: Some(i), p: Point::new(p[0] as i64, p[1] as i64) }
    }
    fn id(self) -> (Option<usize>, Option<usize>) {
        (self.edge, self.vertex)
    }
}
type Segment = [Hit; 2];
fn slice_facet(z: f32, v: [Vec3f; 3], ids: Face, edges: Face, low: usize) -> Option<Segment> {
    let mut first = None;
    let mut second = None;
    for j in 0..3 {
        let k = (low + j) % 3;
        let l = (k + 1) % 3;
        let (mut a, mut b) = (v[k], v[l]);
        let hit = if a[2] == z && b[2] == z {
            return (v[(k + 2) % 3][2] < z).then(|| [Hit::vertex(ids[l], b), Hit::vertex(ids[k], a)]);
        } else if a[2] == z {
            Hit::vertex(ids[k], a)
        } else if b[2] == z {
            Hit::vertex(ids[l], b)
        } else if (a[2] < z) != (b[2] < z) {
            let (mut u, mut w) = (ids[k], ids[l]);
            if u > w {
                std::mem::swap(&mut a, &mut b);
                std::mem::swap(&mut u, &mut w)
            }
            let t = (z as f64 - b[2] as f64) / (a[2] as f64 - b[2] as f64);
            let coord = |i: usize| (b[i] as f64 + (a[i] as f64 - b[i] as f64) * t + 0.5).floor() as i64;
            if t <= 0. {
                Hit::vertex(u, a)
            } else if t >= 1. {
                Hit::vertex(w, b)
            } else {
                Hit { edge: Some(edges[k]), vertex: None, p: Point::new(coord(0), coord(1)) }
            }
        } else {
            continue;
        };
        if first.is_none() {
            first = Some(hit);
        } else if hit.vertex.is_none() || Some(hit) != first {
            second = Some(hit);
        }
    }
    Some([second?, first?])
}
mod chain;
mod slabs;
pub use slabs::{Slabs, slice_mesh_slabs};
fn loops(mut lines: Vec<Segment>, flat: &[bool], scale: Scale, mode: SlicingMode) -> Vec<Polygon> {
    // Total ordering makes the parallel reference insertion order irrelevant.
    lines.sort_unstable_by_key(|&[a, b]| (a.edge, b.edge, a.vertex, b.vertex, a.p, b.p));
    let (mut result, mut open) = connect(&lines, flat);
    chain::finish(&mut open, &mut result, scale);
    if mode == SlicingMode::PositiveLargestContour {
        let mut best = None;
        let mut area = 0.;
        for p in result {
            let a = p.area().abs();
            if a > area {
                best = Some(p);
                area = a
            }
        }
        result = best.into_iter().collect()
    }
    if matches!(mode, SlicingMode::Positive | SlicingMode::PositiveLargestContour) {
        for p in &mut result {
            p.set_counter_clockwise(true);
        }
    }
    result
}
/// Heights must be sorted in ascending order. One polygon set per height.
pub fn slice_mesh(mesh: &IndexedTriangleSet, zs: &[f32], params: MeshSlicingParams) -> Vec<Vec<Polygon>> {
    let ids = mesh.face_edge_ids();
    let flat = coplanar(mesh, &ids, params);
    let vertices = transform_vertices(mesh, params, zs.len() <= 1);
    let mut layers = vec![Vec::new(); zs.len()];
    for (&f, edges) in mesh.indices.iter().zip(ids) {
        let v = f.map(|i| vertices[i]);
        let [x, y, z] = v.map(|p| p[2]);
        let min = x.min(y.min(z));
        let max = x.max(y.max(z));
        if min == max {
            continue;
        }
        let low = if y == min {
            1
        } else if z == min {
            2
        } else {
            0
        };
        for i in zs.partition_point(|&h| h < min)..zs.partition_point(|&h| h <= max) {
            if let Some(line) = slice_facet(zs[i], v, f, edges, low) {
                layers[i].push(line)
            }
        }
    }
    layers
        .into_par_iter()
        .enumerate()
        .map(|(i, lines)| {
            loops(
                lines,
                &flat,
                params.scale,
                if i < params.slicing_mode_normal_below_layer { params.mode_below } else { params.mode },
            )
        })
        .collect()
}

/// Pre-union stage of slice_mesh_ex. Largest-contour selection happens only
/// after the fill rule, morphological closing and offset in the full pipeline.
pub fn slice_mesh_ex_raw(mesh: &IndexedTriangleSet, zs: &[f32], mut params: MeshSlicingParams) -> Vec<Vec<Polygon>> {
    for m in [&mut params.mode, &mut params.mode_below] {
        if *m == SlicingMode::PositiveLargestContour {
            *m = SlicingMode::Positive
        }
    }
    slice_mesh(mesh, zs, params)
}

fn connect(lines: &[Segment], flat: &[bool]) -> (Vec<Polygon>, Vec<chain::Chain>) {
    // On regular layers each edge starts at most one segment. Direct lookup
    // avoids two sorts and a binary search per point. Keep the sorted path
    // for vertex hits, ambiguous starts and sparse layers of very large meshes.
    let mut direct = Vec::new();
    if !flat.is_empty() && flat.len() <= 128 * lines.len() {
        direct.resize(flat.len(), usize::MAX);
        for (i, [a, _]) in lines.iter().enumerate() {
            if let Some(e) = a.edge
                && direct[e] == usize::MAX
            {
                direct[e] = i;
            } else {
                direct.clear();
                break;
            }
        }
    }
    let mut starts = Vec::new();
    if direct.is_empty() {
        starts.extend((0..lines.len()).filter(|&i| lines[i][0].edge.is_none()));
        let n = starts.len();
        starts.extend((0..lines.len()).filter(|&i| lines[i][0].edge.is_some()));

        sort(&mut starts[..n], |&i| lines[i][0].vertex);
        sort(&mut starts[n..], |&i| lines[i][0].edge);
    }
    let mut used = vec![false; lines.len()];
    let mut result = Vec::new();
    let mut open = Vec::new();
    for seed in 0..lines.len() {
        if used[seed] {
            continue;
        }
        let mut i = seed;
        let mut points = Vec::new();
        loop {
            used[i] = true;
            let [a, b] = lines[i];
            if a.edge.is_none_or(|e| flat.get(e) != Some(&true)) {
                points.push(a.p)
            }
            let next = if !direct.is_empty() {
                b.edge.map(|e| direct[e]).filter(|&j| j != usize::MAX && !used[j])
            } else {
                let k = starts.partition_point(|&j| lines[j][0].id() < b.id());
                starts[k..].iter().take_while(|&&j| lines[j][0].id() == b.id()).find(|&&j| !used[j]).copied()
            };
            if let Some(j) = next {
                i = j;
                continue;
            }
            if lines[seed][0].id() == b.id() {
                result.push(Polygon { points })
            } else {
                let first = lines[seed][0];
                if first.edge.is_some_and(|e| flat.get(e) == Some(&true)) {
                    points.insert(0, first.p)
                }
                points.push(b.p);
                open.push(chain::Chain::new([first, b], points))
            }
            break;
        }
    }
    (result, open)
}
fn transform_vertices(mesh: &IndexedTriangleSet, params: MeshSlicingParams, single: bool) -> Vec<Vec3f> {
    let mut tf = params.trafo;
    let factor = params.scale.factor();
    for row in &mut tf.matrix[..2] {
        for x in row {
            *x *= 1. / factor
        }
    }
    let vertices: Vec<_> = mesh
        .vertices
        .iter()
        .map(|&p| {
            if params.trafo == Transformation::default() {
                let scale = |x: f32| {
                    if single { x / factor as f32 } else { x * (1. / factor) as f32 }
                };
                [scale(p[0]), scale(p[1]), p[2]]
            } else {
                tf.transform_point_f32(p)
            }
        })
        .collect();
    vertices
}
mod cut;
pub use cut::{cut_mesh, cut_mesh_capped};

#[derive(Clone, Copy, Debug, Default)]
pub struct MeshSlicingParamsEx {
    pub base: MeshSlicingParams,
    pub closing_radius: f32,
    pub extra_offset: f32,
    pub resolution: f64,
}

pub fn slice_mesh_ex(mesh: &IndexedTriangleSet, zs: &[f32], params: MeshSlicingParamsEx) -> Vec<Vec<ExPolygon>> {
    let MeshSlicingParamsEx { base, closing_radius, extra_offset, resolution } = params;
    let scaled = |d: f32| base.scale.scale(d as f64) as f32;
    let resolution = base.scale.scale(resolution) as f32;
    // The reference subtracts in float before scaling in double.
    let (outward, inward) = if closing_radius >= extra_offset {
        (scaled(closing_radius), -scaled(closing_radius - extra_offset))
    } else {
        (scaled(extra_offset), 0.)
    };
    slice_mesh_ex_raw(mesh, zs, base)
        .into_par_iter()
        .enumerate()
        .map(|(i, rings)| {
            let mode = if i < base.slicing_mode_normal_below_layer { base.mode_below } else { base.mode };
            let fill = match mode {
                SlicingMode::EvenOdd => FillRule::EvenOdd,
                SlicingMode::PositiveLargestContour => FillRule::Positive,
                _ => FillRule::NonZero,
            };
            let mut layer = union_ex_filled(&rings, fill);
            layer = match (outward > 0., inward < 0.) {
                (true, true) => offset2_ex(&layer, outward, inward, Join::MITER),
                (true, false) => offset_ex(&layer, outward, Join::MITER),
                (false, true) => offset_ex(&layer, inward, Join::MITER),
                _ => layer,
            };
            if mode == SlicingMode::PositiveLargestContour && layer.len() > 1 {
                // Keep the first contour on ties, regardless of hole areas.
                let mut best = 0;
                let mut area = 0.;
                for (index, ex) in layer.iter().enumerate() {
                    let a = ex.contour.area();
                    if a > area {
                        best = index;
                        area = a;
                    }
                }
                layer.swap(0, best);
                layer.truncate(1);
            }
            if resolution == 0. { layer } else { layer.iter().flat_map(|ex| ex.simplify(resolution as f64)).collect() }
        })
        .collect()
}

/// TriangleMeshSlicer.cpp projects both sides of one slab spanning the mesh.
pub fn project_mesh(mesh: &IndexedTriangleSet, trafo: Transformation, scale: Scale) -> Vec<Polygon> {
    let mut slabs = slice_mesh_slabs(mesh, &[-1e10, 1e10], MeshSlicingParams { trafo, scale, ..Default::default() });
    let mut rings = std::mem::take(&mut slabs.top[0]);
    rings.append(slabs.bottom.last_mut().unwrap());
    orca_geometry::union(&rings)
}

impl crate::TriangleMesh {
    pub fn horizontal_projection(&self, scale: Scale) -> Vec<ExPolygon> {
        orca_geometry::union_ex(&project_mesh(self.its(), Transformation::default(), scale))
    }
}
