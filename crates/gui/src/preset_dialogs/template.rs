//! "Create from Template" of `CreatePrinterPresetDialog`: the filament and process presets of a new
//! printer made from resources/profiles_template.
use eframe::egui::*;
use orca_config::{DynamicConfig, FloatOrPercent, SubstitutionContext, SubstitutionRule, Value};
use orca_presets::{Kind, Preset, PresetBundle, PresetCollection, Result};
use std::{collections::BTreeSet, path::Path};

/// The line widths that `generate_process_presets_data` sets to the nozzle diameter.
const WIDTHS: [&str; 8] = [
    "line_width",
    "initial_layer_line_width",
    "outer_wall_line_width",
    "inner_wall_line_width",
    "top_surface_line_width",
    "sparse_infill_line_width",
    "internal_solid_infill_line_width",
    "support_line_width",
];

pub(super) struct Templates {
    bundle: PresetBundle,
    pub filaments: BTreeSet<String>,
    pub processes: BTreeSet<String>,
}

impl Templates {
    pub fn load(resources: &Path) -> Result<Self> {
        let mut context = SubstitutionContext::new(SubstitutionRule::EnableSilent);
        let bundle =
            PresetBundle::load_vendors(&resources.join("profiles_template"), &["Template".into()], &mut context)?;
        Ok(Self { bundle, filaments: Default::default(), processes: Default::default() })
    }
    pub fn draw(&mut self, ui: &mut Ui, cat: &orca_i18n::Language) {
        let Self { bundle, filaments, processes } = self;
        ScrollArea::vertical().max_height(260.).show(ui, |ui| {
            for (title, collection, chosen) in [
                ("Filament Preset Template", &bundle.filaments, filaments),
                ("Process Preset Template", &bundle.prints, processes),
            ] {
                ui.label(cat.tr(title));
                Grid::new(title).num_columns(3).show(ui, |ui| {
                    for (i, preset) in collection.ordered().enumerate() {
                        let mut on = chosen.contains(&preset.name);
                        if crate::controls::tick(ui, &mut on, &preset.name).changed() {
                            if on {
                                chosen.insert(preset.name.clone());
                            } else {
                                chosen.remove(&preset.name);
                            }
                        }
                        if i % 3 == 2 {
                            ui.end_row();
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui.link(cat.tr("Select All")).clicked() {
                        chosen.extend(collection.ordered().map(|p| p.name.clone()));
                    }
                    if ui.link(cat.tr("Deselect All")).clicked() {
                        chosen.clear();
                    }
                });
            }
        });
    }
    /// `clone_presets_for_printer`: the chosen templates under their names for `printer`.
    pub fn presets(&self, printer: &str, nozzle: f64) -> Result<Vec<(String, Preset)>> {
        if self.filaments.is_empty() {
            return Err("You need to select at least one filament preset.".into());
        }
        if self.processes.is_empty() {
            return Err("You need to select at least one process preset.".into());
        }
        let chosen = |collection: &PresetCollection, names: &BTreeSet<String>| {
            collection.ordered().filter(|p| names.contains(&p.name)).cloned().collect::<Vec<_>>()
        };
        let mut out = vec![];
        for mut preset in chosen(&self.bundle.filaments, &self.filaments)
            .into_iter()
            .chain(chosen(&self.bundle.prints, &self.processes))
        {
            let prefix = preset.name.split(" @").next().unwrap_or_default().replace('/', "-");
            let name = format!("{prefix} @{printer}");
            preset.name = name.clone();
            preset.vendor = None;
            preset.alias = prefix;
            preset.renamed_from.clear();
            preset.excluded_from.clear();
            preset.setting_id.clear();
            let c = &mut preset.config;
            c.insert("inherits", Value::String(String::new()));
            c.insert("compatible_printers", Value::Strings(vec![printer.into()]));
            if preset.kind == Kind::Filament {
                c.insert("filament_settings_id", Value::Strings(vec![name.clone()]));
            } else {
                c.insert("print_settings_id", Value::String(name.clone()));
                fit_process(c, nozzle)?;
            }
            out.push((name, preset));
        }
        Ok(out)
    }
}

/// `generate_process_presets_data`, which keeps the diameter as a `float`.
fn fit_process(c: &mut DynamicConfig, nozzle: f64) -> Result<()> {
    let float = f64::from(nozzle as f32);
    for key in ["layer_height", "initial_layer_print_height"] {
        c.set(key, Value::Float(nozzle / 2.))?;
    }
    for key in WIDTHS {
        // A width given in percent stays one.
        let percent = matches!(c.get(key).map(|o| &o.value), Some(Value::FloatOrPercent(v)) if v.percent);
        c.set(key, Value::FloatOrPercent(FloatOrPercent { value: nozzle, percent }))?;
    }
    for (key, least) in [("wall_loops", 2), ("top_shell_layers", 5), ("bottom_shell_layers", 3)] {
        let count = (f64::from(least) * 0.4 / float).ceil() as i32;
        c.set(key, Value::Int(count.max(least)))?;
    }
    Ok(())
}
