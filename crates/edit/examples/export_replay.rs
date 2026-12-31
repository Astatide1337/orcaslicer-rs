//! Writes the STL that export_mesh gives for one object, with the arguments of oracle/export_stl/main.cpp.
use orca_model::{Model, ModelVolumeType};

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("output file");
    let rest: Vec<_> = args.collect();
    let mut model = Model::default();
    let object = model.add_object();
    for part in rest.chunks_exact(11) {
        let mesh = orca_mesh::TriangleMesh::read_stl_file(&part[1], true).expect("readable STL");
        let kind = if part[0] == "negative" { ModelVolumeType::NegativeVolume } else { ModelVolumeType::ModelPart };
        let volume = object.add_volume(mesh.into_its(), kind);
        volume.name = part[1].rsplit('/').next().unwrap_or_default().into();
        let n: [f64; 9] = std::array::from_fn(|k| part[2 + k].parse().expect("number"));
        volume.transform = orca_geometry::assemble_transform(
            [n[0], n[1], n[2]],
            [n[3], n[4], n[5]],
            [n[6], n[7], n[8]].map(f64::abs),
            [n[6], n[7], n[8]].map(f64::signum),
        );
    }
    let mesh = if std::env::var_os("ORCA_JOIN").is_some() {
        let (mesh, failure) = orca_edit::combine_mesh(object);
        println!("{}", failure.map_or("joined".into(), |f| format!("{f:?}").replace(' ', "")));
        mesh
    } else {
        let (mesh, failed) = orca_edit::export_mesh(object);
        println!("{}", if failed { "failed" } else { "ok" });
        mesh
    };
    let mut bytes = vec![];
    orca_project::store_stl(&orca_mesh::TriangleMesh::new(mesh), &mut bytes, true).expect("STL");
    std::fs::write(out, bytes).expect("output");
}
