//! GCodeViewer::load restores model coordinates without changing the raw G-code.
use super::*;
use orca_config::static_config::StaticConfig;
use orca_gcode_viewer::Role::*;

#[derive(Default)]
pub(super) struct Belt {
    alternate: Vec<[f32; 3]>,
    orientation: Mat4,
    designed: bool,
}

impl Belt {
    pub fn new(p: &Preview, scene: &scene::Scene, shells: &[gpu::Shell]) -> Result<Self, String> {
        if p.belt_tilt <= 0. {
            return Ok(Self::default());
        }
        let mut settings = orca_slicer::print::Print::default().settings;
        settings.config.apply(&scene.config).map_err(|e| e.to_string())?;
        let belt = settings.belt();
        if !belt.enabled {
            return Ok(Self::default());
        }
        let inverse = belt.build_gcode_back_transform();
        let mut positions: Vec<_> = p
            .vertices
            .iter()
            .map(|v| {
                let mut point = v.position.map(f64::from);
                point[2] -= f64::from(p.belt_z_origin);
                inverse.transform_point(point)
            })
            .collect();
        let mut min = glam::DVec3::splat(f64::INFINITY);
        let mut high = f64::NEG_INFINITY;
        for a in shells.iter().flat_map(|s| &s[..3]) {
            let point = Vec3::from(*a).as_dvec3();
            min = min.min(point);
            high = high.max(point.y);
        }
        if min.is_finite() {
            for body_only in [true, false] {
                let mut full = glam::DVec3::splat(f64::INFINITY);
                let mut clipped = full;
                let (mut kept, mut count) = (0usize, 0usize);
                for (v, &xyz) in p.vertices.iter().zip(&positions) {
                    if v.kind != Kind::Extrude
                        || v.layer_id == 0
                        || body_only
                            && matches!(
                                v.role,
                                SupportMaterial
                                    | SupportMaterialInterface
                                    | SupportTransition
                                    | Skirt
                                    | Brim
                                    | WipeTower
                            )
                    {
                        continue;
                    }
                    let point = glam::DVec3::from(xyz);
                    count += 1;
                    full = full.min(point);
                    if (min.y - 10.0..=high + 10.0).contains(&point.y) {
                        kept += 1;
                        clipped = clipped.min(point);
                    }
                }
                if count != 0 {
                    let delta = min - if kept * 2 >= count { clipped } else { full };
                    for point in &mut positions {
                        *point = (glam::DVec3::from(*point) + delta).to_array();
                    }
                    break;
                }
            }
        }
        let axis = Vec3::from_array(belt.build_rotation_matrix()[2].map(|n| n as f32));
        let orientation = Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, axis));
        Ok(Self {
            alternate: positions.into_iter().map(|a| a.map(|v| v as f32)).collect(),
            orientation,
            designed: false,
        })
    }
    pub fn select(&mut self, p: &mut Preview, designed: bool) -> bool {
        if self.alternate.is_empty() || self.designed == designed {
            return false;
        }
        for (v, other) in p.vertices.iter_mut().zip(&mut self.alternate) {
            std::mem::swap(&mut v.position, other);
        }
        self.designed = designed;
        true
    }
    pub fn marker_orientation(&self) -> Option<[[f32; 3]; 3]> {
        (self.designed && !self.alternate.is_empty()).then(|| {
            [self.orientation.x_axis, self.orientation.y_axis, self.orientation.z_axis]
                .map(|axis| axis.truncate().to_array())
        })
    }
}

#[test]
fn raw_designed_raw() -> Result<(), String> {
    let text = include_str!("../../../gcode-viewer/tests/offset.gcode")
        .replace("; belt_printer = 0", "; belt_printer = 1")
        .replace("; CONFIG_BLOCK_END", "; CONFIG_BLOCK_END\n; belt_slice_rotation_angle = 45");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("belt.gcode");
    std::fs::write(&path, text).unwrap();
    let raw = Preview::open(&path, 1).unwrap();
    let mut tab = Tab::default();
    tab.open(&path)?;
    assert_eq!(tab.data.belt_tilt, 45.);
    let axis = Vec3::from_array(tab.belt.marker_orientation().unwrap()[2]);
    assert!((axis.z - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    assert!((axis.truncate().length() - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    assert!(tab.data.vertices.iter().zip(&raw.vertices).any(|(a, b)| a.position != b.position));
    tab.belt.select(&mut tab.data, false);
    assert!(tab.belt.marker_orientation().is_none());
    assert!(tab.data.vertices.iter().zip(&raw.vertices).all(|(a, b)| a.position == b.position));
    Ok(())
}
