//! `Plater::export_stl` for whole objects: one file with everything, or a file for each object.
use super::*;
use orca_mesh::{IndexedTriangleSet, TriangleMesh};
use orca_model::{Model, ModelObject};

const EXTENSIONS: [&str; 21] = [
    ".gcode.3mf",
    ".zip.amf",
    ".stl",
    ".3mf",
    ".obj",
    ".step",
    ".stp",
    ".amf",
    ".xml",
    ".drc",
    ".ply",
    ".svg",
    ".oltp",
    ".gltf",
    ".glb",
    ".fbx",
    ".usd",
    ".usda",
    ".usdc",
    ".usdz",
    ".abc",
];

const BOOLEAN_FAILED: &str =
    "Unable to perform boolean operation on model meshes. Only positive parts will be exported.";

/// All instances with their triangles facing outwards, also when they are mirrored; negative volumes are taken away.
fn object_mesh(o: &ModelObject, failed: &mut bool) -> IndexedTriangleSet {
    let (parts, only_positive) = orca_edit::export_mesh(o);
    *failed |= only_positive;
    let mut result = IndexedTriangleSet::default();
    for instance in &o.instances {
        let mut mesh = parts.clone();
        mesh.transform(instance.matrix(false), true);
        result.merge(&mesh);
    }
    result
}
/// The whole model as one mesh, and whether an object could be exported with its positive parts only.
pub fn model_mesh(model: &Model) -> (IndexedTriangleSet, bool) {
    let mut result = IndexedTriangleSet::default();
    let mut failed = false;
    for o in &model.objects {
        result.merge(&object_mesh(o, &mut failed));
    }
    (result, failed)
}
/// The object's name without model extensions and leading dots.
fn stem(name: &str) -> &str {
    let trim = |s| str::trim_matches(s, ['.', ' ']);
    let mut name = trim(name);
    while let Some(at) = EXTENSIONS.iter().find_map(|e| {
        let at = name.len().checked_sub(e.len())?;
        name.get(at..)?.eq_ignore_ascii_case(e).then_some(at)
    }) {
        name = trim(&name[..at]);
    }
    if name.is_empty() { "object" } else { name }
}
fn free_path(dir: &Path, name: &str, ext: &str) -> PathBuf {
    // The name comes from a project file: it must not lead out of the chosen folder.
    let stem = stem(name).replace(['/', '\\', '\0'], "_");
    let mut path = dir.join(format!("{stem}.{ext}"));
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{stem}({n}).{ext}"));
        n += 1;
    }
    path
}
fn write(path: &Path, mesh: IndexedTriangleSet, bits: i32) -> Result<(), String> {
    let bytes = if path.extension().is_some_and(|e| e == "drc") {
        orca_project::store_drc(&mesh, bits, 0).map_err(|e| e.to_string())?
    } else {
        let mut bytes = vec![];
        orca_project::store_stl(&TriangleMesh::new(mesh), &mut bytes, true).map_err(|e| e.to_string())?;
        bytes
    };
    files::replace(path, &bytes)
}
/// Writes the file; the returned text is the error to show when negative volumes stayed.
pub(crate) fn write_one(model: &Model, path: &Path, bits: i32) -> Result<Option<&'static str>, String> {
    let (mesh, failed) = model_mesh(model);
    write(path, mesh, bits)?;
    Ok(failed.then_some(BOOLEAN_FAILED))
}
pub fn write_each(model: &Model, dir: &Path, ext: &str, bits: i32) -> Result<Option<&'static str>, String> {
    let mut failed = false;
    for o in &model.objects {
        let mut mesh = object_mesh(o, &mut failed);
        mesh.translate(o.origin_translation.map(|v| -v as f32));
        write(&free_path(dir, &o.name, ext), mesh, bits)?;
    }
    Ok(failed.then_some(BOOLEAN_FAILED))
}
impl App {
    /// Asks for a folder and writes each object into its own file there.
    pub fn export_each(&mut self, ext: &str) {
        let dir = match dialog::Chooser::new(self.tr("Choose a directory")).at([self.desktop.last_folder()]).folder() {
            Ok(Some(dir)) => dir,
            Ok(None) => return,
            Err(e) => return self.message = e,
        };
        match write_each(&self.editor.scene.model, &dir, ext, self.drc_bits()) {
            Ok(failed) => {
                failed.into_iter().for_each(|e| self.notices.error(e.into()));
                self.notices.exported(&dir);
            }
            Err(e) => self.message = e,
        }
    }
    pub fn drc_bits(&self) -> i32 {
        self.desktop.number("drc_bits", 0) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_in_the_folder() {
        for (name, expected) in
            [("x.stl.STL", "x"), ("...", "object"), (".. a.3mf ", "a"), ("ü.drc", "ü"), ("plain", "plain")]
        {
            assert_eq!(stem(name), expected);
        }
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(free_path(dir.path(), "../../evil", "stl").parent(), Some(dir.path()));
        std::fs::write(dir.path().join("a.stl"), "").unwrap();
        assert_eq!(free_path(dir.path(), "a.obj", "stl"), dir.path().join("a(1).stl"));
    }
    #[test]
    fn mirrored_objects_face_outwards() {
        let mut editor = scene::Editor::default();
        editor
            .load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/export/cases/s3913_29/20mm_cube.obj"))
            .unwrap();
        editor.scene.selected = [0].into();
        let volume = |s: &scene::Scene| model_mesh(&s.model).0.volume();
        let before = editor.scene.model.objects[0].bounding_box_exact();
        assert!(volume(&editor.scene) > 7999.);
        editor.edit(|s| s.mirror(0)).unwrap();
        assert!(volume(&editor.scene) > 7999.);
        assert!(editor.scene.model.objects[0].instances[0].transform.matrix[0][0] < 0.);
        assert_eq!(editor.scene.model.objects[0].bounding_box_exact(), before);
        // The copy stands at the same place of the new plate.
        editor.edit(scene::Scene::duplicate_plate).unwrap();
        let s = &editor.scene;
        assert_eq!((s.model.objects.len(), s.current), (2, 0));
        let shift = s.plates.plates[1].origin[0] - s.plates.plates[0].origin[0];
        let copy = s.model.objects[1].bounding_box_exact();
        assert!((copy.min[0] - before.min[0] - shift).abs() < 1e-9);
        assert_eq!(s.plates.plates[1].instances().map(|i| i.0).collect::<Vec<_>>(), [1]);
        let dir = tempfile::tempdir().unwrap();
        write_each(&s.model, dir.path(), "stl", 0).unwrap();
        write_each(&s.model, dir.path(), "drc", 0).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 4);
    }
}
