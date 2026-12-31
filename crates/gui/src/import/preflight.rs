//! Geometry checks before Plater::priv::load_files hands models to the plate.
use super::{Batch, Decoded, Prompt, Source};
use crate::{App, project_load::Notice};
use eframe::egui::*;
use orca_i18n::Language;
use orca_model::{ConversionType, Model};
use std::{collections::VecDeque, io::BufRead, path::Path};

pub(super) struct File {
    pub name: String,
    pub model: Model,
    pub sample: Option<Source>,
}

pub(super) struct Files {
    pub batch: Batch,
    pub files: VecDeque<File>,
}
impl Files {
    #[cfg(test)]
    pub fn combine(mut self) -> Result<Decoded, String> {
        let mut geometry = Geometry::default();
        for file in self.files.drain(..) {
            geometry.append(file);
        }
        geometry.finish(self.batch)
    }
}

#[derive(Default)]
pub(super) struct Geometry {
    model: Model,
    sources: Vec<Source>,
}

impl Geometry {
    fn append(&mut self, mut file: File) {
        if let Some(mut sample) = file.sample.take().filter(|s| s.object < file.model.objects.len()) {
            sample.object += self.model.objects.len();
            self.sources.push(sample);
        }
        self.model.objects.append(&mut file.model.objects);
        for (id, material) in file.model.materials {
            self.model.materials.entry(id).or_insert(material);
        }
    }

    fn finish(self, batch: Batch) -> Result<Decoded, String> {
        if self.model.objects.is_empty() {
            return Err("The file does not contain any geometry data.".into());
        }
        Ok(Decoded { batch, model: self.model, sources: self.sources })
    }
}

pub(super) fn non_utf8(path: &Path) -> Result<bool, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut reader = std::io::BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line).map_err(|e| e.to_string())? == 0 {
            return Ok(false);
        }
        if std::str::from_utf8(&line).is_err() {
            return Ok(true);
        }
    }
}

pub(super) fn encoding_notice(cat: &Language) -> Notice {
    let mut notice = Notice::info(
        &format!("OrcaSlicer - {}", cat.tr("Attention!")),
        format!(
            "{}\n\n{}",
            cat.tr("Component name(s) inside STEP file not in UTF-8 format!"),
            cat.tr("Because of unsupported text encoding, garbage characters may appear!")
        ),
    );
    notice.preference = Some(("step_not_utf8_no_warn", "Remember my choice."));
    notice
}

const NO_GEOMETRY: &str = "The file does not contain any geometry data.";
const SMALL: &str =
    "The object from file %s is too small, and may be in meters or inches.\nDo you want to scale to millimeters?";
const PARTS: &str = "This file contains several objects positioned at multiple heights.\nInstead of considering them as multiple objects, should the file be loaded as a single object with multiple parts?";

#[derive(Clone, Copy)]
enum Check {
    Small(ConversionType),
    Parts,
}

pub struct Pending {
    files: Files,
    geometry: Geometry,
    file: File,
    check: Check,
}

fn remove_zero_volume(file: &mut File) -> bool {
    // The texture workflow can repair open input before it is committed to the plate.
    if file.sample.is_some() {
        return false;
    }
    let old = file.model.objects.len();
    file.model.objects.retain(|object| object.stl_volume() >= 1e-10);
    old != file.model.objects.len()
}

fn looks_multipart(model: &Model) -> bool {
    let mut base: Option<f64> = None;
    for object in &model.objects {
        if object.volumes.len() > 1 || object.config.len() > 1 {
            return false;
        }
        let z = if object.instances.is_empty() {
            object.raw_mesh_bounding_box().min[2]
        } else {
            object.bounding_box_exact().min[2]
        };
        if let Some(first) = base {
            if (z - first).abs() > 1e-4 {
                return true;
            }
        } else {
            base = Some(z);
        }
    }
    false
}

pub(crate) fn combine_parts(model: &mut Model) {
    if model.objects.len() < 2 {
        return;
    }
    let objects = std::mem::take(&mut model.objects);
    let object = model.add_object();
    object.input_file.clone_from(&objects[0].input_file);
    object.name = Path::new(&object.input_file)
        .file_stem()
        .map_or_else(|| objects[0].name.clone(), |name| name.to_string_lossy().into_owned());
    for src in objects {
        for volume in src.volumes {
            let mut volume = volume;
            volume.name.clone_from(&src.name);
            volume
                .transform
                .set_offset(std::array::from_fn(|i| volume.transform.offset()[i] - src.origin_translation[i]));
            if let Some(extruder) = src.config.get("extruder").filter(|_| !volume.config.has("extruder")) {
                volume.config.insert("extruder", extruder.clone());
            }
            if src.instances.is_empty() {
                object.volumes.push(volume);
            } else {
                for instance in &src.instances {
                    let mut part = volume.clone();
                    part.id = orca_model::ObjectId::allocate(1);
                    part.transform = instance.matrix(false).compose(volume.transform);
                    object.volumes.push(part);
                }
            }
        }
    }
}

impl App {
    pub(crate) fn open_archive_geometry(&mut self, path: &Path, model: Model) -> Result<(), String> {
        let batch = Batch::new(vec![path.to_owned()], false, true).map_err(|error| error.to_string())?;
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let file = File { name, model, sample: None };
        self.continue_import(Files { batch, files: [file].into() }, Geometry::default())
    }

    pub(super) fn continue_import(&mut self, mut files: Files, mut geometry: Geometry) -> Result<(), String> {
        while let Some(mut file) = files.files.pop_front() {
            if remove_zero_volume(&mut file) {
                self.files.notices.push_back(Notice::info(
                    &self.tr("The volume of the object is zero"),
                    self.tr("Objects with zero volume removed"),
                ));
            }
            let check = file
                .sample
                .is_none()
                .then(|| file.model.small_unit_conversion())
                .flatten()
                .map(Check::Small)
                .or_else(|| (file.sample.is_none() && looks_multipart(&file.model)).then_some(Check::Parts));
            if let Some(check) = check {
                self.files.import = Some(Prompt::Check(Box::new(Pending { files, geometry, file, check })));
                return Ok(());
            }
            geometry.append(file);
        }
        if geometry.model.objects.is_empty() {
            let mut notice = Notice::info(&self.tr("Warning"), self.tr(NO_GEOMETRY));
            notice.icon = "exclamation";
            self.files.notices.push_back(notice);
            return Ok(());
        }
        let decoded = geometry.finish(files.batch)?;
        if decoded.batch.ask_multiple && decoded.model.objects.len() > 1 {
            self.files.import = Some(Prompt::Multiple(Box::new(decoded)));
            return Ok(());
        }
        self.check_open_meshes(decoded, 0)
    }

    pub(super) fn import_multiple(&mut self, ctx: &Context, mut decoded: Decoded) {
        use crate::release_dialogs::{MESSAGE_TEXT_INSET, dialog_footer, message_dialog, message_text};
        let logo = self.icon("question");
        let width = 580_f32.min(ctx.content_rect().width() - 24.);
        let response = message_dialog(ctx, "multiple parts", width).show(ctx, |ui| {
            ui.set_width(width);
            message_text(
                ui,
                &self.tr("An object with multiple parts was detected"),
                &self.tr("Load these files as a single object with multiple parts?\n"),
                logo,
            );
            dialog_footer(ui, &[(&self.tr("Yes"), true), (&self.tr("No"), true)], 0, |ui| {
                ui.add_space(MESSAGE_TEXT_INSET);
                crate::controls::tick(ui, &mut decoded.batch.auto, self.tr("Auto-Drop"));
            })
        });
        if let Some(answer) = response.inner {
            decoded.batch.multipart = answer == 0;
            if let Err(error) = self.check_open_meshes(decoded, 0) {
                self.message = error;
            }
        } else if !response.should_close() {
            self.files.import = Some(Prompt::Multiple(Box::new(decoded)));
        }
    }

    pub(super) fn import_check(&mut self, ctx: &Context, mut pending: Pending) {
        use crate::release_dialogs::{confirmation_buttons, message_dialog, message_text};
        let (title, message, icon) = match pending.check {
            Check::Small(_) => ("Object too small", self.tr(SMALL).replace("%s", &pending.file.name), "question"),
            Check::Parts => ("Multi-part object detected", self.tr(PARTS), "exclamation"),
        };
        let logo = self.icon(icon);
        let width = 620_f32.min(ctx.content_rect().width() - 24.);
        let response = message_dialog(ctx, "model load check", width).show(ctx, |ui| {
            ui.set_width(width);
            message_text(ui, &self.tr(title), &message, logo);
            confirmation_buttons(ui, &self.tr("Yes"), &self.tr("No"))
        });
        let answer = response.inner.or_else(|| response.should_close().then_some(false));
        let Some(yes) = answer else {
            self.files.import = Some(Prompt::Check(Box::new(pending)));
            return;
        };
        match pending.check {
            Check::Small(conversion) => {
                if yes {
                    pending.file.model.convert_small_units_from(conversion);
                }
                if pending.file.sample.is_none() && looks_multipart(&pending.file.model) {
                    pending.check = Check::Parts;
                    self.files.import = Some(Prompt::Check(Box::new(pending)));
                    return;
                }
            }
            Check::Parts if yes => combine_parts(&mut pending.file.model),
            Check::Parts => {}
        }
        pending.geometry.append(pending.file);
        if let Err(error) = self.continue_import(pending.files, pending.geometry) {
            self.message = error;
        }
    }
}

#[test]
fn tiny_and_offset_geometry_qualify_after_zero_volume_removal() {
    let mut file = File { name: "test.stl".into(), model: Model::default(), sample: None };
    file.model.add_object();
    for z in [0., 2.] {
        let object = file.model.add_object();
        let volume = object.add_volume(orca_mesh::its_make_cube(1., 1., 1.), orca_model::ModelVolumeType::ModelPart);
        volume.transform.set_offset([0., 0., z]);
    }
    assert!(remove_zero_volume(&mut file));
    assert_eq!(file.model.objects.len(), 2);
    assert_eq!(file.model.small_unit_conversion(), Some(ConversionType::FromInch));
    assert!(looks_multipart(&file.model));
    combine_parts(&mut file.model);
    assert_eq!(file.model.objects.len(), 1);
    assert_eq!(file.model.objects[0].volumes[1].transform.offset()[2], 2.);
    assert!(!looks_multipart(&file.model));
}

#[test]
fn step_text_detects_non_utf8_without_rejecting_ascii_escapes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.step");
    std::fs::write(&path, "PRODUCT('\\X2\\00E9\\X0\\');").unwrap();
    assert!(!non_utf8(&path).unwrap());
    std::fs::write(&path, b"PRODUCT('\xE9');").unwrap();
    assert!(non_utf8(&path).unwrap());
}
