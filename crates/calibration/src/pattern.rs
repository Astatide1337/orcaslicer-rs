//! Plater::_calib_pa_pattern and CalibPressureAdvancePattern in calib.cpp.
use crate::{
    Mode, Params, Project, Result,
    drawing::{BoxStyle, Drawing},
    setup::{at, fill, first, set},
};
use orca_arrange::{ArrangeParams, Bed, arrange, get_instance_arrange_poly, get_shrink_bedpts};
use orca_config::{
    DynamicConfig as Config, FloatOrPercent, Value,
    cxx::format_g,
    static_config::{PrintConfig, StaticConfig},
};
use orca_gcode::GCodeWriter;
use orca_geometry::{Point, Scale, Transformation};
use orca_model::{
    Model, ModelObject, ModelVolumeType,
    custom_gcode::{Info, Item, Type},
};
use orca_toolpath::Flow;
use std::f64::consts::FRAC_PI_4;
use std::fmt::Write;

struct Pattern {
    n: usize,
    walls: i32,
    width: f64,
    first_width: f64,
    first: f64,
    layer: f64,
    diagonal: f64,
    spacing: f64,
    shift: f64,
    length: f64,
    frame: f64,
}
impl Pattern {
    fn new(p: &Params, width: f64, first_width: f64, first: f64, layer: f64, walls: i32) -> Self {
        let n = ((p.end - p.start) / p.step + 1.).ceil() as usize;
        let gaps = f64::from(walls) - 1.;
        let diagonal = (width - layer * (1. - FRAC_PI_4)) / FRAC_PI_4.sin();
        let spacing = first_width - first * (1. - FRAC_PI_4);
        let shift = gaps * spacing + first_width + 1.;
        let length = n as f64 * (gaps * diagonal)
            + (n - 1) as f64 * (2. + width)
            + FRAC_PI_4.cos() * 30.
            + spacing * f64::from(walls)
            + shift;
        let frame = FRAC_PI_4.sin() * 30. * 2.;
        Self { n, walls, width, first_width, first, layer, diagonal, spacing, shift, length, frame }
    }
    fn digits(&self, p: &Params, accel: f64) -> usize {
        (0..self.n)
            .step_by(2)
            .map(|i| p.start + i as f64 * p.step)
            .chain([accel])
            .map(|v| format_g(v, 6).len())
            .max()
            .unwrap()
            .min(5)
    }
    fn draw(
        &self,
        c: &Config,
        p: &Params,
        object: &ModelObject,
        speed: f64,
        accel: f64,
        origin: [f64; 2],
    ) -> Result<Info> {
        let mut cfg = PrintConfig::default();
        cfg.apply(c).map_err(|e| e.to_string())?;
        let z_offset = cfg.z_offset;
        let hop = first(c, "z_hop")?;
        let nozzle = first(c, "nozzle_diameter")? as f32;
        let filament = first(c, "filament_diameter")? as f32;
        let ratio = first(c, "filament_flow_ratio")?;
        let e = |width: f64, h: f64| -> Result<f64> {
            let area = area(width, h, nozzle)?;
            Ok(area * (ratio as f32 as f64) / (std::f64::consts::PI * (filament as f64 / 2.).powi(2)))
        };
        let filament_id = usize::try_from(object.volumes[0].extruder_id(&object.config))
            .ok()
            .filter(|&id| id <= cfg.filament_diameter.len())
            .unwrap_or(0);
        let mut writer = GCodeWriter::new(cfg, vec![filament_id]);
        writer.offset = origin;
        writer.bbl = c.string("printer_model").is_some_and(|s| s.starts_with("Bambu Lab"));
        writer.set_extruder(filament_id);
        let mut d = Drawing::new(&mut writer, String::new());
        let bb = object.instance_bounding_box(object.instances.first().ok_or("Missing PA pattern instance")?, false);
        let x = bb.min[0] - 1.2;
        let y = bb.max[1] - (FRAC_PI_4.sin() * 30. + bb.size()[1] / 2.);
        let digits = self.digits(p, accel);
        let number_height = (3 * digits - 1) as f64;
        let z = self.first + z_offset;
        const START: &str = "; start pressure advance pattern for layer\n";
        const OUTER: &str = "; FEATURE: Outer wall\n";
        d.text += START;
        d.travel([x, y], "Move to start XY position");
        d.text += &d.w.travel_to_z(z, "Move to start Z position", false);
        d.text += &d.w.set_pressure_advance(p.start, -1);
        let first_speed = at(c, "initial_layer_speed", p.extruder)?;
        let frame = BoxStyle {
            width: self.first_width,
            layer: self.first,
            e: e(self.first_width, self.first)?,
            v: first_speed.trunc() * 60.,
            walls: self.walls,
            filled: false,
        };
        d.text += OUTER;
        d.backing([x, y], [self.length, self.frame], frame);
        d.text += "; FEATURE: Bottom surface\n";
        d.backing(
            [x, y + self.frame + self.spacing],
            [self.length, number_height + self.spacing + 2.],
            BoxStyle { filled: true, ..frame },
        );
        d.text += OUTER;
        let mut info = Info { mode: orca_model::custom_gcode::Mode::SingleExtruder, gcodes: vec![] };
        let normal = e(self.width, self.layer)?;
        for i in 0..4 {
            let layer = z + i as f64 * self.layer;
            if i > 0 {
                d.text += START;
                d.text += &d.w.travel_to_z(layer, "Move to layer height", false);
                d.text += &d.w.reset_e(false);
            }
            if i == 1 {
                d.text += &d.w.set_pressure_advance(p.start, -1);
                d.text += OUTER;
                let flow = speed * area(self.width, self.layer, nozzle)? * ratio;
                let labels = (0..self.n)
                    .step_by(2)
                    .map(|j| (j, p.start + j as f64 * p.step))
                    .chain([(self.n + 2, flow), (self.n + 4, accel)]);
                for (j, value) in labels {
                    let j = j as f64;
                    let mut gx =
                        x + self.shift + j * (f64::from(self.walls) - 1.) * self.diagonal + j * self.width + j * 2.;
                    gx += f64::from(self.walls) * self.diagonal / 2.;
                    gx -= (self.width + 4.) / 2.;
                    d.number_at_speed(
                        [gx, y + self.frame + 1. + self.width],
                        value,
                        self.width,
                        normal,
                        Some(digits),
                        first_speed,
                    );
                }
            }
            let (mut tx, mut ty, mut side) = (x + self.shift, y, 30.);
            if i == 0 {
                let inset = self.spacing * (f64::from(self.walls) - 1.) + self.first_width * (1. - 1. / 3.);
                let shrink = inset / FRAC_PI_4.sin();
                side -= shrink;
                tx += shrink * FRAC_PI_4.sin();
                ty += inset;
            } else {
                d.text += &d.w.set_acceleration(((accel - 1.) as u32).max(1), false);
                d.hop([x, y], "Move to starting point", layer + hop, layer);
                d.line([x, y + self.frame], normal, (speed - 1.).trunc().max(1.) * 60., "Accel/flow trick line");
                d.text += &d.w.set_acceleration(accel as u32, false);
            }
            let (sx, sy) = (tx, ty);
            d.hop([tx, ty], "Move to pattern start", layer + hop, layer);
            let feed = if i == 0 { frame.v } else { speed.trunc() * 60. };
            let amount = if i == 0 { e(self.width, self.first)? } else { normal };
            for j in 0..self.n {
                d.text += &d.w.set_pressure_advance(p.start + j as f64 * p.step, -1);
                d.text += OUTER;
                for k in 0..self.walls {
                    for sign in [1., -1.] {
                        tx += sign * FRAC_PI_4.cos() * side;
                        ty += FRAC_PI_4.sin() * side;
                        d.line([tx, ty], amount, feed, "Print pattern wall");
                    }
                    ty = sy;
                    if k + 1 < self.walls {
                        tx += self.diagonal;
                        d.hop([tx, ty], "Move to start next pattern wall", layer + hop, layer);
                    } else if j + 1 < self.n {
                        tx += 2. + self.width;
                        d.hop([tx, ty], "Move to next pattern", layer + hop, layer);
                    } else if i < 3 {
                        d.hop([sx, sy], "Move back to start position", layer + hop, layer);
                        d.text += &d.w.reset_e(false);
                    }
                }
            }
            if i == 3 {
                d.text += &d.w.reset_e(false);
                d.text += &d.w.set_pressure_advance(p.start, -1);
            }
            let _ = writeln!(d.text, "; end pressure advance pattern for layer");
            info.gcodes.push(Item {
                print_z: self.first + i as f64 * self.layer,
                kind: Type::Custom,
                extruder: 0,
                color: String::new(),
                extra: std::mem::take(&mut d.text),
            });
        }
        Ok(info)
    }
}

fn area(width: f64, h: f64, nozzle: f32) -> Result<f64> {
    Flow::new(width as f32, h as f32, nozzle).and_then(Flow::mm3_per_mm).map_err(|e| e.to_string())
}

pub fn prepare(mut c: Config, p: Params) -> Result<Project> {
    let nozzle = first(&c, "nozzle_diameter")?;
    if !nozzle.is_finite() || nozzle <= 0. {
        return Err("Invalid nozzle diameter".into());
    }
    if p.speeds.iter().chain(&p.accelerations).any(|v| !v.is_finite() || *v <= 0.) {
        return Err("Invalid pattern speed or acceleration".into());
    }
    let first_height = c.float("initial_layer_print_height").ok_or("Missing initial layer height")?;
    let layer = c.float("layer_height").ok_or("Missing layer height")?;
    let pattern = Pattern::new(&p, nozzle * 112.5 / 100., nozzle * 140. / 100., first_height, layer, 3);
    let fallback =
        |keys: [&str; 3]| keys.iter().filter_map(|k| at(&c, k, p.extruder).ok()).find(|v| *v != 0.).unwrap_or(0.);
    let accel =
        p.accelerations.iter().copied().reduce(f64::max).unwrap_or_else(|| {
            fallback(["outer_wall_acceleration", "inner_wall_acceleration", "default_acceleration"])
        });
    let jerk = fallback(["outer_wall_jerk", "inner_wall_jerk", "default_jerk"]);
    let mut speeds = p.speeds.clone();
    let mut accels = p.accelerations.clone();
    if accels.is_empty() {
        accels.push(accel);
    }
    if speeds.is_empty() {
        let limit = first(&c, "filament_max_volumetric_speed")? / area(pattern.width, layer, nozzle as f32)?;
        speeds.push(first(&c, "outer_wall_speed")?.max(100.).min(limit).floor());
    }
    if speeds.len() == 1 {
        fill(&mut c, "outer_wall_speed", speeds[0]);
    }
    for key in ["filament_retract_when_changing_layer", "filament_wipe", "wipe", "retract_when_changing_layer"] {
        fill(&mut c, key, 0.);
    }
    fill(&mut c, "outer_wall_acceleration", accel);
    if crate::dialog::junction(&c) {
        fill(&mut c, "default_junction_deviation", 0.);
    } else if at(&c, "default_jerk", p.extruder)? > 0. {
        for key in
            ["default_jerk", "outer_wall_jerk", "inner_wall_jerk", "top_surface_jerk", "infill_jerk", "travel_jerk"]
        {
            fill(&mut c, key, jerk);
        }
    }
    set(
        &mut c,
        &[
            ("overhang_reverse", "0"),
            ("precise_z_height", "0"),
            ("wipe_inward", "0"),
            ("resonance_avoidance", "0"),
            ("print_sequence", "by layer"),
            ("skirt_loops", "0"),
            ("wall_loops", "3"),
            ("brim_type", "no_brim"),
            ("enable_wrapping_detection", "0"),
        ],
    )?;
    fill(&mut c, "initial_layer_speed", 30.);
    for (key, value) in [("line_width", pattern.width), ("initial_layer_line_width", pattern.first_width)] {
        c.insert(key, Value::FloatOrPercent(FloatOrPercent::new(value, false)));
    }
    let Some(Value::Points(points)) = c.get("printable_area").map(|v| &v.value) else {
        return Err("Missing printable area".into());
    };
    let scale = Scale::Standard;
    let params = ArrangeParams::default();
    let pts = points.iter().map(|&[x, y]| Point::new_scale(scale, x, y)).collect::<Vec<_>>();
    let bounds = orca_geometry::BoundingBox::from_points(&pts, false);
    let side = 0.1 * scale.unscaled(bounds.size().x.max(bounds.size().y));
    let mut model = Model::default();
    let cube = model.add_object();
    cube.name = "Cube".into();
    cube.add_volume(orca_mesh::its_make_cube(side, side, side), ModelVolumeType::ModelPart).name = cube.name.clone();
    cube.translate([-side / 2.; 3]);
    cube.config.insert("extruder", Value::Int(1));
    cube.add_instance(Transformation::default());
    let center = bounds.center();
    cube.translate_instances([scale.unscaled(center.x), scale.unscaled(center.y), 0.]);
    cube.ensure_on_bed(false);
    let digits = pattern.digits(&p, accel);
    let label = (3 * digits - 1) as f64;
    let z = first_height + 3. * layer;
    let resize = |o: &mut ModelObject, size: [f64; 3]| {
        let raw = o.raw_bounding_box().unwrap().size();
        o.scale(std::array::from_fn(|i| size[i] / raw[i]));
    };
    resize(cube, [pattern.length + 4., pattern.frame + label + 2. + pattern.first_width + 4., z]);
    let item = get_instance_arrange_poly(cube, &cube.instances[0], scale).map_err(|e| format!("{e:?}"))?;
    let count = speeds.len().saturating_mul(accels.len());
    let mut items = vec![item; count];
    let bed = Bed::from_points(get_shrink_bedpts(pts, &params), scale);
    arrange(&mut items, &[], &bed, &params, &mut ());
    resize(cube, [5., 5., z]);
    let prototype = cube.clone();
    let mut object_plates = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let plate = usize::try_from(item.bed_idx).map_err(|_| "Pressure pattern exceeds the printable area")?;
        object_plates.push(plate);
        let (speed, accel) = (speeds[idx % speeds.len()], accels[idx / speeds.len()]);
        if idx > 0 {
            model.objects.push(prototype.duplicate());
        }
        let obj = &mut model.objects[idx];
        obj.name = format!("pa_pattern_{}_{}", speed as i32, accel as i32);
        for (key, values, value) in [("outer_wall_speed", &speeds, speed), ("outer_wall_acceleration", &accels, accel)]
        {
            if values.len() > 1 {
                obj.config.set(key, Value::Floats(vec![value])).map_err(|e| e.to_string())?;
            }
        }
        obj.instances[0].transform.set_offset([
            scale.unscaled(item.translation.x) + (-pattern.length / 2. + 2.5 + 1.2),
            scale.unscaled(item.translation.y) + (-label / 2. - 1.),
            z / 2.,
        ]);
        obj.ensure_on_bed(false);
    }
    for plate in 0..=object_plates.iter().copied().max().unwrap_or(0) {
        let objects = model.objects.iter().zip(&object_plates).filter(|(_, i)| **i == plate).map(|(o, _)| o);
        model.plates_custom_gcodes.insert(plate, pattern_gcode(objects, &c, &p, [0.; 2])?);
    }
    model.custom_gcode = model.plates_custom_gcodes[&0].clone();
    Ok(Project { model, object_plates, settings: c, mode: Some(Mode::PressurePattern), params: p })
}

// Plater::_calib_pa_pattern_gen_gcode refreshes the pattern from the current
// handle positions and their object/volume settings immediately before slicing.
pub fn refresh_pressure_pattern(model: &mut Model, c: &Config, p: &Params) -> Result<()> {
    refresh_pressure_pattern_on_plate(model, c, p, 0, [0.; 2])
}

pub fn refresh_pressure_pattern_on_plate(
    model: &mut Model,
    c: &Config,
    p: &Params,
    plate: usize,
    origin: [f64; 2],
) -> Result<()> {
    let merged = pattern_gcode(model.objects.iter(), c, p, origin)?;
    model.plates_custom_gcodes.insert(plate, merged.clone());
    model.custom_gcode = merged;
    Ok(())
}

fn pattern_gcode<'a>(
    objects: impl Iterator<Item = &'a ModelObject>,
    c: &Config,
    p: &Params,
    origin: [f64; 2],
) -> Result<Info> {
    if p.step <= 0. || p.end < p.start || !(0. ..=1e6).contains(&((p.end - p.start) / p.step)) {
        return Err("Invalid pressure pattern range".into());
    }
    let mut merged = Info::default();
    for obj in objects {
        let mut config = c.clone();
        config.apply(&obj.config, true).map_err(|e| e.to_string())?;
        let volume = obj.volumes.first().ok_or("Missing PA pattern volume")?;
        config.apply(&volume.config, true).map_err(|e| e.to_string())?;
        let nozzle = first(&config, "nozzle_diameter")?;
        let first_height = config.float("initial_layer_print_height").ok_or("Missing initial layer height")?;
        let layer = config.float("layer_height").ok_or("Missing layer height")?;
        let width = |key, nozzle: f64| match config.get(key).map(|v| &v.value) {
            Some(Value::FloatOrPercent(v)) if v.abs_value(nozzle) > 0. => v.abs_value(nozzle),
            _ => f64::from(Flow::auto_extrusion_width(orca_toolpath::FlowRole::ExternalPerimeter, nozzle as f32)),
        };
        let walls = config.int("wall_loops").ok_or("Missing wall count")?;
        // PrintConfig.cpp bounds wall_loops before it drives nested drawing loops.
        if !(0..=1000).contains(&walls) {
            return Err("Invalid pressure pattern wall count".into());
        }
        let pattern = Pattern::new(
            p,
            width("line_width", nozzle),
            width("initial_layer_line_width", at(&config, "nozzle_diameter", p.extruder)?),
            first_height,
            layer,
            walls,
        );
        let speed = at(&config, "outer_wall_speed", p.extruder)?;
        let accel = at(&config, "outer_wall_acceleration", p.extruder)?;
        let info = pattern.draw(&config, p, obj, speed, accel, origin)?;
        if merged.gcodes.is_empty() {
            merged = info;
        } else {
            for (layer, other) in merged.gcodes.iter_mut().zip(info.gcodes) {
                layer.extra += &other.extra;
            }
        }
    }
    Ok(merged)
}
