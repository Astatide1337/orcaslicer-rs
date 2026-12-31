//! The printer, filament and process cards of the sidebar: Plater.cpp `Sidebar`, ParamsPanel.cpp.
use crate::controls::Tip;
use crate::{
    App, chooser,
    look::{self, Look},
    profiles::{Dialog, Switch},
    settings,
};
use eframe::egui::*;
use orca_config::{Value, defs::PRINT_CONFIG};
use orca_presets::{Kind, PresetBundle};

/// `ImageDPIFrame`: the chosen plate, large, beside its card while the pointer is on it.
fn bed_popup(ctx: &Context, card: Rect, title: &str, art: Option<&TextureHandle>) {
    let place = pos2(card.right() + 3., card.top());
    Area::new(Id::new("bed picture")).order(Order::Tooltip).fixed_pos(place).interactable(false).show(ctx, |ui| {
        let look = Look::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(268., 286.), Sense::hover());
        ui.painter().rect(rect, 0., look.panel, Stroke::new(1., look.line), StrokeKind::Inside);
        let at = pos2(rect.center().x, rect.top() + 19.);
        ui.painter().text(at, Align2::CENTER_CENTER, title, look::bold(ui, look::TEXT), look.text);
        if let Some(art) = art {
            let place = Rect::from_min_size(rect.min + vec2(14., 36.), Vec2::splat(240.));
            Image::new(art).fit_to_exact_size(place.size()).paint_at(ui, place);
        }
        ui.interact(rect, ui.id().with("name"), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, title));
    });
}

/// `bed_type_thumbnails`, in the order of BedType without the default.
const BEDS: [&str; 6] =
    ["bed_cool", "bed_engineering", "bed_high_templ", "bed_pei", "bed_pei_cool", "bed_cool_supertack"];

impl App {
    /// A picture from a file, loaded once.
    fn thumbnail(&mut self, ctx: &Context, path: &std::path::Path) -> Option<TextureHandle> {
        self.thumbnails.entry(path.to_owned()).or_insert_with(|| crate::guide::pages::picture(ctx, path)).clone()
    }
    /// The printer as its card names it.
    fn printer_title(&self, b: &PresetBundle) -> String {
        let physical = b.physical_printers.selected_full_name();
        let Some(name) = b.printers.edited.as_ref().map(|p| &p.name).filter(|_| physical.is_empty()) else {
            return physical;
        };
        let shown = b.printers.find(name).map_or(name.as_str(), chooser::label);
        if b.printers.current_is_dirty() { format!("* {shown}") } else { shown.to_owned() }
    }
    fn printer_card(&mut self, ui: &mut Ui) {
        let look = Look::of(ui);
        let Some(b) = self.settings.bundle.as_ref() else { return };
        let printer = b.printers.edited.clone();
        let model = printer.as_ref().and_then(|p| p.config.string("printer_model")).unwrap_or_default().to_owned();
        let variant = printer.as_ref().and_then(|p| p.config.string("printer_variant")).unwrap_or_default().to_owned();
        let name = printer.as_ref().map(|p| p.name.clone()).unwrap_or_default();
        let shown = self.printer_title(b);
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
        let dual = bambu && config.floats("nozzle_diameter").is_some_and(|v| v.len() == 2);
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
        let mut edit = false;
        ui.add_space(11.);
        let mut edges = Rangef::point(ui.cursor().left() + 13.);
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
            edges.max = rect.right();
            if let Some(art) = &art[0] {
                let place = Rect::from_min_size(rect.min + vec2(10., 10.), Vec2::splat(40.));
                Image::new(art).fit_to_exact_size(place.size()).paint_at(ui, place);
            }
            look::chevron(ui.painter(), pos2(rect.left() + 63., rect.center().y), look.soft);
            let text = WidgetText::from(RichText::new(&shown).size(look::TEXT).color(look.text));
            // The pencil shows while the pointer is on the card.
            let over = ui.rect_contains_pointer(rect);
            let room = if over { 110. } else { 84. };
            let text = text.into_galley(ui, Some(TextWrapMode::Truncate), rect.width() - room, TextStyle::Body);
            ui.painter().galley(pos2(rect.left() + 76., rect.center().y - text.size().y / 2.), text, look.text);
            r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, &shown));
            let r = r.tip(&name);
            crate::controls::list(&r, |ui| {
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
                if let Some(name) = chooser::picker(ui, b, &self.desktop, Kind::Machine, &name, &self.cat, false) {
                    action = Some(Switch { kind: Kind::Machine, name, slot: 0, physical: None });
                }
                ui.separator();
                self.tools_menu(ui);
            });
            let place = Rect::from_center_size(rect.right_center() - vec2(18., 0.), Vec2::splat(24.));
            let pencil = UiBuilder::new().max_rect(place).id_salt("edit printer");
            let pencil = if over { pencil } else { pencil.invisible() };
            let pencil = self.picture(&mut ui.new_child(pencil), "edit", 16., "Click to edit preset");
            edit = pencil.clicked();

            if !dual {
                let (rect, r) = card(ui, 70.);
                edges.max = rect.right();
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
                let r = if material == "-" { r } else { r.tip(&material) };
                crate::controls::list(&r, |ui| {
                    for (nozzle, preset) in &others {
                        if crate::controls::row(ui, *nozzle == variant, format!("{nozzle} mm")).clicked() {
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
            edges.max = rect.right();
            look::chevron(ui.painter(), rect.min + vec2(13., 29.), look.soft);
            if let Some(art) = &art[1] {
                let place = Rect::from_min_size(rect.min + vec2(24., 10.), Vec2::splat(40.));
                Image::new(art).fit_to_exact_size(place.size()).paint_at(ui, place);
            }
            let def = PRINT_CONFIG.get("curr_bed_type").unwrap();
            let title = self.tr(def.enum_labels[bed - 1]);
            r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, &title));
            let open = crate::controls::list(&r, |ui| {
                for (i, label) in def.enum_labels.iter().enumerate() {
                    if refused.iter().any(|v| v.as_str() == def.enum_values[i]) {
                        continue;
                    }
                    if crate::controls::row(ui, i + 1 == bed, self.cat.tr(label)).clicked() {
                        plate = Some(i as i32 + 1);
                    }
                }
            });
            if open.is_none() && r.hovered() {
                let big = self.root.join(format!("images/big_{}.png", BEDS[bed - 1]));
                let art = self.thumbnail(ui.ctx(), &big);
                bed_popup(ui.ctx(), rect, &title, art.as_ref());
            }
        });
        action = action.or(self.nozzle_cards(ui, edges, &others));
        ui.add_space(9.);
        if edit {
            self.open_params("Printer");
        }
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
        // `update_filaments_area_height`: more filaments than the user wants to see scroll.
        let shown = self.desktop.number("filaments_area_preferred_count", 10).max(1).div_ceil(2) as f32 * 40.;
        ScrollArea::vertical().id_salt("filaments").max_height(shown).show(ui, |ui| {
            for row in physical.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.add_space(13.);
                    ui.spacing_mut().item_spacing.x = 0.;
                    for (column, &slot) in row.iter().enumerate() {
                        // The last column reaches the edge.
                        let width = if column > 0 { width + 10. } else { width };
                        let b = self.settings.bundle.as_ref().unwrap();
                        let name = names.get(slot).map_or("Default", String::as_str);
                        let coll = b.collection(Kind::Filament);
                        let active = self.settings.profiles.filament == slot;
                        let label = coll.find(name).map_or(name, chooser::label);
                        let vendor =
                            coll.find(name).and_then(|p| p.config.strings("filament_vendor")?.first().cloned());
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
                            let r = look::choice(ui, vec2(width - 25. - 33., 36.), 0, &label, icon).tip(name);
                            if r.clicked() && !active && names.len() > slot {
                                action = Some(Switch { kind: Kind::Filament, name: name.into(), physical: None, slot });
                            }
                            crate::controls::list(&r, |ui| {
                                let b = self.settings.bundle.as_ref().unwrap();
                                if let Some(name) =
                                    chooser::picker(ui, b, &self.desktop, Kind::Filament, name, &self.cat, false)
                                {
                                    action = Some(Switch { kind: Kind::Filament, name, slot, physical: None });
                                }
                                let last = format!("-- {} --", self.cat.tr("Add/Remove filament"));
                                if crate::controls::row(ui, false, last).clicked() {
                                    ui.close();
                                    self.start_guide(crate::guide::Page::Filaments, true);
                                }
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
        });
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 0.;
            ui.horizontal_wrapped(|ui| {
                ui.add_space(13.);
                self.filament_controls(ui);
            });
        });
        self.mixed_section(ui);
        ui.add_space(7.);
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
        let size = vec2(890., (ctx.content_rect().height() - 38.).min(690.));
        let window = crate::controls::Modal::new(Id::new("params dialog")).margin(0).show(ctx, |ui| {
            crate::controls::title(ui, title);
            ui.set_min_size(size);
            ui.set_max_size(size);
            ui.spacing_mut().item_spacing.y = 0.;
            let kind = if tab == "Printer" { Kind::Machine } else { Kind::Filament };
            self.preset_row(ui, kind);
            self.settings_panel(ui);
        });
        if window.should_close() {
            self.leave_params();
        }
    }
    pub fn close_params(&mut self) {
        self.settings.tab = "Process";
        self.settings.page = self.settings.process_page;
        self.normalize_beds();
    }
    /// `ModeSwitchButton` with its picture.
    fn mode_switch(&mut self, ui: &mut Ui) {
        let mut mode = self.settings.mode;
        let name = self.cat.context("Settings Mode", crate::mode::title(mode)).to_owned();
        ui.spacing_mut().item_spacing.x = -7.;
        let draw = |app: &mut Self, ui: &mut Ui| app.picture(ui, "advanced", 16., "Mode");
        if ui.layout().prefer_right_to_left() {
            let r = look::modes(ui, &mut mode).tip(name);
            draw(self, ui);
            if !r.changed() {
                return;
            }
        } else {
            draw(self, ui);
            ui.add_space(8.);
            if !look::modes(ui, &mut mode).tip(name).changed() {
                return;
            }
        }
        self.settings.mode = mode;
        self.desktop.select_mode(mode);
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
        let shown = if self.settings.tab == "Process" { shown.to_owned() } else { name.clone() };
        let dirty = coll.current_is_dirty();
        let mut back = false;
        let mut action = None;
        ui.add_space(9.);
        ui.horizontal(|ui| {
            ui.add_space(34.);
            ui.spacing_mut().item_spacing.x = 2.;
            if dirty {
                let place = Rect::from_center_size(ui.cursor().left_top() + vec2(-13., 18.), Vec2::splat(20.));
                let tip = self.tr("Click to reset all settings to the last saved preset.");
                back = look::undo(ui, place, ui.id().with("reset preset")).tip(tip).clicked();
            }
            let window = kind != Kind::Process;
            let buttons = if own { 100. } else { 72. } + if window { 88. } else { 0. };
            let r = look::choice(ui, vec2((ui.available_width() - buttons).max(100.), 36.), 0, &shown, None);
            let r = r.tip(&name);
            crate::controls::list(&r, |ui| {
                let b = self.settings.bundle.as_ref().unwrap();
                if let Some(name) = chooser::picker(ui, b, &self.desktop, kind, &name, &self.cat, true) {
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
            if window {
                ui.add_space(8.);
                self.mode_switch(ui);
            }
        });
        ui.add_space(2.);
        if back && let Some(b) = &mut self.settings.bundle {
            let done = b.collection_mut(kind).select(&name, true);
            if let Err(e) = done.and_then(|_| self.refresh_profiles()) {
                self.message = e.to_string();
            }
        }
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
            ui.painter().with_clip_rect(strip).rect_filled(strip, 0., look.pane);
            ui.spacing_mut().item_spacing.y = 0.;
            // The caption of the dockable pane
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.), Sense::hover());
            ui.painter().rect_filled(rect, 0., look.pane);
            let printer = self.settings.bundle.as_ref().map(|b| self.printer_title(b)).unwrap_or_default();
            let [no_printer, no_filament] = self.prepare.folded;
            let title = self.tr("Printer") + &if no_printer { format!("  |  {printer}") } else { String::new() };
            let bar = self.section(ui, "printer", title, 36., |app, ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(4.);
                    if app.picture(ui, "settings", 16., "").clicked() {
                        app.start_guide(crate::guide::Page::Printers, true);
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
            self.prepare.folded[0] ^= bar.is_some();
            if no_printer {
                ui.add_space(2.);
            } else {
                self.printer_card(ui);
            }
            let count = self.settings.bundle.as_ref().map_or(0, |b| b.filament_names.len());
            let pellets = self.editor.scene.config.bool("pellet_modded_printer") == Some(true);
            let many = count as u64 > self.desktop.number("filaments_area_preferred_count", 10);
            let title = self.tr(if pellets { "Pellets" } else { "Filament" })
                + &if many { format!(" ({count})") } else { String::new() };
            let mut buttons = 0.;
            let bar = self.section(ui, if pellets { "pellets" } else { "filament" }, title, 30., |app, ui| {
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
                    if free && n > 1 {
                        ui.add_space(-8.);
                    }
                    if free && n > 1 && app.picture(ui, "delete_filament", 16., "Remove last filament").clicked() {
                        app.change_filaments(false);
                    }
                    if free && n > 1 {
                        let changed = app.flush_changed();
                        ui.add_space(-4.);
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
                    // Between and close to the buttons a click does nothing.
                    buttons = ui.min_rect().left() - if n > 1 { 0. } else { 30. };
                });
            });
            self.prepare.folded[1] ^= bar.is_some_and(|at| at.x <= buttons);
            if no_filament {
                ui.add_space(2.);
            } else {
                self.filament_cards(ui);
            }
            let mut objects = self.prepare.object_settings;
            let title = self.tr("Process");
            self.section(ui, "process", title, 34., |app, ui| {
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
                    ui.add_space(4.);
                    app.mode_switch(ui);
                });
            });
            if objects != self.prepare.object_settings {
                self.show_objects(objects);
            }
            let other = (self.settings.tab != "Process").then_some((self.settings.tab, self.settings.page));
            if other.is_some() {
                self.settings.tab = "Process";
                self.settings.page = self.settings.process_page;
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
            let pane = Rect::from_min_max(whole.min, pos2(whole.right() + 1., whole.bottom()));
            ui.painter().with_clip_rect(pane).rect_stroke(pane, 0., Stroke::new(1., look.edge), StrokeKind::Inside);
        });
    }
}
