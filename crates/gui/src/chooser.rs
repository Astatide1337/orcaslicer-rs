//! PlaterPresetComboBox::update. Labels can collide. Always select using the
//! original preset name, including its printer suffix.
use crate::{controls, desktop::Desktop};
use orca_presets::{Kind, Preset, PresetBundle};

const PRIORITY: &[&str] = &[
    "Bambu PLA Basic",
    "Bambu PLA Matte",
    "Bambu PETG HF",
    "Bambu ABS",
    "Bambu PLA Silk",
    "Bambu PLA-CF",
    "Bambu PLA Galaxy",
    "Bambu PLA Metal",
    "Bambu PLA Marble",
    "Bambu PETG-CF",
    "Bambu PETG Translucent",
    "Bambu ABS-GF",
];
const VENDORS: &[&str] = &["", "Bambu", "Generic"];
const TYPES: &[&str] = &["PLA", "PETG", "ABS", "TPU"];

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Section {
    Project,
    User,
    System,
    Unsupported,
}
impl Section {
    fn title(self) -> &'static str {
        match self {
            Self::Project => "Project-inside presets",
            Self::User => "User presets",
            Self::System => "System presets",
            Self::Unsupported => "Unsupported presets",
        }
    }
}

pub fn label(p: &Preset) -> &str {
    if p.kind == Kind::Machine && p.vendor.is_some() {
        p.config.string("printer_model").filter(|s| !s.is_empty()).unwrap_or(&p.name)
    } else if p.alias.is_empty() {
        &p.name
    } else {
        &p.alias
    }
}

fn rank(order: &[&str], key: &str) -> usize {
    order.iter().position(|&v| v == key).unwrap_or(order.len())
}
fn priority(name: &str, vendor: &str, material: &str) -> (usize, usize, usize) {
    (rank(PRIORITY, name), rank(VENDORS, vendor), rank(TYPES, material))
}

struct Row<'a> {
    section: Section,
    group: &'a str,
    preset: &'a Preset,
    priority: (usize, usize, usize),
    sort: String,
}

fn rows<'a>(bundle: &'a PresetBundle, desktop: &Desktop, kind: Kind, selected: &str, full: bool) -> Vec<Row<'a>> {
    let collection = bundle.collection(kind);
    let mut rows = Vec::new();
    let models = desktop.config.settings["models"].as_array();
    for p in collection.presets.values() {
        if kind == Kind::Machine
            && p.vendor.is_some()
            && p.name != selected
            && let Some(installed) = models.filter(|v| !v.is_empty())
            && !installed.iter().any(|m| {
                m["vendor"].as_str() == p.vendor.as_deref()
                    && m["model"].as_str() == p.config.string("printer_model")
                    && m["nozzle_diameter"].as_str().is_some_and(|s| {
                        let mut variants = Vec::new();
                        orca_config::escape::unescape_strings(s, &mut variants)
                            && variants.iter().any(|v| Some(v.as_str()) == p.config.string("printer_variant"))
                    })
            })
        {
            continue;
        }
        if kind == Kind::Filament && p.vendor.is_some() && p.name != selected && !crate::guide::has_filament(desktop, p)
        {
            continue;
        }
        let unsupported = kind != Kind::Machine
            && bundle.printers.edited.as_ref().is_some_and(|m| !p.compatible_with(m))
            || kind == Kind::Filament && bundle.prints.edited.as_ref().is_some_and(|m| !p.compatible_with(m));
        let section = if unsupported {
            if full || !desktop.flag("show_unsupported_presets") || p.name.ends_with(" template") {
                continue;
            }
            Section::Unsupported
        } else if collection.is_embedded(&p.name) {
            Section::Project
        } else if p.vendor.is_some() {
            Section::System
        } else {
            Section::User
        };
        let first = |k| p.config.strings(k).and_then(|v| v.first()).map_or("", String::as_str);
        let vendor = match first("filament_vendor") {
            "Bambu Lab" => "Bambu",
            v => v,
        };
        let material = first("filament_type");
        let group = match (kind, section) {
            _ if full => "",
            (Kind::Filament, Section::User) => match desktop.text("group_filament_presets") {
                "0" => "Custom",
                "2" if material.is_empty() => "Unspecified",
                "3" if vendor.is_empty() => "Unspecified",
                "2" => material,
                "3" => vendor,
                _ => "",
            },
            (Kind::Filament, Section::System) => vendor,
            (Kind::Machine, Section::System) => label(p),
            _ => "",
        };
        let priority = if !full && kind == Kind::Filament && matches!(section, Section::System | Section::Unsupported) {
            priority(&p.name, vendor, material)
        } else {
            (0, 0, 0)
        };
        let sort = match (kind, section) {
            _ if full => p.name.clone(),
            (Kind::Machine, Section::System) => group.to_owned(),
            (Kind::Machine | Kind::Filament, Section::User) if group.is_empty() => label(p).to_ascii_lowercase(),
            (Kind::Filament, Section::User) => group.to_ascii_lowercase(),
            _ => String::new(),
        };
        rows.push(Row { section, group, preset: p, priority, sort });
    }
    rows.sort_by(|a, b| {
        (a.section, a.priority, a.sort.is_empty(), &a.sort).cmp(&(b.section, b.priority, b.sort.is_empty(), &b.sort))
    });
    // A vendor submenu is inserted at the first occurrence even when its
    // materials are interleaved with other brands in the priority list.
    let mut first = std::collections::BTreeMap::new();
    for (i, r) in rows.iter().enumerate() {
        first.entry((r.section, r.group)).or_insert(i);
    }
    rows.sort_by_key(|r| first[&(r.section, r.group)]);
    rows
}

/// `full` is the flat list of whole names of `TabPresetComboBox`.
pub fn picker(
    ui: &mut eframe::egui::Ui,
    bundle: &PresetBundle,
    desktop: &Desktop,
    kind: Kind,
    selected: &str,
    cat: &orca_i18n::Language,
    full: bool,
) -> Option<String> {
    let mut picked = None;
    let entries = rows(bundle, desktop, kind, selected, full);
    let mut visible = entries.as_slice();
    let mut last = None;
    while let Some(first) = visible.first() {
        let section = first.section;
        if last != Some(section) {
            controls::split(ui, cat.tr(section.title()));
            last = Some(section);
        }
        let n = visible.iter().take_while(|r| r.section == section && r.group == first.group).count();
        let (group, rest) = visible.split_at(n);
        visible = rest;
        let sub = !first.group.is_empty() && (kind != Kind::Machine || n > 1);
        let mut show = |ui: &mut eframe::egui::Ui| {
            controls::rows(ui);
            for row in group {
                let p = row.preset;
                let text = if full || sub && kind == Kind::Machine { &p.name } else { label(p) };
                let response = controls::row(ui, p.name == selected, text);
                if response.clicked() {
                    picked = Some(p.name.clone());
                    ui.close_kind(eframe::egui::UiKind::Popup);
                }
                response.on_hover_ui(|ui| {
                    ui.label(&p.name);
                    if !p.description.is_empty() {
                        ui.label(&p.description);
                    }
                });
            }
        };
        if sub {
            ui.push_id((section.title(), first.group, rest.len()), |ui| {
                let text = cat.tr(first.group);
                let arrow = eframe::egui::RichText::new("›").size(20.);
                let button = eframe::egui::Button::new(text).right_text(arrow);
                eframe::egui::containers::menu::SubMenuButton::from_button(button).ui(ui, show);
            });
        } else {
            show(ui);
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::{SubstitutionContext, SubstitutionRule, Value};

    #[test]
    fn aliases_keep_identity_and_respect_process_and_visibility() -> orca_presets::Result<()> {
        let mut b = PresetBundle::default();
        let mut d = Desktop::default();
        let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
        for (kind, name) in [
            (Kind::Process, "Fine"),
            (Kind::Filament, "PLA @One"),
            (Kind::Filament, "PLA @Two"),
            (Kind::Filament, "PLA template"),
        ] {
            let coll = b.collection_mut(kind);
            let mut p = coll.parse_user(
                kind,
                &serde_json::to_vec(&serde_json::json!({"name":name,"version":"2.5.5"}))?,
                &mut ctx,
            )?;
            p.alias = "PLA".to_owned();
            if name != "PLA @One" && kind == Kind::Filament {
                p.config.insert("compatible_prints", Value::Strings(vec!["Draft".into()]));
            }
            coll.presets.insert(name.into(), p);
        }
        b.prints.select("Fine", true)?;
        let visible = rows(&b, &d, Kind::Filament, "PLA @One", false);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].preset.name, "PLA @One");
        d.config.settings["app"]["show_unsupported_presets"] = true.into();
        let all = rows(&b, &d, Kind::Filament, "PLA @One", false);
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].preset.name, "PLA @Two");
        assert!(all[1].section == Section::Unsupported);
        assert_eq!(label(all[0].preset), label(all[1].preset));
        Ok(())
    }
}
