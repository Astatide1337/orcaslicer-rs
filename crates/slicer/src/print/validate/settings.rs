//! Print.cpp: object, region and machine settings.
use super::*;
use orca_config::option::FloatOrPercent;
use orca_toolpath::{Flow, FlowRole};

impl Print {
    pub(super) fn check_belt(&self, v: &mut Validation) -> Check {
        use BrimType::*;
        let c = &self.settings.config;
        let tilt = c.belt_slice_rotation_angle.abs();
        let tilted =
            matches!(c.belt_slice_rotation, BeltRotationAxis::X | BeltRotationAxis::Y) && (1.0..=85.).contains(&tilt);
        let wants = |o: &PrintObject| {
            let b = &o.config;
            b.brim_type != NoBrim
                && (b.brim_width > 0.
                    || b.brim_type != InnerOnly && (b.leading_brim_length > 0. || b.extra_brim_width > 0.))
        };
        let brim = tilted && self.objects.iter().any(|o| wants(o) && !o.config.belt_purge_tower_object);
        if c.belt_printer {
            if self.objects.iter().any(PrintObject::has_raft) {
                return Err(issue("Raft is not compatible with belt printer mode.", ""));
            }
            if c.draft_shield != DraftShield::Disabled {
                return Err(issue("Draft shield is not compatible with belt printer mode.", ""));
            }
            if brim && c.spiral_mode {
                return Err(issue(
                    "Brim is not compatible with spiral vase mode on a belt printer. Disable one of them.",
                    "",
                ));
            }
        }
        for o in &self.objects {
            let b = &o.config;
            let mut warn = |msg, key| v.warn(issue(msg, key).at(Target::Model(self.model_index(o))));
            if !c.belt_printer {
                if b.brim_type == LeadingEdgeOnly {
                    warn(
                        "\"Leading edge only\" brim applies to belt printers. On this printer it is printed as an ordinary outer brim.",
                        "brim_type",
                    )
                }
                continue;
            }
            if !wants(o) {
                continue;
            }
            if !tilted {
                if tilt > 85. {
                    warn("The belt is too steep for a brim, so no brim will be generated.", "brim_width")
                } else {
                    warn(
                        "A brim is only generated when the belt is tilted. Set a belt tilt angle, or remove the brim setting.",
                        "brim_type",
                    )
                }
            }
            if matches!(b.brim_type, AutoBrim | Ear | Painted) {
                warn(
                    "Belt printers support outer and inner brim only. Auto, Mouse ear and Painted brim are printed as Outer brim only, using Brim width.",
                    "brim_type",
                )
            }
            if b.leading_brim_length > 0. && b.brim_object_gap > 0. {
                warn(
                    "Brim-object gap separates the leading brim from the object's leading edge, which is the edge it is meant to anchor. Set the gap to 0 when using leading brim length.",
                    "brim_object_gap",
                )
            }
        }
        if c.belt_printer && brim && self.objects.len() > 1 {
            v.warn(issue(
                "Leading brim length extends ahead of each object along the belt, and Arrange does not reserve that space. Leave room between objects.",
                "leading_brim_length",
            ))
        }
        Ok(())
    }
    pub(super) fn check_objects(&self, ids: &[u32], v: &mut Validation) -> Check {
        let c = &self.settings.config;
        let nozzle =
            |id| c.nozzle_diameter_for_filament(id, self.settings.is_bbl_printer).unwrap_or(c.nozzle_diameter[0]);
        let (min, max) = ids.iter().fold((f64::MAX, 0f64), |(lo, hi), &i| {
            let n = *get_at(&c.nozzle_diameter, i as usize);
            (lo.min(n), hi.max(n))
        });
        for (i, o) in self.objects.iter().enumerate() {
            let b = &o.config;
            let err = |msg, key| issue(msg, key).at(Target::Print(i));
            if o.has_support_material() {
                use SupportMaterialPattern::*;
                let pattern = b.support_base_pattern;
                let tree = matches!(b.support_type, SupportType::Tree | SupportType::TreeAuto);
                if organic(o) && b.tree_support_wall_count > 1 && !matches!(pattern, None | Default) {
                    v.warn(issue(
                        "For Organic supports, two walls are supported only with the Hollow/Default base pattern.",
                        "support_base_pattern",
                    ))
                }
                if (organic(o) || !tree) && pattern == Lightning {
                    v.warn(issue(
                        "The Lightning base pattern is not supported by this support type; Rectilinear will be used instead.",
                        "support_base_pattern",
                    ))
                }
                if !tree && pattern == None {
                    v.warn(issue(
                        "The Hollow base pattern is not supported by this support type; Rectilinear will be used instead.",
                        "support_base_pattern",
                    ))
                }
                if organic(o) {
                    let width = if b.support_line_width.value > 0. { b.support_line_width } else { b.line_width };
                    let flow = |role, id| {
                        Flow::new_from_config_width(role, width, nozzle(id) as f32, b.layer_height as f32)
                            .map_or(0., |f| f.width)
                    };
                    let w = flow(FlowRole::SupportMaterial, b.support_filament)
                        .min(flow(FlowRole::SupportMaterialInterface, b.support_interface_filament))
                        as f64;
                    if b.tree_support_tip_diameter < w - EPSILON {
                        return Err(err(
                            "Organic support tree tip diameter must not be smaller than support material extrusion width.",
                            "tree_support_tip_diameter",
                        ));
                    }
                    if b.tree_support_branch_diameter_organic < 2. * w - EPSILON {
                        return Err(err(
                            "Organic support branch diameter must not be smaller than 2x support material extrusion width.",
                            "tree_support_branch_diameter_organic",
                        ));
                    }
                    if b.tree_support_branch_diameter_organic < b.tree_support_tip_diameter {
                        return Err(err(
                            "Organic support branch diameter must not be smaller than support tree tip diameter.",
                            "tree_support_branch_diameter_organic",
                        ));
                    }
                }
            }
            if !o.has_support()
                && o.model.volumes.iter().any(|m| {
                    m.kind == orca_model::ModelVolumeType::SupportEnforcer
                        || m.is_model_part() && m.supported_facets.uses_state(1)
                })
            {
                v.warn(err("Support enforcers are used but support is not enabled. Please enable support.", ""))
            }
            let first = if b.raft_layers == 1 { b.support_interface_filament } else { b.support_filament };
            let first_min =
                if o.has_raft() && first > 0 { *get_at(&c.nozzle_diameter, first as usize - 1) } else { min };
            if c.initial_layer_print_height > first_min {
                return Err(err("Layer height cannot exceed nozzle diameter.", "initial_layer_print_height"));
            }
            if b.layer_height > min {
                return Err(err("Layer height cannot exceed nozzle diameter.", "layer_height"));
            }
            let check = |key, w: FloatOrPercent| {
                let x = w.abs_value(min);
                if x != 0. {
                    if x <= b.layer_height {
                        return Err(err("Line width too small", key));
                    }
                    if w.abs_value(max) > 5. * max {
                        return Err(err("Line width too large", key));
                    }
                }
                Ok(())
            };
            check("line_width", b.line_width)?;
            if o.has_support() || o.has_raft() {
                check("support_line_width", b.support_line_width)?
            }
            let regions = || o.regions.all.iter().map(|r| &r.config);
            // Upstream checks every region for one key before advancing to the next key.
            macro_rules! widths {
                ($($key:ident),*) => {
                    $(for r in regions() {
                        check(stringify!($key), r.$key)?;
                    })*
                };
            }
            widths!(
                inner_wall_line_width,
                outer_wall_line_width,
                sparse_infill_line_width,
                internal_solid_infill_line_width,
                top_surface_line_width
            );
            for r in regions().filter(|r| r.sparse_infill_pattern == InfillPattern::LockedZag) {
                check("skin_infill_line_width", r.skin_infill_line_width)?;
                check("skeleton_infill_line_width", r.skeleton_infill_line_width)?;
            }
            for r in regions() {
                for id in [
                    r.inner_wall_filament_id,
                    r.sparse_infill_filament_id,
                    r.internal_solid_filament_id,
                    r.top_surface_filament_id,
                ] {
                    let d = nozzle(id);
                    let w = r.bridge_line_width.abs_value(d);
                    if w > d {
                        return Err(err("Bridge line width must not exceed nozzle diameter", "bridge_line_width"));
                    }
                    if w > 0. && !(b.thick_bridges && b.thick_internal_bridges) && w < b.layer_height {
                        return Err(err("Line width too small", "bridge_line_width"));
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) fn check_templates(&self) -> Check {
        let c = &self.settings.config;
        let mut exact = false;
        for (text, key, lower, absolute) in [
            (
                &c.before_layer_change_gcode,
                "before_layer_change_gcode",
                "\"G92 E0\" was found in before_layer_change_gcode, but the G or E are not uppercase. Please change them to the exact uppercase \"G92 E0\".",
                "\"G92 E0\" was found in before_layer_change_gcode, which is incompatible with absolute extruder addressing.",
            ),
            (
                &c.layer_change_gcode,
                "layer_change_gcode",
                "\"G92 E0\" was found in layer_change_gcode, but the G or E are not uppercase. Please change them to the exact uppercase \"G92 E0\".",
                "\"G92 E0\" was found in layer_change_gcode, which is incompatible with absolute extruder addressing.",
            ),
        ] {
            let mut found = false;
            let mut upper = false;
            for line in text.lines() {
                if let Some(case) = reset(line) {
                    found = true;
                    upper |= case
                }
            }
            if found && !c.use_relative_e_distances {
                return Err(issue(absolute, key));
            }
            if found && !upper {
                return Err(issue(lower, key));
            }
            exact |= upper;
        }
        if c.use_relative_e_distances
            && !exact
            && !self.settings.is_bbl_printer
            && matches!(c.gcode_flavor, GCodeFlavor::MarlinFirmware | GCodeFlavor::MarlinLegacy)
        {
            return Err(issue(
                "Relative extruder addressing requires resetting the extruder position at each layer to prevent loss of floating point accuracy. Add \"G92 E0\" to layer_gcode.",
                "before_layer_change_gcode",
            ));
        }
        Ok(())
    }
    pub(super) fn check_bed(&self, ids: &[u32], v: &mut Validation) -> Check {
        let c = &self.settings.config;
        if !self.settings.is_bbl_printer && !c.support_multi_bed_types {
            return Ok(());
        }
        let temps = match c.curr_bed_type {
            BedType::Pc => &c.cool_plate_temp,
            BedType::Ep => &c.eng_plate_temp,
            BedType::Pei => &c.hot_plate_temp,
            BedType::Pte => &c.textured_plate_temp,
            BedType::Pct => &c.textured_cool_plate_temp,
            BedType::SuperTack => &c.supertack_plate_temp,
            BedType::Default => return Ok(()),
        };
        for &id in ids {
            if *get_at(temps, id as usize) == 0 {
                let plate = self.settings.plate_index + 1;
                let bed = BedType::MAP.name(c.curr_bed_type as i32).unwrap_or_default();
                let f = id + 1;
                let mut e = issue(format!("Plate {plate}: {bed} does not support filament {f}\n"), "").kind(Kind::Bed);
                e.params = vec![plate.to_string(), bed.into(), f.to_string()];
                if self.settings.is_bbl_printer {
                    return Err(e);
                }
                v.warn(e)
            }
        }
        Ok(())
    }
    pub(super) fn motion_warnings(&self, ids: &[u32], v: &mut Validation) {
        let c = &self.settings.config;
        let b = &self.settings.default_object_config;
        let r = &self.settings.default_region_config;
        let first = |keys: &[&'static str], limit: f64| {
            keys.iter().copied().find(|k| self.settings.full_config.abs_value_at(k, 0).is_ok_and(|x| x > limit))
        };
        let marlin = c.gcode_flavor == GCodeFlavor::MarlinFirmware;
        let j = c.machine_max_junction_deviation[0];
        let mut motion = None;
        if !(marlin && j > 0.) {
            if let Some((key, _)) = [
                ("outer_wall_jerk", b.outer_wall_jerk[0]),
                ("inner_wall_jerk", b.inner_wall_jerk[0]),
                ("default_jerk", b.default_jerk[0]),
            ]
            .into_iter()
            .find(|x| x.1 == 1.)
            {
                motion = Some(issue("Setting the jerk speed too low could lead to artifacts on curved surfaces", key))
            } else if b.default_jerk[0] > 0.
                && let Some(key) = first(
                    &[
                        "default_jerk",
                        "outer_wall_jerk",
                        "inner_wall_jerk",
                        "infill_jerk",
                        "top_surface_jerk",
                        "initial_layer_jerk",
                        "travel_jerk",
                    ],
                    c.machine_max_jerk_x[0].min(c.machine_max_jerk_y[0]),
                )
            {
                motion = Some(issue(
                    "The jerk setting exceeds the printer's maximum jerk (machine_max_jerk_x/machine_max_jerk_y).\nOrca will automatically cap the jerk speed to ensure it doesn't surpass the printer's capabilities.\nYou can adjust the maximum jerk setting in your printer's configuration to get higher speeds.",
                    key,
                ))
            }
        }
        if motion.is_none() {
            if marlin && b.default_junction_deviation[0] > j {
                motion = Some(issue(
                    "Junction deviation setting exceeds the printer's maximum value (machine_max_junction_deviation).\nOrca will automatically cap the junction deviation to ensure it doesn't surpass the printer's capabilities.\nYou can adjust the machine_max_junction_deviation value in your printer's configuration to get higher limits.",
                    "default_junction_deviation",
                ))
            }
            let limit = c.machine_max_acceleration_extruding[0];
            if limit > 0. && b.default_acceleration[0] > 0. {
                let separate = marlin || matches!(c.gcode_flavor, GCodeFlavor::Repetier | GCodeFlavor::RepRapFirmware);
                let keys = [
                    "default_acceleration",
                    "inner_wall_acceleration",
                    "outer_wall_acceleration",
                    "bridge_acceleration",
                    "initial_layer_acceleration",
                    "sparse_infill_acceleration",
                    "internal_solid_infill_acceleration",
                    "top_surface_acceleration",
                    "travel_acceleration",
                ];
                if let Some(key) = first(&keys[..keys.len() - usize::from(separate)], limit) {
                    motion = Some(issue(
                        "The acceleration setting exceeds the printer's maximum acceleration (machine_max_acceleration_extruding).\nOrca will automatically cap the acceleration speed to ensure it doesn't surpass the printer's capabilities.\nYou can adjust the machine_max_acceleration_extruding value in your printer's configuration to get higher speeds.",
                        key,
                    ))
                }
                let travel = c.machine_max_acceleration_travel[0];
                if separate && travel > 0. && b.travel_acceleration[0] > travel {
                    motion = Some(issue(
                        "The travel acceleration setting exceeds the printer's maximum travel acceleration (machine_max_acceleration_travel).\nOrca will automatically cap the travel acceleration speed to ensure it doesn't surpass the printer's capabilities.\nYou can adjust the machine_max_acceleration_travel value in your printer's configuration to get higher speeds.",
                        "travel_acceleration",
                    ))
                }
            }
        }
        if r.precise_outer_wall && r.wall_sequence != WallSequence::InnerOuter {
            v.warn(issue(
                "The precise wall option will be ignored for outer-inner or inner-outer-inner wall sequences.",
                "precise_outer_wall",
            ))
        }
        let count = c.adaptive_pressure_advance_model.len().max(*ids.last().unwrap() as usize + 1);
        for i in 0..count {
            if ids.contains(&(column_id(&c.filament_self_index, count, i) as u32))
                && *get_at(&c.adaptive_pressure_advance, i) != 0
                && *get_at(&c.enable_pressure_advance, i) != 0
            {
                let model = c
                    .adaptive_pressure_advance_model
                    .get(i)
                    .or_else(|| c.adaptive_pressure_advance_model.first())
                    .map_or("", String::as_str);
                let msg = if !model.split([',', '\n']).any(|x| x.trim().parse::<f64>().is_ok_and(|n| n != 0.)) {
                    "Adaptive pressure advance is enabled for one or more extruders, but no measurements have been entered in their Adaptive Pressure Advance model."
                } else if model.lines().any(invalid_pa) {
                    "The Adaptive Pressure Advance model for one or more extruders may contain invalid values."
                } else {
                    continue;
                };
                v.warn(issue(msg, "adaptive_pressure_advance_model"));
                break;
            }
        }
        if let Some(w) = motion {
            v.warn(w)
        }
    }
}
fn reset(line: &str) -> Option<bool> {
    let s = line.split(';').next()?.trim_matches([' ', '\t']);
    let tail = s.strip_prefix(['G', 'g'])?.strip_prefix("92")?.trim_start_matches([' ', '\t']);
    let number = tail.strip_prefix(['E', 'e'])?;
    let fraction = number.strip_prefix("0.").or_else(|| number.strip_prefix('.').filter(|x| !x.is_empty()));
    (number == "0" || fraction.is_some_and(|s| s.bytes().all(|b| b == b'0')))
        .then(|| s.starts_with('G') && tail.starts_with('E'))
}

fn invalid_pa(s: &str) -> bool {
    if s.trim().is_empty() {
        return false;
    }
    let mut fields = s.split(',').map(|x| {
        let x = x.trim();
        if x.bytes().all(|b| b.is_ascii_digit() || b == b'.') { x.parse::<f64>().ok() } else { None }
    });
    let [Some(pa), Some(flow), Some(accel)] = [(); 3].map(|_| fields.next().flatten()) else { return true };
    fields.next().is_some() || pa >= 2. || flow <= pa || accel <= flow
}
