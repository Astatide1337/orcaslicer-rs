//! Project identity, open/save prompts, recent projects and atomic exports.
use crate::{
    App, dialog, job, mesh_export,
    release_dialogs::{MESSAGE_TEXT_INSET, dialog_footer, message_dialog, message_text},
    scene::{Editor, Scene},
};
use eframe::egui::*;
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub enum Next {
    Close,
    New,
    Calibration(Box<orca_calibration::Project>),
    /// A new project for the scene benchmark.
    Benchmark,
    Open(PathBuf),
    /// One save decision covers the entire drop. Only the first 3MF supplies settings.
    OpenBatch {
        first: PathBuf,
        projects: Vec<PathBuf>,
        models: Vec<PathBuf>,
    },
}
#[derive(Default)]
pub struct Files {
    pub project: Option<PathBuf>,
    saved: (u64, u64),
    saved_config: Option<orca_config::DynamicConfig>,
    pending: Option<Next>,
    pub import: Option<crate::import::Prompt>,
    /// Files that wait until the questions about others are answered.
    pub next_imports: std::collections::VecDeque<(Vec<PathBuf>, bool, bool)>,
    pub colors: crate::import::Queue,
    pub notices: std::collections::VecDeque<crate::project_load::Notice>,
    pub start_pending: Vec<String>,
    multi: Option<Vec<PathBuf>>,
    closing: bool,
    remember_choice: bool,
}
impl Files {
    pub fn modal(&self) -> bool {
        self.pending.is_some() || self.multi.is_some() || self.import.is_some() || !self.notices.is_empty()
    }
}
pub fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = NamedTempFile::new_in(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))
        .map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
pub(super) fn is_gcode(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gcode") || ext.eq_ignore_ascii_case("g"))
}
pub(super) fn accepted_path(path: &Path) -> bool {
    is_gcode(path)
        || path.extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("zip") || (!ext.eq_ignore_ascii_case("xml") && crate::import::model_file(path))
        })
}
fn project_path(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("3mf"))
}
/// The full path without links, written as other programs write it.
pub(crate) fn absolute(path: &Path) -> std::io::Result<PathBuf> {
    let full = path.canonicalize()?;
    // Windows answers with \\?\C:\..., which the original and the shell do not understand.
    match full.to_str().and_then(|p| p.strip_prefix(r"\\?\")).filter(|p| p.as_bytes().get(1) == Some(&b':')) {
        Some(plain) if cfg!(windows) => Ok(plain.into()),
        _ => Ok(full),
    }
}
impl App {
    pub fn remember_project(&mut self, path: &Path) {
        self.files.project = Some(path.into());
        self.mark_saved();
        self.pages.covers.remove(&absolute(path).unwrap_or_else(|_| path.into()));
        self.desktop.remember(&absolute(path).unwrap_or_else(|_| path.into()));
    }
    fn mark_saved(&mut self) {
        self.files.saved = self.editor.saved_state();
        self.files.saved_config = Some(self.editor.scene.config.clone());
    }
    pub fn dirty(&self) -> bool {
        let current = &self.editor.scene.config;
        (self.files.saved != self.editor.saved_state()
            || self.files.saved_config.as_ref().is_some_and(|saved| {
                // diff() alone skips keys present on just one side.
                saved.len() != current.len()
                    || saved
                        .iter()
                        .zip(current.iter())
                        .any(|((k, a), (key, b))| k != key || !a.equals(b).unwrap_or(false))
            }))
            && (!self.editor.scene.model.objects.is_empty()
                || self.files.project.is_some()
                || self.editor.scene.cad.is_some())
    }
    pub fn request(&mut self, next: Next, ctx: &Context) {
        if self.dirty() {
            match self.desktop.text("save_project_choise") {
                "yes" => match self.save_file("save_project") {
                    Ok(true) => self.proceed(next, ctx),
                    Ok(false) => (),
                    Err(e) => self.message = e,
                },
                "no" => self.proceed(next, ctx),
                _ => self.files.pending = Some(next),
            }
        } else {
            self.proceed(next, ctx);
        }
    }
    fn proceed(&mut self, next: Next, ctx: &Context) {
        match next {
            Next::Close => {
                self.plugins.event("ProjectClosed", "");
                self.desktop.finish_close();
                self.files.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Next::Open(ref path) => self.load(path),
            Next::OpenBatch { first, projects, models } => {
                self.load(&first);
                // Keep a failed open visible and never append to the previous project.
                if !self.message.is_empty() {
                    return;
                }
                if self.preview.external() {
                    self.message = self.tr("Unable to add models in preview mode");
                    return;
                }
                if !projects.is_empty() {
                    self.begin_import(projects, false, true);
                }
                // Plater still attempts the meshes if loading the extra projects failed.
                if !models.is_empty() {
                    let project_error = std::mem::take(&mut self.message);
                    self.begin_import(models, false, true);
                    if !project_error.is_empty() {
                        if self.message.is_empty() {
                            self.message = project_error;
                        } else {
                            self.message = format!("{project_error}\n{}", self.message);
                        }
                    }
                }
            }
            Next::New | Next::Benchmark | Next::Calibration(_) => {
                self.plugins.event("NewProject", "");
                let mut scene = Scene::default();
                if let Some(b) = &mut self.settings.bundle {
                    b.reset_project_embedded_presets();
                    if let Ok(c) = b.full_config_secure() {
                        scene.config = c;
                        crate::nozzles::seed(&mut scene.config);
                        scene.artwork = crate::settings::artwork(&self.root, b, &scene.config);
                        if let Err(e) = scene.apply_bed().and_then(|_| scene.default_towers(0, true)) {
                            self.message = e;
                            return;
                        }
                    }
                }
                let revision = self.editor.revision + 1;
                self.desktop.clear_backup();
                self.editor = Editor::default();
                self.design.reset_body_view();
                self.editor.scene = scene;
                self.editor.revision = revision;
                self.files.project = None;
                self.publish = Default::default();
                self.mark_saved();
                self.output = None;
                self.preview.leave_file();
                self.home = false;
                self.fit = Some(crate::camera::Fit::Bed);
                match next {
                    Next::Benchmark => self.load_benchmark(ctx),
                    Next::Calibration(project) => {
                        if let Err(error) = self.install_calibration(*project) {
                            self.message = error;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    /// OrcaSlicer.cpp selects the viewer only for an all-.gcode command line.
    /// GUI_App opens its first file, or passes the whole regular batch to Plater.
    pub(super) fn open_inputs(&mut self, inputs: &[String], ctx: &Context) {
        let Some(first) = inputs.first() else { return };
        if (inputs.len() == 1 && crate::is_link(first))
            || inputs.iter().all(|s| Path::new(s).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gcode")))
        {
            self.load(Path::new(first));
            return;
        }
        let paths = inputs.iter().map(PathBuf::from).filter(|p| accepted_path(p)).collect();
        self.import_paths(paths, ctx);
    }
    pub fn file_input(&mut self, ctx: &Context) {
        if self.calibration.is_some() {
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.files.closing {
            if self.dirty() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.files.pending = Some(Next::Close);
            } else {
                self.desktop.finish_close();
            }
        }
        let paths: Vec<_> = ctx.input(|i| {
            i.raw.dropped_files.iter().filter_map(|f| f.path.as_ref()).filter(|p| accepted_path(p)).cloned().collect()
        });
        if !paths.is_empty() && !self.files.modal() {
            self.import_paths(paths, ctx);
        }
    }
    pub fn import_paths(&mut self, mut paths: Vec<PathBuf>, ctx: &Context) {
        if self.preview.external_name().is_some()
            && !paths.is_empty()
            && paths.iter().all(|p| !project_path(p) && !is_gcode(p))
        {
            self.message = self.tr("Unable to add models in preview mode");
            return;
        }
        if paths.len() == 1 {
            let path = paths.pop().unwrap();
            if project_path(&path) && !path.to_string_lossy().to_ascii_lowercase().ends_with(".gcode.3mf") {
                self.request(Next::Open(path), ctx);
            } else {
                self.load(&path);
            }
        } else if !paths.is_empty() {
            let gcode = paths.iter().filter(|path| is_gcode(path)).count();
            if gcode != 0 {
                self.message = self.tr(if gcode == paths.len() {
                    "Only one G-code file can be opened at a time."
                } else {
                    "G-code files and models cannot be loaded together!"
                });
                return;
            }
            // Plater::load_files sorts by filename before separating file types.
            paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
            let (projects, models): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| project_path(p));
            let mut projects = projects.into_iter();
            if let Some(first) = projects.next() {
                self.request(Next::OpenBatch { first, projects: projects.collect(), models }, ctx);
            } else {
                self.files.multi = Some(models);
            }
        }
    }
    /// The project's name, or that of its first object.
    pub fn project_stem(&self) -> String {
        let stem = |p: &Path| Some(p.file_stem()?.to_str()?.to_owned());
        let object = || stem(Path::new(&self.editor.scene.model.objects.first()?.name));
        self.files.project.as_deref().and_then(stem).or_else(object).unwrap_or_else(|| "Untitled".into())
    }
    /// The name of a print job: that of the project, or the objects on the plate.
    pub fn job_name(&self, plate: usize) -> String {
        if self.files.project.is_some() {
            return self.project_stem();
        }
        let s = &self.editor.scene;
        let on_plate: std::collections::BTreeSet<_> =
            s.plates.plates.get(plate).into_iter().flat_map(|p| p.instances()).map(|i| i.0).collect();
        let names: Vec<_> = on_plate.iter().filter_map(|&i| Some(s.model.objects.get(i)?.name.as_str())).collect();
        let name = names.join(" + ");
        match name.char_indices().nth(97) {
            _ if name.is_empty() => "Untitled".into(),
            Some((at, _)) if name.len() > 100 => format!("{}...", &name[..at]),
            _ => name,
        }
    }
    pub fn save_file(&mut self, id: &str) -> Result<bool, String> {
        if matches!(id, "save_project" | "save_project_as")
            && self.editor.scene.model.objects.is_empty()
            && let Some(cad) = &self.editor.scene.cad
        {
            let Some(path) = dialog::save("Design.bin", "bin")? else { return Ok(false) };
            replace(&path, cad)?;
            self.mark_saved();
            return Ok(true);
        }
        let ext = match id {
            "export_stl" => "stl",
            "export_drc" => "drc",
            "export_config" => "json",
            "export_toolpaths" => "obj",
            "export_gcode" | "export_toolbar_gcode" => "gcode",
            "export_sliced_file" | "export_all_archive" => "gcode.3mf",
            _ => "3mf",
        };
        let current = self.files.project.clone();
        let path = if let Some(p) = current.filter(|_| id == "save_project") {
            p
        } else {
            let stem = self.project_stem();
            let suggested = format!("{stem}.{ext}");
            let suggested = if matches!(
                id,
                "export_gcode" | "export_toolbar_gcode" | "export_sliced_file" | "export_all_archive"
            ) {
                orca_i18n::fold_utf8_to_ascii(&suggested, false)
            } else {
                suggested
            };
            // Exports go where the last one went. A folder on a drive that is gone is not offered.
            let last = Path::new(self.desktop.text("last_export_path"));
            let suggested = if id.starts_with("export_") && last.is_dir() {
                last.join(&suggested).to_string_lossy().into_owned()
            } else {
                suggested
            };
            let Some(path) = dialog::save(&suggested, ext)? else { return Ok(false) };
            path
        };
        self.write_file(id, &path)?;
        if id.starts_with("export_") {
            if let Some(folder) = path.parent() {
                self.desktop.config.settings["app"]["last_export_path"] = folder.to_string_lossy().into();
            }
            self.notices.exported(&path);
        } else {
            self.message = format!("Saved {}", path.display());
        }
        Ok(true)
    }
    pub fn write_file(&mut self, id: &str, path: &Path) -> Result<(), String> {
        match id {
            "export_gcode" | "export_toolbar_gcode" | "export_sliced_file" | "export_all_archive" => {
                if !self.enabled(id) {
                    return Err("Slice again before export".into());
                }
                let config = &self.editor.scene.config;
                let mut process = |tmp: &Path| self.plugins.process(tmp, path, config);
                let pipeline = config
                    .strings("slicing_pipeline_plugin")
                    .is_some_and(|names| names.iter().any(|name| !name.is_empty()));
                self.output.as_ref().unwrap().1.export(
                    path,
                    match id {
                        "export_all_archive" => job::Export::All,
                        "export_sliced_file" => job::Export::Plate,
                        _ => job::Export::Gcode,
                    },
                    self.editor.scene.current,
                    if pipeline { Some(&mut process) } else { None },
                )?;
            }
            "export_stl" | "export_drc" => {
                if let Some(e) = mesh_export::write_one(&self.editor.scene.model, path, self.drc_bits())? {
                    self.notices.error(e.into());
                }
            }
            "export_toolpaths" => {
                if !self.enabled(id) {
                    return Err("Slice again before export".into());
                }
                self.preview.export_obj(path)?;
            }
            "export_generic_3mf" => {
                let bytes = self.editor.scene.project_snapshot_with_strategy(
                    true,
                    self.settings.bundle.as_ref(),
                    orca_project::SaveStrategy::SILENCE,
                )?;
                replace(path, &bytes)?;
            }
            "export_project" => {
                replace(path, &self.editor.scene.project_snapshot(true, self.settings.bundle.as_ref())?)?
            }
            "export_config" => {
                let mut c = self.editor.scene.config.clone();
                for key in [
                    "print_host",
                    "print_host_webui",
                    "printhost_apikey",
                    "printhost_cafile",
                    "printhost_user",
                    "printhost_password",
                    "printhost_port",
                ] {
                    c.remove(key);
                }
                let json = c.to_json("project_settings", "project", "02.08.01.55").map_err(|e| e.to_string())?;
                replace(path, json.as_bytes())?;
            }
            "save_project" | "save_project_as" => {
                self.plugins.event("ProjectBeforeSave", &path.to_string_lossy());
                replace(path, &self.editor.scene.project_snapshot(true, self.settings.bundle.as_ref())?)?;
                self.plugins.event("ProjectAfterSave", &path.to_string_lossy());
                self.remember_project(path);
                self.desktop.saved();
                self.desktop.save().map_err(|e| e.to_string())?;
            }
            _ => return Err("Unknown file action".into()),
        }
        Ok(())
    }
    pub fn import_items(&mut self, ui: &mut Ui) {
        self.menu_action(ui, "import_model", "Import 3MF/STL/STEP/SVG/OBJ/AMF", "menu_import", true);
        if self.menu_item(ui, "Import ZIP Archive...", "", "menu_import", self.enabled("import_zip")) {
            self.action("import_zip", ui.ctx());
        }
        if self.menu_item(ui, "Import Configs...", "", "menu_import", self.settings.bundle.is_some()) {
            self.import_configs();
        }
    }
    pub fn export_items(&mut self, ui: &mut Ui) {
        for (id, label, icon) in [
            ("export_stl", "Export all objects as one STL", "menu_export_stl"),
            ("stl", "Export all objects as STLs", "menu_export_stl"),
            ("export_drc", "Export all objects as one DRC", "menu_export_stl"),
            ("drc", "Export all objects as DRCs", "menu_export_stl"),
            ("export_generic_3mf", "Export Generic 3MF", "menu_export_sliced_file"),
            ("export_sliced_file", "Export plate sliced file", "menu_export_sliced_file"),
            ("export_all_archive", "Export all plate sliced file", "menu_export_sliced_file"),
            ("export_gcode", "Export G-code", "menu_export_gcode"),
            ("export_toolpaths", "Export toolpaths as OBJ", "menu_export_toolpaths"),
        ] {
            let each = matches!(id, "stl" | "drc");
            let enabled = self.enabled(if each { "export_stl" } else { id });
            let chord = if id == "export_sliced_file" { crate::frame::menu_shortcut(id) } else { String::new() };
            let label = format!("{}...", self.tr(label));
            if self.menu_row(ui, &label, &chord, icon, enabled).clicked() {
                ui.close();
                if each {
                    self.export_each(id);
                } else if let Err(e) = self.save_file(id) {
                    self.message = e;
                }
            }
        }
        if self.menu_item(ui, "Export Preset Bundle...", "", "menu_export_config", self.settings.bundle.is_some()) {
            self.export_bundle();
        }
        if self.menu_item(ui, "Export Config", "", "menu_export_config", self.enabled("export_config"))
            && let Err(e) = self.save_file("export_config")
        {
            self.message = e;
        }
    }
    pub fn file_dialogs(&mut self, ctx: &Context, rs: Option<&eframe::egui_wgpu::RenderState>) {
        if let Some(mut notice) = self.files.notices.pop_front() {
            if !notice.preference.is_some_and(|(key, _)| self.desktop.flag(key)) && !notice.show(self, ctx) {
                self.files.notices.push_front(notice);
            } else {
                ctx.request_repaint();
            }
        } else if self.settings.preset_load.is_some() {
            self.preset_load_dialog(ctx);
            if self.settings.preset_load.is_none() && !self.files.start_pending.is_empty() {
                let inputs = std::mem::take(&mut self.files.start_pending);
                self.open_startup_files(&inputs, ctx);
                ctx.request_repaint();
            }
        } else if let Some(next) = self.files.pending.take() {
            let title = format!("OrcaSlicer - {}", self.tr("Save"));
            let buttons = [self.tr("Yes"), self.tr("No"), self.tr("Cancel")];
            let logo = self.icon("OrcaSlicer");
            let message = self.tr("The current project has unsaved changes. Would you like to save before continuing?");
            let remember = self.tr("Remember my choice.");
            let response = message_dialog(ctx, "save changes", 730.).show(ctx, |ui| {
                let line = ui.painter().layout_no_wrap(
                    message.clone(),
                    FontId::proportional(crate::look::TEXT),
                    ui.visuals().text_color(),
                );
                let width = (line.size().x + MESSAGE_TEXT_INSET + 10.).min(ctx.content_rect().width() - 24.);
                ui.set_width(width);
                message_text(ui, &title, &message, logo);
                dialog_footer(ui, &buttons.each_ref().map(|label| (label.as_str(), true)), 0, |ui| {
                    ui.add_space(MESSAGE_TEXT_INSET);
                    crate::controls::tick(ui, &mut self.files.remember_choice, remember);
                })
            });
            let choice = response.inner;
            let closed = response.should_close();
            if choice.is_some() || closed {
                let remember = std::mem::take(&mut self.files.remember_choice);
                if remember && let Some(answer @ (0 | 1)) = choice {
                    self.desktop.config.settings["app"]["save_project_choise"] =
                        if answer == 0 { "yes" } else { "no" }.into();
                    self.desktop.dirty = true;
                }
            }
            match choice {
                Some(0) => match self.save_file("save_project") {
                    Ok(true) => self.proceed(next, ctx),
                    Ok(false) => {}
                    Err(e) => self.message = e,
                },
                Some(1) => self.proceed(next, ctx),
                None if !closed => self.files.pending = Some(next),
                _ => {}
            }
        } else if let Some(paths) = self.files.multi.take() {
            self.begin_multiple_import(paths);
            ctx.request_repaint();
        } else {
            self.import_dialog(ctx, rs);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cube() -> PathBuf {
        ["..", "..", "oracle", "export", "cases", "s3913_29", "20mm_cube.obj"].iter().collect()
    }
    #[test]
    fn startup_keeps_the_first_project_and_appends_the_other_files() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        let first = temp.path().join("a.3mf");
        let last = temp.path().join("z.3mf");
        app.load(&cube());
        app.write_file("save_project_as", &first)?;
        let original = std::fs::read(&first).unwrap();
        std::fs::write(&last, &original).unwrap();
        let args = [last.clone(), cube(), first.clone(), "notes.txt".into()].map(|p| p.display().to_string());
        app.open_inputs(&args, &Context::default());
        assert_eq!(app.files.project.as_ref(), Some(&first));
        assert_eq!(app.editor.scene.model.objects.len(), 3, "{}", app.message);
        assert!(app.save_file("save_project")?);
        let saved = orca_project::read_archive(&first, orca_project::LoadStrategy::LOAD_MODEL).unwrap();
        assert_eq!(saved.model.objects.len(), 3);
        assert_eq!(std::fs::read(last).unwrap(), original);
        Ok(())
    }

    #[test]
    fn startup_distinguishes_viewer_from_mixed_input() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let ctx = Context::default();
        let path = "../gcode-viewer/tests/small.gcode".to_string();
        app.open_inputs(&[path.clone(), cube().display().to_string()], &ctx);
        assert_eq!(app.message, "G-code files and models cannot be loaded together!");
        assert!(!app.preview.external());
        assert!(app.editor.scene.model.objects.is_empty());
        app.open_inputs(&[path, "missing.GCODE".into()], &ctx);
        assert_eq!(app.preview.external_name().as_deref(), Some("small.gcode"));
        assert!(app.message.is_empty());
    }

    #[test]
    fn mixed_drop_opens_the_first_sorted_project_and_imports_the_rest_as_models() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        let first = temp.path().join("a.3mf");
        let second = temp.path().join("z.3mf");
        app.load(&cube());
        app.editor.scene.model.objects[0].name = "First".into();
        app.write_file("save_project_as", &first)?;
        app.editor.scene.model.objects[0].name = "Second".into();
        app.write_file("save_project_as", &second)?;
        let ctx = Context::default();
        app.import_paths(vec![second.clone(), cube(), first.clone()], &ctx);
        assert_eq!(app.files.project.as_ref(), Some(&first), "{}", app.message);
        let names: Vec<_> = app.editor.scene.model.objects.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["First", "Second", "20mm_cube.obj"], "{}", app.message);
        assert!(app.dirty());
        app.import_paths(vec![second, first], &ctx);
        assert!(app.files.pending.is_some());
        assert_eq!(app.editor.scene.model.objects.len(), 3);
        let pending = app.files.pending.take().unwrap();
        app.proceed(pending, &ctx);
        assert_eq!(app.editor.scene.model.objects.len(), 2);
        Ok(())
    }

    #[test]
    fn mixed_drop_rejects_gcode_and_does_not_append_after_a_failed_open() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let ctx = Context::default();
        app.import_paths(vec![cube(), "toolpath.G".into()], &ctx);
        assert_eq!(app.message, "G-code files and models cannot be loaded together!");
        app.import_paths(vec!["one.g".into(), "two.gcode".into()], &ctx);
        assert_eq!(app.message, "Only one G-code file can be opened at a time.");
        app.import_paths(vec![cube(), temp.path().join("missing.3mf")], &ctx);
        assert!(app.message.contains("missing.3mf"));
        assert!(app.editor.scene.model.objects.is_empty());
        assert!(!app.files.modal());
    }

    #[test]
    fn broken_additional_project_does_not_suppress_the_mesh() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        let first = temp.path().join("a.3mf");
        app.load(&cube());
        app.write_file("save_project_as", &first)?;
        app.import_paths(vec![first, temp.path().join("z.3mf"), cube()], &Context::default());
        assert_eq!(app.editor.scene.model.objects.len(), 2);
        assert!(app.message.contains("z.3mf"), "{}", app.message);
        assert!(app.dirty());
        Ok(())
    }

    #[test]
    fn sliced_archive_first_reports_why_mesh_was_not_added() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let file = temp.path().join("a.gcode.3mf");
        let mut archive = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
        archive.start_file("Metadata/plate_1.gcode", zip::write::SimpleFileOptions::default()).unwrap();
        archive.write_all(include_bytes!("../../gcode-viewer/tests/small.gcode")).unwrap();
        archive.finish().unwrap();
        app.import_paths(vec![cube(), file], &Context::default());
        assert!(app.preview.external(), "{}", app.message);
        assert_eq!(app.message, "Unable to add models in preview mode");
    }

    #[test]
    fn dropped_g_opens_preview_and_blocks_mesh_import() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let path = temp.path().join("test.G");
        std::fs::copy("../gcode-viewer/tests/small.gcode", &path).unwrap();
        let mut input = RawInput::default();
        for path in [path, temp.path().join("notes.txt")] {
            input.dropped_files.push(DroppedFile { path: Some(path), ..Default::default() });
        }
        let ctx = Context::default();
        let _ = ctx.run(input, |ctx| app.file_input(ctx));
        assert!(app.preview.external(), "{}", app.message);
        for active in [true, false] {
            app.preview.active = active;
            app.message.clear();
            app.import_paths(vec![cube()], &ctx);
            assert_eq!(app.message, "Unable to add models in preview mode");
        }
        assert!(app.editor.scene.model.objects.is_empty());
    }

    #[test]
    fn unsupported_purge_mode_is_clean_after_open() -> Result<(), String> {
        use orca_config::{Value, enums::PrimeVolumeMode as Mode};
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        app.load(&cube());
        app.editor.scene.config.set("prime_volume_mode", Value::Enum(Mode::Fast as i32)).unwrap();
        let file = temp.path().join("fast.3mf");
        app.write_file("save_project_as", &file)?;
        let bytes = std::fs::read(&file).unwrap();
        let raw = orca_project::read_archive(
            &file,
            orca_project::LoadStrategy::LOAD_CONFIG | orca_project::LoadStrategy::LOAD_MODEL,
        )
        .unwrap();
        assert_eq!(raw.config.enumeration::<Mode>("prime_volume_mode"), Some(Mode::Fast));
        app.load(&file);
        assert!(app.message.is_empty(), "{}", app.message);
        assert_eq!(app.editor.scene.config.enumeration::<Mode>("prime_volume_mode"), Some(Mode::Default));
        assert_eq!(app.editor.scene.config.get("prime_volume_mode").unwrap().serialize().unwrap(), "Default");
        assert!(!app.dirty(), "normalizing a project on open should not prompt on close");
        assert_eq!(std::fs::read(file).unwrap(), bytes);
        Ok(())
    }

    #[test]
    fn saved_project_has_rendered_plates() -> Result<(), String> {
        use orca_project::{LoadStrategy, Picture, read_archive};
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        app.load(&cube());
        app.load_arrange_options();
        app.editor.command("arrange")?;
        let id = app.editor.scene.model.objects[0].instances[0].id.0;
        let file = temp.path().join("pictures.3mf");
        app.write_file("save_project_as", &file)?;
        let p = read_archive(&file, LoadStrategy::LOAD_MODEL | LoadStrategy::LOAD_CONFIG).unwrap();
        let read = |name: &str| Picture::from_png(&p.parts[&format!("Metadata/{name}.png")]).unwrap();
        for (key, prefix) in orca_project::thumbnails::PICTURES {
            let name = format!("{prefix}_1");
            assert_eq!(p.plates[0].settings[key], format!("Metadata/{name}.png"));
            let pic = read(&name);
            assert_eq!((pic.width, pic.height), (512, 512));
            assert!(pic.pixels.chunks_exact(4).any(|p| p[3] != 0));
            if prefix == "pick" {
                assert!(pic.pixels.chunks_exact(4).filter(|p| p[3] != 0).all(|p| p[..3] == id.to_le_bytes()[..3]));
            }
        }
        assert_eq!(read("plate_1").small(), read("plate_1_small"));
        Ok(())
    }
    #[test]
    fn save_as_overwrite_reopen_and_close() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        app.load(&cube());
        let a = temp.path().join("first.3mf");
        let b = temp.path().join("second.3mf");
        assert!(app.dirty());
        app.write_file("save_project_as", &a)?;
        assert!(!app.dirty());
        app.editor.command("copy")?;
        app.editor.command("paste")?;
        app.request(Next::Close, &Context::default());
        assert!(matches!(app.files.pending, Some(Next::Close)));
        app.files.pending = None;
        assert!(app.save_file("save_project")?);
        app.write_file("save_project_as", &b)?;
        app.editor.command("delete_selected")?;
        app.save_file("save_project")?;
        let mut fresh = App::new(temp.path());
        drop(app);
        assert!(fresh.desktop.start(temp.path(), &[]).unwrap());
        assert_eq!(
            fresh.desktop.recent().into_iter().map(PathBuf::from).collect::<Vec<_>>(),
            [&b, &a].map(|p| absolute(p).unwrap())
        );
        fresh.load(&a);
        assert_eq!(fresh.editor.scene.model.objects.len(), 2);
        assert_eq!(fresh.files.project, Some(a));
        fresh.load(&b);
        assert_eq!(fresh.editor.scene.model.objects.len(), 1);
        assert!(!fresh.dirty());
        Ok(())
    }
    fn close_window(app: &mut App) {
        let mut input = RawInput::default();
        input.viewports.entry(ViewportId::ROOT).or_default().events.push(ViewportEvent::Close);
        let _ = Context::default().run(input, |ctx| app.file_input(ctx));
    }
    fn generated(app: &mut App) {
        app.load(&cube());
        let project = orca_calibration::Project {
            object_plates: vec![],
            model: app.editor.scene.model.clone(),
            settings: app.editor.scene.config.clone(),
            mode: Some(orca_calibration::Mode::PressureTower),
            params: Default::default(),
        };
        app.editor = Editor::default();
        app.request(Next::Calibration(Box::new(project)), &Context::default());
        assert!(app.editor.scene.calibration.is_some(), "{}", app.message);
    }
    #[test]
    fn calibration_prompts_until_saved() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        generated(&mut app);
        assert!(app.dirty());
        assert!(app.enabled("save_project") && app.enabled("save_project_as"));
        close_window(&mut app);
        assert!(matches!(app.files.pending.take(), Some(Next::Close)));
        app.write_file("save_project_as", &temp.path().join("generated.3mf")).unwrap();
        assert!(!app.dirty());
        close_window(&mut app);
        assert!(!app.files.modal());
        app.request(Next::New, &Context::default());
        assert!(!app.files.modal());
        assert!(app.editor.scene.model.objects.is_empty());
    }
    #[test]
    fn edited_calibration_asks_before_new_open_and_close() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        generated(&mut app);
        app.write_file("save_project_as", &temp.path().join("initial.3mf"))?;
        app.editor.scene.selected = [0].into();
        app.editor.command("add_instance")?;
        let ctx = Context::default();
        for next in [Next::New, Next::Open(temp.path().join("other.3mf"))] {
            app.request(next, &ctx);
            assert!(app.files.pending.take().is_some());
        }
        close_window(&mut app);
        assert!(matches!(app.files.pending.take(), Some(Next::Close)));
        assert_eq!(app.editor.scene.model.objects[0].instances.len(), 2);
        // Undo returns to the print as generated.
        app.editor.command("undo")?;
        assert!(!app.dirty());
        // Saved, then edited again.
        app.editor.command("redo")?;
        app.write_file("save_project_as", &temp.path().join("cal.3mf"))?;
        assert!(!app.dirty());
        app.editor.scene.selected = [0].into();
        app.editor.command("add_instance")?;
        app.request(Next::New, &ctx);
        assert!(app.files.modal());
        Ok(())
    }
    #[test]
    fn undo_and_redo_follow_the_saved_state() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        app.load(&cube());
        app.write_file("save_project_as", &temp.path().join("a.3mf"))?;
        app.editor.command("add_instance")?;
        app.editor.command("undo")?;
        assert!(!app.dirty(), "back at the saved state");
        app.editor.command("redo")?;
        assert!(app.dirty(), "redo leaves it");
        // Saved in the middle of the history: both directions ask, the way back does not.
        app.save_file("save_project")?;
        app.editor.command("undo")?;
        assert!(app.dirty());
        app.editor.command("redo")?;
        assert!(!app.dirty());
        // Another branch of the same length is another state.
        app.editor.command("undo")?;
        app.editor.command("add_plate")?;
        assert!(app.dirty());
        app.editor.command("undo")?;
        assert!(app.dirty());
        Ok(())
    }
    #[test]
    fn changes_outside_the_history_stay_unsaved_after_undo() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        app.load(&cube());
        app.write_file("save_project_as", &temp.path().join("a.3mf"))?;
        // A settings change, then a step taken and undone.
        app.editor.configure(|_| Ok(()))?;
        assert!(app.dirty());
        app.editor.command("add_instance")?;
        app.editor.command("undo")?;
        assert!(app.dirty());
        // A step that changes a setting, which undo keeps.
        app.save_file("save_project")?;
        app.editor.edit(|s| {
            s.config
                .set_deserialize(
                    "layer_height",
                    "0.12",
                    &mut orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Enable),
                )
                .map_err(|e| e.to_string())
        })?;
        app.editor.command("undo")?;
        assert_eq!(app.editor.scene.config.float("layer_height"), Some(0.12));
        assert!(app.dirty());
        // Undo restores the tower coordinates, but keeps a changed tower angle.
        app.save_file("save_project")?;
        app.editor.edit(|s| {
            s.config
                .set_deserialize(
                    "wipe_tower_rotation_angle",
                    "17",
                    &mut orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Enable),
                )
                .map_err(|e| e.to_string())
        })?;
        app.editor.command("undo")?;
        assert_eq!(app.editor.scene.config.float("wipe_tower_rotation_angle"), Some(17.));
        assert!(app.dirty());
        // A bare revision change, as when presets are loaded again.
        app.save_file("save_project")?;
        app.editor.revision += 1;
        app.editor.command("add_instance")?;
        let before = app.editor.revision;
        app.editor.command("undo")?;
        assert!(app.editor.revision > before, "caches still see a new revision");
        assert!(app.dirty());
        Ok(())
    }
    #[test]
    fn drop_batch_is_atomic_and_exports_geometry() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let ctx = Context::default();
        app.import_paths(vec![cube(), cube()], &ctx);
        assert!(app.files.multi.is_some());
        assert!(app.editor.load_many(&[cube(), temp.path().join("missing.stl")], true, true).is_err());
        assert!(app.editor.scene.model.objects.is_empty());
        app.editor.load_many(&[cube(), cube()], true, true)?;
        assert_eq!(app.editor.scene.model.objects[0].volumes.len(), 2);
        let stl = temp.path().join("cube.stl");
        app.write_file("export_stl", &stl)?;
        let mesh = orca_mesh::TriangleMesh::read_stl_file(&stl, false).unwrap();
        assert_eq!(mesh.its().indices().len(), orca_project::model_mesh(&app.editor.scene.model).indices().len());
        let config = temp.path().join("settings.json");
        app.editor.scene.config.insert("printhost_apikey", orca_config::Value::String("fixture".into()));
        app.write_file("export_config", &config)?;
        let json: serde_json::Value = serde_json::from_slice(&std::fs::read(config).unwrap()).unwrap();
        assert!(json.get("printhost_apikey").is_none());
        assert!(json.get("layer_height").is_some());
        app.editor.command("undo")?;
        assert!(app.editor.scene.model.objects.is_empty());
        app.editor.load_many(&[cube(), cube()], false, true)?;
        assert_eq!(app.editor.scene.model.objects.len(), 2);
        Ok(())
    }
}
