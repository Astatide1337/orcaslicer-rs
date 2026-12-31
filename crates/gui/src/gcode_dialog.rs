//! Placeholder browser from EditGCodeDialog.cpp and the PrintConfig.cpp definitions.
use crate::controls::Tip;
use crate::look::{self, Look};
use eframe::egui::{self, *};
use egui::collapsing_header::CollapsingState;
use egui::text::{CCursor, CCursorRange, LayoutJob};
use orca_config::DynamicConfig;
use orca_config::defs::PRINT_CONFIG;
use orca_config::option::OptionType;
use orca_i18n::Language;
use orca_presets::Kind;
use std::collections::{BTreeSet, HashMap};

const SINGLE: &str = "custom-gcode_single";
const VECTOR: &str = "custom-gcode_vector";
/// The picture of a settings page.
pub fn page_icon(title: &str) -> &'static str {
    ICONS.iter().find(|(name, _)| *name == title).map_or("custom-gcode_gcode", |(_, icon)| icon)
}

/// Icons of the groups and of the setting pages (Tab.cpp).
const ICONS: &[(&str, &str)] = &[
    ("[Global] Slicing State", "custom-gcode_slicing-state_global"),
    ("Read Only", "lock_closed"),
    ("Read Write", "lock_open"),
    ("Slicing State", "custom-gcode_slicing-state"),
    ("Print Statistics", "custom-gcode_stats"),
    ("Objects Info", "custom-gcode_object-info"),
    ("Dimensions", "custom-gcode_measure"),
    ("Temperatures", "custom-gcode_temperature"),
    ("Timestamps", "custom-gcode_time"),
    ("Presets", "cog"),
    ("Print settings", "process"),
    ("Filament settings", "filament"),
    ("Printer settings", "printer"),
    ("Quality", "custom-gcode_quality"),
    ("Strength", "custom-gcode_strength"),
    ("Speed", "custom-gcode_speed"),
    ("Support", "custom-gcode_support"),
    ("Multimaterial", "custom-gcode_multi_material"),
    ("Others", "custom-gcode_other"),
    ("Setting Overrides", "custom-gcode_setting_override"),
    ("Filament", "custom-gcode_filament"),
    ("Cooling", "custom-gcode_cooling_fan"),
    ("Advanced", "custom-gcode_advanced"),
    ("Dependencies", "advanced"),
    ("Notes", "custom-gcode_note"),
    ("Basic information", "custom-gcode_object-info"),
    ("Machine G-code", "custom-gcode_gcode"),
    ("Motion ability", "custom-gcode_motion"),
    ("Extruder", "custom-gcode_extruder"),
];
pub type Icons = HashMap<String, ImageSource<'static>>;

pub fn icon_names() -> impl Iterator<Item = &'static str> {
    [SINGLE, VECTOR, "custom-gcode_gcode", "add_copies"].into_iter().chain(ICONS.iter().map(|(_, icon)| *icon))
}

fn image(ui: &mut Ui, icons: &Icons, name: &str) {
    if let Some(source) = icons.get(name) {
        ui.add(Image::new(source.clone()).fit_to_exact_size(Vec2::splat(14.)));
    }
}

/// A placeholder with the definition that describes it.
#[derive(Clone, PartialEq)]
struct Entry {
    key: String,
    vector: bool,
    group: String,
}

impl Entry {
    fn name(&self) -> String {
        if self.vector { format!("{}[]", self.key) } else { self.key.clone() }
    }

    /// `EditGCodeDialog::selection_changed`: the heading and the explanation.
    fn describe(&self, cat: &Language) -> (String, String) {
        // A placeholder explains a setting of the same name unless it was picked among the presets.
        let own = rows().find(|row| row[1] == self.key);
        let setting = PRINT_CONFIG.get(&self.key);
        if let Some(def) = setting.filter(|_| own.is_none() || self.group.starts_with("Presets")) {
            let vector = def.option_type.is_vector();
            let kind = if vector { def.option_type.scalar() } else { Some(def.option_type) };
            let kind = match kind {
                Some(OptionType::None) => "none",
                Some(OptionType::Float) => "float",
                Some(OptionType::Int) => "integer",
                Some(OptionType::String) => "string",
                Some(OptionType::Percent) => "percent",
                Some(OptionType::FloatOrPercent) => "float or percent",
                Some(OptionType::Point) => "point",
                Some(OptionType::Bool) => "bool",
                Some(OptionType::Enum) => "enum",
                _ => "undef",
            };
            let title = match (def.full_label, def.label) {
                ("", "") => self.key.clone(),
                ("", label) | (label, "") => cat.tr(label).to_owned(),
                (full, label) => format!("{} > {}", cat.tr(full), cat.tr(label)),
            };
            let tooltip = if def.tooltip.is_empty() { "" } else { cat.tr(def.tooltip) };
            return (format!("{title}\n({kind}{})", if vector { "[]" } else { "" }), tooltip.to_owned());
        }
        let Some([_, _, kind, label, tooltip]) = own else { return ("Undef optptr".into(), String::new()) };
        let title = if label.is_empty() { &self.key } else { cat.tr(label) };
        // An empty message id is the header of a catalog.
        let tooltip = tooltip.replace("\\n", "\n");
        let tooltip = if tooltip.is_empty() { tooltip } else { cat.tr(&tooltip).to_owned() };
        (format!("{title}\n({kind})"), tooltip)
    }
}

/// Group, name, type, label and tooltip printed by oracle/gui/placeholders.cpp.
fn rows() -> impl Iterator<Item = [&'static str; 5]> {
    include_str!("placeholders.tsv").lines().filter_map(|line| {
        let mut fields = line.split('\t');
        Some([fields.next()?, fields.next()?, fields.next()?, fields.next()?, fields.next()?])
    })
}

#[derive(Default)]
struct Group {
    groups: Vec<(String, Group)>,
    entries: Vec<Entry>,
}

impl Group {
    fn at(&mut self, path: &str) -> &mut Group {
        if path.is_empty() {
            return self;
        }
        let (title, rest) = path.split_once('/').unwrap_or((path, ""));
        let index = self.groups.iter().position(|(name, _)| name == title).unwrap_or_else(|| {
            self.groups.push((title.into(), Group::default()));
            self.groups.len() - 1
        });
        self.groups[index].1.at(rest)
    }

    fn add(&mut self, path: &str, key: &str, vector: bool) {
        self.at(path).entries.push(Entry { key: key.into(), vector, group: path.into() });
    }

    fn matches(&self, query: &str) -> bool {
        self.entries.iter().any(|e| e.name().contains(query)) || self.groups.iter().any(|(_, g)| g.matches(query))
    }

    fn show(&self, ui: &mut Ui, view: &View, selected: &mut Option<Entry>, insert: &mut bool) {
        for (title, group) in &self.groups {
            // Settings pages without settings of this printer stay in the list until something is searched.
            if !view.query.is_empty() && !group.matches(view.query) {
                continue;
            }
            // Every search opens all groups; ending it brings back what was open before.
            let id = ui.id().with((title, view.query));
            let hook = title.strip_prefix("Specific for ");
            let open = !view.query.is_empty() || hook.is_some();
            let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, open);
            let header = ui.horizontal(|ui| {
                ui.set_min_height(25.);
                let toggled = chevron(ui, state.openness(ui.ctx()) > 0.5);
                image(ui, view.icons, page_icon(title));
                let title = match hook {
                    Some(hook) => view.cat.tr("Specific for %1%").replace("%1%", hook),
                    None => view.cat.tr(title).to_owned(),
                };
                let title = RichText::new(title).font(look::bold(ui, look::TEXT));
                toggled | ui.add(Label::new(title).selectable(false).sense(Sense::click())).clicked()
            });
            if header.inner {
                state.toggle(ui);
            }
            state.show_body_indented(&header.response, ui, |ui| group.show(ui, view, selected, insert));
        }
        for entry in &self.entries {
            let name = entry.name();
            let Some(at) = name.find(view.query) else { continue };
            ui.horizontal(|ui| {
                image(ui, view.icons, if entry.vector { VECTOR } else { SINGLE });
                ui.set_min_height(25.);
                let font = FontId::monospace(CODE);
                let marked = selected.as_ref() == Some(entry);
                let color = if marked { Color32::WHITE } else { ui.visuals().text_color() };
                let plain = TextFormat::simple(font.clone(), color);
                let mut found = TextFormat::simple(font, Color32::WHITE);
                found.background = Color32::from_rgb(0, 150, 136);
                let mut job = LayoutJob::default();
                let end = at + view.query.len();
                for (text, format) in [(&name[..at], &plain), (&name[at..end], &found), (&name[end..], &plain)] {
                    if !text.is_empty() {
                        job.append(text, 0., format.clone());
                    }
                }
                let row = ui.selectable_label(marked, job);
                if row.clicked() {
                    *selected = Some(entry.clone());
                }
                *insert |= row.double_clicked();
            });
        }
    }
}

/// `code_font`, and how far its lines are apart.
const CODE: f32 = 15.;
const LINE: f32 = 21.;

/// The arrow of a tree row of the platform.
fn chevron(ui: &mut Ui, open: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(14., 25.), Sense::click());
    let c = rect.center();
    let points = if open {
        [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
    } else {
        [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
    };
    let stroke = Stroke::new(1.5, Look::of(ui).text);
    ui.painter().line(points.map(|v| c + v).to_vec(), stroke);
    r.clicked()
}

struct View<'a> {
    query: &'a str,
    cat: &'a Language,
    icons: &'a Icons,
}

fn placeholders(key: &str, config: &DynamicConfig) -> Group {
    let mut root = Group::default();
    let mut extra = Vec::new();
    for [group, name, kind, ..] in rows() {
        let vector = kind.ends_with("[]");
        match group.strip_prefix('@') {
            Some(setting) if setting == key => root.add(&format!("Specific for {key}"), name, vector),
            Some(_) => {}
            None if group == "Presets" => extra.push((name, vector)),
            None => root.add(group, name, vector),
        }
    }
    for (kind, title, tab) in [
        (Kind::Process, "Print settings", "Process"),
        (Kind::Filament, "Filament settings", "Filament"),
        (Kind::Machine, "Printer settings", "Printer"),
    ] {
        let mut keys: BTreeSet<_> = kind.keys().collect();
        let mut pages: Vec<(&str, BTreeSet<&str>)> = Vec::new();
        for (page, _, setting) in crate::settings::fields(tab) {
            if let Some((_, names)) = pages.iter_mut().find(|(title, _)| *title == page) {
                names.insert(setting);
            } else {
                pages.push((page, [setting].into()));
            }
        }
        let path = format!("Presets/{title}");
        for (page, settings) in pages {
            let path = format!("{path}/{page}");
            root.at(&path);
            for key in settings {
                if let Some(option) = config.get(key) {
                    keys.remove(key);
                    root.add(&path, key, option.len().is_some());
                }
            }
        }
        for key in keys {
            if let Some(option) = config.get(key) {
                root.add(&path, key, option.len().is_some());
            }
        }
    }
    for (name, vector) in extra {
        root.add("Presets", name, vector);
    }
    root
}

fn insert(text: &mut String, cursor: CCursorRange, name: &str) -> CCursorRange {
    let chars = text.chars();
    let len = chars.clone().count();
    let offset = |index| chars.clone().take(index).map(char::len_utf8).sum::<usize>();
    let [start, end] = cursor.sorted_cursors().map(|c| c.index.min(len));
    let separator = if cursor.primary.index == len { "\n" } else { "" };
    let bytes = offset(start)..offset(end);
    text.replace_range(bytes, &format!("{separator}{name}"));
    let end = start + separator.len() + name.chars().count();
    let end = if name.ends_with("[]") { end - 1 } else { end };
    CCursorRange::one(CCursor::new(end))
}

pub struct CodeEditor {
    pub text: String,
    pub placeholder_key: Option<&'static str>,
    tree: Group,
    query: String,
    selected: Option<Entry>,
    cursor: Option<CCursorRange>,
}

impl CodeEditor {
    pub fn new(text: String, key: &'static str, config: &DynamicConfig) -> Self {
        // IMEXModesCtrl edits one template, but commits the full vector through Change.
        let placeholder_key = match key {
            "imex_mode_gcodes" => Some("imex_mode_gcode"),
            key if key.ends_with("_gcode") => Some(key),
            _ => None,
        };
        let tree = placeholder_key.map(|name| placeholders(name, config)).unwrap_or_default();
        Self { text, placeholder_key, tree, query: String::new(), selected: None, cursor: None }
    }

    pub fn show(&mut self, ui: &mut Ui, cat: &Language, icons: &Icons) {
        let mut add = false;
        let editor_id = ui.id().with("gcode text");
        let look = Look::of(ui);
        let screen = ui.ctx().content_rect().size();
        let size = vec2((screen.x - 30.).min(1170.), (screen.y - 100.).min(546.));
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        let place = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(all.min + vec2(x, y), vec2(w, h));
        let font = FontId::proportional(look::TEXT);
        let title = format!("{}:", cat.tr("Built-in placeholders (Double click item to add to G-code)"));
        ui.painter().text(all.min + vec2(0., 9.), Align2::LEFT_CENTER, title, font, look.text);

        let search = place(10., 38., 232., 33.);
        let id = ui.id().with("placeholder search");
        // `wxSearchCtrl` takes the cursor when the dialog opens.
        if ui.memory(|m| m.focused().is_none()) && self.cursor.is_none() {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let focus = ui.memory(|m| m.has_focus(id));
        let edge = if focus { Color32::from_rgb(53, 132, 228) } else { look.line };
        ui.painter().rect_stroke(search, 3., Stroke::new(if focus { 2. } else { 1. }, edge), StrokeKind::Inside);
        let glass = search.left_center() + vec2(15., -1.);
        ui.painter().circle_stroke(glass, 5., Stroke::new(1.5, look.text));
        ui.painter().line_segment([glass + vec2(3.5, 3.5), glass + vec2(7., 7.)], Stroke::new(2., look.text));
        let hint = if focus { "" } else { cat.tr("Search G-code placeholders") };
        let input = TextEdit::singleline(&mut self.query).id(id).frame(false).hint_text(hint);
        ui.put(search.with_min_x(search.min.x + 30.).shrink(3.), input.vertical_align(Align::Center));

        let list = place(10., 92., 232., size.y - 158.);
        ui.painter().rect_stroke(list, 0., Stroke::new(1., look.line), StrokeKind::Inside);
        let query = self.query.to_lowercase();
        let mut child = ui.new_child(UiBuilder::new().max_rect(list.shrink(3.)));
        let area = ScrollArea::both().id_salt("placeholder-list").auto_shrink([false, false]);
        area.show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            let view = View { query: &query, cat, icons };
            self.tree.show(ui, &view, &mut self.selected, &mut add);
        });

        let button = Rect::from_center_size(all.min + vec2(274., 258.), Vec2::splat(24.));
        let sense = if self.selected.is_some() { Sense::click() } else { Sense::hover() };
        let r = ui.interact(button, ui.id().with("add placeholder"), sense);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, self.selected.is_some(), cat.tr("Add")));
        if let Some(source) = icons.get("add_copies") {
            Image::new(source.clone()).paint_at(ui, Rect::from_center_size(button.center(), Vec2::splat(16.)));
        }
        add |= r.tip(cat.tr("Add selected placeholder to G-code")).clicked();

        let frame = Rect::from_min_max(all.min + vec2(298., 28.), all.min + vec2(size.x, size.y - 57.));
        ui.painter().rect_stroke(frame, 0., Stroke::new(1., look.line), StrokeKind::Inside);
        let inner = frame.shrink(2.);
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
        let area = ScrollArea::vertical().id_salt("template-text").auto_shrink([false, false]);
        area.max_height(inner.height()).show(&mut child, |ui| {
            let mut layouter = |ui: &Ui, text: &dyn TextBuffer, wrap: f32| {
                let mut job = LayoutJob::simple(text.as_str().into(), FontId::monospace(CODE), look.text, wrap);
                job.sections.iter_mut().for_each(|s| s.format.line_height = Some(LINE));
                ui.fonts_mut(|f| f.layout_job(job))
            };
            let editor = TextEdit::multiline(&mut self.text)
                .id(editor_id)
                .layouter(&mut layouter)
                .frame(false)
                .margin(Margin::ZERO)
                .desired_width(inner.width())
                .min_size(inner.size())
                .show(ui);
            if let Some(range) = editor.cursor_range {
                self.cursor = Some(range);
            }
        });

        let explanation = Rect::from_min_max(all.min + vec2(0., size.y - 47.), all.max);
        let mut child = ui.new_child(UiBuilder::new().max_rect(explanation));
        ScrollArea::vertical().id_salt("explanation").auto_shrink([false, false]).show(&mut child, |ui| {
            let bold = look::bold(ui, look::TEXT);
            match &self.selected {
                Some(entry) => {
                    let (title, text) = entry.describe(cat);
                    ui.label(RichText::new(title).font(bold));
                    ui.label(text);
                }
                None => {
                    ui.label(RichText::new(cat.tr("Select placeholder")).font(bold));
                }
            }
        });
        // The controls put above took the cursor back.
        ui.advance_cursor_after_rect(all);
        if let Some(entry) = self.selected.as_ref().filter(|_| add) {
            let cursor = self.cursor.unwrap_or_else(|| CCursorRange::one(CCursor::new(self.text.chars().count())));
            let next = insert(&mut self.text, cursor, &entry.name());
            let mut state = TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
            state.cursor.set_char_range(Some(next));
            state.store(ui.ctx(), editor_id);
            self.cursor = Some(next);
            ui.memory_mut(|memory| memory.request_focus(editor_id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specific_names_are_scoped_and_searchable() {
        let empty = DynamicConfig::default();
        assert!(placeholders("layer_change_gcode", &empty).matches("curr_accumulated_mass"));
        assert!(!placeholders("machine_start_gcode", &empty).matches("curr_accumulated_mass"));
        assert!(placeholders("machine_start_gcode", &empty).matches("initial_extruder"));
    }

    #[test]
    fn imex_browser_edits_only_the_selected_mode() {
        use orca_config::Value;
        let mut app = crate::App::new(std::path::Path::new("."));
        let c = &mut app.editor.scene.config;
        for (key, items) in [
            ("imex_mode_names", ["primary", "copy"]),
            ("imex_mode_active_tools", ["0:P", "0:P,1:C"]),
            ("imex_mode_gcodes", ["DEFAULT", "MODE "]),
        ] {
            c.insert(key, Value::Strings(items.map(String::from).to_vec()));
        }
        app.change_modes(crate::modes_editor::Action::Code(1));
        let (change, mut editor) = app.settings.code.take().unwrap();
        assert_eq!(editor.text, "MODE ");
        assert_eq!(editor.placeholder_key, Some("imex_mode_gcode"));
        assert!(editor.tree.matches("imex_mode_index"));
        assert!(!editor.tree.matches("curr_accumulated_mass"));
        insert(&mut editor.text, CCursorRange::one(CCursor::new(5)), "imex_mode_index");
        app.apply_field(change, crate::widgets::Edit::Text(editor.text));
        assert!(app.message.is_empty(), "{}", app.message);
        assert_eq!(app.editor.scene.config.strings("imex_mode_gcodes").unwrap(), ["DEFAULT", "MODE \nimex_mode_index"]);
    }

    #[test]
    fn insertion_uses_character_indices_and_positions_vector_cursor() {
        let mut code = String::from("é!");
        let range = insert(&mut code, CCursorRange::one(CCursor::new(1)), "position[]");
        assert_eq!(code, "éposition[]!");
        assert_eq!(range.primary.index, 10);
        let end = CCursorRange::one(CCursor::new(code.chars().count()));
        insert(&mut code, end, "layer_z");
        assert_eq!(code, "éposition[]!\nlayer_z");
    }

    #[test]
    fn the_search_takes_the_cursor_when_the_dialog_opens() {
        let cat = Language::load(std::path::Path::new("."), "en").unwrap();
        let mut editor = CodeEditor::new(String::new(), "machine_start_gcode", &DynamicConfig::default());
        let ctx = Context::default();
        let mut frame = |events| {
            let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| {
                CentralPanel::default().show(ctx, |ui| editor.show(ui, &cat, &Icons::new()));
            });
            editor.query.clone()
        };
        frame(vec![]);
        assert_eq!(frame(vec![Event::Text("layer".into())]), "layer");
    }

    #[test]
    fn descriptions_follow_the_group() {
        let cat = Language::load(std::path::Path::new("."), "en").unwrap();
        let entry = |key: &str, group: &str| Entry { key: key.into(), vector: false, group: group.into() };
        assert!(entry("printable_area", "Presets/Printer settings").describe(&cat).1.is_empty());
        // The slicing state shadows the setting of the same name outside of the presets.
        let (title, text) = entry("curr_bed_type", "Slicing State").describe(&cat);
        assert_eq!(title, "Current bed type\n(string)");
        assert!(text.starts_with("Name of the currently selected bed plate type"));
        assert_eq!(entry("curr_bed_type", "Presets/Print settings").describe(&cat).0, "Bed type\n(enum)");
        assert_eq!(
            entry("cool_plate_temp", "Presets/Filament settings/Filament").describe(&cat).0,
            "Bed temperature > Other layers\n(integer[])"
        );
        assert!(entry("extrusion_role", "Specific for x").describe(&cat).1.contains("\nPossible values:\n["));
        assert_eq!(rows().count(), include_str!("placeholders.tsv").lines().count());
    }
}
