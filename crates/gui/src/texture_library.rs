//! TextureLibrary.cpp. Shipped and user textures occupy separate directories.
use crate::controls::ComboBox;
use eframe::egui::*;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
const FOLDER: &str = "textures/displacement";

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| matches!(e.to_ascii_lowercase().to_str(), Some("jpg" | "jpeg" | "bmp" | "png")))
        })
        .collect();
    files.sort();
    files
}

fn decode(path: &Path) -> Result<Vec<u8>, String> {
    let mut reader =
        image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?.into_rgb8();
    let pixels = if img.pixels().all(|p| p[0] == p[1] && p[0] == p[2]) {
        image::DynamicImage::ImageLuma8(image::GrayImage::from_fn(img.width(), img.height(), |x, y| {
            image::Luma([img.get_pixel(x, y)[0]])
        }))
    } else {
        image::DynamicImage::ImageRgb8(img)
    };
    let mut bytes = io::Cursor::new(Vec::new());
    pixels.write_to(&mut bytes, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(bytes.into_inner())
}

fn save(dir: &Path, path: &Path) -> Result<PathBuf, String> {
    let bytes = decode(path)?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stem = path.file_stem().ok_or("Missing texture name")?.to_string_lossy();
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    tmp.write_all(&bytes).map_err(|e| e.to_string())?;
    for i in 1..=10000 {
        let name = if i == 1 { format!("{stem}.png") } else { format!("{stem} ({i}).png") };
        let dest = dir.join(name);
        match tmp.persist_noclobber(&dest) {
            Ok(_) => return Ok(dest),
            Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => tmp = err.file,
            Err(err) => return Err(err.error.to_string()),
        }
    }
    Err("Too many textures with the same name".into())
}

#[derive(Default)]
pub struct Library {
    selected: Option<PathBuf>,
    files: Option<Vec<PathBuf>>,
}
impl Library {
    pub fn picker(&mut self, ui: &mut Ui, root: &Path, config: Option<&Path>) -> Result<(), String> {
        let user = config.and_then(Path::parent).map(|p| p.join(FOLDER));
        let files = self.files.get_or_insert_with(|| {
            let mut files = entries(&root.join(FOLDER));
            if let Some(dir) = &user {
                files.extend(entries(dir));
            }
            files
        });
        let selected = self.selected.as_deref().and_then(Path::file_stem).unwrap_or_default().to_string_lossy();
        ComboBox::from_id_salt("texture library")
            .selected_text(if selected.is_empty() { "Texture library" } else { &selected })
            .show_ui(ui, |ui| {
                for file in files {
                    crate::controls::row_value(
                        ui,
                        &mut self.selected,
                        Some(file.clone()),
                        file.file_stem().unwrap_or_default().to_string_lossy().as_ref(),
                    );
                }
            });
        if let Some(dir) = user {
            if ui.button("Import texture").clicked()
                && let Some(path) = crate::dialog::Chooser::new("Choose a texture image (height map)")
                    .kind("Images")
                    .pick("*.png *.jpg *.jpeg *.bmp *.PNG *.JPG *.JPEG *.BMP")?
            {
                self.selected = Some(save(&dir, &path)?);
                self.files = None;
            }
            if let Some(file) = &self.selected
                && file.parent() == Some(dir.as_path())
                && ui.button("Remove texture").clicked()
            {
                fs::remove_file(file).map_err(|e| e.to_string())?;
                self.selected = None;
                self.files = None;
            }
        }
        Ok(())
    }
    pub fn load(&self) -> Result<Option<Vec<u8>>, String> {
        if let Some(file) = &self.selected {
            return decode(file).map(Some);
        }
        crate::dialog::Chooser::new("Choose a texture image (height map)")
            .kind("Images")
            .pick("*.png *.jpg *.jpeg *.bmp *.PNG *.JPG *.JPEG *.BMP")?
            .as_deref()
            .map(decode)
            .transpose()
    }
}

#[test]
fn texture_import_keeps_original_and_avoids_collisions() {
    let tmp = tempfile::tempdir().unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../oracle/texture/fixtures/two_color_sphere/textures/two_color.jpg");
    let original = fs::read(&src).unwrap();
    let a = save(tmp.path(), &src).unwrap();
    let b = save(tmp.path(), &src).unwrap();
    assert_eq!(b.file_name().unwrap(), "two_color (2).png");
    assert_eq!(fs::read(&src).unwrap(), original);
    assert_eq!(entries(tmp.path()).len(), 2);
    assert_eq!(image::open(a).unwrap().to_rgb8(), image::open(src).unwrap().to_rgb8());
}
