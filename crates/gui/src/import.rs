//! Stage model files before changing the editor. Cancel, failed decodes
//! and failed material assignments must leave the current project intact.
mod computation;
pub(crate) use computation::Queue;
mod mixing;
pub(super) mod preflight;
mod preview;
use crate::controls::{Modal, Tip};
use crate::{
    App, filaments,
    questions::Question,
    texture_import::{self, Assignment, Source},
};
use eframe::egui::*;
use orca_config::Value;
use orca_model::Model;
use orca_project::{self as project, StepOptions};
use std::{
    io,
    path::{Component, Path, PathBuf},
};

fn ext(p: &Path) -> String {
    p.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase()
}
pub fn model_file(p: &Path) -> bool {
    matches!(
        ext(p).as_str(),
        "stl" | "oltp" | "obj" | "3mf" | "amf" | "xml" | "drc" | "svg" | "step" | "stp" | "fbx" | "glb" | "gltf"
    )
}

pub struct Batch {
    sources: Vec<PathBuf>,
    files: Vec<(PathBuf, bool)>,
    folders: Vec<tempfile::TempDir>,
    multipart: bool,
    ask_multiple: bool,
    auto: bool,
    /// The file is opened as the project, which starts without changes.
    project: bool,
    step: StepOptions,
}
pub enum Prompt {
    Computing(computation::Pending<Result<Paint, String>>),
    Archive(Batch),
    Step(Batch),
    Check(Box<preflight::Pending>),
    Multiple(Box<Decoded>),
    Repair(Box<Decoded>, usize),
    TextureWarning(Box<Paint>),
    Colors(Box<Paint>),
}
pub struct Decoded {
    batch: Batch,
    model: Model,
    sources: Vec<Source>,
}

/// How many times larger than the bed a mesh may be at most.
const MOST: f64 = 10_000.;
/// An import with an object that is much larger than the bed.
pub struct Large {
    paint: Box<Paint>,
    apply: bool,
    next: (usize, usize),
    ratio: f64,
}
impl Large {
    /// Whether the user is only told.
    pub fn must_shrink(&self) -> bool {
        self.ratio > MOST
    }
}

pub struct Paint {
    batch: Batch,
    pub model: Model,
    sources: std::sync::Arc<[Source]>,
    queue: Queue,
    computation: Option<computation::Pending<Option<texture_import::Conversion>>>,
    assignments: Vec<Assignment>,
    count: usize,
    applied_count: usize,
    smooth: u8,
    applied_smooth: u8,
    colors: Vec<[u8; 3]>,
    slots: Vec<usize>,
    auto_merge: bool,
    mixed: Option<mixing::Mapping>,
    decompose: Option<(usize, Box<crate::colour::decompose_dialog::Decompose>)>,
    auto_mixed: bool,
    mix_mode: &'static str,
    rows: Vec<usize>,
    retained: texture_import::Retained,
    confirmed: bool,
    geometry_only: bool,
    preview: preview::Preview,
}
impl Paint {
    fn rematch(&mut self, existing: &[String], sort: bool) {
        self.auto_mixed = false;
        if sort {
            self.mixed = None;
            self.retained = Default::default();
        } else if let Some(active) = self.mixed.take() {
            active.retain_physical(&mut self.retained);
        } else {
            // Toggling auto-merge preserves the virtual colors still in use.
            self.retained.update(&self.colors, &self.slots, existing);
        }
        if self.auto_merge {
            // Before the first draw prepare_import has already found the nearest slots.
            if !self.rows.is_empty() {
                self.slots = texture_import::matching(&self.colors, existing);
            }
            texture_import::apply_threshold(&self.colors, existing, &mut self.slots);
        } else {
            self.slots = vec![0; self.colors.len()];
        }
        if sort {
            let (resolved, _, _) = texture_import::resolve(&self.colors, &self.slots, existing, &self.retained);
            self.rows = (0..self.colors.len()).collect();
            self.rows.sort_by_key(|&i| resolved[i]);
        }
    }
}
fn local(p: &Path) -> bool {
    p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}
impl Batch {
    pub fn new(sources: Vec<PathBuf>, multipart: bool, auto: bool) -> io::Result<Self> {
        let mut files = vec![];
        let mut folders = vec![];
        for source in &sources {
            if ext(source) != "zip" {
                files.push((source.clone(), true));
                continue;
            }
            let dir = tempfile::tempdir()?;
            let first = files.len();
            for (name, bytes) in project::model_archive_entries(source)? {
                let member = Path::new(&name);
                if !local(member) {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                let p = dir.path().join(member);
                std::fs::create_dir_all(p.parent().ok_or(io::ErrorKind::InvalidData)?)?;
                std::fs::write(&p, bytes)?;
                if model_file(&p) {
                    files.push((p, false));
                }
            }
            match files.len() - first {
                0 => return Err(io::Error::other("No supported files found in the archive.")),
                1 => files[first].1 = true,
                _ => {}
            }
            folders.push(dir);
        }
        Ok(Self {
            sources,
            files,
            folders,
            multipart,
            auto,
            project: false,
            ask_multiple: false,
            step: StepOptions::default(),
        })
    }
    #[cfg(test)]
    pub fn decode(self) -> Result<Paint, String> {
        self.decode_with_budget(128 << 20)
    }
    #[cfg(test)]
    fn decode_with_budget(self, remaining: usize) -> Result<Paint, String> {
        self.read_files(remaining)?.combine()?.convert(&|_| true)
    }
    fn read_files(self, mut remaining: usize) -> Result<preflight::Files, String> {
        let mut files = std::collections::VecDeque::new();
        for (path, selected) in &self.files {
            if !selected {
                continue;
            }
            let archive = self.folders.iter().find(|dir| path.starts_with(dir.path()));
            let (mut model, sample) = read(path, self.step, 0, archive.is_some(), remaining)
                .map_err(|e| format!("{} — {e}", path.display()))?;
            if let Some(src) = &sample {
                remaining = src.textures.remaining();
            }
            if let Some(dir) = archive {
                let member = path.strip_prefix(dir.path()).map_err(|e| e.to_string())?.to_string_lossy();
                for obj in &mut model.objects {
                    obj.input_file.clear();
                    if obj.name.is_empty() {
                        obj.name = member.to_string();
                    }
                    for volume in &mut obj.volumes {
                        volume.source.input_file.clear();
                    }
                }
            }
            files.push_back(preflight::File {
                name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                model,
                sample,
            });
        }
        Ok(preflight::Files { batch: self, files })
    }
}

impl Decoded {
    fn convert(self, check: &dyn Fn(usize) -> bool) -> Result<Paint, String> {
        let Self { batch, model, mut sources } = self;
        // Plater keeps geometry after an initial conversion failure. Only
        // remove failed sources from the palette, never their model objects.
        let mut geometry_only = false;
        let convert = |inputs: &[Source]| {
            texture_import::convert_with_progress(inputs, &texture_import::meshes(inputs, &model)?, 0, 5, check)
        };
        let (colors, assignments) = match convert(&sources) {
            Some(result) => result,
            None => {
                if !check(0) {
                    return Err("Cancelled".into());
                }
                geometry_only = true;
                sources.retain(|src| check(0) && convert(std::slice::from_ref(src)).is_some());
                convert(&sources).ok_or("Failed to convert model colors")?
            }
        };
        let count = if colors.len() >= 2 { colors.len() } else { 4 };
        Ok(Paint {
            model,
            batch,
            sources: sources.into(),
            queue: Queue::default(),
            computation: None,
            assignments,
            count,
            applied_count: count,
            smooth: 5,
            applied_smooth: 5,
            slots: vec![0; colors.len()],
            auto_merge: true,
            rows: Vec::new(),
            mixed: None,
            decompose: None,
            auto_mixed: false,
            mix_mode: "CMYW",
            retained: Default::default(),
            confirmed: false,
            geometry_only,
            preview: Default::default(),
            colors,
        })
    }
}

fn read(
    path: &Path,
    step: StepOptions,
    object: usize,
    archive: bool,
    remaining: usize,
) -> io::Result<(Model, Option<Source>)> {
    let mut model = Model::default();
    let mut painted = None;
    let mut textures = project::TextureSet::with_limit(remaining);
    match ext(path).as_str() {
        "stl" => project::load_stl(&mut model, path, None, 80)?,
        "oltp" => project::load_stl(&mut model, path, None, 256)?,
        "drc" => project::load_drc(&mut model, path)?,
        "amf" | "xml" => model = project::load_amf(path)?.0.model,
        "3mf" => model = project::read_archive(path, project::LoadStrategy::LOAD_MODEL)?.model,
        "svg" => model = project::load_svg_exact(path)?,
        "stp" | "step" => model = project::load_step_with_options(path, step)?,
        "fbx" | "glb" | "gltf" => {
            let (scene, samples) = project::load_textured_scene(path, Some(&mut textures))?;
            model = scene;
            if !samples.is_empty() {
                painted = Some(Source { textures, object, samples, vertex: false, repair: false });
            }
        }
        "obj" => {
            let dir = path.parent().unwrap_or(Path::new("."));
            // OBJ normally searches the current working directory first.
            // Archive material references must stay in the extracted tree.
            let mut info = if archive {
                let mut remaining = 256u64 << 20;
                let mut text = |file: &Path| -> io::Result<String> {
                    remaining = remaining.checked_sub(file.metadata()?.len()).ok_or(io::ErrorKind::InvalidData)?;
                    std::fs::read_to_string(file)
                };
                let obj = text(path)?;
                let (mesh, info) = orca_mesh::obj::parse_obj(&obj, |name| {
                    if !local(Path::new(name)) {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    let p = dir.join(name);
                    if p.is_file() { text(&p).map(Some) } else { Ok(None) }
                })
                .map_err(|_| io::ErrorKind::InvalidData)?;
                project::add_imported_mesh(&mut model, path, None, mesh)?;
                info
            } else {
                project::load_obj(&mut model, path, None)?
            };
            let obj = &mut model.objects[0];
            if !info.pngs.is_empty() && info.vertex_colors.is_empty() {
                if archive && info.materials.values().any(|m| !local(Path::new(&m.map_kd))) {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                info.face_colors = rgba(project::obj_texture_samples(
                    &info,
                    dir,
                    obj.volumes[0].mesh.indices().len(),
                    Some(&mut textures),
                )?);
                info.pngs.clear();
            }
            let vertex = !info.vertex_colors.is_empty();
            let input = if vertex { info.vertex_colors } else { info.face_colors };
            if !input.is_empty() {
                painted = Some(Source {
                    textures,
                    repair: false,
                    object,
                    vertex,
                    samples: input.into_iter().map(|c| [0, 1, 2].map(|k| (c[k] * 255.) as u8)).collect(),
                });
            }
        }
        _ => return Err(io::Error::other("Unsupported file format")),
    }
    Ok((model, painted))
}
/// The models of one file, without the colours of its textures.
pub fn model(path: &Path) -> io::Result<Model> {
    read(path, StepOptions::default(), 0, false, 128 << 20).map(|(model, _)| model)
}
fn rgba(samples: Vec<[u8; 3]>) -> Vec<[f32; 4]> {
    samples.into_iter().map(|[r, g, b]| [r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.]).collect()
}

impl App {
    pub fn begin_import(&mut self, paths: Vec<PathBuf>, multipart: bool, auto: bool) {
        if self.files.import.is_some() {
            self.files.next_imports.push_back((paths, multipart, auto));
            return;
        }
        self.begin_batch(Batch::new(paths, multipart, auto));
    }
    pub(super) fn begin_multiple_import(&mut self, paths: Vec<PathBuf>) {
        self.begin_batch(Batch::new(paths, false, true).map(|mut batch| {
            batch.ask_multiple = true;
            batch
        }));
    }
    fn begin_batch(&mut self, batch: io::Result<Batch>) {
        let result = batch.map_err(|e| e.to_string()).and_then(|batch| {
            if !batch.folders.is_empty() {
                self.files.import = Some(Prompt::Archive(batch));
                Ok(())
            } else {
                self.step_prompt(batch)
            }
        });
        if let Err(e) = result {
            self.message = e;
        }
    }
    fn step_prompt(&mut self, batch: Batch) -> Result<(), String> {
        let mut steps =
            batch.files.iter().filter(|(p, on)| *on && matches!(ext(p).as_str(), "stp" | "step")).peekable();
        if steps.peek().is_some() {
            if !self.desktop.flag("step_not_utf8_no_warn") {
                for (path, _) in steps {
                    if preflight::non_utf8(path)? {
                        self.files.notices.push_back(preflight::encoding_notice(&self.cat));
                    }
                }
            }

            if self.desktop.shown("enable_step_mesh_setting") {
                self.files.import = Some(Prompt::Step(batch));
                return Ok(());
            }
        }
        self.prepare_import(batch)
    }
    fn prepare_import(&mut self, batch: Batch) -> Result<(), String> {
        let files = batch.read_files(128 << 20)?;
        self.continue_import(files, Default::default())
    }
    fn check_open_meshes(&mut self, decoded: Decoded, start: usize) -> Result<(), String> {
        for (i, src) in decoded.sources.iter().enumerate().skip(start) {
            let Some([volume]) = decoded.model.objects.get(src.object).map(|obj| obj.volumes.as_slice()) else {
                // Initial conversion handles an unusable color source as geometry only.
                continue;
            };
            let mesh = &volume.mesh;
            // Uniform subdivision preserves open edges. The low-poly vertex
            // path bypasses repair entirely, as in ClusterAndSmooth.
            if src.vertex && mesh.indices().len() < 10_000 {
                continue;
            }
            if mesh.face_neighbors().iter().flatten().any(Option::is_none) {
                self.files.import = Some(Prompt::Repair(Box::new(decoded), i));
                return Ok(());
            }
        }
        if decoded.sources.is_empty() {
            return self.converted(decoded.convert(&|_| true)?);
        }
        let pending = self.files.colors.start(None, move |check| decoded.convert(check))?;
        self.files.import = Some(Prompt::Computing(pending));
        Ok(())
    }
    fn converted(&mut self, paint: Paint) -> Result<(), String> {
        if paint.geometry_only {
            self.files.import = Some(Prompt::TextureWarning(Box::new(paint)));
            return Ok(());
        }
        self.prepare_colors(paint)
    }
    fn prepare_colors(&mut self, mut paint: Paint) -> Result<(), String> {
        if paint.colors.is_empty() {
            return self.finish_import(paint, false);
        }
        let existing = self.import_filaments();
        paint.queue = self.files.colors.clone();
        paint.slots = texture_import::matching(&paint.colors, &existing);
        self.files.import = Some(Prompt::Colors(Box::new(paint)));
        Ok(())
    }
    fn import_filaments(&self) -> Vec<String> {
        if let Some(b) = &self.settings.bundle {
            let mut colors = b.project_config.strings("filament_colour").unwrap_or_default().to_vec();
            colors.resize(b.filament_names.len(), "#26A69A".into());
            colors
        } else {
            self.editor.scene.config.strings("filament_colour").unwrap_or_default().to_vec()
        }
    }
    fn finish_import(&mut self, paint: Paint, apply: bool) -> Result<(), String> {
        self.shrink_import(Large { paint: Box::new(paint), apply, next: (0, 0), ratio: 1. }, None)
    }
    /// `load_model_objects` asks about each instance that is more than ten times as large as the bed.
    /// `answer` is the one about the instance `next`.
    pub(crate) fn shrink_import(&mut self, mut large: Large, answer: Option<bool>) -> Result<(), String> {
        let center = self.editor.scene.center();
        let model = &mut large.paint.model;
        if let Some(yes) = answer {
            let (i, k) = large.next;
            let o = &mut model.objects[i];
            if large.ratio > MOST {
                // Points this far out would not fit the numbers of the slicer.
                o.scale_meshes((1. / large.ratio) as f32);
                o.origin_translation = [0.; 3];
                o.center_around_origin(true);
                large.next = (i + 1, 0);
            } else {
                if yes {
                    if o.instances.is_empty() && large.paint.batch.auto {
                        crate::scene::place_new(o, [center[0], center[1]]);
                    } else if o.instances.is_empty() {
                        o.add_instance(Default::default());
                    }
                    let inst = &mut o.instances[k].transform;
                    let old = inst.decompose().map_or([1.; 3], |d| d.scaling_factor());
                    inst.set_scaling_factor(old.map(|v| v / large.ratio));
                }
                large.next = (i, k + 1);
            }
        }
        // The files of one object only become one when they are added.
        if !large.paint.batch.multipart {
            let bed = self.editor.scene.bed_size().map(|v| v - 2.);
            for i in large.next.0..model.objects.len() {
                let o = &model.objects[i];
                let from = if i == large.next.0 { large.next.1 } else { 0 };
                for k in from..o.instances.len().max(1) {
                    let b = match o.instances.get(k) {
                        Some(inst) => o.instance_bounding_box(inst, false),
                        None => o.raw_mesh_bounding_box(),
                    };
                    let ratio = ((b.max[0] - b.min[0]) / bed[0]).max((b.max[1] - b.min[1]) / bed[1]);
                    if ratio > 10. {
                        (large.next, large.ratio) = ((i, k), ratio);
                        self.questions.push(Question::TooLarge(large));
                        return Ok(());
                    }
                }
            }
        }
        self.add_import(*large.paint, large.apply)
    }
    fn add_import(&mut self, mut paint: Paint, apply: bool) -> Result<(), String> {
        let mut colors = self.import_filaments();
        let original = colors.len();
        let mut map = [0u8; 33];
        let mut moves = std::collections::BTreeMap::new();
        let mut mapping = if apply { paint.mapping(&colors) } else { Default::default() };
        if apply {
            mapping.prepare_confirm(original)?;
            // Plater::apply_textured_mesh_import_result inserts physical colors
            // before mixed entries. Dialog slots, unlike project slots, append.
            let at = self.settings.bundle.as_ref().map_or(original, filaments::physical_end);
            let n = mapping.physical();
            if n > 0 {
                moves.extend((at..original).map(|i| (i, i + n)));
            }
            colors.extend(mapping.colors().cloned());
            for (i, slot) in mapping.slots.iter().copied().enumerate() {
                if slot > 32 || slot > colors.len() {
                    return Err("The material list supports at most 32 colors.".into());
                }
                let target = mapping.number(slot, original, at);
                map[i + 1] = target as u8;
            }
        }
        if apply {
            for assignment in paint.assignments {
                assignment.apply(&mut paint.model, &map).map_err(|e| e.to_string())?;
            }
        }
        let mut backup = None;
        let first = self.settings.bundle.as_ref().map_or(0, filaments::physical_end);
        let result = (|| {
            let mut config = None;
            if colors.len() > original {
                if let Some(b) = &mut self.settings.bundle {
                    backup = Some((b.filament_names.clone(), b.project_config.clone()));
                    mapping.install(b)?;
                    config = Some(b.full_config_secure().map_err(|e| e.to_string())?);
                } else {
                    let mut c = self.editor.scene.config.clone();
                    c.insert("filament_colour", Value::Strings(colors));
                    config = Some(c);
                }
            }
            self.editor.insert_models(paint.model, paint.batch.multipart, paint.batch.auto, config, &moves)
        })();
        if let Err(e) = result {
            if let (Some(b), Some((names, config))) = (&mut self.settings.bundle, backup) {
                b.filament_names = names;
                b.project_config = config;
            }
            return Err(e);
        }
        if let Some(&slot) = moves.get(&self.settings.profiles.filament) {
            self.settings.profiles.filament = slot;
        }
        let end = self.settings.bundle.as_ref().map_or(0, filaments::physical_end);
        for slot in first..end {
            self.auto_flush(&[], Some(slot), None).map_err(|e| e.to_string())?;
        }
        for source in &paint.batch.sources {
            self.desktop.remember(source);
        }
        if let Some(source) = paint.batch.sources.last() {
            self.desktop.opened_from(source);
        }
        self.home = false;
        self.preview.leave_file();
        self.message.clear();
        self.desktop.log("Model opened");
        if paint.batch.project {
            self.mark_saved();
        }
        Ok(())
    }
    pub fn import_dialog(&mut self, ctx: &Context, rs: Option<&eframe::egui_wgpu::RenderState>) {
        if self.files.import.is_none()
            && let Some((paths, multipart, auto)) = self.files.next_imports.pop_front()
        {
            self.begin_import(paths, multipart, auto);
        }
        let mut prompt = match self.files.import.take() {
            None => return,
            Some(Prompt::Colors(paint)) if paint.confirmed => {
                if self.settings.profiles.wizard.is_some() {
                    self.files.import = Some(Prompt::Colors(paint));
                } else if let Err(e) = self.finish_import(*paint, true) {
                    self.message = e;
                }
                return;
            }
            Some(Prompt::Check(pending)) => {
                self.import_check(ctx, *pending);
                return;
            }
            Some(Prompt::Multiple(decoded)) => {
                self.import_multiple(ctx, *decoded);
                return;
            }
            Some(Prompt::Computing(worker)) => {
                self.initial_colors(ctx, worker);
                return;
            }
            Some(prompt) => prompt,
        };
        if let Prompt::Colors(paint) = &mut prompt
            && paint.computation.is_some()
        {
            self.computing_colors(ctx, paint);
            self.files.import = Some(prompt);
            return;
        }
        if let Prompt::Colors(paint) = &mut prompt
            && paint.decompose.is_some()
        {
            self.decompose_row(ctx, paint);
            self.files.import = Some(prompt);
            return;
        }
        let mut answer = None;
        let mut pending = false;
        let reminder = self.tr("Reminder: parameters changed, click Apply to take effect");
        let modal = Modal::new(Id::new("model import")).show(ctx, |ui| {
            match &mut prompt {
                Prompt::Computing(_) | Prompt::Check(_) | Prompt::Multiple(_) => unreachable!("handled before import controls"),
                Prompt::Archive(batch) => {
                    crate::controls::title(ui, self.tr("Archive preview"));
                    ui.set_min_width(360.);
                    ui.strong(self.tr("filename"));
                    ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                        for (path, on) in &mut batch.files {
                            let name =
                                batch.folders.iter().find_map(|dir| path.strip_prefix(dir.path()).ok()).unwrap_or(path);
                            crate::controls::tick(ui, on, name.to_string_lossy().as_ref());
                        }
                    });
                    ui.horizontal(|ui| {
                        for (checked, label) in [(true, "All"), (false, "None")] {
                            if ui.button(self.tr(label)).clicked() {
                                for (path, on) in &mut batch.files {
                                    if batch.folders.iter().any(|dir| path.starts_with(dir.path())) {
                                        *on = checked;
                                    }
                                }
                            }
                        }
                    });
                }
                Prompt::Step(batch) => {
                    crate::controls::title(ui, self.tr("STEP file import parameters"));
                    let opt = &mut batch.step;
                    ui.add(
                        Slider::new(&mut opt.deflection.chord, 0.001..=0.1)
                            .step_by(0.001)
                            .text(self.tr("Linear Deflection")),
                    );
                    ui.add(
                        Slider::new(&mut opt.deflection.angle, 0.01..=1.)
                            .step_by(0.01)
                            .text(self.tr("Angle Deflection")),
                    );
                    crate::controls::tick(ui, &mut opt.split_compound, self.tr("Split compound and compsolid into multiple objects"));
                }
                Prompt::Repair(..) => {
                    ui.set_width(430.);
                    crate::controls::title(ui, self.tr("Mesh repair"));
                    ui.label(self.tr("The mesh has non-manifold geometry or open boundaries. You can import it as-is or repair it before importing."));
                    return crate::controls::answers(ui, |ui| {
                        if crate::controls::main(ui, true, self.tr("Import without repair")).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                            answer = Some(false);
                        }
                        let repair = Button::new(self.tr("Repair and import")).fill(ui.visuals().selection.bg_fill);
                        if ui.add(repair).clicked() {
                            answer = Some(true);
                        }
                        crate::controls::other(ui, true, self.tr("Cancel")).clicked()
                    })      ;
                }
                Prompt::TextureWarning(_) => {
                    ui.set_width(380.);
                    crate::controls::title(ui, self.tr("Texture Import Warning"));
                    ui.label(self.tr("Texture import failed. The model appears to contain texture data, but the texture import process could not be completed. The model will be imported as geometry only."));
                    if ui.button(self.tr("OK")).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                        answer = Some(true);
                    }
                    return false;
                }
                Prompt::Colors(paint) => {
                    crate::controls::title(ui, self.tr("Import Model"));
                    let existing = self.import_filaments();
                    if paint.rows.is_empty() {
                        paint.rematch(&existing, true);
                    }
                    ui.horizontal_top(|ui| {
                        let size = ctx.content_rect().size();
                        if let Some(rs) = rs {
                            ui.vertical(|ui| {
                                let width = (size.x - 345.).clamp(140., 620.);
                                ui.set_width(width);
                                paint.canvas(self, ui, rs, &existing, vec2(width, (size.y - 172.).clamp(150., 520.)));
                            });
                        }
                        ui.vertical(|ui| {
                            ui.set_width(280.);
                            ui.horizontal(|ui| {
                                ui.label(self.tr("Color Count"));
                                for n in [4, 8, 16] {
                                    ui.selectable_value(&mut paint.count, n, n.to_string());
                                }
                            });
                            ui.add(Slider::new(&mut paint.count, 1..=32));
                            ui.label(self.tr("Smooth Level"));
                            ui.add(Slider::new(&mut paint.smooth, 0..=10));
                            ui.horizontal(|ui| {
                                let auto = ui.button(self.tr("Auto")).clicked();
                                let apply = ui.button(self.tr("Apply")).clicked();
                                if (auto || apply) && let Err(error) = paint.recompute(ctx, auto) {
                                    self.message = error;
                                }
                            });
                            pending = paint.computation.is_some() || paint.count != paint.applied_count || paint.smooth != paint.applied_smooth;
                            if pending {
                                ui.colored_label(Color32::from_rgb(255, 111, 0), &reminder);
                            }
                            self.mapping_controls(ui, paint, &existing);
                            if ui
                                .button(self.tr("Skip Matching"))
                                .tip(self.tr("Skip filament mapping and import as a single-color model"))
                                .clicked()
                            {
                                answer = Some(false);
                            }
                        });
                    });
                }
            }
            crate::controls::answers(ui, |ui| {
                let (ok, ready) = match &prompt {
                    Prompt::Archive(batch) => ("Open", batch.files.iter().any(|(_, checked)| *checked)),
                    Prompt::Colors(_) => ("Confirm", true),
                    _ => ("OK", true),
                };
                let confirm = crate::controls::main(ui, ready, self.tr(ok));
                if pending {
                    confirm.tip(&reminder);
                } else if ready && (confirm.clicked() || ui.input(|i| i.key_pressed(Key::Enter))) {
                    answer = Some(true);
                }
                crate::controls::other(ui, true, self.tr("Cancel")).clicked()
            })
        });
        if modal.inner || modal.should_close() {
            return;
        }
        let Some(apply) = answer else {
            self.files.import = Some(prompt);
            return;
        };
        let result = match prompt {
            Prompt::Computing(_) | Prompt::Check(_) | Prompt::Multiple(_) => {
                unreachable!("handled before import controls")
            }
            Prompt::Archive(batch) => self.step_prompt(batch),
            Prompt::Step(batch) => self.prepare_import(batch),
            Prompt::Repair(mut decoded, i) => {
                decoded.sources[i].repair = apply;
                self.check_open_meshes(*decoded, i + 1)
            }
            Prompt::TextureWarning(paint) => self.prepare_colors(*paint),
            // Startup opens input files before the first printer exists.
            // Keep confirmed assignments until setup supplies a filament to copy.
            Prompt::Colors(mut paint)
                if apply
                    && self.settings.profiles.wizard.is_some()
                    && self.settings.bundle.as_ref().is_some_and(|b| b.printers.edited.is_none()) =>
            {
                paint.confirmed = true;
                self.files.import = Some(Prompt::Colors(paint));
                Ok(())
            }
            Prompt::Colors(paint) => self.finish_import(*paint, apply),
        };
        if let Err(e) = result {
            self.message = e;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_model_waits_for_the_question_about_another_file() {
        let mut app = App::new(Path::new("../.."));
        let cube = PathBuf::from("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        app.files.import = Some(Prompt::Archive(Batch::new(vec![cube.clone()], false, true).unwrap()));
        app.begin_import(vec![cube], false, true);
        assert!(matches!(app.files.import, Some(Prompt::Archive(_))), "the first question remains");
        assert!(app.editor.scene.model.objects.is_empty());
        app.files.import = None;
        app.import_dialog(&Context::default(), None);
        assert_eq!(app.editor.scene.model.objects.len(), 1);
        assert!(app.files.next_imports.is_empty());
    }
    #[test]
    fn open_colored_mesh_asks_before_changing_the_scene() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("open.obj");
        let mut obj = std::fs::read_to_string(fixture("material.obj")).unwrap();
        obj.truncate(obj.rfind("\nf ").unwrap());
        std::fs::write(&path, obj).unwrap();
        std::fs::copy(fixture("colors.mtl"), root.path().join("colors.mtl")).unwrap();
        let mut app = App::new(root.path());
        let ctx = Context::default();
        drop_file(&mut app, &ctx, path.clone());
        assert!(matches!(app.files.import, Some(Prompt::Repair(..))), "missing mesh repair choice");
        key(&mut app, &ctx, Key::Escape);
        assert!(app.files.import.is_none());
        assert!(app.editor.scene.model.objects.is_empty());
        drop_file(&mut app, &ctx, path.clone());
        key(&mut app, &ctx, Key::Enter);
        let Some(Prompt::Colors(paint)) = &app.files.import else {
            panic!("expected mapping after Import without repair")
        };
        assert_eq!(paint.assignments[0].labels.len(), 11);
        key(&mut app, &ctx, Key::Escape);
        drop_file(&mut app, &ctx, path);
        let Some(Prompt::Repair(mut pending, i)) = app.files.import.take() else { panic!("expected open mesh") };
        pending.sources[i].repair = true;
        app.check_open_meshes(*pending, i + 1).unwrap();
        wait_for_colors(&mut app);
        let Some(Prompt::Colors(paint)) = &app.files.import else { panic!("expected repaired model") };
        assert_eq!(paint.model.objects[0].volumes[0].mesh.indices().len(), 11);
        assert_eq!(paint.assignments[0].labels.len(), 12);
        key(&mut app, &ctx, Key::Escape);
        assert!(app.editor.scene.model.objects.is_empty());
    }
    #[test]
    fn unsupported_color_topology_preserves_other_batch_members() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fan.obj");
        std::fs::write(dir.path().join("fan.mtl"), "newmtl red\nKd 1 0 0\n").unwrap();
        std::fs::write(
            &path,
            "mtllib fan.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 -1 0\nv 0 1 1\nusemtl red\nf 1 2 3\nf 1 2 4\nf 1 2 5\n",
        )
        .unwrap();
        let mut app = App::new(dir.path());
        let ctx = Context::default();
        app.begin_import(vec![path, fixture("vertices.obj")], false, false);
        assert!(matches!(app.files.import, Some(Prompt::Repair(..))));
        key(&mut app, &ctx, Key::Enter);
        assert!(matches!(app.files.import, Some(Prompt::TextureWarning(_))));
        assert!(app.editor.scene.model.objects.is_empty());
        key(&mut app, &ctx, Key::Enter);
        let Some(Prompt::Colors(paint)) = &app.files.import else { panic!("lost other colors") };
        assert_eq!(paint.assignments.len(), 1);
        assert_eq!(paint.sources[0].object, 1);
        key(&mut app, &ctx, Key::Enter);
        assert_eq!(app.editor.scene.model.objects.len(), 2);
        assert_eq!(app.editor.scene.model.objects[0].volumes[0].mesh.indices().len(), 3);
    }

    #[test]
    fn color_import_repairs_inconsistent_winding_before_smoothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wind.obj");
        std::fs::write(dir.path().join("wind.mtl"), "newmtl red\nKd 1 0 0\nnewmtl blue\nKd 0 0 1\n").unwrap();
        std::fs::write(
            &path,
            "mtllib wind.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 -1 0\nusemtl red\nf 1 2 3\nusemtl blue\nf 1 2 4\n",
        )
        .unwrap();
        let paint = Batch::new(vec![path, fixture("vertices.obj")], false, false).unwrap().decode().unwrap();
        assert_eq!(paint.model.objects.len(), 2);
        assert_eq!(paint.model.objects[0].volumes[0].mesh.indices(), &[[0, 1, 2], [0, 1, 3]]);
        let repaired = &paint.assignments[0];
        assert_eq!(repaired.mesh.as_ref().unwrap().indices(), &[[0, 1, 2], [3, 1, 0], [3, 0, 2], [2, 1, 3]]);
        assert_eq!(repaired.labels.len(), 4);
        for &i in &repaired.labels {
            assert_eq!(paint.colors[i], [0, 0, 255]);
        }
        let (colors, parts) = texture_import::convert(&paint.sources, &paint.model, 0, 0).unwrap();
        assert_eq!(
            parts[0].labels.iter().map(|&i| colors[i]).collect::<Vec<_>>(),
            [[255, 0, 0], [0, 0, 255], [0, 0, 255], [0, 0, 255]]
        );
    }
    use super::*;
    use std::io::Write;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../project/examples/fixtures").join(name)
    }
    fn drop_file(app: &mut App, ctx: &Context, path: PathBuf) {
        let file = DroppedFile { path: Some(path), ..Default::default() };
        let _ = ctx.run(RawInput { dropped_files: vec![file], ..Default::default() }, |ctx| app.draw(ctx, None));
        // Drop originally drew the mapping in the same frame. Once the
        // worker completes, draw that frame before interacting with the rows.
        wait_for_colors(app);
        if matches!(app.files.import, Some(Prompt::Colors(_))) {
            let _ = ctx.run(RawInput::default(), |ctx| app.draw(ctx, None));
        }
        assert!(app.message.is_empty(), "{}", app.message);
    }
    fn key(app: &mut App, ctx: &Context, key: Key) {
        let events = [true, false]
            .map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE })
            .to_vec();
        let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| app.draw(ctx, None));
        wait_for_colors(app);
    }
    #[test]
    fn repeated_images_share_one_import_allowance() {
        let path = fixture("external.gltf");
        let first = Batch::new(vec![path.clone()], false, false).unwrap().decode_with_budget(4096).unwrap();
        let used = 4096 - first.sources[0].textures.remaining();
        assert!(used >= 7 * 5 * 3 + 4 * std::mem::size_of::<(usize, [[f32; 2]; 3])>());
        let batch = Batch::new(vec![path; 4], false, false).unwrap().decode_with_budget(used).unwrap();
        assert_eq!(batch.sources.len(), 4);
        assert_eq!(batch.sources[0].textures.layers()[0].faces.len(), 4);
        for source in &batch.sources[1..] {
            assert!(source.textures.layers().is_empty());
            assert_eq!(source.samples, first.sources[0].samples);
        }
    }
    #[test]
    fn drop_step_and_cancel_then_accept() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let ctx = Context::default();
        let p = fixture("cylinder.step");
        drop_file(&mut app, &ctx, p.clone());
        assert!(matches!(app.files.import, Some(Prompt::Step(_))));
        key(&mut app, &ctx, Key::Escape);
        assert!(app.files.import.is_none());
        assert!(app.editor.scene.model.objects.is_empty());
        drop_file(&mut app, &ctx, p.clone());
        let Some(Prompt::Step(batch)) = &mut app.files.import else { panic!() };
        batch.step.deflection.chord = 0.08;
        batch.step.split_compound = true;
        let expected = project::load_step_with_options(&p, batch.step).unwrap();
        key(&mut app, &ctx, Key::Enter);
        let actual = &app.editor.scene.model;
        assert_eq!(actual.objects.len(), expected.objects.len(), "{}", app.message);
        assert_eq!(actual.objects[0].name, expected.objects[0].name);
        assert_eq!(actual.objects[0].volumes[0].mesh.indices(), expected.objects[0].volumes[0].mesh.indices());
        app.editor.command("undo").unwrap();
        assert!(app.editor.scene.model.objects.is_empty());
    }
    #[test]
    fn first_launch_import_keeps_confirmed_colors_through_setup() {
        let resources = std::env::var_os("ORCA_PRESET_RESOURCES").map(PathBuf::from);
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(resources.as_deref().unwrap_or(root.path()));
        assert!(app.desktop.start(root.path(), &[]).unwrap());
        app.start_profiles().unwrap();
        assert!(app.settings.profiles.wizard.is_some());
        let ctx = Context::default();
        app.begin_import(vec![fixture("external.gltf")], false, true);
        wait_for_colors(&mut app);
        assert!(matches!(app.files.import, Some(Prompt::Colors(_))));
        let _ = ctx.run(RawInput::default(), |ctx| app.import_dialog(ctx, None));
        key(&mut app, &ctx, Key::Enter);
        assert!(app.message.is_empty(), "{}", app.message);
        assert!(app.editor.scene.model.objects.is_empty());
        let Some(Prompt::Colors(paint)) = &app.files.import else { panic!("lost import") };
        assert!(paint.confirmed);
        let expected: Vec<_> = paint.colors.iter().map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}")).collect();
        assert!(!expected.is_empty());
        if resources.is_none() {
            return;
        }
        app.install_printer("BBL", "Bambu Lab A1", "0.4").unwrap();
        app.settings.profiles.wizard = None;
        for _ in 0..2 {
            let _ = ctx.run(RawInput::default(), |ctx| app.import_dialog(ctx, None));
        }
        assert!(app.files.import.is_none());
        assert_eq!(app.editor.scene.model.objects.len(), 1, "{}", app.message);
        assert!(app.settings.bundle.as_ref().unwrap().filament_names.len() > 1);
        let colors = app.editor.scene.config.strings("filament_colour").unwrap();
        assert!(colors.ends_with(&expected));
        app.editor.command("undo").unwrap();
        assert!(app.editor.scene.model.objects.is_empty());
    }
    #[test]
    fn import_scene_and_obj_colors() {
        for name in ["vertices.obj", "material.obj", "external.gltf"] {
            let root = tempfile::tempdir().unwrap();
            let mut app = App::new(root.path());
            let ctx = Context::default();
            app.editor.scene.config.insert("filament_colour", Value::Strings(vec!["#111111".into(), "#222222".into()]));
            drop_file(&mut app, &ctx, fixture(name));
            let Some(Prompt::Colors(paint)) = &mut app.files.import else { panic!("{name}") };
            assert!(!paint.colors.is_empty());
            paint.slots.fill(2);
            key(&mut app, &ctx, Key::Enter);
            assert_eq!(app.editor.scene.model.objects.len(), 1, "{name}: {}", app.message);
            let obj = &app.editor.scene.model.objects[0];
            assert_eq!(obj.config.int("extruder"), Some(2));
            assert_eq!(obj.volumes[0].config.int("extruder"), Some(2));
        }
    }
    #[test]
    fn archive_selection_and_traversal() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let ctx = Context::default();
        let p = root.path().join("parts.zip");
        let write = |names: &[&str]| {
            let mut archive = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
            for name in names {
                archive.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                archive.write_all(&std::fs::read(fixture("compound.svg")).unwrap()).unwrap();
            }
            archive.finish().unwrap();
        };
        write(&["sub/One.svg", "Two.svg"]);
        drop_file(&mut app, &ctx, p.clone());
        let Some(Prompt::Archive(batch)) = &mut app.files.import else { panic!() };
        assert_eq!(batch.files.len(), 2);
        let dir = batch.folders[0].path().to_owned();
        assert!(batch.files.iter().all(|(_, on)| !on));
        key(&mut app, &ctx, Key::Enter);
        assert!(app.editor.scene.model.objects.is_empty());
        let Some(Prompt::Archive(batch)) = &mut app.files.import else { panic!() };
        batch.files[1].1 = true;
        key(&mut app, &ctx, Key::Enter);
        assert!(!dir.exists());
        assert_eq!(app.editor.scene.model.objects.len(), 1, "{}", app.message);
        assert!(app.editor.scene.model.objects[0].input_file.is_empty());
        write(&["../escape.svg"]);
        app.load(&p);
        assert!(!app.message.is_empty());
        assert!(app.files.import.is_none());
        assert_eq!(app.editor.scene.model.objects.len(), 1);
    }
    #[test]
    fn zipped_amf_and_scene_geometry() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let ctx = Context::default();
        let p = root.path().join("solid.zip.amf");
        let mut archive = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        archive.start_file("solid.amf", zip::write::SimpleFileOptions::default()).unwrap();
        write!(archive, r#"<amf unit="millimeter"><object id="1"><mesh><vertices>"#).unwrap();
        for [x, y, z] in [[0, 0, 0], [12, 0, 0], [0, 8, 0], [0, 0, 9]] {
            write!(archive, "<vertex><coordinates><x>{x}</x><y>{y}</y><z>{z}</z></coordinates></vertex>").unwrap();
        }
        write!(archive, "</vertices><volume>").unwrap();
        for [a, b, c] in [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]] {
            write!(archive, "<triangle><v1>{a}</v1><v2>{b}</v2><v3>{c}</v3></triangle>").unwrap();
        }
        write!(archive, "</volume></mesh></object></amf>").unwrap();
        archive.finish().unwrap();
        drop_file(&mut app, &ctx, p);
        assert_eq!(app.editor.scene.model.objects[0].volumes[0].mesh.indices().len(), 4);
        drop_file(&mut app, &ctx, fixture("hierarchy.fbx"));
        if app.files.import.is_some() {
            key(&mut app, &ctx, Key::Enter);
        }
        assert_eq!(app.editor.scene.model.objects.len(), 2, "{}", app.message);
    }
    #[test]
    fn oltp_extended_header() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let source = project::load_svg_exact(&fixture("compound.svg")).unwrap();
        let mesh = orca_mesh::TriangleMesh::new((*source.objects[0].volumes[0].mesh).clone());
        let mut bytes = Vec::new();
        project::store_stl(&mesh, &mut bytes, true).unwrap();
        bytes.splice(80..80, [0; 176]);
        let p = root.path().join("model.OLTP");
        std::fs::write(&p, bytes).unwrap();
        drop_file(&mut app, &Context::default(), p);
        assert_eq!(app.editor.scene.model.objects[0].volumes[0].mesh.indices().len(), mesh.its().indices().len());
    }
    #[test]
    fn swap_two_staged_recipes_and_reset_with_a_direct_ingredient() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("filament_mixing")).unwrap();
        std::fs::write(root.path().join("filament_mixing/standard_color_recipes.json"),r##"{"entries":[
        {"mode":"CMYW","material":"PLA Basic","components":[{"key":"Cyan","rgb":"#0086D6"},{"key":"Magenta","rgb":"#EC008C"}],"ratios":[20,80],"measured_rgb":"#965E9E"},
        {"mode":"CMYW","material":"PLA Basic","components":[{"key":"Yellow","rgb":"#F4EE2A"},{"key":"White","rgb":"#FFFFFF"}],"ratios":[50,50],"measured_rgb":"#FFFA90"}]}"##).unwrap();
        let mut app = App::new(root.path());
        app.begin_import(vec![fixture("external.gltf")], false, true);
        wait_for_colors(&mut app);
        let Some(Prompt::Colors(mut paint)) = app.files.import.take() else { panic!() };
        paint.auto_merge = false;
        paint.colors = vec![[0x96, 0x5e, 0x9e], [0xff, 0xfa, 0x90]];
        paint.rematch(&[], true);
        paint.auto_mix(&app, &[]);
        assert_eq!(paint.mapping(&[]).slots, [5, 6]);
        paint.pick(0, 6, 0);
        assert_eq!(paint.mapping(&[]).colors().count(), 6);
        paint.pick(1, 5, 0);
        assert_eq!(paint.mapping(&[]).slots, [6, 5]);
        paint.pick(0, 1, 0);
        paint.rematch(&[], false);
        assert_eq!(paint.mapping(&[]).colors().cloned().collect::<Vec<_>>(), ["#0086D6", "#FFFA90"]);
    }

    #[test]
    fn one_click_mixing_stages_until_confirm_and_reuses_saved_recipe() {
        let Some(resources) = std::env::var_os("ORCA_PRESET_RESOURCES").map(PathBuf::from) else { return };
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(&resources);
        assert!(app.desktop.start(root.path(), &[]).unwrap());
        app.start_profiles().unwrap();
        app.install_printer("BBL", "Bambu Lab A1", "0.4").unwrap();
        app.settings.profiles.wizard = None;
        let b = app.settings.bundle.as_mut().unwrap();
        filaments::insert_physical(b, "#0086D6".into(), None).unwrap();
        crate::mixed_dialog::Mixed::from_components(vec![1, 2], vec![20, 80]).save(b).unwrap();
        app.refresh_profiles().unwrap();
        for expected in [3, 5] {
            app.begin_import(vec![fixture("external.gltf")], false, true);
            wait_for_colors(&mut app);
            let Some(Prompt::Colors(mut paint)) = app.files.import.take() else { panic!() };
            paint.colors.fill([0x96, 0x5e, 0x9e]);
            let existing = app.import_filaments();
            paint.rematch(&existing, true);
            paint.auto_mix(&app, &existing);
            assert_eq!(app.import_filaments().len(), expected);
            let mapping = paint.mapping(&existing);
            assert!(mapping.slots.iter().all(|&slot| mapping.number(
                slot,
                expected,
                filaments::physical_end(app.settings.bundle.as_ref().unwrap())
            ) == 5));
            app.finish_import(*paint, true).unwrap();
            let b = app.settings.bundle.as_ref().unwrap();
            assert_eq!(b.filament_names.len(), 5);
            assert_eq!(b.project_config.strings("filament_colour").unwrap()[2], "#EC008C");
            let mix = crate::mixed_dialog::Mixed::new(Some(4), b);
            assert_eq!(mix.components, [2, 3]);
            assert_eq!(mix.ratios, [20, 80]);
            assert!(b.is_mixed_filament(3));
        }
    }

    #[test]
    fn imported_physical_filaments_precede_mixes_and_keep_display_colors() {
        let Some(resources) = std::env::var_os("ORCA_PRESET_RESOURCES").map(PathBuf::from) else { return };
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(&resources);
        assert!(app.desktop.start(root.path(), &[]).unwrap());
        app.start_profiles().unwrap();
        app.install_printer("BBL", "Bambu Lab A1", "0.4").unwrap();
        app.settings.profiles.wizard = None;
        let b = app.settings.bundle.as_mut().unwrap();
        filaments::insert_physical(b, "#123456".into(), None).unwrap();
        crate::mixed_dialog::Mixed::from_components(vec![1, 2], vec![50, 50]).save(b).unwrap();
        assert!(b.is_mixed_filament(2));
        app.refresh_profiles().unwrap();
        app.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
        app.editor.scene.model.objects[0].config.insert("extruder", Value::Int(3));
        let mut range = orca_config::DynamicConfig::default();
        range.insert("extruder", Value::Int(3));
        app.editor.scene.model.objects[0].layer_config_ranges.insert([1., 3.], range);
        app.settings.profiles.filament = 2;
        app.begin_import(vec![fixture("external.gltf")], false, true);
        wait_for_colors(&mut app);
        let Some(Prompt::Colors(mut paint)) = app.files.import.take() else { panic!() };
        paint.slots.fill(0);
        let expected: Vec<_> = paint.colors.iter().map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}")).collect();
        app.finish_import(*paint, true).unwrap();
        let b = app.settings.bundle.as_ref().unwrap();
        let mixed = 2 + expected.len();
        assert!(b.is_mixed_filament(mixed));
        assert_eq!(app.settings.profiles.filament, mixed);
        for key in ["filament_colour", "filament_multi_colour"] {
            assert_eq!(&b.project_config.strings(key).unwrap()[2..mixed], &expected);
        }
        for command in ["undo", "redo"] {
            app.editor.command(command).unwrap();
            let obj = &app.editor.scene.model.objects[0];
            assert_eq!(obj.config.int("extruder"), Some(mixed as i32 + 1));
            assert_eq!(obj.layer_config_ranges.iter().next().unwrap().1.int("extruder"), Some(mixed as i32 + 1));
        }
    }
    #[test]
    fn first_conversion_can_be_cancelled_without_changing_the_plate() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let ctx = Context::default();
        app.begin_import(vec![fixture("external.gltf")], false, true);
        assert!(matches!(app.files.import, Some(Prompt::Computing(_))));
        key(&mut app, &ctx, Key::Escape);
        assert!(app.files.import.is_none());
        assert!(app.editor.scene.model.objects.is_empty());
        assert!(app.message.is_empty(), "{}", app.message);
        app.begin_import(vec![fixture("vertices.obj")], false, true);
        wait_for_colors(&mut app);
        let Some(Prompt::Colors(paint)) = &app.files.import else { panic!() };
        assert_eq!(paint.model.objects.len(), 1);
        assert!(paint.sources[0].vertex);
    }

    fn wait_for_colors(app: &mut App) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let ctx = Context::default();
        while matches!(app.files.import, Some(Prompt::Computing(_))) {
            assert!(std::time::Instant::now() < deadline, "timed out computing texture colors");
            let _ = ctx.run(RawInput::default(), |ctx| app.import_dialog(ctx, None));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn cancelling_recompute_keeps_the_applied_colors_and_mapping() {
        let mut paint = Batch::new(vec![fixture("external.gltf")], false, true).unwrap().decode().unwrap();
        let ctx = Context::default();
        paint.rematch(&[], true);
        paint.slots.fill(1);
        let previous = paint.colors.clone();
        let applied = paint.count;
        paint.count = 16;
        paint.smooth = 10;
        paint.recompute(&ctx, false).unwrap();
        paint.cancel_recompute();
        assert_eq!(paint.count, applied);
        assert_eq!(paint.smooth, 5);
        assert_eq!(paint.colors, previous);
        assert!(paint.slots.iter().all(|s| *s == 1));
        assert!(paint.computation.is_none());
        paint.smooth = 0;
        paint.recompute(&ctx, true).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !paint.receive_colors(&[]).unwrap() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (expected, assignments) = texture_import::convert(&paint.sources, &paint.model, 0, 0).unwrap();
        assert_eq!(paint.colors, expected);
        assert_eq!(paint.applied_smooth, 0);
        assert_eq!(paint.assignments[0].labels, assignments[0].labels);
        assert!(paint.computation.is_none());
    }

    #[test]
    fn pending_color_count_does_not_confirm_old_assignments() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let ctx = Context::default();
        drop_file(&mut app, &ctx, fixture("external.gltf"));
        let Some(Prompt::Colors(paint)) = &mut app.files.import else { panic!() };
        let original = paint.count;
        paint.count = if original == 8 { 16 } else { 8 };
        key(&mut app, &ctx, Key::Enter);
        assert!(app.editor.scene.model.objects.is_empty(), "confirmed the old palette");
        let Some(Prompt::Colors(paint)) = &mut app.files.import else { panic!() };
        paint.count = original;
        assert_eq!(paint.smooth, 5);
        paint.smooth = 0;
        key(&mut app, &ctx, Key::Enter);
        assert!(app.editor.scene.model.objects.is_empty(), "confirmed stale smoothing");
        let Some(Prompt::Colors(paint)) = &mut app.files.import else { panic!() };
        paint.smooth = 5;
        key(&mut app, &ctx, Key::Enter);
        assert_eq!(app.editor.scene.model.objects.len(), 1);
    }
    #[test]
    fn sphere_dialog_adds_filaments_when_nearest_colors_are_poor_matches() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        app.editor.scene.config.insert("filament_colour", Value::Strings(vec!["#FF0000".into(), "#0000FF".into()]));
        app.load(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../oracle/texture/fixtures/two_color_sphere/test_two_color_sphere.obj"),
        );
        wait_for_colors(&mut app);
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| app.import_dialog(ctx, None));
        let Some(Prompt::Colors(paint)) = &app.files.import else { panic!() };
        assert_eq!(paint.slots, [0, 0]);
        key(&mut app, &ctx, Key::Enter);
        assert_eq!(app.editor.scene.config.strings("filament_colour").unwrap().len(), 4);
        assert_eq!(app.editor.scene.model.objects.len(), 1);
    }
    // tests/libslic3r/test_texture_import.cpp, including the external JPEG.
    #[test]
    fn two_color_texture_fixtures() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/texture/fixtures");
        for name in [
            "two_color_jpeg.glb",
            "two_color_png.glb",
            "two_color_sphere/test_two_color_sphere.obj",
            "two_color_sphere/test_two_color_sphere_textured.obj",
        ] {
            let root = tempfile::tempdir().unwrap();
            let mut app = App::new(root.path());
            app.editor.scene.config.insert("filament_colour", Value::Strings(vec!["#FF0000".into(), "#0000FF".into()]));
            app.load(&dir.join(name));
            wait_for_colors(&mut app);
            let Some(Prompt::Colors(paint)) = app.files.import.take() else { panic!("{name} {}", app.message) };
            assert!(paint.colors.iter().any(|c| c[0] > c[2]), "{name}");
            assert!(paint.colors.iter().any(|c| c[2] > c[0]), "{name}");
            assert!(paint.slots.contains(&1) && paint.slots.contains(&2), "{name}");
            app.finish_import(*paint, true).unwrap();
            let v = &app.editor.scene.model.objects[0].volumes[0];
            assert!(!v.mesh.indices().is_empty());
            for code in ["4", "8"] {
                assert!(
                    (0..v.mesh.indices().len()).any(|i| v.mmu_segmentation_facets.get_triangle_as_string(i) == code),
                    "{name}"
                );
            }
        }
    }
    #[test]
    fn mixed_import_is_atomic() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        app.begin_import(vec![fixture("vertices.drc"), fixture("missing.stl")], false, true);
        assert!(!app.message.is_empty());
        assert!(app.editor.scene.model.objects.is_empty());
        app.begin_import(vec![fixture("vertices.drc"), fixture("compound.svg")], false, true);
        assert_eq!(app.editor.scene.model.objects.len(), 2, "{}", app.message);
        app.editor.command("undo").unwrap();
        assert!(app.editor.scene.model.objects.is_empty());
    }
}
