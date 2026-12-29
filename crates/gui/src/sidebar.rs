//! egui equivalents of Tab, OptionsGroup and Field.
use crate::{App, rules, settings};
use eframe::egui::*;
use orca_config::{
    Value,
    defs::{Mode, PRINT_CONFIG},
};
use orca_presets::Kind;
impl App {
    pub fn settings_panel(&mut self, ui: &mut Ui) {
        let mut vendor = self.settings.vendor.clone();
        ComboBox::from_id_salt("vendor")
            .selected_text(if vendor.is_empty() {
                self.tr("Vendor")
            } else if vendor == "Installed" {
                self.tr("System presets")
            } else {
                vendor.clone()
            })
            .show_ui(ui, |ui| {
                for name in &self.settings.vendors {
                    ui.selectable_value(&mut vendor, name.clone(), name);
                }
            });
        if vendor != self.settings.vendor
            && let Err(e) = self.settings.load(&self.root, vendor)
        {
            self.message = e;
        }
        for (kind, label, key) in [
            (Kind::Machine, "Printer", "printer_settings_id"),
            (Kind::Filament, "Filament", "filament_settings_id"),
            (Kind::Process, "Process", "print_settings_id"),
        ] {
            ui.horizontal(|ui| {
                if ui.selectable_label(self.settings.tab == label, self.tr(label)).clicked() {
                    self.settings.tab = label;
                    self.settings.page = settings::fields(label).next().unwrap().0;
                }
                let c = &self.editor.scene.config;
                let name = c
                    .string(key)
                    .or_else(|| c.strings(key)?.first().map(String::as_str))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| self.cat.tr("Default"));
                let Some(b) = self.settings.bundle.as_mut() else {
                    ui.add_enabled(false, Button::new(name));
                    return;
                };
                let mut choice = None;
                let mut physical = None;
                ui.add_enabled_ui(kind == Kind::Machine || b.printers.edited.is_some(), |ui| {
                    ComboBox::from_id_salt(label).width(ui.available_width()).selected_text(name).show_ui(ui, |ui| {
                        if kind == Kind::Machine {
                            for (label, printer) in b.physical_printers.printers() {
                                for preset in &printer.preset_names {
                                    let full = format!("{label} * {preset}");
                                    if ui
                                        .add_enabled(
                                            b.printers.find(preset).is_some(),
                                            Button::selectable(b.physical_printers.selected_full_name() == full, &full),
                                        )
                                        .clicked()
                                    {
                                        physical = Some(full);
                                        choice = Some(preset.clone());
                                    }
                                }
                            }
                        }
                        for p in b.collection(kind).ordered() {
                            if kind != Kind::Machine
                                && b.printers.edited.as_ref().is_some_and(|m| !p.compatible_with(m))
                            {
                                continue;
                            }
                            if ui.selectable_label(p.name == name, &p.name).clicked() {
                                choice = Some(p.name.clone());
                            }
                        }
                    });
                });
                if let Some(name) = choice {
                    let result = settings::select(b, kind, &name).map_err(|e| e.to_string()).and_then(|next| {
                        self.editor.edit(|s| {
                            if kind == Kind::Machine {
                                s.artwork = settings::artwork(&self.root, b, &next);
                                s.config = next;
                            } else {
                                for k in kind.keys() {
                                    if let Some(v) = next.get(k) {
                                        s.config.insert(k, v.clone());
                                    }
                                }
                                if let Some(v) = next.get(key) {
                                    s.config.insert(key, v.clone());
                                }
                            }
                            s.refresh_bed()
                        })
                    });
                    match result {
                        Ok(()) => {
                            if kind == Kind::Machine {
                                if let Some(full) = physical {
                                    b.physical_printers.select(&full)
                                } else {
                                    b.physical_printers.unselect()
                                }
                            }
                            self.fit = true
                        }
                        Err(e) => self.message = e,
                    }
                }
            });
        }
        if let Some(b) = &self.settings.bundle {
            let physical = b.physical_printers.selected_full_name();
            if !physical.is_empty() {
                ui.label(physical);
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            for (mode, name) in [(Mode::Simple, "Simple"), (Mode::Advanced, "Advanced"), (Mode::Expert, "Expert")] {
                let label = self.cat.context("Settings Mode", name);
                ui.selectable_value(&mut self.settings.mode, mode, label);
            }
        });
        let hint = self.tr("Search in preset");
        let response = ui.add(TextEdit::singleline(&mut self.settings.query).hint_text(hint));
        if std::mem::take(&mut self.settings.focus_search) {
            response.request_focus();
        }
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.settings.query.clear();
        }
        let c = &self.editor.scene.config;
        let count = c.floats("nozzle_diameter").map_or(1, |v| v.len().max(1));
        self.settings.variant = self.settings.variant.min(count - 1);
        if count > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.label(self.cat.tr("Extruder"));
                for i in 0..count {
                    ui.selectable_value(&mut self.settings.variant, i, (i + 1).to_string());
                }
            });
        }
        let variant = self.settings.variant;
        let bambu = self
            .settings
            .bundle
            .as_ref()
            .and_then(|b| b.vendors.get("BBL"))
            .is_some_and(|v| v.models.contains_key(c.string("printer_model").unwrap_or_default()));
        let rules = match self.settings.tab {
            "Printer" => rules::printer(c, variant, bambu, self.settings.mode >= Mode::Expert, false),
            "Filament" => rules::filament(c, variant, bambu),
            _ => rules::process(c, variant, true, bambu, false),
        };
        let query = self.settings.query.trim().to_lowercase();
        let tab = self.settings.tab;
        ui.horizontal_wrapped(|ui| {
            let mut last = "";
            for (page, _, _) in settings::fields(tab) {
                if last != page {
                    let label = self.tr(page);
                    ui.selectable_value(&mut self.settings.page, page, label);
                    last = page;
                }
            }
        });
        ScrollArea::vertical().id_salt("fields").auto_shrink([false, false]).show(ui, |ui| {
            let mut last = "";
            for (index, (page, group, key)) in settings::fields(tab).enumerate() {
                if !rules.visible(key) || PRINT_CONFIG.get(key).is_some_and(|d| d.mode > self.settings.mode) {
                    continue;
                }
                if query.is_empty() {
                    if page != self.settings.page {
                        continue;
                    }
                } else if !key.contains(&query)
                    && !PRINT_CONFIG.get(key).is_some_and(|d| self.tr(d.label).to_lowercase().contains(&query))
                {
                    continue;
                }
                if group != last && !query.is_empty() {
                    ui.small(self.tr(page));
                }
                if group != last {
                    ui.add_space(5.);
                    ui.strong(self.tr(group));
                    ui.separator();
                    last = group;
                }
                ui.push_id(index, |ui| self.field(ui, key, rules.enabled(key), bambu));
            }
        });
    }
    fn field(&mut self, ui: &mut Ui, key: &'static str, enabled: bool, bambu: bool) {
        let Some(def) = PRINT_CONFIG.get(key) else {
            ui.add_enabled(false, Label::new(key));
            return;
        };
        let c = &self.editor.scene.config;
        let label = self.tr(if def.label.is_empty() { key } else { def.label });
        let Some(option) = c.get(key) else {
            ui.add_enabled(false, Label::new(label));
            return;
        };
        let Ok(original) = option.serialize() else { return };
        let mut commit = None;
        ui.add_enabled_ui(!def.readonly && enabled, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized([ui.available_width() * 0.5, 20.], Label::new(&label).truncate())
                    .on_hover_text(format!("{label}\n{}", self.cat.tr(def.tooltip)));
                if let Value::Bool(mut v) = option.value {
                    if ui.checkbox(&mut v, "").changed() {
                        commit = Some(u8::from(v).to_string());
                    }
                } else if !def.enum_values.is_empty() && matches!(option.value, Value::Enum(_)) {
                    let selected = def
                        .enum_values
                        .iter()
                        .position(|&v| v == original)
                        .and_then(|i| def.enum_labels.get(i))
                        .copied()
                        .unwrap_or(&original);
                    ComboBox::from_id_salt(key).width(100.).selected_text(self.cat.tr(selected)).show_ui(ui, |ui| {
                        for (i, &v) in def.enum_values.iter().enumerate() {
                            if ui
                                .selectable_label(
                                    v == original,
                                    self.cat.tr(def.enum_labels.get(i).copied().unwrap_or(v)),
                                )
                                .clicked()
                            {
                                commit = Some(v.to_owned());
                            }
                        }
                    });
                } else {
                    let scalar = matches!(option.value, Value::Float(_) | Value::Percent(_) | Value::FloatOrPercent(_));
                    let mut text = self.settings.draft.as_ref().filter(|d| d.0 == key).map_or_else(
                        || if scalar { self.cat.number(&original) } else { original.clone() },
                        |d| d.1.clone(),
                    );
                    let edit =
                        if def.multiline { TextEdit::multiline(&mut text) } else { TextEdit::singleline(&mut text) };
                    let response = ui.add(edit.desired_width(80.));
                    if response.changed() {
                        self.settings.draft = Some((key, text.clone()));
                    }
                    if response.lost_focus() && self.settings.draft.as_ref().is_some_and(|d| d.0 == key) {
                        self.settings.draft = None;
                        commit = Some(if scalar { text.replace(',', ".") } else { text });
                    }
                    ui.small(self.cat.tr(def.sidetext));
                }
            });
        });
        if let Some(value) = commit
            && let Err(e) = self.editor.edit(|s| {
                let opt = s.config.get_mut(key).ok_or("Missing option")?;
                if !opt.deserialize(&value, false).map_err(|e| e.to_string())? {
                    return Err(format!("Invalid value for {key}"));
                }
                let rules = match self.settings.tab {
                    "Printer" => rules::printer(
                        &s.config,
                        self.settings.variant,
                        bambu,
                        self.settings.mode >= Mode::Expert,
                        false,
                    ),
                    "Filament" => rules::filament(&s.config, self.settings.variant, bambu),
                    _ => rules::process(&s.config, self.settings.variant, true, bambu, false),
                };
                for (key, value) in rules.corrections {
                    s.config.set(key, value).map_err(|e| e.to_string())?;
                }
                if let Some(error) = s.config.validate(false).get(key) {
                    return Err(format!("{key}: {error}"));
                }
                if matches!(key, "printable_area" | "printable_height" | "bed_exclude_area") {
                    s.refresh_bed()?;
                }
                Ok(())
            })
        {
            self.message = e;
        }
    }
}
