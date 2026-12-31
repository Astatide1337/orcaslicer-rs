//! The pages of the guide as the user sees them.
use super::{CUSTOM, Guide, Model, Page, browser::Column};
use crate::App;
use crate::controls::{Checkbox, Modal, Tip};
use eframe::egui::*;
use orca_presets::Kind;
use std::{collections::BTreeSet, path::Path, time::Instant};

pub(super) const REGIONS: &[&str] = &["Asia-Pacific", "China", "Europe", "North America", "Others"];

#[derive(Clone, Copy, PartialEq)]
pub enum Layout {
    List,
    Compact,
    Large,
}
enum Action {
    Open(Page),
    Finish,
    Cancel,
    Create(Kind),
}

/// The heading of a vendor (`CreateVendorBlock`).
pub(super) fn vendor_title(vendor: &str) -> &str {
    match vendor {
        "BBL" => "Bambu Lab",
        CUSTOM => "Custom Printer",
        "Other" => "Orca colosseum",
        _ => vendor,
    }
}
/// The name of a model without its vendor (`CreatePrinterBlock`).
pub(super) fn card_name<'a>(vendor: &str, name: &'a str) -> &'a str {
    let brand = if vendor == "BBL" { "Bambu Lab" } else { vendor };
    let cut = |n: usize| name.get(n..).unwrap_or_default();
    if vendor == CUSTOM {
        name.split(' ').nth(1).unwrap_or(name)
    } else if name.to_lowercase().starts_with(&brand.to_lowercase()) {
        cut(brand.len())
    } else if vendor == "MagicMaker" && name.starts_with("MM") {
        cut(2)
    } else if vendor == "OrcaArena" {
        cut("Orca Arena".len())
    } else if vendor == "RolohaunDesign" && name.starts_with("Rolohaun") {
        cut("Rolohaun".len())
    } else {
        name
    }
    .trim()
}
/// `FilterModelList`: every word is part of the model or of its vendor.
pub(super) fn found(m: &Model, search: &str) -> bool {
    let text = format!("{}\0{}", m.name, m.vendor).to_lowercase();
    search.to_lowercase().split_whitespace().all(|word| text.contains(word))
}
pub(crate) fn picture(ctx: &Context, path: &Path) -> Option<TextureHandle> {
    let image = image::load_from_memory(&std::fs::read(path).ok()?).ok()?;
    let image = if image.width() > 240 { image.thumbnail(240, 240) } else { image }.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let pixels = ColorImage::from_rgba_unmultiplied(size, &image);
    Some(ctx.load_texture(path.to_string_lossy(), pixels, TextureOptions::LINEAR))
}

impl Guide {
    /// The printers that match the search by vendor, the user's custom printers first.
    pub(super) fn shown(&self) -> Vec<usize> {
        let models = &self.catalogue.models;
        let mut shown: Vec<_> = (0..models.len()).filter(|i| found(&models[*i], &self.search)).collect();
        shown.sort_by_key(|i| (models[*i].vendor != CUSTOM, models[*i].vendor.to_lowercase()));
        shown
    }
    pub(super) fn groups<'a>(&self, shown: &'a [usize]) -> Vec<&'a [usize]> {
        shown.chunk_by(|a, b| self.catalogue.models[*a].vendor == self.catalogue.models[*b].vendor).collect()
    }
    pub(super) fn key(&self, model: usize) -> (String, String) {
        let m = &self.catalogue.models[model];
        (m.vendor.clone(), m.id.clone())
    }
    pub(super) fn marked_in(&self, group: &[usize]) -> usize {
        group.iter().filter(|i| self.marked.contains(&self.key(**i))).count()
    }
    /// `ChooseVendor`: marks the shown models of a vendor, or none if all are marked.
    pub(super) fn toggle_vendor(&mut self, group: &[usize]) {
        let all = self.marked_in(group) == group.len();
        for key in group.iter().map(|i| self.key(*i)).collect::<Vec<_>>() {
            if all {
                self.marked.remove(&key);
            } else {
                self.marked.insert(key);
            }
        }
    }
    pub(super) fn toggle(&mut self, model: usize) {
        let key = self.key(model);
        if !self.marked.remove(&key) {
            self.marked.insert(key);
        }
    }
    fn printers(&mut self, ui: &mut Ui, tr: &dyn Fn(&str) -> String, dummy: &Path) {
        let shown = self.shown();
        let groups = self.groups(&shown);
        ui.horizontal(|ui| {
            ui.menu_button(tr("Vendors"), |ui| {
                ScrollArea::vertical().max_height(380.).show(ui, |ui| {
                    for group in &groups {
                        let vendor = &self.catalogue.models[group[0]].vendor;
                        let label = if vendor == CUSTOM { tr("Custom") } else { vendor.clone() };
                        if ui.button(label).clicked() {
                            self.scroll = Some(vendor.clone());
                            ui.close();
                        }
                    }
                });
            });
            ui.add(TextEdit::singleline(&mut self.search).hint_text(tr("Search")).desired_width(330.));
            for (layout, label) in [(Layout::List, "☰"), (Layout::Compact, "▤"), (Layout::Large, "▦")] {
                ui.selectable_value(&mut self.layout, layout, label);
            }
        });
        let started = Instant::now();
        let (columns, height) = match self.layout {
            Layout::List => (4, 30.),
            Layout::Compact => (3, 70.),
            Layout::Large => (4, 172.),
        };
        ScrollArea::vertical().id_salt("printers").auto_shrink(false).max_height(430.).show(ui, |ui| {
            for group in groups {
                let vendor = &self.catalogue.models[group[0]].vendor.clone();
                let count = self.marked_in(group);
                let banner = ui.horizontal(|ui| {
                    ui.strong(tr(vendor_title(vendor)));
                    ui.with_layout(eframe::egui::Layout::right_to_left(Align::Center), |ui| {
                        let mut all = count == group.len();
                        let some = !all && count > 0;
                        if ui.add(Checkbox::without_text(&mut all).indeterminate(some)).clicked() {
                            self.toggle_vendor(group);
                        }
                        ui.label(format!("{count} / {}", group.len()));
                    });
                });
                if self.scroll.as_ref() == Some(vendor) {
                    banner.response.scroll_to_me(Some(Align::TOP));
                    self.scroll = None;
                }
                ui.separator();
                let gap = 7.;
                let width = (ui.available_width() - gap * (columns as f32 - 1.)) / columns as f32;
                for row in group.chunks(columns) {
                    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                    if !ui.is_rect_visible(area) {
                        continue;
                    }
                    for (n, i) in row.iter().enumerate() {
                        let min = area.min + vec2(n as f32 * (width + gap), 0.);
                        let rect = Rect::from_min_size(min, vec2(width, height));
                        let card = ui.interact(rect, ui.id().with(self.key(*i)), Sense::click());
                        if card.clicked() {
                            self.toggle(*i);
                        }
                        let on = self.marked_in(&[*i]) == 1;
                        let m = &self.catalogue.models[*i];
                        let visuals = ui.visuals();
                        let accent = visuals.selection.bg_fill;
                        let fill =
                            if card.hovered() { visuals.widgets.hovered.bg_fill } else { visuals.faint_bg_color };
                        let edge = if card.hovered() { accent } else { visuals.widgets.noninteractive.bg_stroke.color };
                        let paint = ui.painter().clone();
                        paint.rect(rect, 0., fill, Stroke::new(1., edge), StrokeKind::Inside);
                        let bar = Rect::from_center_size(rect.center_bottom() - vec2(0., 4.), vec2(width * 0.8, 6.));
                        paint.rect_filled(bar, 0., if on { accent } else { visuals.widgets.inactive.bg_fill });
                        let size = match self.layout {
                            Layout::List => 0.,
                            Layout::Compact => 56.,
                            Layout::Large => 120.,
                        };
                        if size > 0. {
                            // A few pictures in each frame keep the window responsive.
                            if !self.covers.contains_key(&m.cover) && started.elapsed().as_millis() < 12 {
                                let image = picture(ui.ctx(), &m.cover).or_else(|| picture(ui.ctx(), dummy));
                                self.covers.insert(m.cover.clone(), image);
                            }
                            match self.covers.get(&m.cover) {
                                Some(Some(image)) => {
                                    let place = if self.layout == Layout::Large {
                                        Rect::from_center_size(
                                            rect.center_top() + vec2(0., 12. + size / 2.),
                                            Vec2::splat(size),
                                        )
                                    } else {
                                        Rect::from_center_size(
                                            rect.left_center() + vec2(size / 2. + 4., -3.),
                                            Vec2::splat(size),
                                        )
                                    };
                                    let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
                                    paint.image(image.id(), place, uv, Color32::WHITE);
                                }
                                Some(None) => {}
                                None => ui.ctx().request_repaint(),
                            }
                        }
                        let left = if self.layout == Layout::Compact { size + 10. } else { 6. };
                        let text = WidgetText::from(RichText::new(card_name(&m.vendor, &m.name)).strong());
                        let text =
                            text.into_galley(ui, Some(TextWrapMode::Truncate), width - left - 6., TextStyle::Body);
                        let at = match self.layout {
                            Layout::Large => rect.center_bottom() - vec2(text.size().x / 2., 14. + text.size().y),
                            _ => rect.left_center() + vec2(left, -4. - text.size().y / 2.),
                        };
                        paint.galley(at, text, ui.visuals().text_color());
                        card.tip(format!("{}\n{}", tr("Nozzle"), m.nozzles.join(" · ")));
                    }
                }
                ui.add_space(8.);
            }
        });
    }
    fn filaments(&mut self, ui: &mut Ui, tr: &dyn Fn(&str) -> String) {
        let height = 430.;
        ui.horizontal_top(|ui| {
            let b = &mut self.browser;
            for (column, title) in
                [(&mut b.printers, "Printer"), (&mut b.types, "Filament type"), (&mut b.vendors, "Vendor")]
            {
                ui.vertical(|ui| {
                    ui.set_width(165.);
                    ui.add(TextEdit::singleline(&mut column.search).hint_text(tr(title)));
                    ScrollArea::vertical().id_salt(title).auto_shrink(false).max_height(height).show(ui, |ui| {
                        b.narrowed |= check_rows(ui, column, tr);
                    });
                });
            }
            ui.vertical(|ui| {
                let filter = ui.horizontal(|ui| {
                    let edit = TextEdit::singleline(&mut b.filter).hint_text(tr("Filter items")).desired_width(130.);
                    let mut changed = ui.add(edit).changed();
                    ui.menu_button("⏷", |ui| {
                        for (label, value) in [("Checked", "::checked"), ("Unchecked", "::unchecked")] {
                            if ui.button(tr(label)).clicked() {
                                b.filter = value.into();
                                changed = true;
                                ui.close();
                            }
                        }
                    });
                    ui.label(b.count());
                    changed
                });
                if filter.inner {
                    b.refilter();
                }
                ui.horizontal(|ui| {
                    ui.label(tr(if b.filter.trim().is_empty() { "Select visible" } else { "Select filtered" }));
                    if ui.button(tr("All")).clicked() {
                        b.check_visible(true);
                    }
                    if ui.button(tr("Clear all")).clicked() {
                        b.check_visible(false);
                    }
                });
                let shown: Vec<usize> = (0..b.items.len()).filter(|i| b.visible(&b.items[*i])).collect();
                if shown.is_empty() {
                    ui.weak(tr("No items"));
                }
                let row = ui.spacing().interact_size.y;
                ScrollArea::vertical().id_salt("items").auto_shrink(false).max_height(height - 30.).show_rows(
                    ui,
                    row,
                    shown.len(),
                    |ui, range| {
                        for i in &shown[range] {
                            let item = &mut b.items[*i];
                            crate::controls::tick(ui, &mut item.on, &item.name);
                        }
                    },
                );
            });
        });
    }
}
/// Returns whether the user changed a row.
fn check_rows(ui: &mut Ui, column: &mut Column, tr: &dyn Fn(&str) -> String) -> bool {
    let shown: Vec<bool> = column.rows.iter().map(|r| column.found(&r.label)).collect();
    if !shown.contains(&true) {
        ui.weak(tr("No items"));
        return false;
    }
    let mut changed = false;
    let mut all = column.all();
    if crate::controls::tick(ui, &mut all, tr("All")).changed() {
        column.rows.iter_mut().for_each(|r| r.on = all);
        changed = true;
    }
    for (row, _) in column.rows.iter_mut().zip(shown).filter(|(_, shown)| *shown) {
        changed |= crate::controls::tick(ui, &mut row.on, &row.label).changed();
    }
    changed
}

impl App {
    pub fn wizard(&mut self, ctx: &Context) {
        let Some(mut g) = self.settings.profiles.wizard.take() else { return };
        let mut action = None;
        let finished = &self.desktop.config.settings["firstguide"]["finish"];
        let may_close = *finished == true || *finished == "true" || *finished == "1";
        let has_printer = self.settings.bundle.as_ref().is_some_and(|b| b.printers.edited.is_some());
        let dummy = self.root.join("web/guide/img/printer-dummy.png");
        let logo = self.root.join("web/image/logo.png");
        let tr = |text: &str| self.cat.tr(text).to_owned();
        let modal = Modal::new(Id::new("setup")).show(ctx, |ui| {
            ui.set_width(820.);
            ui.set_height(540.);
            let loading = g.wait(&self.desktop.config);
            if g.unsaved {
                crate::controls::title(ui, tr("Configuration package changed"));
                ui.label(tr("The configuration package is changed in previous Config Guide"));
                for kind in self.unsaved_kinds() {
                    let coll = self.settings.bundle.as_ref().unwrap().collection(kind);
                    let name = coll.edited.as_ref().map_or("", |p| &p.name);
                    ui.label(format!("{}: {name} ({})", tr(crate::profiles::kind_name(kind)), coll.dirty_options().join(", ")));
                }
                crate::controls::answers(ui, |ui| {
                    if crate::controls::main(ui, true, tr("Transfer")).clicked() {
                        action = Some((Action::Finish, true));
                    }
                    if crate::controls::other(ui, true, tr("Discard")).clicked() {
                        action = Some((Action::Finish, false));
                    }
                    if crate::controls::other(ui, true, tr("Cancel")).clicked() {
                        g.unsaved = false;
                    }
                });
                return;
            }
            let title = match g.page {
                Page::Welcome => "",
                Page::Region => "Please select your login region",
                Page::Printers => "Printer Selection",
                Page::Filaments => "Filament Selection",
                Page::Stealth => "Stealth Mode",
                Page::Plugins => "Proprietary Plugins",
            };
            let bare = g.only && g.page == Page::Filaments;
            crate::controls::title(ui, if g.only { String::new() } else { tr("Setup Wizard") });
            let head = |ui: &mut Ui, text: String, size: f32| {
                let text = RichText::new(text).size(size).color(crate::look::TEAL);
                ui.vertical_centered(|ui| ui.label(text));
            };
            if !title.is_empty() && !bare {
                head(ui, tr(title), 28.);
                ui.add_space(12.);
            }
            if g.notice {
                ui.colored_label(ui.visuals().error_fg_color, tr("Error"));
                if g.page == Page::Filaments {
                    ui.label(tr("At least one filament must be selected."));
                    ui.label(tr("Do you want to use the default filament?"));
                    crate::controls::answers(ui, |ui| {
                        if crate::controls::main(ui, true, tr("Yes")).clicked() {
                            g.browser.choose_usual();
                            g.notice = false;
                        }
                        if crate::controls::other(ui, true, tr("No")).clicked() {
                            g.notice = false;
                        }
                    });
                } else {
                    ui.label(tr("At least one printer must be selected."));
                    if ui.button(tr("OK")).clicked() {
                        g.notice = false;
                    }
                }
                return;
            }
            let room = ui.available_height() - 40.;
            let body = ui.scope(|ui| {
                ui.set_min_height(room);
                if loading && matches!(g.page, Page::Printers | Page::Filaments) {
                    ui.centered_and_justified(Ui::spinner);
                    ctx.request_repaint();
                    return;
                }
                match g.page {
                    Page::Welcome => {
                        ui.vertical_centered(|ui| {
                            ui.add_space(76.);
                            if !g.covers.contains_key(&logo) {
                                g.covers.insert(logo.clone(), picture(ctx, &logo));
                            }
                            if let Some(Some(image)) = g.covers.get(&logo) {
                                ui.add(Image::new(image).max_width(125.));
                            }
                            ui.add_space(40.);
                            head(ui, tr("Welcome to Orca Slicer"), 23.);
                            ui.add_space(20.);
                            ui.label(tr("Orca Slicer will be set up in several steps. Let's start!"));
                            ui.add_space(72.);
                            if crate::controls::main(ui, true, tr("Get Started")).clicked() {
                                action = Some((Action::Open(following(g.page)), true));
                            }
                        });
                    }
                    Page::Region => {
                        ui.vertical_centered(|ui| {
                            ui.add_space(90.);
                            for region in REGIONS {
                                let button = Button::selectable(g.region == *region, tr(region)).min_size(vec2(260., 34.));
                                if ui.add(button).clicked() {
                                    g.region = (*region).into();
                                }
                            }
                        });
                    }
                    Page::Printers => g.printers(ui, &tr, &dummy),
                    Page::Filaments => {
                        if g.only {
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut g.custom, false, tr("System Filaments"));
                                ui.selectable_value(&mut g.custom, true, tr("Custom Filaments"));
                            });
                        }
                        if g.custom {
                            if ui.button(tr("Create New")).clicked() {
                                action = Some((Action::Create(Kind::Filament), false));
                            }
                            for name in self.settings.bundle.iter().flat_map(custom_filaments) {
                                ui.label(name);
                            }
                        } else {
                            g.filaments(ui, &tr);
                        }
                    }
                    Page::Stealth => {
                        ui.add_space(30.);
                        ui.label(tr("This disables all cloud features, including Orca Cloud profile syncing. Users who prefer to work entirely offline can enable this option."));
                        ui.label(tr("Note: When Stealth Mode is enabled, your user profiles will not be backed up to Orca Cloud."));
                        ui.add_space(12.);
                        crate::controls::tick(ui, &mut g.stealth, tr("Enable Stealth Mode."));
                    }
                    Page::Plugins => {
                        ui.add_space(30.);
                        ui.label(tr("Some printer vendors require proprietary plugins for communication with their printers. Please select the corresponding plugin if you use such printers."));
                        ui.label(tr("Please be aware that these plugins are not developed or maintained by OrcaSlicer. They should be used at your own discretion and risk."));
                        ui.add_space(12.);
                        // This program talks to printers itself and does not load the plug-in.
                        ui.add_enabled(false, Checkbox::new(&mut false, tr("Install Bambu Network plug-in")));
                    }
                }
            });
            _ = body;
            if !g.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &g.error);
            }
            if g.page == Page::Welcome {
                return;
            }
            crate::controls::answers(ui, |ui| {
                let ready = !loading || !matches!(g.page, Page::Printers | Page::Filaments);
                let last = g.only || g.page == Page::Plugins;
                let label = match g.page {
                    _ if g.only => "Confirm",
                    Page::Plugins => "Finish",
                    _ => "Next",
                };
                let back = match g.page {
                    Page::Printers => Some(Page::Welcome),
                    Page::Filaments if g.catalogue.models.len() == 1 => Some(Page::Welcome),
                    Page::Filaments => Some(Page::Printers),
                    Page::Stealth => Some(Page::Filaments),
                    Page::Plugins => Some(Page::Stealth),
                    _ => None,
                };
                if let Some(back) = back.filter(|_| !g.only)
                    && crate::controls::other(ui, ready, tr("Back")).clicked()
                {
                    action = Some((Action::Open(back), false));
                }
                if g.only && g.page == Page::Printers && crate::controls::other(ui, true, tr("Create")).clicked() {
                    action = Some((Action::Create(Kind::Machine), false));
                }
                if crate::controls::main(ui, ready, tr(label)).clicked() {
                    let accepted = match g.page {
                        Page::Printers => g.take_printers(),
                        Page::Filaments => g.take_filaments(),
                        _ => true,
                    };
                    if accepted {
                        action = Some((if last { Action::Finish } else { Action::Open(following(g.page)) }, true));
                    }
                }
                if (g.only || may_close || has_printer) && crate::controls::other(ui, true, tr("Cancel")).clicked() {
                    action = Some((Action::Cancel, false));
                }
            });
        });
        if modal.should_close() {
            action = action.or(Some((Action::Cancel, false)));
        }
        let Some((action, keep)) = action else {
            self.settings.profiles.wizard = Some(g);
            return;
        };
        let done = match action {
            Action::Open(page) => {
                g.open(page);
                self.settings.profiles.wizard = Some(g);
                return;
            }
            Action::Finish if !g.unsaved && !self.unsaved_kinds().is_empty() && self.changes(&g) => {
                g.unsaved = true;
                self.settings.profiles.wizard = Some(g);
                return;
            }
            Action::Finish => self.finish_guide(&g, keep),
            Action::Cancel => self.cancel_guide(),
            Action::Create(kind) => {
                self.create_preset(kind);
                Ok(())
            }
        };
        if let Err(e) = done {
            g.error = e.to_string();
            g.unsaved = false;
            self.settings.profiles.wizard = Some(g);
        }
    }
    fn changes(&self, g: &Guide) -> bool {
        g.catalogue.installed() != super::installed(&self.desktop.config)
            || g.catalogue.chosen_filaments() != super::filaments(&self.desktop.config)
    }
}
fn following(page: Page) -> Page {
    match page {
        Page::Welcome => Page::Region,
        Page::Region => Page::Printers,
        Page::Printers => Page::Filaments,
        Page::Filaments => Page::Stealth,
        Page::Stealth | Page::Plugins => Page::Plugins,
    }
}
/// `update_custom_filaments`: filaments of the user that do not come from a system filament.
fn custom_filaments(b: &orca_presets::PresetBundle) -> BTreeSet<String> {
    let own = b.filaments.presets.values().filter(|p| {
        let vendor = p.config.strings("filament_vendor").and_then(|v| v.first());
        p.vendor.is_none()
            && !b.filaments.is_embedded(&p.name)
            && p.inherits().is_empty()
            && !p.filament_id.is_empty()
            && vendor.is_none_or(|v| v != "Generic")
    });
    own.map(|p| p.name.split(" @").next().unwrap_or_default().to_owned()).collect()
}
