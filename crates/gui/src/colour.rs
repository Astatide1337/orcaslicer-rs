//! Filament selection and favourites from ColorPickerDialog.cpp.
mod channels;
pub(crate) mod decompose;
pub(crate) mod decompose_dialog;
mod view;
use crate::desktop::Desktop;
use channels::{Rgba, hex, parse};
use eframe::egui::*;
use orca_config::{DynamicConfig, Value};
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
fn paint(ui: &Ui, rect: Rect, colors: &[Rgba]) {
    let (painter, size) = (ui.painter(), rect.size());
    let parts = (colors.len() - 1).max(1);
    if colors.iter().any(|c| c[3] < 255) {
        view::checker(ui, rect);
    }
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
    /// The text of the field that is being typed into.
    draft: Option<(view::Field, String)>,
    /// Hue, saturation and lightness as last set: greys have no hue of their own.
    memory: [f64; 3],
    /// Not yet shown: the hex field takes the focus then.
    fresh: bool,
    /// The `ColorPickerDialog` of a setting: one colour, without gradient and opacity.
    plain: bool,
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
            memory: [0., 0., 50.],
            fresh: true,
            plain: false,
        };
        picker.choose(original);
        Ok(picker)
    }
    /// For a setting with one colour. An empty value starts at black, as `ColourPicker::on_button_click`.
    pub fn plain(root: &Path, d: &mut Desktop, value: &str) -> orca_presets::Result<Self> {
        let mut config = DynamicConfig::default();
        let value = parse(value).map_or_else(|| "#000000".to_owned(), |c| hex([c[0], c[1], c[2], 255], true));
        config.insert("filament_colour", Value::Strings(vec![value]));
        let mut picker = Self::open(root, d, &config, 0, 0)?;
        picker.plain = true;
        picker.group = picker.group.min(2);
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
    fn valid(&self) -> bool {
        self.draft.as_ref().is_none_or(|(field, text)| view::accepts(*field, text))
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
