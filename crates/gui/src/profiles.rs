//! Desktop preset lifecycle. Only installed selections are persisted.
//! Project geometry, secrets and the active project's overrides stay separate.
use crate::controls::{Modal, Tip};
use crate::{
    App,
    changes::Table,
    desktop::Desktop,
    guide::Page,
    look,
    settings::{self, Settings},
};
use eframe::egui::*;
use orca_config::{DynamicConfig, variants::FILAMENT};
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
    /// What the Compare dialog still has to copy.
    pub copies: std::collections::VecDeque<crate::compare::Copied>,
    pub filament: usize,
    pub wizard: Option<crate::guide::Guide>,
    pub flush: bool,
    /// How many colours new filaments have had.
    pub colours: usize,
    /// Whether the flushing volumes are not the calculated ones, at a revision of the project.
    pub flush_changed: Option<(u64, bool)>,
    /// The mode that is selected in its open dialog
    pub purge_mode: Option<orca_config::enums::PrimeVolumeMode>,
    pub picker: Option<crate::colour::Picker>,
    pub mix: Option<crate::mixed_dialog::Mixed>,
    pub decompose: Option<crate::colour::decompose_dialog::Decompose>,
    pub question: Option<crate::filaments::Question>,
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
    Unsaved(AfterChanges, Kind, Table),
    Copy(crate::tool_switch::Copy),
    /// A message with a single button.
    Note {
        title: std::borrow::Cow<'static, str>,
        text: String,
        /// What was open before the note.
        then: Option<Box<Dialog>>,
    },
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
/// Whether a changed element of a list still fits a printer with other nozzles (`TabFilament::init_options_list`).
fn any_nozzle(kind: Kind, key: &str) -> bool {
    match crate::changes::split(key) {
        (name, Some(_)) => kind == Kind::Filament && !FILAMENT.keys.contains(&name),
        _ => true,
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
        let first = crate::changes::first_column(c, kind, slot);
        let variants = kind == Kind::Filament && c.get(FILAMENT.id).is_some();
        for k in old.diff(c) {
            let Some(src) = c.get(&k) else { continue };
            let Some(dst) = p.config.get_mut(&k) else { continue };
            if variants && FILAMENT.keys.contains(&k.as_str()) {
                for i in 0..dst.len().unwrap_or_default() {
                    dst.set_at(src, i, first + i)?;
                }
            } else if kind == Kind::Filament && src.len().is_some_and(|n| n > 1) && dst.len() == Some(1) {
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
    /// Takes what a user changed in the project since `old` into the selected preset.
    pub fn sync_edits(&mut self, old: &DynamicConfig, kind: Kind) -> Result<()> {
        self.settings.sync_edits(old, &self.editor.scene.config, kind)?;
        let Some(b) = &self.settings.bundle else { return Ok(()) };
        b.list_changes(&mut self.editor.scene.config)
    }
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
            self.correct_loaded_presets(&Kind::ALL);
        }
        Ok(())
    }
    pub fn refresh_profiles(&mut self) -> Result<()> {
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        b.limit_purge_mode();
        crate::filaments::blend_mixes(b);
        let mut next = b.full_config_secure()?;
        let switched = self.editor.scene.config.string("printer_settings_id") != next.string("printer_settings_id");
        if !switched && let Some(stats) = self.editor.scene.config.get("extruder_nozzle_stats") {
            next.insert("extruder_nozzle_stats", stats.clone());
        }
        crate::nozzles::seed(&mut next);
        let before = self.editor.scene.plates.shapes.bed.clone();
        let artwork = settings::artwork(&self.root, b, &next);
        let count = b.filament_names.len();
        self.editor.configure_fields(|s| {
            s.plates.plates.iter_mut().for_each(|p| p.update_first_layer_print_sequence(count));
            s.config = next;
            s.artwork = artwork;
            if switched {
                s.apply_bed()?;
                s.default_towers(0, false)
            } else {
                s.refresh_bed()
            }
        })?;
        self.tower_notices();
        if self.editor.scene.plates.shapes.bed != before {
            self.fit = Some(crate::camera::Fit::Bed);
        }
        if self.settings.tab != "Printer" {
            self.normalize_beds();
        }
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
        let switched = b.printers.edited.as_ref().is_none_or(|p| p.name != selected);
        let mut changes = Vec::new();
        // Another process also takes the changes of a filament that does not fit it.
        let misfit = switch.kind == Kind::Process
            && b.prints.find(&switch.name).zip(b.filaments.edited.as_ref()).is_some_and(|(p, f)| !f.compatible_with(p));
        for kind in Kind::ALL {
            if switch.kind != Kind::Machine && switch.kind != kind && !(misfit && kind == Kind::Filament) {
                continue;
            }
            let coll = b.collection(kind);
            if coll.current_is_dirty() {
                if !self.settings.profiles.transfer.contains_key(&kind) {
                    self.settings.profiles.modal = Some(Dialog::Unsaved(
                        AfterChanges::Select(switch),
                        kind,
                        Table::unsaved(b, &[kind], &self.cat),
                    ));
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
                    let visible =
                        |p: &orca_presets::Preset| p.vendor.is_none() || crate::guide::has_filament(&self.desktop, p);
                    b.select_visible_printer(&switch.name, visible)?;
                }
                b.restore_nozzle_volumes(&self.desktop.config)?;
                b.restore_bed(&self.desktop.config)?;
                if let Some(full) = switch.physical {
                    b.physical_printers.select(&full);
                } else {
                    b.physical_printers.unselect();
                }
            }
            Kind::Process => {
                b.prints.select(&switch.name, true)?;
                b.update_compatible_filaments(|p| p.vendor.is_none() || crate::guide::has_filament(&self.desktop, p))?;
            }
            Kind::Filament => {
                b.filaments.select(&switch.name, true)?;
                *b.filament_names.get_mut(switch.slot).ok_or("Missing filament")? = switch.name;
                crate::filaments::take_default_colour(b, switch.slot);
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
        match switch.kind {
            Kind::Filament => self.auto_flush(&["all"], Some(switch.slot), None)?,
            Kind::Machine if switched => self.auto_flush(&["all"], None, None)?,
            _ => {}
        }
        let kinds = if switch.kind == Kind::Machine { &Kind::ALL[..] } else { std::slice::from_ref(&switch.kind) };
        self.correct_loaded_presets(kinds);
        self.plugins.event("PresetSelected", &selected);
        Ok(())
    }
    pub(super) fn correct_loaded_presets(&mut self, kinds: &[Kind]) {
        self.finish_preset_load(crate::update::PresetLoad {
            before: self.editor.scene.config.clone(),
            kinds: kinds.to_vec(),
            history: Vec::new(),
        });
    }
    pub(super) fn finish_preset_load(&mut self, load: crate::update::PresetLoad) {
        self.settings.preset_load = None;
        if !load.before.diff(&self.editor.scene.config).is_empty() {
            return;
        }
        let scene = &self.editor.scene;
        let before = &scene.config;
        let (bambu, wrapping) = self.printer_kind(before);
        let context = crate::update::Context {
            global: true,
            bambu,
            previous: before,
            filaments: before.strings("filament_settings_id").map_or(1, |v| v.len().max(1)),
            variable: scene.model.objects.iter().any(|o| o.layer_height_profile.get().len() > 4),
            wrapping,
            simple: false,
            types: vec![],
        };
        match load.correct(&context, self.settings.profiles.filament) {
            Err(prompt) => self.settings.preset_load = Some((load, prompt)),
            Ok(result) if result.changes.is_empty() => {}
            Ok(crate::update::CorrectedPresets { config, changes }) => {
                let result = self.editor.configure_fields(|scene| {
                    scene.config = config;
                    Ok(())
                });
                if let Err(error) = result {
                    self.message = error;
                    return;
                }
                for (kind, old) in changes {
                    if let Err(error) = self.settings.sync_edits(&old, &self.editor.scene.config, kind) {
                        self.message = error.to_string();
                    }
                }
                if let Some(bundle) = &self.settings.bundle
                    && let Ok(full) = bundle.full_config_secure()
                {
                    let config = &mut self.editor.scene.config;
                    if let Some(differences) = full.get("different_settings_to_system") {
                        config.insert("different_settings_to_system", differences.clone());
                    } else {
                        config.remove("different_settings_to_system");
                    }
                }
            }
        }
    }
    pub fn profile_dialog(&mut self, ctx: &Context) {
        self.wizard(ctx);
        let Some(mut dialog) = self.settings.profiles.modal.take() else { return };
        let mut answer = None;
        let modal = Modal::new(Id::new("preset change")).show(ctx, |ui| {
            if !matches!(dialog, Dialog::Unsaved(AfterChanges::Select(_), ..) | Dialog::Copy(_)) {
                ui.set_max_width(430.);
            }
            match &mut dialog {
                Dialog::Unsaved(AfterChanges::SyncAms(_), ..) => {
                    let text = "Synchronizing AMS filaments will discard your modified but unsaved filament presets.\nAre you sure you want to continue?";
                    ui.label(RichText::new(self.tr(text)).size(look::TEXT));
                    let yes = crate::release_dialogs::confirmation_buttons(ui, &self.tr("Yes"), &self.tr("No"));
                    answer = yes.map(|yes| if yes { "Discard" } else { "Cancel" });
                }
                Dialog::Unsaved(AfterChanges::Select(switch), kind, table) => {
                    answer = self.unsaved_form(ui, switch, *kind, table);
                }
                Dialog::Copy(copy) => answer = copy.show(ui, &self.cat),
                Dialog::Note { title, text, .. } => {
                    crate::controls::title(ui, self.tr(title));
                    ui.label(RichText::new(text.as_str()).size(look::TEXT));
                    let ok = crate::release_dialogs::dialog_buttons(ui, &[(&self.tr("OK"), true)], 0);
                    answer = ok.map(|_| "Cancel");
                }
                Dialog::Temperatures(w) => answer = self.temperature_form(ui, w),
                Dialog::Save(form) => answer = self.save_form(ui, form),
                Dialog::Delete(_, name) => {
                    crate::controls::title(ui, self.tr("Delete preset"));
                    ui.label(name.as_str());
                    crate::controls::answers(ui, |ui| {
                        if crate::controls::main(ui, true, self.tr("Delete")).clicked() {
                            answer = Some("Delete");
                        }
                        if crate::controls::other(ui, true, self.tr("Cancel")).clicked() {
                            answer = Some("Cancel");
                        }
                    });
                }
            }
        });
        if modal.should_close() {
            answer = Some("Cancel");
        }
        let Some(answer) = answer else {
            self.settings.profiles.modal = Some(dialog);
            return;
        };
        let mut done = self.answer_profile(dialog, answer);
        if self.settings.profiles.modal.is_none() {
            done = done.and_then(|()| self.continue_copies());
        }
        if let Err(e) = done {
            self.message = e.to_string();
        }
    }
    /// Whether a printer has other extruders than the present one.
    fn other_variants(&self, name: &str) -> bool {
        let Some(printers) = self.settings.bundle.as_ref().map(|b| &b.printers) else { return false };
        let variants = |p: &orca_presets::Preset| p.config.strings("printer_extruder_variant").map(<[String]>::to_vec);
        printers.find(name).map(variants) != printers.edited.as_ref().map(variants)
    }
    /// `UnsavedChangesDialog` before another preset is selected.
    fn unsaved_form(&mut self, ui: &mut Ui, switch: &Switch, kind: Kind, table: &mut Table) -> Option<&'static str> {
        let icon = self.icon("compare");
        let wiki = self.icon("toolbar_wiki");
        let coll = self.settings.bundle.as_ref()?.collection(kind);
        let old = coll.edited.as_ref()?;
        // Another printer, or a filament of another material, takes no changes.
        let material = |p: &orca_presets::Preset| p.config.strings("filament_type").and_then(|t| t.first().cloned());
        let transfers = kind != switch.kind
            || kind == Kind::Process
            || kind == Kind::Filament && coll.find(&switch.name).map(material) == Some(material(old));
        crate::controls::title(ui, self.tr("Transfer or discard changes"));
        crate::controls::keep_margin(ui);
        let mut text = self.tr("You have changed some settings of preset \"%1%\".").replacen("%1%", &old.name, 1);
        text += &self.tr(if transfers {
            "\nYou can save or discard the preset values you have modified, or choose to transfer the values you have modified to the new preset."
        } else {
            "\nYou can save or discard the preset values you have modified."
        });
        let small = look::TEXT * 13. / 14.;
        let look = look::Look::of(ui);
        table.show(ui, &self.cat, icon, |ui| {
            ui.add(Label::new(RichText::new(text).size(small).color(look.text)).wrap());
            ui.add_space(12.);
        });
        ui.add_space(15.);
        let words = ["Transfer", "Discard", "Save"].map(|w| self.tr(w));
        let first = usize::from(!transfers);
        let buttons: Vec<_> = words[first..].iter().map(|w| (w.as_str(), true)).collect();
        let hint = self.tr("Wiki Guide");
        let clicked =
            crate::release_dialogs::dialog_footer(ui, &buttons, if transfers { 0 } else { usize::MAX }, |ui| {
                const URL: &str = "https://www.orcaslicer.com/wiki/transfer_discard_changes";
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(24.), Sense::click());
                ui.painter().circle_filled(rect.center(), 12., look.accent());
                if let Some(icon) = wiki {
                    icon.paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(15.)));
                }
                if r.tip(format!("{hint}\n{URL}")).clicked() {
                    ui.ctx().open_url(OpenUrl::new_tab(URL));
                }
            });
        clicked.map(|i| ["Transfer", "Discard", "Save"][i + first])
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
            (Dialog::Unsaved(AfterChanges::Select(s), k, table), "Transfer" | "Discard") => {
                let mut keys = if answer == "Transfer" { table.keys(true) } else { BTreeSet::new() };
                let lost = s.kind == Kind::Machine && self.other_variants(&s.name) && {
                    let all = keys.len();
                    keys.retain(|key| any_nozzle(k, key));
                    keys.len() < all
                };
                self.settings.profiles.transfer.insert(k, keys);
                self.choose(s, true)?;
                if lost {
                    let text = "Switching to a printer with different extruder types or numbers will discard or reset changes to extruder or multi-nozzle-related parameters.";
                    let text = self.tr(text);
                    let then = self.settings.profiles.modal.take().map(Box::new);
                    self.settings.profiles.modal =
                        Some(Dialog::Note { title: "Use Modified Value".into(), text, then });
                }
            }
            (Dialog::Unsaved(s, k, table), "Save") => self.request_save(k, Some((s, table.keys(false))))?,
            (Dialog::Note { then, .. }, _) => self.settings.profiles.modal = then.map(|d| *d),
            (Dialog::Copy(copy), "Yes") => copy.apply(self)?,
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

impl App {}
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
    fn only_values_of_a_nozzle_are_lost_with_another_printer() {
        assert!(any_nozzle(Kind::Filament, "hot_plate_temp#0") && any_nozzle(Kind::Filament, "filament_start_gcode#0"));
        assert!(!any_nozzle(Kind::Filament, "filament_flow_ratio#0"));
        assert!(any_nozzle(Kind::Process, "layer_height") && !any_nozzle(Kind::Process, "outer_wall_speed#1"));
    }
    #[test]
    fn edits_of_the_second_filament_reach_its_own_columns() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut app = crate::preset_dialogs::tests::test_app(temp.path())?;
        let settings = &mut app.settings;
        settings.profiles.filament = 1;
        let own = settings.bundle.as_mut().unwrap().filaments.edited.as_mut().unwrap();
        own.config.insert("filament_flow_ratio", Value::Floats(vec![0.9, 0.8]));
        let mut old = DynamicConfig::default();
        old.insert("filament_self_index", Value::Ints(vec![1, 1, 2, 2]));
        old.insert("filament_flow_ratio", Value::Floats(vec![1., 1.1, 0.9, 0.8]));
        let mut new = old.clone();
        new.insert("filament_flow_ratio", Value::Floats(vec![1., 1.1, 0.9, 0.7]));
        settings.sync_edits(&old, &new, Kind::Filament)?;
        let own = settings.bundle.as_ref().unwrap().filaments.edited.as_ref().unwrap();
        assert_eq!(own.config.floats("filament_flow_ratio"), Some(&[0.9, 0.7][..]));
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
    fn a_project_lists_changes_from_the_system_preset() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut app = App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[])?);
        app.start_profiles()?;
        local_profiles(&mut app)?;
        let prints = &mut app.settings.bundle.as_mut().unwrap().prints;
        let mut system = prints.selected()?.clone();
        system.name = "System".into();
        system.vendor = Some("Vendor".into());
        prints.presets.insert(system.name.clone(), system);
        prints.select("System", true)?;
        let c = app.settings.bundle.as_ref().unwrap().full_config_secure()?;
        assert!(!c.has("different_settings_to_system"));
        let edit = |app: &mut App, loops: i32| {
            let old = app.editor.scene.config.clone();
            app.editor.scene.config.set("wall_loops", Value::Int(loops))?;
            app.sync_edits(&old, Kind::Process)
        };
        let loops = c.int("wall_loops").unwrap();
        app.editor.scene.config = c;
        edit(&mut app, 8)?;
        let changes = app.editor.scene.config.strings("different_settings_to_system").unwrap();
        assert_eq!(changes, ["wall_loops", "", ""]);
        edit(&mut app, loops)?;
        assert!(!app.editor.scene.config.has("different_settings_to_system"));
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
