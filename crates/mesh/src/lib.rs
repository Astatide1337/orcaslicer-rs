//! TriangleMesh.cpp, TriangleMesh.hpp and deps_src/admesh/stl.h.
mod queries;
pub use queries::*;
mod hull;
pub use hull::*;
mod primitives;
pub use primitives::*;
mod mass;
pub use mass::*;
use orca_geometry::{Transformation, Vec3f};
mod topology;
pub type Face = [usize; 3];
pub type Neighbors = [Option<usize>; 3];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FaceType {
    #[default]
    Normal,
    SmallOverhang,
    SmallHole,
    ExteriorAppearance,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceProperty {
    pub kind: FaceType,
    pub area: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshError {
    InvalidIndex { face: usize, vertex: usize },
    NonFiniteVertex(usize),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IndexedTriangleSet {
    vertices: Vec<Vec3f>,
    indices: Vec<Face>,
    properties: Vec<FaceProperty>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RepairedMeshErrors {
    pub edges_fixed: usize,
    pub degenerate_facets: usize,
    pub facets_removed: usize,
    pub facets_reversed: usize,
    pub backwards_edges: usize,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TriangleMeshStats {
    pub number_of_facets: usize,
    pub min: Vec3f,
    pub max: Vec3f,
    pub size: Vec3f,
    pub volume: f32,
    pub number_of_parts: usize,
    pub open_edges: usize,
    pub repaired_errors: RepairedMeshErrors,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TriangleMesh {
    its: IndexedTriangleSet,
    stats: TriangleMeshStats,
}
pub use orca_geometry::Axis;
fn sub(a: Vec3f, b: Vec3f) -> Vec3f {
    std::array::from_fn(|i| a[i] - b[i])
}
fn cross(a: Vec3f, b: Vec3f) -> Vec3f {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}
// Eigen Vec3f uses the scalar recursive reduction (unlike Vec3d).
fn squared_norm(a: Vec3f) -> f32 {
    a[0] * a[0] + (a[1] * a[1] + a[2] * a[2])
}
fn normalized(v: Vec3f) -> Vec3f {
    let n = squared_norm(v);
    if n > 0. {
        let len = n.sqrt();
        v.map(|x| x / len)
    } else {
        v
    }
}
pub fn determinant(t: Transformation) -> f64 {
    let m = t.matrix;
    let term = |i: usize, j: usize, k: usize| m[0][i] * (m[1][j] * m[2][k] - m[1][k] * m[2][j]);
    term(0, 1, 2) - term(1, 0, 2) + term(2, 0, 1)
}
impl IndexedTriangleSet {
    pub fn new(vertices: Vec<Vec3f>, indices: Vec<Face>) -> Result<Self, MeshError> {
        if let Some(i) = vertices.iter().position(|v| v.iter().any(|x| !x.is_finite())) {
            return Err(MeshError::NonFiniteVertex(i));
        }
        for (face, f) in indices.iter().enumerate() {
            for &vertex in f {
                if vertex >= vertices.len() {
                    return Err(MeshError::InvalidIndex { face, vertex });
                }
            }
        }
        Ok(Self { vertices, properties: vec![FaceProperty::default(); indices.len()], indices })
    }
    pub fn vertices(&self) -> &[Vec3f] {
        &self.vertices
    }
    pub fn indices(&self) -> &[Face] {
        &self.indices
    }
    pub fn properties(&self) -> &[FaceProperty] {
        &self.properties
    }
    pub fn properties_mut(&mut self) -> &mut [FaceProperty] {
        &mut self.properties
    }
    pub fn triangle(&self, i: usize) -> [Vec3f; 3] {
        self.indices[i].map(|j| self.vertices[j])
    }
    pub fn face_normal(&self, i: usize) -> Vec3f {
        let [a, b, c] = self.triangle(i);
        normalized(normalized(cross(sub(b, a), sub(c, b))))
    }
    pub fn facet_area(&self, i: usize) -> f32 {
        let [a, b, c] = self.triangle(i);
        let v = cross(sub(a, b), sub(a, c));
        squared_norm(v).sqrt() / 2.
    }
    pub fn volume(&self) -> f32 {
        let Some(&origin) = self.vertices.first() else {
            return 0.;
        };
        let mut sum = 0.;
        for i in 0..self.indices.len() {
            let [a, b, c] = self.triangle(i);
            let v = cross(sub(b, a), sub(c, a));
            let area = 0.5 * squared_norm(v).sqrt();
            // Eigen InnerProduct.h accumulates this dot left to right, unlike squaredNorm.
            let [x, y, z] = normalized(v);
            let [dx, dy, dz] = sub(a, origin);
            let height = x * dx + y * dy + z * dz;
            sum += (area * height) / 3.
        }
        sum
    }
    pub fn average_edge_length(&self) -> f32 {
        if self.indices.is_empty() {
            return 0.;
        }
        let length = |a, b| {
            let [x, y, z] = sub(a, b).map(f64::from);
            (x * x + y * y + z * z).sqrt()
        };
        let mut sum = 0.;
        for i in 0..self.indices.len() {
            let [a, b, c] = self.triangle(i);
            sum += length(b, a) + length(c, a) + length(b, c)
        }
        (sum / (3 * self.indices.len()) as f64) as f32
    }
    pub fn bounds(&self) -> (Vec3f, Vec3f) {
        let mut min = self.vertices.first().copied().unwrap_or_default();
        let mut max = min;
        for v in &self.vertices {
            for i in 0..3 {
                if v[i] <= min[i] {
                    min[i] = v[i]
                }
                if v[i] >= max[i] {
                    max[i] = v[i]
                }
            }
        }
        (min, max)
    }
    pub fn translate(&mut self, delta: Vec3f) {
        for v in &mut self.vertices {
            for i in 0..3 {
                v[i] += delta[i]
            }
        }
    }
    pub fn transform(&mut self, t: Transformation, fix_left_handed: bool) {
        for v in &mut self.vertices {
            *v = t.transform_point(v.map(f64::from)).map(|x| x as f32)
        }
        if fix_left_handed && determinant(t) < 0. {
            self.reverse_all_facets()
        }
    }
    /// its_transform with a Transform3f: the matrix is cut to floats first, and mirrored triangles are turned back.
    pub fn transform_f32(&mut self, t: Transformation) {
        for v in &mut self.vertices {
            *v = t.transform_point_f32(*v)
        }
        if determinant(t) < 0. {
            self.reverse_all_facets()
        }
    }
    /// admesh/util.cpp takes degrees even though TriangleMesh::rotate takes radians.
    pub fn rotate_degrees(&mut self, angle: f32, axis: Axis) {
        let (s, c) = (angle as f64 / 180. * std::f64::consts::PI).sin_cos();
        let (i, j) = match axis {
            Axis::X => (1, 2),
            Axis::Y => (2, 0),
            Axis::Z => (0, 1),
        };
        for v in &mut self.vertices {
            let (x, y) = (v[i] as f64, v[j] as f64);
            v[i] = (c * x - s * y) as f32;
            v[j] = (s * x + c * y) as f32
        }
    }
    pub fn flip_triangles(&mut self) {
        for f in &mut self.indices {
            f.swap(1, 2)
        }
    }
    pub fn reverse_all_facets(&mut self) {
        for f in &mut self.indices {
            f.swap(0, 1)
        }
    }
    pub fn merge(&mut self, other: &Self) {
        let offset = self.vertices.len();
        self.vertices.extend_from_slice(&other.vertices);
        self.indices.extend(other.indices.iter().map(|f| f.map(|i| i + offset)));
        self.properties.extend_from_slice(&other.properties)
    }
}
impl TriangleMesh {
    pub fn new(its: IndexedTriangleSet) -> Self {
        let (min, max) = its.bounds();
        let neighbors = its.face_neighbors();
        let stats = TriangleMeshStats {
            min,
            max,
            size: sub(max, min),
            number_of_facets: its.indices.len(),
            volume: its.volume(),
            number_of_parts: its.patches(&neighbors).len(),
            open_edges: neighbors.iter().flatten().filter(|i| i.is_none()).count(),
            repaired_errors: Default::default(),
        };
        Self { its, stats }
    }
    /// A mesh whose counts and volume are known already. Only its bounds are looked up.
    pub fn with_stats(its: IndexedTriangleSet, stats: TriangleMeshStats) -> Self {
        let mut mesh = Self { its, stats };
        mesh.update_bounds();
        mesh
    }
    /// Appends another mesh. Like the original, this forgets the repairs of the first one.
    pub fn merge(&mut self, other: &Self) {
        self.its.merge(&other.its);
        let (a, b) = (self.stats, other.stats);
        self.stats = if a.number_of_facets == 0 {
            b
        } else if b.number_of_facets == 0 {
            a
        } else {
            let min = std::array::from_fn(|i| a.min[i].min(b.min[i]));
            let max = std::array::from_fn(|i| a.max[i].max(b.max[i]));
            TriangleMeshStats {
                number_of_facets: a.number_of_facets + b.number_of_facets,
                min,
                max,
                size: sub(max, min),
                volume: a.volume + b.volume,
                number_of_parts: a.number_of_parts + b.number_of_parts,
                open_edges: a.open_edges + b.open_edges,
                repaired_errors: b.repaired_errors,
            }
        };
    }
    pub fn stats(&self) -> &TriangleMeshStats {
        &self.stats
    }
    pub fn into_its(self) -> IndexedTriangleSet {
        self.its
    }
    pub fn its(&self) -> &IndexedTriangleSet {
        &self.its
    }
    fn update_bounds(&mut self) {
        (self.stats.min, self.stats.max) = self.its.bounds();
        self.stats.size = sub(self.stats.max, self.stats.min)
    }
    pub fn translate(&mut self, v: Vec3f) {
        if v != [0.; 3] {
            self.its.translate(v);
            for (i, x) in v.into_iter().enumerate() {
                self.stats.min[i] += x;
                self.stats.max[i] += x
            }
        }
    }
    pub fn scale(&mut self, v: Vec3f) {
        for (i, x) in v.into_iter().enumerate() {
            self.stats.min[i] *= x;
            self.stats.max[i] *= x;
            self.stats.size[i] *= x
        }
        if self.stats.volume > 0. {
            self.stats.volume *= v[0] * v[1] * v[2]
        }
        for p in &mut self.its.vertices {
            for i in 0..3 {
                p[i] *= v[i]
            }
        }
    }
    pub fn rotate(&mut self, angle: f32, axis: Axis) {
        if angle != 0. {
            self.its.rotate_degrees(180. * angle / std::f32::consts::PI, axis);
            self.update_bounds()
        }
    }
    pub fn transform(&mut self, t: Transformation, fix_left_handed: bool) {
        self.its.transform(t, false);
        let mut det = determinant(t);
        if fix_left_handed && det < 0. {
            self.its.flip_triangles();
            det = -det
        }
        self.stats.volume = (self.stats.volume as f64 * det) as f32;
        self.update_bounds()
    }
}
mod stl;
pub use stl::StlError;
pub mod obj;
pub mod slicer;

impl TriangleMesh {
    /// Hull of the XY projection of all vertices, including unreferenced ones.
    pub fn convex_hull(&self, scale: orca_geometry::Scale) -> orca_geometry::Polygon {
        orca_geometry::convex_hull(
            self.its
                .vertices
                .iter()
                .map(|p| orca_geometry::Point::new_scale(scale, p[0] as f64, p[1] as f64))
                .collect(),
        )
    }
}
impl IndexedTriangleSet {
    pub fn projection_points_above(
        &self,
        tf: Transformation,
        z: f32,
        scale: orca_geometry::Scale,
    ) -> Vec<orca_geometry::Point> {
        let mut out = Vec::with_capacity(3 * self.indices.len());
        let point = |x, y| orca_geometry::Point::new(scale.scaled_f32(x), scale.scaled_f32(y));
        for f in &self.indices {
            let v = f.map(|i| tf.transform_point_f32(self.vertices[i]));
            for i in 0..3 {
                let (a, b) = (v[(i + 2) % 3], v[i]);
                if (a[2] < z && b[2] > z) || (b[2] < z && a[2] > z) {
                    let t = (z - a[2]) / (b[2] - a[2]);
                    out.push(point(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t))
                }
                if b[2] >= z {
                    out.push(point(b[0], b[1]))
                }
            }
        }
        out
    }
    pub fn convex_hull_2d_above(
        &self,
        tf: Transformation,
        z: f32,
        scale: orca_geometry::Scale,
    ) -> orca_geometry::Polygon {
        orca_geometry::convex_hull(self.projection_points_above(tf, z, scale))
    }
}

impl TriangleMesh {
    pub fn slice(&self, heights: &[f64]) -> Vec<Vec<orca_geometry::ExPolygon>> {
        let zs = heights.iter().map(|&z| z as f32).collect::<Vec<_>>();
        slicer::slice_mesh_ex(
            &self.its,
            &zs,
            slicer::MeshSlicingParamsEx { closing_radius: 0.0004, ..Default::default() },
        )
    }

    pub fn transformed_bounding_box(&self, t: Transformation) -> orca_geometry::BoundingBoxf3 {
        let mut bounds = orca_geometry::BoundingBoxf3::default();
        for p in &self.its.vertices {
            bounds.merge(t.transform_point(p.map(f64::from)));
        }
        bounds
    }

    /// The print-bed overload transforms in float but classifies against a double plane.
    pub fn transformed_bounding_box_above(&self, t: Transformation, z: f64) -> orca_geometry::BoundingBoxf3 {
        let mut bounds = orca_geometry::BoundingBoxf3::default();
        let mut below = false;
        let vertices = self
            .its
            .vertices
            .iter()
            .map(|&v| {
                let p = t.transform_point_f32(v);
                let side = if f64::from(p[2]) < z { -1 } else { i8::from(f64::from(p[2]) > z) };
                if side >= 0 {
                    bounds.merge(p.map(f64::from));
                } else {
                    below = true;
                }
                (p, side)
            })
            .collect::<Vec<_>>();
        if below && bounds.defined {
            for &[a, b, c] in &self.its.indices {
                for (i, j) in [(c, a), (a, b), (b, c)] {
                    let (p, s) = vertices[i];
                    let (q, r) = vertices[j];
                    if s * r == -1 {
                        let fraction = ((z - f64::from(p[2])) / f64::from(q[2] - p[2])) as f32;
                        let coord = |axis: usize| p[axis] + (q[axis] - p[axis]) * fraction;
                        bounds.merge([coord(0), coord(1), z as f32].map(f64::from));
                    }
                }
            }
        }
        bounds
    }
}
