//! `WipeTowerIntegration::append_tcr` and `append_tcr2`: one piece of the prime tower with the change of filament in it.
use crate::exporter::{Exporter, fail, on};
use crate::tool::{ChangeOptions, changes_tool, end_line};
use crate::tower::{Place, add};
use crate::travel::lift_type;
use orca_config::DynamicConfig;
use orca_config::enums::{ConfigEnum, GCodeFlavor, ZHopType};
use orca_config::escape::unescape_string;
use orca_config::option::{Value, get_at};
use orca_gcode::LiftType;
use orca_gcode::processor::scan::{last_position, last_z};
use orca_geometry::{BoundingBox, EPSILON};
use orca_slicer::print::Result;
use orca_toolpath::ExtrusionRole;
use orca_wipetower::{ToolChangeResult, use_gap_wall, wait_for_temp};

const DESCEND: &str = "Descend to compacted wipe tower z (no sparse layers)";

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < EPSILON
}

/// The digits behind the first of some letters, as a number.
fn number_behind(line: &str, letter: char) -> Option<i32> {
    let digits = line.split_once(letter)?.1;
    digits[..digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len())].parse().ok()
}

/// Leaves out commands that wait for a temperature. `ours` tells whether such a command is for the right heater.
/// What comes right before such a command goes too when it is `sync`.
fn drop_waits(gcode: &str, temperature: i32, sync: Option<&str>, ours: impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(gcode.len());
    for line in gcode.split_inclusive('\n') {
        let command = line.trim_end_matches('\n').trim_start_matches([' ', '\t']);
        if !(command.starts_with("M109") && ours(command) && number_behind(command, 'S') == Some(temperature)) {
            out.push_str(line);
        } else if let Some(sync) = sync.filter(|s| out.ends_with(s)) {
            out.truncate(out.len() - sync.len());
        }
    }
    out
}

impl Exporter<'_> {
    /// Fills in the parts that a piece of the tower leaves open.
    fn fill_in(&mut self, gcode: &str, filament: usize, parts: &DynamicConfig) -> String {
        let gcode = self.custom_gcode("tcr_rotated_gcode", gcode, filament, Some(parts));
        unescape_string(&gcode).unwrap_or_default()
    }

    /// The nozzle is where the piece ends, and may wipe there when it is still at the height of the layer.
    fn leave_tower(&mut self, out: &mut String, change: &ToolChangeResult, end: Place, stays: bool, layer_z: f64) {
        let frame = self.frame();
        self.writer.travel_to_xy(add(end, frame.plate).map(f64::from), "");
        self.set_last_pos(self.tower_point(add(end, frame.plate)));
        if stays {
            // The first type of tower forgets where the plate is.
            let plate = if frame.type2 { frame.plate } else { [0.; 2] };
            let path = change.wipe_path.iter().map(|p| self.tower_point(add(frame.apply(*p), plate)));
            self.wipe.path.points = path.collect();
        } else {
            out.push_str(&self.writer.retract(false, 0., false));
            out.push_str(&self.writer.travel_to_z(layer_z, "Travel back up to the topmost object layer.", false));
            out.push_str(&self.writer.unretract(0.));
        }
    }

    fn check_filament(change: &ToolChangeResult, filament: Option<usize>) -> Result<()> {
        if filament.is_some_and(|f| f != change.new_tool) {
            return Err(fail("Error: WipeTowerIntegration::append_tcr was asked to do a toolchange it didn't expect."));
        }
        Ok(())
    }

    /// `append_tcr2`. Without a filament this only prints. `z` is the height of the layer unless it is given.
    pub(crate) fn print_on_tower(
        &mut self,
        out: &mut String,
        change: &ToolChangeResult,
        filament: Option<usize>,
        z: Option<f64>,
    ) -> Result<()> {
        Self::check_filament(change, filament)?;
        let before_xy = self.capture_xy();
        let begin = out.len();
        let (c, frame) = (self.c, self.frame());
        let full = &self.print.settings.full_config;
        let place = |p: Place| if change.priming { p } else { frame.apply(p) };
        let (start, end) = (place(change.start), place(change.end));
        let mut gcode = self.place_tower_moves(change);
        out.push_str(&self.writer.unlift());
        let layer_z = self.writer.position[2];
        let z = z.unwrap_or(layer_z);

        let changes = filament.is_none_or(|f| self.writer.need_toolchange(f));
        let goes_down = !near(z, layer_z);
        let rams = c.single_extruder_multi_material
            || on(&c.filament_multitool_ramming, self.filament_index(change.initial_tool));
        let unretracts = change.unretract_on_arrival || change.priming || filament.is_none() || !changes;
        let should_travel =
            !change.priming && (change.force_travel || !changes || goes_down || rams || c.tool_change_on_wipe_tower);
        let first = self.tower_point(add(start, frame.plate));
        let travels = should_travel || self.need_layer_lift;
        const TRAVEL: &str = "Travel to a Wipe Tower";
        if travels {
            let mut lift = LiftType::Normal;
            if self.writer.filament().is_some() && self.writer.position_clear {
                let hop = *get_at(&c.z_hop_types, self.fi());
                lift = if hop == ZHopType::Auto.to_i32() { LiftType::Spiral } else { lift_type(hop) };
            }
            self.retract(out, false, false, lift, false, ExtrusionRole::None);
            self.crossing.external_once = true;
            if !change.priming && self.last_pos_defined {
                self.travel_to_tower_gap(out, self.last_pos, first)?;
            }
            self.travel_to(out, first, ExtrusionRole::Mixed, TRAVEL, None)?;
            if unretracts {
                self.unretract(out);
            } else {
                out.push_str(&self.writer.unlift());
            }
        }
        if goes_down {
            out.push_str(&self.writer.retract(false, 0., false));
            out.push_str(&self.writer.travel_to_z(z, "Travel down to the last wipe tower layer.", false));
            if unretracts {
                out.push_str(&self.writer.unretract(0.));
            }
        }

        let mut change_gcode = String::new();
        let mut unretraction = String::new();
        let mut restored = String::new();
        let mut contact = None;
        if let Some(filament) = filament.filter(|_| change.priming || changes) {
            if rams {
                self.wipe.path.points.clear();
            }
            if c.enable_tower_interface_features && change.contact {
                contact = Some(match *get_at(&c.filament_tower_interface_print_temp, filament) {
                    -1 => *get_at(&c.nozzle_temperature_range_high, self.filament_index(filament)),
                    temperature => temperature,
                })
                .filter(|t| *t > 0);
            }
            let old = self.writer.filament().map(|f| self.written_extruder(f));
            let may_travel =
                !c.change_filament_gcode.is_empty() || old.is_some_and(|old| old != self.extruder_id(filament));
            if goes_down && may_travel && c.enable_prime_tower {
                restored = self.writer.travel_to_z(layer_z, "Restore layer Z before toolchange", false);
            }
            let options =
                ChangeOptions { between_objects: false, temperature: contact, defer_wait: wait_for_temp(full) };
            change_gcode = self.set_extruder(filament, change.print_z.into(), options)?;
            if !travels && !change.priming && use_gap_wall(full) {
                // The filament changed over the object. The way to the tower follows with the new one.
                let mut at = self.writer.position.map(|v| v as f32);
                let mut from = self.last_pos_defined.then_some(self.last_pos);
                if last_position(&change_gcode, &mut at) {
                    let on_bed = |i: usize| f64::from(at[i]) + f64::from(frame.plate[i]);
                    from = Some(self.gcode_to_point([on_bed(0), on_bed(1)]));
                }
                if let Some(from) = from {
                    self.set_last_pos(from);
                    self.crossing.external_once = true;
                    self.travel_to_tower_gap(&mut change_gcode, from, first)?;
                    self.travel_to(&mut change_gcode, first, ExtrusionRole::Mixed, TRAVEL, None)?;
                    end_line(&mut change_gcode);
                    self.set_last_pos(first);
                }
            }
            if c.enable_prime_tower {
                unretraction = self.writer.travel_to_z(z, "Force restore layer Z", true);
                self.writer.position[2] = z;
                self.unretract(&mut unretraction);
            }
        }

        if let (Some(contact), Some(filament)) = (contact, filament) {
            let i = self.filament_index(filament);
            let first_layer = self.is_first_layer() || f64::from(change.print_z.abs()) < EPSILON;
            let usual =
                *get_at(if first_layer { &c.nozzle_temperature_initial_layer } else { &c.nozzle_temperature }, i);
            let heater = crate::imex::heater(c, filament);
            let tool = format!(" T{heater}");
            change_gcode = drop_waits(&change_gcode, usual, None, |line| {
                line.contains(&tool) || number_behind(line, 'T') == Some(heater)
            });
            let tool = format!(" T{filament}");
            let sync = if c.gcode_flavor == GCodeFlavor::Klipper { "M400\n" } else { "G4 S0\n" };
            gcode = drop_waits(&gcode, contact, Some(sync), |line| {
                !line.contains(";_WAIT_FOR_TEMP_ON_WIPE_TOWER") && (!line.contains('T') || line.contains(&tool))
            });
        }

        let mut parts = DynamicConfig::default();
        parts.insert("change_filament_gcode", Value::String(change_gcode));
        parts.insert("deretraction_from_wipe_tower_generator", Value::String(unretraction));
        parts.insert("restore_layer_z_before_toolchange", Value::String(restored));
        parts.insert("layer_num", Value::Int(self.layer_index));
        parts.insert("layer_z", Value::Float(change.print_z.into()));
        parts.insert("toolchange_z", Value::Float(z));
        let gcode = self.fill_in(&gcode, filament.unwrap_or(change.new_tool), &parts);
        self.tower_height(out, change, &gcode);
        out.push_str(&gcode);
        if let Some(filament) = filament {
            self.filament_pressure_advance(out, filament);
        }
        self.leave_tower(out, change, end, !goes_down, layer_z);
        self.crossing.external_once = true;
        self.sync_xy(before_xy, &out[begin..]);
        Ok(())
    }

    /// Placeholders that all templates around a change on the first type of tower get.
    fn tower_placeholders(&self, change: &ToolChangeResult, filament: usize) -> DynamicConfig {
        let mut config = self.layer_placeholders(self.layer_index, change.print_z.into());
        config.insert("filament_extruder_id", Value::Int(filament as i32));
        config.insert("current_filament_id", Value::Int(filament as i32));
        config.insert("current_nozzle_id", Value::Int(self.nozzle_id(filament)));
        config.insert("nozzle_diameter_at_nozzle_id", Value::Floats(self.nozzle_diameters()));
        config.insert("nozzle_volume_types", Value::Strings(self.nozzle_volume_types()));
        config
    }

    /// The closest x coordinate that every extruder reaches.
    pub(crate) fn within_shared_bed(&self, mut x: f32) -> f32 {
        let mut bed = BoundingBox::default();
        self.tower().shared_bed.iter().for_each(|p| bed.merge_box(BoundingBox::from_points(&p.points, false)));
        let [low, high] = [bed.min.x, bed.max.x].map(|x| self.scale.unscaled(x));
        if f64::from(x) < low {
            x = low as f32;
        }
        if f64::from(x) > high {
            x = high as f32;
        }
        x
    }

    /// The placeholders of the change itself. `start` is where the new filament begins to print.
    fn bambu_change_placeholders(
        &mut self,
        change: &ToolChangeResult,
        filament: usize,
        start: Place,
        z: f64,
        avoids: bool,
    ) -> Result<DynamicConfig> {
        let (c, frame) = (self.c, self.frame());
        let mut config = self.change_placeholders(filament, change.print_z.into())?;
        let volume = if f64::from(change.purge_volume) < EPSILON { 0. } else { change.purge_volume.max(100.) };
        self.flush_placeholders(&mut config, filament, volume);
        config.insert("toolchange_count", Value::Int(self.toolchange_count + 1));
        config.insert("toolchange_z", Value::Float(z));
        config.insert("x_after_toolchange", Value::Float(start[0].into()));
        config.insert("y_after_toolchange", Value::Float(start[1].into()));

        let bounds = self.tower().data.bounds;
        let corner = |p: [f64; 2]| frame.apply(p.map(|v| v as f32))[0];
        let (right, left) = (corner(bounds[1]) + 3., corner(bounds[0]) - 3.);
        let clear = [right, left].into_iter().find(|x| *x > 100. && *x < 250.).unwrap_or(110.);
        config.insert("wipe_avoid_pos_x", Value::Float(clear.into()));
        // The nozzle heats next to the tower, where every extruder can get.
        let shift = f64::from(frame.place[0] + frame.rib[0]);
        let center = ((bounds[0][0] + shift) + (bounds[1][0] + shift)) / 2.;
        let wait = self.within_shared_bed(start[0] + if f64::from(start[0]) < center { -2. } else { 2. });
        for name in ["wait", "center"] {
            config.insert(&format!("wipe_tower_{name}_pos_x"), Value::Float(wait.into()));
            config.insert(&format!("wipe_tower_{name}_pos_y"), Value::Float(start[1].into()));
            config.insert(&format!("wipe_tower_{name}_pos_valid"), Value::Bool(true));
        }

        config.insert("wipe_avoid_perimeter", Value::Bool(avoids));
        config.insert("is_prime_tower_interface", Value::Bool(change.contact));
        let i = self.filament_index(filament);
        let first = self.is_first_layer();
        let mut temperature =
            *get_at(if first { &c.nozzle_temperature_initial_layer } else { &c.nozzle_temperature }, i);
        if c.enable_tower_interface_features && change.contact {
            temperature = match *get_at(&c.filament_tower_interface_print_temp, filament) {
                -1 => *get_at(&c.nozzle_temperature_range_high, i),
                temperature => temperature,
            };
            let keys: [&[&str]; 2] = [&["temperature"], &["first_layer_temperature"]];
            self.override_temperature(&mut config, filament, temperature, keys);
        }
        config.insert("new_filament_temp", Value::Int(temperature));
        let cools = !change.contact && self.layer_index != 0;
        let cooling = (0..c.filament_type.len()).map(|f| {
            let own = *get_at(&c.filament_cooling_before_tower, self.filament_index(f));
            if cools { own } else { 0. }
        });
        config.insert("filament_cooling_before_tower", Value::Floats(cooling.collect()));
        Ok(config)
    }

    /// `append_tcr`, for towers that leave most of the change to the printer.
    pub(crate) fn print_on_bambu_tower(
        &mut self,
        out: &mut String,
        change: &ToolChangeResult,
        filament: Option<usize>,
        z: Option<f64>,
    ) -> Result<()> {
        Self::check_filament(change, filament)?;
        let before_xy = self.capture_xy();
        let begin = out.len();
        let filament = filament.expect("this type of tower always prints with a filament");
        let old = self.filament();
        let (c, frame) = (self.c, self.frame());
        let nozzle = Some(&change.nozzle).filter(|n| !n.gcode.is_empty() && c.nozzle_diameter.len() > 1);
        let avoids = c.prime_tower_skip_points && nozzle.is_none_or(|n| n.extruder_change);
        let object_point = |e: &Self, p: Place| e.tower_point(add(p, frame.plate));
        let start = frame.apply(change.start);
        let change_start = if change.tool_change { frame.apply(change.change_start) } else { start };
        let gcode = self.place_tower_moves(change);
        if change.finish_first {
            self.retract(out, false, false, LiftType::Normal, false, ExtrusionRole::None);
            self.crossing.external_once = true;
            let to = object_point(self, start);
            self.travel_to(out, to, ExtrusionRole::Mixed, "Travel to a Wipe Tower", None)?;
            self.unretract(out);
        }

        let layer_z = self.writer.position[2];
        let z = z.unwrap_or(layer_z);
        let joined = self.tower_state.as_ref().is_some_and(|s| s.joined);
        let joined_below = joined && layer_z - z > EPSILON;
        let skips = crate::tower_plan::skips_sparse_layers(c);
        // Going down before the nozzle is over the tower would drive it into the object.
        let waits = (skips || joined_below) && !change.finish_first && layer_z - z > EPSILON;
        if !near(z, layer_z) && !waits {
            out.push_str(&self.writer.retract(false, 0., false));
            out.push_str(&self.writer.travel_to_z(z, "Travel down to the last wipe tower layer.", false));
            out.push_str(&self.writer.unretract(0.));
        }
        let below = skips && z >= 0. && f64::from(change.print_z) - z > EPSILON || joined_below;

        let mut ending = String::new();
        let mut masked = false;
        let template = get_at(&c.filament_end_gcode, old);
        if !template.is_empty() {
            let config = self.tower_placeholders(change, old);
            if let Some(mask) = self.state.change_mask.take() {
                ending = format!("M624 {mask}\n");
                masked = true;
            }
            ending += &self.custom_gcode("filament_end_gcode", template, old, Some(&config));
            end_line(&mut ending);
        }
        let hop = ZHopType::from_i32(*get_at(&c.z_hop_types, self.fi()));
        let lifts = matches!(hop, Some(ZHopType::Auto | ZHopType::Spiral | ZHopType::Slope));
        let lift = if lifts { LiftType::Spiral } else { LiftType::Normal };
        let mut before = String::new();
        self.retract(&mut before, change.tool_change && nozzle.is_none(), false, lift, true, ExtrusionRole::None);
        end_line(&mut before);
        self.writer.add_object_end_label(&mut before);
        if let Some(nozzle) = nozzle {
            let [start, end, _] = nozzle.positions.unwrap_or_default();
            // Over a tower that lies lower than the layer, the nozzle can stay down.
            let stays_down = below && f64::from(change.print_z) - self.writer.position[2] > EPSILON;
            let to = object_point(self, frame.apply(start));
            const TRAVEL: &str = "Move to nozzle change start pos";
            self.travel_to(&mut before, to, ExtrusionRole::Mixed, TRAVEL, stays_down.then_some(z))?;
            end_line(&mut before);
            if below && !stays_down {
                before.push_str(&self.writer.travel_to_z(z, DESCEND, false));
                end_line(&mut before);
            }
            self.unretract(&mut before);
            before.push_str(&self.place_nozzle_change(nozzle, start));
            self.set_last_pos(object_point(self, frame.apply(end)));
            let path = nozzle.wipe_path.iter().map(|p| object_point(self, frame.apply(*p)));
            self.wipe.path.points = path.collect();
            self.retract(&mut before, change.tool_change, false, lift, true, ExtrusionRole::None);
        }
        let ending = before + &ending;

        let extruder_changes = self.written_extruder(old) != self.extruder_id(filament);
        let templated = !c.change_filament_gcode.is_empty();
        let mut restored = String::new();
        if below && (templated || extruder_changes) && self.writer.position[2] < layer_z - EPSILON {
            restored = self.writer.travel_to_z(layer_z, "Restore layer Z before toolchange", false);
        }

        let mut change_gcode = String::new();
        if templated {
            let config = self.bambu_change_placeholders(change, filament, change_start, z, avoids)?;
            change_gcode =
                self.custom_gcode("change_filament_gcode", &c.change_filament_gcode, filament, Some(&config));
            end_line(&mut change_gcode);
            change_gcode = self.guard_fan(&change_gcode) + ";_FORCE_RESUME_FAN_SPEED\n";
            self.writer.position_clear = false;
            if let Some(z) = last_z(&change_gcode) {
                self.writer.position[2] = z;
            }
        }
        let was = self.point_to_gcode(self.last_pos);
        let mut command = String::new();
        if self.writer.need_toolchange(filament) {
            command = self.writer.toolchange(filament, self.nozzle_id(filament));
        }
        if !changes_tool(&change_gcode, self.writer.toolchange_prefix(), filament) {
            change_gcode.push_str(&command);
        }

        self.sync_xy(before_xy, &change_gcode);
        let mut arrival = String::new();
        let to = object_point(self, change_start);
        const TRAVEL: &str = "Move to start pos";
        if templated && avoids {
            let mut at = [0, 1, 2].map(|i| was.get(i).map_or(0., |v| (v - f64::from(frame.plate[i])) as f32));
            last_position(&change_gcode, &mut at);
            let on_bed = |i: usize| f64::from(at[i]) + f64::from(frame.plate[i]);
            let from = self.gcode_to_point([on_bed(0), on_bed(1)]);
            let path = self.route_to_tower(from, to);
            for p in &path[..path.len() - 1] {
                self.travel_to(&mut change_gcode, *p, ExtrusionRole::Mixed, TRAVEL, None)?;
                end_line(&mut change_gcode);
            }
            self.travel_to(&mut arrival, path[path.len() - 1], ExtrusionRole::Mixed, TRAVEL, None)?;
            self.set_last_pos(to);
        } else if templated || extruder_changes || nozzle.is_none() && (!change.finish_first || joined_below) {
            self.travel_to(&mut arrival, to, ExtrusionRole::Mixed, TRAVEL, None)?;
        }
        end_line(&mut arrival);

        let mut extra = 0.;
        if change.contact && c.enable_tower_interface_features {
            extra = *get_at(&c.filament_tower_interface_pre_extrusion_length, change.new_tool) as f32;
        } else if get_at(&c.filament_type, change.new_tool) == "PETG"
            && self.print.settings.full_config.bool("has_filament_switcher") == Some(true)
        {
            extra = 2.;
        }
        self.unretract_extra(&mut arrival, extra.max(0.));
        end_line(&mut arrival);
        self.announce(filament);
        self.announce_cutter(filament);

        let mut starting = String::new();
        let template = get_at(&c.filament_start_gcode, filament);
        if !template.is_empty() {
            let config = self.tower_placeholders(change, filament);
            starting = self.custom_gcode("filament_start_gcode", template, filament, Some(&config));
            if masked {
                starting.push_str("M625\n");
            }
            end_line(&mut starting);
        }
        starting.push_str(&arrival);
        if below {
            starting.push_str(&self.writer.travel_to_z(z, DESCEND, false));
        }

        let mut parts = DynamicConfig::default();
        parts.insert("filament_end_gcode", Value::String(ending));
        parts.insert("restore_layer_z_before_toolchange", Value::String(restored));
        parts.insert("change_filament_gcode", Value::String(change_gcode));
        parts.insert("filament_start_gcode", Value::String(starting));
        let gcode = self.fill_in(&gcode, filament, &parts);
        self.tower_height(out, change, &gcode);
        out.push_str(&gcode);
        // Visits without a change do not count.
        if changes_tool(&gcode, self.writer.toolchange_prefix(), filament) {
            self.toolchange_count += 1;
        }
        self.filament_pressure_advance(out, filament);
        let stays = near(z, layer_z);
        self.leave_tower(out, change, frame.apply(change.end), stays, layer_z);
        if stays {
            self.retract(out, false, false, lift, true, ExtrusionRole::None);
        }
        self.crossing.external_once = true;
        self.sync_xy(before_xy, &out[begin..]);
        Ok(())
    }
}
