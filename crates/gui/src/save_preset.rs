//! SavePresetDialog.cpp and Tab::save_preset: name checks, project presets, detaching and the
//! physical printer that follows a renamed printer preset.
use crate::controls::Tip;
use crate::{
    App,
    profiles::{AfterChanges, Dialog, kind_name},
};
use eframe::egui::*;
use orca_config::defs::Mode;
use orca_i18n::Language;
use orca_presets::{Kind, PresetBundle, Result};
use std::collections::BTreeSet;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const UNUSABLE: &str = "<>[]:/\\|?*\"";
const MODIFIED: &str = " (modified)";
/// First layer and other layer bed temperatures in the order of BedType.
const BEDS: [&str; 6] = ["cool", "eng", "hot", "textured", "textured_cool", "supertack"];

/// The preset change that waits for the save, with the options that are not saved.
pub type Next = Option<(AfterChanges, BTreeSet<String>)>;

#[derive(Clone, Copy, PartialEq)]
pub enum Physical {
    Change,
    Add,
    Switch,
}
impl Form {
    /// Save into the user folder under this name.
    pub fn named(kind: Kind, name: &str) -> Self {
        Self {
            kind,
            name: name.into(),
            project: false,
            detach: false,
            physical: Physical::Change,
            next: None,
            fresh: false,
        }
    }
}
pub struct Form {
    pub kind: Kind,
    pub name: String,
    pub project: bool,
    pub detach: bool,
    pub physical: Physical,
    pub next: Next,
    /// The name is to be selected.
    pub fresh: bool,
}
/// "Temperature Safety Check", shown before a filament is saved.
pub struct Warning {
    text: String,
    silence: bool,
    /// What to save, and whether that needs no name. Otherwise the settings close.
    save: Option<(Form, bool)>,
}

#[derive(Debug, PartialEq)]
pub enum Status {
    Valid,
    Warning(String),
    Invalid(String),
}

pub fn check_name(b: &PresetBundle, kind: Kind, name: &str, cat: &Language) -> Status {
    use Status::*;
    let tr = |s: &str| cat.tr(s).to_owned();
    let coll = b.collection(kind);
    if name.contains(|c| UNUSABLE.contains(c)) {
        return Invalid(format!("{}\n{} {UNUSABLE}", tr("Name is invalid;"), tr("illegal characters:")));
    }
    if name.contains(MODIFIED) {
        return Invalid(format!("{}\n{}\n\t{MODIFIED}", tr("Name is invalid;"), tr("illegal suffix:")));
    }
    if matches!(name, "Default Setting" | "Default Filament" | "Default Printer") {
        return Invalid(tr("Name is unavailable."));
    }
    let compatible = |p: &orca_presets::Preset| {
        kind == Kind::Machine
            || b.printers.edited.as_ref().is_none_or(|m| p.compatible_with(m))
                && (kind != Kind::Filament || b.prints.edited.as_ref().is_none_or(|m| p.compatible_with(m)))
    };
    let selected = coll.edited.as_ref().map_or("", |p| &p.name);
    if let Some(p) = coll.presets.get(name) {
        if p.vendor.is_some() {
            return Invalid(tr("Overwriting a system profile is not allowed."));
        }
        if name != selected {
            let text = if compatible(p) {
                "Preset \"%1%\" already exists."
            } else {
                "Preset \"%1%\" already exists and is incompatible with the current printer."
            };
            return Warning(format!(
                "{}\n{}",
                cat.tr(text).replace("%1%", name),
                tr("Please note that saving will overwrite the current preset.")
            ));
        }
    }
    if name.is_empty() {
        return Invalid(tr("The name field is not allowed to be empty."));
    }
    if name.contains(|c: char| c.is_ascii_control()) {
        return Invalid(format!("{}\n{}", tr("Name is invalid;"), tr("control characters are not allowed.")));
    }
    // Windows reserves its device names with any extension.
    let base = name.split('.').next().unwrap_or_default().trim_end_matches(' ').to_ascii_uppercase();
    let numbered = |p| base.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    if matches!(&*base, "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT") {
        return Invalid(tr("The name is a reserved system name."));
    }
    if name.len() > 230 || name.encode_utf16().count() > 150 {
        return Invalid(tr("The name is too long."));
    }
    if name.starts_with(' ') {
        return Invalid(tr("The name is not allowed to start with a space."));
    }
    if name.ends_with(' ') {
        return Invalid(tr("The name is not allowed to end with a space."));
    }
    let alias = coll.by_alias(name).find(|p| p.name == selected || compatible(p));
    if alias.is_some_and(|p| p.name != name) {
        return Invalid(tr("The name cannot be the same as a preset alias name."));
    }
    Valid
}

/// Pairs of first layer and other layer temperatures that are too far apart.
fn temperature_pairs(b: &PresetBundle, cat: &Language) -> Option<String> {
    let config = &b.filaments.edited.as_ref()?.config;
    let labels = config.def().get("curr_bed_type")?.enum_labels;
    let mut rules =
        vec![("Nozzle", "nozzle_temperature_initial_layer".to_owned(), "nozzle_temperature".to_owned(), 30)];
    for (bed, label) in BEDS.iter().zip(labels) {
        rules.push((label, format!("{bed}_plate_temp_initial_layer"), format!("{bed}_plate_temp"), 15));
    }
    let mut pairs = String::new();
    for (label, first, other, max) in rules {
        let value = |key: &str| config.ints(key).and_then(|v| v.first()).copied().filter(|&v| v > 0);
        let (Some(first), Some(other)) = (value(&first), value(&other)) else { continue };
        let delta = (first - other).abs();
        if delta > max {
            let text = cat.tr(
                " - %s:\n    %s first layer %d %s, other layers %d %s\n    %s max delta %d %s, current delta %d %s\n",
            );
            pairs.push_str(&fill(
                text,
                &[
                    cat.tr(label),
                    "•",
                    &first.to_string(),
                    "℃",
                    &other.to_string(),
                    "℃",
                    "•",
                    &max.to_string(),
                    "℃",
                    &delta.to_string(),
                    "℃",
                ],
            ));
        }
    }
    (!pairs.is_empty()).then(|| {
        [
            cat.tr("Some first-layer and other-layer temperature pairs exceed safety limits.\n"),
            cat.tr("\nInvalid pairs:\n"),
            &pairs,
            cat.tr("\nYou can go back to edit values, or continue if this is intentional."),
            cat.tr("\n\nContinue anyway?"),
        ]
        .concat()
    })
}
/// Put the values at the `%s` and `%d` places in turn.
fn fill(text: &str, values: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = text;
    for value in values {
        let Some(i) = [rest.find("%s"), rest.find("%d")].into_iter().flatten().min() else { break };
        out.push_str(&rest[..i]);
        out.push_str(value);
        rest = &rest[i + 2..];
    }
    out + rest
}

impl App {
    /// Tab::save_preset. A preset change saves the user's own preset under its name without asking.
    pub fn request_save(&mut self, kind: Kind, next: Next) -> Result<()> {
        let b = self.settings.bundle.as_ref().ok_or("No preset selected")?;
        let coll = b.collection(kind);
        let p = coll.selected()?;
        let own = p.vendor.is_none();
        let direct = own && next.is_some();
        let mut name =
            if own { p.name.clone() } else { format!("{} - {}", p.name, self.cat.context("PresetName", "Copy")) };
        if !direct && name.to_ascii_lowercase().ends_with(".ini") {
            name.truncate(name.len() - 4);
        }
        let project = coll.is_embedded(&p.name);
        let warning = self.temperature_warning(kind);
        let form = Form { kind, name, project, detach: false, physical: Physical::Change, next, fresh: true };
        if let Some(text) = warning {
            self.settings.profiles.modal =
                Some(Dialog::Temperatures(Warning { text, silence: false, save: Some((form, direct)) }));
            Ok(())
        } else if direct {
            self.finish_save(form)
        } else {
            self.settings.profiles.modal = Some(Dialog::Save(form));
            Ok(())
        }
    }
    pub fn answer_temperatures(&mut self, w: Warning, answer: &str) -> Result<()> {
        if w.silence
            && let Some(b) = &self.settings.bundle
        {
            let name = b.filaments.selected()?.name.clone();
            self.settings.profiles.silenced.insert(name);
        }
        if answer != "Continue" {
            return Ok(());
        }
        match w.save {
            None => self.close_params(),
            Some((form, true)) => return self.finish_save(form),
            Some((form, false)) => self.settings.profiles.modal = Some(Dialog::Save(form)),
        }
        Ok(())
    }
    /// `Tab::validate_filament_temperature_pairs`
    fn temperature_warning(&self, kind: Kind) -> Option<String> {
        let b = self.settings.bundle.as_ref().filter(|b| kind == Kind::Filament && b.filaments.current_is_dirty())?;
        let silenced = self.settings.profiles.silenced.contains(&b.filaments.edited.as_ref()?.name);
        if silenced { None } else { temperature_pairs(b, &self.cat) }
    }
    /// Closes the window with the settings of the printer or a filament, after a question about its temperatures.
    pub fn leave_params(&mut self) {
        let filament = self.settings.tab == "Filament";
        match self.temperature_warning(if filament { Kind::Filament } else { Kind::Machine }) {
            None => self.close_params(),
            Some(text) => {
                let warning = Warning { text, silence: false, save: None };
                self.settings.profiles.modal = Some(Dialog::Temperatures(warning));
            }
        }
    }
    /// `Plater::normalize_bed_types`: a printer for one type of bed has none of its own for a plate.
    pub fn normalize_beds(&mut self) {
        let scene = &mut self.editor.scene;
        if scene.config.bool("support_multi_bed_types") == Some(true) {
            return;
        }
        let set = |c: &orca_config::DynamicConfig| c.int("curr_bed_type").is_some_and(|bed| bed != 0);
        if !scene.plates.plates.iter().any(|p| set(&p.config)) || self.printer_kind(&self.editor.scene.config).0 {
            return;
        }
        for plate in &mut self.editor.scene.plates.plates {
            plate.config.remove("curr_bed_type");
        }
        self.editor.revision += 1;
        let text = self.tr("The selected printer does not support multiple bed types.\nBed type overrides were reset to the global bed type.");
        self.settings.profiles.modal = Some(Dialog::Note { title: "Plate bed types reset".into(), text, then: None });
    }
    pub fn finish_save(&mut self, form: Form) -> Result<()> {
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        if let Status::Invalid(text) = check_name(b, form.kind, &form.name, &self.cat) {
            return Err(text.into());
        }
        let coll = b.collection_mut(form.kind);
        let original = coll.selected()?.clone();
        if let Some((_, keys)) = &form.next {
            let mut filtered = original.config.clone();
            let saved = &coll.find(&original.name).ok_or("Unknown preset")?.config;
            filtered.apply_only(saved, keys.iter().map(String::as_str), true)?;
            coll.edited.as_mut().unwrap().config = filtered;
        }
        if let Err(e) = self.settings.save_preset(&form) {
            self.settings.bundle.as_mut().unwrap().collection_mut(form.kind).edited = Some(original);
            return Err(e);
        }
        // The preset may be overwritten without changing the active options.
        if form.project {
            self.editor.revision += 1;
        }
        self.settings.persist(&mut self.desktop)?;
        match form.next {
            Some((AfterChanges::Select(s), _)) => self.choose(s, true),
            Some((AfterChanges::SyncAms(trays), _)) => {
                self.refresh_profiles()?;
                self.open_ams_sync(trays);
                Ok(())
            }
            None => self.refresh_profiles(),
        }
    }
    pub fn save_form(&self, ui: &mut Ui, form: &mut Form) -> Option<&'static str> {
        let b = self.settings.bundle.as_ref()?;
        let coll = b.collection(form.kind);
        crate::controls::title(ui, self.tr("Save preset"));
        ui.set_width(360.);
        ui.spacing_mut().item_spacing.y = 5.;
        ui.label(self.tr("Save %s as").replace("%s", self.cat.tr(kind_name(form.kind))));
        let edit = crate::controls::field(ui, &mut form.name, 360.);
        if std::mem::take(&mut form.fresh) {
            crate::controls::select_all(ui, &edit, &form.name);
        }
        let status = check_name(b, form.kind, &form.name, &self.cat);
        if let Status::Warning(text) | Status::Invalid(text) = &status {
            ui.colored_label(Color32::from_rgb(255, 111, 0), text);
        }
        let printer = b.physical_printers.selected_full_name();
        if form.kind == Kind::Machine
            && let Some((label, old)) = printer.split_once(" * ")
            && old != form.name
        {
            let fill = |s: &str| self.tr(s).replace("%1%", label).replace("%2%", old).replace("%3%", &form.name);
            ui.strong(fill("Printer \"%1%\" is selected with preset \"%2%\""));
            ui.group(|ui| {
                ui.strong(
                    self.tr("Please choose an action with \"%1%\" preset after saving.").replace("%1%", &form.name),
                );
                let choices = [
                    (Physical::Change, fill("For \"%1%\", change \"%2%\" to \"%3%\" ")),
                    (
                        Physical::Add,
                        self.tr("For \"%1%\", add \"%2%\" as a new preset")
                            .replace("%1%", label)
                            .replace("%2%", &form.name),
                    ),
                    (Physical::Switch, self.tr("Simply switch to \"%1%\"").replace("%1%", &form.name)),
                ];
                for (value, text) in choices {
                    crate::controls::radio_value(ui, &mut form.physical, value, text);
                }
            });
        }
        // An existing preset stays where it is.
        let mut project = form.project;
        let existing = coll.presets.contains_key(&form.name);
        if existing {
            project = coll.is_embedded(&form.name);
        }
        ui.add_space(14.);
        ui.add_enabled_ui(!existing, |ui| {
            ui.spacing_mut().item_spacing.y = 12.;
            crate::controls::radio_value(ui, &mut project, false, self.tr("User Preset"));
            crate::controls::radio_value(ui, &mut project, true, self.tr("Preset Inside Project"));
        });
        form.project = project;
        ui.add_space(8.);
        if self.desktop.effective_mode() == Mode::Develop
            && let Ok(p) = coll.selected()
        {
            let parent = if p.vendor.is_some() { &p.name } else { p.inherits() };
            let text = if parent.is_empty() { "Save without parent" } else { "Detach from parent" };
            crate::controls::tick(ui, &mut form.detach, self.tr(text)).tip(self.tr("Copies all inherited values from the parent into this preset and removes the parent relationship. Presets compatible only with the parent may become unsupported."));
            if parent.is_empty() {
                ui.weak(self.tr("Unique preset")).tip(self.tr("This preset does not inherit from another preset."));
            } else {
                ui.weak(parent).tip(self.tr("Parent preset"));
            }
        }
        let valid = !matches!(status, Status::Invalid(_));
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let mut answer = (valid && enter).then_some("OK");
        crate::controls::answers(ui, |ui| {
            if crate::controls::main(ui, valid, self.tr("OK")).clicked() {
                answer = Some("OK");
            }
            if crate::controls::other(ui, true, self.tr("Cancel")).clicked() {
                answer = Some("Cancel");
            }
        });
        answer
    }
    pub fn temperature_form(&self, ui: &mut Ui, w: &mut Warning) -> Option<&'static str> {
        crate::controls::title(ui, self.tr("Temperature Safety Check"));
        ui.label(&w.text);
        crate::controls::tick(ui, &mut w.silence, self.tr("Don't warn again for this preset"));
        crate::controls::answers(ui, |ui| {
            if crate::controls::main(ui, true, self.tr("Continue")).clicked() {
                Some("Continue")
            } else {
                crate::controls::other(ui, true, self.cat.context("Navigation", "Back")).clicked().then_some("Cancel")
            }
        })
    }
}

impl crate::settings::Settings {
    pub fn save_preset(&mut self, form: &Form) -> Result<()> {
        let b = self.bundle.as_mut().ok_or("No preset selected")?;
        let (kind, name) = (form.kind, &form.name);
        let old = b.collection(kind).selected()?.clone();
        // A copy of a system filament must not be allowed for all printers by accident.
        if kind == Kind::Filament
            && old.vendor.is_some()
            && let Some(p) = &b.printers.edited
        {
            let base = if p.vendor.is_none() && !p.inherits().is_empty() { p.inherits() } else { &p.name };
            let base = vec![base.to_owned()];
            let config = &mut b.filaments.edited.as_mut().unwrap().config;
            if config.strings("compatible_printers").is_some_and(<[_]>::is_empty) {
                config.insert("compatible_printers", orca_config::Value::Strings(base));
            }
        }
        let dir = self.profiles.user.join(kind.name());
        let coll = b.collection_mut(kind);
        let existed = coll.presets.contains_key(name);
        if form.project {
            coll.save_in_project(name, VERSION, form.detach)?;
        } else {
            coll.save_current_preset(&dir, name, VERSION, form.detach)?;
            coll.mark_sync(&dir, name, if existed { "update" } else { "create" })?;
        }
        if kind == Kind::Filament {
            for item in &mut b.filament_names {
                if item == &old.name {
                    item.clone_from(name);
                }
            }
        }
        let full = b.physical_printers.selected_full_name();
        if kind == Kind::Machine
            && let Some((label, preset)) = full.split_once(" * ")
            && preset != name
        {
            if form.physical == Physical::Switch {
                b.physical_printers.unselect();
            } else {
                let mut printer = b.physical_printers.printers()[label].clone();
                if form.physical == Physical::Change {
                    printer.preset_names.remove(preset);
                }
                if printer.preset_names.insert(name.clone()) {
                    let dir =
                        self.profiles.data.as_ref().ok_or("Missing user data directory")?.join("physical_printer");
                    b.physical_printers.save(&dir, label, printer, None)?;
                }
                b.physical_printers.select(&format!("{label} * {name}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
