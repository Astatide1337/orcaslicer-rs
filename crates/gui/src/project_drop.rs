//! `open_3mf_file` and `determine_load_type`: whether a 3MF file replaces the project or only adds its objects.
use crate::{App, controls, files::Next, look};
use eframe::egui::*;
use std::path::{Path, PathBuf};

/// `ProjectDropDialog`
pub struct Choice {
    path: PathBuf,
    geometry: bool,
    /// The question about the present project is already answered.
    settled: bool,
    /// The other projects and models that came with the file.
    rest: (Vec<PathBuf>, Vec<PathBuf>),
}

impl App {
    /// A 3MF file that was dropped or imported.
    pub(crate) fn open_3mf(&mut self, path: PathBuf, rest: (Vec<PathBuf>, Vec<PathBuf>), ctx: &Context) {
        let ask = match self.desktop.text("project_load_behaviour") {
            "load_all" => Some(false),
            "load_geometry_only" => Some(true),
            "always_ask" => None,
            _ if self.editor.scene.model.objects.is_empty() => Some(false),
            _ => None,
        };
        match ask {
            Some(geometry) => self.take_3mf(Choice { path, geometry, settled: false, rest }, ctx),
            None => self.files.choice = Some(Choice { path, geometry: true, settled: false, rest }),
        }
    }
    /// A project from the menu or the list of recent ones, once the present one may go.
    pub(crate) fn open_project(&mut self, path: PathBuf) {
        if self.desktop.text("project_load_behaviour") == "always_ask" {
            self.files.choice = Some(Choice { path, geometry: true, settled: true, rest: Default::default() });
        } else if self.desktop.text("project_load_behaviour") == "load_geometry_only"
            && !path.to_string_lossy().to_ascii_lowercase().ends_with(".gcode.3mf")
        {
            self.open_geometry(&path);
        } else {
            self.load(&path);
        }
    }
    /// `Plater::load_project` with only the objects of the file, which take the place of the present ones.
    fn open_geometry(&mut self, path: &Path) {
        if self.reset_project() && self.load_3mf(path, true) {
            self.files.project = Some(path.into());
            self.desktop.remember(&crate::files::absolute(path).unwrap_or_else(|_| path.into()));
        }
    }
    /// Loads a project with its settings, whatever the preference says.
    pub(crate) fn load_all(&mut self, path: &Path) {
        if path.to_string_lossy().to_ascii_lowercase().ends_with(".gcode.3mf") {
            self.load(path);
        } else {
            self.load_3mf(path, false);
        }
    }
    fn take_3mf(&mut self, choice: Choice, ctx: &Context) {
        let Choice { path, geometry, settled, rest: (mut projects, models) } = choice;
        if settled && geometry {
            self.open_geometry(&path);
        } else if settled {
            self.load_3mf(&path, false);
        } else if geometry {
            projects.insert(0, path);
            self.import_rest(projects, models);
        } else {
            self.request(Next::Project { first: path, projects, models }, ctx);
        }
    }
    /// Adds the objects of projects and models to the present one.
    pub(crate) fn import_rest(&mut self, projects: Vec<PathBuf>, models: Vec<PathBuf>) {
        if !projects.is_empty() {
            self.begin_import(projects, false, true);
        }
        // Plater still attempts the meshes if loading the extra projects failed.
        if !models.is_empty() {
            let project_error = std::mem::take(&mut self.message);
            self.begin_import(models, false, true);
            if !project_error.is_empty() {
                self.message = [project_error, std::mem::take(&mut self.message)].join("\n").trim_end().into();
            }
        }
    }
    pub(crate) fn drop_dialog(&mut self, mut choice: Choice, ctx: &Context) {
        let modal = controls::Modal::new(Id::new("drop project")).show(ctx, |ui| {
            controls::title(ui, self.tr("Drop project file"));
            ui.set_width(300.);
            ui.add_space(-5.);
            ui.spacing_mut().item_spacing.y = 11.;
            ui.label(self.tr("Please select an action"));
            let name = choice.path.file_name().unwrap_or_default().to_string_lossy();
            ui.add(Label::new(RichText::new(name).font(look::bold(ui, look::TEXT))).wrap());
            ui.add_space(5.);
            ui.spacing_mut().item_spacing.y = 12.;
            for (geometry, text) in [(false, "Open as project"), (true, "Import geometry only")] {
                controls::radio_value(ui, &mut choice.geometry, geometry, self.tr(text));
            }
            ui.add_space(5.);
            controls::answers(ui, |ui| {
                let ok = controls::main(ui, true, self.tr("OK")).clicked();
                let cancel = controls::other(ui, true, self.tr("Cancel")).clicked();
                ok.then_some(true).or(cancel.then_some(false))
            })
        });
        match modal.inner.or(modal.should_close().then_some(false)) {
            Some(true) => {
                let action = if choice.geometry { "2" } else { "1" };
                self.desktop.config.settings["app"]["import_project_action"] = action.into();
                self.desktop.dirty = true;
                self.home = false;
                self.take_3mf(choice, ctx);
            }
            // The files that came with it are still added.
            Some(false) => self.import_rest(choice.rest.0, choice.rest.1),
            None => self.files.choice = Some(choice),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_project_over_objects_asks_what_to_take() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        let file = temp.path().join("a.3mf");
        app.load(cube);
        app.write_file("save_project_as", &file)?;
        let ctx = Context::default();
        app.import_paths(vec![file.clone(), cube.into()], &ctx);
        let choice = app.files.choice.take().expect("a question about the project");
        assert!(choice.geometry);
        app.take_3mf(choice, &ctx);
        assert_eq!(app.editor.scene.model.objects.len(), 3, "{}", app.message);
        // The saved project is not touched by what was added to it.
        assert!(app.dirty());
        for (setting, objects) in [("load_geometry_only", 4), ("load_all", 1)] {
            app.desktop.config.settings["app"]["project_load_behaviour"] = setting.into();
            app.desktop.config.settings["app"]["save_project_choise"] = "no".into();
            app.import_paths(vec![file.clone()], &ctx);
            assert!(app.files.choice.is_none());
            assert_eq!(app.editor.scene.model.objects.len(), objects, "{setting} {}", app.message);
        }
        app.desktop.config.settings["app"]["project_load_behaviour"] = "always_ask".into();
        app.load(cube);
        assert_eq!(app.editor.scene.model.objects.len(), 2);
        app.request(Next::Open(file.clone()), &ctx);
        let choice = app.files.choice.take().expect("a question about the project");
        assert!(choice.settled && choice.geometry);
        // The objects of an opened file take the place of the present ones.
        app.take_3mf(choice, &ctx);
        assert_eq!(app.editor.scene.model.objects.len(), 1, "{}", app.message);
        assert_eq!(app.files.project, Some(file));
        Ok(())
    }
}
