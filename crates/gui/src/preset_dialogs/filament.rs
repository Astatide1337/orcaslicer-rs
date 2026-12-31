//! CreateFilamentPresetDialog of CreatePresetsDialog.cpp.
use super::*;
use crate::guide;
use orca_presets::Preset;
use std::{cell::Cell, collections::BTreeMap};

pub(super) const BY_FILAMENT: &str = "Create Based on Current Filament";
const BY_PRESET: &str = "Copy Current Filament Preset ";
const EDIT_NOTE: &str = "Please go to filament settings to edit your presets if you need to.\nPlease note that nozzle temperature, hot bed temperature, and maximum volumetric speed each have a significant impact on printing quality. Please set them carefully.";

fn vendors() -> Vec<&'static str> {
    let mut all: Vec<_> = include_str!("vendors.tsv").lines().collect();
    all.sort_by_key(|name| name.to_lowercase());
    all
}

/// A printer with its box, and the presets a new one can be copied from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub printer: String,
    pub presets: Vec<String>,
    pub chosen: usize,
    pub on: bool,
}

#[derive(Default)]
pub(crate) struct Filament {
    /// "Can't find vendor I want".
    pub custom: bool,
    pub vendor: String,
    pub custom_vendor: String,
    pub material: String,
    pub serial: String,
    /// "Copy Current Filament Preset", in place of the current filament.
    pub copy: bool,
    pub base: String,
    pub rows: Vec<Row>,
    pub listed: Option<(bool, String, String)>,
    /// 1: a name in use was accepted. 2: so was writing over presets.
    pub asked: Cell<u8>,
}

/// What the lists are made from: the presets that show, by `get_all_filament_presets`.
pub(crate) struct Shown<'a> {
    bundle: &'a PresetBundle,
    printers: Vec<&'a str>,
    filaments: Vec<&'a Preset>,
}

impl<'a> Shown<'a> {
    pub fn new(bundle: &'a PresetBundle, desktop: &crate::desktop::Desktop) -> Self {
        let installed = guide::is_installed(desktop);
        let printers = bundle.printers.ordered().filter(|p| p.vendor.is_none() || installed(p));
        let filaments = bundle.filaments.ordered().filter(|p| {
            !p.filament_id.is_empty()
                && p.filament_id != "null"
                && (p.vendor.is_none() || guide::has_filament(desktop, p))
        });
        Self { bundle, printers: printers.map(|p| p.name.as_str()).collect(), filaments: filaments.collect() }
    }

    /// The materials of every filament, whether it shows or not.
    fn materials(&self) -> BTreeSet<&'a str> {
        let all = self.bundle.filaments.ordered().filter(|p| !p.filament_id.is_empty());
        all.filter_map(material).collect()
    }

    fn printers_of(&self, p: &'a Preset) -> Vec<&'a str> {
        match p.config.strings("compatible_printers").filter(|v| !v.is_empty()) {
            None => self.printers.clone(),
            Some(named) => named.iter().map(String::as_str).filter(|name| self.printers.contains(name)).collect(),
        }
    }

    /// `get_filament_preset_choices`: each filament of a material with the presets that are its own.
    pub fn choices(&self, wanted: &str) -> Vec<(String, Vec<&'a Preset>)> {
        let mut groups = BTreeMap::<&str, Vec<&Preset>>::new();
        for &p in self.filaments.iter().filter(|p| p.inherits().is_empty() && material(p) == Some(wanted)) {
            groups.entry(&p.filament_id).or_default().push(p);
        }
        let mut choices: Vec<(String, Vec<&Preset>)> = vec![];
        let mut suffix = 0;
        for presets in groups.into_values() {
            let mut name = alias(&presets[0].name).to_owned();
            if choices.iter().any(|(taken, _)| *taken == name) {
                suffix += 1;
                name = format!("{name}_{suffix}");
            }
            choices.push((name, presets));
        }
        choices
    }

    pub fn rows(&self, copy: bool, wanted: &str, base: &str) -> Vec<Row> {
        let mut rows: Vec<Row> = vec![];
        if copy {
            let mut machines = BTreeMap::<&str, Vec<String>>::new();
            for &p in &self.filaments {
                // A preset made from another one is of its parent's material.
                let parent = self.bundle.filaments.find(p.inherits());
                if material(parent.unwrap_or(p)) != Some(wanted) {
                    continue;
                }
                for printer in self.printers_of(p) {
                    machines.entry(printer).or_default().push(p.name.clone());
                }
            }
            rows.extend(machines.into_iter().map(|(printer, presets)| Row {
                printer: printer.to_owned(),
                presets,
                chosen: 0,
                on: false,
            }));
        } else if let Some((_, presets)) = self.choices(wanted).into_iter().find(|(name, _)| name == base) {
            for p in presets {
                rows.extend(self.printers_of(p).into_iter().map(|printer| Row {
                    printer: printer.to_owned(),
                    presets: vec![p.name.clone()],
                    chosen: 0,
                    on: false,
                }));
            }
        }
        rows.sort_by(|a, b| by_nozzle(&a.printer, &b.printer));
        rows
    }
}

fn material(p: &Preset) -> Option<&str> {
    p.config.strings("filament_type").and_then(|v| v.first()).map(String::as_str)
}

fn alias(name: &str) -> &str {
    name.split(" @").next().unwrap_or(name)
}

/// `sort_printer_by_nozzle`: 0.4 first, then the sizes nearest to it.
fn by_nozzle(a: &str, b: &str) -> std::cmp::Ordering {
    let size = |name: &str| name.split_once(" nozzle")?.0.rsplit(' ').next()?.parse::<f64>().ok();
    match (size(a), size(b)) {
        (Some(x), Some(y)) if x != y => {
            let far = |v: f64| ((v - 0.4).abs() * 1000.).round() as i64;
            far(x).cmp(&far(y)).then(x.total_cmp(&y))
        }
        _ => a.cmp(b),
    }
}

/// `remove_special_key`.
fn cleaned(text: &str) -> String {
    text.replace(['\n', '\t', '\r', '\u{b}', '@', ';'], "")
}

impl Filament {
    /// The name of the new filament, or what the original says is wrong.
    pub fn name(&self) -> std::result::Result<String, &'static str> {
        let vendor = if self.custom { &self.custom_vendor } else { &self.vendor };
        if vendor.is_empty() {
            return Err(if self.custom {
                "Custom vendor missing; please input custom vendor."
            } else {
                "Vendor is not selected; please reselect vendor."
            });
        }
        if self.custom && (vendor == "Bambu" || vendor == "Generic") {
            return Err("\"Bambu\" or \"Generic\" cannot be used as a Vendor for custom filaments.");
        }
        if self.material.is_empty() {
            return Err("Filament type is not selected, please reselect type.");
        }
        if self.serial.is_empty() {
            return Err("Filament serial missing; please input serial.");
        }
        let (vendor, serial) = (cleaned(vendor), cleaned(&self.serial));
        if vendor.is_empty() || serial.is_empty() {
            return Err(
                "There may be disallowed characters in the vendor or serial input of the filament. Please delete and re-enter.",
            );
        }
        let (vendor, serial) = (vendor.trim(), serial.trim());
        if vendor.is_empty() || serial.is_empty() {
            return Err("All inputs in the custom vendor or serial are spaces. Please re-enter.");
        }
        if self.custom && vendor.chars().all(|c| c.is_ascii_digit()) {
            return Err("The vendor cannot be a number; please re-enter.");
        }
        let material = if self.material == "PLA-AERO" { "PLA Aero" } else { &self.material };
        Ok(format!("{vendor} {material} {serial}"))
    }

    pub fn save(&self, app: &mut App) -> Result<()> {
        let tr = |app: &App, text: &str| app.cat.tr(text).to_owned();
        let name = self.name().map_err(|e| tr(app, e))?;
        let chosen: Vec<_> = self.rows.iter().filter(|row| row.on).collect();
        if chosen.is_empty() {
            return Err(tr(app, "You have not selected a printer or preset yet. Please select at least one.").into());
        }
        let vendor = cleaned(if self.custom { &self.custom_vendor } else { &self.vendor }).trim().to_owned();
        let user = app.settings.profiles.user.join(Kind::Filament.name());
        let b = app.settings.bundle.as_ref().ok_or("No preset selected")?;
        if b.filaments.current_is_dirty() {
            return Err("Save or discard your changes before creating a preset.".into());
        }
        if self.asked.get() < 1 && b.filaments.ordered().any(|p| p.alias == name) {
            self.asked.set(1);
            let question = "The Filament name %s you created already exists.\nIf you continue, the preset created will be displayed with its full name. Do you want to continue?";
            return Err(tr(app, question).replace("%s", &name).into());
        }
        let mut new = vec![];
        for row in chosen {
            let source = row.presets.get(row.chosen).and_then(|p| b.filaments.find(p)).ok_or("Unknown preset")?;
            let label = format!("{name} @{}", row.printer);
            if label.contains(['/', '\\', '\0']) {
                return Err("Invalid preset name".into());
            }
            new.push((label, row.printer.clone(), source.clone()));
        }
        let taken: Vec<_> = new.iter().filter(|(label, ..)| b.filaments.find(label).is_some()).collect();
        if !taken.is_empty() && self.asked.get() < 2 {
            self.asked.set(2);
            let failed: String = taken.iter().map(|(label, ..)| format!("{label}\n")).collect();
            let head = tr(app, "Some existing presets have failed to be created, as follows:\n");
            return Err(format!("{head}{failed}{}", tr(app, "\nDo you want to rewrite it?")).into());
        }
        let id = b.filaments.filament_id_for(&name);
        let collection = &mut app.settings.bundle.as_mut().ok_or("No preset selected")?.filaments;
        for (label, printer, mut preset) in new {
            preset.config.set("filament_vendor", Value::Strings(vec![vendor.clone()]))?;
            preset.config.set("compatible_printers", Value::Strings(vec![printer]))?;
            preset.config.set("filament_type", Value::Strings(vec![self.material.clone()]))?;
            preset.filament_id.clone_from(&id);
            preset.setting_id.clear();
            preset.vendor = None;
            preset.renamed_from.clear();
            preset.excluded_from.clear();
            let old = collection.edited.replace(preset);
            let saved = collection.save_current_preset(&user, &label, env!("CARGO_PKG_VERSION"), true);
            // The new preset does not take the selection.
            collection.edited = old;
            saved?;
        }
        app.refresh_profiles()?;
        let title = tr(app, "Filament Created Successfully");
        let text = format!("{}\n\n{}", tr(app, "Filament Created"), tr(app, EDIT_NOTE));
        app.settings.profiles.tools.notice(title, text);
        Ok(())
    }

    pub fn draw(&mut self, ui: &mut Ui, shown: &Shown<'_>, cat: &orca_i18n::Language) {
        let tr = |s: &str| cat.tr(s).to_owned();
        let heading = |ui: &mut Ui, text: String| {
            ui.label(RichText::new(text).size(crate::look::TEXT * 16. / 14.).strong());
        };
        let before = (self.custom, self.vendor.clone(), self.custom_vendor.clone(), self.serial.clone());
        heading(ui, tr("Basic Information"));
        labelled(ui, tr("Vendor"), |ui| {
            if self.custom {
                entry(ui, &mut self.custom_vendor, tr("Input Custom Vendor"));
            } else {
                let now = if self.vendor.is_empty() { tr("Select Vendor") } else { self.vendor.clone() };
                ComboBox::from_id_salt("vendor").width(200.).selected_text(now).show_ui(ui, |ui| {
                    for name in vendors() {
                        crate::controls::row_value(ui, &mut self.vendor, name.to_owned(), name);
                    }
                });
            }
            crate::controls::tick(ui, &mut self.custom, tr("Can't find vendor I want"));
        });
        labelled(ui, tr("Type"), |ui| {
            let now = if self.material.is_empty() { tr("Select Type") } else { self.material.clone() };
            ComboBox::from_id_salt("material").width(200.).selected_text(now).show_ui(ui, |ui| {
                for name in shown.materials() {
                    crate::controls::row_value(ui, &mut self.material, name.to_owned(), name);
                }
            });
        });
        labelled(ui, tr("Serial"), |ui| {
            entry(ui, &mut self.serial, String::new());
            ui.weak(tr("e.g. Basic, Matte, Silk, Marble"));
        });
        ui.separator();
        heading(ui, tr("Add Filament Preset under this filament"));
        labelled(ui, tr("Filament Preset"), |ui| {
            crate::controls::radio_value(ui, &mut self.copy, false, tr(BY_FILAMENT));
            let now = if self.base.is_empty() { tr("Select Filament Preset") } else { self.base.clone() };
            ui.add_enabled_ui(!self.copy, |ui| {
                ComboBox::from_id_salt("base").width(300.).selected_text(now).show_ui(ui, |ui| {
                    for (name, _) in shown.choices(&self.material) {
                        crate::controls::row_value(ui, &mut self.base, name.clone(), &name);
                    }
                });
            });
            crate::controls::radio_value(ui, &mut self.copy, true, tr(BY_PRESET));
        });
        ui.label(tr("We could create the filament presets for your following printer:"));
        let listed = (self.copy, self.material.clone(), self.base.clone());
        if self.listed.as_ref() != Some(&listed) {
            if self.listed.as_ref().is_some_and(|old| old.1 != listed.1) {
                self.base.clear();
            }
            self.rows = shown.rows(self.copy, &self.material, &self.base);
            self.listed = Some((self.copy, self.material.clone(), self.base.clone()));
            self.asked.set(0);
        }
        if before != (self.custom, self.vendor.clone(), self.custom_vendor.clone(), self.serial.clone()) {
            self.asked.set(0);
        }
        Frame::new().fill(crate::look::Look::of(ui).header).inner_margin(5).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ScrollArea::vertical().max_height(150.).min_scrolled_height(100.).show(ui, |ui| {
                ui.set_min_height(90.);
                let columns = if self.copy { 1 } else { 3 };
                Grid::new("printers").num_columns(columns).spacing(vec2(10., 5.)).show(ui, |ui| {
                    for (i, row) in self.rows.iter_mut().enumerate() {
                        crate::controls::tick(ui, &mut row.on, &row.printer);
                        if self.copy {
                            let now = row.presets[row.chosen].clone();
                            ComboBox::from_id_salt(("copy", i)).width(300.).selected_text(now).show_ui(ui, |ui| {
                                for (at, name) in row.presets.iter().enumerate() {
                                    crate::controls::row_value(ui, &mut row.chosen, at, name);
                                }
                            });
                            ui.end_row();
                        } else if i % 3 == 2 {
                            ui.end_row();
                        }
                    }
                });
            });
        });
    }
}

/// A bordered field that takes as much as the original's.
fn entry(ui: &mut Ui, text: &mut String, hint: String) {
    let line = crate::look::Look::of(ui).line;
    Frame::new().stroke(Stroke::new(1., line)).inner_margin(vec2(4., 3.)).show(ui, |ui| {
        ui.add(TextEdit::singleline(text).frame(false).hint_text(hint).desired_width(192.).char_limit(50));
    });
}

/// A row with its label in the column of the original's `OPTION_SIZE`.
fn labelled(ui: &mut Ui, label: String, add: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(110., 27.), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_size(vec2(110., 27.));
            ui.label(label);
        });
        ui.vertical(add);
    });
}
