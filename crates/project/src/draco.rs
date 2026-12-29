//! Format/DRC.cpp. Keep unique positions in attribute order, even at UV seams.
use super::{LIMIT, add_imported_mesh, bad};
use draco_core::{
    DataType, DecodeLimits, EncoderOptions, GeometryAttributeType, Mesh, MeshDecoder, MeshEncoder, PointAttribute,
};
use orca_mesh::{IndexedTriangleSet, TriangleMesh};
use std::{
    io::{Read, Result},
    path::Path,
};

pub fn load_drc(model: &mut orca_model::Model, path: &Path) -> Result<()> {
    let file = std::fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err(bad());
    }
    let mut bytes = vec![];
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(bad());
    }
    let mut limits = DecodeLimits::default();
    limits.max_points = 100_000_000;
    limits.max_faces = 100_000_000;
    limits.max_decoded_bytes = LIMIT;
    let mesh = MeshDecoder::new().decode_bytes(&bytes, limits).map_err(|_| bad())?;
    let pos = mesh.named_attribute(GeometryAttributeType::Position).ok_or_else(bad)?;
    if pos.data_type() != DataType::Float32
        || pos.num_components() != 3
        || pos.byte_stride() != 12
        || pos.byte_offset() != 0
        || pos.size() > 100_000_000
    {
        return Err(bad());
    }
    let data = pos.buffer().data().get(..12 * pos.size()).ok_or_else(bad)?;
    let vertices = data
        .chunks_exact(12)
        .map(|chunk| std::array::from_fn(|i| f32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap())))
        .collect();
    let mut indices = Vec::with_capacity(mesh.num_faces());
    for face in mesh.faces() {
        if face.iter().any(|p| p.0 as usize >= mesh.num_points()) {
            return Err(bad());
        }
        indices.push(face.map(|p| pos.mapped_index(p).0 as usize));
    }
    let mut its = IndexedTriangleSet::new(vertices, indices).map_err(|_| bad())?;
    if its.volume() < 0. {
        its.flip_triangles();
    }
    add_imported_mesh(model, path, None, TriangleMesh::new(its))
}

pub fn store_drc(its: &IndexedTriangleSet, bits: i32, speed: i32) -> Result<Vec<u8>> {
    if !(bits == 0 || (8..=30).contains(&bits))
        || !(0..=10).contains(&speed)
        || its.vertices().len() > 100_000_000
        || its.indices().len() > 100_000_000
        || its.indices().is_empty()
    {
        return Err(bad());
    }
    let mut mesh = Mesh::new();
    let mut pos = PointAttribute::new();
    pos.init(GeometryAttributeType::Position, 3, DataType::Float32, false, its.vertices().len());
    for (i, x) in its.vertices().iter().flatten().enumerate() {
        if !x.is_finite() {
            return Err(bad());
        }
        pos.buffer_mut().write(i * 4, &x.to_le_bytes());
    }
    mesh.add_attribute(pos);
    mesh.set_num_points(its.vertices().len());
    mesh.set_num_faces(its.indices().len());
    for (i, face) in its.indices().iter().enumerate() {
        mesh.set_face_from_indices(i, face.map(|v| v as u32));
    }
    let mut options = EncoderOptions::new();
    options.set_global_int("encoding_speed", speed);
    options.set_global_int("decoding_speed", speed);
    options.set_attribute_quantization(0, bits);
    MeshEncoder::encode_to_vec(mesh, &options).map_err(|_| bad())
}
