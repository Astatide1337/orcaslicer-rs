//! `GCode::_do_export`: what templates know about the print before it starts.
use crate::exporter::{Exporter, fail, on};
use crate::layer::{bed_keys, bed_temperature};
use crate::run::Export;
use orca_config::DynamicConfig;
use orca_config::enums::{BedTempFormula, GCodeFlavor};
use orca_config::option::{Value, get_at};
use orca_config::placeholder::PlaceholderParser;
use orca_gcode::processor::short_time;
use orca_geometry::{EPSILON, Point, Polygon, Polyline, intersection_pl, union};
use orca_slicer::print::grouping::Nozzle;
use orca_slicer::print::{Print, Result};
use orca_toolpath::Flow;

/// Lists over all filaments that templates know are at least this long.
const SLOTS: usize = 64;

/// What the print begins with.
pub(crate) struct Start {
    pub filament: usize,
    pub non_support: usize,
    /// For each nozzle the first filament that it prints with, or -1.
    pub first: Vec<i32>,
    pub first_non_support: Vec<i32>,
    pub used: Vec<usize>,
    pub max_additional_fan: f32,
    pub bed_temperature: i32,
    pub nozzle_temperature: i32,
    /// Of the chamber, when the printer has to control it.
    pub chamber: Option<i32>,
}

/// The parser as applying a configuration leaves it, with what the model adds.
pub(crate) fn parser_of(print: &Print) -> PlaceholderParser {
    let settings = &print.settings;
    let mut parser = PlaceholderParser::default();
    parser.external = settings.full_config.clone();
    parser.config = DynamicConfig::default();
    parser.config.insert("version", Value::String("2.5.5".into()));
    for (key, source) in [
        ("print_preset", "print_settings_id"),
        ("filament_preset", "filament_settings_id"),
        ("printer_preset", "printer_settings_id"),
    ] {
        if let Some(value) = settings.full_config.get(source) {
            parser.config.insert(key, value.clone());
        }
    }
    if !settings.applied_before {
        parser.apply_config(&settings.filament_overrides);
    }
    parser.update_timestamp();
    parser.update_user_name();
    object_placeholders(print, &mut parser.config);
    parser
}

/// `PrintBase::update_object_placeholders`
fn object_placeholders(print: &Print, config: &mut DynamicConfig) {
    let (mut scales, mut instances) = (vec![], 0);
    let (mut first_name, mut input) = (None, String::new());
    for object in &print.model.objects {
        let mut printable = None;
        for instance in object.instances.iter().filter(|i| i.is_printable(object)) {
            printable = Some(instance);
            instances += 1;
        }
        let Some(instance) = printable else { continue };
        first_name.get_or_insert(&object.name);
        let factor = instance.transform.decompose().map_or([1.; 3], |d| d.scaling_factor());
        let percent = |i: usize| orca_config::cxx::format_g(factor[i] * 100., 17);
        scales.push(format!("x:{}% y:{}% z:{}%", percent(0), percent(1), percent(2)));
        if input.is_empty() {
            input = if object.name.is_empty() { &object.input_file } else { &object.name }.clone();
        }
    }
    config.insert("num_objects", Value::Int(scales.len() as i32));
    config.insert("num_instances", Value::Int(instances));
    config.insert("scale", Value::Strings(scales));
    config.insert("first_object_name", Value::String(first_name.cloned().unwrap_or_default()));
    if !input.is_empty() {
        let name = input.rsplit('/').next().unwrap_or_default();
        let base = name.rfind('.').map_or(name, |i| &name[..i]);
        config.insert("input_filename", Value::String(format!("{base}.gcode")));
        config.insert("input_filename_base", Value::String(base.into()));
    }
}

/// `Print::output_filename` before the print is exported: the file name that the settings ask for.
/// Numbers that the export finds are not known yet, so a template with them fails or keeps their names.
pub fn output_filename(print: &Print) -> Result<String> {
    output_filename_with_base(print, "")
}

/// Resolves the filename with a saved project's basename, when available.
pub fn output_filename_with_base(print: &Print, filename_base: &str) -> Result<String> {
    let mut known = DynamicConfig::default();
    for key in [
        "print_time",
        "normal_print_time",
        "silent_print_time",
        "used_filament",
        "extruded_volume",
        "extruded_volume_total",
        "total_cost",
        "total_weight",
        "extruded_weight_total",
        "initial_tool",
        "initial_extruder",
        "initial_no_support_extruder",
        "total_toolchanges",
        "total_wipe_tower_cost",
        "total_wipe_tower_filament",
    ] {
        known.insert(key, Value::String(format!("{{{key}}}")));
    }
    filename(print, filename_base, known)
}

/// `Print::output_filename` of an exported print: templates get the numbers of `PrintStatistics::config`.
pub fn finished_output_filename(print: &Print, export: &Export, filename_base: &str) -> Result<String> {
    filename(print, filename_base, statistics(print, export))
}

/// `PrintStatistics::config`, with the sums of `DoExport::update_print_estimated_stats`.
fn statistics(print: &Print, export: &Export) -> DynamicConfig {
    let s = &export.result.filament.usage;
    let (mut volume, mut length, mut weight, mut cost) = (0., 0., 0., 0.);
    for (&i, &v) in &s.total {
        let radius = 0.5 * f64::from(s.diameters[i]);
        let grams = v * f64::from(s.densities[i]) * 0.001;
        volume += v;
        length += v / (std::f64::consts::PI * (radius * radius));
        weight += grams;
        cost += grams * f64::from(s.costs[i]) * 0.001;
    }
    let [normal, silent] = export.result.times;
    cost += print.settings.config.time_cost * (normal / 3600.);

    let mut known = DynamicConfig::default();
    for (key, time) in [("print_time", normal), ("normal_print_time", normal), ("silent_print_time", silent)] {
        known.insert(key, Value::String(short_time(time as f32)));
    }
    for (key, value) in [
        ("used_filament", length / 1000.),
        ("extruded_volume", volume),
        ("extruded_volume_total", volume),
        ("total_cost", cost),
        ("total_weight", weight),
        ("extruded_weight_total", weight),
        ("total_wipe_tower_cost", export.usage.tower_cost),
        ("total_wipe_tower_filament", export.usage.tower),
    ] {
        known.insert(key, Value::Float(value));
    }
    for (key, value) in [
        ("total_toolchanges", export.total_toolchanges),
        ("initial_tool", export.initial_tool as i32),
        ("initial_extruder", export.initial_tool as i32),
        ("initial_no_support_extruder", export.initial_no_support_tool as i32),
    ] {
        known.insert(key, Value::Int(value));
    }
    known
}

fn filename(print: &Print, filename_base: &str, mut known: DynamicConfig) -> Result<String> {
    let mut parser = parser_of(print);
    if !filename_base.is_empty() {
        parser.config.insert("input_filename", Value::String(format!("{filename_base}.gcode")));
        parser.config.insert("input_filename_base", Value::String(filename_base.into()));
    }
    let nozzles = print.settings.config.nozzle_diameter.len() as i32;
    known.insert("num_filaments", Value::Int(nozzles));
    known.insert("num_extruders", Value::Int(nozzles));
    known.insert("plate_name", Value::String(print.settings.plate_name.clone()));
    known.insert("plate_number", Value::String(format!("{:02}", print.settings.plate_index + 1)));
    known.insert("model_name", Value::String(String::new()));
    let names = print.settings.full_config.strings("filament_settings_id").unwrap_or_default();
    let first = print.filaments(true).first().and_then(|&f| names.get(f as usize));
    let name = first.map_or("", |n| n.split('@').next().unwrap_or_default());
    known.insert("filament_name", Value::String(name.into()));

    let format = &print.settings.config.filename_format;
    let mut name = if format.is_empty() {
        parser.config.string("input_filename_base").unwrap_or_default().to_owned() + ".gcode"
    } else {
        parser.process(format, 0, Some(&known), None, None).map_err(|e| {
            orca_slicer::print::Error::Slicing(format!("Processing of the filename_format template failed.\n{e}"))
        })?
    };
    if !name.rsplit('/').next().is_some_and(|n| n.contains('.')) {
        name += ".gcode";
    }
    Ok(name)
}

/// The smallest box around some points, in millimeters.
pub(crate) fn bounds(points: impl IntoIterator<Item = [f64; 2]>) -> [[f64; 2]; 2] {
    let mut points = points.into_iter();
    let Some(first) = points.next() else { return Default::default() };
    points
        .fold([first; 2], |[min, max], p| [[min[0].min(p[0]), min[1].min(p[1])], [max[0].max(p[0]), max[1].max(p[1])]])
}
fn size([min, max]: [[f64; 2]; 2]) -> [f64; 2] {
    [max[0] - min[0], max[1] - min[1]]
}

fn closed(p: Polygon) -> Polyline {
    let first = p.points.first().copied();
    Polyline::new(p.points.into_iter().chain(first).collect())
}

impl Exporter<'_> {
    pub(crate) fn first_bed_temperature(&self, filament: usize) -> i32 {
        if self.c.bed_temperature_formula == BedTempFormula::BtfHighestTemp {
            self.highest_bed_temperature(true)
        } else {
            bed_temperature(self.c, filament, true, self.c.curr_bed_type)
        }
    }

    pub(crate) fn outer_wall_volumetric_speed(&self, filament: usize) -> Result<f32> {
        let settings = &self.print.settings;
        let (c, o, r) = (self.c, &settings.default_object_config, &settings.default_region_config);
        let limit = *get_at(&c.filament_max_volumetric_speed, self.filament_index(filament)) as f32;
        let diameter = *get_at(&c.filament_diameter, filament);
        let mut width = r.outer_wall_line_width.abs_value(diameter) as f32;
        if width == 0. {
            let fallback = o.line_width.abs_value(diameter) as f32;
            width = if fallback == 0. { diameter as f32 } else { fallback };
        }
        let extruder = self.extruder_id(filament);
        let flow = Flow::new(width, o.layer_height as f32, *get_at(&c.nozzle_diameter, extruder) as f32)?;
        let speed = *get_at(&r.outer_wall_speed, extruder) as f32;
        Ok(((f64::from(speed) * flow.mm3_per_mm()?) as f32).min(limit))
    }

    /// How often the filament changes, as the prime tower counts it when there is one.
    pub(crate) fn total_changes(&self) -> i32 {
        let tower = self.plate.tower.as_ref().map(|t| t.data.changes as i32);
        tower.unwrap_or_else(|| crate::tools::count_changes(&self.plate.tools))
    }
    pub(crate) fn primes(&self) -> bool {
        self.plate.tower.as_ref().is_some_and(|t| crate::tower_plan::primes(self.c, t.kind))
    }
    /// Next to the prime tower on the side of the middle of the bed.
    fn place_to_wait(&self) -> [f32; 2] {
        let [min, max] = self.tower().data.bounds;
        let place = self.frame().shift().map(f64::from);
        let (min, max) = ([min[0] + place[0], min[1] + place[1]], [max[0] + place[0], max[1] + place[1]]);
        let middle = |min: [f64; 2], max: [f64; 2]| [(min[0] + max[0]) / 2., (min[1] + max[1]) / 2.];
        let bed = bounds(self.c.printable_area.iter().copied());
        let center = middle(min, max);
        let x = if center[0] < middle(bed[0], bed[1])[0] { max[0] + 2. } else { min[0] - 2. };
        [self.within_shared_bed(x as f32), center[1] as f32]
    }

    /// Whether a flat print is so large that the chamber has to stay warm.
    fn holds_chamber_temperature(&self) -> Result<bool> {
        let top = self.print.objects.iter().filter_map(|o| Some(o.layers.last()?.print_z)).fold(-1., f64::max);
        if !(top > 0. && top < 0.3) {
            return Ok(false);
        }
        let limit = self.c.initial_layer_print_height + EPSILON;
        let mut area = 0.;
        for (i, o) in self.print.objects.iter().enumerate() {
            if let Some(layer) = o.layers.first().filter(|l| l.print_z < limit) {
                area += layer.lslices.iter().map(|e| e.area()).sum::<f64>();
            }
            if let Some(layer) = o.support_layers.first().filter(|l| l.print_z < limit) {
                area += layer.islands.iter().map(|e| e.area()).sum::<f64>();
            }
            for e in self.plate.brims.get(&i).into_iter().flatten() {
                area += e.covered(true, 0., self.scale)?.iter().map(|p| p.area()).sum::<f64>();
            }
        }
        area += self.plate.tower.as_ref().map_or(0., |t| t.data.footprint.area());
        Ok(area > 40000. * 1e10)
    }

    /// Whether something prints where the nozzle of some printers is watched for blobs.
    fn in_detection_zone(&self, hull: &Polygon) -> bool {
        let zone = &self.c.head_wrap_detect_zone;
        if zone.is_empty() {
            return false;
        }
        let point = |x: f64, y: f64| Point::new(self.scale.scale(x) as _, self.scale.scale(y) as _);
        let mut areas = vec![];
        for object in &self.print.objects {
            for instance in &object.instances {
                let placed = &object.model.instances[instance.instance];
                let b = object.model.instance_bounding_box(placed, false);
                areas.push(Polygon::new(vec![
                    point(b.min[0], b.min[1]),
                    point(b.max[0], b.min[1]),
                    point(b.max[0], b.max[1]),
                    point(b.min[0], b.max[1]),
                ]));
            }
        }
        areas.push(hull.clone());
        let offset = self.print.settings.origin.map(|v| f64::from(v as f32));
        let zone = Polygon::new(zone.iter().map(|p| point(p[0], p[1]) + point(offset[0], offset[1])).collect());
        let outlines: Vec<Polyline> = union(&areas).into_iter().map(closed).collect();
        !intersection_pl(&outlines[..], &[zone][..]).is_empty()
    }

    pub(crate) fn set_placeholders(&mut self, start: &Start) -> Result<()> {
        let c = self.c;
        let (print, plate, filament) = (self.print, self.plate, start.filament);
        let extruder = self.extruder_id(filament) as i32;
        let fi = self.filament_index(filament);
        let (filament_id, non_support) = (filament as i32, start.non_support as i32);
        let hotends = start.first_non_support.iter();
        let hotends = hotends.map(|f| if *f < 0 { -1 } else { self.first_hotend_id(*f as usize) }).collect();
        let non_support_hotend = self.first_hotend_id(start.non_support);
        let volume = self.outer_wall_volumetric_speed(start.non_support)?;
        let holds = self.holds_chamber_temperature()?;
        let wait = if plate.tower.is_some() { self.place_to_wait() } else { [0.; 2] };

        let mut set = DynamicConfig::default();
        let ints = [
            ("initial_tool", filament_id),
            ("initial_extruder", filament_id),
            ("initial_no_support_tool", non_support),
            ("initial_no_support_extruder", non_support),
            ("initial_no_support_hotend", non_support_hotend),
            ("current_extruder", filament_id),
            ("current_hotend", self.first_hotend_id(filament)),
            ("current_filament_id", filament_id),
            ("current_extruder_id", extruder),
            ("current_nozzle_id", self.first_nozzle_id(filament)),
            ("initial_filament_id", filament_id),
            ("initial_no_support_filament_id", non_support),
            ("initial_nozzle_id", self.first_nozzle_id(filament)),
            ("total_layer_count", self.layer_count as i32),
            ("current_object_idx", 0),
            ("total_toolchanges", self.total_changes()),
            ("num_extruders", c.nozzle_diameter.len() as i32),
            ("bed_temperature_initial_layer_single", start.bed_temperature),
            ("max_print_height", c.printable_height as i32),
            ("imex_mode_index", self.imex.index),
        ];
        ints.into_iter().for_each(|(key, value)| set.insert(key, Value::Int(value)));
        for (key, value) in [
            ("first_tools", &start.first),
            ("first_filaments", &start.first),
            ("first_non_support_tools", &start.first_non_support),
            ("first_non_support_filaments", &start.first_non_support),
            ("first_non_support_hotend", &hotends),
        ] {
            set.insert(key, Value::Ints(value.clone()));
        }
        let floats = [
            ("retraction_distance_when_cut", *get_at(&c.retraction_distances_when_cut, fi)),
            ("retraction_distance_when_ec", *get_at(&c.retraction_distances_when_ec, fi)),
            ("max_additional_fan", f64::from(start.max_additional_fan)),
            ("wipe_tower_wait_pos_x", f64::from(wait[0])),
            ("wipe_tower_wait_pos_y", f64::from(wait[1])),
            ("wipe_tower_center_pos_x", f64::from(wait[0])),
            ("wipe_tower_center_pos_y", f64::from(wait[1])),
            ("z_offset", c.z_offset),
            ("first_layer_height", c.initial_layer_print_height),
            ("outer_wall_volumetric_speed", f64::from(volume)),
        ];
        floats.into_iter().for_each(|(key, value)| set.insert(key, Value::Float(value)));
        let brand = |f: &usize| get_at(&c.filament_vendor, *f) == "Bambu Lab";
        let flexible = |f: &usize| get_at(&c.filament_type, *f) == "TPU";
        let bools = [
            ("has_wipe_tower", plate.tower.is_some()),
            ("wipe_tower_wait_pos_valid", plate.tower.is_some()),
            ("wipe_tower_center_pos_valid", plate.tower.is_some()),
            ("has_single_extruder_multi_material_priming", self.primes()),
            ("bbl_bed_temperature_gcode", false),
            ("long_retraction_when_cut", on(&c.long_retractions_when_cut, fi)),
            ("long_retraction_when_ec", on(&c.long_retractions_when_ec, fi)),
            // All filaments are always checked.
            ("enable_high_low_temp_mix", false),
            ("is_all_bbl_filament", plate.used_filaments.iter().all(brand)),
            ("has_tpu_in_first_layer", plate.first_layer_filaments.iter().any(flexible)),
            ("hold_chamber_temp_for_flat_print", holds),
        ];
        bools.into_iter().for_each(|(key, value)| set.insert(key, Value::Bool(value)));
        let plate_number = format!("{:02}", print.settings.plate_index + 1);
        for (key, value) in [
            ("bed_temperature_initial_layer_vector", ""),
            ("model_name", ""),
            ("plate_name", print.settings.plate_name.as_str()),
            ("imex_mode", self.imex.name.as_str()),
            ("imex_mode_gcode", self.imex.script.as_str()),
            ("plate_number", &plate_number),
        ] {
            set.insert(key, Value::String(value.into()));
        }
        let [bed, first_bed] = bed_keys(c.curr_bed_type).ok_or_else(|| fail("The type of the bed is not known"))?;
        for (key, source) in [
            ("temperature", "nozzle_temperature"),
            ("long_retractions_when_cut", "long_retractions_when_cut"),
            ("retraction_distances_when_ec", "retraction_distances_when_ec"),
            ("long_retractions_when_ec", "long_retractions_when_ec"),
            ("first_x_layer_fan_speed", "first_x_layer_fan_speed"),
            ("close_additional_fan_first_x_layers", "close_additional_fan_first_x_layers"),
            ("additional_fan_full_speed_layer", "additional_fan_full_speed_layer"),
            ("retract_length", "retraction_length"),
            ("bed_temperature_initial_layer", first_bed),
            ("bed_temperature", bed),
            ("chamber_temperature", "chamber_temperature"),
            ("chamber_minimal_temperature", "chamber_minimal_temperature"),
            ("first_layer_bed_temperature", first_bed),
        ] {
            set.insert(key, c.option(source).ok_or_else(|| fail(format!("No setting {source}")))?);
        }
        let nozzle_types = self.nozzle_volume_types();
        set.insert("nozzle_diameter_at_nozzle_id", Value::Floats(self.nozzle_diameters()));
        set.insert("nozzle_volume_types", Value::Strings(nozzle_types));
        let mut used = vec![0; SLOTS.max(c.filament_diameter.len())];
        start.used.iter().for_each(|f| used[*f] = 1);
        for &(head, slot) in &self.imex.heads {
            if c.physical_extruder_map.get(filament) != Some(&head)
                && let Some(entry) = slot.and_then(|i| used.get_mut(i))
            {
                *entry = 1
            }
        }
        set.insert("is_extruder_used", Value::Bools(used));
        let highest = |v: &[i32]| plate.filaments.iter().map(|f| *get_at(v, *f)).max();
        set.insert("overall_chamber_temperature", Value::Int(highest(&c.chamber_temperature).unwrap_or(0).max(0)));
        let vitrification = plate.filaments.iter().map(|f| *get_at(&c.temperature_vitrification, *f)).min();
        set.insert("min_vitrification_temperature", Value::Int(vitrification.unwrap_or(i32::MAX)));
        let exhaust = c.during_print_exhaust_fan_speed.iter().map(|v| (f64::from(*v) / 100. * 255.) as i32);
        set.insert("during_print_exhaust_fan_speed_num", Value::Ints(exhaust.collect()));
        self.set_place(&mut set);
        self.parser.parser.config.merge(&set);
        for (key, tag) in [
            ("print_time_total_sec", "@PRINT_TIME_TOTAL_SEC@"),
            ("print_time_day", "@PRINT_TIME_DAY@"),
            ("print_time_hour", "@PRINT_TIME_HOUR@"),
            ("print_time_minute", "@PRINT_TIME_MINUTE@"),
            ("print_time_sec", "@PRINT_TIME_SEC@"),
            ("used_filament_length", "@USED_FILAMENT_LENGTH@"),
            ("used_filament", "@USED_FILAMENT_LENGTH@"),
            ("print_time", "@NORMAL_PRINT_TIME@"),
            ("normal_print_time", "@NORMAL_PRINT_TIME@"),
            ("silent_print_time", "@SILENT_PRINT_TIME@"),
            ("total_weight", "@TOTAL_WEIGHT@"),
            ("total_cost", "@TOTAL_COST@"),
            ("total_wipe_tower_cost", "@TOTAL_WIPE_TOWER_COST@"),
            ("total_wipe_tower_filament", "@TOTAL_WIPE_TOWER_FILAMENT@"),
        ] {
            self.parser.parser.set_deferred(key, tag);
        }
        self.update_filament_placeholders();
        Ok(())
    }

    /// The kinds of the nozzles up to the last one in use.
    pub(crate) fn nozzle_volume_types(&self) -> Vec<String> {
        use orca_config::enums::{ConfigEnum, NozzleVolumeType};
        let Some(groups) = &self.print.settings.nozzle_groups else { return vec![] };
        let last = groups.used.iter().flat_map(|f| groups.all_of(*f)).max().unwrap_or(0);
        let volume = |i| groups.nozzles.get(i).map_or(NozzleVolumeType::Standard, |n: &Nozzle| n.volume);
        (0..=last).map(|i| NozzleVolumeType::MAP.name(volume(i) as i32).unwrap_or_default().into()).collect()
    }

    /// Where the first layer lies on the bed.
    fn set_place(&self, set: &mut DynamicConfig) {
        let (c, print, scale) = (self.c, self.print, self.scale);
        let origin = self.writer.offset;
        let mut pair = |key: &str, v: [f64; 2]| set.insert(key, Value::Floats(v.to_vec()));
        let bed = bounds(c.printable_area.iter().copied());
        pair("print_bed_min", bed[0]);
        pair("print_bed_max", bed[1]);
        pair("print_bed_size", size(bed));
        let hull = &self.plate.first_layer_hull;
        let place = |p: &Point| [scale.unscaled(p.x) - origin[0], scale.unscaled(p.y) - origin[1]];
        let points: Vec<_> = if matches!(self.calibration, Some((orca_calibration::Mode::PressurePattern, _))) {
            let [[x, y], [u, v]] = bed;
            vec![[x + 25., y + 25.], [u - 25., y + 25.], [u - 25., v - 25.], [x + 25., v - 25.]]
        } else if self.pa_line() {
            let [x, _, _, long, width] = self.line_dimensions(bed);
            let x0 = x.max(bed[0][0] + 25.);
            let x1 = (x + 40. + long + width + 24.).min(bed[1][0] - 25.);
            let y0 = bed[0][1] + 25.;
            let y1 = bed[1][1] - 25.;
            vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
        } else {
            hull.points.iter().map(place).collect()
        };
        let first = bounds(points.iter().copied());
        pair("first_layer_print_min", first[0]);
        pair("first_layer_print_max", first[1]);
        pair("first_layer_print_size", size(first));

        let margin = c.adaptive_bed_mesh_margin;
        let [low, high] = [c.bed_mesh_min, c.bed_mesh_max];
        let low = [low[0].max(first[0][0] - margin), low[1].max(first[0][1] - margin)];
        let high = [high[0].min(first[1][0] + margin), high[1].min(first[1][1] + margin)];
        pair("adaptive_bed_mesh_min", low);
        pair("adaptive_bed_mesh_max", high);
        let spans = size([low, high]);
        let mut probes: [i32; 2] = std::array::from_fn(|i| {
            let distance = c.bed_mesh_probe_distance[i].max(1.);
            ((spans[i] / distance).ceil() as i32).wrapping_add(1).max(3)
        });
        let coarse = probes[0] * probes[1] <= 6;
        if !coarse && c.gcode_flavor == GCodeFlavor::Klipper {
            probes = probes.map(|n| n.max(4));
        }
        let boxes = self.plate.first_layer_boxes.iter().filter(|b| b.defined);
        let corners = boxes.flat_map(|b| [b.min, b.max]).map(|p| [scale.unscaled(p.x), scale.unscaled(p.y)]);
        let [min, max] = bounds(corners);
        pair("first_layer_center_no_wipe_tower", [(min[0] + max[0]) / 2., (min[1] + max[1]) / 2.]);

        set.insert("bed_mesh_probe_count", Value::Ints(probes.to_vec()));
        set.insert("bed_mesh_algo", Value::String(if coarse { "lagrange" } else { "bicubic" }.into()));
        set.insert("first_layer_print_convex_hull", Value::Points(points));
        if self.pa_line() {
            set.insert("scan_first_layer", Value::Bool(false));
        }
        set.insert("in_head_wrap_detect_zone", Value::Bool(self.in_detection_zone(hull)));
        let top = print.objects.iter().flat_map(|o| &o.layers).fold(0., |z: f64, l| z.max(l.print_z));
        set.insert("max_print_z", Value::Int(top.ceil() as i32));
    }

    pub(crate) fn chamber_temperature(&self) -> Option<i32> {
        let c = self.c;
        let used = &self.plate.filaments;
        let active = c.support_chamber_temp_control && used.iter().any(|f| on(&c.activate_chamber_temp_control, *f));
        used.iter().map(|f| *get_at(&c.chamber_temperature, *f)).max().filter(|t| active && *t > 0)
    }
}

#[test]
fn filename_comes_from_the_first_instance_on_this_plate() {
    let mut print = Print::default();
    for name in ["two_hollow_squares.obj", "A.obj"] {
        let object = print.model.add_object();
        object.name = name.into();
        object.add_instance(Default::default());
    }
    print.model.objects[0].instances[0].print_volume_state = orca_model::PrintVolumeState::FullyOutside;
    let mut config = DynamicConfig::default();
    object_placeholders(&print, &mut config);
    assert_eq!(config.string("input_filename_base"), Some("A"));
    assert_eq!(config.int("num_instances"), Some(1));
}
