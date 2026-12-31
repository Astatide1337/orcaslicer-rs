//! `check_and_save_current_preset_changes` and `check_and_keep_current_preset_changes`: what happens to presets with
//! unsaved changes when a project is replaced, the program closes or the setup guide installs others.
use crate::{App, changes::Table, controls::Modal, files::Next, guide::Guide, look, save_preset::Form};
use eframe::egui::*;
use orca_presets::{Kind, Result};

/// What goes on once the question is answered.
pub enum After {
    Project(Next),
    Guide(Box<Guide>),
}
impl After {
    /// The settings stay in use, so that the changes can be kept.
    fn keeps(&self) -> bool {
        !matches!(self, Self::Project(Next::Close | Next::Choose | Next::Open(_) | Next::Project { .. }))
    }
    fn caption(&self) -> &'static str {
        match self {
            Self::Guide(_) => "Configuration package changed",
            Self::Project(Next::Close) => "Closing application",
            Self::Project(_) if self.keeps() => "Creating a new project",
            Self::Project(_) => "Load project",
        }
    }
}
pub struct Question {
    after: After,
    table: Table,
    /// Whether the changes can be saved. Those of a project that was just saved are in it.
    save: bool,
    remember: bool,
    /// The names for presets that cannot be overwritten.
    names: Option<Vec<Form>>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Answer {
    Transfer = 1,
    Discard = 2,
    Save = 3,
}
use Answer::*;
/// The key of the answer that was chosen for good.
const CHOICE: &str = "save_preset_choise";
/// The order of the tabs.
const ORDER: [Kind; 3] = [Kind::Process, Kind::Filament, Kind::Machine];

impl App {
    /// Presets with changes that are not saved.
    pub(crate) fn unsaved_kinds(&self) -> Vec<Kind> {
        let Some(b) = &self.settings.bundle else { return vec![] };
        ORDER.into_iter().filter(|kind| b.collection(*kind).current_is_dirty()).collect()
    }
    /// Asks about unsaved presets before going on. `saved` tells that the project was just saved.
    pub(crate) fn settle(&mut self, after: After, saved: bool, ctx: &Context) {
        let kinds = self.unsaved_kinds();
        let keeps = after.keeps();
        let Some(b) = self.settings.bundle.as_ref().filter(|_| !kinds.is_empty() && (keeps || !saved)) else {
            return self.go_on(after, false, ctx);
        };
        let table = Table::unsaved(b, &kinds, &self.cat);
        let (empty, save) = (table.rows.is_empty(), !saved || matches!(after, After::Guide(_)));
        let question = Question { after, table, save, remember: false, names: None };
        // An answer that was chosen for good also counts where it has no button, except to discard.
        let chosen = match self.desktop.text(CHOICE) {
            _ if empty => Some(Discard),
            _ if matches!(question.after, After::Guide(_)) => None,
            "1" if keeps => Some(Transfer),
            "2" if save => Some(Discard),
            "3" => Some(Save),
            _ => None,
        };
        match chosen {
            Some(answer) => self.answer_presets(question, answer, ctx),
            None => self.files.presets = Some(question),
        }
    }
    fn go_on(&mut self, after: After, keep: bool, ctx: &Context) {
        match after {
            After::Project(next) => self.proceed(next, ctx),
            After::Guide(mut guide) => {
                if let Err(e) = self.install_guide(&guide, keep) {
                    guide.error = e.to_string();
                    self.settings.profiles.wizard = Some(*guide);
                }
            }
        }
    }
    pub(crate) fn answer_presets(&mut self, mut question: Question, answer: Answer, ctx: &Context) {
        if answer == Save && question.names.is_none() {
            let asked: Vec<_> = self.unsaved_kinds().into_iter().filter(|&k| !self.overwritable(k)).collect();
            if !asked.is_empty() {
                question.names =
                    asked.into_iter().filter_map(|kind| self.name_form(kind).ok()).collect::<Vec<_>>().into();
                self.files.presets = Some(question);
                return;
            }
        }
        if question.remember {
            self.desktop.config.settings["app"][CHOICE] = (answer as i32).to_string().into();
            self.desktop.dirty = true;
        }
        let done = match answer {
            // Another project keeps all changes, whatever is ticked. The guide loads the presets again.
            Transfer if matches!(question.after, After::Guide(_)) => self.revert(&question.table),
            Transfer => Ok(()),
            Discard | Save => {
                let saved = if answer == Save { self.save_presets(&question) } else { Ok(()) };
                saved.and_then(
                    |()| if question.after.keeps() { self.discard_presets(&mut question.after) } else { Ok(()) },
                )
            }
        };
        match done {
            Ok(()) => self.go_on(question.after, answer == Transfer, ctx),
            Err(e) => self.message = e.to_string(),
        }
    }
    /// Gives the settings without a tick their saved values.
    fn revert(&mut self, table: &Table) -> Result<()> {
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        for kind in ORDER {
            let coll = b.collection_mut(kind);
            let keys = table.keys_of(kind, false);
            let Some(saved) = coll.edited.as_ref().and_then(|e| coll.find(&e.name)).map(|p| p.config.clone()) else {
                continue;
            };
            if let Some(p) = coll.edited.as_mut() {
                p.config.apply_only(&saved, keys.iter().map(String::as_str), true)?;
            }
        }
        Ok(())
    }
    fn save_presets(&mut self, question: &Question) -> Result<()> {
        for kind in self.unsaved_kinds() {
            let named = question.names.iter().flatten().find(|f| f.kind == kind);
            let own = if named.is_none() { Some(self.name_form(kind)?) } else { None };
            let Some(form) = named.or(own.as_ref()) else { continue };
            self.store_preset(form, Some(&question.table.keys_of(kind, false)), false)?;
        }
        self.settings.persist(&mut self.desktop)?;
        self.refresh_profiles()
    }
    fn discard_presets(&mut self, after: &mut After) -> Result<()> {
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        for kind in ORDER {
            let coll = b.collection_mut(kind);
            if coll.current_is_dirty() {
                coll.select(&coll.selected()?.name.clone(), true)?;
            }
        }
        self.refresh_profiles()?;
        // The calibration was made with the changes.
        if let After::Project(Next::Calibration(project)) = after {
            self.repeat_calibration(project)?;
        }
        Ok(())
    }
    pub(crate) fn presets_dialog(&mut self, mut question: Question, ctx: &Context) {
        let title = format!("{}: {}", self.tr(question.after.caption()), self.tr("unsaved changes"));
        let keeps = question.after.keeps();
        let mut text = self.tr("You have previously modified your settings.");
        text += &self.tr(if keeps {
            "\nYou can discard the preset values you have modified, or choose to transfer the modified values to the new project"
        } else {
            "\nYou can save or discard the preset values you have modified."
        });
        let buttons: Vec<_> =
            [(keeps, Transfer, "Transfer"), (true, Discard, "Discard"), (question.save, Save, "Save")]
                .into_iter()
                .filter(|b| b.0)
                .map(|(_, answer, name)| (answer, self.tr(name)))
                .collect();
        let icon = self.icon("compare");
        let modal = Modal::new(Id::new("unsaved presets")).show(ctx, |ui| {
            crate::controls::title(ui, title);
            crate::controls::keep_margin(ui);
            let small = look::TEXT * 13. / 14.;
            let ink = look::Look::of(ui).text;
            question.table.show(ui, &self.cat, icon, |ui| {
                ui.add(Label::new(RichText::new(text).size(small).color(ink)).wrap());
                ui.add_space(12.);
            });
            ui.add_space(5.);
            let names: Vec<_> = buttons.iter().map(|b| (b.1.as_str(), true)).collect();
            let primary = if keeps { 0 } else { usize::MAX };
            let remember = self.tr("Remember my choice.");
            let asks = matches!(question.after, After::Project(_));
            crate::release_dialogs::dialog_footer(ui, &names, primary, |ui| {
                if asks {
                    ui.spacing_mut().icon_spacing = 5.;
                    crate::controls::tick(ui, &mut question.remember, RichText::new(remember).size(small));
                }
            })
        });
        let mut answer = modal.inner.map(|i| buttons[i].0);
        if let Some(forms) = &mut question.names {
            answer = None;
            let names = Modal::new(Id::new("preset names")).show(ctx, |ui| self.save_forms(ui, forms));
            match names.inner {
                Some("OK") => answer = Some(Save),
                None if !names.should_close() => {}
                _ => question.names = None,
            }
        } else if modal.should_close() {
            return;
        }
        match answer {
            Some(answer) => self.answer_presets(question, answer, ctx),
            None => self.files.presets = Some(question),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::Value;
    fn changed(dir: &std::path::Path) -> Result<App> {
        let mut app = crate::preset_dialogs::tests::test_app(dir)?;
        assert!(app.unsaved_kinds().is_empty());
        set(&mut app, 7)?;
        Ok(app)
    }
    fn set(app: &mut App, loops: i32) -> Result<()> {
        let old = app.editor.scene.config.clone();
        app.editor.scene.config.set("wall_loops", Value::Int(loops))?;
        app.sync_edits(&old, Kind::Process)?;
        assert_eq!(app.unsaved_kinds(), [Kind::Process]);
        Ok(())
    }
    fn loops(app: &App) -> Option<i32> {
        app.settings.bundle.as_ref()?.prints.edited.as_ref()?.config.int("wall_loops")
    }
    #[test]
    fn a_new_project_keeps_or_discards_changed_presets() -> Result<()> {
        let ctx = Context::default();
        for (answer, left) in [(Transfer, Some(7)), (Discard, None)] {
            let temp = tempfile::tempdir()?;
            let mut app = changed(temp.path())?;
            let prints = &app.settings.bundle.as_ref().unwrap().prints;
            let saved = prints.find(&prints.edited.as_ref().unwrap().name).unwrap().config.int("wall_loops");
            app.request(Next::New, &ctx);
            let question = app.files.presets.take().expect("a question about the presets");
            assert!(question.save && question.after.keeps());
            app.answer_presets(question, answer, &ctx);
            assert_eq!(app.message, "");
            assert_eq!(loops(&app), left.or(saved));
            assert_eq!(app.editor.scene.config.int("wall_loops"), left.or(saved));
        }
        Ok(())
    }
    #[test]
    fn closing_saves_what_has_a_tick() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut app = changed(temp.path())?;
        let ctx = Context::default();
        app.request(Next::Close, &ctx);
        let mut question = app.files.presets.take().expect("a question about the presets");
        assert!(!question.after.keeps());
        question.table.untick("wall_loops");
        question.remember = true;
        app.answer_presets(question, Save, &ctx);
        if let Some(mut question) = app.files.presets.take() {
            question.names.as_mut().unwrap()[0].name = "Mine".into();
            app.answer_presets(question, Save, &ctx);
        }
        assert_eq!(app.message, "");
        assert_ne!(loops(&app), Some(7));
        assert_eq!(app.desktop.text(CHOICE), "3");
        // The answer counts from now on.
        set(&mut app, 8)?;
        app.request(Next::Close, &ctx);
        assert!(app.files.presets.is_none() && app.unsaved_kinds().is_empty());
        assert_eq!(loops(&app), Some(8));
        Ok(())
    }
    #[test]
    fn a_saved_project_asks_only_before_a_new_one() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut app = changed(temp.path())?;
        let ctx = Context::default();
        app.settle(After::Project(Next::New), true, &ctx);
        assert!(app.files.presets.take().is_some_and(|q| !q.save));
        app.desktop.config.settings["app"][CHOICE] = "2".into();
        app.settle(After::Project(Next::New), true, &ctx);
        assert!(app.files.presets.take().is_some(), "discarding needs the button to save");
        app.settle(After::Project(Next::Close), true, &ctx);
        assert!(app.files.presets.is_none());
        Ok(())
    }
}
