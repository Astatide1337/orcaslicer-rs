//! Desktop preset lifecycle. Only installed selections are persisted.
//! Project geometry, secrets and the active project's overrides stay separate.
use crate::{
    App,
    desktop::Desktop,
    guide::Page,
    settings::{self, Settings},
};
use eframe::egui::*;
use orca_config::DynamicConfig;
use orca_presets::{Kind, PresetBundle, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Profiles {
    transfer: BTreeMap<Kind, BTreeSet<String>>,
    pub tools: crate::preset_dialogs::Tools,
    pub data: Option<PathBuf>,
    pub user: PathBuf,
    pub modal: Option<Dialog>,
    pub filament: usize,
    pub wizard: Option<crate::guide::Guide>,
    pub flush: bool,
    /// The mode that is selected in its open dialog
    pub purge_mode: Option<orca_config::enums::PrimeVolumeMode>,
    pub picker: Option<crate::colour::Picker>,
    pub mix: Option<crate::mixed_dialog::Mixed>,
    pub decompose: Option<crate::colour::decompose_dialog::Decompose>,
    pub remove_mix: Option<usize>,
    /// Filament presets whose temperature warning is off until the program ends.
    pub silenced: BTreeSet<String>,
}
pub struct Switch {
    pub kind: Kind,
    pub name: String,
    pub physical: Option<String>,
    pub slot: usize,
}
pub enum AfterChanges {
    Select(Switch),
    SyncAms(Vec<orca_device::Tray>),
}
pub enum Dialog {
    Unsaved(AfterChanges, Kind, BTreeSet<String>),
    Temperatures(crate::save_preset::Warning),
    Save(crate::save_preset::Form),
    Delete(Kind, String),
}
pub fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Machine => "Printer",
        Kind::Filament => "Filament",
        Kind::Process => "Process",
    }
}
impl Settings {
    fn export(b: &PresetBundle, app: &mut orca_presets::AppConfig) -> Result<()> {
        if let Some(v) = b.project_config.get("curr_bed_type") {
            app.settings["app"]["curr_bed_type"] = v.get_int()?.to_string().into();
        }
        b.export_selections(app)?;
        app.settings["presets"]["physical_printer"] = b.physical_printers.selected_full_name().into();
        Ok(())
    }
    pub fn persist(&self, desktop: &mut Desktop) -> Result<()> {
        let Some(b) = &self.bundle else { return Ok(()) };
        desktop.save_with(|app| Self::export(b, app))
    }
    pub fn sync_edits(&mut self, old: &DynamicConfig, c: &DynamicConfig, kind: Kind) -> Result<()> {
        let Some(b) = &mut self.bundle else { return Ok(()) };
        let Some(p) = b.collection_mut(kind).edited.as_mut() else { return Ok(()) };
        let slot = self.profiles.filament;
        for k in old.diff(c) {
            let Some(src) = c.get(&k) else { continue };
            let Some(dst) = p.config.get_mut(&k) else { continue };
            if kind == Kind::Filament && src.len().is_some_and(|n| n > 1) && dst.len() == Some(1) {
                dst.set_at(src, 0, slot)?;
            } else {
                dst.set(src)?;
            }
        }
        Ok(())
    }
    pub fn remove_preset(&mut self, desktop: &mut Desktop, kind: Kind, name: &str) -> Result<()> {
        let b = self.bundle.as_mut().ok_or("No preset selected")?;
        let coll = b.collection(kind);
        let selected = coll.selected()?;
        let replacement = coll
            .find(selected.inherits())
            .or_else(|| coll.ordered().find(|p| p.name != name && p.vendor.is_some()))
            .ok_or("No replacement preset")?
            .name
            .clone();
        let dir = coll.user_folder(&self.profiles.user.join(kind.name()), name);
        if coll.is_embedded(name) {
            b.collection_mut(kind).delete_from_project(name)?;
        } else {
            b.collection_mut(kind).delete(&dir, name)?;
        }
        if kind == Kind::Machine {
            b.select_printer(&replacement)?;
        } else {
            b.collection_mut(kind).select(&replacement, true)?;
        }
        if kind == Kind::Filament {
            for f in &mut b.filament_names {
                if f == name {
                    f.clone_from(&replacement);
                }
            }
        }
        self.persist(desktop)
    }
}
impl App {
    pub fn start_profiles(&mut self) -> Result<()> {
        let data = self.desktop.path.as_deref().and_then(Path::parent).ok_or("Missing user data directory")?.to_owned();
        self.settings.profiles.data = Some(data.clone());
        self.pages.multi = self.desktop.flag("enable_multi_machine");
        if let Err(error) = self.settings.renew_vendors(&self.root, &self.desktop.config) {
            self.desktop.log(&error.to_string());
        }
        self.settings.restore(&data, &self.desktop.config, &mut self.editor.scene)?;
        if let Some(b) = &self.settings.bundle {
            self.editor.scene.artwork = settings::artwork(&self.root, b, &self.editor.scene.config);
        }
        if self.settings.bundle.as_ref().is_some_and(|b| b.printers.edited.is_none()) {
            self.start_guide(Page::Welcome, false);
        } else {
            self.complete_filaments()?;
        }
        Ok(())
    }
    pub fn refresh_profiles(&mut self) -> Result<()> {
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        b.limit_purge_mode();
        let next = b.full_config_secure()?;
        let artwork = settings::artwork(&self.root, b, &next);
        self.editor.configure_fields(|s| {
            s.config = next;
            s.artwork = artwork;
            s.refresh_bed()
        })?;
        self.fit = true;
        self.settings.persist(&mut self.desktop)
    }
    pub fn choose(&mut self, switch: Switch, continuing: bool) -> Result<()> {
        if !continuing {
            self.settings.profiles.transfer.clear();
        }
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        if switch.kind == Kind::Filament
            && b.filament_names.get(switch.slot) == Some(&switch.name)
            && b.filaments.edited.as_ref().is_some_and(|f| f.name == switch.name)
        {
            self.settings.profiles.filament = switch.slot;
            return Ok(());
        }
        let selected = switch.name.clone();
        let mut changes = Vec::new();
        for kind in Kind::ALL {
            if switch.kind != Kind::Machine && switch.kind != kind {
                continue;
            }
            let coll = b.collection(kind);
            if coll.current_is_dirty() {
                let dirty = coll.dirty_options();
                if !self.settings.profiles.transfer.contains_key(&kind) {
                    self.settings.profiles.modal =
                        Some(Dialog::Unsaved(AfterChanges::Select(switch), kind, dirty.into_iter().collect()));
                    return Ok(());
                }
                changes.push((kind, self.settings.profiles.transfer[&kind].clone(), coll.selected()?.config.clone()));
            }
        }
        self.settings.profiles.transfer.clear();
        match switch.kind {
            Kind::Machine => {
                if self.desktop.flag("remember_printer_config")
                    && self.desktop.config.settings["orca_presets"]
                        .as_array()
                        .is_some_and(|rows| rows.iter().any(|row| row["machine"] == switch.name))
                {
                    let mut snapshot = self.desktop.config.settings.clone();
                    snapshot["presets"]["machine"] = switch.name.clone().into();
                    b.load_selections(&orca_presets::AppConfig { settings: snapshot, checksum_valid: false })?;
                    self.settings.profiles.filament = 0;
                } else {
                    b.select_printer(&switch.name)?;
                }
                b.restore_bed(&self.desktop.config)?;
                if let Some(full) = switch.physical {
                    b.physical_printers.select(&full);
                } else {
                    b.physical_printers.unselect();
                }
            }
            Kind::Process => b.prints.select(&switch.name, true)?,
            Kind::Filament => {
                b.filaments.select(&switch.name, true)?;
                *b.filament_names.get_mut(switch.slot).ok_or("Missing filament")? = switch.name;
                self.settings.profiles.filament = switch.slot;
            }
        }
        for (kind, keys, c) in changes {
            // select_printer may keep a compatible process or filament selected.
            // Reset that edited copy before applying the checked rows.
            let coll = b.collection_mut(kind);
            coll.select(&coll.selected()?.name.clone(), true)?;
            if let Some(p) = b.collection_mut(kind).edited.as_mut() {
                p.config.apply_only(&c, keys.iter().map(String::as_str), true)?;
            }
        }
        self.refresh_profiles()?;
        self.plugins.event("PresetSelected", &selected);
        Ok(())
    }
    pub fn profile_dialog(&mut self, ctx: &Context) {
        self.wizard(ctx);
        let Some(mut dialog) = self.settings.profiles.modal.take() else { return };
        let mut answer = None;
        Modal::new(Id::new("preset change")).show(ctx, |ui| {
            ui.set_max_width(430.);
            match &mut dialog {
                Dialog::Unsaved(switch, kind, keys) => {
                    ui.heading(self.tr("Transfer or discard changes"));
                    if let Some(b) = &self.settings.bundle {
                        let coll = b.collection(*kind);
                        if let Ok(p) = coll.selected()
                            && let Some(saved) = coll.find(&p.name)
                        {
                            match switch {
                                AfterChanges::Select(s) => ui.label(format!("{} → {}", p.name, s.name)),
                                AfterChanges::SyncAms(_) => ui.label(self.tr("Synchronizing AMS filaments will discard your modified but unsaved filament presets.\nAre you sure you want to continue?")),
                            };
                            ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                                Grid::new("unsaved options").striped(true).max_col_width(150.).show(ui, |ui| {
                                    for h in ["Option", "Old value", "New value"] {
                                        ui.strong(self.tr(h));
                                    }
                                    ui.end_row();
                                    for key in coll.dirty_options() {
                                        let mut on = keys.contains(&key);
                                        if ui.checkbox(&mut on, &key).changed() {
                                            if on {
                                                keys.insert(key.clone());
                                            } else {
                                                keys.remove(&key);
                                            }
                                        }
                                        for config in [&saved.config, &p.config] {
                                            let value = crate::preset_dialogs::option_text(config, &key);
                                            ui.add(Label::new(&value).truncate()).on_hover_text(value);
                                        }
                                        ui.end_row();
                                    }
                                });
                            });
                        }
                    }
                    ui.horizontal(|ui| {
                        for action in ["Transfer", "Save", "Discard", "Cancel"] {
                            if action == "Transfer" && matches!(switch, AfterChanges::SyncAms(_)) {
                                continue;
                            }
                            if ui
                                .add_enabled(
                                    !keys.is_empty() || matches!(action, "Discard" | "Cancel"),
                                    Button::new(self.tr(action)),
                                )
                                .clicked()
                            {
                                answer = Some(action);
                            }
                        }
                    });
                }
                Dialog::Temperatures(w) => answer = self.temperature_form(ui, w),
                Dialog::Save(form) => answer = self.save_form(ui, form),
                Dialog::Delete(_, name) => {
                    ui.heading(self.tr("Delete preset"));
                    ui.label(name.as_str());
                    ui.horizontal(|ui| {
                        if ui.button(self.tr("Delete")).clicked() {
                            answer = Some("Delete");
                        }
                        if ui.button(self.tr("Cancel")).clicked() {
                            answer = Some("Cancel");
                        }
                    });
                }
            }
        });
        let Some(answer) = answer else {
            self.settings.profiles.modal = Some(dialog);
            return;
        };
        if let Err(e) = self.answer_profile(dialog, answer) {
            self.message = e.to_string();
        }
    }
    pub(super) fn answer_profile(&mut self, dialog: Dialog, answer: &str) -> Result<()> {
        match (dialog, answer) {
            (Dialog::Unsaved(AfterChanges::SyncAms(trays), Kind::Filament, _), "Discard") => {
                let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
                let name = b.filament_names.first().ok_or("No filament")?;
                b.filaments.select(name, true)?;
                self.settings.profiles.filament = 0;
                self.refresh_profiles()?;
                self.open_ams_sync(trays);
            }
            (Dialog::Unsaved(AfterChanges::Select(s), k, mut keys), "Transfer" | "Discard") => {
                if answer == "Discard" {
                    keys.clear();
                }
                self.settings.profiles.transfer.insert(k, keys);
                self.choose(s, true)?;
            }
            (Dialog::Unsaved(s, k, keys), "Save") => self.request_save(k, Some((s, keys)))?,
            (Dialog::Temperatures(w), _) => self.answer_temperatures(w, answer)?,
            (Dialog::Save(form), "OK") => self.finish_save(form)?,
            (Dialog::Delete(k, name), "Delete") => {
                let embedded = self.settings.bundle.as_ref().is_some_and(|b| b.collection(k).is_embedded(&name));
                self.settings.remove_preset(&mut self.desktop, k, &name)?;
                if embedded {
                    self.editor.revision += 1;
                }
                self.refresh_profiles()?;
            }
            _ => {}
        }
        Ok(())
    }
}

impl App {
    pub fn preset_controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.small_button(self.tr("Setup Wizard")).clicked() {
                self.start_guide(Page::Welcome, false);
            }
            ui.menu_button(self.tr("Presets"), |ui| self.tools_menu(ui));
        });
        let Some(b) = self.settings.bundle.as_ref() else {
            return;
        };
        let mut action = None;
        let mut modal = None;
        let mut save = None;
        for kind in Kind::ALL {
            let label = kind_name(kind);
            let coll = b.collection(kind);
            let dirty = coll.current_is_dirty();
            let rows = if kind == Kind::Filament { b.filament_names.len().max(1) } else { 1 };
            for slot in 0..rows {
                if kind == Kind::Filament && b.is_mixed_filament(slot) {
                    continue;
                }
                ui.push_id((label, slot), |ui| {
                    ui.horizontal(|ui| {
                        let name = if kind == Kind::Filament {
                            b.filament_names.get(slot).map(String::as_str)
                        } else {
                            coll.edited.as_ref().map(|p| p.name.as_str())
                        }
                        .unwrap_or("Default");
                        let active = coll.edited.as_ref().is_some_and(|p| p.name == name)
                            && (kind != Kind::Filament || self.settings.profiles.filament == slot);
                        let text = if rows > 1 {
                            format!("{} {}", self.cat.tr(label), slot + 1)
                        } else {
                            self.cat.tr(label).into()
                        };
                        if ui.selectable_label(self.settings.tab == label && active, text).clicked() {
                            self.settings.tab = label;
                            self.settings.page = settings::fields(label).next().unwrap().0;
                            if kind == Kind::Filament && slot < b.filament_names.len() {
                                action = Some(Switch { kind, name: name.into(), physical: None, slot });
                            }
                        }
                        ui.add_enabled_ui(
                            !coll.presets.is_empty() && (kind == Kind::Machine || b.printers.edited.is_some()),
                            |ui| {
                                let display = coll.find(name).map_or(name, crate::chooser::label);
                                let selected = if dirty && active { format!("* {display}") } else { display.into() };
                                ComboBox::from_id_salt(label)
                                    .width((ui.available_width() - 55.).max(80.))
                                    .selected_text(selected)
                                    .show_ui(ui, |ui| {
                                        if kind == Kind::Machine {
                                            for (label, printer) in b.physical_printers.printers() {
                                                for preset in &printer.preset_names {
                                                    let full = format!("{label} * {preset}");
                                                    if ui
                                                        .add_enabled(
                                                            b.printers.find(preset).is_some(),
                                                            Button::selectable(
                                                                b.physical_printers.selected_full_name() == full,
                                                                &full,
                                                            ),
                                                        )
                                                        .clicked()
                                                    {
                                                        action = Some(Switch {
                                                            kind,
                                                            name: preset.clone(),
                                                            physical: Some(full),
                                                            slot,
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                        if let Some(name) =
                                            crate::chooser::picker(ui, b, &self.desktop, kind, name, &self.cat)
                                        {
                                            action = Some(Switch { kind, name, slot, physical: None });
                                        }
                                    });
                            },
                        );
                        if let Some(p) = coll.edited.as_ref().filter(|_| active) {
                            if ui.small_button("↓").on_hover_text(self.cat.tr("Save preset")).clicked() {
                                save = Some(kind);
                            }
                            if ui
                                .add_enabled(p.vendor.is_none(), Button::new("×").small())
                                .on_hover_text(self.cat.tr("Delete preset"))
                                .clicked()
                            {
                                modal = Some(Dialog::Delete(kind, name.into()));
                            }
                        }
                    });
                });
            }
        }
        let has_materials = !b.filament_names.is_empty();
        let physical = b.physical_printers.selected_full_name();
        if !physical.is_empty() {
            ui.label(physical);
        }
        if let Some(d) = modal {
            self.settings.profiles.modal = Some(d);
        }
        if let Some(kind) = save
            && let Err(e) = self.request_save(kind, None)
        {
            self.message = e.to_string();
        }
        if let Some(s) = action
            && let Err(e) = self.choose(s, false)
        {
            self.message = e.to_string();
        }
        if has_materials {
            self.filament_controls(ui);
        }
        ui.separator();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::{SubstitutionContext, SubstitutionRule, Value};
    fn local_profiles(app: &mut App) -> Result<()> {
        let b = app.settings.bundle.as_mut().unwrap();
        let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
        for (kind, key, name) in [
            (Kind::Machine, "printer_settings_id", "Local"),
            (Kind::Filament, "filament_settings_id", "PLA"),
            (Kind::Process, "print_settings_id", "Standard"),
        ] {
            let mut data = serde_json::json!({"version":"2.5.5","name":name});
            data[key] = name.into();
            let coll = b.collection_mut(kind);
            let p = coll.parse_user(kind, &serde_json::to_vec(&data)?, &mut context)?;
            coll.presets.insert(name.into(), p);
            coll.select(name, true)?;
            coll.save_current_preset(&app.settings.profiles.user.join(kind.name()), name, "2.5.5", false)?;
        }
        b.filament_names.push("PLA".into());
        b.resize_flush(1, None);
        Ok(())
    }

    #[test]
    fn returning_to_saved_presets_preserves_geometry_edits() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[])?);
        app.start_profiles()?;
        local_profiles(&mut app)?;
        app.refresh_profiles()?;
        app.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
        app.write_file("save_project_as", &temp.path().join("presets.3mf"))?;
        for (kind, name) in [(Kind::Process, "Standard"), (Kind::Filament, "PLA")] {
            let coll = app.settings.bundle.as_mut().unwrap().collection_mut(kind);
            let mut other = coll.selected()?.clone();
            other.name = "Alternative".into();
            coll.presets.insert(other.name.clone(), other);
            let switch = |name: &str| Switch { kind, name: name.into(), physical: None, slot: 0 };
            app.choose(switch("Alternative"), false)?;
            assert!(app.dirty(), "same settings under a new name");
            app.choose(switch(name), false)?;
            assert!(!app.dirty(), "returned to {name}");
            app.editor.command("add_instance")?;
            app.choose(switch("Alternative"), false)?;
            app.choose(switch(name), false)?;
            assert!(app.dirty(), "unrelated model edits remain unsaved");
            app.editor.command("undo")?;
            assert!(!app.dirty());
        }
        Ok(())
    }

    #[test]
    fn dirty_save_reload_delete_and_resize() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[])?);
        app.start_profiles()?;
        local_profiles(&mut app)?;
        let b = app.settings.bundle.as_mut().unwrap();
        let c = b.full_config_secure()?;
        let mut next = c.clone();
        next.set("wall_loops", Value::Int(8))?;
        app.settings.sync_edits(&c, &next, Kind::Process)?;
        assert!(app.settings.bundle.as_ref().unwrap().prints.dirty_options().iter().any(|k| k == "wall_loops"));
        app.settings.save_preset(&crate::save_preset::Form::named(Kind::Process, "Eight walls"))?;
        let b = app.settings.bundle.as_mut().unwrap();
        assert!(b.prints.dirty_options().is_empty());
        crate::filaments::resize(b, true)?;
        assert_eq!(b.project_config.floats("flush_volumes_matrix").unwrap().len(), 4);
        let mut printer = orca_presets::PhysicalPrinter::default();
        printer.preset_names.insert("Local".into());
        printer.config.set("print_host", Value::String("127.0.0.1".into()))?;
        b.physical_printers.save(&temp.path().join("physical_printer"), "Desktop", printer, None)?;
        b.physical_printers.select("Desktop * Local");
        app.settings.persist(&mut app.desktop)?;
        app.desktop.config.settings["app"]["language"] = serde_json::json!("de_DE");
        app.desktop.dirty = true;
        app.desktop.save()?;
        app.desktop.remember(Path::new("kept.3mf"));
        app.desktop.save()?;
        drop(app);
        let mut restored = App::new(temp.path());
        assert!(restored.desktop.start(temp.path(), &[])?);
        restored.start_profiles()?;
        assert_eq!(restored.desktop.text("language"), "de_DE");
        assert_eq!(restored.desktop.recent(), ["kept.3mf"]);
        assert_eq!(restored.desktop.config.settings["presets"]["machine"], "Local");
        let b = restored.settings.bundle.as_mut().unwrap();
        assert_eq!(b.physical_printers.selected_full_name(), "Desktop * Local");
        assert_eq!(b.physical_printers.printers()["Desktop"].config.string("print_host"), Some("127.0.0.1"));
        assert_eq!(b.filament_names.len(), 2);
        assert_eq!(b.prints.selected()?.config.int("wall_loops"), Some(8));
        crate::filaments::resize(b, false)?;
        assert_eq!(b.project_config.floats("flush_volumes_matrix").unwrap().len(), 1);
        restored.settings.remove_preset(&mut restored.desktop, Kind::Process, "Eight walls")?;
        assert!(!restored.settings.profiles.user.join("process/Eight walls.json").exists());
        Ok(())
    }
}
