//! Multi-material rows and flushing volumes. The matrix is nozzle-major,
//! then source and destination material, as in PresetBundle::resize_flush.
use crate::App;
use eframe::egui::*;
use orca_config::Value;
use orca_presets::{PresetBundle, Result};

pub fn resize(b: &mut PresetBundle, add: bool) -> Result<()> {
    let n = b.filament_names.len();
    let machine = &b.printers.selected()?.config;
    let nozzles = machine.floats("nozzle_diameter").map_or(1, |v| v.len().max(1));
    let required = if machine.bool("single_extruder_multi_material") == Some(false) { nozzles } else { 1 };
    if add {
        let last = b.filament_names.last().ok_or("Select a filament")?.clone();
        b.filament_names.push(last);
    } else {
        if n <= required {
            return Err("At least one filament per extruder is required".into());
        }
        b.filament_names.pop();
        if !b.filament_names.contains(&b.filaments.selected()?.name) {
            b.filaments.select(&b.filament_names[0], true)?;
        }
    }
    let count = b.filament_names.len();
    for key in [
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
    ] {
        if let Some(opt) = b.project_config.get_mut(key).filter(|o| o.len() == Some(n)) {
            opt.resize(count, None)?;
        }
    }
    b.resize_flush(nozzles, (!add).then_some(n - 1));
    Ok(())
}

impl App {
    pub fn filament_controls(&mut self, ui: &mut Ui) {
        let Some(b) = self.settings.bundle.as_mut() else { return };
        let n = b.filament_names.len();
        let mut colors = b.project_config.strings("filament_colour").unwrap_or_default().to_vec();
        colors.resize(n, "#26A69A".into());
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for (i, color) in colors.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    let [r, g, b, _] = orca_config::flush::parse_color4(color);
                    let mut rgb = [r, g, b];
                    if ui
                        .color_edit_button_srgb(&mut rgb)
                        .on_hover_text(format!("{} {}", self.cat.gettext("Filament"), i + 1))
                        .changed()
                    {
                        *color = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
                        changed = true;
                    }
                });
            }
            for (label, add) in [("+", true), ("−", false)] {
                if ui.add_enabled(add || n > 1, Button::new(label)).clicked() {
                    match resize(b, add) {
                        Ok(()) => {
                            self.settings.profiles.filament =
                                self.settings.profiles.filament.min(b.filament_names.len() - 1);
                            changed = true;
                            colors.resize(b.filament_names.len(), "#26A69A".into());
                        }
                        Err(e) => self.message = e.to_string(),
                    }
                }
            }
            if ui.add_enabled(n > 1, Button::new(self.cat.gettext("Flushing volumes"))).clicked() {
                self.settings.profiles.flush = true;
            }
        });
        if changed {
            b.project_config.insert("filament_colour", Value::Strings(colors));
            if let Err(e) = self.refresh_profiles() {
                self.message = e.to_string();
            }
        }
    }
    pub fn flush_dialog(&mut self, ctx: &Context) {
        if !self.settings.profiles.flush {
            return;
        }
        let Some(b) = self.settings.bundle.as_mut() else { return };
        let n = b.filament_names.len();
        let Some(matrix) = b.project_config.floats("flush_volumes_matrix") else { return };
        let mut values = ctx
            .data_mut(|d| d.get_temp::<Vec<f64>>(Id::new("pending flush")))
            .filter(|v| v.len() == matrix.len())
            .unwrap_or_else(|| matrix.to_vec());
        let mut answer = None;
        Modal::new(Id::new("flush")).show(ctx, |ui| {
            ui.heading(self.cat.gettext("Flushing volumes"));
            ScrollArea::both().max_height(430.).max_width(640.).show(ui, |ui| {
                for (i, m) in values.chunks_exact_mut(n * n).enumerate() {
                    ui.label(format!("{} {} (mm³)", self.cat.gettext("Extruder"), i + 1));
                    Grid::new(("matrix", i)).show(ui, |ui| {
                        ui.label("↘");
                        for j in 0..n {
                            ui.label((j + 1).to_string());
                        }
                        ui.end_row();
                        for (from, row) in m.chunks_exact_mut(n).enumerate() {
                            ui.label((from + 1).to_string());
                            for (to, v) in row.iter_mut().enumerate() {
                                ui.add_enabled(from != to, DragValue::new(v).range(0.0..=999.));
                            }
                            ui.end_row();
                        }
                    });
                }
            });
            ui.horizontal(|ui| {
                if ui.button(self.cat.gettext("OK")).clicked() {
                    answer = Some(true);
                }
                if ui.button(self.cat.gettext("Cancel")).clicked() {
                    answer = Some(false);
                }
            });
        });
        let id = Id::new("pending flush");
        if let Some(save) = answer {
            self.settings.profiles.flush = false;
            ctx.data_mut(|d| d.remove::<Vec<f64>>(id));
            if save {
                b.project_config.insert("flush_volumes_matrix", Value::Floats(values));
                if let Err(e) = self.refresh_profiles() {
                    self.message = e.to_string();
                }
            }
        } else {
            ctx.data_mut(|d| d.insert_temp(id, values));
        }
    }
}
