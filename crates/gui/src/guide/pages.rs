//! The pages of the guide as the user sees them.
use super::{CUSTOM, Guide, Model, Page, browser::Column, new_printers::Step};
use crate::App;
use crate::controls::{self, Checkbox, Modal, Tip};
use crate::look::{self, Look, TEAL, TEXT};
use eframe::egui::*;
use orca_presets::Kind;
use std::{collections::BTreeSet, path::Path, time::Instant};

/// The page inside the frame of `GuideFrame`.
const SIZE: Vec2 = vec2(810., 628.);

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
/// The icons of `include/global.css`.
const SEARCH: &str = r##"<path fill="#fff" d="M6.5,2A4.505,4.505,0,0,0,2,6.5a.5.5,0,0,0,1,0A3.5,3.5,0,0,1,6.5,3a.5.5,0,0,0,0-1Z"/><path fill="#fff" d="M14.854,14.146l-3.423-3.422a6.518,6.518,0,1,0-.707.707l3.422,3.423a.5.5,0,0,0,.708-.708ZM1,6.5A5.5,5.5,0,1,1,6.5,12,5.507,5.507,0,0,1,1,6.5Z"/>"##;
const SIDEBAR: &str = r##"<path d="M14.5,15.5H1.5c-.55,0-1-.45-1-1V1.5C.5.95.95.5,1.5.5h13c.55,0,1,.45,1,1v13c0,.55-.45,1-1,1ZM6.5.5v15M2.5,3.5h2M2.5,6.5h2M2.5,9.5h2M2.5,12.5h2" fill="none" stroke="#fff"/>"##;
const LIST: &str = r##"<path d="M.5,3.5h6M.5.5h6M.5,6.5h6M.5,9.5h6M.5,12.5h6M.5,15.5h6M9.5,3.5h6M9.5.5h6M9.5,6.5h6M9.5,9.5h6M9.5,12.5h6M9.5,15.5h6" fill="none" stroke="#fff"/>"##;
const COMPACT: &str = r##"<path d="M1.5.5h2v2h-2zM7,.5h2v2H7zM12.5.5h2v2h-2zM1.5,6h2v2h-2zM7,6h2v2H7zM12.5,6h2v2h-2zM1.5,11.5h2v2h-2zM7,11.5h2v2H7zM12.5,11.5h2v2h-2z" fill="none" stroke="#fff"/>"##;
const COVER: &str =
    r##"<path d="M.5.5h6v6h-6zM9.5.5h6v6h-6zM.5,9.5h6v6h-6zM9.5,9.5h6v6h-6z" fill="none" stroke="#fff"/>"##;
const FILTER: &str =
    r##"<polygon points=".5 .5 5.5 7.5 5.5 13.5 9.5 15.5 9.5 7.5 14.5 .5 .5 .5" fill="none" stroke="#fff"/>"##;
/// A picture of 16 points in one colour.
fn draw_icon(ui: &Ui, center: Pos2, shapes: &'static str, ink: Color32) {
    let svg =
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">{shapes}</svg>"#);
    let uri = format!("bytes://guide-{:x}.svg", shapes.as_ptr() as usize);
    let image = Image::new(ImageSource::Bytes { uri: uri.into(), bytes: svg.into_bytes().into() });
    image.tint(ink).paint_at(ui, Rect::from_center_size(center, Vec2::splat(16.)));
}
fn icon_button(ui: &mut Ui, rect: Rect, icon: &'static str, name: &str) -> bool {
    let look = Look::of(ui);
    let r = ui.interact(rect, ui.id().with(name), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    let fill = if r.hovered() { look.pick(0xd4d4d4, 0x4d4d54) } else { look.pick(0xdfdfdf, 0x3e3e45) };
    ui.painter().rect_filled(rect, 6., fill);
    draw_icon(ui, rect.center(), icon, look.text);
    r.clicked()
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
    fn printers(&mut self, ui: &mut Ui, client: Rect, tr: &dyn Fn(&str) -> String, dummy: &Path) {
        let look = Look::of(ui);
        let shown = self.shown();
        let groups = self.groups(&shown);
        let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(client.min + vec2(x, y), vec2(w, h));
        let edit_id = Id::new("printer search");
        let open = !self.search.is_empty() || ui.memory(|m| m.has_focus(edit_id));
        if !open {
            head(ui, client, &tr("Printer Selection"), 30.);
            if icon_button(ui, at(20., 14., 34., 34.), SIDEBAR, &tr("Vendors")) {
                self.sidebar = true;
            }
        } else if icon_button(ui, at(20., 14., 34., 34.), SIDEBAR, &tr("Vendors")) {
            self.sidebar = true;
        }
        let field = at(66., 14., if open { 616. } else { 34. }, 34.);
        if open {
            ui.painter().rect(field, 6., look.panel, Stroke::new(1., TEAL), StrokeKind::Inside);
            draw_icon(ui, field.left_center() + vec2(17., 0.), SEARCH, look.text);
            let place = Rect::from_min_max(field.min + vec2(33., 2.), field.max - vec2(5., 2.));
            let edit = TextEdit::singleline(&mut self.search).id(edit_id).hint_text(tr("Search")).frame(false);
            ui.place(place, edit.vertical_align(Align::Center));
        } else if icon_button(ui, field, SEARCH, &tr("Search")) {
            ui.memory_mut(|m| m.request_focus(edit_id));
        }
        ui.painter().rect_filled(at(691., 14., 98., 34.), 6., look.pick(0xf0f0f0, 0x242428));
        for (i, (layout, icon)) in
            [(Layout::List, LIST), (Layout::Compact, COMPACT), (Layout::Large, COVER)].into_iter().enumerate()
        {
            let place = at(693. + 32. * i as f32, 16., 30., 30.);
            let r = ui.interact(place, ui.id().with(("layout", i)), Sense::click());
            let on = self.layout == layout;
            r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, ["☰", "▤", "▦"][i]));
            if on {
                ui.painter().rect_filled(place, 4., TEAL);
            }
            draw_icon(ui, place.center(), icon, if on { Color32::WHITE } else { look.text.gamma_multiply(0.8) });
            if r.clicked() {
                self.layout = layout;
            }
        }
        let started = Instant::now();
        let (columns, height) = match self.layout {
            Layout::List => (4, 30.),
            Layout::Compact => (3, 70.),
            Layout::Large => (4, 177.),
        };
        let body = Rect::from_min_max(client.min + vec2(20., 60.), client.max - vec2(10., 62.));
        let mut body = ui.new_child(UiBuilder::new().max_rect(body));
        body.visuals_mut().clip_rect_margin = 0.;
        ScrollArea::vertical().id_salt("printers").auto_shrink(false).show(&mut body, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for group in groups {
                let vendor = &self.catalogue.models[group[0]].vendor.clone();
                let count = self.marked_in(group);
                let (banner, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
                if self.scroll.as_ref() == Some(vendor) {
                    ui.scroll_to_rect(banner, Some(Align::TOP));
                    self.scroll = None;
                }
                if ui.is_rect_visible(banner) {
                    ui.painter().rect_filled(banner, 0., look.pick(0xf4f4f4, 0x36363b));
                    let line = Rect::from_min_max(banner.left_bottom() - vec2(0., 2.), banner.max);
                    ui.painter().rect_filled(line, 0., TEAL);
                    let middle = banner.center().y - 1.;
                    let font = look::bold(ui, 17.);
                    let title = tr(vendor_title(vendor));
                    ui.painter().text(pos2(banner.left() + 10., middle), Align2::LEFT_CENTER, title, font, look.text);
                    let font = FontId::proportional(TEXT);
                    let text = format!("{count} / {}", group.len());
                    let place = pos2(banner.right() - 40., middle);
                    ui.painter().text(place, Align2::RIGHT_CENTER, text, font, look.text);
                }
                let mut all = count == group.len();
                let some = !all && count > 0;
                let place = Rect::from_center_size(banner.right_center() - vec2(14., 1.), Vec2::splat(18.));
                if ui.place(place, Checkbox::without_text(&mut all).indeterminate(some)).clicked() {
                    self.toggle_vendor(group);
                }
                ui.add_space(7.);
                let gap = 7.;
                let width = (ui.available_width() - gap * (columns as f32 - 1.)) / columns as f32;
                for row in group.chunks(columns) {
                    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                    ui.add_space(gap);
                    if !ui.is_rect_visible(area) {
                        continue;
                    }
                    for (n, i) in row.iter().enumerate() {
                        let min = area.min + vec2(n as f32 * (width + gap), 0.);
                        self.card(ui, Rect::from_min_size(min, vec2(width, height)), *i, tr, (dummy, started));
                    }
                }
            }
        });
        if self.sidebar {
            self.vendors(ui, client, tr);
        }
    }
    /// One printer of the grid (`CreatePrinterBlock`).
    fn card(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        i: usize,
        tr: &dyn Fn(&str) -> String,
        (dummy, started): (&Path, Instant),
    ) {
        let look = Look::of(ui);
        let card = ui.interact(rect, ui.id().with(self.key(i)), Sense::click());
        if card.clicked() {
            self.toggle(i);
        }
        let on = self.marked_in(&[i]) == 1;
        let m = &self.catalogue.models[i];
        card.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, card_name(&m.vendor, &m.name)));
        let paint = ui.painter().clone();
        let hovered = ui.rect_contains_pointer(rect);
        let fill = if hovered { look.pick(0xbfe1de, 0x223c3c) } else { look.pick(0xf4f4f4, 0x36363b) };
        let edge = if hovered { TEAL } else { fill };
        paint.rect(rect, 0., fill, Stroke::new(1., edge), StrokeKind::Inside);
        let large = self.layout == Layout::Large;
        let bar = if large {
            Rect::from_min_size(
                pos2(rect.left() + rect.width() * 0.1, rect.bottom() - 6.),
                vec2(rect.width() * 0.8, 6.),
            )
        } else {
            Rect::from_min_size(pos2(rect.left(), rect.top() + rect.height() * 0.1), vec2(6., rect.height() * 0.8))
        };
        paint.rect_filled(bar, 0., if on { TEAL } else { look.pick(0xd4d4d4, 0x4d4d54) });
        let size = match self.layout {
            Layout::List => 0.,
            Layout::Compact => 60.,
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
                    let center = if large {
                        rect.center_top() + vec2(0., 16. + size / 2.)
                    } else {
                        rect.left_center() + vec2(18. + size / 2., 0.)
                    };
                    let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
                    paint.image(image.id(), Rect::from_center_size(center, Vec2::splat(size)), uv, Color32::WHITE);
                }
                Some(None) => {}
                None => ui.ctx().request_repaint(),
            }
        }
        let left = if self.layout == Layout::Compact { size + 28. } else { 18. };
        let font = look::bold(ui, TEXT);
        let mut job = text::LayoutJob::simple_singleline(card_name(&m.vendor, &m.name).into(), font, look.text);
        job.wrap = text::TextWrapping::truncate_at_width(rect.width() - if large { 12. } else { left + 6. });
        let text = ui.fonts_mut(|f| f.layout_job(job));
        let at = if large {
            pos2(rect.center().x - text.size().x / 2., rect.bottom() - 22. - text.size().y / 2.)
        } else {
            pos2(rect.left() + left, rect.center().y - text.size().y / 2.)
        };
        paint.galley(at, text, look.text);
        if hovered {
            let center = rect.right_top() + vec2(-14., 14.);
            let mark = ui.interact(Rect::from_center_size(center, Vec2::splat(20.)), card.id.with("?"), Sense::hover());
            paint.circle_filled(center, 10., TEAL);
            paint.text(center, Align2::CENTER_CENTER, "?", FontId::proportional(TEXT), Color32::WHITE);
            mark.tip(format!("{}\n{}", tr("Nozzle"), m.nozzles.join(" · ")));
        }
    }
    /// The vendors at the left, which scroll to their printers.
    fn vendors(&mut self, ui: &mut Ui, client: Rect, tr: &dyn Fn(&str) -> String) {
        let look = Look::of(ui);
        let back = ui.interact(client, ui.id().with("behind vendors"), Sense::click());
        ui.painter().rect_filled(client, 0., Color32::from_black_alpha(77));
        let panel = Rect::from_min_size(client.min, vec2(220., client.height()));
        ui.interact(panel, ui.id().with("vendors"), Sense::click());
        ui.painter().rect_filled(panel, 0., look.panel);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(panel.shrink2(vec2(0., 15.))));
        inner.label(RichText::new(format!("     {}", tr("Vendors"))).font(look::bold(&inner, 17.)));
        let shown = self.shown();
        ScrollArea::vertical().id_salt("vendor list").auto_shrink(false).show(&mut inner, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for group in self.groups(&shown) {
                let vendor = self.catalogue.models[group[0]].vendor.clone();
                let label = if vendor == CUSTOM { tr("Custom") } else { vendor.clone() };
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 22.), Sense::click());
                r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
                if r.hovered() {
                    ui.painter().rect_stroke(rect, 0., Stroke::new(1., TEAL), StrokeKind::Inside);
                }
                let font = FontId::proportional(TEXT);
                ui.painter().text(rect.left_center() + vec2(20., 0.), Align2::LEFT_CENTER, label, font, look.text);
                if r.clicked() {
                    self.scroll = Some(vendor);
                    self.sidebar = false;
                }
            }
        });
        if back.clicked() && back.interact_pointer_pos().is_some_and(|p| !panel.contains(p)) {
            self.sidebar = false;
        }
    }
    fn filaments(&mut self, ui: &mut Ui, client: Rect, tr: &dyn Fn(&str) -> String) {
        let look = Look::of(ui);
        let line = Stroke::new(1., look.line);
        let grey = look.pick(0xf4f4f4, 0x36363b);
        // Below the tabs of the dialog of its own, the columns start a little lower.
        let top = if self.only { 74. } else { 69. };
        let area = Rect::from_min_max(client.min + vec2(15., top), client.max - vec2(15., 68.));
        let column = area.width() / 3.;
        let b = &mut self.browser;
        for (i, (list, title)) in
            [(&mut b.printers, "Printer"), (&mut b.types, "Filament type"), (&mut b.vendors, "Vendor")]
                .into_iter()
                .enumerate()
        {
            let head = Rect::from_min_size(area.min + vec2(column * i as f32, 0.), vec2(column, 31.));
            ui.painter().rect(head, 0., grey, line, StrokeKind::Inside);
            draw_icon(ui, head.left_center() + vec2(14., 0.), SEARCH, look.soft);
            let place = Rect::from_min_max(head.min + vec2(27., 1.), head.max - vec2(4., 1.));
            let edit = TextEdit::singleline(&mut list.search).hint_text(RichText::new(tr(title)).size(16.));
            ui.place(place, edit.frame(false).vertical_align(Align::Center));
            let body = Rect::from_min_size(head.left_bottom(), vec2(column, 180.));
            ui.painter().rect_stroke(body, 0., line, StrokeKind::Inside);
            let mut body = ui.new_child(UiBuilder::new().max_rect(body.shrink2(vec2(8., 2.))));
            ScrollArea::vertical().id_salt(title).auto_shrink(false).show(&mut body, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                b.narrowed |= check_rows(ui, list, tr);
            });
        }
        let bar = Rect::from_min_size(area.min + vec2(0., 211.), vec2(area.width(), 37.));
        ui.painter().rect(bar, 0., grey, line, StrokeKind::Inside);
        let field = Rect::from_min_size(bar.min + vec2(3., 3.), vec2(216., 30.));
        ui.painter().rect_stroke(field, 0., line, StrokeKind::Inside);
        draw_icon(ui, field.left_center() + vec2(14., 0.), FILTER, look.soft);
        let place = Rect::from_min_max(field.min + vec2(27., 1.), field.max - vec2(4., 1.));
        let edit = TextEdit::singleline(&mut b.filter).hint_text(RichText::new(tr("Filter items")).size(16.));
        let mut changed = ui.place(place, edit.frame(false).vertical_align(Align::Center)).changed();
        let drop = Rect::from_min_size(field.right_top() + vec2(3., 0.), vec2(28., 30.));
        let r = ui.interact(drop, ui.id().with("filter tags"), Sense::click());
        ui.painter().rect_stroke(drop, 0., line, StrokeKind::Inside);
        look::chevron(ui.painter(), drop.center(), look.soft);
        controls::list(&r, |ui| {
            for (label, value) in [("Checked", "::checked"), ("Unchecked", "::unchecked")] {
                if controls::row(ui, b.filter == value, tr(label)).clicked() {
                    b.filter = value.into();
                    changed = true;
                }
            }
        });
        if changed {
            b.refilter();
        }
        let font = FontId::proportional(TEXT);
        let count = pos2(drop.right() + 10., bar.center().y);
        ui.painter().text(count, Align2::LEFT_CENTER, b.count(), font.clone(), look.text);
        let pill = |ui: &mut Ui, right: f32, width: f32, teal: bool, text: String| {
            let rect = Rect::from_min_size(pos2(right - width, bar.center().y - 12.), vec2(width, 24.));
            let r = ui.interact(rect, ui.id().with((&text, "pill")), Sense::click());
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &text));
            let fill = if teal { TEAL } else { look.pick(0xdfdfdf, 0x3e3e45) };
            ui.painter().rect_filled(rect, 12., fill);
            let ink = if teal { Color32::WHITE } else { look.text };
            let small = FontId::proportional(TEXT * 13. / 14.);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, small, ink);
            r.clicked()
        };
        if pill(ui, bar.right() - 6., 74., false, tr("Clear all")) {
            b.check_visible(false);
        }
        if pill(ui, bar.right() - 90., 58., true, tr("All")) {
            b.check_visible(true);
        }
        let what = tr(if b.filter.trim().is_empty() { "Select visible" } else { "Select filtered" });
        ui.painter().text(pos2(bar.right() - 158., bar.center().y), Align2::RIGHT_CENTER, what, font, look.text);
        let items = Rect::from_min_max(bar.left_bottom(), area.max);
        ui.painter().rect_stroke(items, 0., line, StrokeKind::Inside);
        let mut body = ui.new_child(UiBuilder::new().max_rect(items.shrink2(vec2(8., 2.))));
        let shown: Vec<usize> = (0..b.items.len()).filter(|i| b.visible(&b.items[*i])).collect();
        if shown.is_empty() {
            body.weak(tr("No items"));
        }
        body.spacing_mut().item_spacing = Vec2::ZERO;
        ScrollArea::vertical().id_salt("items").auto_shrink(false).show_rows(
            &mut body,
            24.,
            shown.len().div_ceil(3),
            |ui, range| {
                for row in shown.chunks(3).take(range.end).skip(range.start) {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::hover());
                    for (n, i) in row.iter().enumerate() {
                        let width = rect.width() / 3.;
                        let cell = Rect::from_min_size(rect.min + vec2(width * n as f32, 0.), vec2(width, 24.));
                        let layout = eframe::egui::Layout::left_to_right(Align::Center);
                        let mut cell = ui.new_child(UiBuilder::new().max_rect(cell).layout(layout));
                        cell.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                        let item = &mut b.items[*i];
                        controls::tick(&mut cell, &mut item.on, &item.name);
                    }
                }
            },
        );
    }
    fn welcome(&mut self, ui: &mut Ui, client: Rect, tr: &dyn Fn(&str) -> String, logo: &Path) -> bool {
        self.cover(ui.ctx(), logo);
        if let Some(Some(image)) = self.covers.get(logo) {
            let place = Rect::from_center_size(client.center_top() + vec2(0., 158.), Vec2::splat(124.));
            Image::new(image).paint_at(ui, place);
        }
        centred(ui, client, 279., tr("Welcome to Orca Slicer"), 23.6, TEAL);
        centred(
            ui,
            client,
            328.,
            tr("Orca Slicer will be set up in several steps. Let's start!"),
            TEXT,
            Look::of(ui).text,
        );
        let place = Rect::from_center_size(client.center_top() + vec2(0., 426.), vec2(110., 32.));
        let mut button = ui.new_child(UiBuilder::new().max_rect(place));
        controls::main(&mut button, true, tr("Get Started")).clicked()
    }
    fn cover(&mut self, ctx: &Context, path: &Path) {
        if !self.covers.contains_key(path) {
            self.covers.insert(path.to_owned(), picture(ctx, path));
        }
    }
    fn regions(&mut self, ui: &mut Ui, client: Rect, tr: &dyn Fn(&str) -> String, earth: &Path) {
        let look = Look::of(ui);
        head(ui, client, &tr("Please select your login region"), 36.);
        self.cover(ui.ctx(), earth);
        if let Some(Some(image)) = self.covers.get(earth) {
            let place = Rect::from_center_size(client.center_top() + vec2(0., 171.), Vec2::splat(160.));
            Image::new(image).paint_at(ui, place);
        }
        let list = Rect::from_min_size(client.min + vec2(202., 277.), vec2(405., 204.));
        ui.painter().rect_stroke(list, 0., Stroke::new(2., look.pick(0xcccccc, 0x4a4a51)), StrokeKind::Inside);
        for (i, region) in REGIONS.iter().enumerate() {
            let row = Rect::from_min_size(list.min + vec2(2., 2. + 40. * i as f32), vec2(401., 40.));
            let r = ui.interact(row, ui.id().with(region), Sense::click());
            let on = self.region == *region;
            r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, tr(region)));
            if on {
                ui.painter().rect_filled(row, 0., TEAL);
            }
            let ink = if on { Color32::WHITE } else { look.text };
            ui.painter().text(row.center(), Align2::CENTER_CENTER, tr(region), FontId::proportional(TEXT), ink);
            if r.clicked() {
                self.region = (*region).into();
            }
        }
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
    if controls::tick(ui, &mut all, tr("All")).changed() {
        column.rows.iter_mut().for_each(|r| r.on = all);
        changed = true;
    }
    for (row, _) in column.rows.iter_mut().zip(shown).filter(|(_, shown)| *shown) {
        changed |= controls::tick(ui, &mut row.on, &row.label).changed();
    }
    changed
}
/// The heading of a page of the guide.
fn head(ui: &Ui, client: Rect, text: &str, y: f32) {
    centred(ui, client, y, text.into(), 28.8, TEAL);
}
fn centred(ui: &Ui, client: Rect, y: f32, text: String, size: f32, ink: Color32) {
    let at = client.center_top() + vec2(0., y);
    ui.painter().text(at, Align2::CENTER_CENTER, text, FontId::proportional(size), ink);
}
/// The paragraphs of the last two pages, with the wide lines of the web page.
fn paragraphs(ui: &mut Ui, client: Rect, texts: &[String], gap: f32) {
    let mut y = client.top() + 113.;
    let ink = Look::of(ui).text;
    for text in texts {
        let mut job = text::LayoutJob::simple(text.clone(), FontId::proportional(TEXT), ink, 545.);
        job.sections[0].format.line_height = Some(30.);
        let text = ui.fonts_mut(|f| f.layout_job(job));
        let height = text.size().y;
        ui.painter().galley(pos2(client.left() + 121., y), text, ink);
        y += height + gap;
    }
}
impl App {
    pub fn wizard(&mut self, ctx: &Context) {
        let Some(mut g) = self.settings.profiles.wizard.take() else { return };
        let mut action = None;
        let dummy = self.root.join("web/guide/img/printer-dummy.png");
        let logo = self.root.join("web/image/logo.png");
        let earth = self.root.join("web/guide/11/earth.png");
        let tr = |text: &str| self.cat.tr(text).to_owned();
        let mut said = vec![];
        let modal = Modal::new(Id::new("setup")).margin(0).show(ctx, |ui| {
            ui.set_width(SIZE.x);
            ui.set_height(SIZE.y);
            controls::keep_margin(ui);
            let client = Rect::from_min_size(ui.min_rect().min, SIZE);
            let loading = g.wait(&self.desktop.config);
            if g.unsaved {
                controls::title(ui, tr("Configuration package changed"));
                let mut ui = ui.new_child(UiBuilder::new().max_rect(client.shrink(20.)));
                ui.label(tr("The configuration package is changed in previous Config Guide"));
                for kind in self.unsaved_kinds() {
                    let Some(b) = &self.settings.bundle else { continue };
                    let coll = b.collection(kind);
                    let name = coll.edited.as_ref().map_or("", |p| &p.name);
                    let keys = coll.dirty_options().join(", ");
                    ui.label(format!("{}: {name} ({keys})", tr(crate::profiles::kind_name(kind))));
                }
                controls::answers(&mut ui, |ui| {
                    if controls::main(ui, true, tr("Transfer")).clicked() {
                        action = Some((Action::Finish, true));
                    }
                    if controls::other(ui, true, tr("Discard")).clicked() {
                        action = Some((Action::Finish, false));
                    }
                    if controls::other(ui, true, tr("Cancel")).clicked() {
                        g.unsaved = false;
                    }
                });
                return;
            }
            controls::title(ui, if g.only { String::new() } else { tr("Setup Wizard") });
            if g.check.busy() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            if loading && matches!(g.page, Page::Printers | Page::Filaments) {
                ui.put(client, Spinner::new());
                ctx.request_repaint();
            } else {
                // A question on top keeps the page from being used.
                if g.notice {
                    ui.disable();
                }
                match g.page {
                    Page::Welcome => {
                        if g.welcome(ui, client, &tr, &logo) {
                            action = Some((Action::Open(following(g.page)), true));
                        }
                    }
                    Page::Region => g.regions(ui, client, &tr, &earth),
                    Page::Printers => g.printers(ui, client, &tr, &dummy),
                    Page::Filaments => {
                        if g.only {
                            let look = Look::of(ui);
                            let line = client.top() + 58.;
                            let ends = (client.left() + 39.)..=(client.right() - 40.);
                            ui.painter().hline(ends, line, Stroke::new(1., look.line));
                            for (custom, x, label) in [(false, -141., "System Filaments"), (true, 141., "Custom Filaments")] {
                                let text = tr(label);
                                let middle = client.center_top() + vec2(x, 26.);
                                let place = Rect::from_center_size(middle, vec2(281., 40.));
                                let r = ui.interact(place, ui.id().with(label), Sense::click());
                                let on = g.custom == custom;
                                r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, &text));
                                let ink = if on { TEAL } else { look.text };
                                centred(ui, client.translate(vec2(x, 0.)), 26., text, 24.5, ink);
                                if on {
                                    let under = Rect::from_x_y_ranges(place.x_range(), (line - 5.)..=line);
                                    ui.painter().rect_filled(under, 0., TEAL);
                                }
                                if r.clicked() {
                                    g.custom = custom;
                                }
                            }
                        } else {
                            head(ui, client, &tr("Filament Selection"), 30.);
                        }
                        if g.custom {
                            let place = client.shrink2(vec2(20., 68.));
                            let mut ui = ui.new_child(UiBuilder::new().max_rect(place));
                            if controls::other(&mut ui, true, tr("Create New")).clicked() {
                                action = Some((Action::Create(Kind::Filament), false));
                            }
                            for name in self.settings.bundle.iter().flat_map(custom_filaments) {
                                ui.label(name);
                            }
                        } else {
                            g.filaments(ui, client, &tr);
                        }
                    }
                    Page::Stealth => {
                        head(ui, client, &tr("Stealth Mode"), 37.);
                        let texts = [
                            tr("This disables all cloud features, including Orca Cloud profile syncing. Users who prefer to work entirely offline can enable this option."),
                            tr("Note: When Stealth Mode is enabled, your user profiles will not be backed up to Orca Cloud."),
                        ];
                        paragraphs(ui, client, &texts, 30.);
                        let place = Rect::from_min_size(client.min + vec2(121., 306.), vec2(545., 20.));
                        let mut line = ui.new_child(UiBuilder::new().max_rect(place));
                        controls::tick(&mut line, &mut g.stealth, tr("Enable Stealth Mode."));
                    }
                    Page::Plugins => {
                        head(ui, client, &tr("Proprietary Plugins"), 37.);
                        let texts = [
                            tr("Some printer vendors require proprietary plugins for communication with their printers. Please select the corresponding plugin if you use such printers."),
                            tr("Please be aware that these plugins are not developed or maintained by OrcaSlicer. They should be used at your own discretion and risk."),
                        ];
                        paragraphs(ui, client, &texts, 0.);
                        let place = Rect::from_min_size(client.min + vec2(121., 276.), vec2(545., 20.));
                        let mut line = ui.new_child(UiBuilder::new().max_rect(place));
                        // This program talks to printers itself and does not load the plug-in.
                        line.add_enabled(false, Checkbox::new(&mut false, tr("Install Bambu Network plug-in")));
                    }
                }
            }
            if !g.error.is_empty() {
                let at = client.left_bottom() + vec2(15., -30.);
                let ink = ui.visuals().error_fg_color;
                ui.painter().text(at, Align2::LEFT_CENTER, &g.error, FontId::proportional(TEXT), ink);
            }
            if g.page == Page::Welcome {
                return;
            }
            // The last two pages keep their buttons a little higher.
            let low = if matches!(g.page, Page::Stealth | Page::Plugins) { 27. } else { 15. };
            let row = Rect::from_min_max(
                pos2(client.left() + 15., client.bottom() - low - 42.),
                client.max - vec2(15., low),
            );
            // "Create" stands at the other end of the row.
            if g.only && g.page == Page::Printers {
                let place = row.translate(vec2(0., 10.));
                let mut left = ui.new_child(UiBuilder::new().max_rect(place));
                if controls::other(&mut left, true, tr("Create")).clicked() {
                    action = Some((Action::Create(Kind::Machine), false));
                }
            }
            let mut buttons = ui.new_child(UiBuilder::new().max_rect(row));
            controls::answers(&mut buttons, |ui| {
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
                    && controls::other(ui, ready, tr("Back")).clicked()
                {
                    action = Some((Action::Open(back), false));
                }
                if g.only
                    && g.page == Page::Printers
                    && controls::other(ui, !g.check.busy(), tr("Check for new printers")).clicked()
                    && let Some(data) = &self.settings.profiles.data
                {
                    g.check.start(ctx, &self.desktop, data.join("system"), self.root.join("profiles"));
                }
                if controls::main(ui, ready, tr(label)).clicked() {
                    let accepted = match g.page {
                        Page::Printers => g.take_printers(),
                        Page::Filaments => g.take_filaments(),
                        _ => true,
                    };
                    if accepted {
                        action = Some((if last { Action::Finish } else { Action::Open(following(g.page)) }, true));
                    }
                }
                if g.only && controls::other(ui, true, tr("Cancel")).clicked() {
                    action = Some((Action::Cancel, false));
                }
            });
        });
        if g.notice {
            // `NoticeBody`
            Modal::new(Id::new("setup notice")).show(ctx, |ui| {
                controls::title(ui, tr("Error"));
                ui.set_width(360.);
                if g.page == Page::Filaments {
                    ui.label(tr("At least one filament must be selected."));
                    ui.label(tr("Do you want to use the default filament?"));
                    controls::answers(ui, |ui| {
                        if controls::main(ui, true, tr("Yes")).clicked() {
                            g.browser.choose_usual();
                            g.notice = false;
                        }
                        if controls::other(ui, true, tr("No")).clicked() {
                            g.notice = false;
                        }
                    });
                } else {
                    ui.label(tr("At least one printer must be selected."));
                    controls::answers(ui, |ui| {
                        if controls::main(ui, true, tr("OK")).clicked() {
                            g.notice = false;
                        }
                    });
                }
            });
        }
        if let Some(data) = &self.settings.profiles.data {
            let step = g.check.show(ctx, &self.cat, &self.desktop, &data.join("system"), &mut said);
            if matches!(step, Step::Reload) {
                g.reload(data, &self.root);
            }
        }
        for text in said {
            self.notices.regular(text);
        }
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
