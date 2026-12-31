//! tests/libslic3r/test_drc.cpp
use draco_core::{DataType, EncoderOptions, GeometryAttributeType, Mesh, MeshEncoder, PointAttribute};
use orca_model::Model;
use orca_project::load_drc;

/// One triangle whose vertices carry a single attribute of the given type, loaded back.
fn load(test: &str, kind: GeometryAttributeType, second_point: u8) -> Option<usize> {
    let mut attribute = PointAttribute::new();
    attribute.init(kind, 3, DataType::Float32, false, 3);
    let points: [f32; 9] = [0., 0., 0., 1., 0., 0., 0., 1., 0.];
    for (i, x) in points.iter().enumerate() {
        attribute.buffer_mut().write(i * 4, &x.to_le_bytes());
    }
    let mut mesh = Mesh::new();
    mesh.add_attribute(attribute);
    mesh.set_num_points(3);
    mesh.set_num_faces(1);
    mesh.set_face_from_indices(0, [0, 1, 2]);
    let mut options = EncoderOptions::new();
    options.set_global_int("encoding_method", 0);
    let mut bytes = MeshEncoder::encode_to_vec(mesh, &options).unwrap();
    // The encoder refuses a bad index, so patch the raw connectivity: one face, three points, indices 0 1 2.
    let face = bytes.windows(6).position(|w| w == [1, 3, 1, 0, 1, 2]).unwrap();
    bytes[face + 4] = second_point;

    let path = std::env::temp_dir().join(format!("orca-drc-{}-{test}.drc", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let mut model = Model::default();
    let loaded = load_drc(&mut model, &path);
    std::fs::remove_file(&path).unwrap();
    loaded.ok().map(|()| model.objects[0].volumes[0].mesh.indices().len())
}

#[test]
fn a_triangle_with_positions_loads() {
    assert_eq!(load("ok", GeometryAttributeType::Position, 1), Some(1));
}

#[test]
fn a_mesh_without_a_position_attribute_fails_to_load() {
    assert_eq!(load("generic", GeometryAttributeType::Generic, 1), None);
}

#[test]
fn a_face_referencing_a_missing_point_fails_to_load() {
    assert_eq!(load("missing", GeometryAttributeType::Position, 200), None);
}
