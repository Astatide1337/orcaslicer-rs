//! 3DBed.cpp, including update_model_offset's BBL exception.
use orca_mesh::TriangleMesh;
use orca_presets::PrinterModel;
use resvg::{tiny_skia, usvg};
use std::{fs, path::Path};

pub struct Artwork {
    pub mesh: Option<TriangleMesh>,
    pub bbl: bool,
    pub texture: Option<tiny_skia::Pixmap>,
    /// Where the picture of the bed type lies from the corner of the plate. It reaches past the bed.
    pub area: Option<[f32; 4]>,
}
fn picture(bytes: &[u8]) -> Option<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_data(bytes, &Default::default()).ok()?;
    let mut image = tiny_skia::Pixmap::new(1024, 1024)?;
    let scale = tiny_skia::Transform::from_scale(1024. / tree.size().width(), 1024. / tree.size().height());
    resvg::render(&tree, scale, &mut image.as_mut());
    Some(image)
}
/// `TexturePart`: a picture with its place on a plate of 256 mm.
type Part = ([f32; 4], String);

/// `PartPlateList::init_bed_type_info`
fn parts(model: &PrinterModel, extruders: usize, kind: &str) -> Option<[Part; 2]> {
    let name = match kind {
        "Cool Plate" => "pc",
        "Engineering Plate" => "ep",
        "High Temp Plate" => "pei",
        "Textured PEI Plate" => "pte",
        "Textured Cool Plate" => "pct",
        "Supertack Plate" => "st",
        _ => return None,
    };
    let rect = |text: &str| {
        let v: Vec<f32> = text.split(',').map(|v| v.trim().parse().unwrap_or(0.)).collect();
        <[f32; 4]>::try_from(v).ok().filter(|v| v[2] > 0.)
    };
    let end = &model.bottom_texture_end_name;
    // The bottom of the textured cool plate is that of the cool plate.
    let base = if name == "pct" { "pc" } else { name };
    let strip = [74., -10., 148., 12.];
    if extruders == 1 && model.use_double_extruder_default_texture != "true" {
        let left = match name {
            "st" => [9., 70., 12.5, 170.],
            "ep" => [7.5, 90., 12.5, 150.],
            "pei" => [7.5, 50., 12.5, 190.],
            "pte" => [10., 80., 10., 160.],
            _ => [10., 130., 10., 110.],
        };
        let vendor = if name == "pct" { "orca" } else { "bbl" };
        let tail = if end.is_empty() { String::new() } else { format!("_{end}") };
        return Some([
            (left, format!("{vendor}_bed_{name}_left.svg")),
            (strip, format!("bbl_bed_{base}_bottom{tail}.svg")),
        ]);
    }
    let left = if name == "pct" {
        ([10., 130., 10., 110.], "orca_bed_pct_left.svg".into())
    } else {
        let place = rect(&model.middle_texture_rect).unwrap_or([57., 300., 236.12, 10.]);
        (place, format!("bbl_bed_{name}_middle.svg"))
    };
    let long = matches!(name, "st" | "ep");
    let mut bottom = ([45., -14.5, if long { 260. } else { 70. }, 8.], format!("bbl_bed_{base}_left_bottom.svg"));
    if let Some(place) = rect(&model.bottom_texture_rect).filter(|_| !end.is_empty()) {
        bottom = (place, format!("bbl_bed_{base}_bottom_{end}.svg"));
    } else if let Some(place) = rect(&model.bottom_texture_rect_longer).filter(|_| long) {
        bottom.0 = place;
    }
    Some([left, bottom])
}
impl Artwork {
    /// The pictures of the bed type in the place of the logo, as printers of Bambu Lab have them.
    pub fn with_type(
        mut self,
        images: &Path,
        model: &PrinterModel,
        extruders: usize,
        kind: &str,
        bed: [f32; 2],
    ) -> Self {
        let Some(parts) = parts(model, extruders, kind) else {
            self.texture = None;
            return self;
        };
        let single = extruders == 1 && model.use_double_extruder_default_texture != "true";
        let rate = if single { bed.map(|v| v.trunc() / 256.) } else { [1., 1.] };
        let place = |[x, y, w, h]: [f32; 4]| [x * rate[0], y * rate[1], (x + w) * rate[0], (y + h) * rate[1]];
        let [a, b] = [place(parts[0].0), place(parts[1].0)];
        let area = [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])];
        let (wide, tall) = (area[2] - area[0], area[3] - area[1]);
        const SIDE: f32 = 2048.;
        let Some(mut image) = tiny_skia::Pixmap::new(SIDE as u32, SIDE as u32) else { return self };
        for ((_, name), [x, _, right, top]) in parts.iter().zip([a, b]) {
            let y = if name == &parts[0].1 { a[1] } else { b[1] };
            let tree =
                fs::read(images.join(name)).ok().and_then(|v| usvg::Tree::from_data(&v, &Default::default()).ok());
            let Some(tree) = tree else { continue };
            let place = tiny_skia::Transform::from_row(
                (right - x) / tree.size().width() * SIDE / wide,
                0.,
                0.,
                (top - y) / tree.size().height() * SIDE / tall,
                (x - area[0]) * SIDE / wide,
                (area[3] - top) * SIDE / tall,
            );
            resvg::render(&tree, place, &mut image.as_mut());
        }
        self.texture = Some(image);
        self.area = Some(area);
        self
    }
    /// The user's own files take the place of those of the printer.
    pub fn with_custom(mut self, model: &str, texture: &str) -> Self {
        if !model.is_empty() {
            let bytes = fs::read(model).ok();
            self.mesh = bytes.and_then(|bytes| TriangleMesh::from_stl_bytes(&bytes, true, 80).ok());
            self.bbl = false;
        }
        if !texture.is_empty() {
            let png = texture.to_ascii_lowercase().ends_with(".png");
            self.area = None;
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
        Self { mesh, bbl: model.bed_model.contains("bbl-3dp-"), texture, area: None }
    }
}
