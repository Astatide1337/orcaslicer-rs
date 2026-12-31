//! egui equivalents of Tab, OptionsGroup and Field.
use crate::controls::Tip;
use crate::{
    App,
    fields::{Change, Scope},
    look::{self, Look},
    rules, settings, tool_switch, widgets,
};
use eframe::egui::*;
use orca_config::defs::{Mode, PRINT_CONFIG};
use orca_presets::Kind;
/// The words at the start of a row. The limits of the motion have their whole names.
fn row_label(def: &orca_config::defs::OptionDef, page: &str) -> &'static str {
    let names = if page == "Motion ability" { [def.full_label, def.label] } else { [def.label, def.full_label] };
    names.into_iter().find(|n| !n.is_empty()).unwrap_or(def.key)
}
impl App {
    /// Bambu Lab printers with two nozzles group the filaments for each of them.
    pub fn groups_filaments(&self) -> bool {
        let c = &self.editor.scene.config;
        c.floats("nozzle_diameter").is_some_and(|v| v.len() == 2) && self.printer_kind(c).0
    }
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
    /// `get_toolhead_display_name`: what the two nozzles of a printer of Bambu Lab are called, the left one first.
    pub fn tool_heads(&self, c: &orca_config::DynamicConfig) -> Option<[String; 2]> {
        let model = c.string("printer_model").unwrap_or_default();
        let id = &self.settings.bundle.as_ref()?.vendors.get("BBL")?.models.get(model)?.model_id;
        let named = self.settings.tool_heads.get(id).cloned();
        Some(named.unwrap_or_else(|| ["Left Nozzle", "Right Nozzle"].map(String::from)))
    }
    /// `Sidebar::should_show_SEMM_buttons`
    pub fn changes_filaments(&self) -> bool {
        let c = &self.editor.scene.config;
        c.bool("single_extruder_multi_material") == Some(true) || self.printer_kind(c).0
    }
    pub fn settings_panel(&mut self, ui: &mut Ui) {
        let look = Look::of(ui);
        let edit_icon = self.icon("edit");
        let signs = [self.icon("multi_extruder"), self.icon("extruder_sync")];
        let mut pictures = std::collections::HashMap::new();
        for (_, group, _) in settings::fields(self.settings.tab) {
            if !pictures.contains_key(group)
                && let Some(icon) = look::group_icon(group).and_then(|name| self.icon(name))
            {
                pictures.insert(group, icon);
            }
        }
        if self.settings.searching || !self.settings.query.is_empty() {
            let hint = self.tr("Search in preset");
            let field = TextEdit::singleline(&mut self.settings.query).hint_text(hint).margin(vec2(8., 6.));
            let response = ui.horizontal(|ui| {
                ui.add_space(33.);
                ui.add(field.desired_width(ui.available_width() - 60.))
            });
            let response = response.inner;
            if std::mem::take(&mut self.settings.focus_search) {
                response.request_focus();
            }
            if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.settings.query.clear();
                self.settings.searching = false;
            }
        } else {
            self.settings.focus_search = false;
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
        let objects = self.prepare.object_settings && kind == Kind::Process;
        if let Some(obj) = selected.filter(|_| objects) {
            if !matches!(*scope,Scope::Object(id)|Scope::Part(id,_)|Scope::Layer(id,_) if id==obj.id) {
                *scope = Scope::Object(obj.id);
            }
            let parts = obj.volumes.len() > 1;
            if parts || !obj.layer_config_ranges.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(14.);
                    ui.selectable_value(scope, Scope::Object(obj.id), self.cat.tr("Object")).tip(&obj.name);
                    for (n, ([lo, hi], _)) in obj.layer_config_ranges.iter().enumerate() {
                        ui.selectable_value(scope, Scope::Layer(obj.id, n), format!("{lo}–{hi} mm"));
                    }
                    for (i, part) in obj.volumes.iter().enumerate().filter(|_| parts) {
                        let name = format!("{} {}", self.cat.tr("Part"), i + 1);
                        ui.selectable_value(scope, Scope::Part(obj.id, part.id), name).tip(&part.name);
                    }
                });
            }
        } else if objects {
            return;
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
        let count = c.strings(columns.variant).map_or(0, <[String]>::len);
        let ids = c.ints(columns.id).unwrap_or_default();
        let count = c.floats("nozzle_diameter").map_or(1, |v| v.len().max(1)).max(count);
        let selected_slot = self.settings.profiles.filament;
        if kind == Kind::Filament && ids.get(self.settings.variant).copied() != Some(selected_slot as i32 + 1) {
            self.settings.variant = ids.iter().position(|&id| id == selected_slot as i32 + 1).unwrap_or(selected_slot);
        }
        self.settings.variant = self.settings.variant.min(count - 1);
        let heads = self.tool_heads(c);
        let tags = tool_switch::tags(&self.cat, c, kind, selected_slot, heads.as_ref());
        let chosen = tool_switch::selected(&tags, c, kind, self.settings.variant);
        if let Some(tag) = chosen {
            self.settings.variant = tags[tag].column;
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
        // The settings of the printer and the filament are in a window of their own.
        let window = tab != "Process";
        const FREQUENT: [&str; 4] = ["layer_height", "sparse_infill_density", "wall_loops", "enable_support"];
        let mut pages: Vec<_> = settings::fields(tab).map(|f| f.0).collect();
        pages.dedup();
        // `TabPrintModel` has the frequent settings first and only pages with a setting for objects.
        if scope != Scope::Global {
            let shown = |page| settings::fields(tab).any(|f| f.0 == page && scope.allows(f.2));
            pages.retain(|p| shown(*p));
            pages.insert(0, "Frequent");
        }
        // A page without a setting in this mode isn't shown.
        let mode = self.settings.mode;
        pages.retain(|p| {
            let mut fields = settings::fields(tab).filter(|f| f.0 == *p);
            *p == "Frequent"
                // `TabFilament` keeps this page, empty as it is for a printer without the settings.
                || (tab, *p) == ("Filament", "Multimaterial")
                || fields.any(|f| rules.visible(f.2) && PRINT_CONFIG.get(f.2).is_none_or(|d| d.mode <= mode))
        });
        if !pages.contains(&self.settings.page) {
            self.settings.page = pages.first().copied().unwrap_or_default();
        }
        ui.add_space(6.);
        let labels = crate::mode::Labels::new(&self.desktop, self.dark);
        let dirty = match (&self.settings.bundle, scope) {
            (Some(b), Scope::Global) => b.collection(kind).dirty_options(),
            _ => Vec::new(),
        };
        let marked = |page: &str| {
            let mut own = settings::fields(tab).filter(|f| f.0 == page);
            own.any(|f| dirty.iter().any(|key| key.split('#').next() == Some(f.2)))
        };
        let tabs = ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            let bold = look::bold(ui, 14.);
            let texts: Vec<_> = pages
                .iter()
                .map(|p| ui.painter().layout_no_wrap(self.cat.tr(p).into(), bold.clone(), look.text))
                .collect();
            let used: f32 = texts.iter().map(|t| t.size().x).sum();
            let gap =
                ((ui.available_width() - 28. - used) / texts.len() as f32).clamp(10., if window { 31. } else { 28. });
            ui.add_space(14. - gap / 2.);
            for (page, text) in pages.iter().zip(texts) {
                let (rect, r) = ui.allocate_exact_size(vec2(text.size().x + gap, 26.), Sense::click());
                let place = rect.center() - text.size() / 2. - vec2(0., 2.);
                let marked = marked(page).then_some(labels.modified());
                if *page == self.settings.page {
                    ui.painter().galley_with_override_text_color(place, text, marked.unwrap_or(look.text));
                    let line = Rect::from_min_max(
                        pos2(place.x - 4., rect.bottom() - 3.),
                        pos2(rect.right() - gap / 2. + 4., rect.bottom()),
                    );
                    ui.painter().rect_filled(line, 1., look::TEAL);
                } else {
                    let colour = if r.hovered() { look::TEAL } else { marked.unwrap_or(look.soft) };
                    let font = FontId::proportional(14.);
                    ui.painter().text(
                        rect.center() - vec2(0., 2.),
                        Align2::CENTER_CENTER,
                        self.cat.tr(page),
                        font,
                        colour,
                    );
                }
                r.widget_info(|| WidgetInfo::labeled(WidgetType::SelectableLabel, true, self.cat.tr(page)));
                if r.clicked() {
                    self.settings.page = page;
                }
            }
        });
        ui.painter().hline(ui.max_rect().x_range(), tabs.response.rect.bottom(), Stroke::new(1., look.line));
        ui.add_space(3.);
        // The mark fades within two seconds.
        let now = ui.input(|i| i.time);
        let show = self.settings.show.filter(|(_, since)| since.is_none_or(|t| now - t < 2.));
        self.settings.show = show.map(|(key, since)| (key, since.or(Some(now))));
        if show.is_some() {
            ui.ctx().request_repaint();
        }
        let mut copy = false;
        if let Some(chosen) = chosen {
            // `update_extruder_switch_colors`
            const MARKED: [&str; 6] =
                ["Speed", "Motion ability", "Filament", "Setting Overrides", "Multimaterial", "Extruder"];
            let saved = self.settings.bundle.as_ref().and_then(|b| {
                let collection = b.collection(kind);
                Some(&collection.find(&collection.edited.as_ref()?.name)?.config)
            });
            let base = crate::changes::first_column(c, kind, selected_slot);
            let differs = |key: &str, column: usize| {
                let (Some(now), Some(before)) = (c.get(key), saved.and_then(|c| c.get(key))) else { return false };
                let same = |i| crate::fields::text(now, i) == crate::fields::text(before, i - base);
                match columns.pairs.contains(&key) {
                    true => !(same(2 * column) && same(2 * column + 1)),
                    false => columns.keys.contains(&key) && !same(column),
                }
            };
            let page = self.settings.page;
            let own = || settings::fields(tab).filter(|f| f.0 == page && MARKED.contains(&page));
            let changed: Vec<_> = tags.iter().map(|tag| own().any(|f| differs(f.2, tag.column))).collect();
            let copies = tool_switch::copies(c, kind, page, &tags[chosen]);
            let hint = self.cat.tr(if copies {
                "Synchronize the modification of parameters to the corresponding parameters of another extruder."
            } else {
                "Synchronization of different extruder drives or nozzle volume types is not supported."
            });
            match tool_switch::show(ui, &tags, chosen, &changed, signs, (hint, copies)) {
                Some(tool_switch::Click::Tag(tag)) => self.settings.variant = tags[tag].column,
                Some(tool_switch::Click::Copy) => copy = true,
                None => {}
            }
        }
        let first = crate::changes::first_column(c, kind, selected_slot);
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
        let cat = &self.cat;
        ScrollArea::vertical().id_salt(("fields", tab, self.settings.page, scope)).auto_shrink([false, false]).show(
            ui,
            |ui| {
                let mut last = "";
                let frequent = self.settings.page == "Frequent" && query.is_empty();
                ui.spacing_mut().item_spacing.y = 0.;
                let mut rows: Vec<_> = settings::fields(tab).enumerate().collect();
                if frequent {
                    ui.add_space(7.);
                    rows.sort_by_key(|row| FREQUENT.iter().position(|key| *key == row.1.2));
                }
                let mut lines = Vec::new();
                for (index, (page, group, key)) in rows {
                    if !scope.allows(key)
                        || !rules.visible(key)
                        || PRINT_CONFIG.get(key).is_some_and(|d| d.mode > self.settings.mode)
                    {
                        continue;
                    }
                    if frequent {
                        if !FREQUENT.contains(&key) {
                            continue;
                        }
                    } else if query.is_empty() {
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
                    if group != last && !frequent {
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 35.), Sense::hover());
                        let y = rect.center().y + 2.;
                        if let Some(icon) = pictures.get(group) {
                            let place = Rect::from_center_size(pos2(rect.left() + 14., y), Vec2::splat(18.));
                            icon.clone().paint_at(ui, place);
                        }
                        let font = look::bold(ui, look::TEXT);
                        let place = pos2(rect.left() + 29., y);
                        let text = ui.painter().text(place, Align2::LEFT_CENTER, cat.tr(group), font, look.text);
                        let line = (text.right() + 8.)..=(rect.right() - 6.);
                        ui.painter().hline(line, y, Stroke::new(1., look.header));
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
                                let field = crate::controls::tick(ui, &mut warn, cat.tr("Pre-slice warnings"));
                                warnings = field.tip(cat.tr(tip)).changed().then_some(warn);
                            }
                            let saved = saved.map(|p| &p.config);
                            modes = crate::modes_editor::draw(ui, c, saved, &mut self.settings.draft, cat, edit_icon.clone());
                        }
                        continue;
                    }
                    // The fields of this row: one, or those of its line.
                    let line = window.then(|| crate::params::line(key)).flatten().filter(|_| query.is_empty());
                    if let Some(line) = line {
                        if lines.contains(&line.0) {
                            continue;
                        }
                        lines.push(line.0);
                    }
                    let keys: Vec<_> = match line {
                        Some(line) => {
                            let shown = |k: &&str| {
                                rules.visible(k) && PRINT_CONFIG.get(k).is_some_and(|d| d.mode <= self.settings.mode)
                            };
                            line.2.iter().copied().filter(shown).collect()
                        }
                        None => vec![key],
                    };
                    let row = window.then(|| {
                        if let Some(height) = crate::params::box_height(key) {
                            return (height, true);
                        }
                        let text = line.map_or_else(|| row_label(def, page), |l| l.0);
                        let font = FontId::proportional(look::TEXT);
                        let wrapped = ui.painter().layout(
                            cat.tr(text).into(),
                            font,
                            look.text,
                            crate::params::Place::LABEL_WIDTH,
                        );
                        ((wrapped.rows.len() as f32 * 18. + 14.).max(33.), false)
                    });
                    if let Some((height, true)) = row {
                        if let Some(option) = c.get(key)
                            && let Some(edit) = ui
                                .push_id((tab, index, key), |ui| {
                                    widgets::text_box(ui, cat, def, option, height, &mut self.settings.draft, &edit_icon)
                                })
                                .inner
                        {
                            action = Some((
                                Change {
                                    key,
                                    value: option.clone(),
                                    scope,
                                    index: 0,
                                    kind,
                                    bambu,
                                    wrapping,
                                    answers: Default::default(),
                                    revision: self.editor.revision,
                                },
                                edit,
                            ));
                        }
                        continue;
                    }
                    let row = row.map(|(height, _)| {
                        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover()).0
                    });
                    for (column, key) in keys.into_iter().enumerate() {
                    let Some(def) = PRINT_CONFIG.get(key) else { continue };
                    let place = row.map(|row| crate::params::Place {
                        row,
                        label: (column == 0).then(|| {
                            let (text, tip) = line.map_or_else(|| (row_label(def, page), def.tooltip), |l| (l.0, l.1));
                            let tip = if tip.is_empty() { def.tooltip } else { tip };
                            (cat.tr(text).into(), cat.tr(tip).into())
                        }),
                        sub: line
                            .map(|_| crate::params::sublabel(key, def.label))
                            .filter(|label| !label.is_empty())
                            .map(|label| cat.tr(label).into()),
                        column,
                        ticked: line.is_some_and(|l| {
                            PRINT_CONFIG.get(l.2[0]).is_some_and(|d| d.label.is_empty())
                        }),
                    });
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
                            place,
                            labels,
                            system: if scope == Scope::Global { system.and_then(|p| p.config.get(key)) } else { None },
                            cat,
                            def,
                            option,
                            base,
                            slot,
                            own: if columns.keys.contains(&key) { slot.saturating_sub(first) } else { slot },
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
        if copy && let Some(chosen) = chosen {
            self.copy_values(kind, &tags, chosen);
        }
    }
}
