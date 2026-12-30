//! `--info`, `--export-stl`, `--export-stls` and `--export-obj`.

use crate::report::*;
use orca_mesh::{IndexedTriangleSet, TriangleMesh};
use orca_model::{Model, ModelObject};
use orca_project::{model_mesh, store_obj, store_stl};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

/// `ModelObject::raw_mesh`, with what was found when its parts were read.
fn raw_mesh(object: &ModelObject) -> TriangleMesh {
    let mut all = TriangleMesh::new(IndexedTriangleSet::default());
    for part in object.volumes.iter().filter(|v| v.is_model_part()) {
        let its = (*part.mesh).clone();
        let mut mesh = match part.loaded_stats {
            Some(stats) => TriangleMesh::with_stats(its, stats),
            None => TriangleMesh::new(its),
        };
        mesh.transform(part.transform, false);
        all.merge(&mesh);
    }
    all
}

/// `ModelObject::print_info`
pub fn print_info(object: &ModelObject) {
    let mesh = raw_mesh(object);
    let stats = mesh.stats();
    println!("[{}]", Path::new(&object.input_file).file_name().unwrap_or_default().display());
    let (min, max) = (stats.min.map(f64::from), stats.max.map(f64::from));
    let size = std::array::from_fn(|i| max[i] - min[i]);
    for (what, values) in [("size", size), ("min", min), ("max", max)] {
        for (axis, value) in ["x", "y", "z"].iter().zip(values) {
            println!("{what}_{axis} = {value:.6}");
        }
    }
    println!("number_of_facets = {}", stats.number_of_facets);
    println!("manifold = {}", if stats.open_edges == 0 { "yes" } else { "no" });
    if stats.open_edges != 0 {
        println!("open_edges = {}", stats.open_edges);
    }
    let repairs = stats.repaired_errors;
    for (what, count) in [
        ("degenerate_facets", repairs.degenerate_facets),
        ("edges_fixed", repairs.edges_fixed),
        ("facets_removed", repairs.facets_removed),
        ("facets_reversed", repairs.facets_reversed),
        ("backwards_edges", repairs.backwards_edges),
    ] {
        if count > 0 {
            println!("{what} = {count}");
        }
    }
    println!("number_of_parts =  {}", stats.number_of_parts);
    println!("volume = {:.6}", stats.volume);
}

/// One file for each object, in `to` or else in the folder `stl` of the output directory.
pub fn stl(run: &crate::run::Run, models: &Option<Model>, to: Option<&str>) -> Result<()> {
    let folder = match to.filter(|t| !t.is_empty()) {
        Some(to) => PathBuf::from(to),
        None => Path::new(&run.report.directory).join("stl"),
    };
    for (i, object) in models.iter().flat_map(|m| &m.objects).enumerate() {
        let name = if object.name.is_empty() { &object.input_file } else { &object.name };
        let end = if name.ends_with(".stl") { "" } else { ".stl" };
        if !folder.exists() && std::fs::create_dir_all(&folder).is_err() {
            eprintln!("Could not create output directory for STL export");
            return Err(EXPORT_STL_ERROR.into());
        }
        let path = folder.join(format!("obj_{}_{name}{end}", i + 1));
        // its_write_stl_binary logs fopen failures, but the action continues.
        let Ok(file) = File::create(&path) else {
            run.log_error(&format!("its_write_stl_binary: Couldn't open {} for writing", path.display()));
            continue;
        };
        let mesh = TriangleMesh::new(object.mesh());
        let _ = store_stl(&mesh, BufWriter::new(file), true);
    }
    Ok(())
}

/// `Model::propose_export_file_name_and_path`
fn proposed_path(model: &Model) -> PathBuf {
    let printable = model.objects.iter().filter(|o| o.instances.iter().any(|i| i.is_printable(o)));
    let path = printable.map(|o| {
        let name = Path::new(&o.name);
        if o.name.is_empty() {
            PathBuf::from(&o.input_file)
        } else if name.parent().is_some_and(|p| p.as_os_str().is_empty()) {
            Path::new(&o.input_file).with_file_name(name)
        } else {
            name.into()
        }
    });
    path.into_iter().find(|p| !p.as_os_str().is_empty()).unwrap_or_default()
}

/// One file with everything.
pub fn obj(models: &Option<Model>, output: &str) -> Result<()> {
    if let Some(model) = models {
        let mut path = proposed_path(model).with_extension("obj");
        if Path::new(output).is_dir() {
            path = Path::new(output).join(path.file_name().unwrap_or_default());
        } else if !output.is_empty() {
            path = format!("{output}.obj").into();
        }
        let _ = File::create(path).and_then(|file| store_obj(&model_mesh(model), BufWriter::new(file)));
    }
    Ok(())
}
