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
    /// Whether the printer is one of Bambu Lab, and whether it can detect wrapped nozzles.
    pub fn printer_kind(&self, c: &orca_config::DynamicConfig) -> (bool, bool) {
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
        (bambu, wrapping)
    }
    pub fn settings_panel(&mut self, ui: &mut Ui) {
        self.preset_controls(ui);
        self.nozzle_controls(ui);
        self.parameters(ui);
        let edit_icon = self.icon("edit");
        let scene = &self.editor.scene;
        if scene.config.floats("nozzle_diameter").is_some_and(|v| v.len() == 2) {
            let plate = scene.current;
            ui.menu_button(self.tr("Filament grouping"), |ui| {
                if ui.button(self.tr("Global settings")).clicked() {
                    self.open_grouping(crate::filament_grouping::Scope::Global);
                    ui.close();
                }
                if ui.button(self.tr("Plate Settings")).clicked() {
                    self.open_grouping(crate::filament_grouping::Scope::Plate(plate));
                    ui.close();
                }
            });
        }
        ui.horizontal(|ui| {
            for (mode, name) in [(Mode::Simple, "Simple"), (Mode::Advanced, "Advanced"), (Mode::Expert, "Expert")] {
                let label = self.cat.context("Settings Mode", name);
                if ui.selectable_value(&mut self.settings.mode, mode, label).changed() {
                    self.desktop.select_mode(mode);
                }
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
            if !matches!(*scope,Scope::Object(id)|Scope::Part(id,_)|Scope::Layer(id,_) if id==obj.id) {
                *scope = Scope::Global;
            }
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(scope, Scope::Global, self.cat.tr("Global"));
                ui.selectable_value(scope, Scope::Object(obj.id), self.cat.tr("Object")).on_hover_text(&obj.name);
                for (n, ([lo, hi], _)) in obj.layer_config_ranges.iter().enumerate() {
                    ui.selectable_value(scope, Scope::Layer(obj.id, n), format!("{lo}–{hi} mm"));
                }
                for (i, part) in obj.volumes.iter().enumerate() {
                    ui.selectable_value(
                        scope,
                        Scope::Part(obj.id, part.id),
                        format!("{} {}", self.cat.tr("Part"), i + 1),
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
        let selected_slot = self.settings.profiles.filament;
        if kind == Kind::Filament && ids.get(self.settings.variant).copied() != Some(selected_slot as i32 + 1) {
            self.settings.variant = ids.iter().position(|&id| id == selected_slot as i32 + 1).unwrap_or(selected_slot);
        }
        self.settings.variant = self.settings.variant.min(count - 1);
        if count > 1 && (kind != Kind::Filament || ids.iter().filter(|&&id| id == selected_slot as i32 + 1).count() > 1)
        {
            ui.horizontal_wrapped(|ui| {
                ui.label(self.cat.tr("Extruder"));
                for i in 0..count {
                    let id = ids.get(i).copied().unwrap_or(i as i32 + 1);
                    if kind == Kind::Filament && id != selected_slot as i32 + 1 {
                        continue;
                    }
                    let name = variants.get(i).map_or("", String::as_str);
                    ui.selectable_value(&mut self.settings.variant, i, format!("{id} {name}"));
                }
            });
        }
        let variant = self.settings.variant;
        let (bambu, wrapping) = self.printer_kind(c);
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
                    let label = self.cat.tr(page);
                    ui.selectable_value(&mut self.settings.page, page, label);
                    last = page;
                }
            }
        });
        // The mark fades within two seconds.
        let now = ui.input(|i| i.time);
        let show = self.settings.show.filter(|(_, since)| since.is_none_or(|t| now - t < 2.));
        self.settings.show = show.map(|(key, since)| (key, since.or(Some(now))));
        if show.is_some() {
            ui.ctx().request_repaint();
        }
        let mut action = None;
        let mut modes = None;
        let mut warnings = None;
        let saved = self.settings.bundle.as_ref().and_then(|b| {
            let collection = b.collection(kind);
            collection.find(&collection.edited.as_ref()?.name)
        });
        let system = saved.and_then(|p| {
            if p.vendor.is_some() {
                Some(p)
            } else {
                self.settings.bundle.as_ref()?.collection(kind).find_parent(p.inherits())
            }
        });
        let labels = crate::mode::Labels::new(&self.desktop, self.dark);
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
                        && !PRINT_CONFIG.get(key).is_some_and(|d| {
                            [d.label, d.full_label].iter().any(|label| cat.tr(label).to_lowercase().contains(&query))
                        })
                    {
                        continue;
                    }
                    if group != last && !query.is_empty() {
                        ui.small(cat.tr(page));
                    }
                    if group != last {
                        ui.add_space(5.);
                        ui.strong(cat.tr(group));
                        ui.separator();
                        last = group;
                    }
                    let Some(def) = PRINT_CONFIG.get(key) else {
                        ui.add_enabled(false, Label::new(key));
                        continue;
                    };
                    if orca_config::imex::KEYS.contains(&key) {
                        if key == "imex_mode_names" && c.bool("is_imex") == Some(true) {
                            if self.settings.mode >= Mode::Advanced {
                                let mut warn = self.desktop.text("imex_pre_slice_warnings") != "false";
                                let tip = "Show a warning dialog before slicing if IDEX/IQEX parallel mode concerns are detected (bed temperature conflicts, filament type mismatches, multi-material conflicts). Can be suppressed from the dialog itself. Re-enable here if suppressed accidentally.";
                                let field = ui.checkbox(&mut warn, cat.tr("Pre-slice warnings"));
                                warnings = field.on_hover_text(cat.tr(tip)).changed().then_some(warn);
                            }
                            let saved = saved.map(|p| &p.config);
                            modes = crate::modes_editor::draw(ui, c, saved, &mut self.settings.draft, cat, edit_icon.clone());
                        }
                        continue;
                    }
                    let Some(option) = c.get(key) else {
                        ui.add_enabled(false, Label::new(cat.tr(def.label)));
                        continue;
                    };
                    let fallback = def.default_option();
                    let base = if scope == Scope::Global {
                        saved.and_then(|p| p.config.get(key)).unwrap_or(&fallback)
                    } else {
                        parent.get(key).unwrap_or(&fallback)
                    };
                    let slot = if option.is_vector() && page != "Motion ability" {
                        let column = if columns.pairs.contains(&key) {
                            variant * 2
                        } else if columns.keys.contains(&key) {
                            variant
                        } else if kind == Kind::Filament {
                            selected_slot
                        } else {
                            ids.get(variant).map_or(variant, |id| id.saturating_sub(1).max(0) as usize)
                        };
                        column.min(option.len().unwrap_or_default().saturating_sub(1))
                    } else {
                        0
                    };
                    if let Some((_, since)) = show.filter(|s| s.0 == key) {
                        let place = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 24.));
                        let fade = 0.4 * (1. - since.map_or(0., |t| now - t) / 2.) as f32;
                        ui.painter().rect_filled(place, 3., ui.visuals().warn_fg_color.gamma_multiply(fade));
                        if since.is_none() {
                            ui.scroll_to_rect(place, Some(Align::Center));
                        }
                    }
                    ui.push_id((tab, index, key, scope, slot), |ui| {
                        let field = widgets::Field {
                            labels,
                            system: if scope == Scope::Global { system.and_then(|p| p.config.get(key)) } else { None },
                            cat,
                            def,
                            option,
                            base,
                            slot,
                            enabled: rules.enabled(key),
                            single_gantry: key == "imex_tool_layout" && c.int("imex_gantry_count").unwrap_or(1) < 2,
                        };
                        let state = (tab == "Filament" && page == "Setting Overrides")
                            .then(|| crate::overrides::Override::new(c, key, slot))
                            .flatten();
                        if let Some(edit) = field.draw_inherited(
                            ui,
                            &mut self.settings.draft,
                            state.as_ref(),
                            saved.map_or("", |p| p.name.as_str()),
                        ) {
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
        self.parameter_table(ui.ctx(), bambu, wrapping);
        if let Some((change, edit)) = action {
            self.apply_field(change, edit);
        }
        if let Some(on) = warnings {
            self.desktop.config.settings["app"]["imex_pre_slice_warnings"] = if on { "true" } else { "false" }.into();
        }
        if let Some(action) = modes {
            self.change_modes(action);
        }
    }
}
