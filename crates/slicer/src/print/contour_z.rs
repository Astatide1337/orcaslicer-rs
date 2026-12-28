//! ContourZ.cpp. Heights stored on the path are offsets from print_z.
use super::{Layer, PrintObject, PrintRegion};
use orca_geometry::{AabbTreeTriangles, Coord, EPSILON, Point3, Polyline3, Scale, Vec3d};
use orca_mesh::IndexedTriangleSet;
use orca_toolpath::{ExtrusionEntity, ExtrusionPath, ExtrusionRole};
use rayon::prelude::*;

fn dot(a: Vec3d, b: Vec3d) -> f64 {
    a[0] * b[0] + (a[1] * b[1] + a[2] * b[2])
}
fn sub(a: Vec3d, b: Vec3d) -> Vec3d {
    std::array::from_fn(|i| a[i] - b[i])
}
fn normalize(v: Vec3d) -> Vec3d {
    let n = dot(v, v).sqrt();
    if n == 0. { v } else { v.map(|x| x / n) }
}
fn slope(mesh: &IndexedTriangleSet, face: usize) -> f64 {
    let [a, b, c] = mesh.triangle(face);
    let n = std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        ((b[j] - a[j]) * (c[k] - a[k]) - (b[k] - a[k]) * (c[j] - a[j])) as f64
    });
    // IndexedMesh normalizes the face normal, then ContourZ normalizes it again.
    normalize(normalize(n))[2].abs().acos()
}
fn distance_squared(p: Vec3d, a: Vec3d, b: Vec3d) -> f64 {
    let v = sub(b, a);
    let w = sub(p, a);
    let len = dot(v, v);
    if len == 0. {
        return dot(w, w);
    }
    let t = dot(w, v) / len;
    let d = sub(p, std::array::from_fn(|i| a[i] + t * v[i]));
    dot(d, d)
}
pub struct ContourMesh<'a> {
    mesh: &'a IndexedTriangleSet,
    tree: AabbTreeTriangles<'a>,
    ground: f64,
}
impl<'a> ContourMesh<'a> {
    pub fn new(mesh: &'a IndexedTriangleSet, ground_offset: f64) -> Self {
        let tree = AabbTreeTriangles::new_f32(mesh.vertices(), mesh.indices(), 0.).expect("validated triangle indices");
        Self { mesh, tree, ground: mesh.bounds().0[2] as f64 + ground_offset }
    }
}
struct Contour<'a> {
    surface: &'a ContourMesh<'a>,
    scale: Scale,
    slice: f64,
    above_slice: f64,
    height: f64,
    min_z: f64,
    angle: f64,
}
impl Contour<'_> {
    fn path(&self, path: &mut ExtrusionPath) {
        use ExtrusionRole::*;
        let perimeter = matches!(path.role, Perimeter | ExternalPerimeter);
        if !perimeter && !matches!(path.role, TopSolidInfill | Ironing) {
            return;
        }
        let (lower, upper) = if path.role == Ironing {
            (-(self.height + 0.1), self.height)
        } else {
            (-(self.height - self.min_z), self.min_z)
        };
        let mut points = vec![];
        let mut changed = false;
        for line in path.polyline.lines() {
            let x = self.scale.unscaled(line.a.x);
            let y = self.scale.unscaled(line.a.y);
            let dx = self.scale.unscaled(line.b.x) - x;
            let dy = self.scale.unscaled(line.b.y) - y;
            let count = ((dx * dx + dy * dy).sqrt() / 0.1).ceil() as usize;
            if count == 0 {
                continue;
            }
            for i in 0..=count {
                let x = x + dx * i as f64 / count as f64;
                let y = y + dy * i as f64 / count as f64;
                let hit = self.surface.tree.first_hit([x, y, self.slice], [0., 0., 1.], 1e-6);
                let mut d = hit.map_or(f64::INFINITY, |h| h.t as f64) - self.above_slice;
                if perimeter
                    && d > lower
                    && self.angle > 0.
                    && let Some(hit) = hit
                {
                    let angle = slope(self.surface.mesh, hit.face);
                    if self.angle < angle * 180. / std::f64::consts::PI {
                        d = (d - path.width as f64 / 2. * angle.sin()).max(lower)
                    }
                }
                if d < -self.height || d > upper + 0.03 {
                    d = 0.
                }
                if d < lower {
                    d = lower
                } else if d > upper {
                    d = upper
                }
                if perimeter && d > 0. {
                    d = 0.
                }
                changed |= d.abs() > EPSILON;
                let p = [x, y, d];
                let n = points.len();
                if i > 0 && n >= 2 && distance_squared(p, points[n - 2], points[n - 1]) < EPSILON * EPSILON {
                    points[n - 1] = p
                } else {
                    points.push(p)
                }
            }
        }
        if changed {
            let scaled = |x| self.scale.scale(x).round() as Coord;
            let mut pts: Vec<_> =
                points.into_iter().map(|[x, y, z]| Point3::new(scaled(x), scaled(y), scaled(z))).collect();
            pts.dedup();
            path.polyline = Polyline3::new(pts);
            path.z_contoured = true;
        }
    }
    fn entity(&self, e: &mut ExtrusionEntity) {
        match e {
            ExtrusionEntity::Path(p) => self.path(p),
            ExtrusionEntity::Loop(l) => l.paths.iter_mut().for_each(|p| self.path(p)),
            ExtrusionEntity::MultiPath { paths, .. } => paths.iter_mut().for_each(|p| self.path(p)),
            ExtrusionEntity::Collection(c) => c.entities.iter_mut().for_each(|e| self.entity(e)),
        }
    }
}
impl Layer {
    pub fn make_contour_z(&mut self, surface: &ContourMesh, regions: &[PrintRegion], scale: Scale) {
        use ExtrusionRole::*;
        for (r, region) in self.regions.iter_mut().zip(regions) {
            let config = &region.config;
            if !config.zaa_enabled {
                continue;
            }
            let contour = Contour {
                surface,
                scale,
                slice: self.slice_z + surface.ground,
                above_slice: self.print_z - self.slice_z,
                height: self.height,
                min_z: config.zaa_min_z,
                angle: config.zaa_minimize_perimeter_height,
            };
            for (collection, fill) in [(&mut r.fills, true), (&mut r.perimeters, false)] {
                for e in &mut collection.entities {
                    let role = e.role();
                    if matches!(role, Perimeter | ExternalPerimeter | Mixed)
                        || fill && matches!(role, TopSolidInfill | Ironing)
                    {
                        contour.entity(e)
                    }
                }
            }
        }
    }
}
impl PrintObject {
    pub fn need_z_contouring(&self) -> bool {
        self.regions.all.iter().any(|r| r.config.zaa_enabled)
    }
    pub fn contour_z(&mut self, scale: Scale) {
        if !self.need_z_contouring() || self.layers.len() < 2 {
            return;
        }
        let Some(instance) = self.instances.first() else { return };
        let mut transform = self.model.instances[instance.instance].transform;
        transform.set_offset([-scale.unscaled(self.center_offset.x), -scale.unscaled(self.center_offset.y), 0.]);
        let mut mesh = self.model.raw_mesh();
        mesh.transform(transform, false);
        // ModelObject::min_z always uses the first model instance.
        let first = self.model.instances[0].transform;
        let min_z = self
            .model
            .volumes
            .iter()
            .filter(|v| v.is_model_part())
            .map(|v| {
                let [x, y, z, shift] = first.compose(v.transform).matrix[2];
                v.mesh.vertices().iter().map(|p| dot([x, y, z], p.map(f64::from))).fold(f64::INFINITY, f64::min) + shift
            })
            .fold(f64::INFINITY, f64::min);
        let surface = ContourMesh::new(&mesh, -min_z);
        self.layers[1..].par_iter_mut().for_each(|l| l.make_contour_z(&surface, &self.regions.all, scale))
    }
}
