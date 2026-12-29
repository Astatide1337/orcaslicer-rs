//! 3DBed.cpp, including update_model_offset's BBL exception.
use orca_mesh::TriangleMesh;
use orca_presets::PrinterModel;
use resvg::{tiny_skia, usvg};
use std::{fs, path::Path};

pub struct Artwork {
    pub mesh: Option<TriangleMesh>,
    pub bbl: bool,
    pub texture: Option<tiny_skia::Pixmap>,
}
impl Artwork {
    pub fn load(root: &Path, model: &PrinterModel) -> Self {
        let read = |name: &str| {
            let path = Path::new(name);
            if path.file_name()? != path.as_os_str() {
                return None;
            }
            fs::read(root.join(path)).ok()
        };
        let mesh = read(&model.bed_model).and_then(|bytes| TriangleMesh::from_stl_bytes(&bytes, true, 80).ok());
        let texture = read(&model.bed_texture).and_then(|bytes| {
            let tree = usvg::Tree::from_data(&bytes, &Default::default()).ok()?;
            let mut image = tiny_skia::Pixmap::new(1024, 1024)?;
            let scale = tiny_skia::Transform::from_scale(1024. / tree.size().width(), 1024. / tree.size().height());
            resvg::render(&tree, scale, &mut image.as_mut());
            Some(image)
        });
        Self { mesh, bbl: model.bed_model.contains("bbl-3dp-"), texture }
    }
}
