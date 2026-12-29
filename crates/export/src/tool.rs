//! GCode.cpp: selecting a filament, and what follows from the layer that prints.
use crate::exporter::{Exporter, fail, on};
use orca_config::DynamicConfig;
use orca_config::option::{Value, get_at};
use orca_gcode::LiftType;
use orca_gcode::extents::InternalRegions;
use orca_gcode::processor::scan::last_z;
use orca_geometry::EPSILON;
use orca_seams::travel::{Around, Dimensions};
use orca_slicer::print::{Print, Result};
use orca_toolpath::ExtrusionRole;

/// How a change of the filament differs from a plain one.
#[derive(Clone, Copy, Default)]
pub(crate) struct ChangeOptions {
    /// No layer is being printed.
    pub between_objects: bool,
    /// Prints with this temperature instead of the one from the settings.
    pub temperature: Option<i32>,
    /// The prime tower waits for the temperature, so it only begins to heat here.
    pub defer_wait: bool,
}

impl Exporter<'_> {
    /// The mean nozzle of the filaments of an object, for layers without walls.
    pub(crate) fn fallback_spacing(&self, object: usize) -> f32 {
        let count = self.c.filament_diameter.len();
        let filaments = self.print.objects[object].object_filaments(count, self.print.has_brim());
        let scaled = |f: &u32| self.scale.scale(*get_at(&self.c.nozzle_diameter, *f as usize)) as f32;
        filaments.iter().map(scaled).sum::<f32>() / filaments.len() as f32
    }

    /// Travels go around the current layer from now on. `start` forgets the boundaries of the last one.
    pub(crate) fn follow_layer(&mut self, start: bool) -> Result<()> {
        let Some(current) = self.current else { return Ok(()) };
        if self.c.reduce_infill_retraction {
            let key = current.layer.map(|l| (current.object, l.id));
            if self.internal_regions.as_ref().map(|r| r.0) != key {
                self.internal_regions = current.layer.zip(key).map(|(layer, key)| {
                    (key, InternalRegions::new(layer.regions.iter().flat_map(|r| &r.slices.surfaces)))
                });
            }
        }
        if !self.c.reduce_crossing_wall {
            return Ok(());
        }
        let object = &self.print.objects[current.object];
        let fallback = self.fallback_spacing(current.object);
        let (around, dimensions) = match current.layer {
            Some(layer) => {
                (Around::Layer(layer), Dimensions::for_layer(&self.print.settings, object, layer, fallback)?)
            }
            None => (
                Around::Support(
                    object,
                    current.print_z,
                    current.support.and_then(|s| s.tree.as_ref()).map_or(&[], |t| &t.lslices),
                ),
                Dimensions { spacing: fallback, outer_width: fallback },
            ),
        };
        if start {
            self.planner.start(around, dimensions).map_err(|e| fail(format!("{e:?}")))
        } else {
            self.planner.move_to(around, dimensions);
            Ok(())
        }
    }

    /// The hotend that a filament prints with, counted over all extruders.
    pub(crate) fn nozzle_id(&self, filament: usize) -> i32 {
        let Some(groups) = &self.print.settings.nozzle_groups else { return self.extruder_id(filament) as i32 };
        let row = usize::try_from(self.layer_index).map_or(&groups.map[..], |layer| groups.row(layer));
        match row.get(filament) {
            Some(nozzle) => *nozzle as i32,
            None if !groups.layers.is_empty() => -1,
            None => self.extruder_id(filament) as i32,
        }
    }
    /// The hotend that a filament prints with first.
    pub(crate) fn first_nozzle_id(&self, filament: usize) -> i32 {
        let groups = self.print.settings.nozzle_groups.as_ref();
        groups.and_then(|g| g.first_of(filament)).unwrap_or_else(|| self.extruder_id(filament)) as i32
    }
    pub(crate) fn nozzle_diameters(&self) -> Vec<f64> {
        let groups = self.print.settings.nozzle_groups.as_ref();
        groups.map_or(vec![], |g| g.nozzles.iter().map(|n| n.diameter).collect())
    }

    /// The same for templates. Bambu Lab printers take a number as a wish for a hotend of their choice.
    pub(crate) fn hotend_id(&self, filament: usize) -> i32 {
        match self.bbl() {
            true if self.moves() => self.nozzle_id(filament),
            true => -1,
            false => self.extruder_id(filament) as i32,
        }
    }
    pub(crate) fn first_hotend_id(&self, filament: usize) -> i32 {
        if self.bbl() && self.moves() { self.first_nozzle_id(filament) } else { self.hotend_id(filament) }
    }
    /// Whether filaments change their nozzles during the print.
    fn moves(&self) -> bool {
        self.print.settings.nozzle_groups.as_ref().is_some_and(|g| g.moves)
    }

    /// Lists with one value for each filament, whatever nozzle it is on.
    pub(crate) fn update_filament_placeholders(&mut self) {
        let c = self.c;
        let count = c.filament_type.len();
        if count == 0 {
            return;
        }
        let columns: Vec<usize> = (0..count).map(|f| self.filament_index(f)).collect();
        fn each<T: Clone>(v: &[T], columns: &[usize]) -> Vec<T> {
            columns.iter().map(|i| get_at(v, *i).clone()).collect()
        }
        let fast = c.prime_volume_mode == orca_config::enums::PrimeVolumeMode::Fast;
        let high = each(&c.nozzle_temperature_range_high, &columns);
        let mut flush_speed = each(&c.filament_flush_volumetric_speed, &columns);
        let mut flush_temperature =
            each(if fast { &c.filament_flush_temp_fast } else { &c.filament_flush_temp }, &columns);
        for i in 0..count {
            if flush_speed[i] == 0. {
                flush_speed[i] = *get_at(&c.filament_max_volumetric_speed, columns[i]);
            }
            if flush_temperature[i] == 0 {
                flush_temperature[i] = high[i];
            }
        }
        let config = &mut self.parser.parser.config;
        let floats = [
            ("filament_max_volumetric_speed", &c.filament_max_volumetric_speed),
            ("filament_cooling_before_tower", &c.filament_cooling_before_tower),
            ("pressure_advance", &c.pressure_advance),
            ("fan_min_speed", &c.fan_min_speed),
            ("fan_max_speed", &c.fan_max_speed),
            ("filament_minimal_purge_on_wipe_tower", &c.filament_minimal_purge_on_wipe_tower),
            ("filament_multitool_ramming_volume", &c.filament_multitool_ramming_volume),
            ("filament_multitool_ramming_flow", &c.filament_multitool_ramming_flow),
            ("retraction_distances_when_cut", &c.retraction_distances_when_cut),
        ];
        for (key, values) in floats {
            config.insert(key, Value::Floats(each(values, &columns)));
        }
        let ints = [
            ("filament_pre_cooling_temperature", &c.filament_pre_cooling_temperature),
            ("filament_pre_cooling_temperature_nc", &c.filament_pre_cooling_temperature_nc),
            ("nozzle_temperature_initial_layer", &c.nozzle_temperature_initial_layer),
            ("nozzle_temperature", &c.nozzle_temperature),
            ("first_layer_temperature", &c.nozzle_temperature_initial_layer),
            ("additional_cooling_fan_speed", &c.additional_cooling_fan_speed),
            ("nozzle_temperature_range_low", &c.nozzle_temperature_range_low),
        ];
        for (key, values) in ints {
            config.insert(key, Value::Ints(each(values, &columns)));
        }
        let bools = [
            ("enable_pressure_advance", &c.enable_pressure_advance),
            ("filament_multitool_ramming", &c.filament_multitool_ramming),
        ];
        for (key, values) in bools {
            config.insert(key, Value::Bools(each(values, &columns)));
        }
        config.insert("nozzle_temperature_range_high", Value::Ints(high));
        config.insert("filament_map", Value::Ints(c.filament_map.clone()));
        config.insert("flush_volumetric_speeds", Value::Floats(flush_speed));
        config.insert("flush_temperatures", Value::Ints(flush_temperature));
    }

    /// Tells templates which filament and nozzle are active from now on.
    pub(crate) fn announce(&mut self, filament: usize) {
        let (c, i, extruder) = (self.c, self.filament_index(filament), self.extruder_id(filament) as i32);
        let (nozzle, hotend) = (self.nozzle_id(filament), self.hotend_id(filament));
        let config = &mut self.parser.parser.config;
        for (key, value) in [
            ("current_extruder", filament as i32),
            ("current_filament_id", filament as i32),
            ("current_extruder_id", extruder),
            ("current_nozzle_id", nozzle),
            ("current_hotend", hotend),
        ] {
            config.insert(key, Value::Int(value));
        }
        config.insert("long_retraction_when_ec", Value::Bool(on(&c.long_retractions_when_ec, i)));
        config.insert("retraction_distance_when_ec", Value::Float(*get_at(&c.retraction_distances_when_ec, i)));
    }

    pub(crate) fn announce_cutter(&mut self, filament: usize) {
        let (c, i) = (self.c, self.filament_index(filament));
        let config = &mut self.parser.parser.config;
        let distance = *get_at(&c.retraction_distances_when_cut, i);
        config.insert("retraction_distance_when_cut", Value::Float(distance));
        config.insert("long_retraction_when_cut", Value::Bool(on(&c.long_retractions_when_cut, i)));
    }

    /// Keeps the filter for fans away from a template.
    pub(crate) fn guard_fan(&self, gcode: &str) -> String {
        if self.c.fan_speedup_time != 0. || self.c.fan_kickstart > 0. {
            format!(";_FAN_MOVER_SKIP_START\n{gcode};_FAN_MOVER_SKIP_END\n")
        } else {
            gcode.into()
        }
    }

    /// The temperature again, because the firmware may change it with the tool.
    fn restore_temperature(&self, out: &mut String, filament: usize) {
        let c = self.c;
        if c.single_extruder_multi_material && !c.enable_prime_tower {
            let temperatures =
                if self.layer_index <= 0 { &c.nozzle_temperature_initial_layer } else { &c.nozzle_temperature };
            let temperature = *get_at(temperatures, self.filament_index(filament));
            out.push_str(&self.writer.set_temperature(temperature as u32, false, -1));
        }
    }

    fn start_filament(
        &mut self,
        out: &mut String,
        filament: usize,
        single: bool,
        temperature: Option<i32>,
        masked: bool,
    ) {
        let (c, i) = (self.c, self.filament_index(filament));
        let template = get_at(&c.filament_start_gcode, filament);
        if template.is_empty() {
            return;
        }
        let mut config: DynamicConfig = self.layer_placeholders(self.layer_index, self.writer.position[2] - c.z_offset);
        config.insert("filament_extruder_id", Value::Int(filament as i32));
        if single {
            let distance = *get_at(&c.retraction_distances_when_cut, i);
            config.insert("retraction_distance_when_cut", Value::Float(distance));
            config.insert("long_retraction_when_cut", Value::Bool(on(&c.long_retractions_when_cut, i)));
        }
        if let Some(temperature) = temperature {
            self.override_temperature(
                &mut config,
                filament,
                temperature,
                [
                    &["temperature", "nozzle_temperature"],
                    &["first_layer_temperature", "nozzle_temperature_initial_layer"],
                ],
            );
        }
        out.push_str(&self.custom_gcode("filament_start_gcode", template, filament, Some(&config)));
        if masked {
            out.push_str("M625\n");
        }
        end_line(out);
    }

    /// Lists of temperatures under some names, for other layers and the first, with another value for one filament.
    pub(crate) fn override_temperature(
        &self,
        config: &mut DynamicConfig,
        filament: usize,
        temperature: i32,
        keys: [&[&str]; 2],
    ) {
        let c = self.c;
        for (keys, values) in keys.into_iter().zip([&c.nozzle_temperature, &c.nozzle_temperature_initial_layer]) {
            let mut list: Vec<_> =
                (0..c.filament_type.len()).map(|i| *get_at(values, self.filament_index(i))).collect();
            if let Some(own) = list.get_mut(filament) {
                *own = temperature;
            }
            keys.iter().for_each(|key| config.insert(key, Value::Ints(list.clone())));
        }
    }

    pub(crate) fn filament_pressure_advance(&mut self, out: &mut String, filament: usize) {
        let (c, i) = (self.c, self.filament_index(filament));
        if on(&c.enable_pressure_advance, i) {
            let value = *get_at(&c.pressure_advance, i);
            self.pa_reset = Some(value);
            let tool =
                if self.imex.parallel() { c.physical_extruder_map.get(filament).copied().unwrap_or(-1) } else { -1 };
            out.push_str(&self.writer.set_pressure_advance(value, tool));
        }
    }

    /// `GCode::set_extruder`
    pub(crate) fn set_extruder(&mut self, filament: usize, print_z: f64, options: ChangeOptions) -> Result<String> {
        if !self.writer.need_toolchange(filament) {
            return Ok(String::new());
        }
        let before = self.capture_xy();
        let mut out = String::new();
        if self.writer.multiple() {
            out = self.change_filament(filament, print_z, options)?;
        } else {
            self.announce(filament);
            let nozzle = self.extruder_id(filament) as i32;
            let command = self.writer.toolchange(filament, nozzle);
            if !self.imex.suppress_initial(self.toolchange_count) {
                out.push_str(&command);
            }
            self.refresh_column();
            if !out.is_empty() {
                self.restore_temperature(&mut out, filament);
            }
            self.start_filament(&mut out, filament, true, None, false);
            self.filament_pressure_advance(&mut out, filament);
        }
        self.sync_xy(before, &out);
        Ok(out)
    }

    /// `OozePrevention`: the temperature that a filament prints with.
    fn active_temperature(&self, filament: usize) -> i32 {
        let (c, i) = (self.c, self.filament_index(filament));
        let normal = *get_at(&c.nozzle_temperature, i);
        let first = self.current.is_none_or(|l| l.id == 0) || normal == 0;
        if first { *get_at(&c.nozzle_temperature_initial_layer, i) } else { normal }
    }
    /// Lets the filament that is about to rest cool down, completely when it is not needed again.
    fn cool_down(&self, out: &mut String, filament: usize) {
        let (c, order) = (self.c, &self.plate.tools);
        let z = self.current.map_or(self.writer.position[2], |l| l.print_z);
        let mut temperature = 0;
        let heater = crate::imex::heater(c, filament);
        let shared_active = c.is_imex
            && order
                .all
                .iter()
                .any(|&f| crate::imex::heater(c, f as usize) == heater && !order.is_last_extrusion_layer(z, f));
        if order.layers.is_empty() || !order.is_last_extrusion_layer(z, filament as u32) || shared_active {
            temperature = *get_at(&c.idle_temperature, filament);
            if temperature == 0 {
                if c.standby_temperature_delta == 0 {
                    return;
                }
                temperature = self.active_temperature(filament) + c.standby_temperature_delta;
            }
        }
        let gcode = self.writer.set_temperature(temperature as u32, false, filament as i32);
        out.push_str(&gcode[..gcode.len().saturating_sub(1)]);
        out.push_str(" ;cooldown\n");
    }

    fn change_filament(&mut self, filament: usize, print_z: f64, options: ChangeOptions) -> Result<String> {
        let ChangeOptions { between_objects, temperature: temperature_override, defer_wait } = options;
        let c = self.c;
        self.toolchange_count += 1;
        let mut out = String::new();
        self.retract(&mut out, true, false, LiftType::Normal, false, ExtrusionRole::None);
        self.wipe.path.points.clear();
        if between_objects {
            self.writer.add_object_change_labels(&mut out);
        }
        let mut masked = false;
        if let Some(old) = self.writer.filament() {
            let template = get_at(&c.filament_end_gcode, old);
            if !template.is_empty() {
                let mut config = self.layer_placeholders(self.layer_index, self.writer.position[2] - c.z_offset);
                config.insert("filament_extruder_id", Value::Int(self.extruder_id(old) as i32));
                if let Some(mask) = self.state.change_mask.take() {
                    out.push_str(&format!("M624 {mask}\n"));
                    masked = true;
                }
                out.push_str(&self.custom_gcode("filament_end_gcode", template, old, Some(&config)));
                end_line(&mut out);
            }
            let shared = c.is_imex
                && c.physical_extruder_map.get(old).is_some_and(|h| Some(h) == c.physical_extruder_map.get(filament));
            if self.ooze_prevention && !shared {
                self.cool_down(&mut out, old);
            }
        }
        if defer_wait {
            let i = self.filament_index(filament);
            let first = *get_at(&c.nozzle_temperature_initial_layer, i);
            let temperature = temperature_override.unwrap_or_else(|| match *get_at(&c.nozzle_temperature, i) {
                _ if self.current.is_none() || self.is_first_layer() || print_z.abs() < EPSILON => first,
                temperature if temperature <= 0 => first,
                temperature => temperature,
            });
            if temperature > 0 {
                out.push_str(&self.writer.set_temperature(temperature as u32, false, filament as i32));
            }
        }
        let mut config = self.change_placeholders(filament, print_z)?;
        if let Some(temperature) = temperature_override {
            config.insert("new_filament_temp", Value::Int(temperature));
            self.override_temperature(
                &mut config,
                filament,
                temperature,
                [
                    &["temperature", "nozzle_temperature"],
                    &["first_layer_temperature", "nozzle_temperature_initial_layer"],
                ],
            );
        }
        let mut template = String::new();
        self.retract(&mut template, false, false, LiftType::Spiral, true, ExtrusionRole::None);
        template.push_str(&c.change_filament_gcode);
        let mut change = String::new();
        if !(template.is_empty() || c.manual_filament_change && self.toolchange_count == 1) {
            change = self.custom_gcode("change_filament_gcode", &template, filament, Some(&config));
            end_line(&mut change);
            out.push_str(&self.guard_fan(&change));
            out.push_str(";_FORCE_RESUME_FAN_SPEED\n");
            self.writer.position_clear = false;
            if let Some(z) = last_z(&change) {
                self.writer.position[2] = z;
            }
        }
        if c.single_extruder_multi_material {
            self.writer.reset_e(false);
        }
        let command = self.writer.toolchange(filament, self.nozzle_id(filament));
        self.refresh_column();
        if !self.imex.suppress_initial(self.toolchange_count)
            && !changes_tool(&change, self.writer.toolchange_prefix(), filament)
        {
            out.push_str(&command);
        }
        self.restore_temperature(&mut out, filament);
        self.announce(filament);
        self.announce_cutter(filament);
        self.start_filament(&mut out, filament, false, temperature_override, masked);
        if self.ooze_prevention && !defer_wait && c.standby_temperature_delta != 0 {
            let active = self.filament();
            let temperature = self.active_temperature(active) as u32;
            out.push_str(&self.writer.set_temperature(temperature, true, active as i32));
        }
        self.filament_pressure_advance(&mut out, filament);
        // The firmware may have moved the nozzle.
        self.last_pos_defined = false;
        Ok(out)
    }

    /// The volume to push through the nozzle before a filament is clean, after the one that was there.
    fn purge_volume(&self, old: usize, filament: usize) -> f32 {
        let c = self.c;
        let extruder = self.extruder_id(filament);
        let nozzles = c.nozzle_diameter.len();
        let matrix = &c.flush_volumes_matrix;
        let part = |i: usize| ((matrix.len() / nozzles * i) as f64 + EPSILON) as usize;
        let matrix = if nozzles == 1 { &matrix[..] } else { &matrix[part(extruder)..part(extruder + 1)] };
        let before = if self.written_extruder(old) == extruder { Some(old) } else { self.writer.loaded(extruder) };
        let volume = before.map_or(0., |before| {
            let volume = matrix.get(before * c.filament_colour.len() + filament).map_or(0., |v| *v as f32);
            (f64::from(volume) * get_at(&c.flush_multiplier, extruder)) as f32
        });
        // The printer extrudes this much itself to see whether the filament arrived.
        (volume - (*get_at(&c.grab_length, extruder) * 2.4) as f32).max(0.)
    }

    fn filament_area(&self, filament: usize) -> f32 {
        (std::f64::consts::PI / 4. * get_at(&self.c.filament_diameter, filament).powi(2)) as f32
    }
    /// How a volume is flushed in several parts.
    pub(crate) fn flush_placeholders(&self, config: &mut DynamicConfig, filament: usize, volume: f32) {
        let length = volume / self.filament_area(filament);
        config.insert("flush_length", Value::Float(length.into()));
        for key in ["first_flush_volume", "second_flush_volume"] {
            config.insert(key, Value::Float((length / 2.).into()));
        }
        let parts = ((volume / 135.).round() as i32).min(4);
        for n in 1..=4 {
            let part = if n <= parts { f64::from(length / parts as f32) } else { 0. };
            config.insert(&format!("flush_length_{n}"), Value::Float(part));
        }
    }

    pub(crate) fn change_placeholders(&mut self, filament: usize, print_z: f64) -> Result<DynamicConfig> {
        let c = self.c;
        let (i, extruder) = (self.filament_index(filament), self.extruder_id(filament));
        let first = self.is_first_layer();
        let temperature = |first: bool, i: usize| {
            *get_at(if first { &c.nozzle_temperature_initial_layer } else { &c.nozzle_temperature }, i)
        };
        let area = self.filament_area(filament);
        let speed = |i: usize| match (60. * get_at(&c.filament_max_volumetric_speed, i) / f64::from(area)) as i32 {
            0 => 100,
            speed => speed,
        };
        let old = self.writer.filament().or(self.start_filament.take());
        let volume = old.map_or(0., |old| self.purge_volume(old, filament));
        let old_i = old.map(|old| self.filament_index(old));
        let old_extruder = old.map(|old| self.written_extruder(old));
        let retraction = |v: &[f64], i: Option<usize>| i.map_or(0., |i| f64::from(*get_at(v, i) as f32));
        let id = |v: Option<usize>| v.map_or(-1, |v| v as i32);

        let mut config = self.layer_placeholders(self.layer_index, print_z);
        let interface_temperature = match *get_at(&c.filament_tower_interface_print_temp, filament) {
            -1 => *get_at(&c.nozzle_temperature_range_high, i),
            temperature => temperature,
        };
        for (key, value) in [
            ("previous_extruder", id(old)),
            ("next_extruder", filament as i32),
            ("current_hotend", old.map_or(-1, |old| self.hotend_id(old))),
            ("next_hotend", self.hotend_id(filament)),
            ("current_nozzle_id", old.map_or(-1, |old| self.nozzle_id(old))),
            ("next_nozzle_id", self.nozzle_id(filament)),
            ("current_filament_id", id(old)),
            ("next_filament_id", filament as i32),
            ("toolchange_count", self.toolchange_count),
            ("fan_speed", 0),
            ("old_filament_temp", old_i.map_or(0, |i| temperature(first, i))),
            ("new_filament_temp", temperature(first || print_z.abs() < EPSILON, i)),
            ("old_filament_e_feedrate", old_i.map_or(200, speed)),
            ("new_filament_e_feedrate", speed(i)),
            ("filament_tower_interface_print_temp", interface_temperature),
        ] {
            config.insert(key, Value::Int(value));
        }
        let [x, y, z] = self.writer.position;
        let points = travel_points(self.print).map(|p| p.map(|v| f64::from(v as f32)));
        let speed = f64::from(self.outer_wall_volumetric_speed(filament)?);
        for (key, value) in [
            ("outer_wall_volumetric_speed", speed),
            ("filament_retract_length_nc", retraction(&c.filament_retract_length_nc, old_i)),
            ("new_extruder_retracted_length", self.writer.get_extruder_retracted_length(filament)),
            ("old_retract_length", retraction(&c.retraction_length, old_i)),
            ("new_retract_length", retraction(&c.retraction_length, Some(i))),
            ("old_retract_length_toolchange", retraction(&c.retract_length_toolchange, old_i)),
            ("new_retract_length_toolchange", retraction(&c.retract_length_toolchange, Some(i))),
            ("x_after_toolchange", x),
            ("y_after_toolchange", y),
            ("z_after_toolchange", z),
            ("travel_point_1_x", points[0][0]),
            ("travel_point_1_y", points[0][1]),
            ("travel_point_2_x", points[1][0]),
            ("travel_point_2_y", points[1][1]),
            ("travel_point_3_x", points[2][0]),
            ("travel_point_3_y", points[2][1]),
            ("wipe_avoid_pos_x", 110.),
            ("filament_tower_interface_purge_volume", *get_at(&c.filament_tower_interface_purge_volume, filament)),
            ("toolchange_z", print_z),
        ] {
            config.insert(key, Value::Float(value));
        }
        self.flush_placeholders(&mut config, filament, volume);
        for (key, value) in [
            ("relative_e_axis", c.use_relative_e_distances),
            ("wipe_avoid_perimeter", false),
            ("is_prime_tower_interface", false),
        ] {
            config.insert(key, Value::Bool(value));
        }
        let variant = |i: Option<usize>| i.and_then(|i| c.printer_extruder_variant.get(i)).cloned().unwrap_or_default();
        config.insert("old_extruder_variant", Value::String(variant(old_extruder)));
        config.insert("new_extruder_variant", Value::String(variant(Some(extruder))));
        config.insert("nozzle_diameter_at_nozzle_id", Value::Floats(self.nozzle_diameters()));
        config.insert("nozzle_volume_types", Value::Strings(self.nozzle_volume_types()));
        config.insert("filament_cooling_before_tower", Value::Floats(vec![0.; c.filament_type.len()]));
        for key in ["flush_volumetric_speeds", "flush_temperatures"] {
            if let Some(option) = self.parser.parser.config.get(key) {
                config.insert(key, option.clone());
            }
        }
        Ok(config)
    }
}

pub(crate) fn end_line(text: &mut String) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
}

/// Reads a number as a C++ stream reads an `unsigned int`: a minus sign wraps around.
fn read_unsigned(text: &str) -> Option<u32> {
    let text = text.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '\u{b}');
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let value: u32 = digits[..end].parse().ok()?;
    Some(if text.starts_with('-') { value.wrapping_neg() } else { value })
}

/// `custom_gcode_changes_tool`: whether the last tool that a template selects is this one.
pub(crate) fn changes_tool(gcode: &str, prefix: &str, filament: usize) -> bool {
    let mut found = false;
    // Later matches begin after the first letter of the one before.
    for (at, _) in gcode.char_indices().filter(|(at, _)| gcode[*at..].starts_with(prefix)) {
        if at + 1 == gcode.len() {
            break;
        }
        let line = &gcode[gcode[..at].rfind('\n').map_or(0, |i| i + 1)..at];
        if !line.bytes().all(|b| b.is_ascii_whitespace() || b == 0x0b) {
            continue;
        }
        // Upstream reads the number behind the first letter, not behind the whole prefix.
        if let Some(id) = read_unsigned(&gcode[at + 1..]) {
            found = id as usize == filament;
        }
    }
    found
}

/// `get_path_of_change_filament`: the way from the cutter to the chute, around the objects.
fn travel_points(print: &Print) -> [[f64; 2]; 3] {
    let c = &print.settings.config;
    let (&[start, end], &[_, _, corner, _]) = (&c.start_end_points[..], &c.bed_exclude_area[..]) else {
        return [[54., 0.], [54., 0.], [54., 245.]];
    };
    let cutter = corner[1] + 2.;
    let mut left = true;
    let mut taken: Vec<[f64; 2]> = vec![];
    for object in &print.objects {
        let bounds = object.model.bounding_box_exact();
        left &= !(bounds.min[0] < start[0] && bounds.min[1] < cutter);
        let mut own = [bounds.min[0] - 2., bounds.max[0] + 2.];
        let place = own;
        taken.retain(|other| {
            let meets = other[1] >= place[0] && other[0] <= place[1];
            if meets {
                own = [own[0].min(other[0]), own[1].max(other[1])];
            }
            !meets
        });
        taken.push(own);
    }
    taken.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut free = vec![];
    let mut from = 0.;
    for [min, max] in taken {
        if min > from {
            free.push([from, min]);
        }
        from = max;
    }
    free.push([from, 255.]);
    let mut path = 255.;
    for [min, max] in free {
        if min > end[0] {
            if (end[0] - path).abs() >= min - end[0] {
                path = min;
            }
            break;
        }
        if max >= end[0] {
            path = end[0];
            break;
        }
        if left || max >= start[0] {
            path = max;
        }
    }
    if path < start[0] {
        [[start[0], cutter], [path, cutter], [path, end[1]]]
    } else {
        [[path, 0.], [path, 0.], [path, end[1]]]
    }
}
