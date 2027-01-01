//! The visible style operations in GLGizmoEmboss.cpp and their AppConfig
//! sections from EmbossStyleManager.cpp.
use super::*;
use orca_model::{FontProperties, HorizontalAlign as H, TextConfiguration, VerticalAlign as V};
use serde_json::{Value, json};

#[derive(Clone)]
pub(super) struct Style {
    pub config: TextConfiguration,
    pub depth: f64,
    pub surface: bool,
    /// Turned this far, anticlockwise in radians.
    pub angle: Option<f32>,
    pub distance: Option<f32>,
}

impl Style {
    pub fn new(config: TextConfiguration, depth: f64, surface: bool) -> Self {
        Self { config, depth, surface, angle: None, distance: None }
    }

    fn read(section: &Value) -> Option<Self> {
        let number = |key| section[key].as_str()?.parse::<f32>().ok().filter(|v| v.is_finite());
        let integer = |key| section[key].as_str()?.parse::<i32>().ok();
        Some(Self {
            config: TextConfiguration {
                name: section["name"].as_str().unwrap_or("font_name").into(),
                path: section["descriptor"].as_str()?.into(),
                source: fonts::SOURCE,
                size_in_mm: number("line_height").filter(|&v| v > 0.).unwrap_or(10.),
                properties: FontProperties {
                    char_gap: integer("char_gap"),
                    line_gap: integer("line_gap"),
                    collection_number: section["collection"].as_str().and_then(|v| v.parse().ok()),
                    boldness: number("boldness"),
                    skew: number("skew"),
                    per_glyph: section.get("per_glyph").is_some(),
                    align: (
                        match section["horizontal_align"].as_str() {
                            Some("left") => H::Left,
                            Some("right") => H::Right,
                            _ => H::Center,
                        },
                        match section["vertical_align"].as_str() {
                            Some("top") => V::Top,
                            Some("bottom") => V::Bottom,
                            _ => V::Center,
                        },
                    ),
                    ..Default::default()
                },
                ..Default::default()
            },
            depth: f64::from(number("depth").filter(|&v| v > 0.).unwrap_or(1.)),
            surface: section.get("use_surface").is_some(),
            angle: number("angle"),
            distance: number("distance"),
        })
    }

    pub fn write(&self) -> Value {
        let p = &self.config.properties;
        let mut data = json!({
            "name": self.config.name,
            "descriptor": self.config.path,
            "line_height": format!("{:.6}", self.config.size_in_mm),
            "depth": format!("{:.6}", self.depth),
        });
        for (key, on) in [("per_glyph", p.per_glyph), ("use_surface", self.surface)] {
            if on {
                data[key] = Value::Bool(true);
            }
        }
        match p.align.0 {
            H::Left => data["horizontal_align"] = "left".into(),
            H::Right => data["horizontal_align"] = "right".into(),
            H::Center => {}
        }
        match p.align.1 {
            V::Top => data["vertical_align"] = "top".into(),
            V::Bottom => data["vertical_align"] = "bottom".into(),
            V::Center => {}
        }
        for (key, value) in [("char_gap", p.char_gap), ("line_gap", p.line_gap)] {
            if let Some(value) = value {
                data[key] = value.to_string().into();
            }
        }
        for (key, value) in
            [("boldness", p.boldness), ("skew", p.skew), ("angle", self.angle), ("distance", self.distance)]
        {
            if let Some(value) = value {
                data[key] = format!("{value:.6}").into();
            }
        }
        if let Some(index) = p.collection_number {
            data["collection"] = index.to_string().into();
        }
        data
    }
}

#[derive(Clone, Default)]
pub(super) struct Styles {
    pub items: Vec<Style>,
    pub active: usize,
}

impl Styles {
    pub fn read(data: &Value, catalog: &fonts::Catalog, system: (&str, f32), cat: &Language) -> Self {
        let mut styles = Self::default();
        let active = data["font"]["active_font"].as_str().and_then(|s| s.parse().ok()).unwrap_or(1);
        let mut first = None;
        for i in 1.. {
            let Some(section) = data.get(format!("font:{i}")) else { break };
            if let Some(mut style) = Style::read(section) {
                style.config.name = styles.unique_name(&style.config.name);
                // Original style descriptors are native to the platform. A style whose font is not installed stays in
                // the list and in the settings, as in `StyleManager::init`.
                let face = catalog.resolve(&style.config);
                if let Some(face) = face {
                    let original = style.config.path.clone();
                    let collection = style.config.properties.collection_number;
                    face.describe(&mut style.config);
                    style.config.path = original;
                    style.config.properties.collection_number = collection;
                }
                if face.is_some() && (i == active || first.is_none()) {
                    first = Some(styles.items.len());
                }
                styles.items.push(style);
            }
        }
        styles.active = first.unwrap_or(0);
        if styles.items.is_empty() {
            // `wxNORMAL_FONT` is the font of the desktop. The others take its size but not its family.
            let (own, size) = system;
            let (own, weight, slant, _) = fonts::description_parts(own, orca_model::FontSource::Linux);
            let defaults = [
                (cat.tr("NORMAL"), &[own, "Sans", "Segoe UI", "Helvetica"][..], size, weight, slant),
                (cat.tr("SMALL"), &["Sans", "Segoe UI", "Helvetica"], size - 2., 400, 0),
                (cat.tr("ITALIC"), &["Serif", "Times New Roman", "Times"], size, 400, 100),
                (cat.tr("SWISS"), &["Sans", "Arial", "Helvetica"], size, 400, 0),
                (cat.tr("MODERN"), &["Monospace", "Consolas", "Menlo"], 10., 700, 0),
            ];
            for (name, families, size, weight, slant) in defaults {
                if let Some(face) = families.iter().find_map(|family| catalog.get(family, weight, slant, 100)) {
                    let mut config = TextConfiguration { name: name.into(), size_in_mm: size, ..Default::default() };
                    face.describe(&mut config);
                    styles.items.push(Style::new(config, 1., false));
                }
            }
            if styles.items.is_empty()
                && let Some(face) = catalog.fallback(&FontProperties::default())
            {
                let mut config = TextConfiguration { name: cat.tr("Default font").into(), ..Default::default() };
                face.describe(&mut config);
                styles.items.push(Style::new(config, 1., false));
            }
        }
        styles
    }

    pub fn write(&self, data: &mut Value) {
        if let Some(sections) = data.as_object_mut() {
            sections.retain(|key, _| key.strip_prefix("font:").is_none_or(|id| id.parse::<usize>().is_err()));
        }
        data["font"]["active_font"] = (self.active + 1).to_string().into();
        for (i, style) in self.items.iter().enumerate() {
            data[format!("font:{}", i + 1)] = style.write();
        }
    }

    /// Changes the places of two styles.
    pub fn swap(&mut self, a: usize, b: usize) {
        self.items.swap(a, b);
        if self.active == a || self.active == b {
            self.active = a + b - self.active;
        }
    }

    pub fn unique_name(&self, name: &str) -> String {
        let mut candidate = name.to_owned();
        for i in 1.. {
            if self.items.iter().all(|s| s.config.name != candidate) {
                break;
            }
            candidate = format!("{name} ({i})");
        }
        candidate
    }
}

pub(super) enum Prompt {
    Rename(usize, String),
    Add(String),
    Delete(usize),
    Load(usize),
}

pub(super) enum Action {
    Load(usize),
    Save(usize),
    Rename(usize, String),
    Add(String),
    Delete(usize),
    /// The rows have other places.
    Order,
}

/// Why a name cannot be taken.
pub(super) fn name_problem(styles: &Styles, name: &str, except: Option<usize>) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("Name can't be empty.")
    } else if styles.items.iter().enumerate().any(|(i, s)| Some(i) != except && s.config.name == *name) {
        Some("Name has to be unique.")
    } else {
        None
    }
}

#[test]
fn native_style_keeps_optional_values_and_active_index() {
    let mut data = json!({
        "font": {"active_font": "2"},
        "font:1": {"name": "Outline", "descriptor": "DejaVu Sans 10", "line_height": "8.000000",
            "depth": "1.250000", "collection": "2", "per_glyph": true, "use_surface": true,
            "horizontal_align": "right", "vertical_align": "top", "char_gap": "-19",
            "line_gap": "107", "boldness": "20.000000", "skew": "0.200000",
            "distance": "0.750000", "angle": "-0.500000"},
        "font:2": {"name": "Unused", "descriptor": "DejaVu Serif 10"},
        "app": { "version": "2.5.5" },
    });
    let style = Style::read(&data["font:1"]).unwrap();
    assert_eq!(style.write(), data["font:1"]);
    let styles = Styles { items: vec![style], active: 0 };
    assert_eq!(styles.unique_name("Outline"), "Outline (1)");
    styles.write(&mut data);
    assert_eq!(data["font"]["active_font"], "1");
    assert!(data.get("font:2").is_none());
    assert_eq!(data["app"]["version"], "2.5.5");
}

#[test]
fn styles_without_an_installed_font_stay_in_the_settings() {
    let mut data = json!({
        "font": {"active_font": "2"},
        "font:1": {"name": "A", "descriptor": "Missing One 10", "line_height": "8.000000", "depth": "1.000000"},
        "font:2": {"name": "B", "descriptor": "Missing Two 10", "line_height": "9.000000", "depth": "2.000000"},
    });
    let before = data.clone();
    let cat = Language::load(std::path::Path::new("."), "en").unwrap();
    let styles = Styles::read(&data, &fonts::Catalog::default(), ("Sans", 10.), &cat);
    assert_eq!(styles.items.iter().map(|s| s.config.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);
    styles.write(&mut data);
    assert_eq!(data["font:1"], before["font:1"]);
    assert_eq!(data["font:2"], before["font:2"]);
}
