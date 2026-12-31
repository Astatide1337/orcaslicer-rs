//! Model overloads of Format/OBJ.cpp and Format/STL.cpp and admesh/shared.cpp.
use super::*;
use orca_mesh::{TriangleMesh, obj};
use std::io::Write;

/// The name of an object from its path. The original cuts after the last DIR_SEPARATOR, so on Windows a path with
/// forward slashes stays whole.
pub fn object_name(path: &Path) -> String {
    let path = path.to_string_lossy();
    path.rsplit(std::path::MAIN_SEPARATOR).next().unwrap().to_owned()
}
pub fn add_imported_mesh(model: &mut Model, path: &Path, name: Option<&str>, mesh: TriangleMesh) -> Result<()> {
    if mesh.its().indices().is_empty() {
        return Err(bad());
    }
    let index = model.objects.len();
    let name = name.map(str::to_owned).unwrap_or_else(|| object_name(path));
    let object = model.add_object();
    object.name = name.clone();
    object.input_file = path.to_string_lossy().into_owned();
    object.config.insert("extruder", orca_config::Value::Int(1));
    let v = object.add_volume(mesh.its().clone(), Kind::ModelPart);
    v.name = name;
    v.loaded_stats = Some(*mesh.stats());
    v.source.input_file = path.to_string_lossy().into_owned();
    v.source.object_idx = Some(index);
    v.source.volume_idx = Some(0);
    Ok(())
}
pub fn load_obj(model: &mut Model, path: &Path, name: Option<&str>) -> Result<obj::ObjInfo> {
    let (mesh, info) = obj::load_obj(path).map_err(|e| match e {
        obj::ObjError::Io(e) => e,
        _ => bad(),
    })?;
    add_imported_mesh(model, path, name, mesh)?;
    Ok(info)
}
pub fn load_stl(model: &mut Model, path: &Path, name: Option<&str>, header_length: usize) -> Result<()> {
    add_imported_mesh(model, path, name, read_stl(path, header_length)?)
}
pub fn read_stl(path: &Path, header_length: usize) -> Result<TriangleMesh> {
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > LIMIT {
        return Err(bad());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(bad());
    }
    TriangleMesh::from_stl_bytes(&bytes, true, header_length).map_err(|_| bad())
}
/// Apply every instance of every object, as Model::mesh does.
pub fn model_mesh(model: &Model) -> IndexedTriangleSet {
    let mut mesh = IndexedTriangleSet::default();
    for o in &model.objects {
        mesh.merge(&o.mesh())
    }
    mesh
}
pub fn store_obj(mesh: &IndexedTriangleSet, mut out: impl Write) -> Result<()> {
    for [x, y, z] in mesh.vertices() {
        writeln!(out, "v {x:.6} {y:.6} {z:.6}")?
    }
    for [a, b, c] in mesh.indices() {
        writeln!(out, "f {} {} {}", a + 1, b + 1, c + 1)?
    }
    Ok(())
}
pub fn store_stl(mesh: &TriangleMesh, out: impl Write, binary: bool) -> Result<()> {
    if binary { mesh.write_binary(out) } else { mesh.write_ascii(out) }
}
