//! egui equivalents of Tab, OptionsGroup and Field.
use crate::{App, settings};
use eframe::egui::*;
use orca_config::{Value, defs::PRINT_CONFIG};
use orca_presets::Kind;
impl App {
    pub fn settings_panel(&mut self, ui: &mut Ui) {
        let mut vendor = self.settings.vendor.clone();
        ComboBox::from_id_salt("vendor")
            .selected_text(if vendor.is_empty() { self.tr("Vendor") } else { vendor.clone() })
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
                    .unwrap_or("Default");
                let Some(b) = self.settings.bundle.as_mut() else {
                    ui.add_enabled(false, Button::new(name));
                    return;
                };
                let mut choice = None;
                ui.add_enabled_ui(kind == Kind::Machine || b.printers.edited.is_some(), |ui| {
                    ComboBox::from_id_salt(label).width(ui.available_width()).selected_text(name).show_ui(ui, |ui| {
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
                                s.artwork = next
                                    .string("printer_model")
                                    .and_then(|id| b.vendors.values().find_map(|v| v.models.get(id)))
                                    .map(|model| {
                                        std::sync::Arc::new(crate::bed::Artwork::load(
                                            &self.root.join("profiles").join(&self.settings.vendor),
                                            model,
                                        ))
                                    });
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
                        Ok(()) => self.fit = true,
                        Err(e) => self.message = e,
                    }
                }
            });
        }
        ui.separator();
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
                if page != self.settings.page {
                    continue;
                }
                if group != last {
                    ui.add_space(5.);
                    ui.strong(self.tr(group));
                    ui.separator();
                    last = group;
                }
                ui.push_id(index, |ui| self.field(ui, key));
            }
        });
    }
    fn field(&mut self, ui: &mut Ui, key: &'static str) {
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
        ui.add_enabled_ui(!def.readonly && settings::enabled(c, key), |ui| {
            ui.horizontal(|ui| {
                ui.add_sized([ui.available_width() * 0.5, 20.], Label::new(&label).truncate())
                    .on_hover_text(format!("{label}\n{}", self.cat.gettext(def.tooltip)));
                if let Value::Bool(mut v) = option.value {
                    if ui.checkbox(&mut v, "").changed() {
                        commit = Some(u8::from(v).to_string());
                    }
                } else if !def.enum_values.is_empty() && matches!(option.value, Value::Enum(_)) {
                    ComboBox::from_id_salt(key).width(100.).selected_text(&original).show_ui(ui, |ui| {
                        for (i, &v) in def.enum_values.iter().enumerate() {
                            if ui
                                .selectable_label(
                                    v == original,
                                    self.cat.gettext(def.enum_labels.get(i).copied().unwrap_or(v)),
                                )
                                .clicked()
                            {
                                commit = Some(v.to_owned());
                            }
                        }
                    });
                } else {
                    let mut text = self
                        .settings
                        .draft
                        .as_ref()
                        .filter(|d| d.0 == key)
                        .map_or_else(|| original.clone(), |d| d.1.clone());
                    let edit =
                        if def.multiline { TextEdit::multiline(&mut text) } else { TextEdit::singleline(&mut text) };
                    let response = ui.add(edit.desired_width(80.));
                    if response.changed() {
                        self.settings.draft = Some((key, text.clone()));
                    }
                    if response.lost_focus() && self.settings.draft.as_ref().is_some_and(|d| d.0 == key) {
                        self.settings.draft = None;
                        commit = Some(text);
                    }
                    ui.small(self.cat.gettext(def.sidetext));
                }
            });
        });
        if let Some(value) = commit
            && let Err(e) = self.editor.edit(|s| {
                let opt = s.config.get_mut(key).ok_or("Missing option")?;
                if !opt.deserialize(&value, false).map_err(|e| e.to_string())? {
                    return Err(format!("Invalid value for {key}"));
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
