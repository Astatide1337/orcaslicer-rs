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
            for i in 0..n {
                ui.push_id(i, |ui| {
                    if crate::colour::button(ui, &b.project_config, i)
                        .on_hover_text(format!("{} {}", self.cat.tr("Filament"), i + 1))
                        .clicked()
                    {
                        match crate::colour::Picker::open(
                            &self.root,
                            &mut self.desktop,
                            &b.project_config,
                            i,
                            self.editor.revision,
                        ) {
                            Ok(picker) => self.settings.profiles.picker = Some(picker),
                            Err(e) => self.message = e.to_string(),
                        }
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
            if ui.add_enabled(n > 1, Button::new(self.cat.tr("Flushing volumes"))).clicked() {
                self.settings.profiles.flush = true;
            }
        });
        if changed {
            b.project_config.insert("filament_colour", Value::Strings(colors));
        }
        if let Some(mut picker) = self.settings.profiles.picker.take() {
            match picker.show(ui.ctx(), &self.cat, &mut self.desktop, &mut b.project_config, self.editor.revision) {
                Ok(None) => self.settings.profiles.picker = Some(picker),
                Ok(Some(applied)) => changed |= applied,
                Err(e) => self.message = e.to_string(),
            }
        }
        if changed && let Err(e) = self.refresh_profiles() {
            self.message = e.to_string();
        }
    }
    pub fn flush_dialog(&mut self, ctx: &Context) {
        if !self.settings.profiles.flush {
            return;
        }
        let Some(b) = self.settings.bundle.as_mut() else { return };
        let n = b.filament_names.len();
        if n == 0 {
            return;
        }
        let Some(matrix) = b.project_config.floats("flush_volumes_matrix") else { return };
        let mut values = ctx
            .data_mut(|d| d.get_temp::<Vec<f64>>(Id::new("pending flush")))
            .filter(|v| v.len() == matrix.len())
            .unwrap_or_else(|| matrix.to_vec());
        let colors = b.project_config.strings("filament_colour").unwrap_or_default();
        let multiplier_id = Id::new("flush-multipliers");
        let mut multipliers = ctx
            .data_mut(|d| d.get_temp::<Vec<f64>>(multiplier_id))
            .unwrap_or_else(|| b.project_config.floats("flush_multiplier").unwrap_or_default().to_vec());
        multipliers.resize(values.len() / (n * n), 1.);
        let mut answer = None;
        let modal = Modal::new(Id::new("flush")).show(ctx, |ui| {
            ui.heading(self.cat.tr("Flushing volumes"));
            if ui.add_enabled(colors.len() == n, Button::new(self.cat.tr("Re-calculate"))).clicked() {
                recalculate(&self.root, &self.editor.scene.config, colors, &mut values);
            }
            ScrollArea::both().max_height(430.).max_width(640.).show(ui, |ui| {
                for (i, m) in values.chunks_exact_mut(n * n).enumerate() {
                    ui.label(format!("{} {} (mm³)", self.cat.tr("Extruder"), i + 1));
                    ui.horizontal(|ui| {
                        ui.label(self.cat.tr("Multiplier"));
                        ui.add(DragValue::new(&mut multipliers[i]).speed(0.01).range(0.0..=3.));
                    });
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
                if ui.button(self.cat.tr("OK")).clicked() {
                    answer = Some(true);
                }
                if ui.button(self.cat.tr("Cancel")).clicked() {
                    answer = Some(false);
                }
            });
        });
        if modal.should_close() {
            answer = Some(false)
        }
        let id = Id::new("pending flush");
        if let Some(save) = answer {
            self.settings.profiles.flush = false;
            ctx.data_mut(|d| {
                d.remove::<Vec<f64>>(id);
                d.remove::<Vec<f64>>(multiplier_id);
            });
            if save {
                b.project_config.insert("flush_multiplier", Value::Floats(multipliers));
                b.project_config.insert("flush_volumes_matrix", Value::Floats(values));
                if let Err(e) = self.refresh_profiles() {
                    self.message = e.to_string();
                }
            }
        } else {
            ctx.data_mut(|d| {
                d.insert_temp(id, values);
                d.insert_temp(multiplier_id, multipliers);
            });
        }
    }
}

/// Sidebar::auto_calc_flushing_volumes_internal. Matrix rows are source filaments.
fn recalculate(root: &std::path::Path, c: &orca_config::DynamicConfig, colors: &[String], values: &mut [f64]) {
    use orca_config::flush::{FLUSH_VOLUME_TO_SUPPORT, FlushVolumes, MIN_FLUSH_VOLUME_FROM_SUPPORT, parse_color4};
    let n = colors.len();
    if n == 0 {
        return;
    }
    let colors: Vec<_> = colors.iter().map(|v| parse_color4(v)).collect();
    let support = |i: usize| c.bools("filament_is_support").and_then(|v| v.get(i)) == Some(&1);
    let mixed = |i: usize| c.bools("filament_is_mixed").and_then(|v| v.get(i)) == Some(&1);
    for (nozzle, m) in values.chunks_exact_mut(n * n).enumerate() {
        let min = c.min_flush_volumes(nozzle);
        let dataset = c.ints("nozzle_flush_dataset").and_then(|v| v.get(nozzle)).copied().unwrap_or_default();
        let calculator = FlushVolumes::new(root, dataset);
        for (from, row) in m.chunks_exact_mut(n).enumerate() {
            for (to, value) in row.iter_mut().enumerate() {
                if from == to || mixed(from) || mixed(to) {
                    continue;
                }
                *value = if support(to) {
                    FLUSH_VOLUME_TO_SUPPORT
                } else {
                    let volume =
                        calculator.volume(colors[from], colors[to], min.get(from).copied().unwrap_or_default());
                    if support(from) { volume.max(MIN_FLUSH_VOLUME_FROM_SUPPORT) } else { volume }
                }
                .into();
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recalculation_obeys_support_and_preserves_mixed() {
        let mut c = orca_config::DynamicConfig::full_print_config();
        c.insert("filament_is_support", Value::Bools(vec![0, 1, 0]));
        c.insert("filament_is_mixed", Value::Bools(vec![0, 0, 1]));
        let mut m = [0., 1., 2., 3., 0., 4., 5., 6., 0.];
        let original = m;
        recalculate(std::path::Path::new("."), &c, &["#ffffff".into(), "#000000".into(), "#223344".into()], &mut m);
        assert_eq!(m[1], f64::from(orca_config::flush::FLUSH_VOLUME_TO_SUPPORT));
        assert!(m[3] >= f64::from(orca_config::flush::MIN_FLUSH_VOLUME_FROM_SUPPORT));
        for i in [0, 2, 4, 5, 6, 7, 8] {
            assert_eq!(m[i], original[i]);
        }
    }
}
