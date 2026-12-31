//! KBShortcutsDialog.cpp: the list of keyboard shortcuts, one page for each part of the window.
use super::*;
use crate::controls::{Modal, title};
use crate::look::Look;

const PLATER: u8 = 1;
const PREVIEW: u8 = 2;
const OBJECT_LIST: u8 = 4;
const GLOBAL: u8 = 8;
const PAINTING: u8 = 16;

/// `section_table` of Shortcuts.cpp: each heading with the first shortcut of its run.
const SECTIONS: [(&str, &str); 13] = [
    ("new_project", "Project"),
    ("slice_plate", "Slicing and printing"),
    ("select_all", "Selection"),
    ("undo", "Editing"),
    ("add_instance", "Objects"),
    ("arrange", "Placement"),
    ("gizmo_move", "Gizmos"),
    ("go_to_layer", "Sliders"),
    ("paint_tool_circle", "Painting tools"),
    ("view_default", "Camera"),
    ("show_labels", "Display"),
    ("preferences", "Application"),
    ("speed_dial", "Speed Dial"),
];
const SELECTION: usize = 2;
const OBJECTS: usize = 4;
const PLACEMENT: usize = 5;
const GIZMOS: usize = 6;
const SLIDERS: usize = 7;
const PAINTING_TOOLS: usize = 8;
const CAMERA: usize = 9;
const DISPLAY: usize = 10;
const APPLICATION: usize = 11;
const SPEED_DIAL: usize = 12;

const PAGES: [(&str, &str, u8); 5] = [
    ("Global", "Available anywhere in the window.", GLOBAL),
    ("Prepare", "Available while the 3D view on the Prepare tab has focus.", PLATER),
    ("Painting", "Available while a painting gizmo is open: supports, seam, fuzzy skin or color painting.", PAINTING),
    ("Objects list", "Available while the object list has focus.", OBJECT_LIST),
    ("Preview", "Available while the 3D view on the Preview tab has focus.", PREVIEW),
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Keys {
    /// A shortcut with its default binding, as the table writes it.
    Bound(&'static str),
    Fixed(&'static [&'static str]),
    /// A mouse button, whose action is a preference.
    Mouse(&'static str, &'static str),
}

struct Row {
    section: usize,
    keys: Keys,
    text: &'static str,
}

/// The rows that no user can change, by page.
fn fixed(page: u8) -> Vec<(usize, Keys, &'static str)> {
    use Keys::{Fixed, Mouse};
    match page {
        GLOBAL => vec![
            (SPEED_DIAL, Fixed(&["Alt", "1-9, 0"]), "Run favorite 1 to 10"),
            (SPEED_DIAL, Fixed(&["Ctrl", "B"]), "Pin or unpin the selected action"),
            (APPLICATION, Fixed(&["Ctrl", "Tab"]), "Switch to the next main tab"),
        ],
        PLATER => vec![
            (SELECTION, Fixed(&["Alt", "Left mouse"]), "Select a part"),
            (SELECTION, Fixed(&["Ctrl", "Left mouse"]), "Select multiple objects"),
            (SELECTION, Fixed(&["Shift", "Left mouse"]), "Select objects by rectangle"),
            (SELECTION, Fixed(&["Esc"]), "Deselect All"),
            (OBJECTS, Fixed(&["1-9"]), "Keyboard 1-9: set filament for object/part"),
            (PLACEMENT, Fixed(&["Shift", "Key"]), "Movement step set to 1mm"),
            (PLACEMENT, Fixed(&["Ctrl", "Key"]), "Movement in camera space"),
            (CAMERA, Mouse("Left mouse", "left_mouse_drag_action"), ""),
            (CAMERA, Mouse("Middle mouse", "middle_mouse_drag_action"), ""),
            (CAMERA, Mouse("Right mouse", "right_mouse_drag_action"), ""),
            (CAMERA, Fixed(&["Mouse wheel"]), "Zoom View"),
            (DISPLAY, Fixed(&["Alt", "Mouse wheel"]), "Move section plane"),
        ],
        PAINTING => vec![
            (GIZMOS, Fixed(&["Esc"]), "Deselect All"),
            (GIZMOS, Fixed(&["Shift", "Left mouse"]), "Move: press to snap by 1mm"),
            (PAINTING_TOOLS, Fixed(&["Ctrl", "Mouse wheel"]), "Support/Color Painting: adjust pen radius"),
        ],
        OBJECT_LIST => vec![
            (SELECTION, Fixed(&["Esc"]), "Deselect All"),
            (OBJECTS, Fixed(&["1-9"]), "Set extruder number for the objects and parts"),
            (OBJECTS, Fixed(&["Space"]), "Select the object/part and press space to change the name"),
            (OBJECTS, Fixed(&["Mouse click"]), "Select the object/part and mouse click to change the name"),
        ],
        _ => vec![
            (SLIDERS, Fixed(&["Shift/Ctrl", "Key"]), "Move slider 5x faster"),
            (SLIDERS, Fixed(&["Shift/Ctrl", "Mouse wheel"]), "Scroll slider 5x faster"),
            (DISPLAY, Fixed(&["Alt", "Mouse wheel"]), "Move section plane"),
        ],
    }
}

fn contexts(column: &str) -> u8 {
    column.split(" | ").fold(0, |all, name| {
        all | match name {
            "PLATER" => PLATER,
            "PREVIEW" => PREVIEW,
            "CANVAS" => PLATER | PREVIEW,
            "OBJECT_LIST" => OBJECT_LIST,
            "GLOBAL" => GLOBAL,
            "PAINTING" => PAINTING,
            _ => 0,
        }
    })
}

/// The rows of one page: its shortcuts in table order and its fixed rows, grouped by section.
fn rows(page: u8) -> Vec<Row> {
    let mut section = 0;
    let mut rows = Vec::new();
    for line in include_str!("shortcuts.tsv").lines() {
        let mut fields = line.split('\t');
        let (Some(id), Some(text), Some(column)) = (fields.next(), fields.next(), fields.next()) else { continue };
        section = SECTIONS.iter().position(|v| v.0 == id).unwrap_or(section);
        if contexts(column) & page != 0 {
            rows.push(Row { section, keys: Keys::Bound(fields.next().unwrap_or_default()), text });
        }
    }
    rows.extend(fixed(page).into_iter().map(|(section, keys, text)| Row { section, keys, text }));
    rows.sort_by_key(|row| row.section);
    rows
}

/// The name of one key, as `KeyChord::display_parts` gives it.
fn key_name(key: &str) -> &str {
    match key {
        "DELETE" => "Del",
        "RETURN" => "Enter",
        "TAB" => "Tab",
        "SPACE" => "Space",
        "HOME" => "Home",
        "END" => "End",
        "PAGEUP" => "PgUp",
        "PAGEDOWN" => "PgDn",
        "LEFT" => "Arrow Left",
        "RIGHT" => "Arrow Right",
        "UP" => "Arrow Up",
        "DOWN" => "Arrow Down",
        _ => key,
    }
}

impl App {
    fn key_text(&self, key: &str) -> String {
        match key {
            "Left mouse" | "Middle mouse" | "Right mouse" | "Mouse wheel" | "Mouse click" => self.tr(key),
            _ => self.cat.context("Keyboard Shortcut", key).to_owned(),
        }
    }

    /// The pieces of a chord.
    fn chord(&self, keys: Keys) -> Vec<String> {
        match keys {
            // The plus key has no modifiers to take apart.
            Keys::Bound("+") => vec!["+".into()],
            Keys::Bound("") => vec![],
            Keys::Bound(chord) => chord.split('+').map(|key| self.key_text(key_name(key))).collect(),
            Keys::Fixed(parts) => parts.iter().map(|key| self.key_text(key)).collect(),
            Keys::Mouse(button, _) => vec![self.key_text(button)],
        }
    }

    fn mouse_action(&self, preference: &str) -> String {
        self.tr(match &*self.desktop.text(preference) {
            "1" => "Pan View",
            "2" => "Rotate View",
            _ => "None",
        })
    }

    pub(crate) fn shortcuts_dialog(&mut self, ctx: &Context) {
        if !self.keys {
            return;
        }
        let names: Vec<String> = PAGES.iter().map(|v| self.tr(v.0)).collect();
        let heading = self.tr("Keyboard Shortcuts");
        let place = Id::new("shortcut page");
        let mut page = ctx.data(|d| d.get_temp::<usize>(place)).unwrap_or_default();
        let shown = Modal::new(Id::new("keyboard shortcuts")).margin(0).show(ctx, |ui| {
            title(ui, &heading);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let screen = ui.ctx().content_rect().size();
            let width = (screen.x - 10.).min(1190.);
            ui.set_width(width);
            preferences::tabs(ui, &names, &mut page);
            let height = 504_f32.min(screen.y - 110.);
            let area = ScrollArea::vertical().id_salt(page).max_height(height).min_scrolled_height(height);
            area.auto_shrink(false).show(ui, |ui| self.shortcut_page(ui, page, width));
        });
        ctx.data_mut(|d| d.insert_temp(place, page));
        if shown.should_close() {
            self.keys = false;
        }
    }

    fn shortcut_page(&mut self, ui: &mut Ui, page: usize, width: f32) {
        let look = Look::of(ui);
        let (_, caption, context) = PAGES[page];
        let (row, _) = ui.allocate_exact_size(vec2(width, 54.), Sense::hover());
        let note = Rect::from_min_max(row.min + vec2(15., 20.), row.max - vec2(15., 0.));
        ui.painter().rect_filled(note, 4., look.header);
        if let Some(help) = self.icon("help") {
            help.paint_at(ui, Rect::from_center_size(note.left_center() + vec2(18., 0.), Vec2::splat(16.)));
        }
        let small = FontId::proportional(look::TEXT * 13. / 14.);
        let at = note.left_center() + vec2(34., 0.);
        ui.painter().text(at, Align2::LEFT_CENTER, self.tr(caption), small, look.soft);
        let mut section = None;
        for row in rows(context) {
            if section != Some(row.section) {
                ui.add_space(if section.is_none() { 6. } else { 8. });
                section = Some(row.section);
                let (line, _) = ui.allocate_exact_size(vec2(width, 30.), Sense::hover());
                let font = look::bold(ui, look::TEXT);
                let at = line.left_center() + vec2(15., 0.);
                let name = self.tr(SECTIONS[row.section].1);
                let words = ui.painter().text(at, Align2::LEFT_CENTER, name, font, look.text);
                let rule = (words.right() + 8.)..=(line.right() - 15.);
                ui.painter().hline(rule, line.center().y + 1., Stroke::new(1., look.header));
            }
            self.shortcut_row(ui, &row, width);
        }
        ui.add_space(15.);
    }

    fn shortcut_row(&mut self, ui: &mut Ui, row: &Row, width: f32) {
        let look = Look::of(ui);
        let text = match row.keys {
            Keys::Mouse(_, preference) => self.mouse_action(preference),
            _ => self.tr(row.text),
        };
        let mut parts = self.chord(row.keys);
        let key = parts.pop().unwrap_or_default();
        let bold = look::bold(ui, look::TEXT);
        let layout = |ui: &Ui, text: String| ui.painter().layout_no_wrap(text, bold.clone(), look.text);
        let slot = layout(ui, "W".into()).size().x;
        let prefix: String = parts.iter().map(|part| format!("{part} + ")).collect();
        let (prefix, key) = (layout(ui, prefix), layout(ui, key));
        let key_width = if key.text().chars().count() == 1 { slot } else { key.size().x };
        let font = FontId::proportional(look::TEXT);
        let room = width - 25. - 71. - 16. - prefix.size().x - key_width;
        let words = ui.painter().layout(text, font, look.text, room);
        let height = (words.size().y + 4.).max(22.);
        let (line, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let middle = line.center().y + 1.;
        let put = |ui: &Ui, x: f32, galley: std::sync::Arc<egui::Galley>| {
            ui.painter().galley(pos2(x, middle - galley.size().y / 2.), galley, look.text);
        };
        put(ui, line.left() + 25., words);
        let right = line.right() - 71.;
        let centred = right - key_width / 2. - key.size().x / 2.;
        put(ui, right - key_width - prefix.size().x, prefix);
        put(ui, centred, key);
        let button = Rect::from_center_size(pos2(line.right() - 46., middle), Vec2::splat(16.));
        match row.keys {
            Keys::Mouse(..) => {
                let response = ui.interact(button, ui.id().with(row.keys.id()), Sense::click());
                if let Some(icon) = self.icon("settings") {
                    icon.paint_at(ui, button);
                }
                if response.tip(&self.tr("Preferences")).clicked() {
                    self.keys = false;
                    // Control is the second tab.
                    self.action("preferences", ui.ctx());
                    self.desktop.tab = 1;
                }
            }
            Keys::Fixed(_) => {
                if let Some(icon) = self.icon("printer_status_lock") {
                    icon.paint_at(ui, button);
                }
                ui.interact(button, ui.id().with(("fixed", row.text)), Sense::hover())
                    .tip(&self.tr("Not customizable"));
            }
            Keys::Bound(_) => {}
        }
    }
}

impl Keys {
    fn id(self) -> &'static str {
        match self {
            Keys::Mouse(button, _) => button,
            Keys::Bound(chord) => chord,
            Keys::Fixed(_) => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_group_shortcuts_and_fixed_rows_by_section() {
        let sections = |page| {
            let mut names: Vec<&str> = rows(page).iter().map(|row| SECTIONS[row.section].1).collect();
            names.dedup();
            names
        };
        assert_eq!(
            sections(GLOBAL),
            ["Project", "Slicing and printing", "Camera", "Display", "Application", "Speed Dial"]
        );
        assert_eq!(sections(PAINTING), ["Gizmos", "Painting tools"]);
        assert!(rows(PREVIEW).iter().any(|row| row.text == "Zoom in"));
        assert!(rows(OBJECT_LIST).iter().any(|row| row.text == "Auto Drop"));
    }

    #[test]
    fn chords_are_named_as_the_original_names_them() {
        let root = tempfile::tempdir().unwrap();
        let app = App::new(root.path());
        assert_eq!(app.chord(Keys::Bound("Ctrl+Shift+RETURN")), ["Ctrl", "Shift", "Enter"]);
        assert_eq!(app.chord(Keys::Bound("LEFT")), ["Arrow Left"]);
        assert_eq!(app.chord(Keys::Bound("+")), ["+"]);
        assert!(app.chord(Keys::Bound("")).is_empty());
    }
}
