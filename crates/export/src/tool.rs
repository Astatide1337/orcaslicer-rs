//! GCode.cpp: selecting a filament, and what follows from the layer that prints.
use crate::exporter::{Exporter, fail, on};
use orca_config::DynamicConfig;
use orca_config::option::{Value, get_at};
use orca_gcode::extents::InternalRegions;
use orca_seams::travel::{Around, Dimensions};
use orca_slicer::print::{Error, Result};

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
            None => (Around::Support(object, current.print_z), Dimensions { spacing: fallback, outer_width: fallback }),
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
        self.extruder_id(filament) as i32
    }

    /// Lists with one value for each filament, whatever nozzle it is on.
    pub(crate) fn update_filament_placeholders(&mut self) {
        let c = self.c;
        let count = c.filament_type.len();
        if count == 0 {
            return;
        }
        fn each<T: Clone>(v: &[T], count: usize) -> Vec<T> {
            (0..count).map(|i| get_at(v, i).clone()).collect()
        }
        let fast = c.prime_volume_mode == orca_config::enums::PrimeVolumeMode::Fast;
        let high = each(&c.nozzle_temperature_range_high, count);
        let mut flush_speed = each(&c.filament_flush_volumetric_speed, count);
        let mut flush_temperature =
            each(if fast { &c.filament_flush_temp_fast } else { &c.filament_flush_temp }, count);
        for i in 0..count {
            if flush_speed[i] == 0. {
                flush_speed[i] = *get_at(&c.filament_max_volumetric_speed, i);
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
            config.insert(key, Value::Floats(each(values, count)));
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
            config.insert(key, Value::Ints(each(values, count)));
        }
        let bools = [
            ("enable_pressure_advance", &c.enable_pressure_advance),
            ("filament_multitool_ramming", &c.filament_multitool_ramming),
        ];
        for (key, values) in bools {
            config.insert(key, Value::Bools(each(values, count)));
        }
        config.insert("nozzle_temperature_range_high", Value::Ints(high));
        config.insert("filament_map", Value::Ints(c.filament_map.clone()));
        config.insert("flush_volumetric_speeds", Value::Floats(flush_speed));
        config.insert("flush_temperatures", Value::Ints(flush_temperature));
    }

    /// Selects the first filament of a print with one filament.
    pub(crate) fn set_extruder(&mut self, filament: usize, _print_z: f64, _by_object: bool) -> Result<String> {
        if !self.writer.need_toolchange(filament) {
            return Ok(String::new());
        }
        if self.writer.filament().is_some() {
            return Err(Error::Unported("Changing filaments"));
        }
        let (c, i) = (self.c, self.filament_index(filament));
        let extruder = self.extruder_id(filament) as i32;
        let config = &mut self.parser.parser.config;
        for (key, value) in [
            ("current_extruder", filament as i32),
            ("current_filament_id", filament as i32),
            ("current_extruder_id", extruder),
            ("current_nozzle_id", extruder),
            ("current_hotend", extruder),
        ] {
            config.insert(key, Value::Int(value));
        }
        config.insert("retraction_distance_when_ec", Value::Float(*get_at(&c.retraction_distances_when_ec, i)));
        config.insert("long_retraction_when_ec", Value::Int((*get_at(&c.long_retractions_when_ec, i)).into()));
        let mut out = self.writer.toolchange(filament, extruder);
        if !out.is_empty() && c.single_extruder_multi_material && !c.enable_prime_tower {
            let temperatures =
                if self.layer_index <= 0 { &c.nozzle_temperature_initial_layer } else { &c.nozzle_temperature };
            out.push_str(&self.writer.set_temperature(*get_at(temperatures, i) as u32, false, -1));
        }
        let template = get_at(&c.filament_start_gcode, filament);
        if !template.is_empty() {
            let mut config: DynamicConfig =
                self.layer_placeholders(self.layer_index, self.writer.position[2] - c.z_offset);
            config.insert("filament_extruder_id", Value::Int(filament as i32));
            let distance = *get_at(&c.retraction_distances_when_cut, i);
            config.insert("retraction_distance_when_cut", Value::Float(distance));
            config.insert("long_retraction_when_cut", Value::Bool(on(&c.long_retractions_when_cut, i)));
            out.push_str(&self.custom_gcode("filament_start_gcode", template, filament, Some(&config)));
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
        }
        if on(&c.enable_pressure_advance, i) {
            let value = *get_at(&c.pressure_advance, i);
            self.pa_reset = Some(value);
            out.push_str(&self.writer.set_pressure_advance(value, -1));
        }
        Ok(out)
    }
}
