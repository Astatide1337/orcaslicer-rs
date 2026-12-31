//! Filament selection and favourites from ColorPickerDialog.cpp.
mod channels;
pub(crate) mod decompose;
pub(crate) mod decompose_dialog;
use crate::controls::{ComboBox, Modal, Tip};
use crate::desktop::Desktop;
use channels::{Rgba, contrast, hex, hsl, parse, rgb};
use eframe::egui::*;
use orca_config::{DynamicConfig, Value};
use orca_i18n::Language;
use serde_json::{Value as Json, json};
use std::path::Path;

type Swatch = Vec<Rgba>;
fn decode(gradient: bool, values: &[&str]) -> Option<Swatch> {
    if (gradient && (2..=7).contains(&values.len())) || (!gradient && values.len() == 1) {
        values.iter().map(|s| parse(s)).collect()
    } else {
        None
    }
}
fn legacy(s: &str) -> Option<Rgba> {
    if s.starts_with('#') {
        return parse(s);
    }
    let bytes = s
        .split(',')
        .map(|v| if v.bytes().all(|c| c.is_ascii_digit()) { v.parse::<u8>().ok() } else { None })
        .collect::<Option<Vec<_>>>()?;
    bytes.try_into().ok()
}
fn favorites(section: &Json) -> Option<Vec<Swatch>> {
    let values: Vec<Json> = serde_json::from_str(section["favorites"].as_str()?).ok()?;
    if values.len() > 24 {
        return None;
    }
    let mut out = vec![];
    for value in values {
        let gradient = match value["type"].as_str()? {
            "solid" => false,
            "gradient" => true,
            _ => return None,
        };
        let colors = value["colors"].as_array()?.iter().map(Json::as_str).collect::<Option<Vec<_>>>()?;
        let swatch = decode(gradient, &colors)?;
        if !out.contains(&swatch) {
            out.push(swatch);
        }
    }
    Some(out)
}
// colorpicker.js keeps the file's 24-entry capacity on load, but saves only the visible slots.
const FAVORITE_SLOTS: usize = 16;
fn promote(list: &[Swatch], current: &[Rgba]) -> Vec<Swatch> {
    std::iter::once(current.to_vec())
        .chain(list.iter().filter(|s| s.as_slice() != current).cloned())
        .take(FAVORITE_SLOTS)
        .collect()
}
fn edit_hex(text: &str, alpha: u8) -> Option<Rgba> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    let mut color = parse(&format!("#{digits}"))?;
    if digits.len() == 6 {
        color[3] = alpha;
    }
    Some(color)
}
fn save(d: &mut Desktop, list: &[Swatch]) -> orca_presets::Result<()> {
    let before = d.config.settings["color_picker"].clone();
    let values=list.iter().map(|swatch|json!({"type":if swatch.len()>1 {"gradient"}else{"solid"},"colors":swatch.iter().map(|c|hex(*c,false)).collect::<Vec<_>>() })).collect::<Vec<_>>();
    let section = json!({"version":"1","favorites":serde_json::to_string(&values)?});
    d.save_with(|app| {
        if app.settings["color_picker"] != before || (!before.is_null() && before["version"] != "1") {
            return Err("Color favorites changed in another window".into());
        }
        app.settings["color_picker"] = section;
        Ok(())
    })
}
fn read(d: &mut Desktop) -> orca_presets::Result<Option<Vec<Swatch>>> {
    if let Some(section) = d.config.settings.get("color_picker") {
        return Ok((section["version"] == "1").then(|| favorites(section).unwrap_or_default()));
    }
    let mut out = vec![];
    if let Some(old) = d.config.settings["custom_color_list"].as_object() {
        for c in old.values().filter_map(|v| legacy(v.as_str()?)) {
            let item = vec![c];
            if !out.contains(&item) {
                out.push(item);
            }
            if out.len() == 24 {
                break;
            }
        }
    }
    save(d, &out)?;
    Ok(Some(out))
}

fn initial(config: &DynamicConfig, slot: usize) -> (Swatch, bool) {
    let get = |k| config.strings(k).and_then(|v| v.get(slot)).map_or("", String::as_str);
    let primary = get("filament_colour");
    let mut values = get("filament_multi_colour").split_whitespace().collect::<Vec<_>>();
    if values.is_empty() {
        values.push(primary);
    }
    if let Some(colors) = decode(values.len() > 1 && get("filament_colour_type") == "0", &values) {
        (colors, false)
    } else {
        (vec![parse(values[0]).or_else(|| parse(primary)).unwrap_or([0, 0, 0, 255])], true)
    }
}
fn apply(config: &mut DynamicConfig, slot: usize, colors: &[Rgba]) {
    let values = colors.iter().map(|&c| hex(c, true)).collect::<Vec<_>>();
    for (k, value) in [
        ("filament_colour", values[0].clone()),
        ("filament_colour_type", if values.len() > 1 { "0" } else { "1" }.to_string()),
        ("filament_multi_colour", values.join(" ")),
    ] {
        let mut v = config.strings(k).unwrap_or_default().to_vec();
        if v.len() <= slot {
            v.resize(slot + 1, String::new());
        }
        v[slot] = value;
        config.insert(k, Value::Strings(v));
    }
}

struct Entry {
    group: usize,
    name: String,
    colors: Swatch,
}
const PALETTES: [&str; 4] = ["basic", "orca", "ral", "gradient"];
impl Entry {
    fn label(&self, translate: impl Fn(&str) -> String) -> String {
        if let Some((code, name)) = self.name.split_once(' ')
            && code.len() == 4
            && code.bytes().all(|b| b.is_ascii_digit())
        {
            return format!("{code} {}", translate(name));
        }
        if let Some(id) = self.name.strip_prefix('%')
            && !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_digit())
        {
            return self.name.clone();
        }
        translate(&self.name)
    }
    fn matches(&self, label: &str, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let colors = self.colors.iter().map(|c| hex(*c, true)).collect::<Vec<_>>().join("-");
        let text = format!("{label} {} {colors}", self.name).to_lowercase();
        query.split_whitespace().all(|word| text.contains(word.strip_prefix('#').unwrap_or(word)))
    }
}
fn palette(root: &Path) -> Vec<Entry> {
    // Read the shipped palette as data. Never execute the JavaScript.
    let mut group = 4;
    let mut entries = Vec::new();
    let mut css = Vec::new();
    let file = std::fs::read_to_string(root.join("web/dialog/ColorPickerDialog/palettes.js")).unwrap_or_default();
    for line in file.lines().map(str::trim) {
        match line {
            "basic: [" => group = 0,
            "orca: [" => group = 1,
            "ral: [" => group = 2,
            "gradient: [" => group = 3,
            "...cssColors" => entries.append(&mut css),
            _ => {
                let Some(data) = line.strip_prefix("{hex: \"").or_else(|| line.strip_prefix("{grad: \"")) else {
                    continue;
                };
                let Some((values, name)) = data.split_once("\", name: \"") else { continue };
                let Some((name, _)) = name.split_once("\"}") else { continue };
                let Some(colors) = decode(values.contains('-'), &values.split('-').collect::<Vec<_>>()) else {
                    continue;
                };
                let entry = Entry { group: if group == 4 { 0 } else { group }, name: name.into(), colors };
                if group == 4 { css.push(entry) } else { entries.push(entry) }
            }
        }
    }
    entries
}
fn swatch(ui: &mut Ui, colors: &[Rgba], size: Vec2) -> Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    paint(ui, rect, colors);
    if size.y > 20. {
        ui.painter().rect_stroke(rect, 2., ui.style().interact(&r).fg_stroke, StrokeKind::Outside);
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}
fn paint(ui: &Ui, rect: Rect, colors: &[Rgba]) {
    let (painter, size) = (ui.painter(), rect.size());
    let parts = (colors.len() - 1).max(1);
    for i in 0..parts {
        let mut mesh = Mesh::default();
        for index in [i, (i + 1).min(colors.len() - 1)] {
            let [r, g, b, a] = colors[index];
            let x = if mesh.vertices.is_empty() { i } else { i + 1 };
            for y in [rect.top(), rect.bottom()] {
                mesh.colored_vertex(
                    pos2(rect.left() + size.x * x as f32 / parts as f32, y),
                    Color32::from_rgba_unmultiplied(r, g, b, a),
                );
            }
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(2, 1, 3);
        painter.add(mesh);
    }
}

pub(crate) struct Picker {
    slot: usize,
    revision: u64,
    original: Swatch,
    fallback: bool,
    solid: Rgba,
    gradient: Swatch,
    active: usize,
    multi: bool,
    favorites: Option<Vec<Swatch>>,
    palette: Vec<Entry>,
    sidebar: bool,
    group: usize,
    filter: String,
    draft: Option<String>,
}
impl Picker {
    pub fn open(
        root: &Path,
        d: &mut Desktop,
        config: &DynamicConfig,
        slot: usize,
        revision: u64,
    ) -> orca_presets::Result<Self> {
        let (original, fallback) = initial(config, slot);
        let mut picker = Self {
            slot,
            revision,
            original: original.clone(),
            fallback,
            solid: [128, 128, 128, 255],
            gradient: vec![],
            active: 0,
            multi: false,
            favorites: read(d)?,
            palette: palette(root),
            sidebar: d.config.settings["color_picker_ui"]["sidebar_open"] == "1",
            group: PALETTES.iter().position(|id| d.config.settings["color_picker_ui"]["palette"] == *id).unwrap_or(0),
            filter: String::new(),
            draft: None,
        };
        picker.choose(original);
        Ok(picker)
    }
    fn store_palette(&self, d: &mut Desktop) -> orca_presets::Result<()> {
        d.save_with(|config| {
            let section = &mut config.settings["color_picker_ui"];
            if !section.is_null() && !section.is_object() {
                return Err("Invalid color picker preferences".into());
            }
            section["sidebar_open"] = if self.sidebar { "1" } else { "0" }.into();
            section["palette"] = PALETTES[self.group].into();
            Ok(())
        })
    }
    fn palette_selection(&self, entry: &Entry) -> Swatch {
        // The shipped six-digit palette colours use setHex, preserving the active stop's alpha.
        if let [color] = entry.colors.as_slice() {
            let mut colors = self.colors().to_vec();
            let active = if self.multi { self.active } else { 0 };
            colors[active][..3].copy_from_slice(&color[..3]);
            colors
        } else {
            entry.colors.clone()
        }
    }
    fn choose(&mut self, colors: Swatch) {
        self.multi = colors.len() > 1;
        if self.multi {
            self.active = self.active.min(colors.len() - 1);
            self.gradient = colors;
        } else {
            self.solid = colors[0];
        }
        self.draft = None;
    }
    fn colors(&self) -> &[Rgba] {
        if self.multi { &self.gradient } else { std::slice::from_ref(&self.solid) }
    }
    fn edit(&mut self, ui: &mut Ui, cat: &Language) -> bool {
        ui.horizontal(|ui| {
            if ui.selectable_value(&mut self.multi, false, cat.tr("Solid")).changed() {
                self.draft = None;
            }
            if ui.selectable_value(&mut self.multi, true, cat.tr("Gradient")).changed() {
                if self.gradient.is_empty() {
                    self.gradient = vec![self.solid, contrast(self.solid)];
                }
                self.draft = None;
            }
        });
        let save = ui
            .horizontal(|ui| {
                if swatch(ui, &self.original, vec2(139., 28.)).tip(cat.tr("Original color")).clicked() {
                    self.choose(self.original.clone());
                }
                swatch(ui, self.colors(), vec2(139., 28.)).tip(cat.tr("Save current color")).clicked()
            })
            .inner;
        if self.multi {
            ui.horizontal(|ui| {
                for (i, c) in self.gradient.iter().enumerate() {
                    let r = swatch(ui, &[*c], vec2(23., 23.));
                    if i == self.active {
                        ui.painter().rect_stroke(
                            r.rect.expand(2.),
                            2.,
                            Stroke::new(2., ui.visuals().selection.bg_fill),
                            StrokeKind::Outside,
                        );
                    }
                    if r.clicked() {
                        self.active = i;
                        self.draft = None;
                    }
                }
                if ui.add_enabled(self.gradient.len() < 7, Button::new("+")).tip(cat.tr("Add color")).clicked() {
                    let c = contrast(self.gradient[self.active]);
                    self.active += 1;
                    self.gradient.insert(self.active, c);
                    self.draft = None;
                }
                if ui.add_enabled(self.gradient.len() > 2, Button::new("−")).tip(cat.tr("Remove color")).clicked() {
                    self.gradient.remove(self.active);
                    self.active = self.active.min(self.gradient.len() - 1);
                    self.draft = None;
                }
            });
        } else {
            // The hidden gradient controls still occupy their row in solid mode.
            ui.allocate_space(vec2(23., 23.));
        }
        let color = if self.multi { &mut self.gradient[self.active] } else { &mut self.solid };
        ui.horizontal(|ui| {
            ui.label("#");
            let mut draft = self.draft.take().unwrap_or_else(|| hex(*color, true)[1..].into());
            let r = ui.add(TextEdit::singleline(&mut draft).desired_width(90.).char_limit(9));
            if let Some(next) = edit_hex(&draft, color[3]) {
                if r.changed() {
                    *color = next;
                }
                if r.has_focus() {
                    self.draft = Some(draft);
                }
            } else {
                r.tip(cat.tr("Enter a complete hexadecimal color"));
                self.draft = Some(draft);
            }
            let mut percent = f64::from(color[3]) * 100. / 255.;
            if ui
                .add(DragValue::new(&mut percent).range(0.0..=100.).speed(0.1).suffix("%"))
                .tip(cat.tr("Opacity percent"))
                .changed()
            {
                color[3] = (percent * 255. / 100.).round() as u8;
            }
        });
        for (c, label) in color.iter_mut().zip(["R", "G", "B"]) {
            ui.add(Slider::new(c, 0..=255).text(label));
        }
        let mut values = hsl(*color);
        for (i, label) in ["H", "S", "L"].iter().enumerate() {
            let max = if i == 0 { 360. } else { 100. };
            if ui.add(Slider::new(&mut values[i], 0.0..=max).text(*label)).changed() {
                *color = rgb(values, color[3]);
            }
        }
        save
    }
    fn valid_hex(&self) -> bool {
        self.draft.as_deref().is_none_or(|text| edit_hex(text, 255).is_some())
    }
    pub fn show(
        &mut self,
        ctx: &Context,
        cat: &Language,
        d: &mut Desktop,
        c: &mut DynamicConfig,
        rev: u64,
    ) -> orca_presets::Result<Option<bool>> {
        if rev != self.revision {
            return Err("Project changed while editing settings".into());
        }
        let mut confirm = false;
        let mut save_current = false;
        let mut next = None;
        let mut update = None;
        let previous = (self.sidebar, self.group);
        let r = Modal::new(Id::new("filament-picker")).show(ctx, |ui| {
            ui.horizontal(|ui| {
                crate::controls::title(ui, cat.tr("Color Picker"));
                ui.toggle_value(&mut self.sidebar, cat.tr("Palettes"));
            });
            if !self.sidebar {
                ui.set_max_width(305.);
            }
            if self.fallback {
                ui.label(cat.tr("The current multi-color selection is kept until you choose a different color."));
            }
            ui.horizontal_top(|ui| {
                if self.sidebar {
                    ui.vertical(|ui| {
                        ui.set_width(288.);
                        let names = ["Basic Colors", "Orca Palette", "RAL Classic", "Gradients"];
                        ComboBox::from_id_salt("palettes").selected_text(cat.tr(names[self.group])).show_ui(ui, |ui| {
                            for (i, s) in names.iter().enumerate() {
                                crate::controls::row_value(ui, &mut self.group, i, cat.tr(s));
                            }
                        });
                        let search = ui.make_persistent_id("palette-search");
                        if ui.memory(|m| m.had_focus_last_frame(search))
                            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                        {
                            self.filter.clear();
                            ui.memory_mut(|m| m.surrender_focus(search));
                        }
                        ui.add(TextEdit::singleline(&mut self.filter).id(search).hint_text(cat.tr("Search colors")));
                        let filter = self.filter.to_lowercase();
                        ScrollArea::vertical().max_height(240.).auto_shrink([false, false]).show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let mut count = 0;
                                for entry in self.palette.iter().filter(|e| e.group == self.group) {
                                    let label = entry.label(|s| cat.tr(s).to_owned());
                                    if !entry.matches(&label, &filter) {
                                        continue;
                                    }
                                    count += 1;
                                    if swatch(ui, &entry.colors, vec2(24., 24.)).tip(label).clicked() {
                                        next = Some(self.palette_selection(entry));
                                    }
                                }
                                if count == 0 {
                                    ui.label(cat.tr("No matching colors"));
                                }
                            });
                        });
                    });
                }
                ui.vertical(|ui| {
                    ui.set_width(305.);
                    save_current = self.edit(ui, cat);
                });
            });
            if let Some(list) = &self.favorites {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    save_current |=
                        ui.add_enabled(self.valid_hex(), Button::new(cat.tr("Save current color"))).clicked();
                    for (i, v) in list.iter().take(FAVORITE_SLOTS).enumerate() {
                        let r = swatch(ui, v, vec2(22., 22.));
                        if r.clicked() {
                            next = Some(v.clone());
                        }
                        r.context_menu(|ui| {
                            if ui.button(cat.tr("Delete")).clicked() {
                                let mut new = list.clone();
                                new.remove(i);
                                update = Some(new);
                                ui.close();
                            }
                        });
                    }
                    for _ in list.len()..FAVORITE_SLOTS {
                        let (rect, _) = ui.allocate_exact_size(vec2(22., 22.), Sense::hover());
                        ui.painter().rect_stroke(
                            rect,
                            2.,
                            ui.visuals().widgets.noninteractive.bg_stroke,
                            StrokeKind::Inside,
                        );
                    }
                });
                if save_current && self.valid_hex() {
                    update = Some(promote(list, self.colors()));
                }
            }
            crate::controls::answers(ui, |ui| {
                confirm = crate::controls::main(ui, self.valid_hex(), cat.tr("OK")).clicked();
                if crate::controls::other(ui, true, cat.tr("Cancel")).clicked() {
                    ui.close();
                }
            });
        });
        if previous != (self.sidebar, self.group)
            && let Err(err) = self.store_palette(d)
        {
            (self.sidebar, self.group) = previous;
            return Err(err);
        }
        if let Some(v) = next {
            self.choose(v);
        }
        if let Some(list) = update {
            save(d, &list)?;
            self.favorites = Some(list);
        }
        if confirm && self.colors() != self.original {
            apply(c, self.slot, self.colors());
            return Ok(Some(true));
        }
        Ok((confirm || r.should_close()).then_some(false))
    }
}
#[test]
fn gradients_keep_neighbours_and_fallback_preserves_multicolour() {
    let mut c = DynamicConfig::default();
    apply(&mut c, 0, &[[1, 2, 3, 255]]);
    let g = [[0, 128, 255, 128], [4, 5, 6, 255]];
    apply(&mut c, 1, &g);
    assert_eq!(initial(&c, 1), (g.to_vec(), false));
    assert_eq!(c.strings("filament_multi_colour").unwrap(), ["#010203", "#0080FF80 #040506"]);
    c.insert("filament_colour_type", Value::Strings(vec!["1".into(), "1".into()]));
    assert_eq!(initial(&c, 1), (vec![g[0]], true));
}
#[test]
fn favorites_migrate_once_and_preserve_unknown_versions() -> orca_presets::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut d = Desktop::default();
    assert!(d.start(dir.path(), &[])?);
    d.save_with(|c| {
        c.settings["custom_color_list"] = json!({"0":"1,2,3,128","1":"#01020380","2":"256,0,0,0"});
        Ok(())
    })?;
    assert_eq!(read(&mut d)?, Some(vec![vec![[1, 2, 3, 128]]]));
    save(&mut d, &[])?;
    assert_eq!(read(&mut d)?, Some(vec![]));
    d.save_with(|c| {
        c.settings["color_picker"]["version"] = "2".into();
        Ok(())
    })?;
    assert_eq!(read(&mut d)?, None);
    assert!(save(&mut d, &[]).is_err());
    Ok(())
}
/// The colour of a filament with its number, as `PlaterPresetComboBox::clr_picker`.
/// The colour of a number on a filament: `wxColour::GetLuminance` below 0.51 gets white.
pub fn ink([red, green, blue]: [u8; 3]) -> Color32 {
    let light = 299 * u32::from(red) + 587 * u32::from(green) + 114 * u32::from(blue) >= 130_050;
    if light { Color32::BLACK } else { Color32::WHITE }
}
pub fn numbered(ui: &mut Ui, c: &DynamicConfig, slot: usize) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(20.), Sense::click());
    paint_numbered(ui, rect, c, slot);
    r.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn paint_numbered(ui: &Ui, rect: Rect, c: &DynamicConfig, slot: usize) {
    let colours = initial(c, slot).0;
    paint(ui, rect, &colours);
    let [red, green, blue, _] = colours.first().copied().unwrap_or([255; 4]);
    let colour = ink([red, green, blue]);
    let font = FontId::proportional(13.);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, slot + 1, font, colour);
}
#[test]
fn gradient_round_trip_through_native_project() -> orca_presets::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut editor = crate::scene::Editor::default();
    editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
    let colors = [[240, 12, 70, 150], [110, 219, 55, 255], [0, 0, 0, 0]];
    apply(&mut editor.scene.config, 0, &colors);
    let file = dir.path().join("gradient.3mf");
    crate::job::save_new(&file, &editor.scene.project()?)?;
    let mut reopened = crate::scene::Editor::default();
    reopened.load(&file)?;
    assert_eq!(initial(&reopened.scene.config, 0), (colors.to_vec(), false));
    Ok(())
}

#[test]
fn saving_promotes_the_exact_selection_and_limits_the_visible_history() {
    let gradient = vec![[1, 2, 3, 255], [4, 5, 6, 128]];
    let mut list: Vec<Swatch> = (0..24).map(|i| vec![[i, 0, 0, 255]]).collect();
    list[0] = gradient.iter().copied().rev().collect();
    list[1] = vec![gradient[0], [4, 5, 6, 255]];
    list[5] = gradient.clone();
    list[7] = gradient.clone();
    let mut expected = list[..17].to_vec();
    expected.remove(7);
    expected.remove(5);
    expected.insert(0, gradient.clone());
    assert_eq!(promote(&list, &gradient), expected);
    assert_eq!(promote(&expected, &gradient), expected);
    let new = [[1, 2, 3, 0]];
    let saved = promote(&expected, &new);
    assert_eq!(saved[0], new);
    assert_eq!(saved[1..], expected[..15]);
}

#[test]
fn hex_edits_preserve_opacity_and_reject_incomplete_input() {
    assert_eq!(edit_hex("123456", 128), Some([18, 52, 86, 128]));
    assert_eq!(edit_hex("#123456FF", 128), Some([18, 52, 86, 255]));
    for invalid in ["", "ff00", "1234567", "##123456", "ABCDEFxx"] {
        assert_eq!(edit_hex(invalid, 255), None);
    }
}

#[test]
fn reopen_picker_with_the_saved_palette() -> orca_presets::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut d = Desktop::default();
    assert!(d.start(dir.path(), &[])?);
    d.save_with(|c| {
        c.settings["color_picker_ui"] = json!({"palette":"ral","sidebar_open":"1"});
        Ok(())
    })?;
    let mut picker = Picker::open(dir.path(), &mut d, &DynamicConfig::default(), 0, 0)?;
    assert_eq!(picker.group, 2);
    assert!(picker.sidebar);
    let solid = Entry { group: 0, name: "Blue".into(), colors: vec![[0, 0, 255, 255]] };
    picker.choose(vec![[10, 11, 12, 90]]);
    assert_eq!(picker.palette_selection(&solid), [[0, 0, 255, 90]]);
    picker.choose(vec![[1, 2, 3, 4], [5, 6, 7, 8]]);
    picker.active = 1;
    assert_eq!(picker.palette_selection(&solid), [[1, 2, 3, 4], [0, 0, 255, 8]]);
    picker.sidebar = false;
    picker.group = 3;
    picker.store_palette(&mut d)?;
    let again = Picker::open(dir.path(), &mut d, &DynamicConfig::default(), 0, 0)?;
    assert!(!again.sidebar);
    assert_eq!(again.group, 3);
    Ok(())
}

#[test]
fn palette_matches_words_across_ral_code_translation_name_and_hex() {
    let entry = Entry { group: 2, name: "1000 Green beige".into(), colors: vec![[0x71, 0x6f, 0x52, 255]] };
    let label = entry.label(|name| {
        assert_eq!(name, "Green beige");
        "Grünbeige".into()
    });
    assert_eq!(label, "1000 Grünbeige");
    assert!(entry.matches(&label, "  beige  #716f 1000 grün green "));
    assert!(!entry.matches(&label, "green 1001"));
}
