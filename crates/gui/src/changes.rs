//! UnsavedChangesDialog.cpp: the table of changed settings with a box before each, for presets with unsaved changes and
//! for copying values from one nozzle to others.
use crate::controls::{Modal, Tip};
use crate::{
    look::{self, Look},
    publish::choices::value_text,
    settings,
};
use eframe::egui::*;
use orca_config::{
    ConfigOption, DynamicConfig,
    defs::PRINT_CONFIG,
    variants::{Columns, FILAMENT, MACHINE, PROCESS},
};
use orca_i18n::Language;
use orca_presets::{Kind, PresetBundle};
use std::collections::{BTreeMap, BTreeSet};

/// The tab whose pages list the settings of a kind of preset.
pub fn tab(kind: Kind) -> &'static str {
    crate::profiles::kind_name(kind)
}
pub fn columns(kind: Kind) -> Columns<'static> {
    match kind {
        Kind::Machine => MACHINE,
        Kind::Process => PROCESS,
        Kind::Filament => FILAMENT,
    }
}
/// The first column of a filament in the settings of all of them; the lists of its preset begin there.
pub fn first_column(c: &DynamicConfig, kind: Kind, slot: usize) -> usize {
    let ids = c.ints(FILAMENT.id).filter(|_| kind == Kind::Filament).unwrap_or_default();
    ids.iter().position(|&id| id == slot as i32 + 1).unwrap_or_default()
}
/// The key of a setting and the element after `#`.
pub fn split(key: &str) -> (&str, Option<usize>) {
    match key.split_once('#') {
        Some((name, index)) => (name, index.parse().ok()),
        None => (key, None),
    }
}

pub struct Cell {
    pub text: String,
    /// Whether the value can be copied here, which gives the cell a box.
    pub open: bool,
}
pub struct Row {
    kind: Kind,
    /// `key` or `key#element`
    pub key: String,
    category: String,
    group: &'static str,
    label: String,
    extruder: usize,
    order: usize,
    pub cells: Vec<Cell>,
}
pub struct Table {
    pub rows: Vec<Row>,
    titles: Vec<String>,
    /// The column that the values are copied from. Without one a row has a single box and two values.
    source: Option<usize>,
    /// The rows and columns whose box is empty.
    off: BTreeSet<(usize, usize)>,
    /// The row whose whole values are shown.
    full: Option<usize>,
}

/// The place of a setting on the pages of its tab: its order, page and group.
pub(crate) fn place(kind: Kind, key: &str) -> Option<(usize, &'static str, &'static str)> {
    settings::fields(tab(kind)).enumerate().find(|(_, f)| f.2 == key).map(|(i, f)| (i, f.0, f.1))
}
pub(crate) fn label(cat: &Language, key: &str) -> String {
    let Some(def) = PRINT_CONFIG.get(key) else { return key.into() };
    match (def.full_label, def.label) {
        ("", "") => key.into(),
        ("", label) | (label, _) => cat.tr(label).into(),
    }
}
/// `get_string_value`
pub(crate) fn value(cat: &Language, option: Option<&ConfigOption>, key: &str) -> String {
    let (name, index) = split(key);
    let Some(def) = PRINT_CONFIG.get(name).filter(|_| option.is_some()) else { return cat.tr("N/A").into() };
    value_text(def, option, index, cat)
}
/// `Tab::translate_category` of the page of an extruder.
fn extruder_page(cat: &Language, bambu: bool, number: usize) -> String {
    match number {
        1 if bambu => cat.tr("Left Extruder").into(),
        2 if bambu => cat.tr("Right Extruder").into(),
        _ => format!("{} {number}", cat.tr("Extruder")),
    }
}

/// A setting whose value in some columns can be replaced: the element of each column and whether it differs.
pub fn line(cat: &Language, kind: Kind, key: &str, option: &ConfigOption, columns: Vec<(Option<usize>, bool)>) -> Row {
    let (order, page, group) = place(kind, key).unwrap_or((usize::MAX, "Others", ""));
    let text = |at: Option<usize>| at.map_or(String::new(), |i| value(cat, Some(option), &format!("{key}#{i}")));
    Row {
        kind,
        key: key.into(),
        category: cat.tr(page).into(),
        group,
        label: label(cat, key),
        extruder: 0,
        order,
        cells: columns.into_iter().map(|(at, open)| Cell { text: text(at), open }).collect(),
    }
}

impl Table {
    fn new(mut rows: Vec<Row>, titles: Vec<String>, source: Option<usize>) -> Self {
        // `update_list`: the pages of the extruders stay together, where the first of them would be.
        let rank = |kind| [Kind::Machine, Kind::Filament, Kind::Process].iter().position(|k| *k == kind);
        let mut first = BTreeMap::new();
        for row in rows.iter().filter(|r| r.extruder > 0) {
            let at = first.entry(rank(row.kind)).or_insert(row.order);
            *at = row.order.min(*at);
        }
        let start = |r: &Row| if r.extruder > 0 { first[&rank(r.kind)] } else { r.order };
        rows.sort_by_key(|r| (rank(r.kind), start(r), r.extruder, r.order));
        // A page and a group are listed once, where their first setting is.
        let mut pages = vec![];
        let mut groups = vec![];
        for r in &rows {
            let page = (r.kind, r.category.clone());
            if !pages.contains(&page) {
                pages.push(page);
            }
            let group = (r.kind, r.category.clone(), r.group);
            if !groups.contains(&group) {
                groups.push(group);
            }
        }
        rows.sort_by_cached_key(|r| {
            let page = pages.iter().position(|p| p.0 == r.kind && p.1 == r.category);
            (page, groups.iter().position(|g| g.0 == r.kind && g.1 == r.category && g.2 == r.group))
        });
        Self { rows, titles, source, off: BTreeSet::new(), full: None }
    }

    /// The changes of the presets that are being edited: `update_tree(Preset::Type, PresetCollection *)`.
    pub fn unsaved(b: &PresetBundle, kinds: &[Kind], cat: &Language) -> Self {
        let machine = b.printers.edited.as_ref();
        let nozzles = machine.and_then(|p| p.config.floats("nozzle_diameter")).map_or(1, <[f64]>::len);
        let bambu = machine.and_then(|p| p.vendor.as_deref()) == Some("BBL");
        let mut rows = vec![];
        for &kind in kinds {
            let collection = b.collection(kind);
            let Some((now, saved)) = collection.edited.as_ref().and_then(|e| Some((e, collection.find(&e.name)?)))
            else {
                continue;
            };
            let count = |c: &DynamicConfig| c.floats("nozzle_diameter").map_or(0, <[f64]>::len);
            if kind == Kind::Machine && count(&now.config) != count(&saved.config) {
                let cells = [&saved.config, &now.config].map(|c| Cell { text: count(c).to_string(), open: true });
                rows.push(Row {
                    kind,
                    key: "extruders_count".into(),
                    category: cat.tr("General").into(),
                    group: "Capabilities",
                    label: cat.tr("Extruder count").into(),
                    extruder: 0,
                    order: usize::MAX,
                    cells: cells.into(),
                });
            }
            let columns = columns(kind);
            let names = now.config.strings(columns.variant).unwrap_or_default();
            let ids = now.config.ints(columns.id).unwrap_or_default();
            let dirty = collection.dirty_elements();
            // The nozzle variant that an element belongs to.
            let variant = |key: &str| match split(key) {
                (name, Some(i)) if columns.pairs.contains(&name) => Some(i / 2),
                (name, Some(i)) if columns.keys.contains(&name) => Some(i),
                _ => None,
            };
            let same = |key: &str| {
                let name = split(key).0;
                dirty.iter().filter(move |other| split(other).0 == name).collect::<Vec<_>>()
            };
            for key in &dirty {
                let (name, index) = split(key);
                let Some((order, page, group)) = place(kind, name) else { continue };
                let several = kind == Kind::Machine && page == "Extruder" && nozzles > 1;
                let mut extruder = if several { index.map_or(1, |i| i + 1) } else { 0 };
                let mut category = if several { extruder_page(cat, bambu, extruder) } else { cat.tr(page).to_owned() };
                if let Some((i, full)) = variant(key).and_then(|i| Some((i, names.get(i)?))) {
                    let on_page = several;
                    if on_page {
                        category = cat.tr("Extruder").into();
                    }
                    let mut text = full.clone();
                    let id = ids.get(i).copied().filter(|&id| nozzles > 1 && id > 0);
                    if let Some(id) = id {
                        let name = extruder_page(cat, bambu, id as usize);
                        let here = |other: &&&String| variant(other).and_then(|i| ids.get(i)) == Some(&id);
                        text =
                            if same(key).iter().filter(here).count() > 1 { format!("{name} ({text})") } else { name };
                        if on_page {
                            extruder = id as usize;
                        }
                    }
                    if on_page && id.is_some() {
                        category = text;
                    } else if same(key).len() > 1 {
                        category = format!("{text}: {category}");
                    }
                }
                let cells = [saved, now].map(|p| Cell { text: value(cat, p.config.get(name), key), open: true });
                let label = label(cat, name);
                rows.push(Row { kind, key: key.clone(), category, group, label, extruder, order, cells: cells.into() });
            }
        }
        Self::new(rows, vec![cat.tr("Old Value").into(), cat.tr("New Value").into()], None)
    }

    /// The settings that can be copied, for a column of the table each: `update_tree(Preset::Type, DynamicConfig *)`.
    pub fn copy(rows: Vec<Row>, titles: Vec<String>, source: usize) -> Self {
        Self::new(rows, titles, Some(source))
    }

    /// The boxes of a row.
    fn boxes(&self, row: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        let count = if self.rows[row].key == "extruders_count" {
            0
        } else if self.source.is_some() {
            self.rows[row].cells.len()
        } else {
            1
        };
        (0..count).filter(move |&c| self.source.is_none() || self.rows[row].cells[c].open).map(move |c| (row, c))
    }
    #[cfg(test)]
    pub fn untick(&mut self, key: &str) -> bool {
        let found = self.rows.iter().position(|r| r.key == key);
        found.is_some_and(|row| {
            let boxes: Vec<_> = self.boxes(row).collect();
            boxes.into_iter().fold(false, |done, b| self.off.insert(b) || done)
        })
    }
    /// The settings of a kind of preset whose box has a tick, or whose box is empty.
    pub fn keys(&self, ticked: bool) -> BTreeSet<String> {
        let rows = self.rows.iter().enumerate().filter(|(i, _)| self.off.contains(&(*i, 0)) != ticked);
        rows.map(|(_, r)| r.key.clone()).collect()
    }
    /// The same for one of several kinds.
    pub fn keys_of(&self, kind: Kind, ticked: bool) -> BTreeSet<String> {
        let rows = self.rows.iter().enumerate();
        rows.filter(|(i, r)| r.kind == kind && r.key != "extruders_count" && self.off.contains(&(*i, 0)) != ticked)
            .map(|(_, r)| r.key.clone())
            .collect()
    }
    /// `get_sync_selection`: the keys and columns to copy to.
    pub fn copies(&self) -> Vec<(&str, usize)> {
        let all = (0..self.rows.len()).flat_map(|row| self.boxes(row));
        all.filter(|b| !self.off.contains(b)).map(|(row, column)| (self.rows[row].key.as_str(), column)).collect()
    }

    /// One box for several: it is hidden when it would only repeat a single one.
    fn all(&mut self, ui: &mut Ui, at: Pos2, id: impl std::hash::Hash, boxes: &[(usize, usize)], single: bool) {
        if boxes.is_empty() || boxes.len() == 1 && !single {
            return;
        }
        let on = boxes.iter().filter(|b| !self.off.contains(b)).count();
        let mut state = (on == boxes.len()).then_some(true).or((on == 0).then_some(false));
        let place = Rect::from_center_size(at, Vec2::splat(18.));
        let mut child = ui.new_child(UiBuilder::new().max_rect(place).id_salt(id));
        if look::check_all(&mut child, &mut state).changed() {
            for &b in boxes {
                if state == Some(true) {
                    self.off.remove(&b);
                } else {
                    self.off.insert(b);
                }
            }
        }
    }

    /// `above` draws what stands over the table, as wide as it is.
    pub fn show(&mut self, ui: &mut Ui, cat: &Language, compare: Option<Image<'static>>, above: impl FnOnce(&mut Ui)) {
        const ROW: f32 = 24.;
        const BOX: f32 = 22.;
        const VALUE: f32 = 150.;
        let look = Look::of(ui);
        let small = look::TEXT * 13. / 14.;
        let (font, bold, big) =
            (FontId::proportional(small), look::bold(ui, small), look::bold(ui, look::TEXT * 16. / 14.));
        let sync = self.source.is_some();
        let painter = ui.painter().clone();
        let wide = |text: &str, font: &FontId| {
            painter.layout_no_wrap(text.into(), font.clone(), Color32::PLACEHOLDER).size().x
        };
        let clips = |text: &str| text.contains('\n') || wide(text, &font) > VALUE - 10.;
        let icons: Vec<_> = self.rows.iter().map(|r| !sync && r.cells.iter().any(|c| clips(&c.text))).collect();
        // The widths of the names and of a value.
        let (mut first, mut second) = (if sync { 0. } else { 190f32 }, if sync { 0. } else { VALUE });
        let mut page = 0f32;
        for (r, icon) in self.rows.iter().zip(&icons) {
            let icon = if *icon { 24. } else { 0. };
            first = first.max(51. + wide(&r.label, &font) + 16. + icon).max(37. + wide(cat.tr(r.group), &bold) + 16.);
            page = page.max(23. + wide(&r.category, &bold) + 16. + BOX);
            if sync {
                second = r.cells.iter().fold(second, |w, c| w.max(8. + BOX + wide(&c.text, &font) + 8.));
            }
        }
        if sync {
            second = self.titles.iter().fold(second, |w, t| w.max(8. + BOX + wide(t, &font) + 9.));
        }
        first += BOX;
        if !sync {
            first = first.min(420.);
        }
        let values = second * self.titles.len() as f32;
        let total = if sync { (first + values).max(page) } else { (first + values).max(page).min(760.) };
        first = total - values;
        let header = look.pick(0xD9D9D9, 0x4C4C54);
        let (light, middle, dark) =
            (look.pick(0xF8F8F8, 0x36363C), look.pick(0xEEEEEE, 0x4C4C55), look.pick(0xCECECE, 0x54545B));
        let edge = Stroke::new(1., look.pick(0xACACAC, 0x65656A));
        let modified = Color32::from_rgb(0xF1, 0x75, 0x4E);
        ui.set_width(total);
        above(ui);
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        let every: Vec<_> = (0..self.rows.len()).flat_map(|r| self.boxes(r)).collect();
        let (rect, _) = ui.allocate_exact_size(vec2(total, 27.), Sense::hover());
        ui.painter().rect_filled(rect, 0., header);
        let y = rect.center().y;
        let indent = if sync { 23. } else { 8. };
        self.all(ui, pos2(rect.left() + indent + 9., y), "all", &every, false);
        let at = pos2(rect.left() + indent + BOX, y);
        ui.painter().text(at, Align2::LEFT_CENTER, cat.tr("Settings"), font.clone(), look.text);
        for (i, title) in self.titles.clone().iter().enumerate() {
            let left = rect.left() + first + second * i as f32;
            ui.painter().vline(left, rect.y_range().shrink(2.), edge);
            if sync {
                let ink = if self.source == Some(i) { modified } else { look.text };
                ui.painter().text(pos2(left + 8. + BOX, y), Align2::LEFT_CENTER, title, font.clone(), ink);
                if self.titles.len() > 2 {
                    let column: Vec<_> = every.iter().copied().filter(|b| b.1 == i).collect();
                    self.all(ui, pos2(left + 17., y), ("column", i), &column, false);
                }
            } else {
                ui.painter().text(pos2(left + second / 2., y), Align2::CENTER_CENTER, title, font.clone(), look.text);
            }
        }
        let area = ScrollArea::vertical().max_height(374.).min_scrolled_height(374.).auto_shrink([false, false]);
        area.show(ui, |ui| {
            ui.set_width(total);
            let place = ui.available_rect_before_wrap();
            ui.painter().rect_filled(place, 0., light);
            let mut last = (None, String::new(), "");
            for (row, &icon) in icons.iter().enumerate() {
                let r = &self.rows[row];
                let now = (Some(r.kind), r.category.clone(), r.group);
                let under = |table: &Self, same: &dyn Fn(&Row) -> bool| -> Vec<_> {
                    (0..table.rows.len()).filter(|&i| same(&table.rows[i])).flat_map(|i| table.boxes(i)).collect()
                };
                let heading = |table: &mut Self,
                               ui: &mut Ui,
                               text: &str,
                               indent: f32,
                               look: (Color32, &FontId, Color32),
                               boxes: Vec<_>| {
                    let (rect, _) = ui.allocate_exact_size(vec2(total, ROW), Sense::hover());
                    ui.painter().rect_filled(rect, 0., look.0);
                    let at = pos2(rect.left() + indent, rect.center().y);
                    ui.painter().text(at + vec2(BOX, 0.), Align2::LEFT_CENTER, text, look.1.clone(), look.2);
                    table.all(ui, at + vec2(9., 0.), (row, indent as i32), &boxes, false);
                };
                if last.0 != now.0 && !sync {
                    let name = cat.tr(match r.kind {
                        Kind::Process => "Process settings",
                        Kind::Filament => "Material settings",
                        Kind::Machine => "Printer settings",
                    });
                    let boxes = under(self, &|o| Some(o.kind) == now.0);
                    heading(self, ui, name, 8., (dark, &big, look.text), boxes);
                }
                if (last.0, &last.1) != (now.0, &now.1) {
                    let boxes = under(self, &|o| Some(o.kind) == now.0 && o.category == now.1);
                    heading(self, ui, &now.1, 23., (middle, &bold, look.text), boxes);
                    last.2 = "";
                }
                if (last.0, &last.1, last.2) != (now.0, &now.1, now.2) {
                    let boxes = under(self, &|o| Some(o.kind) == now.0 && o.category == now.1 && o.group == now.2);
                    heading(self, ui, cat.tr(now.2), 37., (light, &bold, look.soft), boxes);
                }
                last = now;
                let (rect, _) = ui.allocate_exact_size(vec2(total, ROW), Sense::hover());
                let y = rect.center().y;
                let own: Vec<_> = self.boxes(row).collect();
                self.all(ui, pos2(rect.left() + 60., y), (row, "own"), &own, !sync);
                let r = &self.rows[row];
                let cut = |ui: &Ui, text: &str, wide: f32, ink: Color32| {
                    let mut job =
                        text::LayoutJob::simple_singleline(text.replace(['\n', '\r'], " "), font.clone(), ink);
                    job.wrap = text::TextWrapping::truncate_at_width(wide);
                    ui.painter().layout_job(job)
                };
                let room = first - 51. - BOX - 8. - if icon { 24. } else { 0. };
                let text = cut(ui, &r.label, room, look.soft);
                let (at, size) = (pos2(rect.left() + 51. + BOX, y - text.size().y / 2.), text.size());
                ui.painter().galley(at, text, look.soft);
                if icon && let Some(icon) = compare.clone() {
                    let place = Rect::from_center_size(pos2(at.x + size.x + 14., y), Vec2::splat(16.));
                    let r = ui.interact(place, ui.id().with(("full", row)), Sense::click());
                    icon.paint_at(ui, place);
                    if r.tip(cat.tr("Compare the full values")).clicked() {
                        self.full = Some(row);
                    }
                }
                for i in 0..self.titles.len() {
                    let cell = &self.rows[row].cells[i];
                    let left = rect.left() + first + second * i as f32;
                    if sync {
                        let ink = if self.source == Some(i) { modified } else { look.soft };
                        let open = cell.open;
                        ui.painter().text(pos2(left + 8. + BOX, y), Align2::LEFT_CENTER, &cell.text, font.clone(), ink);
                        if open {
                            self.all(ui, pos2(left + 17., y), (row, i), &[(row, i)], true);
                        }
                        continue;
                    }
                    let text = cut(ui, cell.text.trim_start(), VALUE - 10., look.soft);
                    ui.painter().galley(pos2(left + second / 2., y) - text.size() / 2., text, look.soft);
                    if clips(&cell.text) {
                        let place = Rect::from_min_size(pos2(left, rect.top()), vec2(second, ROW));
                        let short: String = cell.text.chars().take(500).collect();
                        let more = if short.len() < cell.text.len() {
                            format!("{short}...\n\n{}", cat.tr("Click the compare button to see the full value."))
                        } else {
                            short
                        };
                        ui.interact(place, ui.id().with(("value", row, i)), Sense::hover()).tip(more);
                    }
                }
            }
        });
        self.whole(ui, cat);
    }

    /// `FullCompareDialog`: both values in full, with what only one of them has in orange.
    fn whole(&mut self, ui: &mut Ui, cat: &Language) {
        let Some(row) = self.full else { return };
        let r = &self.rows[row];
        let words = |text: &str| -> BTreeSet<String> {
            let cut = if text.contains('\n') { '\n' } else { ' ' };
            text.split(cut).filter(|w| !w.is_empty()).map(String::from).collect()
        };
        let sets = [words(&r.cells[0].text), words(&r.cells[1].text)];
        let mut close = false;
        let modal = Modal::new(Id::new("full compare")).show(ui.ctx(), |ui| {
            let look = Look::of(ui);
            let bold = look::bold(ui, look::TEXT);
            ui.label(RichText::new(&r.label).font(bold.clone()));
            ui.horizontal(|ui| {
                for i in 0..2 {
                    ui.vertical(|ui| {
                        ui.set_width(400.);
                        ui.label(RichText::new(&self.titles[i]).font(bold.clone()));
                        let area = ScrollArea::both().id_salt(i).max_height(400.).min_scrolled_height(400.);
                        area.auto_shrink([false, false]).show(ui, |ui| {
                            let mut job = text::LayoutJob::default();
                            let text = &r.cells[i].text;
                            let cut = if text.contains('\n') { '\n' } else { ' ' };
                            for word in text.split_inclusive(cut) {
                                let own = !sets[1 - i].contains(word.trim_end_matches(cut)) && !word.trim().is_empty();
                                let (font, ink) = match own {
                                    true => (bold.clone(), Color32::from_rgb(0xF1, 0x75, 0x4E)),
                                    false => (FontId::proportional(look::TEXT), look.text),
                                };
                                job.append(word, 0., TextFormat::simple(font, ink));
                            }
                            ui.add(Label::new(job).selectable(true));
                        });
                    });
                }
            });
            close = crate::release_dialogs::dialog_buttons(ui, &[(cat.tr("OK"), true)], 0).is_some();
        });
        if close || modal.should_close() {
            self.full = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::Value;

    fn row(kind: Kind, key: &str, texts: &[(&str, bool)]) -> Row {
        let cat = Language::load(tempfile::tempdir().unwrap().path(), "en").unwrap();
        let mut row = line(&cat, kind, key, &PRINT_CONFIG.get(key).unwrap().default_option(), vec![]);
        row.cells = texts.iter().map(|(t, open)| Cell { text: (*t).into(), open: *open }).collect();
        row
    }

    #[test]
    fn rows_are_listed_as_on_the_pages() {
        let two = [("1", true), ("2", true)];
        let rows = ["enable_support", "wall_loops", "layer_height", "sparse_infill_density", "top_shell_layers"];
        let mut rows: Vec<_> = rows.map(|key| row(Kind::Process, key, &two)).into();
        rows.push(row(Kind::Filament, "filament_type", &two));
        let mut table = Table::new(rows, vec![], None);
        let keys: Vec<_> = table.rows.iter().map(|r| r.key.as_str()).collect();
        let wanted = [
            "filament_type",
            "layer_height",
            "wall_loops",
            "top_shell_layers",
            "sparse_infill_density",
            "enable_support",
        ];
        assert_eq!(keys, wanted);
        assert!(table.untick("wall_loops") && !table.untick("wall_loops"));
        assert_eq!(table.keys(false), BTreeSet::from(["wall_loops".to_owned()]));
        assert_eq!(table.keys(true).len(), 5);
    }

    #[test]
    fn only_other_values_can_be_copied() {
        let rows = vec![
            row(Kind::Process, "outer_wall_speed", &[("50", false), ("40", true), ("50", false)]),
            row(Kind::Process, "inner_wall_speed", &[("60", false), ("40", true), ("45", true)]),
        ];
        let mut table = Table::copy(rows, ["a", "b", "c"].map(String::from).into(), 0);
        assert_eq!(table.copies(), [("outer_wall_speed", 1), ("inner_wall_speed", 1), ("inner_wall_speed", 2)]);
        table.untick("inner_wall_speed");
        assert_eq!(table.copies(), [("outer_wall_speed", 1)]);
    }

    #[test]
    fn a_box_for_several_ticks_them_all() {
        let ctx = Context::default();
        ctx.set_fonts(look::fonts(std::path::Path::new("")));
        let two = [("1", true), ("a long value ".repeat(20).leak() as &str, true)];
        let rows = vec![row(Kind::Process, "outer_wall_speed", &two), row(Kind::Process, "inner_wall_speed", &two)];
        let mut table = Table::new(rows, vec!["Old Value".into(), "New Value".into()], None);
        let cat = Language::load(tempfile::tempdir().unwrap().path(), "en").unwrap();
        table.untick("outer_wall_speed");
        for down in [None, Some(true), Some(false)] {
            let at = pos2(17., 15.);
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let events = [Some(Event::PointerMoved(at)), down.map(button)].into_iter().flatten().collect();
            let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| table.show(ui, &cat, None, |_| {}));
            });
        }
        assert!(table.keys(false).is_empty(), "a box that is half full ticks the rest");
    }

    #[test]
    fn an_element_is_named_by_its_value() {
        let cat = Language::load(tempfile::tempdir().unwrap().path(), "en").unwrap();
        let option = ConfigOption {
            value: Value::Floats(vec![50., 60.]),
            ..PRINT_CONFIG.get("outer_wall_speed").unwrap().default_option()
        };
        assert_eq!(value(&cat, Some(&option), "outer_wall_speed#1"), "60");
        assert_eq!(value(&cat, None, "outer_wall_speed#1"), "N/A");
    }
}
