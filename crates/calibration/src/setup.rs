//! Plater.cpp, calibration commands. Input is a full preset bundle.
use super::{
    Mode::{self, *},
    Params, Project, Result,
    model::{cut, load},
};
use orca_config::{
    DynamicConfig as Config, FloatOrPercent, SubstitutionContext, SubstitutionRule, Value,
    enums::{ConfigEnum, ExtruderType, GCodeFlavor, NozzleVolumeType},
    option::get_at,
    variants::{Columns, FILAMENT, PROCESS},
};
use orca_geometry::EPSILON;
use orca_toolpath::{Flow, FlowRole};

pub(crate) fn set(c: &mut Config, items: &[(&str, &str)]) -> Result<()> {
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Disable);
    for &(k, v) in items {
        c.set_deserialize(k, v, &mut ctx).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn first(c: &Config, k: &str) -> Result<f64> {
    at(c, k, 0)
}

pub(crate) fn at(c: &Config, k: &str, i: usize) -> Result<f64> {
    c.floats(k).filter(|v| !v.is_empty()).map(|v| *get_at(v, i)).ok_or_else(|| format!("Missing {k}"))
}
// CalibUtils.cpp uses the chosen variant of the edited filament preset and
// uses the logical extruder ID only for process options.
pub(crate) fn speed_columns(c: &Config) -> impl Iterator<Item = (usize, usize)> + '_ {
    let count = c.floats("nozzle_diameter").map_or(0, |v| v.len());
    (0..count).map(|i| {
        let enum_at = |key| c.enums(key).filter(|v| !v.is_empty()).map_or(0, |v| *get_at(v, i));
        let drive = ExtruderType::from_i32(enum_at("extruder_type")).unwrap_or(ExtruderType::DirectDrive);
        let volume = NozzleVolumeType::from_i32(enum_at("nozzle_volume_type")).unwrap_or(NozzleVolumeType::Standard);
        let column = |kind| c.get_index_for_extruder(i as i32 + 1, kind, drive, volume, 1).unwrap_or(0);
        (column(PROCESS), column(Columns { id: "", ..FILAMENT }))
    })
}
pub(crate) fn fill(c: &mut Config, k: &str, x: f64) {
    if let Some(opt) = c.get_mut(k) {
        match &mut opt.value {
            Value::Floats(v) => v.fill(x),
            Value::Ints(v) => v.fill(x as i32),
            Value::Bools(v) => v.fill(x as u8),
            _ => {}
        }
    }
}
fn min_height(c: &mut Config, h: f64) {
    if let Some(Value::Floats(v)) = c.get_mut("max_layer_height").map(|o| &mut o.value) {
        for x in v {
            *x = x.max(h)
        }
    }
}
fn shell(c: &mut Config, walls: i32, bottom: i32) {
    c.insert("wall_loops", Value::Int(walls));
    c.insert("top_shell_layers", Value::Int(0));
    c.insert("bottom_shell_layers", Value::Int(bottom));
    c.insert("sparse_infill_density", Value::Percent(0.));
}
fn brim(c: &mut Config, kind: &str, width: f64) -> Result<()> {
    set(c, &[("brim_type", kind), ("brim_object_gap", "0")])?;
    c.insert("brim_width", Value::Float(width));
    Ok(())
}

fn motion(c: &mut Config, mode: Mode, p: &Params) -> Result<()> {
    let flavor = c.enumeration::<GCodeFlavor>("gcode_flavor");
    let corner = mode == Cornering;
    if flavor == Some(GCodeFlavor::MarlinFirmware) && first(c, "machine_max_junction_deviation")? > 0. {
        let key = "machine_max_junction_deviation";
        c.insert(key, Value::Floats(vec![if corner { p.end } else { first(c, key)?.max(0.25) }]));
        fill(c, "default_junction_deviation", 0.);
    } else {
        let jerk = if flavor == Some(GCodeFlavor::Klipper) { 5. } else { 10. };
        for key in ["machine_max_jerk_x", "machine_max_jerk_y"] {
            c.insert(key, Value::Floats(vec![if corner { p.end } else { first(c, key)?.max(jerk) }]));
        }
        fill(c, "default_jerk", 0.);
    }
    // zero_pressure_advance_where_disabled
    if let (Some(Value::Bools(enabled)), Some(pa), Some(Value::Bools(adaptive))) = (
        c.get("enable_pressure_advance").map(|o| &o.value),
        c.floats("pressure_advance"),
        c.get("adaptive_pressure_advance").map(|o| &o.value),
    ) && !pa.is_empty()
        && !adaptive.is_empty()
    {
        let (mut pa, mut adaptive) = (pa.to_vec(), adaptive.clone());
        pa.resize(enabled.len().max(pa.len()), pa[0]);
        adaptive.resize(enabled.len().max(adaptive.len()), adaptive[0]);
        for (i, &on) in enabled.iter().enumerate() {
            if on == 0 {
                pa[i] = 0.;
                adaptive[i] = 0;
            }
        }
        c.insert("enable_pressure_advance", Value::Bools(vec![1; enabled.len()]));
        c.insert("pressure_advance", Value::Floats(pa));
        c.insert("adaptive_pressure_advance", Value::Bools(adaptive));
    }
    c.insert("input_shaping_emit", Value::Bool(corner));
    if corner {
        set(c, &[("input_shaping_type", "Disable")])?;
        c.insert(
            "filament_max_volumetric_speed",
            Value::Floats(vec![first(c, "filament_max_volumetric_speed")?.max(200.)]),
        );
    } else {
        set(c, &[("accel_to_decel_enable", "1"), ("accel_to_decel_factor", "100%")])?;
    }
    if mode == Frequency {
        c.insert("layer_height", Value::Float(0.2));
    }
    set(
        c,
        &[
            ("slow_down_min_speed", "0"),
            ("slow_down_for_layer_cooling", "0"),
            ("spiral_mode_smooth", "0"),
            ("bottom_surface_pattern", "rectilinear"),
        ],
    )?;
    let speed = first(c, "machine_max_speed_x")?.min(first(c, "machine_max_speed_y")?);
    let accel = first(c, "machine_max_acceleration_extruding")?;
    fill(c, "outer_wall_speed", speed);
    fill(c, "default_acceleration", accel);
    fill(c, "outer_wall_acceleration", accel);
    Ok(())
}

pub fn prepare(mode: Mode, presets: &Config, mut p: Params) -> Result<Project> {
    if presets.enumeration::<GCodeFlavor>("gcode_flavor") == Some(GCodeFlavor::RepRapFirmware)
        && matches!(mode, Frequency | Damping)
    {
        p.frequency_y = p.frequency_x;
    }
    mode.validate(presets, &p)?;
    if matches!(mode, PressureLine | PressurePattern) && crate::belt::tilt(presets).is_some() {
        return Err("PA Line and PA Pattern tests are not enabled yet on belt printers.\nPlease use the PA Tower method instead.".into());
    }
    if ![p.start, p.end, p.step, p.vfa_layer_height]
        .into_iter()
        .chain(p.frequency_x)
        .chain(p.frequency_y)
        .all(f64::is_finite)
        || (matches!(mode, PressureTower | PressureLine | PressurePattern | VolumetricSpeed | Retraction | Vfa)
            && (p.step <= 0. || p.end < p.start || (p.end - p.start) / p.step > 1e6))
    {
        return Err("Invalid calibration range".into());
    }
    let mut settings = presets.clone();
    let c = &mut settings;
    let Some(Value::Points(points)) = c.get("printable_area").map(|v| &v.value) else {
        return Err("Missing printable area".into());
    };
    let bounds =
        |i: usize| points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), pt| (a.min(pt[i]), b.max(pt[i])));
    let ((left, right), (front, back)) = (bounds(0), bounds(1));
    if right - left <= 10. || back <= front {
        return Err("Invalid printable area".into());
    }
    if mode == PressurePattern {
        return crate::pattern::prepare(settings, p);
    }

    let n = if matches!(mode, Temperature | Vfa) {
        c.floats("nozzle_diameter")
            .and_then(|v| v.get(p.extruder).or(v.last()))
            .copied()
            .filter(|n| n.is_finite() && *n > 0.)
            .unwrap_or(0.4)
    } else {
        let n = first(c, "nozzle_diameter")?;
        if !n.is_finite() || n <= 0. {
            return Err("Invalid nozzle diameter".into());
        }
        n
    };
    let center = [(left + right) / 2., (front + back) / 2., 0.];
    if mode == Temperature && c.bool("belt_printer") == Some(true) {
        return crate::belt::temperature(settings, p, center, n);
    }
    let mut model = load(mode, p.test_model, center)?;
    let o = &mut model.objects[0];
    if matches!(mode, Frequency | Damping | Cornering) && p.test_model == 0 && crate::belt::tilt(c).is_some() {
        o.rotate(std::f64::consts::PI, orca_geometry::Axis::Z);
    }
    c.insert("resonance_avoidance", Value::Bool(false));
    if matches!(mode, PressureTower | Temperature | Retraction | VolumetricSpeed | Vfa) {
        c.insert("enable_wrapping_detection", Value::Bool(false));
    }
    let steps = (p.end - p.start) / p.step;
    match mode {
        PressurePattern => unreachable!(),
        PressureLine => set(c, &[("overhang_reverse", "0"), ("precise_z_height", "0"), ("wipe_inward", "0")])?,
        PressureTower => {
            set(
                c,
                &[
                    ("overhang_reverse", "0"),
                    ("precise_z_height", "0"),
                    ("wipe_inward", "0"),
                    ("slow_down_layer_time", "1"),
                    ("max_volumetric_extrusion_rate_slope", "0"),
                ],
            )?;
            let width = match c.get("line_width").map(|v| &v.value) {
                Some(Value::FloatOrPercent(w)) => w.abs_value(n as f32 as f64) as f32,
                _ => 0.,
            };
            let width = if width > 0. { width } else { Flow::auto_extrusion_width(FlowRole::Perimeter, n as f32) };
            let height = c.float("layer_height").ok_or("Missing layer height")?;
            let area =
                Flow::new(width, height as f32, n as f32).and_then(Flow::mm3_per_mm).map_err(|e| e.to_string())?;
            let speeds = speed_columns(c)
                .map(|(process, filament)| Ok((process, at(c, "filament_max_volumetric_speed", filament)? / area)))
                .collect::<Result<Vec<_>>>()?;
            for key in ["outer_wall_speed", "inner_wall_speed"] {
                if let Some(Value::Floats(values)) = c.get_mut(key).map(|o| &mut o.value) {
                    for &(column, speed) in &speeds {
                        if let Some(value) = values.get_mut(column) {
                            *value = speed;
                        }
                    }
                }
            }
            shell(&mut o.config, 2, 0);
            brim(&mut o.config, "brim_ears", 6.)?;
            set(
                &mut o.config,
                &[
                    ("alternate_extra_wall", "0"),
                    ("seam_position", "back"),
                    ("brim_ears_max_angle", "135"),
                    ("seam_slope_type", "none"),
                ],
            )?;
            cut(o, steps.ceil() + 1., false)?;
        }
        Temperature => {
            let blocks = ((500. - p.end) / 5. + 1.).round();
            if blocks > 0. {
                cut(o, blocks * 10. - EPSILON, false)?
            }
            let base = ((500. - p.start) / 5.).round();
            if base > 0. {
                cut(o, base * 10. + EPSILON, true)?
            }
            if p.nozzle_based_resize {
                if (n / 0.4 - 1.).abs() > EPSILON {
                    o.scale([n / 0.4; 3]);
                }
                c.insert("initial_layer_print_height", Value::Float(n / 2.));
                o.config.insert("layer_height", Value::Float(n / 2.));
            }
            o.ensure_on_bed(false);
            for k in ["nozzle_temperature_initial_layer", "nozzle_temperature"] {
                fill(c, k, p.start.round())
            }
            brim(&mut o.config, "outer_only", 5.)?;
            set(
                &mut o.config,
                &[
                    ("alternate_extra_wall", "0"),
                    ("seam_slope_type", "none"),
                    ("overhang_reverse", "0"),
                    ("precise_z_height", "0"),
                ],
            )?;
        }
        VolumetricSpeed => {
            let scale = (right - left - 10.) / o.bounding_box_exact().size()[0];
            if scale < 1. {
                o.scale([scale, 1., 1.]);
            }
            let (w, h) = (n * 1.75, n * 0.8);
            min_height(c, h);
            fill(c, "filament_max_volumetric_speed", first(c, "filament_max_volumetric_speed")?.max(200.));
            set(
                c,
                &[
                    ("slow_down_layer_time", "0"),
                    ("timelapse_type", "0"),
                    ("spiral_mode", "1"),
                    ("spiral_starting_flow_ratio", "1"),
                    ("max_volumetric_extrusion_rate_slope", "0"),
                ],
            )?;
            shell(&mut o.config, 1, 0);
            set(
                &mut o.config,
                &[("enable_overhang_speed", "0"), ("alternate_extra_wall", "0"), ("precise_z_height", "0")],
            )?;
            o.config.insert("outer_wall_line_width", Value::FloatOrPercent(FloatOrPercent::new(w, false)));
            o.config.insert("layer_height", Value::Float(h));
            brim(&mut o.config, "outer_and_inner", 5.)?;
            cut(o, (p.end - p.start + 1.) / p.step, false)?;
            let area = Flow::new(w as f32, h as f32, n as f32).and_then(Flow::mm3_per_mm).map_err(|e| e.to_string())?
                * first(c, "filament_flow_ratio")?;
            if area <= 0. {
                return Err("Invalid flow ratio".into());
            }
            p.start /= area;
            p.end /= area;
            p.step /= area;
        }
        Retraction => {
            let h = if n as f32 <= 0.1 {
                0.05f32
            } else if n as f32 <= 0.2 {
                0.1
            } else {
                0.2
            } as f64;
            min_height(c, h);
            set(c, &[("wipe_inward", "0"), ("use_firmware_retraction", "0")])?;
            shell(&mut o.config, 2, 3);
            c.insert("initial_layer_print_height", Value::Float(h));
            o.config.insert("layer_height", Value::Float(h));
            set(
                &mut o.config,
                &[
                    ("alternate_extra_wall", "0"),
                    ("seam_position", "aligned"),
                    ("wall_sequence", "inner wall/outer wall"),
                    ("overhang_reverse", "0"),
                    ("precise_z_height", "0"),
                    ("seam_slope_type", "none"),
                ],
            )?;
            cut(o, 1.4 + steps - EPSILON, false)?;
        }
        Vfa | Frequency | Damping | Cornering => {
            if mode == Vfa {
                cut(o, 5. * (steps + 1.) - EPSILON, false)?;
                if p.nozzle_based_resize {
                    if p.vfa_layer_height <= 0. {
                        p.vfa_layer_height = n / 2.;
                    }
                    let (xy, z) = (n / 0.4, 25. * p.vfa_layer_height / 5.);
                    if (xy - 1.).abs() > EPSILON || (z - 1.).abs() > EPSILON {
                        o.scale([xy, xy, z]);
                    }
                    c.insert("initial_layer_print_height", Value::Float(p.vfa_layer_height));
                    o.config.insert("layer_height", Value::Float(p.vfa_layer_height));
                } else {
                    p.vfa_layer_height = 0.;
                }
                o.ensure_on_bed(false);
                c.insert("alternate_extra_wall", Value::Bool(false));
            } else {
                motion(c, mode, &p)?;
            }
            shell(c, 1, 1);
            fill(c, "enable_overhang_speed", 0.);
            set(
                c,
                &[
                    ("slow_down_layer_time", "0"),
                    ("timelapse_type", "0"),
                    ("detect_thin_wall", "0"),
                    ("spiral_mode", "1"),
                    ("precise_z_height", "0"),
                ],
            )?;
            brim(&mut o.config, "outer_only", 3.)?;
        }
    }
    crate::belt::apply(c, &mut model)?;
    Ok(Project { model, object_plates: vec![], settings, mode: Some(mode), params: p })
}

macro_rules! commands {
    ($($name:ident => $mode:ident),*) => {$(
        pub fn $name(presets:&Config,params:Params)->Result<Project>{prepare($mode,presets,params)}
    )*}
}
commands!(pressure_pattern=>PressurePattern,pressure_line=>PressureLine,pressure_tower=>PressureTower,temperature=>Temperature,max_volumetric_speed=>VolumetricSpeed,
    retraction=>Retraction,vfa=>Vfa,input_shaping_frequency=>Frequency,input_shaping_damping=>Damping,cornering=>Cornering);
