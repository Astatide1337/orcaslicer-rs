//! Plater::calib_flowrate, adjust_settings_for_flowrate_calib and CalibUtils.cpp.
use crate::{
    Project, Result,
    setup::{at, first, set, speed_columns},
};
use orca_config::{DynamicConfig, FloatOrPercent, Value};
use orca_geometry::{EPSILON, Transformation};
use orca_project::{LoadStrategy, read_archive};
use orca_toolpath::Flow;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default)]
pub enum Pass {
    Coarse,
    Fine,
    #[default]
    Yolo,
    Perfectionist,
}
#[derive(Clone, Copy, Debug, Default)]
pub enum Pattern {
    #[default]
    ArchimedeanChords,
    Monotonic,
}
impl Pass {
    pub fn name(self) -> &'static str {
        match self {
            Self::Coarse => "Flowrate Test - Pass1",
            Self::Fine => "Flowrate Test - Pass2",
            Self::Yolo => "Orca YOLO Flow Calibration",
            Self::Perfectionist => "Orca YOLO Flow Calibration - Perfectionist version",
        }
    }
    pub fn file(self) -> &'static str {
        match self {
            Self::Coarse => "flowrate-test-pass1.3mf",
            Self::Fine => "flowrate-test-pass2.3mf",
            Self::Yolo => "Orca-LinearFlow.3mf",
            Self::Perfectionist => "Orca-LinearFlow_fine.3mf",
        }
    }
}

/// Load the original calibration 3MF from the application's resources directory.
pub fn flowrate(resources: &Path, c: &DynamicConfig, pass: Pass, pattern: Pattern) -> Result<Project> {
    let path = resources.join("calib/filament_flow").join(pass.file());
    let mut model = read_archive(&path, LoadStrategy::LOAD_MODEL | LoadStrategy::ADD_DEFAULT_INSTANCES)
        .map_err(|e| e.to_string())?
        .model;
    if model.objects.is_empty() {
        return Err("Empty calibration model".into());
    }
    for o in &mut model.objects {
        o.ensure_on_bed(false);
    }
    let Some(Value::Points(area)) = c.get("printable_area").map(|o| &o.value) else {
        return Err("Missing printable area".into());
    };
    let center = model.bounding_box_exact().center();
    let mut shift = [0.; 3];
    for i in 0..2 {
        let (lo, hi) = area.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p[i]), hi.max(p[i])));
        if hi <= lo {
            return Err("Invalid printable area".into());
        }
        shift[i] = (lo + hi) / 2. - center[i];
    }
    if shift[0].abs() >= EPSILON || shift[1].abs() >= EPSILON {
        for o in &mut model.objects {
            o.translate_instances(shift);
        }
    }
    let nozzle = first(c, "nozzle_diameter")? as f32;
    let height = nozzle as f64 / 2.;
    let initial = c.float("initial_layer_print_height").ok_or("Missing first layer height")?.max(height);
    let xy = (nozzle as f64 / 0.6) as f32 as f64;
    let xy = if xy > 1.2 { xy } else { 1. };
    let z = ((initial + 9. * height) / 2.) as f32 as f64;
    let pivot = model.bounding_box_exact().center();
    let mut scale = Transformation::default();
    scale.set_scaling_factor([xy, xy, z]);
    scale.set_offset(pivot);
    let mut offset = Transformation::default();
    offset.set_offset(pivot.map(|v| -v));
    let scale = scale.compose(offset);
    let ratio = first(c, "filament_flow_ratio")?;
    if ratio <= 0. {
        return Err("Invalid filament flow ratio".into());
    }
    let width = nozzle * 1.2;
    let area = Flow::new(width, height as f32, nozzle).and_then(Flow::mm3_per_mm).map_err(|e| e.to_string())?;
    let variants = c.enums("nozzle_volume_type").map_or(1, |v| v.len().max(1));
    let caps = speed_columns(c)
        .map(|(process, filament)| {
            let flow = at(c, "filament_flow_ratio", filament)?;
            let max = at(c, "filament_max_volumetric_speed", filament)?
                / match pass {
                    Pass::Coarse => area * 1.2,
                    Pass::Fine => area,
                    Pass::Yolo => area * (flow + 0.05) / flow,
                    Pass::Perfectionist => area * (flow + 0.035) / flow,
                };
            Ok((process, max))
        })
        .collect::<Result<Vec<_>>>()?;
    let speeds = ["internal_solid_infill_speed", "top_surface_speed"].map(|key| -> Result<_> {
        let mut values = Vec::with_capacity(caps.len() * variants);
        for &(process, max) in &caps {
            let speed = at(c, key, process)?;
            // std::min leaves a nil process override in the first operand.
            let speed = if max < speed { max } else { speed };
            values.extend(std::iter::repeat_n(speed.floor(), variants));
        }
        Ok((key, values))
    });
    let [internal, top] = speeds;
    let speeds = [internal?, top?];
    let pattern = match pattern {
        Pattern::ArchimedeanChords => "archimedeanchords",
        Pattern::Monotonic => "monotonic",
    };
    for o in &mut model.objects {
        for i in &mut o.instances {
            i.transform = scale.compose(i.transform);
        }
        o.ensure_on_bed(false);
        let cfg = &mut o.config;
        set(
            cfg,
            &[
                ("wall_loops", "1"),
                ("only_one_wall_top", "1"),
                ("thick_internal_bridges", "0"),
                ("enable_extra_bridge_layer", "disabled"),
                ("internal_bridge_density", "100%"),
                ("sparse_infill_density", "35%"),
                ("min_width_top_surface", "100%"),
                ("bottom_shell_layers", "2"),
                ("top_shell_layers", "5"),
                ("top_shell_thickness", "0"),
                ("bottom_shell_thickness", "0"),
                ("detect_thin_wall", "1"),
                ("filter_out_gap_fill", "0"),
                ("sparse_infill_pattern", "rectilinear"),
                ("fill_multiline", "1"),
                ("top_surface_pattern", pattern),
                ("infill_direction", "45"),
                ("solid_infill_direction", "135"),
                ("center_of_surface_pattern", "each_surface"),
                ("separated_infills", "0"),
                ("align_infill_direction_to_model", "1"),
                ("ironing_type", "no ironing"),
                ("seam_slope_type", "none"),
                ("gap_fill_target", "nowhere"),
                ("calib_flowrate_topinfill_special_order", "1"),
                ("top_surface_fill_order", "default"),
            ],
        )?;
        for key in ["top_surface_line_width", "internal_solid_infill_line_width"] {
            cfg.insert(key, Value::FloatOrPercent(FloatOrPercent::new(width as f64, false)));
        }
        let key = "top_solid_infill_flow_ratio";
        cfg.set(key, Value::Floats(vec![1.; cfg.floats(key).map_or(1, |v| v.len())])).map_err(|e| e.to_string())?;
        for (key, values) in &speeds {
            cfg.set(key, Value::Floats(values.clone())).map_err(|e| e.to_string())?;
        }
        let suffix = o.name.get(9..).ok_or("Invalid flow model name")?;
        let modifier = suffix.replacen('m', "-", 1).parse::<f32>().unwrap_or(1.);
        let value = match pass {
            Pass::Yolo | Pass::Perfectionist => (ratio + modifier as f64) / ratio,
            _ => (1. + modifier / 100.) as f64,
        };
        cfg.insert("print_flow_ratio", Value::Float(value));
    }
    let mut settings = c.clone();
    set(
        &mut settings,
        &[
            ("max_volumetric_extrusion_rate_slope", "0"),
            ("alternate_extra_wall", "0"),
            ("reduce_crossing_wall", "1"),
            ("enable_wrapping_detection", "0"),
            ("resonance_avoidance", "0"),
        ],
    )?;
    settings.insert("layer_height", Value::Float(height));
    settings.insert("initial_layer_print_height", Value::Float(initial));
    crate::belt::apply(&mut settings, &mut model)?;
    Ok(Project { model, object_plates: vec![], settings, mode: None, params: Default::default() })
}
