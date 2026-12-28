//! AABBMesh.cpp. Tree boxes and normals use the mesh precision, queries use doubles.
use crate::{IndexedTriangleSet, Neighbors, cross, sub};
use orca_geometry::{AabbTreeTriangles, RayHit, Vec3d, libstdcxx_sort};
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshHit {
    pub face: usize,
    pub distance: f64,
    pub source: Vec3d,
    pub direction: Vec3d,
    pub normal: Vec3d,
}
fn dot(x: Vec3d, y: Vec3d) -> f64 {
    x[0] * y[0] + x[1] * y[1] + x[2] * y[2]
}
impl MeshHit {
    pub fn position(self) -> Vec3d {
        std::array::from_fn(|i| self.source[i] + self.direction[i] * self.distance)
    }
    pub fn is_inside(self) -> bool {
        dot(self.normal, self.direction) > 0.
    }
}
#[derive(Debug)]
pub struct AabbMesh<'a> {
    pub mesh: &'a IndexedTriangleSet,
    pub vertex_faces: Vec<Vec<usize>>,
    pub neighbors: Vec<Neighbors>,
    tree: AabbTreeTriangles<'a>,
    epsilon: f64,
}
impl<'a> AabbMesh<'a> {
    pub fn new(mesh: &'a IndexedTriangleSet, calculate_epsilon: bool) -> Self {
        let mut vertex_faces = vec![vec![]; mesh.vertices.len()];
        for (i, face) in mesh.indices.iter().enumerate() {
            for &v in face {
                vertex_faces[v].push(i);
            }
        }
        let tree = AabbTreeTriangles::new_f32(&mesh.vertices, &mesh.indices, 0.).unwrap();
        let l = if calculate_epsilon { f64::from(mesh.average_edge_length()) } else { 0. };
        let epsilon = if l > 0. { 1e-6 * l * l } else { 1e-6 };
        Self { mesh, vertex_faces, neighbors: mesh.face_neighbors(), tree, epsilon }
    }
    pub fn normal_by_face_id(&self, i: usize) -> Vec3d {
        let [a, b, c] = self.mesh.triangle(i);
        let n = cross(sub(b, a), sub(c, a)).map(f64::from);
        let l = dot(n, n).sqrt();
        if l > 0. { n.map(|x| x / l) } else { n }
    }
    fn hit(&self, h: RayHit, source: Vec3d, direction: Vec3d) -> MeshHit {
        MeshHit { face: h.face, distance: h.t.into(), source, direction, normal: self.normal_by_face_id(h.face) }
    }
    pub fn query_ray_hit(&self, p: Vec3d, d: Vec3d) -> Option<MeshHit> {
        self.tree.first_hit(p, d, self.epsilon).filter(|h| h.t.is_finite()).map(|h| self.hit(h, p, d))
    }
    pub fn query_ray_hits(&self, p: Vec3d, d: Vec3d) -> Vec<MeshHit> {
        let mut hits = self.tree.all_hits(p, d, self.epsilon);
        // A second sort can permute equal distances before unique.
        libstdcxx_sort::sort(&mut hits, |h| h.t.to_bits());
        hits.dedup_by(|a, b| a.t == b.t);
        hits.into_iter().map(|h| self.hit(h, p, d)).collect()
    }
    pub fn squared_distance(&self, p: Vec3d) -> Option<(usize, f64, Vec3d)> {
        self.tree.closest(p, f64::INFINITY)
    }
}
