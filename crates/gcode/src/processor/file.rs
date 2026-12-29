use super::*;
use crate::{GCodeError, GCodeReader};
use orca_config::{
    DynamicConfig, SubstitutionContext, SubstitutionRule, enums::GCodeFlavor::*, static_config::StaticConfig,
};
use std::path::Path;

impl GCodeProcessor {
    pub fn process_file(path: &Path) -> Result<ProcessorResult, GCodeError> {
        Self::process_file_with_cancel(path, || Ok(()))
    }
    pub fn process_file_with_cancel(
        path: &Path,
        mut cancel: impl FnMut() -> Result<(), GCodeError>,
    ) -> Result<ProcessorResult, GCodeError> {
        let bytes = std::fs::read(path).map_err(|e| GCodeError(e.to_string()))?;
        // Only these producer names are enabled in the 2.5.5 table.
        let orca = bytes.split(|&b| b == b'\n').any(|line| {
            let s = String::from_utf8_lossy(line);
            s.trim_start().strip_prefix(';').is_some_and(|c| c.contains("OrcaSlicer") || c.contains("BambuStudio"))
        });
        let mut config = PrintConfig::default();
        let mut dynamic = DynamicConfig::default();
        if orca {
            dynamic
                .load_gcode(&bytes, &mut SubstitutionContext::new(SubstitutionRule::EnableSilent))
                .and_then(|()| config.apply(&dynamic))
                .map_err(|e| GCodeError(e.to_string()))?;
            config.filament_map.resize(config.filament_colour.len(), 1);
            let n = config.filament_diameter.len();
            config.filament_density.resize(n, 1.245);
            config.filament_cost.resize(n, 29.99);
            config.required_nozzle_HRC.resize(n, 0);
            config.temperature_vitrification.resize(n, 0);
        } else {
            config.gcode_flavor = RepRapSprinter;
            config.filament_diameter = vec![1.75; 5];
            config.filament_density = vec![1.245; 5];
            config.filament_cost = vec![29.99; 5];
            config.initial_layer_print_height = 0.;
        }
        drop(bytes);
        let bbl = config.printer_model.is_empty() || config.printer_model.starts_with("Bambu Lab");
        let mut p = Self::with_printer(config, bbl);
        if orca {
            p.result.settings.load(&dynamic);
            if dynamic.bool("single_extruder_multi_material") == Some(true) {
                p.config.extruder_offset.truncate(1);
            } else {
                p.status.file_offsets_by_filament = true;
            }
            let map = &p.config.filament_map;
            let base = i32::from(map.iter().all(|&x| x >= 1));
            let first: Vec<_> = map.iter().map(|&n| (n - base).max(0) as usize).collect();
            p.result.nozzle_group = Some(NozzleGroup {
                extruders: (0..=first.iter().copied().max().unwrap_or(0)).map(|n| (n, n)).collect(),
                first,
                ..Default::default()
            });
        }
        if !orca {
            p.result.settings = PreviewSettings { required_nozzle_hrc: vec![0; 5], ..Default::default() };
        }
        if orca && p.config.gcode_flavor == RepRapFirmware {
            // Unlike a new export, a file of this kind is read without the limits of the machine.
            let c = PrintConfig { gcode_flavor: RepRapFirmware, ..Default::default() };
            p.limits = std::array::from_fn(|i| Limits::new(&c, i));
        }
        p.result.filename = path.to_owned();
        p.status.unknown_file = !orca;
        for (i, l) in p.limits.iter_mut().enumerate() {
            if !orca {
                l.extrusion = 0.;
                l.travel = 0.;
                l.retract = 0.;
                l.max = [0.; 3];
                continue;
            }
            let c = &p.config;
            let t = if matches!(c.gcode_flavor, MarlinLegacy | Klipper) {
                l.max[0]
            } else if c.gcode_flavor == MarlinFirmware {
                *get_at(&c.machine_max_acceleration_travel, i) as f32
            } else {
                *get_at(&PrintConfig::default().machine_max_acceleration_travel, i) as f32
            };
            l.max[2] = t;
            l.travel = if t > 0. { t } else { 1250. };
        }
        let mut reader = GCodeReader::new(&p.config);
        let mut error = None;
        p.result.lines_ends = reader
            .parse_file_raw(path, |r, line| {
                if (p.status.line + 1).is_multiple_of(10000)
                    && let Err(e) = cancel()
                {
                    error = Some(e);
                    r.quit_parsing();
                    return;
                }
                p.process_line(line);
            })
            .map_err(|e| GCodeError(e.to_string()))?;
        if let Some(e) = error {
            return Err(e);
        }
        Ok(p.finalize())
    }
}
