//! One world plane for picking, selector clipping, shading and cap geometry.
use super::*;
use orca_geometry::{Scale, Transformation};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Section {
    pub normal: Vec3,
    pub distance: f32,
    pub ratio: f32,
}
impl Section {
    pub fn new(o: &orca_model::ModelObject, normal: Vec3, ratio: f32) -> Option<Self> {
        if ratio == 0. {
            return None;
        }
        let inst = o.instances.first()?;
        let radius = o.instance_bounding_box(inst, false).radius();
        let normal = normal.try_normalize()?;
        let dist = normal.as_dvec3().dot(inst.transform.offset().into()) as f32;
        Some(Self { normal, distance: (f64::from(dist) + radius - f64::from(ratio) * 2. * radius) as f32, ratio })
    }
    pub fn local(self, t: Transformation) -> [f32; 4] {
        let n = self.normal.as_dvec3();
        let a = t.linear();
        let mut result = [0.; 4];
        for i in 0..3 {
            result[i] = (n.x * a[0][i] + n.y * a[1][i] + n.z * a[2][i]) as f32;
        }
        result[3] = self.distance - n.dot(t.offset().into()) as f32;
        result
    }
    pub fn caps(self, o: &orca_model::ModelObject, index: usize) -> Vec<Vec3> {
        let n = self.normal.as_dvec3().normalize();
        let x = n.any_orthonormal_vector();
        let y = n.cross(x);
        let mut plane = Transformation::from_linear([[x.x, y.x, n.x], [x.y, y.y, n.y], [x.z, y.z, n.z]]);
        let offset = glam::DVec3::from(o.instances[index].transform.offset());
        let origin = offset + n * (f64::from(self.distance) - n.dot(offset));
        plane.set_offset((origin - offset).to_array());
        let polygons = orca_edit::cut_contours(o, index, plane);
        let mut out = vec![];
        for polygon in polygons {
            let points: Vec<_> = std::iter::once(&polygon.contour)
                .chain(&polygon.holes)
                .flat_map(|ring| &ring.points)
                .map(|p| (origin + x * Scale::Standard.unscaled(p.x) + y * Scale::Standard.unscaled(p.y)).as_vec3())
                .collect();
            for tri in orca_geometry::triangulation::triangulate(&polygon) {
                out.extend(tri.map(|i| points[i]));
            }
        }
        out
    }
}

/// `InstancesHider::render_cut`: a line of 0.4 mm around an object where it goes through the plate.
pub(crate) fn sunk_outline(o: &orca_model::ModelObject, index: usize) -> Vec<Vec3> {
    const BELOW: f64 = -0.001;
    let [x, y, z] = o.instances[index].transform.offset();
    let mut plane = Transformation::default();
    plane.set_offset([0., 0., BELOW - z]);
    let corners = ring(&orca_edit::cut_contours(o, index, plane));
    corners.into_iter().map(|p| Vec3::new(p[0] + x as f32, p[1] + y as f32, BELOW as f32)).collect()
}

/// The triangles of a line of 0.4 mm around some areas: `m_contour_width`
pub(crate) fn ring(inside: &[orca_geometry::ExPolygon]) -> Vec<[f32; 2]> {
    let s = Scale::Standard;
    let around = orca_geometry::offset_ex(inside, s.scale(0.4) as f32, orca_geometry::Join::MITER);
    orca_geometry::triangulate_expolygons_2f(&orca_geometry::diff_ex(&around, inside), false, s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oblique_plane_caps_and_local_clip_agree() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let o = &mut e.scene.model.objects[0];
        assert!(Section::new(o, Vec3::Z, 0.).is_none());
        let mut hole = o.volumes[0].clone();
        hole.kind = orca_model::ModelVolumeType::NegativeVolume;
        hole.transform.set_scaling_factor([0.25, 0.25, 1.]);
        o.volumes.push(hole);
        for normal in [Vec3::Z, Vec3::new(0.5, 0., 1.)] {
            let section = Section::new(o, normal, 0.5).unwrap();
            let vertices = section.caps(o, 0);
            let area: f32 = vertices.chunks_exact(3).map(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5).sum();
            assert!((area - 375. * normal.length()).abs() < 0.01, "{area}");
            let pose = o.instances[0].transform.compose(o.volumes[1].transform);
            let [a, b, c, d] = section.local(pose);
            for point in vertices {
                assert!((point.dot(section.normal) - section.distance).abs() < 0.001);
                let q = Vec3::from(pose.inverse().transform_point_f32(point.into()));
                assert!((q.dot(Vec3::new(a, b, c)) - d).abs() < 0.001);
            }
        }
        Ok(())
    }
}
