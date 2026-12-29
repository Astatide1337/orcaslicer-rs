//! Desktop preset lifecycle. Only installed selections are persisted.
//! Project geometry, secrets and the active project's overrides stay separate.
use crate::{
    App,
    desktop::Desktop,
    scene::Scene,
    settings::{self, Settings},
};
use eframe::egui::*;
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use orca_presets::{Kind, PresetBundle, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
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
    pub wizard: Option<Wizard>,
    pub flush: bool,
    pub picker: Option<crate::colour::Picker>,
}
#[derive(Default)]
pub struct Wizard {
    vendor: String,
    filter: String,
    bundle: Option<PresetBundle>,
    machine: String,
    error: String,
}
pub struct Switch {
    pub kind: Kind,
    pub name: String,
    pub physical: Option<String>,
    pub slot: usize,
}
pub enum Dialog {
    Unsaved(Switch, Kind, BTreeSet<String>),
    Save(Kind, String, Option<(Switch, BTreeSet<String>)>),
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
    pub fn install(
        &mut self,
        desktop: &mut Desktop,
        root: &Path,
        vendor: &str,
        name: &str,
        scene: &mut Scene,
    ) -> Result<()> {
        let data = self.profiles.data.clone().ok_or("Missing data directory")?;
        if !self.vendors.iter().any(|v| v == vendor) {
            return Err("Unknown printer manufacturer".into());
        }
        let profiles = root.join("profiles");
        let folder = data.join("system");
        fs::create_dir_all(&folder)?;
        let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
        let mut b = PresetBundle::load_source_vendor(&profiles, vendor, true, &mut ctx)?;
        b.select_printer(name)?;
        b.restore_bed(&desktop.config)?;
        let machine = b.printers.selected()?;
        let model = machine.config.string("printer_model").ok_or("Missing printer model")?;
        let variant = machine.config.string("printer_variant").ok_or("Missing printer variant")?;
        for id in ["OrcaFilamentLibrary", vendor] {
            let source = profiles.join(format!("{id}.opc"));
            let dest = folder.join(format!("{id}.opc"));
            if !dest.exists() && !folder.join(format!("{id}.json")).exists() && source.is_file() {
                crate::job::save_new(&dest, &fs::read(source)?)?;
            }
        }
        if !folder.join(format!("{vendor}.opc")).is_file() && !folder.join(format!("{vendor}.json")).is_file() {
            return Err("Missing system preset cache".into());
        }
        desktop.save_with(|app| {
            let mut models = app.settings["models"].as_array().cloned().unwrap_or_default();
            models.push(serde_json::json!({"vendor":vendor,"model":model,"nozzle_diameter":variant}));
            app.settings["models"] = models.into();
            Self::export(&b, app)
        })?;
        self.restore(&data, &desktop.config, scene)?;
        scene.artwork = settings::artwork(root, self.bundle.as_ref().unwrap(), &scene.config);
        Ok(())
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
    pub fn save_preset(&mut self, desktop: &mut Desktop, kind: Kind, name: &str) -> Result<()> {
        let b = self.bundle.as_mut().ok_or("No preset selected")?;
        let old = b.collection(kind).selected()?.name.clone();
        let coll = b.collection_mut(kind);
        if name != old && coll.find(name).is_some() {
            return Err("A preset with this name already exists.".into());
        }
        coll.save_current_preset(&self.profiles.user.join(kind.name()), name, env!("CARGO_PKG_VERSION"), false)?;
        if kind == Kind::Filament {
            for item in &mut b.filament_names {
                if item == &old {
                    *item = name.into();
                }
            }
        }
        self.persist(desktop)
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
        let mut dir = self.profiles.user.join(kind.name());
        if selected.inherits().is_empty() {
            dir.push("base");
        }
        b.collection_mut(kind).delete(&dir, name)?;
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
        let data = self.desktop.path.as_deref().and_then(Path::parent).ok_or("Missing user data directory")?;
        self.settings.profiles.data = Some(data.to_owned());
        self.pages.multi = self.desktop.flag("enable_multi_machine");
        self.settings.restore(data, &self.desktop.config, &mut self.editor.scene)?;
        if let Some(b) = &self.settings.bundle {
            self.editor.scene.artwork = settings::artwork(&self.root, b, &self.editor.scene.config);
            if b.printers.edited.is_none() {
                self.settings.profiles.wizard = Some(Wizard::default());
            }
        }
        Ok(())
    }
    pub fn wizard(&mut self, ctx: &Context) {
        let Some(mut w) = self.settings.profiles.wizard.take() else { return };
        let mut done = false;
        Modal::new(Id::new("setup")).show(ctx, |ui| {
            ui.set_width(550.);
            ui.heading(self.tr("Setup Wizard"));
            ui.label(self.tr("Printer Selection"));
            ui.add(TextEdit::singleline(&mut w.filter).hint_text(self.tr("Search")));
            let q = w.filter.to_lowercase();
            ui.columns(2, |cols| {
                ScrollArea::vertical().id_salt("brands").max_height(320.).show(&mut cols[0], |ui| {
                    for vendor in &self.settings.vendors {
                        if vendor == "OrcaFilamentLibrary" || vendor == "blacklist" {
                            continue;
                        }
                        if ui.selectable_label(w.vendor == *vendor, vendor).clicked() {
                            w.vendor.clone_from(vendor);
                            w.machine.clear();
                            w.error.clear();
                            let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
                            w.bundle = match PresetBundle::load_source_vendor(
                                &self.root.join("profiles"),
                                vendor,
                                true,
                                &mut context,
                            ) {
                                Ok(b) => Some(b),
                                Err(e) => {
                                    w.error = e.to_string();
                                    None
                                }
                            };
                        }
                    }
                });
                ScrollArea::vertical().id_salt("machines").max_height(320.).show(&mut cols[1], |ui| {
                    if let Some(b) = &w.bundle {
                        for p in b.printers.ordered().filter(|p| p.name.to_lowercase().contains(&q)) {
                            ui.selectable_value(&mut w.machine, p.name.clone(), &p.name);
                        }
                    }
                });
            });
            if !w.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &w.error);
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(!w.machine.is_empty(), Button::new(self.tr("Finish"))).clicked() {
                    match self.settings.install(
                        &mut self.desktop,
                        &self.root,
                        &w.vendor,
                        &w.machine,
                        &mut self.editor.scene,
                    ) {
                        Ok(()) => {
                            done = true;
                            self.fit = true;
                            self.editor.revision += 1;
                        }
                        Err(e) => w.error = e.to_string(),
                    }
                }
                if ui.button(self.tr("Cancel")).clicked() {
                    done = true;
                }
            });
        });
        if !done {
            self.settings.profiles.wizard = Some(w);
        }
    }
    pub fn refresh_profiles(&mut self) -> Result<()> {
        let b = self.settings.bundle.as_ref().ok_or("No preset selected")?;
        let next = b.full_config_secure()?;
        let artwork = settings::artwork(&self.root, b, &next);
        self.editor.edit(|s| {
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
            let dirty = coll.dirty_options();
            if !dirty.is_empty() {
                if !self.settings.profiles.transfer.contains_key(&kind) {
                    self.settings.profiles.modal = Some(Dialog::Unsaved(switch, kind, dirty.into_iter().collect()));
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
                    ui.heading(self.tr("Unsaved Changes"));
                    if let Some(b) = &self.settings.bundle {
                        let coll = b.collection(*kind);
                        if let Ok(p) = coll.selected()
                            && let Some(saved) = coll.find(&p.name)
                        {
                            ui.label(format!("{} → {}", p.name, switch.name));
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
                Dialog::Save(_, name, _) => {
                    ui.heading(self.tr("Save preset as"));
                    ui.text_edit_singleline(name);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!name.trim().is_empty(), Button::new(self.tr("Save"))).clicked() {
                            answer = Some("Save");
                        }
                        if ui.button(self.tr("Cancel")).clicked() {
                            answer = Some("Cancel");
                        }
                    });
                }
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
            (Dialog::Unsaved(s, k, mut keys), "Transfer" | "Discard") => {
                if answer == "Discard" {
                    keys.clear();
                }
                self.settings.profiles.transfer.insert(k, keys);
                self.choose(s, true)?;
            }
            (Dialog::Unsaved(s, k, keys), "Save") => {
                self.settings.profiles.modal = Some(Dialog::Save(k, String::new(), Some((s, keys))));
            }
            (Dialog::Save(k, name, next), "Save") => {
                let coll = self.settings.bundle.as_mut().unwrap().collection_mut(k);
                let original = coll.selected()?.clone();
                if let Some((_, keys)) = &next {
                    let mut filtered = coll.find(&original.name).ok_or("Unknown preset")?.config.clone();
                    filtered.apply_only(&original.config, keys.iter().map(String::as_str), true)?;
                    coll.edited.as_mut().unwrap().config = filtered;
                }
                if let Err(e) = self.settings.save_preset(&mut self.desktop, k, name.trim()) {
                    self.settings.bundle.as_mut().unwrap().collection_mut(k).edited = Some(original);
                    return Err(e);
                }
                if let Some((s, _)) = next {
                    self.choose(s, true)?;
                } else {
                    self.refresh_profiles()?;
                }
            }
            (Dialog::Delete(k, name), "Delete") => {
                self.settings.remove_preset(&mut self.desktop, k, &name)?;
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
                self.settings.profiles.wizard = Some(Wizard::default());
            }
            ui.menu_button(self.tr("Presets"), |ui| self.tools_menu(ui));
        });
        let Some(b) = self.settings.bundle.as_ref() else {
            return;
        };
        let mut action = None;
        let mut modal = None;
        for kind in Kind::ALL {
            let label = kind_name(kind);
            let coll = b.collection(kind);
            let dirty = !coll.dirty_options().is_empty();
            let rows = if kind == Kind::Filament { b.filament_names.len().max(1) } else { 1 };
            for slot in 0..rows {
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
                                let selected = if dirty && active { format!("{name} *") } else { name.into() };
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
                                        for p in coll.ordered() {
                                            if kind != Kind::Machine
                                                && b.printers.edited.as_ref().is_some_and(|m| !p.compatible_with(m))
                                            {
                                                continue;
                                            }
                                            if ui.selectable_label(p.name == name, &p.name).clicked() {
                                                action =
                                                    Some(Switch { kind, name: p.name.clone(), slot, physical: None });
                                            }
                                        }
                                    });
                            },
                        );
                        if let Some(p) = coll.edited.as_ref().filter(|_| active) {
                            if ui.small_button("↓").on_hover_text(self.cat.tr("Save preset as")).clicked() {
                                modal = Some(Dialog::Save(
                                    kind,
                                    if p.vendor.is_some() { format!("{name} - Copy") } else { name.into() },
                                    None,
                                ));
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
    use orca_config::Value;
    #[test]
    fn dirty_save_reload_delete_and_resize() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[])?);
        app.start_profiles()?;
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
        let c = b.full_config_secure()?;
        let mut next = c.clone();
        next.set("wall_loops", Value::Int(8))?;
        app.settings.sync_edits(&c, &next, Kind::Process)?;
        assert!(app.settings.bundle.as_ref().unwrap().prints.dirty_options().iter().any(|k| k == "wall_loops"));
        app.settings.save_preset(&mut app.desktop, Kind::Process, "Eight walls")?;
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
