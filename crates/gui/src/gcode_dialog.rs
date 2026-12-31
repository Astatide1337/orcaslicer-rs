//! Placeholder browser from EditGCodeDialog.cpp and the PrintConfig.cpp definitions.
use crate::controls::Tip;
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
    [SINGLE, VECTOR, "custom-gcode_gcode"].into_iter().chain(ICONS.iter().map(|(_, icon)| *icon))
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
            let state = CollapsingState::load_with_default_open(ui.ctx(), id, open);
            let (_, header, _) = state
                .show_header(ui, |ui| {
                    let icon = page_icon(title);
                    image(ui, view.icons, icon);
                    let title = match hook {
                        Some(hook) => view.cat.tr("Specific for %1%").replace("%1%", hook),
                        None => view.cat.tr(title).to_owned(),
                    };
                    ui.add(Label::new(RichText::new(title).strong()).selectable(false).sense(Sense::click())).clicked()
                })
                .body(|ui| group.show(ui, view, selected, insert));
            if header.inner {
                let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, open);
                state.toggle(ui);
                state.store(ui.ctx());
            }
        }
        for entry in &self.entries {
            let name = entry.name();
            let Some(at) = name.find(view.query) else { continue };
            ui.horizontal(|ui| {
                image(ui, view.icons, if entry.vector { VECTOR } else { SINGLE });
                let font = TextStyle::Monospace.resolve(ui.style());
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
        ui.label(format!("{}:", cat.tr("Built-in placeholders (Double click item to add to G-code)")));
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(300.);
                ui.add(TextEdit::singleline(&mut self.query).hint_text(cat.tr("Search G-code placeholders")));
                let query = self.query.to_lowercase();
                ScrollArea::both().id_salt("placeholder-list").max_height(260.).auto_shrink([false, false]).show(
                    ui,
                    |ui| {
                        let view = View { query: &query, cat, icons };
                        self.tree.show(ui, &view, &mut self.selected, &mut add);
                    },
                );
                let button = Button::new(cat.tr("Add"));
                add |= ui
                    .add_enabled(self.selected.is_some(), button)
                    .tip(cat.tr("Add selected placeholder to G-code"))
                    .clicked();
            });
            ui.vertical(|ui| {
                ScrollArea::vertical().id_salt("template-text").max_height(310.).show(ui, |ui| {
                    let editor = TextEdit::multiline(&mut self.text)
                        .id(editor_id)
                        .code_editor()
                        .desired_width(480.)
                        .desired_rows(16)
                        .show(ui);
                    if let Some(range) = editor.cursor_range {
                        self.cursor = Some(range);
                    }
                });
            });
        });
        // The space for the explanation is constant so that the list stays under the pointer of a double click.
        ui.allocate_ui(vec2(790., 110.), |ui| {
            ui.set_min_height(110.);
            ScrollArea::vertical().id_salt("explanation").show(ui, |ui| match &self.selected {
                Some(entry) => {
                    let (title, text) = entry.describe(cat);
                    ui.strong(title);
                    ui.label(text);
                }
                None => {
                    ui.strong(cat.tr("Select placeholder"));
                }
            });
        });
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
