//! Placeholder browser from EditGCodeDialog.cpp and the PrintConfig.cpp definitions.
use eframe::egui::{self, *};
use egui::text::{CCursor, CCursorRange};
use orca_config::DynamicConfig;
use orca_presets::Kind;

#[derive(Default)]
struct Group {
    groups: Vec<(String, Group)>,
    names: Vec<String>,
}

impl Group {
    fn add(&mut self, path: &str, name: String) {
        if path.is_empty() {
            self.names.push(name);
            return;
        }
        let (title, rest) = path.split_once('/').unwrap_or((path, ""));
        let index = self.groups.iter().position(|(name, _)| name == title).unwrap_or_else(|| {
            self.groups.push((title.into(), Group::default()));
            self.groups.len() - 1
        });
        self.groups[index].1.add(rest, name);
    }

    fn matches(&self, query: &str) -> bool {
        self.names.iter().any(|name| name.contains(query)) || self.groups.iter().any(|(_, g)| g.matches(query))
    }

    fn show(&self, ui: &mut Ui, query: &str, selected: &mut String, insert: &mut bool) {
        for (title, group) in &self.groups {
            if group.matches(query) {
                CollapsingHeader::new(title)
                    .id_salt((title, !query.is_empty()))
                    .default_open(!query.is_empty() || title.starts_with("Specific for "))
                    .show(ui, |ui| group.show(ui, query, selected, insert));
            }
        }
        for name in self.names.iter().filter(|name| name.contains(query)) {
            let row = ui.selectable_label(selected == name, name);
            if row.clicked() {
                selected.clone_from(name);
            }
            *insert |= row.double_clicked();
        }
    }
}

fn placeholders(key: &str, config: &DynamicConfig) -> Group {
    let mut root = Group::default();
    let mut extra = Vec::new();
    for (group, name) in include_str!("placeholders.tsv").lines().filter_map(|s| s.split_once('\t')) {
        match group.strip_prefix('@') {
            Some(setting) if setting == key => root.add(&format!("Specific for {key}"), name.into()),
            Some(_) => {}
            None if group == "Presets" => extra.push(name),
            None => root.add(group, name.into()),
        }
    }
    for (kind, title, tab) in [
        (Kind::Process, "Print settings", "Process"),
        (Kind::Filament, "Filament settings", "Filament"),
        (Kind::Machine, "Printer settings", "Printer"),
    ] {
        let mut keys: std::collections::BTreeSet<_> = kind.keys().collect();
        let mut pages: Vec<(&str, std::collections::BTreeSet<&str>)> = Vec::new();
        for (page, _, setting) in crate::settings::fields(tab) {
            if let Some((_, names)) = pages.iter_mut().find(|(title, _)| *title == page) {
                names.insert(setting);
            } else {
                pages.push((page, [setting].into()));
            }
        }
        let name = |key| {
            let option = config.get(key)?;
            Some(if option.len().is_some() { format!("{key}[]") } else { key.to_owned() })
        };
        for (page, settings) in pages {
            for key in settings {
                if let Some(name) = name(key) {
                    keys.remove(key);
                    root.add(&format!("Presets/{title}/{page}"), name);
                }
            }
        }
        for name in keys.into_iter().filter_map(name) {
            root.add(&format!("Presets/{title}"), name);
        }
    }
    for name in extra {
        root.add("Presets", name.into());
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
    tree: Group,
    query: String,
    selected: String,
    cursor: Option<CCursorRange>,
}

impl CodeEditor {
    pub fn new(text: String, key: &str, config: &DynamicConfig) -> Self {
        let tree = if key.ends_with("_gcode") { placeholders(key, config) } else { Group::default() };
        Self { text, tree, query: String::new(), selected: String::new(), cursor: None }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let mut add = false;
        let editor_id = ui.id().with("gcode text");
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(240.);
                ui.add(TextEdit::singleline(&mut self.query).hint_text("Search G-code placeholders"));
                let query = self.query.to_lowercase();
                ScrollArea::vertical().max_height(260.).auto_shrink([false, false]).show(ui, |ui| {
                    self.tree.show(ui, &query, &mut self.selected, &mut add);
                });
                add |= ui.add_enabled(!self.selected.is_empty(), Button::new("Insert placeholder")).clicked();
            });
            ui.vertical(|ui| {
                ScrollArea::vertical().max_height(310.).show(ui, |ui| {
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
        if add && !self.selected.is_empty() {
            let cursor = self.cursor.unwrap_or_else(|| CCursorRange::one(CCursor::new(self.text.chars().count())));
            let next = insert(&mut self.text, cursor, &self.selected);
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
    fn insertion_uses_character_indices_and_positions_vector_cursor() {
        let mut code = String::from("é!");
        let range = insert(&mut code, CCursorRange::one(CCursor::new(1)), "position[]");
        assert_eq!(code, "éposition[]!");
        assert_eq!(range.primary.index, 10);
        let end = CCursorRange::one(CCursor::new(code.chars().count()));
        insert(&mut code, end, "layer_z");
        assert_eq!(code, "éposition[]!\nlayer_z");
    }
}
