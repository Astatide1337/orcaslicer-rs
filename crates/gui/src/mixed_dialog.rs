//! MixedFilamentDialog.cpp and the project-slot writes in Plater.cpp.
use crate::publish::{chip, choices, mixed_visual, rgb};
use eframe::egui::*;
use orca_config::{DynamicConfig, Value, mixer};
use orca_presets::{PresetBundle, Result};
use std::collections::BTreeMap;

pub const MAX_SLOTS: usize = 32;
const MIN_RATIO: i32 = 10;

pub const SLOT_KEYS: &[&str] = &[
    "filament_colour",
    "filament_colour_type",
    "filament_multi_colour",
    "filament_map",
    "filament_volume_map",
    "filament_nozzle_map",
    "filament_is_mixed",
    "filament_mixed_components",
    "filament_mixed_sublayer_ratios",
    "filament_mixed_gradient",
    "filament_mixed_gradient_range",
    "filament_mixed_gradient_curve",
    "filament_mixed_gradient_per_part",
];

pub fn text<'a>(c: &'a DynamicConfig, key: &str, slot: usize) -> &'a str {
    c.strings(key).and_then(|v| v.get(slot)).map_or("", String::as_str)
}
fn flag(c: &DynamicConfig, key: &str, slot: usize) -> bool {
    c.bools(key).and_then(|v| v.get(slot)).is_some_and(|&v| v != 0)
}
pub fn put_string(config: &mut DynamicConfig, key: &str, slot: usize, value: String) {
    let mut values = config.strings(key).unwrap_or_default().to_vec();
    values.resize_with(values.len().max(slot + 1), String::new);
    values[slot] = value;
    config.insert(key, Value::Strings(values));
}
pub fn put_flag(config: &mut DynamicConfig, key: &str, slot: usize, value: bool) {
    let mut values = config.bools(key).unwrap_or_default().to_vec();
    values.resize(values.len().max(slot + 1), 0);
    values[slot] = u8::from(value);
    config.insert(key, Value::Bools(values));
}

pub struct Material<'a> {
    pub id: u32,
    pub name: &'a str,
    pub color: &'a str,
    pub kind: &'a str,
}
pub fn materials(b: &PresetBundle) -> Vec<Material<'_>> {
    b.filament_names
        .iter()
        .enumerate()
        .filter(|(i, _)| !b.is_mixed_filament(*i))
        .map(|(i, name)| {
            let preset = b.filaments.edited.as_ref().filter(|p| p.name == *name).or_else(|| b.filaments.find(name));
            let kind = preset
                .and_then(|p| p.config.strings("filament_type"))
                .and_then(|v| v.first())
                .filter(|v| !v.is_empty())
                .map_or("PLA", String::as_str);
            Material { id: i as u32 + 1, name, color: choices::color(&b.project_config, i), kind }
        })
        .collect()
}

pub struct Mixed {
    pub slot: Option<usize>,
    pub components: Vec<u32>,
    pub ratios: Vec<i32>,
    gradient: bool,
    reverse: bool,
    per_part: bool,
    curve: Vec<mixer::GradientAnchor>,
}

impl Mixed {
    pub fn new(slot: Option<usize>, b: &PresetBundle) -> Self {
        let c = &b.project_config;
        let ids = materials(b);
        let fallback = || vec![ids.first().map_or(0, |m| m.id), ids.get(1).map_or(0, |m| m.id)];
        let mut draft = Self::from_components(fallback(), vec![50, 50]);
        if let Some(i) = slot {
            draft.slot = slot;
            let components = choices::components(c, i);
            if components.len() >= 2 {
                let mut ratios: Vec<_> = text(c, "filament_mixed_sublayer_ratios", i)
                    .split(',')
                    .filter_map(|v| v.trim().parse::<f32>().ok())
                    .filter(|v| v.is_finite() && (0. ..=1.).contains(v))
                    .map(|v| (v * 100. + 0.5) as i32)
                    .collect();
                let count = components.len();
                if count != ratios.len() {
                    ratios = vec![100 / count as i32; count];
                    ratios[0] += 100 % count as i32;
                }
                draft.ratios = ratios;
                draft.components = components;
            }
            draft.gradient = choices::is_gradient(c, i);
            draft.reverse = mixer::scan_gradient_range(text(c, "filament_mixed_gradient_range", i))
                .is_some_and(|[start, end]| start <= end);
            draft.per_part = draft.gradient && flag(c, "filament_mixed_gradient_per_part", i);
            if draft.gradient {
                draft.curve = mixer::parse_gradient_curve(text(c, "filament_mixed_gradient_curve", i));
            }
        }
        draft
    }

    pub fn from_components(components: Vec<u32>, ratios: Vec<i32>) -> Self {
        Self { slot: None, components, ratios, gradient: false, reverse: false, per_part: false, curve: Vec::new() }
    }

    fn warning(&self, materials: &[Material<'_>]) -> Option<String> {
        let mut groups: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut unselected = false;
        for id in &self.components {
            if let Some(m) = materials.iter().find(|m| m.id == *id) {
                groups.entry(m.kind).or_default().push(id.to_string());
            } else {
                unselected = true;
            }
        }
        if groups.len() > 1 {
            let slots = groups
                .iter()
                .map(|(kind, slots)| format!("Slot {} ({kind})", slots.join(", ")))
                .collect::<Vec<_>>()
                .join("; ");
            return Some(format!(
                "Different filament types cannot be mixed: {slots}. Please select the same filament type."
            ));
        }
        unselected.then(|| "Please select a filament for all components".into())
    }

    fn set_ratio(&mut self, i: usize, value: i32) {
        let n = self.ratios.len();
        let value = value.clamp(MIN_RATIO, 100 - (n as i32 - 1) * MIN_RATIO);
        self.ratios[i] = value;
        let remaining = 100 - value;
        let others: Vec<_> = (0..n).filter(|&j| j != i).collect();
        let sum = others.iter().map(|&j| self.ratios[j]).sum::<i32>();
        if sum == 0 {
            let each = remaining / others.len() as i32;
            for &j in &others {
                self.ratios[j] = each;
            }
            self.ratios[*others.last().unwrap()] += remaining - each * others.len() as i32;
        } else {
            for &j in &others {
                self.ratios[j] =
                    ((f64::from(remaining) * f64::from(self.ratios[j]) / f64::from(sum)).round() as i32).max(MIN_RATIO);
            }
            let mut total: i32 = self.ratios.iter().sum();
            while total != 100 {
                let Some(j) = others
                    .iter()
                    .copied()
                    .filter(|&j| total < 100 || self.ratios[j] > MIN_RATIO)
                    .max_by_key(|&j| (self.ratios[j], std::cmp::Reverse(j)))
                else {
                    break;
                };
                let change = (100 - total).signum();
                self.ratios[j] += change;
                total += change;
            }
        }
    }

    fn range(&self) -> [f64; 2] {
        if self.reverse { [0.1, 0.9] } else { [0.9, 0.1] }
    }

    fn linear(&self) -> Vec<mixer::GradientAnchor> {
        let [start, end] = self.range();
        mixer::parse_gradient_curve(&format!("0,{start}|1,{end}"))
    }

    fn curve_text(&self) -> String {
        let default = self.linear();
        if self.components.len() != 2
            || self.curve.is_empty()
            || (self.curve.len() == 2
                && self.curve.iter().zip(default).all(|(a, b)| {
                    (a.x - b.x).abs() < 1e-4 && (a.y - b.y).abs() < 1e-4 && !a.m_in.is_finite() && !a.m_out.is_finite()
                }))
        {
            String::new()
        } else {
            mixer::serialize_gradient_curve(&self.curve)
        }
    }

    fn write(&self, c: &mut DynamicConfig, slot: usize) {
        let colors: Vec<_> =
            self.components.iter().map(|&id| choices::color(c, id.wrapping_sub(1) as usize).into()).collect();
        let blend = mixer::blend_color_multi(&colors, &self.ratios);
        let [start, end] = self.range();
        let range =
            if self.gradient && self.components.len() == 2 { format!("{start:.4},{end:.4}") } else { String::new() };
        for (key, value) in [
            ("filament_colour", blend.clone()),
            ("filament_multi_colour", blend),
            ("filament_mixed_components", mixer::format_mixed_components(&self.components)),
            ("filament_mixed_sublayer_ratios", mixer::format_mixed_ratios(&self.ratios)),
            ("filament_mixed_gradient_range", range),
            ("filament_mixed_gradient_curve", self.curve_text()),
        ] {
            put_string(c, key, slot, value);
        }
        if self.slot.is_none() {
            put_string(c, "filament_colour_type", slot, "1".into());
        }
        put_flag(c, "filament_is_mixed", slot, true);
        put_flag(c, "filament_mixed_gradient", slot, self.gradient);
        put_flag(c, "filament_mixed_gradient_per_part", slot, self.gradient && self.per_part);
    }

    pub fn save(&self, b: &mut PresetBundle) -> Result<()> {
        let available = materials(b);
        if let Some(warning) = self.warning(&available) {
            return Err(warning.into());
        }
        let slot = if let Some(slot) = self.slot {
            if !b.is_mixed_filament(slot) || slot >= b.filament_names.len() {
                return Err("The mixed filament no longer exists".into());
            }
            slot
        } else {
            if available.len() < 2 || b.filament_names.len() >= MAX_SLOTS {
                return Err("There is no available mixed filament slot".into());
            }
            let first = b.filament_names[self.components[0] as usize - 1].clone();
            let slot = b.filament_names.len();
            crate::filaments::resize(b, true)?;
            b.filament_names[slot] = first;
            slot
        };
        self.write(&mut b.project_config, slot);
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui, b: &PresetBundle) -> Option<Action> {
        ui.set_width(450.);
        ui.heading(if self.slot.is_some() { "Edit Mixed Filament" } else { "Add Mixed Filament" });
        let available = materials(b);
        let mut preview = b.project_config.clone();
        let slot = b.filament_names.len();
        self.write(&mut preview, slot);
        ui.horizontal(|ui| {
            ui.label("Effect Preview");
            chip(ui, rgb(choices::color(&preview, slot)), "");
            ui.monospace(choices::color(&preview, slot));
        });
        mixed_visual(ui, &preview, slot);
        ui.separator();
        ui.label("Select Mixed Materials");
        for i in 0..self.components.len() {
            ui.horizontal(|ui| {
                ui.label(format!("Filament {}", i + 1));
                let id = self.components[i];
                let current = available.iter().find(|m| m.id == id);
                chip(ui, rgb(current.map_or("", |m| m.color)), &id.to_string());
                ComboBox::from_id_salt(i)
                    .width(220.)
                    .selected_text(current.map_or("-- Select --", |m| m.name))
                    .show_ui(ui, |ui| {
                        for m in &available {
                            if self.components.iter().enumerate().any(|(j, id)| j != i && *id == m.id) {
                                continue;
                            }
                            if ui.selectable_label(id == m.id, format!("{} · {} ({})", m.id, m.name, m.kind)).clicked()
                            {
                                self.components[i] = m.id;
                            }
                        }
                    });
                if !self.gradient || self.components.len() != 2 {
                    let mut ratio = self.ratios[i];
                    if ui.add(DragValue::new(&mut ratio).suffix("%")).on_hover_text("Click to edit ratio").changed() {
                        self.set_ratio(i, ratio);
                    }
                }
            });
        }
        let unused = available.iter().find(|m| !self.components.contains(&m.id));
        ui.horizontal(|ui| {
            if self.components.len() == 2 {
                if ui.add_enabled(unused.is_some(), Button::new("+ Add Material")).clicked()
                    && let Some(m) = unused
                {
                    self.components.push(m.id);
                    self.ratios = vec![33, 33, 34];
                }
            } else if ui.button("- Delete Material").clicked() {
                self.components.truncate(2);
                self.ratios = vec![50, 50];
            }
        });
        if ui.checkbox(&mut self.gradient, "Gradient Effect").changed() && !self.gradient {
            self.per_part = false;
        }
        if self.gradient {
            if self.components.len() == 2 {
                self.gradient_editor(ui);
            }
            ui.checkbox(&mut self.per_part, "Enable per-part gradient effect");
        }
        let warning = self.warning(&available);
        if let Some(warning) = &warning {
            ui.colored_label(ui.visuals().warn_fg_color, warning);
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui.add_enabled(warning.is_none(), Button::new("OK")).clicked() {
                Some(Action::Save)
            } else if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                Some(Action::Cancel)
            } else if let Some(slot) = self.slot
                && ui.button("Delete mixed filament").clicked()
            {
                Some(Action::Delete(slot))
            } else {
                None
            }
        })
        .inner
    }

    fn gradient_editor(&mut self, ui: &mut Ui) {
        if ui.checkbox(&mut self.reverse, "Reverse gradient").changed() {
            for point in &mut self.curve {
                point.y = 1. - point.y;
                point.m_in = -point.m_in;
                point.m_out = -point.m_out;
            }
        }
        if self.curve.is_empty() {
            self.curve = self.linear();
        }
        let (rect, response) = ui.allocate_exact_size(vec2(420., 100.), Sense::click_and_drag());
        let mut active = response.ctx.data_mut(|d| d.get_temp::<usize>(response.id));
        let to_screen =
            |x: f64, y: f64| pos2(rect.left() + rect.width() * x as f32, rect.bottom() - rect.height() * y as f32);
        let from_screen = |pos: Pos2| {
            let x = f64::from((pos.x - rect.left()) / rect.width()).clamp(0., 1.);
            let y = f64::from((rect.bottom() - pos.y) / rect.height()).clamp(0.1, 0.9);
            (x, y)
        };
        ui.painter().rect_filled(rect, 4., ui.visuals().faint_bg_color);
        let stroke = Stroke::new(2., ui.visuals().selection.bg_fill);
        let samples = (0..=100).map(|i| {
            let x = f64::from(i) / 100.;
            to_screen(x, mixer::sample_gradient_curve(&self.curve, x))
        });
        ui.painter().add(Shape::line(samples.collect(), stroke));
        if let Some(pos) = response.interact_pointer_pos() {
            let hit = self.curve.iter().position(|p| to_screen(p.x, p.y).distance(pos) <= 10.);
            if response.drag_started() {
                active = hit;
                response.ctx.data_mut(|d| {
                    d.remove::<usize>(response.id);
                    if let Some(i) = active {
                        d.insert_temp(response.id, i);
                    }
                });
            }
            let last = self.curve.len() - 1;
            let (x, y) = from_screen(pos);
            if response.double_clicked() && hit.is_none() && x > 0.01 && x < 0.99 && self.curve.len() < 16 {
                let point = mixer::GradientAnchor { x, y, m_in: f64::NAN, m_out: f64::NAN };
                let i = self.curve.partition_point(|p| p.x < x);
                if i > 0 && i <= last && x - self.curve[i - 1].x > 0.004 && self.curve[i].x - x > 0.004 {
                    self.curve.insert(i, point);
                }
            } else if response.secondary_clicked()
                && let Some(i) = hit.filter(|&i| i > 0 && i < last)
            {
                self.curve.remove(i);
            } else if response.dragged()
                && let Some(i) = active.filter(|&i| i <= last)
            {
                if i > 0 && i < last {
                    let lo = self.curve[i - 1].x + 0.002;
                    let hi = self.curve[i + 1].x - 0.002;
                    if lo <= hi {
                        self.curve[i].x = x.clamp(lo, hi);
                    }
                }
                self.curve[i].y = y;
            }
        }
        for point in &self.curve {
            ui.painter().circle_filled(to_screen(point.x, point.y), 4., stroke.color);
        }
        ui.horizontal(|ui| {
            ui.small("Double-click to add a point · Right-click to remove");
            if ui.small_button("Reset curve").clicked() {
                self.curve = self.linear();
            }
        });
    }
}

pub enum Action {
    Save,
    Delete(usize),
    Cancel,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_gradient_with_reference_defaults_and_custom_points() {
        let mut c = DynamicConfig::default();
        c.insert("filament_colour", Value::Strings(vec!["#FF0000".into(), "#0000FF".into()]));
        let mut mix = Mixed::from_components(vec![1, 2], vec![50, 50]);
        mix.gradient = true;
        mix.per_part = true;
        mix.curve = mix.linear();
        mix.write(&mut c, 2);
        assert_eq!(text(&c, "filament_mixed_components", 2), "1,2");
        assert_eq!(text(&c, "filament_mixed_sublayer_ratios", 2), "0.5000,0.5000");
        assert_eq!(text(&c, "filament_mixed_gradient_range", 2), "0.9000,0.1000");
        assert_eq!(text(&c, "filament_mixed_gradient_curve", 2), "");
        assert!(flag(&c, "filament_mixed_gradient_per_part", 2));
        mix.curve[0].y = 0.7;
        mix.write(&mut c, 2);
        assert_eq!(text(&c, "filament_mixed_gradient_curve", 2), "0.0000,0.7000|1.0000,0.1000");
    }

    #[test]
    fn ratios_rebalance_with_minimum_and_reference_tie_order() {
        let mut mix = Mixed::from_components(vec![1, 2, 3], vec![33, 33, 34]);
        mix.set_ratio(2, 25);
        assert_eq!(mix.ratios, [37, 38, 25]);
        mix.set_ratio(0, 100);
        assert_eq!(mix.ratios, [80, 10, 10]);
    }
}
