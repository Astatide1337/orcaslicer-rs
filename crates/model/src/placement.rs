//! Placement in object, instance and print-bed coordinates.
use crate::{ModelInstance, ModelObject, ModelVolume, ModelVolumeType};
use orca_geometry::{BoundingBoxf3, MultiPoint, Point, Polygon, Scale, Transformation, Vec3d, convex_hull};
use orca_mesh::{Axis, HullMergeRequired, IndexedTriangleSet, its_convex_hull};
use std::sync::Arc;

fn plus(a: Vec3d, b: Vec3d) -> Vec3d {
    std::array::from_fn(|i| a[i] + b[i])
}
impl ModelVolume {
    pub fn translate(&mut self, delta: Vec3d) {
        self.transform.set_offset(plus(self.transform.offset(), delta));
    }
    pub fn scale(&mut self, scale: Vec3d) {
        let old = self.transform.decompose().unwrap().scaling_factor();
        self.transform.set_scaling_factor(std::array::from_fn(|i| old[i] * scale[i]));
    }
    pub fn mirror(&mut self, axis: Axis) {
        let mut signs = self.transform.decompose().unwrap().mirror();
        signs[axis as usize] *= -1.;
        self.transform.set_mirror(signs);
    }
    pub fn rotate(&mut self, angle: f64, axis: Vec3d) {
        let (s, w) = (angle * 0.5).sin_cos();
        let [x, y, z] = axis.map(|v| s * v);
        let (tx, ty, tz) = (2. * x, 2. * y, 2. * z);
        let r = Transformation::from_linear([
            [1. - (ty * y + tz * z), ty * x - tz * w, tz * x + ty * w],
            [ty * x + tz * w, 1. - (tx * x + tz * z), tz * y - tx * w],
            [tz * x - ty * w, tz * y + tx * w, 1. - (tx * x + ty * y)],
        ]);
        self.transform.set_rotation(plus(self.transform.decompose().unwrap().angles(), r.rotation_angles()));
    }
    pub fn convex_hull(&self) -> Result<Arc<IndexedTriangleSet>, HullMergeRequired> {
        if let Some(hull) = self.hull.get(&self.mesh) {
            return Ok(hull);
        }
        let hull = Arc::new(its_convex_hull(self.mesh.vertices())?);
        self.hull.set(&self.mesh, Some(hull.clone()));
        Ok(hull)
    }
    pub fn convex_hull_2d(&self, instance: Transformation, scale: Scale) -> Result<Polygon, HullMergeRequired> {
        let t = instance.compose(self.transform);
        let linear = t.without_offset();
        let hull = self.convex_hull()?;
        let mut result = convex_hull(
            hull.vertices()
                .iter()
                .map(|p| {
                    let [x, y, _] = linear.transform_point(p.map(f64::from));
                    Point::new(scale.scaled(x), scale.scaled(y))
                })
                .collect(),
        );
        let [x, y, _] = t.offset();
        result.translate(Point::new(scale.scaled(x), scale.scaled(y)));
        Ok(result)
    }
}
impl ModelInstance {
    pub fn transform_polygon(&self, polygon: &mut Polygon) {
        let d = self.transform.decompose().unwrap();
        polygon.rotate(d.angles()[2], Point::new(0, 0));
        let [x, y, _] = d.scaling_factor();
        polygon.scale(x, y);
    }
    pub fn translate(&mut self, delta: Vec3d) {
        self.transform.set_offset(plus(self.transform.offset(), delta));
    }
}

impl ModelObject {
    pub fn add_instance_components(
        &mut self,
        offset: Vec3d,
        scale: Vec3d,
        rotation: Vec3d,
        mirror: Vec3d,
    ) -> &mut ModelInstance {
        let mut t = Transformation::default();
        t.set_offset(offset);
        t.set_scaling_factor(scale);
        t.set_rotation(rotation);
        t.set_mirror(mirror);
        self.add_instance(t)
    }
    pub fn parts_count(&self) -> usize {
        self.volumes.iter().filter(|v| v.is_model_part()).count()
    }
    pub fn facets_count(&self) -> usize {
        self.volumes.iter().filter(|v| v.is_model_part()).map(|v| v.mesh.indices().len()).sum()
    }
    pub fn materials_count(&self) -> usize {
        self.volumes.iter().map(|v| &v.material_id).collect::<std::collections::BTreeSet<_>>().len()
    }
    pub fn sort_volumes(&mut self, full: bool) {
        self.volumes.sort_by_key(|v| {
            let k = v.kind;
            if k.is_precise_seam_strong() {
                ModelVolumeType::PreciseSeamCenter as i32
            } else if k.is_precise_seam_weak() {
                ModelVolumeType::PreciseSeamEnforced as i32
            } else if full {
                k as i32
            } else {
                (k as i32).max(ModelVolumeType::ParameterModifier as i32)
            }
        });
    }
    pub fn center_around_origin(&mut self, include_modifiers: bool) {
        let shift = self.bounds(None, include_modifiers).center().map(|v| -v);
        self.translate(shift);
        self.origin_translation = plus(self.origin_translation, shift);
    }
    pub fn translate(&mut self, delta: Vec3d) {
        for v in &mut self.volumes {
            v.translate(delta);
        }
    }
    pub fn translate_instances(&mut self, delta: Vec3d) {
        for inst in &mut self.instances {
            inst.translate(delta);
        }
    }
    pub fn scale(&mut self, scale: Vec3d) {
        for v in &mut self.volumes {
            v.scale(scale);
        }
    }
    pub fn scale_to_fit(&mut self, size: Vec3d) {
        let old = self.bounding_box_exact().size();
        let factor = (0..3).map(|i| size[i] / old[i]).fold(f64::INFINITY, f64::min);
        self.scale([factor; 3]);
    }
    pub fn mirror(&mut self, axis: Axis) {
        for v in &mut self.volumes {
            v.mirror(axis);
        }
    }
    pub fn rotate(&mut self, angle: f64, axis: Axis) {
        let mut unit = [0.; 3];
        unit[axis as usize] = 1.;
        for v in &mut self.volumes {
            v.rotate(angle, unit);
        }
        self.center_around_origin(true);
    }
    /// The uncached ModelObject path uses the first instance only.
    pub fn min_max_z(&self) -> Option<[f64; 2]> {
        let instance = self.instances.first()?.transform;
        let (mut min, mut max) = (f64::MAX, -f64::MAX);
        for v in self.volumes.iter().filter(|v| v.is_model_part()) {
            let [a, b, c, d] = instance.compose(v.transform).matrix[2];
            for p in v.mesh.vertices() {
                let [x, y, z] = p.map(f64::from);
                let h = a * x + b * y + c * z + d;
                min = min.min(h);
                max = max.max(h);
            }
        }
        Some([min, max])
    }
    pub fn instance_z_range(&self, instance: &ModelInstance) -> Result<[f64; 2], HullMergeRequired> {
        let (mut min, mut max) = (f64::MAX, -f64::MAX);
        for v in self.volumes.iter().filter(|v| v.is_model_part()) {
            let t = instance.matrix(true).compose(v.transform);
            let hull = v.convex_hull()?;
            let empty = hull.indices().is_empty();
            let src = if empty { &*v.mesh } else { &hull };
            for &i in src.indices().iter().flatten() {
                let z = t.transform_point(src.vertices()[i].map(f64::from))[2];
                min = min.min(z);
                if !empty {
                    max = max.max(z);
                }
            }
        }
        if min == f64::MAX {
            min = 0.;
        }
        Ok([min, max].map(|z| z + instance.transform.offset()[2]))
    }
    pub fn ensure_on_bed(&mut self, allow_negative_z: bool) {
        if !self.auto_drop {
            return;
        }
        let Some([min, max]) = self.min_max_z() else {
            return;
        };
        let z = if !allow_negative_z {
            -min
        } else if self.parts_count() == 1 {
            if min >= f64::from(-0.001f32) || max < 0. { -min } else { 0. }
        } else {
            (0.05 - max).max(0.)
        };
        if z != 0. {
            self.translate_instances([z * 0., z * 0., z]);
        }
    }
    pub fn instance_convex_hull_bounding_box(
        &self,
        instance: &ModelInstance,
        dont_translate: bool,
    ) -> Result<BoundingBoxf3, HullMergeRequired> {
        let mut b = BoundingBoxf3::default();
        for v in self.volumes.iter().filter(|v| v.is_model_part()) {
            let t = instance.matrix(dont_translate).compose(v.transform);
            for p in v.convex_hull()?.vertices() {
                b.merge(t.transform_point(p.map(f64::from)));
            }
        }
        Ok(b)
    }
    pub fn convex_hull_2d(&self, t: Transformation, scale: Scale) -> Result<Polygon, HullMergeRequired> {
        let mut pts = vec![];
        for v in self.volumes.iter().filter(|v| v.is_model_part()) {
            pts.extend(v.convex_hull_2d(t, scale)?.points);
        }
        Ok(convex_hull(pts))
    }
}

#[cfg(test)]
#[test]
fn copies_share_a_hull_until_the_mesh_changes() {
    let mut o = ModelObject::default();
    let mesh = orca_mesh::its_make_cube(1., 2., 3.);
    let first = o.add_volume(mesh, crate::ModelVolumeType::ModelPart).clone();
    let hull = first.convex_hull().unwrap();
    let mut second = first.clone();
    assert!(Arc::ptr_eq(&hull, &second.convex_hull().unwrap()));
    Arc::make_mut(&mut second.mesh).translate([5., 0., 0.]);
    assert_eq!(second.convex_hull().unwrap().bounds().0[0], hull.bounds().0[0] + 5.);
    assert_eq!(first.convex_hull().unwrap().bounds(), hull.bounds());
}
