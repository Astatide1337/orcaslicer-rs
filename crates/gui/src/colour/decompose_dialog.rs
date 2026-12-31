//! Prepare's ColorDecomposeDialog.cpp, using the project materials and the
//! calibrated recipes shipped in the installed resources.
use super::decompose::{self, Component, Filament, Recipe, Standard};
use crate::controls::ComboBox;
use crate::mixed_dialog::{MAX_SLOTS, Material, Mixed, materials};
use crate::publish::{chip, choices, rgb};
use eframe::egui::*;
use orca_presets::{PresetBundle, Result};
use std::path::Path;

const MODES: [&str; 3] = ["Material List", "CMYW", "RYBW"];
const BASIC: &str = "PLA Basic";
const PETG: &str = "PETG Basic";

fn kind<'a>(m: &Material<'a>) -> &'a str {
    if m.name.contains("Bambu PLA Basic") {
        BASIC
    } else if m.name.contains("Bambu PETG Basic") {
        PETG
    } else {
        m.kind
    }
}

pub struct Decompose {
    slot: Option<usize>,
    target: [u8; 3],
    material: String,
    base_material: &'static str,
    mode: usize,
    recipes: [Option<Recipe>; 3],
    standards: Vec<Standard>,
    official: serde_json::Value,
    confirm: bool,
}

impl Decompose {
    pub fn new(slot: usize, bundle: &PresetBundle, root: &Path) -> Self {
        let target = decompose::rgb(choices::color(&bundle.project_config, slot)).unwrap_or([128; 3]);
        Self::for_target(Some(slot), target, bundle, root)
    }

    pub fn for_target(slot: Option<usize>, target: [u8; 3], bundle: &PresetBundle, root: &Path) -> Self {
        let filaments = materials(bundle);
        let source = filaments.iter().find(|m| Some(m.id as usize - 1) == slot);
        let material = source.or_else(|| filaments.first()).map_or("PLA", kind).into();
        let base_material = if source.is_some_and(|m| matches!(kind(m), "PETG" | PETG)) { PETG } else { BASIC };

        let standards = std::fs::read_to_string(root.join("filament_mixing/standard_color_recipes.json"))
            .map_or_else(|_| vec![], |file| decompose::standards(&file));
        let official = std::fs::read(root.join("profiles/BBL/filament/filaments_color_codes.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut dialog = Self {
            slot,
            target,
            material,
            base_material,
            mode: 0,
            recipes: [None, None, None],
            standards,
            official,
            confirm: false,
        };
        dialog.search(bundle);
        dialog
    }

    fn base_color(&self, material: &str, base: &str, fallback: &str) -> String {
        let entries = self.official["data"].as_array().into_iter().flatten();
        let matches =
            |entry: &&serde_json::Value, name| entry["fila_type"] == material && entry["fila_color_name"]["en"] == name;
        entries
            .clone()
            .find(|entry| matches(entry, base))
            .or_else(|| {
                (material == PETG && base == "Blue")
                    .then(|| entries.into_iter().find(|entry| matches(entry, "Reflex Blue")))
                    .flatten()
            })
            .and_then(|entry| entry["fila_color"][0].as_str())
            .map_or(fallback, |color| color.get(..7).unwrap_or(color))
            .to_ascii_uppercase()
    }

    fn search(&mut self, b: &PresetBundle) {
        let materials = materials(b);
        let filaments: Vec<_> = materials
            .iter()
            .filter(|m| Some(m.id as usize - 1) != self.slot)
            .map(|m| Filament { slot: m.id, color: m.color, material: kind(m), mixed: false })
            .collect();
        let enough = filaments.iter().filter(|f| decompose::material_matches(f.material, &self.material)).count() >= 2;
        self.recipes = [None, None, None];
        if enough {
            self.recipes[0] = decompose::recommend(self.target, &filaments, &self.material);
        }
        if self.material == BASIC {
            for (i, bases) in [
                [("Cyan", "#00FFFF"), ("Magenta", "#FF00FF"), ("Yellow", "#FFFF00"), ("White", "#FFFFFF")],
                [("Red", "#FF0000"), ("Yellow", "#FFFF00"), ("Blue", "#0000FF"), ("White", "#FFFFFF")],
            ]
            .into_iter()
            .enumerate()
            {
                let mode = i + 1;
                let exact = bases.iter().find_map(|(base, fallback)| {
                    let color = self.base_color(BASIC, base, fallback);
                    (decompose::rgb(&color) == Some(self.target)).then(|| Recipe {
                        color: color.clone(),
                        components: vec![Component { slot: 0, color, ratio: 100, base: (*base).into() }],
                    })
                });
                self.recipes[mode] = exact
                    .or_else(|| decompose::standard(&self.standards, self.target, MODES[mode], BASIC))
                    .or_else(|| {
                        // ColorDecomposeDialog::fallback_result truncates each averaged byte.
                        let (color, second) = if mode == 1 { ("#7FFF7F", "#00FFFF") } else { ("#7F7F7F", "#0000FF") };
                        Some(Recipe {
                            color: color.into(),
                            components: ["#FFFF00", second]
                                .into_iter()
                                .map(|color| Component { slot: 0, color: color.into(), ratio: 50, base: String::new() })
                                .collect(),
                        })
                    });
            }
        }
        if self.recipes[self.mode].is_none() {
            self.mode = self.recipes.iter().position(Option::is_some).unwrap_or(0);
        }
    }

    fn standard_slots(&self, b: &PresetBundle, recipe: &Recipe) -> Vec<(Option<u32>, String)> {
        let physical = materials(b);
        recipe
            .components
            .iter()
            .map(|c| {
                let color = self.base_color(self.base_material, &c.base, &c.color);
                let filament_id = if self.base_material == BASIC { "GFA00" } else { "GFG00" };
                let preset_name = format!("Bambu {}", self.base_material);
                let slot = physical
                    .iter()
                    .find(|m| {
                        Some(m.id as usize - 1) != self.slot
                            && decompose::rgb(m.color) == decompose::rgb(&color)
                            && (decompose::material_matches(m.kind, self.base_material)
                                || m.name.contains(&preset_name)
                                || b.filaments.find(m.name).is_some_and(|p| p.filament_id == filament_id))
                    })
                    .map(|m| m.id);
                (slot, color)
            })
            .collect()
    }

    fn preset<'a>(&self, b: &'a PresetBundle) -> Option<&'a str> {
        let name = format!("Bambu {}", self.base_material);
        let loaded_prefix = format!("{name} @BBL ");
        b.filament_names
            .get(self.slot?)
            .filter(|preset| preset.contains(&name))
            .or_else(|| b.filament_names.iter().find(|preset| preset.starts_with(&loaded_prefix)))
            .or_else(|| {
                b.filaments
                    .presets
                    .values()
                    .find(|p| {
                        p.name.starts_with(&loaded_prefix)
                            && b.printers.selected().is_ok_and(|machine| p.compatible_with(machine))
                    })
                    .map(|p| &p.name)
            })
            .map(String::as_str)
    }

    pub fn save(&self, b: &mut PresetBundle) -> Result<()> {
        let recipe = self.recipes[self.mode].as_ref().ok_or("Select a recipe")?;
        let slots = if self.mode == 0 {
            recipe.components.iter().map(|c| c.slot).collect()
        } else {
            let proposed = self.standard_slots(b, recipe);
            let preset = self.preset(b).map(str::to_owned);
            let mut slots = Vec::new();
            for (slot, color) in proposed {
                let id = if let Some(slot) = slot {
                    slot
                } else {
                    let preset = preset.as_ref().ok_or("Select a printer with a compatible Bambu Basic preset")?;
                    crate::filaments::insert_physical(b, color, Some(preset))? as u32 + 1
                };
                slots.push(id);
            }
            slots
        };
        Mixed::from_components(slots, recipe.components.iter().map(|c| c.ratio).collect()).save(b)
    }

    pub fn show(&mut self, ui: &mut Ui, b: &PresetBundle) -> Option<bool> {
        self.controls(ui, b, None)
    }

    pub fn selected_recipe(&self) -> Option<&Recipe> {
        self.recipes[self.mode].as_ref()
    }

    pub fn controls(
        &mut self,
        ui: &mut Ui,
        b: &PresetBundle,
        can_stage: Option<&dyn Fn(&Recipe) -> bool>,
    ) -> Option<bool> {
        ui.set_width(440.);
        crate::controls::title(ui, "Decompose Color");
        if self.confirm {
            ui.label("Add the missing base filaments and create the mixed filament?");
            if let Some(recipe) = self.recipes[self.mode].as_ref() {
                for (part, (slot, color)) in recipe.components.iter().zip(self.standard_slots(b, recipe)) {
                    if slot.is_none() {
                        ui.horizontal(|ui| {
                            chip(ui, rgb(&color), "");
                            ui.label(format!("{} {}", part.base, self.base_material));
                        });
                    }
                }
            }
            return ui
                .horizontal(|ui| {
                    if ui.button("Add filaments").clicked() {
                        Some(true)
                    } else {
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            self.confirm = false;
                        }
                        None
                    }
                })
                .inner;
        }
        ui.horizontal(|ui| {
            ui.label("Filament type");
            let previous = self.material.clone();
            ComboBox::from_id_salt("decompose material").selected_text(&self.material).show_ui(ui, |ui| {
                let mut seen = std::collections::BTreeSet::new();
                for m in &materials(b) {
                    if seen.insert(kind(m)) {
                        crate::controls::row_value(ui, &mut self.material, kind(m).into(), m.name);
                    }
                }
                ui.separator();
                crate::controls::row_value(ui, &mut self.material, BASIC.into(), "Bambu PLA Basic");
            });
            if previous != self.material {
                self.search(b);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Target Color");
            let [r, g, b] = self.target;
            let hex = format!("#{r:02X}{g:02X}{b:02X}");
            chip(ui, rgb(&hex), "");
            ui.monospace(hex);
        });
        ui.separator();
        ui.label("Select Color Decomposition");
        for (mode, recipe) in self.recipes.iter().enumerate() {
            let Some(recipe) = recipe else { continue };
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.mode, mode, MODES[mode]);
                for part in &recipe.components {
                    chip(ui, rgb(&part.color), &if part.slot == 0 { String::new() } else { part.slot.to_string() });
                    ui.label(format!("{}%", part.ratio));
                }
            });
        }
        let mut missing = 0;
        let mut validation = None;
        if let Some(recipe) = self.recipes[self.mode].as_ref() {
            ui.horizontal(|ui| {
                ui.label("Matched Color");
                chip(ui, rgb(&recipe.color), "");
                ui.monospace(&recipe.color);
            });
            if self.mode != 0 && can_stage.is_none() {
                missing = self.standard_slots(b, recipe).iter().filter(|(slot, _)| slot.is_none()).count();
            }
            if recipe.components.len() < 2 {
                validation = Some("This color already exists");
            } else if can_stage.map_or(b.filament_names.len() + missing + 1 > MAX_SLOTS, |fits| !fits(recipe)) {
                validation = Some("Maximum number of filaments reached");
            } else if missing > 0 && self.preset(b).is_none() {
                validation = Some("A compatible Bambu Basic preset is required");
            }
        } else {
            validation = Some("At least two filaments of the same material type are required for decomposition");
        }
        if let Some(message) = validation {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.add_enabled(validation.is_none(), Button::new("OK")).clicked() {
                if missing == 0 {
                    return Some(true);
                }
                self.confirm = true;
            }
            if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                return Some(false);
            }
            None
        })
        .inner
    }
}

#[test]
fn missing_standard_table_uses_truncated_half_blends_for_import() {
    let b = PresetBundle::default();
    let root = tempfile::tempdir().unwrap();
    let mut dialog = Decompose::for_target(None, [47, 81, 39], &b, root.path());
    dialog.material = BASIC.into();
    dialog.search(&b);
    for (mode, expected, second) in [(1, "#7FFF7F", "#00FFFF"), (2, "#7F7F7F", "#0000FF")] {
        let recipe = dialog.recipes[mode].as_ref().unwrap();
        assert_eq!(recipe.color, expected);
        assert_eq!(recipe.components.len(), 2);
        assert_eq!(recipe.components[0].color, "#FFFF00");
        assert_eq!(recipe.components[1].color, second);
        assert!(recipe.components.iter().all(|p| p.ratio == 50 && p.slot == 0));
    }
}
