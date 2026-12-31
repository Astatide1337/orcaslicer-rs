//! `Tab::delete_preset`: the questions before a preset is deleted, what is selected instead and what goes with it.
use crate::{
    App,
    controls::{self, Modal},
    guide,
    profiles::Switch,
    release_dialogs::message_box,
};
use eframe::egui::*;
use orca_i18n::Language;
use orca_presets::{Kind, Preset, PresetBundle, Result};

pub enum Ask {
    /// A printer takes filament and process presets with it. The second text says why it stays after all.
    Attached(String, Option<String>),
    /// Other presets inherit from this one, so it stays.
    Parent(String),
    Sure(String),
}
/// A preset that goes once another one is selected.
pub struct Deleted {
    kind: Kind,
    name: String,
    next: String,
    /// The changes of the preset itself, which come back if it stays.
    edits: Option<Preset>,
}

/// The texts of `Tab::delete_preset`.
fn question(b: &PresetBundle, kind: Kind, name: &str, cat: &Language) -> Ask {
    let coll = b.collection(kind);
    let root = coll.find(name).is_some_and(|p| p.inherits().is_empty() && p.vendor.is_none());
    if root {
        let heirs: Vec<_> = coll.ordered().filter(|p| p.inherits() == name).map(|p| p.name.as_str()).collect();
        let parent = (!heirs.is_empty()).then(|| {
            let [one, many] =
                ["The following preset inherits this preset.", "The following presets inherit this preset."];
            let text = cat.tr("Presets inherited by other presets cannot be deleted!");
            let list: String = heirs.iter().map(|name| format!("\n - {name}")).collect();
            format!("{text}\n{}{list}", cat.plural(one, many, heirs.len() as u32))
        });
        if kind == Kind::Machine {
            let count = |kind, one, many| {
                let n = b.collection(kind).user_presets_for_printer(name).len();
                (n, cat.plural(one, many, n as u32).replace("%d", &n.to_string()))
            };
            let (filaments, first) = count(Kind::Filament, "%d filament preset", "%d filament presets");
            let (processes, second) = count(Kind::Process, "%d process preset", "%d process presets");
            if filaments + processes > 0 {
                let text = "%1% and %2% are attached to this printer. Those presets would be deleted if the printer is deleted.";
                return Ask::Attached(cat.tr(text).replace("%1%", &first).replace("%2%", &second), parent);
            }
        }
        if let Some(text) = parent {
            return Ask::Parent(text);
        }
    }
    let used = "Are you sure to delete the selected preset?\nIf the preset corresponds to a filament currently in use on your printer, please reset the filament information for that slot.";
    let sure = "Are you sure you want to delete the selected preset?";
    Ask::Sure(cat.tr(if root && kind == Kind::Filament { used } else { sure }).into())
}
/// The preset to select instead: the parent, or a neighbour in the list.
fn neighbour(b: &PresetBundle, kind: Kind, name: &str, visible: impl Fn(&Preset) -> bool) -> Option<String> {
    let coll = b.collection(kind);
    if let Some(parent) = coll.find(coll.find(name)?.inherits()) {
        return Some(parent.name.clone());
    }
    let list: Vec<_> = coll.ordered().collect();
    let at = list.iter().position(|p| p.name == name)?;
    let next = list[at + 1..].iter().chain(list[..at].iter().rev()).find(|p| visible(p))?;
    Some(next.name.clone())
}

impl App {
    pub fn ask_delete(&mut self, kind: Kind, name: String) {
        let Some(b) = &self.settings.bundle else { return };
        let ask = question(b, kind, &name, &self.cat);
        self.settings.profiles.modal = Some(crate::profiles::Dialog::Delete(kind, name, ask));
    }
    /// `true` deletes the preset, `false` keeps it.
    pub fn delete_dialog(&mut self, ctx: &Context, ask: &Ask) -> Option<bool> {
        let title = self.tr("Delete Preset");
        let (yes, no, ok) = (self.tr("Yes"), self.tr("No"), self.tr("OK"));
        match ask {
            Ask::Sure(text) => {
                let logo = self.icon("question");
                message_box(ctx, "delete preset", (&title, text), logo, &[&yes, &no]).map(|i| i == 0)
            }
            Ask::Parent(text) => {
                let logo = self.icon("OrcaSlicer_gray");
                message_box(ctx, "delete preset", (&title, text), logo, &[&ok]).map(|_| false)
            }
            Ask::Attached(text, _) => {
                let modal = Modal::new(Id::new("delete printer")).margin(10).show(ctx, |ui| {
                    controls::title(ui, format!("Orca Slicer - {}", self.tr("Delete")));
                    ui.set_max_width(ctx.content_rect().width() - 40.);
                    ui.label(RichText::new(text).size(crate::look::TEXT));
                    controls::answers(ui, |ui| {
                        let keep = controls::other(ui, true, self.tr("Cancel")).clicked();
                        let delete = controls::alert(ui, &self.tr("Delete")).clicked();
                        (keep || delete).then_some(delete)
                    })
                });
                modal.inner.or_else(|| modal.should_close().then_some(false))
            }
        }
    }
    /// Selects another preset, which can ask about unsaved changes of other kinds, and then deletes this one.
    pub fn delete_preset(&mut self, kind: Kind, name: String) -> Result<()> {
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        // The changes of the deleted preset are not worth a question.
        let mut edits = None;
        if b.collection(kind).selected()?.name == name {
            edits = b.collection(kind).edited.clone();
            b.collection_mut(kind).select(&name, true)?;
        }
        let installed = guide::is_installed(&self.desktop);
        let printer = b.printers.selected()?.clone();
        let next = neighbour(b, kind, &name, |p| match kind {
            Kind::Machine => installed(p),
            Kind::Filament => {
                p.compatible_with(&printer) && (p.vendor.is_none() || guide::has_filament(&self.desktop, p))
            }
            Kind::Process => p.compatible_with(&printer),
        });
        let next = next.ok_or("No replacement preset")?;
        let slot = self.settings.profiles.filament;
        let switch = Switch { kind, name: next.clone(), slot };
        let here = self.settings.bundle.as_ref().and_then(|b| b.collection(kind).selected().ok());
        let there = here.is_some_and(|p| p.name == next);
        self.settings.profiles.deleted = Some(Deleted { kind, name, next, edits });
        if !there {
            self.choose(switch, false)?;
        }
        if self.settings.profiles.modal.is_some() { Ok(()) } else { self.finish_delete() }
    }
    /// Deletes the preset once the other one is selected. If the user kept their changes instead, it stays.
    pub fn finish_delete(&mut self) -> Result<()> {
        let Some(Deleted { kind, name, next, edits }) = self.settings.profiles.deleted.take() else { return Ok(()) };
        let (kind, name) = (&kind, &name);
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        if b.collection(*kind).selected()?.name != next {
            if edits.is_some() && b.collection(*kind).selected()?.name == *name {
                b.collection_mut(*kind).edited = edits;
            }
            return Ok(());
        }
        let profiles = &self.settings.profiles;
        let user = profiles.user.clone();
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        let mut gone = vec![(*kind, name.clone())];
        let own = b.collection(*kind).find(name).is_some_and(|p| p.inherits().is_empty() && p.vendor.is_none());
        if *kind == Kind::Machine && own {
            for kind in [Kind::Filament, Kind::Process] {
                let mut presets = b.collection(kind).user_presets_for_printer(name);
                // Those that others inherit from go last.
                presets.sort_by_key(|p| p.inherits().is_empty());
                gone.extend(presets.iter().map(|p| (kind, p.name.clone())));
            }
        }
        for (kind, name) in &gone {
            let coll = b.collection_mut(*kind);
            if coll.is_embedded(name) {
                coll.delete_from_project(name)?;
                self.editor.revision += 1;
            } else {
                let dir = coll.user_folder(&user.join(kind.name()), name);
                coll.delete(&dir, name)?;
            }
        }
        let instead = b.filaments.selected()?.name.clone();
        for used in &mut b.filament_names {
            if gone.iter().any(|(kind, name)| *kind == Kind::Filament && name == used) {
                used.clone_from(&instead);
            }
        }
        self.settings.persist(&mut self.desktop)?;
        self.refresh_profiles()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::Value;

    /// A printer of a user with a filament and a process of its own, saved and selected.
    fn app(dir: &std::path::Path) -> App {
        let mut app = crate::preset_dialogs::tests::test_app(dir).unwrap();
        let user = app.settings.profiles.user.clone();
        let b = app.settings.bundle.as_mut().unwrap();
        for (kind, name) in [(Kind::Machine, "Mine"), (Kind::Filament, "My PLA"), (Kind::Process, "My walls")] {
            let coll = b.collection_mut(kind);
            coll.save_current_preset(&user.join(kind.name()), name, "2.5.5", true).unwrap();
            if kind != Kind::Machine {
                let only = Value::Strings(vec!["Mine".into()]);
                coll.edited.as_mut().unwrap().config.insert("compatible_printers", only);
                coll.save_current_preset(&user.join(kind.name()), name, "2.5.5", false).unwrap();
            }
        }
        b.filament_names = vec!["My PLA".into()];
        app
    }
    #[test]
    fn a_deleted_printer_takes_its_presets_along() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let ask = |app: &App, kind, name| question(app.settings.bundle.as_ref().unwrap(), kind, name, &app.cat);
        let Ask::Attached(text, None) = ask(&app, Kind::Machine, "Mine") else { panic!("two presets are attached") };
        assert!(text.starts_with("1 filament preset and 1 process preset are attached"), "{text}");
        let Ask::Sure(text) = ask(&app, Kind::Filament, "My PLA") else { panic!("nothing inherits from it") };
        assert!(text.starts_with("Are you sure to delete"));
        app.delete_preset(Kind::Machine, "Mine".into()).unwrap();
        let b = app.settings.bundle.as_ref().unwrap();
        assert!(b.printers.find("Mine").is_none() && b.filaments.find("My PLA").is_none());
        assert!(b.prints.find("My walls").is_none() && !b.filament_names.contains(&"My PLA".to_owned()));
        assert!(!app.settings.profiles.user.join("filament/My PLA.json").exists());
    }
    #[test]
    fn a_kept_change_keeps_the_preset_with_its_own() {
        let dir = tempfile::tempdir().unwrap();
        for answer in ["Cancel", "Discard"] {
            let mut app = app(dir.path());
            let b = app.settings.bundle.as_mut().unwrap();
            for (kind, key, value) in [
                (Kind::Machine, "printable_height", Value::Float(77.)),
                (Kind::Filament, "filament_cost", Value::Floats(vec![99.])),
            ] {
                b.collection_mut(kind).edited.as_mut().unwrap().config.insert(key, value);
            }
            app.delete_preset(Kind::Machine, "Mine".into()).unwrap();
            let Some(dialog @ crate::profiles::Dialog::Unsaved(..)) = app.settings.profiles.modal.take() else {
                panic!("the filament has changes");
            };
            let done = app.answer_profile(dialog, answer);
            app.after_question(done);
            assert!(app.message.is_empty(), "{}", app.message);
            assert!(app.settings.profiles.deleted.is_none() && app.settings.profiles.modal.is_none());
            let b = app.settings.bundle.as_ref().unwrap();
            let kept = answer == "Cancel";
            assert_eq!(b.printers.find("Mine").is_some(), kept);
            let height = b.printers.selected().unwrap().config.float("printable_height");
            assert_eq!(height == Some(77.), kept);
        }
    }
    #[test]
    fn a_parent_stays() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let user = app.settings.profiles.user.clone();
        let b = app.settings.bundle.as_mut().unwrap();
        b.prints.save_current_preset(&user.join("process"), "Child", "2.5.5", false).unwrap();
        let Ask::Parent(text) = question(b, Kind::Process, "My walls", &app.cat) else { panic!("it has a child") };
        assert!(text.ends_with("inherits this preset.\n - Child"), "{text}");
        // A child gives way to its parent.
        app.delete_preset(Kind::Process, "Child".into()).unwrap();
        assert_eq!(app.settings.bundle.as_ref().unwrap().prints.selected().unwrap().name, "My walls");
    }
}
