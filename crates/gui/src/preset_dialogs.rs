//! Local CreatePresetsDialog, ExportPresetBundleDialog and preset comparison.
use crate::controls::{ComboBox, Modal, Tip};
use crate::{
    App, dialog,
    profiles::{Switch, kind_name},
    release_dialogs::confirmation_buttons,
};
use eframe::egui::*;
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, Value};
use orca_presets::{Kind, PresetBundle, Result};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
mod share;

#[derive(Default)]
pub struct Tools {
    page: Option<Page>,
    pub(super) sync_warning: Option<(&'static str, String)>,
    share: Option<share::Share>,
    error: String,
}
enum Page {
    Create(Create),
    Compare { kind: Kind, left: String, right: String, keys: BTreeSet<String> },
    Pick { slot: usize, query: String, selected: String, color: [u8; 3] },
    Sync { slots: Vec<Slot>, mapping: bool },
}
struct Slot {
    recommended: (usize, String),
    target: usize,
    label: String,
    material: String,
    color: String,
    preset: String,
    enabled: bool,
}
struct Create {
    kind: Kind,
    base: String,
    vendor: String,
    model: String,
    serial: String,
    nozzle: f64,
    existing: bool,
    bed: Option<[f64; 3]>,
    /// "Create from Template", in place of "Create Based on Current Printer".
    from_template: bool,
    templates: Option<Box<template::Templates>>,
}
impl Create {
    fn new(b: &PresetBundle, kind: Kind) -> Result<Self> {
        let source = b.collection(kind).selected()?;
        let c = &source.config;
        let machine = kind == Kind::Machine;
        let model = if machine {
            c.string("printer_model")
        } else {
            c.strings("filament_type").and_then(|v| v.first()).map(String::as_str)
        };
        Ok(Self {
            kind,
            base: source.name.clone(),
            vendor: String::new(),
            model: model.unwrap_or_default().to_owned(),
            serial: String::new(),
            nozzle: c.floats("nozzle_diameter").and_then(|v| v.first()).copied().unwrap_or(0.4),
            existing: machine,
            bed: None,
            from_template: false,
            templates: None,
        })
    }
    fn name(&self, b: &PresetBundle) -> Result<String> {
        let vendor = self.vendor.trim();
        let model = self.model.trim();
        if model.is_empty() || (!self.existing && vendor.is_empty()) {
            return Err("Enter a vendor and model or material type".into());
        }
        if self.kind == Kind::Machine {
            let model = if self.existing { model.to_owned() } else { format!("{vendor} {model}") };
            Ok(format!("{model} {} nozzle", self.nozzle))
        } else {
            if ["Bambu", "Generic"].iter().any(|s| vendor.eq_ignore_ascii_case(s)) {
                return Err("\"Bambu\" or \"Generic\" cannot be used as a Vendor for custom filaments.".into());
            }
            if self.serial.trim().is_empty() {
                return Err("Filament serial missing; please input serial.".into());
            }
            let model = if model == "PLA-AERO" { "PLA Aero" } else { model };
            let prefix = format!("{vendor} {model} {}", self.serial.trim());
            Ok(format!("{} @{}", prefix.trim_end(), b.printers.selected()?.name))
        }
    }
    fn save(&self, app: &mut App) -> Result<()> {
        let b = app.settings.bundle.as_mut().ok_or("No preset selected")?;
        let name = self.name(b)?;
        let printer = b.printers.selected()?.name.clone();
        let coll = b.collection_mut(self.kind);
        if coll.find(&name).is_some() {
            return Err("A preset with this name already exists.".into());
        }
        if coll.current_is_dirty() {
            return Err("Save or discard your changes before creating a preset.".into());
        }
        let mut p = coll.find(&self.base).ok_or("No preset selected")?.clone();
        let c = &mut p.config;
        if self.kind == Kind::Machine {
            let mut diameters = c.floats("nozzle_diameter").unwrap_or(&[0.4]).to_vec();
            diameters.fill(self.nozzle);
            c.set("nozzle_diameter", Value::Floats(diameters))?;
            c.set("printer_variant", Value::String(self.nozzle.to_string()))?;
            if !self.existing {
                c.set("printer_model", Value::String(format!("{} {}", self.vendor.trim(), self.model.trim())))?;
            }
            if let Some([x, y, z]) = self.bed.filter(|_| !self.existing) {
                c.set("printable_area", Value::Points(vec![[0., 0.], [x, 0.], [x, y], [0., y]]))?;
                c.set("printable_height", Value::Float(z))?;
                c.set("bed_exclude_area", Value::Points(vec![]))?;
            }
        } else {
            c.set("filament_vendor", Value::Strings(vec![self.vendor.trim().into()]))?;
            c.set("filament_type", Value::Strings(vec![self.model.trim().into()]))?;
            c.set("compatible_printers", Value::Strings(vec![printer]))?;
        }
        // A detached printer needs process and filament templates of its own
        // when the selected profiles only support the original machine.
        let mut pending = vec![];
        if let Some(templates) = self.templates.as_ref().filter(|_| self.from_template) {
            pending = templates.presets(&name, self.nozzle)?;
        } else if self.kind == Kind::Machine {
            let mut target = p.clone();
            target.vendor = None;
            target.name = name.clone();
            target.config.insert("inherits", Value::String(String::new()));
            for kind in [Kind::Process, Kind::Filament] {
                let mut template = b.collection(kind).selected()?.clone();
                if template.compatible_with(&target) {
                    continue;
                }
                let prefix = template.name.split(" @").next().unwrap().replace('/', "-");
                template.config.set("compatible_printers", Value::Strings(vec![name.clone()]))?;
                pending.push((format!("{prefix} @{name}"), template));
            }
        }
        pending.push((name.clone(), p));
        let user = &app.settings.profiles.user;
        for (label, item) in &pending {
            if label.contains(['/', '\\', '\0']) {
                return Err("Invalid preset name".into());
            }
            if b.collection(item.kind).find(label).is_some()
                || user.join(item.kind.name()).join("base").join(format!("{label}.json")).try_exists()?
            {
                return Err("A preset with this name already exists.".into());
            }
        }
        let mut written = Vec::<(Kind, String)>::new();
        for (label, mut item) in pending {
            let kind = item.kind;
            let collection = b.collection_mut(kind);
            if kind == Kind::Filament {
                item.filament_id = collection.filament_id_for(label.split(" @").next().unwrap());
            }
            let old = collection.edited.replace(item);
            let saved =
                collection.save_current_preset(&user.join(kind.name()), &label, env!("CARGO_PKG_VERSION"), true);
            collection.edited = old;
            if let Err(err) = saved {
                for (k, n) in written.into_iter().rev() {
                    b.collection_mut(k).delete(&user.join(k.name()).join("base"), &n)?;
                }
                return Err(err);
            }
            written.push((kind, label));
        }
        app.choose(Switch { kind: self.kind, name, slot: app.settings.profiles.filament, physical: None }, false)
    }
}
pub fn option_text(c: &DynamicConfig, key: &str) -> String {
    c.get(key).and_then(|v| v.serialize().ok()).unwrap_or_default()
}
fn selector(ui: &mut Ui, b: &PresetBundle, kind: Kind, id: &str, value: &mut String, compatible: bool) -> bool {
    let old = value.clone();
    ComboBox::from_id_salt(id).width(250.).selected_text(value.as_str()).show_ui(ui, |ui| {
        for p in b.collection(kind).ordered() {
            if !compatible || b.printers.edited.as_ref().is_some_and(|m| p.compatible_with(m)) {
                crate::controls::row_value(ui, value, p.name.clone(), &p.name);
            }
        }
    });
    *value != old
}
fn slot_color(b: &PresetBundle, i: usize) -> [u8; 3] {
    let [r, g, b, _] = orca_config::flush::parse_color4(
        b.project_config.strings("filament_colour").and_then(|v| v.get(i)).map_or("#26A69A", String::as_str),
    );
    [r, g, b]
}
fn sync_slots(b: &PresetBundle, trays: Vec<orca_device::Tray>) -> Vec<Slot> {
    let mut assigned = BTreeSet::new();
    trays
        .into_iter()
        .filter(|t| t.ready)
        .map(|tray| {
            let f = tray.filament;
            let best = b
                .filaments
                .ordered()
                .filter(|p| b.printers.edited.as_ref().is_some_and(|m| p.compatible_with(m)))
                .filter(|p| {
                    p.config
                        .strings("filament_type")
                        .and_then(|v| v.first())
                        .is_some_and(|s| s.eq_ignore_ascii_case(&f.material))
                })
                .min_by_key(|p| {
                    if !f.filament_id.is_empty() && p.filament_id == f.filament_id {
                        0
                    } else if p.name.starts_with("Generic ") {
                        1
                    } else {
                        2
                    }
                });
            let [r, g, b_color, _] = f.rgba;
            let target = (0..b.filament_names.len())
                .filter(|i| !assigned.contains(i))
                .min_by_key(|i| {
                    let c = slot_color(b, *i);
                    (
                        b.filament_names[*i] != best.map_or("", |p| p.name.as_str()),
                        c.into_iter()
                            .zip([r, g, b_color])
                            .map(|(a, b)| i32::from(a).abs_diff(i32::from(b)))
                            .sum::<u32>(),
                    )
                })
                .inspect(|i| {
                    assigned.insert(*i);
                })
                .unwrap_or(0);
            let preset = best.map(|p| p.name.clone()).unwrap_or_default();
            Slot {
                recommended: (target, preset.clone()),
                target,
                label: crate::device::slot_name(tray.ams, tray.slot),
                material: f.material,
                color: format!("#{r:02X}{g:02X}{b_color:02X}"),
                preset,
                enabled: best.is_some(),
            }
        })
        .collect()
}
fn apply_slots(b: &mut PresetBundle, slots: &[Slot], mapping: bool) -> Result<()> {
    let selected: Vec<_> = slots.iter().filter(|s| s.enabled).collect();
    if selected.is_empty() || selected.iter().any(|s| b.filaments.find(&s.preset).is_none()) {
        return Err("There are no compatible filaments, and sync is not performed.".into());
    }
    if b.filaments.current_is_dirty() {
        return Err("Unsaved Changes".into());
    }
    let names = b.filament_names.clone();
    let config = b.project_config.clone();
    let edited = b.filaments.edited.clone();
    let result = (|| -> Result<()> {
        if !mapping {
            while b.filament_names.len() != selected.len() {
                crate::filaments::resize(b, b.filament_names.len() < selected.len())?;
            }
        }
        let mut colors: Vec<_> = (0..b.filament_names.len())
            .map(|i| {
                let [r, g, b] = slot_color(b, i);
                format!("#{r:02X}{g:02X}{b:02X}")
            })
            .collect();
        let mut used = BTreeSet::new();
        for (i, s) in selected.iter().enumerate() {
            let idx = if mapping { s.target } else { i };
            if idx >= colors.len() || !used.insert(idx) {
                return Err("Select a different filament for each AMS slot.".into());
            }
            b.filament_names[idx].clone_from(&s.preset);
            colors[idx].clone_from(&s.color);
        }
        b.project_config.set("filament_colour", Value::Strings(colors))?;
        b.filaments.select(&b.filament_names[0], true)?;
        Ok(())
    })();
    if result.is_err() {
        b.filament_names = names;
        b.project_config = config;
        b.filaments.edited = edited;
    }
    result
}

impl App {
    pub fn create_preset(&mut self, kind: Kind) {
        let Some(b) = self.settings.bundle.as_ref() else { return };
        let form = Create::new(b, kind).and_then(|mut form| {
            if kind == Kind::Machine {
                form.templates = Some(Box::new(template::Templates::load(&self.root)?));
                form.from_template = true;
            }
            Ok(form)
        });
        match form {
            Ok(form) => self.settings.profiles.tools.open(Page::Create(form)),
            Err(e) => self.message = e.to_string(),
        }
    }
    pub fn tools_menu(&mut self, ui: &mut Ui) {
        for (kind, name) in [(Kind::Machine, "Create Printer/Nozzle"), (Kind::Filament, "Create Filament")] {
            if ui.button(self.tr(name)).clicked() {
                ui.close();
                self.create_preset(kind);
            }
        }
        for (page, name) in [
            (crate::guide::Page::Printers, "Select/Remove printers (system presets)"),
            (crate::guide::Page::Filaments, "Add/Remove filament"),
        ] {
            if ui.button(self.tr(name)).clicked() {
                ui.close();
                self.start_guide(page, true);
            }
        }
        if ui.button(self.tr("Compare presets")).clicked() {
            ui.close();
            self.compare_presets();
        }
        if ui.button(self.tr("Select Filament")).clicked() {
            ui.close();
            let slot = self.settings.profiles.filament;
            let Some(b) = self.settings.bundle.as_ref() else { return };
            self.settings.profiles.tools.open(Page::Pick {
                slot,
                query: String::new(),
                color: slot_color(b, slot),
                selected: b.filament_names.get(slot).cloned().unwrap_or_default(),
            });
        }
        if ui.button(self.tr("Sync filaments with AMS")).clicked() {
            ui.close();
            let trays = self.monitor.as_ref().map(|m| m.sync_trays()).unwrap_or_default();
            self.open_ams_sync(trays);
        }
    }
    pub fn compare_presets(&mut self) {
        let page =
            Page::Compare { kind: Kind::Process, left: String::new(), right: String::new(), keys: BTreeSet::new() };
        self.settings.profiles.tools.open(page);
    }
    pub(super) fn open_ams_sync(&mut self, trays: Vec<orca_device::Tray>) {
        if let Some(b) = &self.settings.bundle {
            if b.filaments.current_is_dirty() {
                self.settings.profiles.modal = Some(crate::profiles::Dialog::Unsaved(
                    crate::profiles::AfterChanges::SyncAms(trays),
                    Kind::Filament,
                    crate::changes::Table::unsaved(b, &[Kind::Filament], &self.cat),
                ));
                return;
            }
            self.settings.profiles.tools.open(Page::Sync { slots: sync_slots(b, trays), mapping: true });
        }
    }
}
impl Tools {
    fn open(&mut self, page: Page) {
        self.page = Some(page);
        self.error.clear();
    }
    pub fn active(&self) -> bool {
        self.page.is_some() || self.share.is_some() || self.sync_warning.is_some()
    }
}
impl Page {
    fn title(&self) -> &'static str {
        match self {
            Self::Create(f) if f.kind == Kind::Machine => "Create Printer/Nozzle",
            Self::Create(_) => "Create Filament",
            Self::Compare { .. } => "Compare presets",
            Self::Pick { .. } => "Select Filament",
            Self::Sync { .. } => "Synchronize AMS Filament Information",
        }
    }
    fn draw(&mut self, ui: &mut Ui, b: &PresetBundle, cat: &orca_i18n::Language) -> Result<(&'static str, bool)> {
        let tr = |s: &str| cat.tr(s).to_owned();
        match self {
            Self::Create(f) => {
                let machine = f.kind == Kind::Machine;
                ui.label(tr(if machine {
                    "Create Based on Current Printer"
                } else {
                    "Create Based on Current Filament"
                }));
                if selector(ui, b, f.kind, "source", &mut f.base, false) {
                    let source = &b.collection(f.kind).find(&f.base).ok_or("Unknown preset")?.config;
                    if machine {
                        f.model = source.string("printer_model").unwrap_or_default().to_owned();
                        f.nozzle = source.floats("nozzle_diameter").and_then(|v| v.first()).copied().unwrap_or(0.4);
                    } else {
                        f.model = source.strings("filament_type").and_then(|v| v.first()).cloned().unwrap_or_default();
                    }
                    f.bed = None;
                }
                if machine {
                    ui.horizontal(|ui| {
                        crate::controls::radio_value(ui, &mut f.existing, false, tr("Create Printer"));
                        if crate::controls::radio_value(
                            ui,
                            &mut f.existing,
                            true,
                            tr("Create Nozzle for Existing Printer"),
                        )
                        .changed()
                        {
                            f.model = b
                                .printers
                                .find(&f.base)
                                .and_then(|p| p.config.string("printer_model"))
                                .unwrap_or_default()
                                .to_owned();
                        }
                    });
                }
                Grid::new("create preset").show(ui, |ui| {
                    if !f.existing {
                        ui.label(tr("Vendor"));
                        ui.text_edit_singleline(&mut f.vendor);
                        ui.end_row();
                    }
                    ui.label(tr(if machine { "Printer" } else { "Type" }));
                    ui.add_enabled(!f.existing, TextEdit::singleline(&mut f.model));
                    ui.end_row();
                    if machine {
                        ui.label(tr("Nozzle Diameter"));
                        ui.add(DragValue::new(&mut f.nozzle).speed(0.05).range(0.01..=10.).suffix(" mm"));
                        ui.end_row();
                        if !f.existing {
                            let mut custom = f.bed.is_some();
                            if crate::controls::tick(ui, &mut custom, tr("Printable Space")).changed() {
                                let c = &b.printers.find(&f.base).unwrap().config;
                                let mut size = [0., 0., c.float("printable_height").unwrap_or(0.)];
                                for p in c.points("printable_area") {
                                    for i in 0..2 {
                                        size[i] = size[i].max(p[i]);
                                    }
                                }
                                f.bed = custom.then_some(size);
                            }
                            if let Some(size) = &mut f.bed {
                                ui.horizontal(|ui| {
                                    for (v, k) in size.iter_mut().zip(["X", "Y", "Z"]) {
                                        ui.add(DragValue::new(v).prefix(k).range(1.0..=1e5).suffix(" mm"));
                                    }
                                });
                            }
                            ui.end_row();
                        }
                    } else {
                        ui.label(tr("Serial"));
                        ui.add(TextEdit::singleline(&mut f.serial).hint_text(tr("e.g. Basic, Matte, Silk, Marble")));
                        ui.end_row();
                    }
                });
                if let Some(templates) = &mut f.templates {
                    ui.horizontal(|ui| {
                        ui.label(tr("Presets"));
                        crate::controls::radio_value(ui, &mut f.from_template, true, tr("Create from Template"));
                        crate::controls::radio_value(
                            ui,
                            &mut f.from_template,
                            false,
                            tr("Create Based on Current Printer"),
                        );
                    });
                    if f.from_template {
                        templates.draw(ui, cat);
                    }
                }
                let name = f.name(b);
                if let Ok(n) = &name {
                    ui.strong(n);
                } else if !f.vendor.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, tr(&name.as_ref().unwrap_err().to_string()));
                }
                let available = name.as_ref().is_ok_and(|n| b.collection(f.kind).find(n).is_none());
                if name.is_ok() && !available {
                    ui.label(tr("A preset with this name already exists."));
                }
                Ok(("Create", available))
            }
            Self::Compare { kind, left, right, keys } => {
                ui.horizontal(|ui| {
                    for k in Kind::ALL {
                        if ui.selectable_value(kind, k, tr(kind_name(k))).changed() {
                            left.clear();
                            right.clear();
                            keys.clear();
                        }
                    }
                });
                let coll = b.collection(*kind);
                if right.is_empty() {
                    *right = coll.selected()?.name.clone();
                    *left = coll
                        .ordered()
                        .find(|p| p.name != *right)
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| right.clone());
                }
                ui.horizontal(|ui| {
                    if selector(ui, b, *kind, "left", left, false) {
                        keys.clear();
                    }
                    if selector(ui, b, *kind, "right", right, false) {
                        keys.clear();
                    }
                });
                let a = &coll.find(left).ok_or("Unknown preset")?.config;
                let z = &coll.find(right).ok_or("Unknown preset")?.config;
                let differences: Vec<_> = a
                    .diff(z)
                    .into_iter()
                    .filter(|k| {
                        !matches!(
                            k.as_str(),
                            "inherits"
                                | "printer_settings_id"
                                | "print_settings_id"
                                | "filament_settings_id"
                                | "filament_id"
                        )
                    })
                    .collect();
                if differences.is_empty() {
                    ui.label(tr("Presets are the same"));
                }
                ScrollArea::vertical().max_height(345.).show(ui, |ui| {
                    Grid::new("preset diff").striped(true).max_col_width(180.).show(ui, |ui| {
                        for k in differences {
                            let mut checked = keys.contains(&k);
                            if crate::controls::tick(ui, &mut checked, &k).changed() {
                                if checked {
                                    keys.insert(k.clone());
                                } else {
                                    keys.remove(&k);
                                }
                            }
                            for c in [a, z] {
                                let value = option_text(c, &k);
                                ui.add(Label::new(&value).truncate()).tip(value);
                            }
                            ui.end_row();
                        }
                    });
                });
                ui.label(tr("Transfer values from left to right"));
                Ok(("Transfer", !keys.is_empty()))
            }
            Self::Pick { slot, query, selected, color } => {
                ui.horizontal_wrapped(|ui| {
                    for (i, n) in b.filament_names.iter().enumerate() {
                        if ui.selectable_value(slot, i, (i + 1).to_string()).changed() {
                            selected.clone_from(n);
                            *color = slot_color(b, i);
                        }
                    }
                });
                crate::device::palette(ui, color);
                ui.horizontal(|ui| {
                    ui.label(tr("Custom Color"));
                    ui.color_edit_button_srgb(color);
                    if let Some(hex) = b
                        .filaments
                        .find(selected)
                        .and_then(|p| p.config.strings("default_filament_colour"))
                        .and_then(|v| v.first())
                        .filter(|s| Color32::from_hex(s).is_ok())
                    {
                        let [r, g, b, _] = orca_config::flush::parse_color4(hex);
                        if ui.colored_label(Color32::from_rgb(r, g, b), "●").tip(hex).interact(Sense::click()).clicked()
                        {
                            *color = [r, g, b];
                        }
                    }
                });
                ui.add(TextEdit::singleline(query).hint_text(tr("Search")));
                let q = query.to_lowercase();
                let machine = b.printers.selected()?;
                ScrollArea::vertical().max_height(340.).show(ui, |ui| {
                    for p in b
                        .filaments
                        .ordered()
                        .filter(|p| p.name.to_lowercase().contains(&q) && p.compatible_with(machine))
                    {
                        ui.selectable_value(selected, p.name.clone(), &p.name);
                    }
                });
                Ok(("OK", !selected.is_empty() && *slot < b.filament_names.len()))
            }
            Self::Sync { slots, mapping } => {
                ui.horizontal(|ui| {
                    ui.selectable_value(mapping, true, tr("Mapping"));
                    ui.selectable_value(mapping, false, tr("Overwriting"));
                    if !slots.is_empty() && ui.button(tr("Reset all filament mapping")).clicked() {
                        for slot in slots.iter_mut() {
                            slot.target = slot.recommended.0;
                            slot.preset.clone_from(&slot.recommended.1);
                            slot.enabled = !slot.preset.is_empty();
                        }
                    }
                });
                if slots.is_empty() {
                    ui.label(tr("Not connected"));
                }
                if ui.button(tr("Open AMS report")).clicked()
                    && let Some(path) = dialog::pick("*.json")?
                {
                    let mut status = orca_device::MachineStatus::default();
                    status.apply(&std::fs::read_to_string(path)?)?;
                    *slots = sync_slots(b, crate::device::report_trays(&status));
                    if slots.is_empty() {
                        return Err("No AMS filaments found".into());
                    }
                }
                if !slots.is_empty() {
                    ui.weak(tr(if *mapping {"Only synchronize filament type and color, not including AMS slot information."}
                        else {"Replace the project filaments list sequentially based on printer filaments. And unused printer filaments will be automatically added to the end of the list."}));
                    ui.strong(tr(if *mapping { "After mapping" } else { "After overwriting" }));
                }
                ScrollArea::vertical().max_height(340.).show(ui, |ui| {
                    for s in slots.iter_mut() {
                        ui.horizontal(|ui| {
                            crate::controls::tick(ui, &mut s.enabled, &s.label);
                            ui.colored_label(Color32::from_hex(&s.color).unwrap_or(Color32::GRAY), "●");
                            ui.label(&s.material);
                            selector(ui, b, Kind::Filament, &s.label, &mut s.preset, true);
                            if *mapping {
                                ComboBox::from_id_salt(("target", &s.label))
                                    .selected_text((s.target + 1).to_string())
                                    .show_ui(ui, |ui| {
                                        for (i, n) in b.filament_names.iter().enumerate() {
                                            crate::controls::row_value(ui, &mut s.target, i, format!("{} {n}", i + 1));
                                        }
                                    });
                            }
                        });
                    }
                });
                Ok((
                    "Sync",
                    slots.iter().any(|s| s.enabled) && slots.iter().all(|s| !s.enabled || !s.preset.is_empty()),
                ))
            }
        }
    }
    fn apply(&self, app: &mut App) -> Result<bool> {
        match self {
            Self::Create(f) => f.save(app)?,
            Self::Pick { slot, selected, color, .. } => {
                let b = app.settings.bundle.as_mut().ok_or("No preset selected")?;
                if b.filaments.current_is_dirty() && b.filaments.selected()?.name != *selected {
                    return Err("Unsaved Changes".into());
                }
                let mut colors = b.project_config.strings("filament_colour").unwrap_or_default().to_vec();
                colors.resize(b.filament_names.len(), "#26A69A".into());
                let [r, g, b_color] = color;
                *colors.get_mut(*slot).ok_or("Missing filament")? = format!("#{r:02X}{g:02X}{b_color:02X}");
                b.project_config.set("filament_colour", Value::Strings(colors))?;
                b.filaments.select(selected, false)?;
                b.filament_names[*slot] = selected.clone();
                app.settings.profiles.filament = *slot;
                app.refresh_profiles()?;
                app.auto_flush(&["all", "color change"], Some(*slot), None)?;
            }
            Self::Compare { kind, left, right, keys } => {
                let b = app.settings.bundle.as_ref().ok_or("No preset selected")?;
                if Kind::ALL.into_iter().any(|k| b.collection(k).current_is_dirty()) {
                    return Err("Unsaved Changes".into());
                }
                let c = b.collection(*kind).find(left).ok_or("Unknown preset")?.config.clone();
                app.choose(
                    Switch { kind: *kind, name: right.clone(), slot: app.settings.profiles.filament, physical: None },
                    false,
                )?;
                let dest = app
                    .settings
                    .bundle
                    .as_mut()
                    .unwrap()
                    .collection_mut(*kind)
                    .edited
                    .as_mut()
                    .ok_or("Unknown preset")?;
                dest.config.apply_only(&c, keys.iter().map(String::as_str), true)?;
                app.refresh_profiles()?;
            }
            Self::Sync { slots, mapping } => {
                let b = app.settings.bundle.as_mut().ok_or("No preset selected")?;
                let state = |b: &PresetBundle, support: &orca_config::DynamicConfig| {
                    let colours = b.project_config.strings("filament_colour").unwrap_or_default().to_vec();
                    (colours, support.bools("filament_is_support").unwrap_or_default().to_vec())
                };
                let before = state(b, &app.editor.scene.config);
                apply_slots(b, slots, *mapping)?;
                app.settings.profiles.filament = 0;
                app.refresh_profiles()?;
                let now = state(app.settings.bundle.as_ref().unwrap(), &app.editor.scene.config);
                for slot in 0..now.0.len() {
                    let when: &[&str] = if slot >= before.0.len() {
                        &[]
                    } else if now.0[slot] != before.0[slot] {
                        &["all", "color change"]
                    } else if now.1.get(slot) != before.1.get(slot) {
                        &["all"]
                    } else {
                        continue;
                    };
                    app.auto_flush(when, Some(slot), None)?;
                }
            }
        }
        Ok(true)
    }
}
impl App {
    pub fn preset_tools(&mut self, ctx: &Context) {
        if let Some((title, message)) = self.settings.profiles.tools.sync_warning.take() {
            let mut close = false;
            let modal = Modal::new(Id::new("AMS sync warning")).show(ctx, |ui| {
                ui.set_max_width(460.);
                crate::controls::title(ui, self.tr(title));
                ui.label(&message);
                crate::controls::answers(ui, |ui| {
                    if crate::controls::main(ui, true, self.tr("Device Page")).clicked() {
                        self.device(ctx);
                        close = true;
                    }
                    close |= crate::controls::other(ui, true, self.tr("OK")).clicked()
                        || ui.input(|i| i.key_pressed(Key::Escape));
                });
            });
            if modal.should_close() {
                close = true;
            }
            if !close {
                self.settings.profiles.tools.sync_warning = Some((title, message));
            }
            return;
        }
        self.share_dialogs(ctx);
        let Some(mut page) = self.settings.profiles.tools.page.take() else { return };
        let mut close = false;
        let mut apply = false;
        let modal = Modal::new(Id::new("Preset tools")).show(ctx, |ui| {
            ui.set_width(580.);
            crate::controls::title(ui, self.tr(page.title()));
            ui.separator();
            let Some(b) = &self.settings.bundle else {
                close = true;
                return;
            };
            let result = page.draw(ui, b, &self.cat);
            if let Err(e) = &result {
                self.settings.profiles.tools.error = e.to_string();
            }
            let error = &self.settings.profiles.tools.error;
            if !error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, self.tr(error));
            }
            ui.separator();
            crate::controls::answers(ui, |ui| {
                if let Ok((label, enabled)) = result {
                    apply = crate::controls::main(ui, enabled, self.tr(label)).clicked();
                }
                close = crate::controls::other(ui, true, self.tr("Cancel")).clicked()
                    || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        if modal.should_close() {
            close = true;
        }
        if apply {
            match page.apply(self) {
                Ok(done) => close = done,
                Err(e) => self.settings.profiles.tools.error = e.to_string(),
            }
        }
        if !close {
            self.settings.profiles.tools.page = Some(page);
        }
    }
}

mod template;
#[cfg(test)]
pub(crate) mod tests;
