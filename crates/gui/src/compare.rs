//! UnsavedChangesDialog.cpp `DiffPresetDialog`: two presets of each kind side by side, their differences as a tree and
//! the copying of values from the left preset to the right one.
use crate::controls::{self, ComboBox, Modal, Tip};
use crate::look::{self, Look};
use crate::{App, changes, gcode_dialog, guide, profiles::Switch};
use eframe::egui::*;
use orca_config::DynamicConfig;
use orca_i18n::Language;
use orca_presets::{Kind, Preset, PresetBundle, dirty_between};
use std::collections::BTreeSet;

/// The order of the lists and of the trees.
const KINDS: [Kind; 3] = [Kind::Machine, Kind::Filament, Kind::Process];
/// The order of copying: a printer or a process can change which presets are selected below it.
const COPY: [Kind; 3] = [Kind::Machine, Kind::Process, Kind::Filament];
const WIDTH: f32 = 886.;
const COMBO: f32 = 420.;
/// Right preset values.
const ORANGE: Color32 = Color32::from_rgb(0xF1, 0x75, 0x4E);
const TREE: f32 = 480.;
const ROW: f32 = 25.;

/// Each side has its own copy of the presets, so that another printer lists other filaments and processes.
pub struct Compare {
    sides: [PresetBundle; 2],
    show_all: bool,
    transfer: bool,
    ticked: BTreeSet<(Kind, String)>,
    closed: BTreeSet<String>,
}

#[derive(Debug, PartialEq)]
struct Line {
    key: String,
    category: &'static str,
    group: &'static str,
    label: String,
    values: [String; 2],
}

struct Tree {
    kind: Kind,
    names: [String; 2],
    lines: Vec<Line>,
}

fn selected(b: &PresetBundle, kind: Kind) -> Option<&Preset> {
    let collection = b.collection(kind);
    let now = collection.selected().ok()?;
    Some(collection.edited.as_ref().filter(|e| e.name == now.name).unwrap_or(now))
}

/// `update_tree`: the settings that the two presets of a kind differ in, in the order of the pages of their tab.
fn lines(kind: Kind, left: &DynamicConfig, right: &DynamicConfig, cat: &Language) -> Vec<Line> {
    let nozzles = |c: &DynamicConfig| c.floats("nozzle_diameter").map_or(0, <[f64]>::len);
    let keys = if kind == Kind::Process {
        left.diff(right)
    } else if kind == Kind::Machine && nozzles(left) < nozzles(right) {
        dirty_between(right, left)
    } else {
        dirty_between(left, right)
    };
    let mut lines: Vec<_> = keys
        .into_iter()
        .filter_map(|key| {
            let name = changes::split(&key).0;
            let (order, category, group) = changes::place(kind, name)?;
            let values = [left, right].map(|c| changes::value(cat, c.get(name), &key));
            let label = changes::label(cat, name);
            Some((order, Line { key, category, group, label, values }))
        })
        .collect();
    lines.sort_by_key(|(order, _)| *order);
    let mut lines: Vec<_> = lines.into_iter().map(|(_, line)| line).collect();
    if kind == Kind::Machine && nozzles(left) != nozzles(right) {
        let line = Line {
            key: "extruders_count".into(),
            category: "General",
            group: "Capabilities",
            label: cat.tr("Extruder count").into(),
            values: [left, right].map(|c| nozzles(c).to_string()),
        };
        lines.insert(0, line);
    }
    lines
}

impl Compare {
    pub fn new(b: &PresetBundle) -> Self {
        let sides = [b.clone(), b.clone()];
        Self { sides, show_all: false, transfer: false, ticked: BTreeSet::new(), closed: BTreeSet::new() }
    }

    /// The dialog with another left preset and one value ticked.
    #[cfg(test)]
    pub(crate) fn ticked(b: &PresetBundle, kind: Kind, left: &str, key: &str) -> Self {
        let mut compare = Self::new(b);
        compare.select(0, kind, left, &|_| true);
        compare.ticked.insert((kind, key.into()));
        compare
    }

    fn name(&self, side: usize, kind: Kind) -> String {
        selected(&self.sides[side], kind).map_or(String::new(), |p| p.name.clone())
    }

    /// `update_compatibility`
    fn select(&mut self, side: usize, kind: Kind, name: &str, visible: &dyn Fn(&Preset) -> bool) {
        let b = &mut self.sides[side];
        // A printer without a compatible preset keeps the old one.
        let _ = match kind {
            Kind::Machine => b.select_visible_printer(name, visible),
            Kind::Process => b.prints.select(name, false).and_then(|()| b.update_compatible_filaments(visible)),
            Kind::Filament => b.filaments.select(name, false),
        };
    }

    fn listed(&self, side: usize, kind: Kind, visible: &dyn Fn(&Preset) -> bool) -> Vec<(String, bool)> {
        let b = &self.sides[side];
        let printer = b.printers.selected().ok();
        let process = b.prints.selected().ok();
        let fits = |p: &&Preset| {
            let printer = printer.is_none_or(|m| p.compatible_with(m));
            let process = kind != Kind::Filament || process.is_none_or(|x| p.compatible_with(x));
            kind == Kind::Machine || self.show_all || printer && process
        };
        let list = b.collection(kind).ordered().filter(|p| visible(p) && fits(p));
        list.map(|p| (p.name.clone(), p.vendor.is_some())).collect()
    }

    /// The kinds that differ, with their lines.
    fn trees(&self, cat: &Language) -> Vec<Tree> {
        let trees = KINDS.into_iter().filter_map(|kind| {
            let [left, right] = [0, 1].map(|side| selected(&self.sides[side], kind));
            let (left, right) = (left?, right?);
            let lines = lines(kind, &left.config, &right.config, cat);
            (!lines.is_empty()).then(|| Tree { kind, names: [left.name.clone(), right.name.clone()], lines })
        });
        trees.collect()
    }

    /// `enable_transfer`: a modified preset takes values only itself.
    fn modified_elsewhere(&self, b: &PresetBundle) -> bool {
        KINDS.into_iter().any(|kind| {
            let collection = b.collection(kind);
            collection.current_is_dirty() && collection.selected().ok().is_none_or(|p| p.name != self.name(1, kind))
        })
    }
}

impl App {
    /// Draws the dialog and says whether it stays open.
    pub(crate) fn compare_dialog(&mut self, ctx: &Context, compare: &mut Compare) -> bool {
        let installed = guide::is_installed(&self.desktop);
        let desktop = &self.desktop;
        let filaments: BTreeSet<String> = self.settings.bundle.as_ref().map_or_else(BTreeSet::new, |b| {
            let all = b.filaments.ordered();
            all.filter(|p| p.vendor.is_none() || guide::has_filament(desktop, p)).map(|p| p.name.clone()).collect()
        });
        let visible = move |p: &Preset| match p.kind {
            Kind::Machine => p.vendor.is_none() || installed(p),
            Kind::Filament => filaments.contains(&p.name),
            Kind::Process => true,
        };
        let mut open = true;
        let mut copy = false;
        let modal = Modal::new(Id::new("compare presets")).margin(0).show(ctx, |ui| {
            controls::title(ui, self.tr("Compare presets"));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(WIDTH);
            let look = Look::of(ui);
            let bold = look::bold(ui, look::TEXT);
            let trees = compare.trees(&self.cat);
            let top = ui.cursor().min;
            let at = |x: f32, y: f32| top + vec2(x, y);
            let text = self.tr("Select presets to compare");
            ui.painter().text(at(20., 30.), Align2::LEFT_CENTER, text, bold.clone(), look.text);
            for (row, kind) in KINDS.into_iter().enumerate() {
                let y = 67. + 32. * row as f32;
                for (side, x) in [10., 456.].into_iter().enumerate() {
                    let rect = Rect::from_center_size(at(x + COMBO / 2., y), vec2(COMBO, 27.));
                    if let Some(name) = self.preset_list(ui, rect, compare, (side, kind), &visible) {
                        compare.select(side, kind, &name, &visible);
                    }
                }
                let differs = trees.iter().any(|t| t.kind == kind);
                let icon = if differs { "not_equal" } else { "equal" };
                let rect = Rect::from_center_size(at(443., y), Vec2::splat(20.));
                if let Some(image) = self.icon(icon) {
                    image.paint_at(ui, rect);
                }
                // The button takes the left preset for the right side.
                if ui.interact(rect, ui.id().with(("equal", row)), Sense::click()).clicked() {
                    let name = compare.name(0, kind);
                    compare.select(1, kind, &name, &visible);
                }
            }
            let rect = Rect::from_min_max(at(10., 154.), at(WIDTH - 10., 178.));
            ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.add_space(3.);
                let text = self.tr("Show all presets (including incompatible)");
                controls::tick(ui, &mut compare.show_all, text);
            });
            if trees.is_empty() {
                ui.allocate_rect(Rect::from_min_size(top, vec2(WIDTH, 248.)), Sense::hover());
                return;
            }
            let rect = Rect::from_min_size(at(10., 198.), vec2(WIDTH - 21., TREE));
            self.difference_tree(ui, rect, compare, &trees);

            let can = self.settings.bundle.as_ref().is_some_and(|b| !compare.modified_elsewhere(b));
            let shown: BTreeSet<_> =
                trees.iter().flat_map(|t| t.lines.iter().map(|l| (t.kind, l.key.clone()))).collect();
            let any = compare.ticked.intersection(&shown).next().is_some();
            let row = Rect::from_min_max(at(10., 698.), at(WIDTH - 10., 732.));
            ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.add_space(3.);
                let text = self.tr("Transfer values from left to right");
                let tip = self.tr("If enabled, this dialog can be used for transfer selected values from left to right preset.");
                controls::tick(ui, &mut compare.transfer, text).tip(tip);
                if !compare.transfer {
                    return;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.;
                    open &= !controls::other(ui, true, self.tr("Cancel")).clicked();
                    let hint = self.tr(
                        "Transfer the selected options from left preset to the right.\nNote: New modified presets will be selected in settings tabs after close this dialog.",
                    );
                    let button = controls::main(ui, any && can, self.tr("Transfer"));
                    copy = button.tip(hint).clicked();
                });
            });
            if compare.transfer && any && !can {
                let text = self.tr("You can only transfer to current active profile because it has been modified.");
                ui.painter().text(at(20., 690.), Align2::LEFT_CENTER, text, bold, look.text);
            }
            ui.allocate_rect(Rect::from_min_size(top, vec2(WIDTH, 740.)), Sense::hover());
        });
        if copy {
            if let Err(e) = self.copy_presets(compare) {
                self.message = e.to_string();
            }
            return false;
        }
        open && !modal.should_close() && !ctx.input(|i| i.key_pressed(Key::Escape))
    }

    /// The list of one side and kind, grouped as `PresetComboBox` groups it; returns a chosen preset.
    fn preset_list(
        &self,
        ui: &mut Ui,
        rect: Rect,
        compare: &Compare,
        (side, kind): (usize, Kind),
        visible: &dyn Fn(&Preset) -> bool,
    ) -> Option<String> {
        let now = compare.name(side, kind);
        let modified = self.settings.bundle.as_ref().and_then(|b| {
            let collection = b.collection(kind);
            collection.selected().ok().filter(|_| collection.current_is_dirty()).map(|p| p.name.clone())
        });
        let shown = |name: &str| match &modified {
            Some(m) if m == name => format!("* {name}"),
            _ => name.to_owned(),
        };
        let mut chosen = None;
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
        child.spacing_mut().interact_size.y = rect.height();
        let combo = ComboBox::from_id_salt(("compare", side, format!("{kind:?}"))).width(rect.width());
        combo.selected_text(shown(&now)).show_ui(&mut child, |ui| {
            let list = compare.listed(side, kind, visible);
            for (system, title) in [(false, "User presets"), (true, "System presets")] {
                let mut group = list.iter().filter(|p| p.1 == system).peekable();
                if group.peek().is_none() {
                    continue;
                }
                ui.weak(self.tr(title));
                for (name, _) in group {
                    if controls::row(ui, *name == now, shown(name)).clicked() {
                        chosen = Some(name.clone());
                    }
                }
            }
        });
        chosen
    }

    fn difference_tree(&mut self, ui: &mut Ui, rect: Rect, compare: &mut Compare, trees: &[Tree]) {
        let look = Look::of(ui);
        let bold = look::bold(ui, look::TEXT);
        let edge = Stroke::new(1., look.line);
        ui.painter().rect_stroke(rect, 0., edge, StrokeKind::Outside);
        // The column of boxes is there while values can be copied.
        let boxes = if compare.transfer { 108. } else { 0. };
        let columns = [rect.left() + boxes + 420., rect.left() + boxes + 600.];
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), 26.));
        if compare.transfer {
            let at = pos2(rect.left() + 54., header.center().y);
            ui.painter().text(at, Align2::CENTER_CENTER, "✔", FontId::proportional(look::TEXT), look.soft);
            ui.painter().vline(rect.left() + boxes, header.y_range(), edge);
        }
        for (x, title) in columns.into_iter().zip(["Left Preset Value", "Right Preset Value"]) {
            ui.painter().vline(x, header.y_range(), edge);
            let at = pos2(x + 8., header.center().y);
            ui.painter().text(at, Align2::LEFT_CENTER, self.tr(title), bold.clone(), look.soft);
        }
        ui.painter().hline(rect.x_range(), header.bottom(), edge);
        let body = Rect::from_min_max(header.left_bottom() + vec2(0., 1.), rect.max);
        let mut child = ui.new_child(UiBuilder::new().max_rect(body));
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        ScrollArea::vertical().id_salt("differences").auto_shrink([false, false]).show(&mut child, |ui| {
            let mut tree = TreePainter { ui, compare, columns, boxes };
            for t in trees {
                self.preset_rows(&mut tree, t);
            }
        });
    }

    fn preset_rows(&mut self, tree: &mut TreePainter, t: &Tree) {
        let keys = |line: &dyn Fn(&Line) -> bool| -> Vec<_> {
            t.lines.iter().filter(|l| line(l)).map(|l| (t.kind, l.key.clone())).collect()
        };
        let preset = format!("{:?}", t.kind);
        let title = self.tr("\"%1%\" vs \"%2%\"").replace("%1%", &t.names[0]).replace("%2%", &t.names[1]);
        let icon = self.icon(match t.kind {
            Kind::Machine => "printer",
            Kind::Filament => "spool",
            Kind::Process => "cog",
        });
        if !tree.head(0, &preset, &title, icon, keys(&|_| true)) {
            return;
        }
        let mut categories: Vec<&str> = vec![];
        for line in &t.lines {
            if !categories.contains(&line.category) {
                categories.push(line.category);
            }
        }
        for category in categories {
            let id = format!("{preset}/{category}");
            let icon = self.icon(gcode_dialog::page_icon(category));
            if !tree.head(1, &id, &self.tr(category), icon, keys(&|l| l.category == category)) {
                continue;
            }
            let mut groups: Vec<&str> = vec![];
            for line in t.lines.iter().filter(|l| l.category == category) {
                if !groups.contains(&line.group) {
                    groups.push(line.group);
                }
            }
            for group in groups {
                let inside = |l: &Line| l.category == category && l.group == group;
                if !tree.head(2, &format!("{id}/{group}"), &self.tr(group), None, keys(&inside)) {
                    continue;
                }
                for line in t.lines.iter().filter(|l| inside(l)) {
                    tree.line(t.kind, line);
                }
            }
        }
    }

    /// `transfer_options`: the right preset is selected and takes the ticked values of the left one.
    pub(crate) fn copy_presets(&mut self, compare: &Compare) -> orca_presets::Result<()> {
        self.settings.profiles.copies.clear();
        for kind in COPY {
            let ticked = compare.ticked.iter().filter(|(k, _)| *k == kind);
            let mut keys: BTreeSet<_> = ticked.map(|(_, key)| key.clone()).collect();
            let Some(left) = selected(&compare.sides[0], kind).map(|p| p.config.clone()) else { continue };
            if keys.is_empty() {
                continue;
            }
            let extruders =
                keys.remove("extruders_count").then(|| left.floats("nozzle_diameter").map_or(1, <[f64]>::len));
            let name = compare.name(1, kind);
            self.settings.profiles.copies.push_back(Copied { kind, name, left, keys, extruders, asked: false });
        }
        self.continue_copies()
    }

    /// Copies what is left to copy, as far as that needs no answer about unsaved changes first.
    pub fn continue_copies(&mut self) -> orca_presets::Result<()> {
        while let Some(mut copy) = self.settings.profiles.copies.pop_front() {
            let there = |app: &Self| {
                let b = app.settings.bundle.as_ref();
                b.and_then(|b| b.collection(copy.kind).selected().ok()).is_some_and(|p| p.name == copy.name)
            };
            if !there(self) && !copy.asked {
                let slot = self.settings.profiles.filament;
                self.choose(Switch { kind: copy.kind, name: copy.name.clone(), slot, physical: None }, false)?;
                if self.settings.profiles.modal.is_some() {
                    copy.asked = true;
                    self.settings.profiles.copies.push_front(copy);
                    return Ok(());
                }
            }
            // A user who kept the old preset gets no values into it.
            if !there(self) {
                continue;
            }
            if let Some(count) = copy.extruders {
                self.set_extruders(count)?;
            }
            let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
            let edited = b.collection_mut(copy.kind).edited.as_mut().ok_or("Unknown preset")?;
            edited.config.apply_only(&copy.left, copy.keys.iter().map(String::as_str), true)?;
            self.refresh_profiles()?;
        }
        Ok(())
    }
}
/// Ticked values on their way into a preset.
pub struct Copied {
    kind: Kind,
    name: String,
    left: DynamicConfig,
    keys: BTreeSet<String>,
    /// The number of extruders the preset gets first.
    extruders: Option<usize>,
    /// Whether a user was asked about unsaved changes for it.
    asked: bool,
}

/// The rows of the tree: a preset, its pages, their groups and settings.
struct TreePainter<'a> {
    ui: &'a mut Ui,
    compare: &'a mut Compare,
    columns: [f32; 2],
    /// The width of the column of boxes.
    boxes: f32,
}

impl TreePainter<'_> {
    /// One box for all the settings below a row.
    fn tick(&mut self, rect: Rect, level: usize, id: &str, keys: &[(Kind, String)]) {
        if self.boxes == 0. {
            return;
        }
        let on = keys.iter().filter(|k| self.compare.ticked.contains(k)).count();
        let mut state = (on == keys.len()).then_some(true).or((on == 0).then_some(false));
        let x = rect.left() + [64., 73., 82., 91.][level];
        let place = Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(18.));
        let mut child = self.ui.new_child(UiBuilder::new().max_rect(place).id_salt(("box", id)));
        if look::check_all(&mut child, &mut state).changed() {
            for key in keys {
                if state == Some(true) {
                    self.compare.ticked.insert(key.clone());
                } else {
                    self.compare.ticked.remove(key);
                }
            }
        }
    }

    /// A row that opens and closes; says whether it is open.
    fn head(&mut self, level: usize, id: &str, text: &str, icon: Option<Image<'_>>, keys: Vec<(Kind, String)>) -> bool {
        let look = Look::of(self.ui);
        let bold = look::bold(self.ui, look::TEXT);
        let (rect, _) = self.ui.allocate_exact_size(vec2(self.ui.available_width(), ROW), Sense::hover());
        let y = rect.center().y;
        let mut open = !self.compare.closed.contains(id);
        let at = pos2(rect.left() + 11. + 18. * level as f32, y);
        let arrow = self.ui.interact(
            Rect::from_center_size(at, Vec2::splat(16.)),
            self.ui.id().with(("open", id)),
            Sense::click(),
        );
        if arrow.clicked() {
            open = !open;
            if open {
                self.compare.closed.remove(id);
            } else {
                self.compare.closed.insert(id.into());
            }
        }
        if open {
            look::chevron(self.ui.painter(), at, look.text);
        } else {
            let points = [vec2(-2., -4.), vec2(1.5, 0.), vec2(-2., 4.)].map(|v| at + v).to_vec();
            self.ui.painter().add(Shape::line(points, Stroke::new(1.2, look.text)));
        }
        self.tick(rect, level, id, &keys);
        // With boxes all names start at one place.
        let indent = if self.boxes > 0. { self.boxes + 10. } else { [28., 46., 67.][level] };
        match icon {
            Some(icon) => {
                icon.paint_at(self.ui, Rect::from_center_size(pos2(rect.left() + indent, y), Vec2::splat(16.)))
            }
            None => look::chevron(self.ui.painter(), pos2(rect.left() + indent, y - 2.), look::TEAL),
        }
        let name = pos2(rect.left() + indent + 12. - if level == 2 { 4. } else { 0. }, y);
        let clip = Rect::from_min_max(rect.min, pos2(self.columns[0], rect.bottom()));
        let painter = self.ui.painter().with_clip_rect(clip.intersect(self.ui.clip_rect()));
        painter.text(name, Align2::LEFT_CENTER, text, bold, look.text);
        open
    }

    fn line(&mut self, kind: Kind, line: &Line) {
        let look = Look::of(self.ui);
        let font = FontId::proportional(look::TEXT);
        let (rect, _) = self.ui.allocate_exact_size(vec2(self.ui.available_width(), ROW), Sense::hover());
        let y = rect.center().y;
        self.tick(rect, 3, &line.key, &[(kind, line.key.clone())]);
        let name = if self.boxes > 0. { self.boxes + 21. } else { 93. };
        let right = [self.columns[0], self.columns[1], rect.right()];
        let cells = [(rect.left() + name, line.label.as_str(), look.text)];
        let values = [(right[0] + 5., line.values[0].as_str(), look.text), (right[1] + 5., &line.values[1], ORANGE)];
        for ((x, text, ink), end) in cells.into_iter().chain(values).zip(right) {
            let mut job = text::LayoutJob::simple_singleline(text.replace(['\n', '\r'], " "), font.clone(), ink);
            job.wrap = text::TextWrapping::truncate_at_width(end - x - 4.);
            let galley = self.ui.painter().layout_job(job);
            let size = galley.size();
            self.ui.painter().galley(pos2(x, y - size.y / 2.), galley, ink);
            if text.len() > 20 {
                let place = Rect::from_min_max(pos2(x, rect.top()), pos2(end, rect.bottom()));
                let short: String = text.chars().take(500).collect();
                self.ui.interact(place, self.ui.id().with(("full", &line.key, x as i32)), Sense::hover()).tip(short);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::Value;

    #[test]
    fn only_settings_of_the_tab_pages_differ() {
        let cat = Language::load(tempfile::tempdir().unwrap().path(), "en").unwrap();
        let left = Kind::Process.defaults();
        let mut right = left.clone();
        right.set("layer_height", Value::Float(0.12)).unwrap();
        right.set("print_settings_id", Value::String("other".into())).unwrap();
        let found = lines(Kind::Process, &left, &right, &cat);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].values, ["0.2", "0.12"]);
        assert_eq!((found[0].category, found[0].group), ("Quality", "Layer height"));
        assert!(lines(Kind::Process, &left, &left, &cat).is_empty());
    }

    #[test]
    fn a_modified_preset_takes_values_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::preset_dialogs::tests::test_app(dir.path()).unwrap();
        let mut compare =
            Compare::ticked(app.settings.bundle.as_ref().unwrap(), Kind::Process, "High strength", "wall_loops");
        app.copy_presets(&compare).unwrap();
        let b = app.settings.bundle.as_ref().unwrap();
        assert!(!compare.modified_elsewhere(b));
        compare.select(1, Kind::Process, "High strength", &|_| true);
        assert!(compare.modified_elsewhere(b));
    }

    /// Three printers, of which "Printer" is selected and "Third" has a height of its own.
    fn printers(app: &mut crate::App) -> Compare {
        let b = app.settings.bundle.as_mut().unwrap();
        for name in ["Other", "Third"] {
            let mut printer = b.printers.selected().unwrap().clone();
            printer.name = name.into();
            printer.config.insert("printable_height", Value::Float(if name == "Third" { 321. } else { 100. }));
            b.printers.presets.insert(name.into(), printer);
        }
        let mut compare = Compare::ticked(b, Kind::Machine, "Third", "printable_height");
        compare.select(1, Kind::Machine, "Other", &|_| true);
        compare.ticked.insert((Kind::Machine, "printable_height".into()));
        compare
    }

    #[test]
    fn values_wait_for_the_answer_about_unsaved_changes() {
        for (answer, name, height) in [("Cancel", "Printer", 100.), ("Discard", "Other", 321.)] {
            let dir = tempfile::tempdir().unwrap();
            let mut app = crate::preset_dialogs::tests::test_app(dir.path()).unwrap();
            let compare = printers(&mut app);
            let b = app.settings.bundle.as_mut().unwrap();
            b.printers.edited.as_mut().unwrap().config.insert("printable_height", Value::Float(100.));
            let printer = b.printers.edited.clone().unwrap();
            b.printers.presets.insert(printer.name.clone(), printer);
            b.prints.edited.as_mut().unwrap().config.insert("wall_loops", Value::Int(9));
            app.copy_presets(&compare).unwrap();
            let selected = |app: &crate::App| {
                let printer = app.settings.bundle.as_ref().unwrap().printers.edited.clone().unwrap();
                (printer.name, printer.config.float("printable_height"))
            };
            assert_eq!(selected(&app), ("Printer".into(), Some(100.)), "nothing changes before the answer");
            let dialog = app.settings.profiles.modal.take().expect("a question about the process");
            app.answer_profile(dialog, answer).unwrap();
            app.continue_copies().unwrap();
            assert_eq!(selected(&app), (name.into(), Some(height)));
            assert!(app.settings.profiles.copies.is_empty());
        }
    }

    #[test]
    fn a_copied_extruder_count_resizes_the_whole_printer() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::preset_dialogs::tests::test_app(dir.path()).unwrap();
        printers(&mut app);
        let b = app.settings.bundle.as_mut().unwrap();
        let third = &mut b.printers.presets.get_mut("Third").unwrap().config;
        third.set_num_extruders(2).unwrap();
        third.insert("nozzle_diameter", Value::Floats(vec![0.6, 0.6]));
        // Each extruder of this printer has a filament of its own.
        for config in [
            &mut b.printers.edited.as_mut().unwrap().config,
            &mut b.printers.presets.get_mut("Printer").unwrap().config,
        ] {
            config.insert("single_extruder_multi_material", Value::Bool(false));
        }
        let own = b.printers.selected().unwrap().config.floats("nozzle_diameter").unwrap()[0];
        let mut compare = Compare::ticked(b, Kind::Machine, "Third", "extruders_count");
        compare.select(1, Kind::Machine, "Printer", &|_| true);
        compare.ticked = [(Kind::Machine, "extruders_count".to_owned())].into();
        app.copy_presets(&compare).unwrap();
        let b = app.settings.bundle.as_ref().unwrap();
        let config = &b.printers.edited.as_ref().unwrap().config;
        assert_eq!(config.floats("nozzle_diameter"), Some(&[own, own][..]));
        for key in ["retraction_length", "extruder_offset", "min_layer_height"] {
            assert_eq!(config.get(key).unwrap().len(), Some(2), "{key}");
        }
        assert_eq!(b.filament_names.len(), 2);
    }
}
