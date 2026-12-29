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
fn picture(bytes: &[u8]) -> Option<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_data(bytes, &Default::default()).ok()?;
    let mut image = tiny_skia::Pixmap::new(1024, 1024)?;
    let scale = tiny_skia::Transform::from_scale(1024. / tree.size().width(), 1024. / tree.size().height());
    resvg::render(&tree, scale, &mut image.as_mut());
    Some(image)
}
impl Artwork {
    /// The user's own files take the place of those of the printer.
    pub fn with_custom(mut self, model: &str, texture: &str) -> Self {
        if !model.is_empty() {
            let bytes = fs::read(model).ok();
            self.mesh = bytes.and_then(|bytes| TriangleMesh::from_stl_bytes(&bytes, true, 80).ok());
            self.bbl = false;
        }
        if !texture.is_empty() {
            let png = texture.to_ascii_lowercase().ends_with(".png");
            self.texture = fs::read(texture)
                .ok()
                .and_then(|bytes| if png { tiny_skia::Pixmap::decode_png(&bytes).ok() } else { picture(&bytes) });
        }
        self
    }

    pub fn load(root: &Path, model: &PrinterModel, known_shape: bool) -> Self {
        let read = |name: &str| {
            let path = Path::new(name);
            if path.file_name()? != path.as_os_str() {
                return None;
            }
            fs::read(root.join(path)).ok()
        };
        let mesh = read(&model.bed_model)
            .filter(|_| known_shape)
            .and_then(|bytes| TriangleMesh::from_stl_bytes(&bytes, true, 80).ok());
        let texture = read(&model.bed_texture).and_then(|bytes| picture(&bytes));
        Self { mesh, bbl: model.bed_model.contains("bbl-3dp-"), texture }
    }
}
