//! The printer, filament and process cards of the sidebar: Plater.cpp `Sidebar`, ParamsPanel.cpp.
use crate::{
    App, chooser,
    look::{self, Look},
    profiles::{Dialog, Switch},
    settings,
};
use eframe::egui::*;
use orca_config::{
    Value,
    defs::PRINT_CONFIG,
    enums::{ConfigEnum, NozzleVolumeType as Volume},
    variants::get_nozzle_volume_type_string,
};
use orca_presets::Kind;

/// `bed_type_thumbnails`, in the order of BedType without the default.
const BEDS: [&str; 6] =
    ["bed_cool", "bed_engineering", "bed_high_templ", "bed_pei", "bed_pei_cool", "bed_cool_supertack"];

fn nozzle_diameter_label(diameter: f64, variant: &str, choices: &[(String, String)]) -> String {
    let physical = diameter.to_string();
    let end = variant.find(|ch: char| !ch.is_ascii_digit() && ch != '.').unwrap_or(variant.len());
    if variant[..end] == physical && choices.iter().any(|(option, _)| option == variant) {
        variant.into()
    } else {
        physical
    }
}

#[test]
fn nozzle_row_displays_the_physical_or_named_diameter() {
    let choices = [("0.4HS".into(), "Printer 0.4HS".into())];
    assert_eq!(nozzle_diameter_label(0.4, "0.4HS", &choices), "0.4HS");
    assert_eq!(nozzle_diameter_label(0.6, "0.4HS", &choices), "0.6");
}

impl App {
    /// A picture from a file, loaded once.
    fn thumbnail(&mut self, ctx: &Context, path: &std::path::Path) -> Option<TextureHandle> {
        self.thumbnails.entry(path.to_owned()).or_insert_with(|| crate::guide::pages::picture(ctx, path)).clone()
    }
    fn printer_card(&mut self, ui: &mut Ui) {
        let look = Look::of(ui);
        let Some(b) = self.settings.bundle.as_ref() else { return };
        let printer = b.printers.edited.clone();
        let model = printer.as_ref().and_then(|p| p.config.string("printer_model")).unwrap_or_default().to_owned();
        let variant = printer.as_ref().and_then(|p| p.config.string("printer_variant")).unwrap_or_default().to_owned();
        let name = printer.as_ref().map(|p| p.name.clone()).unwrap_or_default();
        let shown = b.printers.find(&name).map_or(name.as_str(), chooser::label).to_owned();
        let shown = if b.printers.current_is_dirty() { format!("* {shown}") } else { shown };
        let physical = b.physical_printers.selected_full_name();
        let shown = if physical.is_empty() { shown } else { physical };
        let known = b.vendors.iter().find_map(|(v, p)| p.models.values().find(|m| m.name == model).map(|m| (v, m)));
        let cover = known.map(|(vendor, _)| self.root.join("profiles").join(vendor).join(format!("{model}_cover.png")));
        let refused = known.map(|(_, m)| m.unsupported_beds.clone()).unwrap_or_default();
        let bed = b.project_config.int("curr_bed_type").unwrap_or(1).clamp(1, 6) as usize;
        // The same printer with other nozzles.
        let others: Vec<_> = b
            .printers
            .presets
            .values()
            .filter(|p| p.vendor.is_some() && !model.is_empty() && p.config.string("printer_model") == Some(&model))
            .filter_map(|p| Some((p.config.string("printer_variant")?.to_owned(), p.name.clone())))
            .collect();
        let art = [cover, Some(self.root.join(format!("images/{}.png", BEDS[bed - 1])))]
            .map(|path| path.and_then(|p| self.thumbnail(ui.ctx(), &p)));
        let config = &self.editor.scene.config;
        // `Sidebar::layout_printer` hides the plate where the printer has only one kind of it.
        let bambu = self.printer_kind(config).0;
        let beds = bambu || config.bool("support_multi_bed_types") == Some(true);
        let (flow, count) = config.support_different_extruders();
        let nozzles = config.floats("nozzle_diameter").unwrap_or_default().to_vec();
        let dual = bambu && count == 2;
        let mixed_diameter = !bambu && count > 1 && nozzles.windows(2).any(|pair| pair[0] != pair[1]);
        let nozzle_rows = dual || flow || mixed_diameter;
        let mut flows = config.enums("nozzle_volume_type").unwrap_or_default().to_vec();
        flows.resize(nozzles.len(), Volume::Standard as i32);
        let flow_options: Vec<_> = nozzles
            .iter()
            .enumerate()
            .map(|(index, &diameter)| {
                let mut volumes = config.get_extruder_supported_nozzle_volume_types(index);
                volumes.retain(|v| match v {
                    Volume::HighFlow => diameter != 0.2 && model != "Bambu Lab X1E",
                    Volume::E3DHighFlow => diameter == 0.4 || diameter == 0.6,
                    _ => true,
                });
                if config
                    .ints("extruder_max_nozzle_count")
                    .and_then(|v| v.get(index))
                    .is_some_and(|n| (2..i32::MAX).contains(n))
                {
                    volumes.insert(Volume::Hybrid);
                }
                volumes
            })
            .collect();
        let mut flow_changed = false;
        let material = match config.get("nozzle_type").map(|v| &v.value) {
            Some(Value::Enums(v)) => v.first().copied().unwrap_or(0),
            _ => 0,
        };
        let material = match material {
            1 => self.tr("Hardened Steel"),
            2 => self.tr("Stainless Steel"),
            3 => self.tr("Tungsten Carbide"),
            4 => self.tr("Brass"),
            _ => "-".into(),
        };
        let mut action = None;
        let mut plate = None;
        ui.add_space(11.);
        ui.horizontal(|ui| {
            ui.add_space(13.);
            ui.spacing_mut().item_spacing.x = 4.;
            let extra = if dual {
                82.
            } else if beds {
                160.
            } else {
                86.
            };
            let wide = (ui.available_width() - extra).max(120.);
            let card = |ui: &mut Ui, width: f32| {
                let (rect, r) = ui.allocate_exact_size(vec2(width, 60.), Sense::click());
                let line = if r.hovered() { look::TEAL } else { look.line };
                ui.painter().rect(rect, 5., look.panel, Stroke::new(1., line), StrokeKind::Inside);
                (rect, r)
            };
            let (rect, r) = card(ui, wide);
            if let Some(art) = &art[0] {
                let place = Rect::from_min_size(rect.min + vec2(10., 10.), Vec2::splat(40.));
                Image::new(art).fit_to_exact_size(place.size()).paint_at(ui, place);
            }
            look::chevron(ui.painter(), pos2(rect.left() + 63., rect.center().y), look.soft);
            let text = WidgetText::from(RichText::new(&shown).size(look::TEXT).color(look.text));
            let text = text.into_galley(ui, Some(TextWrapMode::Truncate), rect.width() - 84., TextStyle::Body);
            ui.painter().galley(pos2(rect.left() + 76., rect.center().y - text.size().y / 2.), text, look.text);
            r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, &shown));
            let r = r.on_hover_text(&name);
            look::list(&r, |ui| {
                let b = self.settings.bundle.as_ref().unwrap();
                for (label, printer) in b.physical_printers.printers() {
                    for preset in &printer.preset_names {
                        let full = format!("{label} * {preset}");
                        let on = b.physical_printers.selected_full_name() == full;
                        let row = Button::selectable(on, &full);
                        if ui.add_enabled(b.printers.find(preset).is_some(), row).clicked() {
                            action = Some(Switch {
                                kind: Kind::Machine,
                                name: preset.clone(),
                                physical: Some(full),
                                slot: 0,
                            });
                        }
                    }
                }
                if let Some(name) = chooser::picker(ui, b, &self.desktop, Kind::Machine, &name, &self.cat) {
                    action = Some(Switch { kind: Kind::Machine, name, slot: 0, physical: None });
                }
                ui.separator();
                self.tools_menu(ui);
            });

            if !dual {
                let (rect, r) = card(ui, 70.);
                let at = |x: f32, y: f32| rect.min + vec2(x, y);
                let word = self.tr("Variant");
                ui.painter().text(at(35., 9.), Align2::CENTER_CENTER, word, FontId::proportional(11.), look.text);
                look::chevron(ui.painter(), at(13., 29.), look.soft);
                ui.painter().text(
                    at(26., 29.),
                    Align2::LEFT_CENTER,
                    &variant,
                    FontId::proportional(look::TEXT),
                    look.text,
                );
                let text = WidgetText::from(RichText::new(&material).size(12.).color(look.text));
                let text = text.into_galley(ui, Some(TextWrapMode::Truncate), 62., TextStyle::Body);
                ui.painter().galley(at(35., 48.) - text.size() / 2., text, look.text);
                r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, &variant));
                let r = if material == "-" { r } else { r.on_hover_text(&material) };
                look::list(&r, |ui| {
                    for (nozzle, preset) in &others {
                        if ui.selectable_label(*nozzle == variant, format!("{nozzle} mm")).clicked() {
                            action =
                                Some(Switch { kind: Kind::Machine, name: preset.clone(), physical: None, slot: 0 });
                        }
                    }
                });
            }
            if !beds {
                return;
            }
            let (rect, r) = card(ui, 70.);
            look::chevron(ui.painter(), rect.min + vec2(13., 29.), look.soft);
            if let Some(art) = &art[1] {
                let place = Rect::from_min_size(rect.min + vec2(24., 10.), Vec2::splat(40.));
                Image::new(art).fit_to_exact_size(place.size()).paint_at(ui, place);
            }
            let def = PRINT_CONFIG.get("curr_bed_type").unwrap();
            let title = self.tr(def.enum_labels[bed - 1]);
            r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, &title));
            let r = r.on_hover_text(title);
            look::list(&r, |ui| {
                for (i, label) in def.enum_labels.iter().enumerate() {
                    if refused.iter().any(|v| v.as_str() == def.enum_values[i]) {
                        continue;
                    }
                    if ui.selectable_label(i + 1 == bed, self.cat.tr(label)).clicked() {
                        plate = Some(i as i32 + 1);
                    }
                }
            });
        });
        if nozzle_rows && !nozzles.is_empty() {
            let rows = if dual || !bambu { nozzles.len() } else { 1 };
            ui.horizontal(|ui| {
                ui.add_space(13.);
                let width = ((ui.available_width() - 13.) / rows as f32).max(110.);
                for (index, (&diameter, current)) in nozzles.iter().zip(&mut flows).take(rows).enumerate() {
                    ui.push_id(("printer nozzle", index), |ui| {
                        let title = match (dual, index) {
                            (true, 0) => "Left Nozzle",
                            (true, 1) => "Right Nozzle",
                            _ => "Nozzle",
                        };
                        let label = nozzle_diameter_label(diameter, &variant, &others);
                        let volumes = &flow_options[index];
                        ui.vertical(|ui| {
                            ui.set_max_width(width);
                            ui.label(self.tr(title));
                            ui.horizontal(|ui| {
                                if !dual {
                                    ui.label(&label);
                                } else {
                                    ComboBox::from_id_salt("diameter").width(86.).selected_text(&label).show_ui(
                                        ui,
                                        |ui| {
                                            for (nozzle, preset) in &others {
                                                if ui.selectable_label(*nozzle == label, nozzle).clicked() {
                                                    action = Some(Switch {
                                                        kind: Kind::Machine,
                                                        name: preset.clone(),
                                                        slot: 0,
                                                        physical: None,
                                                    });
                                                }
                                            }
                                        },
                                    );
                                }
                                if flow && !volumes.is_empty() {
                                    let selected = Volume::from_i32(*current).filter(|v| volumes.contains(v));
                                    let selected = selected.or_else(|| volumes.last().copied()).unwrap();
                                    let text = self.tr(get_nozzle_volume_type_string(selected));
                                    // A resizable SidePanel also measures its children. Filling the
                                    // available width from inside this row can widen it on every frame.
                                    let flow_width = if rows == 1 { 330. } else { 95. };
                                    let button = look::choice(ui, vec2(flow_width, 22.), 1, &text, None);
                                    look::list(&button, |ui| {
                                        for &volume in volumes {
                                            if ui
                                                .selectable_label(
                                                    volume == selected,
                                                    self.tr(get_nozzle_volume_type_string(volume)),
                                                )
                                                .clicked()
                                            {
                                                *current = volume as i32;
                                                flow_changed = true;
                                            }
                                        }
                                    });
                                }
                            });
                        });
                    });
                }
            });
        }
        if flow_changed {
            let b = self.settings.bundle.as_mut().unwrap();
            b.project_config.insert("nozzle_volume_type", Value::Enums(flows));
            if let Err(error) = self.refresh_profiles() {
                self.message = error.to_string();
            }
        }
        ui.add_space(9.);
        if let Some(s) = action
            && let Err(e) = self.choose(s, false)
        {
            self.message = e.to_string();
        }
        if let Some(bed) = plate {
            let b = self.settings.bundle.as_mut().unwrap();
            let set = b.project_config.set("curr_bed_type", Value::Enum(bed)).map_err(|e| e.to_string());
            if let Err(e) = set.and_then(|()| self.refresh_profiles().map_err(|e| e.to_string())) {
                self.message = e;
            }
        }
    }
    fn filament_cards(&mut self, ui: &mut Ui) {
        let Some(b) = self.settings.bundle.as_ref() else { return };
        let names = b.filament_names.clone();
        let mut action = None;
        let mut edit = None;
        let mut gone = None;
        // Two columns with several filaments, as in `Sidebar::on_filaments_change`.
        let physical: Vec<_> = (0..names.len().max(1)).filter(|&i| !b.is_mixed_filament(i)).collect();
        let columns = if physical.len() > 1 { 2 } else { 1 };
        let action_menu = physical.len() > 1 && self.changes_filaments();
        ui.add_space(13.);
        let width = (ui.available_width() - 13. - 10. * (columns - 1) as f32) / columns as f32;
        for row in physical.chunks(columns) {
            ui.horizontal(|ui| {
                ui.add_space(13.);
                ui.spacing_mut().item_spacing.x = 0.;
                for &slot in row {
                    let b = self.settings.bundle.as_ref().unwrap();
                    let name = names.get(slot).map_or("Default", String::as_str);
                    let coll = b.collection(Kind::Filament);
                    let active = self.settings.profiles.filament == slot;
                    let label = coll.find(name).map_or(name, chooser::label);
                    let vendor = coll.find(name).and_then(|p| p.config.strings("filament_vendor")?.first().cloned());
                    let bambu = vendor.as_deref() == Some("Bambu Lab");
                    let label = if bambu { label.strip_prefix("Bambu ").unwrap_or(label) } else { label };
                    let dirty =
                        active && coll.current_is_dirty() && coll.edited.as_ref().is_some_and(|p| p.name == name);
                    let label = if dirty { format!("* {label}") } else { label.to_owned() };
                    let icon = if bambu { self.icon("BambuStudioBlack") } else { None };
                    ui.push_id(("filament", slot), |ui| {
                        ui.allocate_ui_with_layout(vec2(20., 36.), Layout::left_to_right(Align::Center), |ui| {
                            self.swatch(ui, slot);
                        });
                        ui.add_space(5.);
                        let r = look::choice(ui, vec2(width - 25. - 33., 36.), 0, &label, icon).on_hover_text(name);
                        if r.clicked() && !active && names.len() > slot {
                            action = Some(Switch { kind: Kind::Filament, name: name.into(), physical: None, slot });
                        }
                        look::list(&r, |ui| {
                            let b = self.settings.bundle.as_ref().unwrap();
                            if let Some(name) = chooser::picker(ui, b, &self.desktop, Kind::Filament, name, &self.cat) {
                                action = Some(Switch { kind: Kind::Filament, name, slot, physical: None });
                            }
                            ui.separator();
                            self.tools_menu(ui);
                        });
                        let icon = if action_menu { "menu_filament" } else { "edit" };
                        let button = self.picture(ui, icon, 16., "Click to edit preset");
                        if action_menu {
                            let targets = self.merge_targets(slot);
                            Popup::menu(&button).show(|ui| {
                                if ui.button(self.cat.tr("Edit")).clicked() {
                                    edit = Some((slot, name.to_owned()));
                                    ui.close();
                                }
                                if let Some(target) = self.merge_menu(ui, &targets) {
                                    gone = Some((slot, Some(target)));
                                }
                                if ui.button(self.cat.tr("Decompose Color")).clicked() {
                                    let b = self.settings.bundle.as_ref().unwrap();
                                    self.settings.profiles.decompose =
                                        Some(crate::colour::decompose_dialog::Decompose::new(slot, b, &self.root));
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button(self.cat.tr("Delete")).clicked() {
                                    gone = Some((slot, None));
                                    ui.close();
                                }
                            });
                        } else if button.clicked() {
                            edit = Some((slot, name.to_owned()));
                        }
                        ui.add_space(9.);
                    });
                }
            });
            ui.add_space(4.);
        }
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 0.;
            ui.horizontal_wrapped(|ui| {
                ui.add_space(13.);
                self.filament_controls(ui);
                self.grouping_menu(ui);
            });
        });
        self.mixed_section(ui);
        ui.add_space(8.);
        match gone {
            Some((slot, None)) => return self.delete_filament(slot, None),
            Some((slot, Some(target))) => return self.merge_filament(slot, target),
            None => {}
        }
        if let Some((slot, name)) = edit {
            if slot < names.len() {
                action = Some(Switch { kind: Kind::Filament, name, physical: None, slot });
            }
            self.open_params("Filament");
        }
        if let Some(s) = action
            && let Err(e) = self.choose(s, false)
        {
            self.message = e.to_string();
        }
    }
    /// The settings of the printer or the filament open in their own window, as in `ParamsDialog`.
    pub fn open_params(&mut self, tab: &'static str) {
        if self.settings.tab == "Process" {
            self.settings.process_page = self.settings.page;
        }
        self.settings.tab = tab;
        self.settings.page = settings::fields(tab).next().unwrap().0;
    }
    fn params_dialog(&mut self, ctx: &Context) {
        let tab = self.settings.tab;
        if tab == "Process" {
            return;
        }
        let title = self.tr(if tab == "Printer" { "Printer settings" } else { "Material settings" });
        let mut open = true;
        let size = vec2(560., (ctx.content_rect().height() - 90.).min(640.));
        Window::new(title).id(Id::new("params dialog")).open(&mut open).default_size(size).show(ctx, |ui| {
            ui.set_min_height(size.y - 60.);
            let kind = if tab == "Printer" { Kind::Machine } else { Kind::Filament };
            self.preset_row(ui, kind);
            self.settings_panel(ui);
        });
        if !open {
            self.close_params();
        }
    }
    pub fn close_params(&mut self) {
        self.settings.tab = "Process";
        self.settings.page = self.settings.process_page;
    }
    /// The box with the presets of one kind, with the buttons that save and delete.
    fn preset_row(&mut self, ui: &mut Ui, kind: Kind) {
        let Some(b) = self.settings.bundle.as_ref() else { return };
        let coll = b.collection(kind);
        let slot = self.settings.profiles.filament;
        let Some(preset) = coll.edited.as_ref() else { return };
        let name = preset.name.clone();
        let own = preset.vendor.is_none();
        let shown =
            coll.find(&name).map_or(name.as_str(), |p| if kind == Kind::Process { &p.name } else { chooser::label(p) });
        let shown = if coll.current_is_dirty() { format!("* {shown}") } else { shown.to_owned() };
        let mut action = None;
        ui.add_space(13.);
        ui.horizontal(|ui| {
            ui.add_space(33.);
            ui.spacing_mut().item_spacing.x = 2.;
            let buttons = if own { 100. } else { 72. };
            let r = look::choice(ui, vec2((ui.available_width() - buttons).max(100.), 27.), 0, &shown, None);
            let r = r.on_hover_text(&name);
            look::list(&r, |ui| {
                let b = self.settings.bundle.as_ref().unwrap();
                if let Some(name) = chooser::picker(ui, b, &self.desktop, kind, &name, &self.cat) {
                    action = Some(Switch { kind, name, slot, physical: None });
                }
            });
            ui.add_space(4.);
            if self.picture(ui, "save", 16., "Save preset").clicked()
                && let Err(e) = self.request_save(kind, None)
            {
                self.message = e.to_string();
            }
            if own && self.picture(ui, "cross", 16., "Delete preset").clicked() {
                self.settings.profiles.modal = Some(Dialog::Delete(kind, name.clone()));
            }
            ui.add_space(4.);
            if self.picture(ui, "search", 16., "Search in preset").clicked() {
                self.prepare.parameters.open_search();
            }
        });
        ui.add_space(6.);
        if let Some(s) = action
            && let Err(e) = self.choose(s, false)
        {
            self.message = e.to_string();
        }
    }
    /// `ParamsPanel::switch_to_object` and `switch_to_global`
    pub(super) fn show_objects(&mut self, objects: bool) {
        self.prepare.object_settings = objects;
        let scene = &self.editor.scene;
        let one = scene.selected.first().filter(|_| objects && scene.selected.len() == 1);
        self.settings.scope =
            one.map_or_else(Default::default, |&i| crate::fields::Scope::Object(scene.model.objects[i].id));
        if objects {
            self.settings.page = "Frequent";
        }
    }
    pub(super) fn side(&mut self, ctx: &Context) {
        self.params_dialog(ctx);
        let look = Look::new(self.dark);
        let frame = Frame::NONE.fill(look.panel);
        let frame = frame.inner_margin(Margin { right: 6, ..Margin::ZERO });
        SidePanel::left("sidebar").default_width(475.).min_width(400.).frame(frame).show(ctx, |ui| {
            // The gap between the panes
            let whole = ui.max_rect();
            let strip = Rect::from_min_max(pos2(whole.right() + 1., whole.top()), whole.max + vec2(6., 0.));
            ui.painter().with_clip_rect(strip).rect_filled(strip, 0., look.line);
            ui.spacing_mut().item_spacing.y = 0.;
            // The caption of the dockable pane
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.), Sense::hover());
            ui.painter().rect_filled(rect, 0., look.pane);
            self.section(ui, "printer", "Printer", 36., |app, ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(4.);
                    if app.picture(ui, "settings", 16., "Click to edit preset").clicked() {
                        app.open_params("Printer");
                    }
                    let bambu = app.printer_kind(&app.editor.scene.config).0;
                    if !bambu {
                        if app.picture(ui, "monitor_signal_strong", 16., "Connection").clicked() {
                            app.printers.configure();
                        }
                        return;
                    }
                    let trays = app.monitor.as_ref().map(|m| m.sync_trays()).unwrap_or_default();
                    let icon = if trays.is_empty() { "printer_sync_not" } else { "printer_sync_ok" };
                    let tip = "Synchronize nozzle information and the number of AMS";
                    if app.picture(ui, icon, 16., tip).clicked() {
                        app.open_ams_sync(trays);
                    }
                });
            });
            self.printer_card(ui);
            self.nozzle_controls(ui);
            self.section(ui, "filament", "Filament", 30., |app, ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(4.);
                    if app.picture(ui, "settings", 16., "Set filaments to use").clicked() {
                        app.start_guide(crate::guide::Page::Filaments, true);
                    }
                    // Other printers have it where their agent reads the filaments.
                    let config = &app.editor.scene.config;
                    let sync = app.printer_kind(config).0
                        || matches!(
                            config.string("printer_agent"),
                            Some("moonraker" | "qidi" | "snapmaker" | "crealityprint")
                        );
                    if sync && app.picture(ui, "ams_fila_sync", 16., "Synchronize filament list from AMS").clicked() {
                        let trays = app.monitor.as_ref().map(|m| m.sync_trays()).unwrap_or_default();
                        app.open_ams_sync(trays);
                    }
                    let n = app.settings.bundle.as_ref().map_or(0, |b| b.filament_names.len());
                    // Other printers with several nozzles have one filament for each.
                    let free = app.changes_filaments();
                    if free && app.picture(ui, "add_filament", 16., "Add one filament").clicked() {
                        app.change_filaments(true);
                    }
                    if free && n > 1 && app.picture(ui, "delete_filament", 16., "Remove last filament").clicked() {
                        app.change_filaments(false);
                    }
                    if free && n > 1 {
                        let changed = app.flush_changed();
                        if look::compact(ui, &app.tr("Flushing volumes"), changed).clicked() {
                            app.settings.profiles.flush = true;
                        }
                    }
                    if let Some(b) = app.settings.bundle.as_ref()
                        && b.purge_modes().contains(&true)
                        && look::compact(ui, &app.tr("Purge mode"), false).clicked()
                    {
                        app.settings.profiles.purge_mode = Some(
                            b.project_config
                                .enumeration("prime_volume_mode")
                                .unwrap_or(orca_config::enums::PrimeVolumeMode::Default),
                        );
                    }
                });
            });
            self.filament_cards(ui);
            let mut objects = self.prepare.object_settings;
            self.section(ui, "process", "Process", 32., |app, ui| {
                ui.add_space(10.);
                let words = [app.tr("Global"), app.tr("Objects")];
                look::switch(ui, [&words[0], &words[1]], &mut objects);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(4.);
                    if app.picture(ui, "compare", 16., "Compare presets").clicked() {
                        app.compare_presets();
                    }
                    let some = !app.editor.scene.model.objects.is_empty();
                    let table =
                        ui.add_enabled_ui(some, |ui| app.picture(ui, "table", 16., "View all object's settings"));
                    if table.inner.clicked() {
                        app.prepare.parameters.open_table();
                    }
                    ui.add_space(3.);
                    let mut mode = app.settings.mode;
                    let name = app.cat.context("Settings Mode", crate::mode::title(mode)).to_owned();
                    if look::modes(ui, &mut mode).on_hover_text(name).changed() {
                        app.settings.mode = mode;
                        app.desktop.select_mode(mode);
                    }
                    ui.spacing_mut().item_spacing.x = 1.;
                    app.picture(ui, "advanced", 16., "Mode");
                });
            });
            if objects != self.prepare.object_settings {
                self.show_objects(objects);
            }
            let other = (self.settings.tab != "Process").then_some((self.settings.tab, self.settings.page));
            if other.is_some() {
                self.close_params();
            }
            if self.prepare.object_settings {
                self.objects(ui);
            } else {
                self.preset_row(ui, Kind::Process);
            }
            self.parameters(ui);
            self.settings_panel(ui);
            if let Some((tab, page)) = other {
                self.settings.process_page = self.settings.page;
                (self.settings.tab, self.settings.page) = (tab, page);
            }
        });
    }
}
