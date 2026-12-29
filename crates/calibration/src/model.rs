//! Fixed resources/calib models. oracle/calibration/unpack.cpp extracts indexed
//! triangles before the model loader centers them. gzip -9n preserves all bits.
use super::{Mode, Result};
use orca_geometry::{Scale, Transformation};
use orca_mesh::{IndexedTriangleSet, slicer::cut_mesh_capped};
use orca_model::{Model, ModelObject, ModelVolumeType};
use std::io::Read;

pub fn load(mode: Mode, test: usize, center: [f64; 3]) -> Result<Model> {
    macro_rules! asset {
        ($name:literal) => {
            (concat!($name, ".drc"), &include_bytes!(concat!("../models/", $name, ".gz"))[..])
        };
    }
    let (name, data) = match mode {
        Mode::PressureLine => asset!("pressure_advance_test"),
        Mode::PressureTower => asset!("tower_with_seam"),
        Mode::Temperature => asset!("temperature_tower"),
        Mode::VolumetricSpeed => asset!("SpeedTestStructure"),
        Mode::Vfa => asset!("vfa"),
        Mode::Retraction => asset!("retraction_tower"),
        Mode::Cornering if test >= 2 => asset!("SCV-V2"),
        _ if test == 0 => asset!("ringing_tower"),
        _ => asset!("fast_tower_test"),
    };
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(data).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    // Only the embedded meshes from this build reach the decoder.
    let mut words = bytes.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let mut word = || words.next().unwrap();
    let vertices = (0..word()).map(|_| std::array::from_fn(|_| f32::from_bits(word()))).collect();
    let faces = (0..word()).map(|_| std::array::from_fn(|_| word() as usize)).collect();
    let mesh = IndexedTriangleSet::new(vertices, faces).map_err(|e| format!("{name}: {e:?}"))?;
    from_mesh(name, mesh, center)
}

pub fn overhang(start: i32, end: i32, center: [f64; 3]) -> Result<Model> {
    macro_rules! asset {
        ($range:literal) => {
            (
                concat!("belt_temp_tower_", $range, ".stl"),
                &include_bytes!(concat!("../models/belt_temp_tower_", $range, ".stl.gz"))[..],
            )
        };
    }
    let (name, data) = match (start, end) {
        (230, 190) => asset!("230_190"),
        (240, 210) => asset!("240_210"),
        (250, 230) => asset!("250_230"),
        (270, 230) => asset!("270_230"),
        (280, 240) => asset!("280_240"),
        (320, 280) => asset!("320_280"),
        _ => {
            return Err(format!(
                "No belt temperature tower is available for the range {start} to {end}℃. Use a range the tower models cover, for example 230 to 190."
            ));
        }
    };
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(data).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let mesh = orca_mesh::TriangleMesh::from_stl_bytes(&bytes, true, 80).map_err(|e| format!("{e:?}"))?;
    from_mesh(name, mesh.its().clone(), center)
}

fn from_mesh(name: &str, mesh: IndexedTriangleSet, center: [f64; 3]) -> Result<Model> {
    let mut m = Model::default();
    let o = m.add_object();
    o.name = name.into();
    o.input_file = name.into();
    o.config.insert("extruder", orca_config::Value::Int(1));
    o.add_volume(mesh, ModelVolumeType::ModelPart).name = name.into();
    o.center_around_origin(false);
    o.add_instance(Transformation::default());
    o.translate_instances(center);
    o.ensure_on_bed(false);
    Ok(m)
}

// CutUtils.cpp: process_volume_cut transforms into the plane's local space,
// then add_cut_volume transforms the result back before centering it.
pub fn cut(o: &mut ModelObject, z: f64, upper: bool) -> Result<()> {
    if z >= o.bounding_box_exact().size()[2] {
        return Ok(());
    }
    let instance = o.instances[0].transform;
    let [x, y, h] = instance.offset();
    let mut inverse = Transformation::default();
    inverse.set_offset([x, y, h - z]);
    let volume = &o.volumes[0];
    let mut mesh = (*volume.mesh).clone();
    mesh.transform(inverse.compose(instance.without_offset()).compose(volume.transform), true);
    let (top, bottom) = cut_mesh_capped(&mesh, 0., Scale::Standard);
    let mut mesh = if upper { top } else { bottom };
    if mesh.indices().is_empty() {
        return Err("Calibration cut left an empty model".into());
    }
    let mut plane = Transformation::default();
    plane.set_offset([-x, -y, z - h]);
    mesh.transform(plane, false);
    o.volumes.clear();
    o.input_file.clear();
    o.add_volume(mesh, ModelVolumeType::ModelPart).name = o.name.clone();
    o.ensure_on_bed(false);
    Ok(())
}
