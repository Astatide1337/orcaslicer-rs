//! egui equivalents of Tab, OptionsGroup and Field.
use crate::{
    App,
    fields::{Change, Scope},
    rules, settings, widgets,
};
use eframe::egui::*;
use orca_config::defs::{Mode, PRINT_CONFIG};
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
                let label = self.tr(name);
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
        let kind = match self.settings.tab {
            "Printer" => Kind::Machine,
            "Filament" => Kind::Filament,
            _ => Kind::Process,
        };
        let scene = &self.editor.scene;
        let selected =
            scene.selected.first().filter(|_| scene.selected.len() == 1).and_then(|&i| scene.model.objects.get(i));
        let scope = &mut self.settings.scope;
        if let Some(obj) = selected.filter(|_| kind == Kind::Process) {
            if !matches!(*scope,Scope::Object(id)|Scope::Part(id,_) if id==obj.id) {
                *scope = Scope::Global;
            }
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(scope, Scope::Global, self.cat.gettext("Global"));
                ui.selectable_value(scope, Scope::Object(obj.id), self.cat.gettext("Object")).on_hover_text(&obj.name);
                for (i, part) in obj.volumes.iter().enumerate() {
                    ui.selectable_value(
                        scope,
                        Scope::Part(obj.id, part.id),
                        format!("{} {}", self.cat.gettext("Part"), i + 1),
                    )
                    .on_hover_text(&part.name);
                }
            });
        } else {
            *scope = Scope::Global;
        }
        let scope = *scope;
        let Some((effective, parent)) = scope.resolve(scene) else {
            self.settings.scope = Scope::Global;
            return;
        };
        let c = effective.as_ref();
        let columns = match kind {
            Kind::Machine => orca_config::variants::MACHINE,
            Kind::Process => orca_config::variants::PROCESS,
            Kind::Filament => orca_config::variants::FILAMENT,
        };
        let variants = c.strings(columns.variant).unwrap_or_default();
        let ids = c.ints(columns.id).unwrap_or_default();
        let count = c.floats("nozzle_diameter").map_or(1, |v| v.len().max(1)).max(variants.len());
        self.settings.variant = self.settings.variant.min(count - 1);
        if count > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.label(self.cat.gettext("Extruder"));
                for i in 0..count {
                    let id = ids.get(i).copied().unwrap_or(i as i32 + 1);
                    let name = variants.get(i).map_or("", String::as_str);
                    ui.selectable_value(&mut self.settings.variant, i, format!("{id} {name}"));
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
        let wrapping = self.settings.bundle.as_ref().is_some_and(|b| {
            b.vendors
                .values()
                .filter_map(|v| v.models.get(c.string("printer_model").unwrap_or_default()))
                .any(|model| self.settings.wrapping_models.contains(&model.model_id))
        });
        let rules = match self.settings.tab {
            "Printer" => rules::printer(c, variant, bambu, self.settings.mode >= Mode::Expert, wrapping),
            "Filament" => rules::filament(c, variant, bambu),
            _ => rules::process(c, variant, scope == Scope::Global, bambu, wrapping),
        };
        let query = self.settings.query.trim().to_lowercase();
        let tab = self.settings.tab;
        ui.horizontal_wrapped(|ui| {
            let mut last = "";
            for (page, _, _) in settings::fields(tab) {
                if last != page {
                    let label = self.cat.gettext(page);
                    ui.selectable_value(&mut self.settings.page, page, label);
                    last = page;
                }
            }
        });
        let mut action = None;
        let saved = self.settings.bundle.as_ref().and_then(|b| {
            let collection = b.collection(kind);
            collection.find(&collection.edited.as_ref()?.name)
        });
        let cat = &self.cat;
        ScrollArea::vertical().id_salt(("fields", tab, self.settings.page, scope)).auto_shrink([false, false]).show(
            ui,
            |ui| {
                let mut last = "";
                for (index, (page, group, key)) in settings::fields(tab).enumerate() {
                    if !scope.allows(key)
                        || !rules.visible(key)
                        || PRINT_CONFIG.get(key).is_some_and(|d| d.mode > self.settings.mode)
                    {
                        continue;
                    }
                    if query.is_empty() {
                        if page != self.settings.page {
                            continue;
                        }
                    } else if !key.contains(&query)
                        && !PRINT_CONFIG.get(key).is_some_and(|d| cat.gettext(d.label).to_lowercase().contains(&query))
                    {
                        continue;
                    }
                    if group != last && !query.is_empty() {
                        ui.small(cat.gettext(page));
                    }
                    if group != last {
                        ui.add_space(5.);
                        ui.strong(cat.gettext(group));
                        ui.separator();
                        last = group;
                    }
                    let Some(def) = PRINT_CONFIG.get(key) else {
                        ui.add_enabled(false, Label::new(key));
                        continue;
                    };
                    let Some(option) = c.get(key) else {
                        ui.add_enabled(false, Label::new(cat.gettext(def.label)));
                        continue;
                    };
                    let fallback = def.default_option();
                    let base = if scope == Scope::Global {
                        saved.and_then(|p| p.config.get(key)).unwrap_or(&fallback)
                    } else {
                        parent.get(key).unwrap_or(&fallback)
                    };
                    let slot = if option.is_vector() {
                        let column = if columns.pairs.contains(&key) {
                            variant * 2
                        } else if columns.keys.contains(&key) {
                            variant
                        } else {
                            ids.get(variant).map_or(variant, |id| id.saturating_sub(1).max(0) as usize)
                        };
                        column.min(option.len().unwrap_or_default().saturating_sub(1))
                    } else {
                        0
                    };
                    ui.push_id((tab, index, key, scope, slot), |ui| {
                        let field = widgets::Field {
                            cat,
                            def,
                            option,
                            base,
                            slot,
                            enabled: rules.enabled(key),
                            single_gantry: key == "imex_tool_layout" && c.int("imex_gantry_count").unwrap_or(1) < 2,
                        };
                        if let Some(edit) = field.draw(ui, &mut self.settings.draft) {
                            action = Some((
                                Change {
                                    key,
                                    value: option.clone(),
                                    scope,
                                    index: slot,
                                    kind,
                                    bambu,
                                    wrapping,
                                    answers: Default::default(),
                                    revision: self.editor.revision,
                                },
                                edit,
                            ));
                        }
                    });
                }
            },
        );
        if let Some((change, edit)) = action {
            self.apply_field(change, edit);
        }
    }
}
