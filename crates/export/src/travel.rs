//! GCode.cpp: moves without extrusion, and the retraction before them.
use crate::exporter::{Exporter, ExternalBoundary, fail, on};
use orca_config::enums::{ConfigEnum, GCodeFlavor, InfillPattern, RetractLiftEnforceType, ZHopType};
use orca_config::option::get_at;
use orca_gcode::LiftType;
use orca_geometry::*;
use orca_seams::travel::{Detour, external};
use orca_slicer::print::{Layer, Result};
use orca_toolpath::ExtrusionRole::{self, *};

/// What hangs over the edge on the last few layers of an object.
struct Overhangs<'a> {
    bounds: BoundingBox,
    layers: Vec<(BoundingBox, &'a Layer)>,
    shifts: Vec<Point>,
}

pub(crate) fn lift_type(hop: i32) -> LiftType {
    match ZHopType::from_i32(hop) {
        Some(ZHopType::Slope) => LiftType::Slope,
        Some(ZHopType::Spiral) => LiftType::Spiral,
        _ => LiftType::Normal,
    }
}

impl<'a> Exporter<'a> {
    pub(crate) fn unretract(&mut self, out: &mut String) {
        self.unretract_extra(out, 0.);
    }
    pub(crate) fn unretract_extra(&mut self, out: &mut String, extra: f32) {
        out.push_str(&self.writer.unlift());
        out.push_str(&self.writer.unretract(extra));
    }

    /// Finishes the last layer and remembers how high the next one is.
    pub fn change_layer(&mut self, out: &mut String, print_z: f64) {
        if self.layer_count > 0 {
            self.layer_index += 1;
            out.push_str(&self.writer.update_progress(self.layer_index as u32, self.layer_count, false));
        }
        let z = print_z + self.c.z_offset;
        let fi = self.fi();
        if on(&self.c.retract_when_changing_layer, fi) && self.writer.will_move_z(z) {
            let hop = *get_at(&self.c.z_hop_types, fi);
            let lift = if hop == ZHopType::Auto.to_i32() { LiftType::Spiral } else { lift_type(hop) };
            self.retract(out, false, false, lift, false, None);
        }
        self.writer.add_object_change_labels(out);
        if self.spiral_vase {
            let note = format!("move to next layer ({})", self.layer_index);
            out.push_str(&self.writer.travel_to_z(z, &note, false));
        }
        self.need_layer_lift = true;
        self.nominal_z = z;
        // The travel to the first path of the layer brings the nozzle there.
        self.writer.position[2] = z;
    }

    fn overhangs(&self) -> Vec<Overhangs<'a>> {
        let end = self.current.map_or(0., |l| l.print_z as f32);
        let start = (end - 0.4).max(0.);
        let origin = self.print.settings.origin;
        let origin = Point::new_scale(self.scale, origin[0], origin[1]);
        let mut objects: Vec<_> = self
            .print
            .objects
            .iter()
            .map(|o| {
                let mut bounds = BoundingBox::default();
                let mut layers = vec![];
                let near = o.layers.iter().skip_while(|l| l.print_z < f64::from(start));
                for layer in near.take_while(|l| l.print_z <= f64::from(end) + EPSILON) {
                    let own = layer.overhangs_for_lift.extents();
                    bounds.merge_box(own);
                    layers.push((own, layer));
                }
                let shifts = o.instances.iter().map(|i| i.shift - origin).collect();
                Overhangs { bounds, layers, shifts }
            })
            .collect();
        orca_clipper2::libstdcxx_sort::sort_by(&mut objects, |a, b| b.bounds.area().total_cmp(&a.bounds.area()));
        for o in &mut objects {
            orca_clipper2::libstdcxx_sort::sort_by(&mut o.layers, |a, b| b.0.area().total_cmp(&a.0.area()));
        }
        objects
    }

    /// Whether a travel passes over something that may have curled up.
    fn crosses_overhang(&self, travel: &Polyline) -> bool {
        let travel_box = BoundingBox::from_points(&travel.points, false);
        self.overhangs().iter().filter(|o| o.bounds.defined).any(|o| {
            o.shifts.iter().any(|&shift| {
                let mut bounds = o.bounds;
                bounds.offset(self.scale.scale(EPSILON));
                bounds.translate(shift);
                if !bounds.overlap(travel_box) || intersection_pl(travel, &[bounds.polygon()][..]).is_empty() {
                    return false;
                }
                o.layers.iter().flat_map(|l| &l.1.overhangs_for_lift).any(|overhang| {
                    let mut overhang = overhang.clone();
                    overhang.translate(shift);
                    overhang.extents().overlap(travel_box) && !intersection_pl(travel, &[overhang][..]).is_empty()
                })
            })
        })
    }

    /// How to lift the nozzle for a travel that needs a retraction.
    fn retraction_for(&self, travel: &Polyline, role: ExtrusionRole) -> Option<LiftType> {
        let (c, fi, scale) = (self.c, self.fi(), self.scale);
        if travel.length() < scale.scale(*get_at(&c.retraction_minimum_travel, fi)) {
            return Option::None;
        }
        let hop = *get_at(&c.z_hop_types, fi);
        let lift = || {
            if hop != ZHopType::Auto.to_i32() {
                return lift_type(hop);
            }
            // The nozzle is up again after this distance.
            let max_hop = c.z_hop.iter().fold(0f32, |max, z| max.max(*z as f32));
            let slope = self.writer.tools.travel_slope(self.filament());
            let reach = scale.scale(f64::from(max_hop) / slope.tan()) as f32;
            let (a, mut b) = (travel.points[0], travel.points[1]);
            let length = a.distance_to(b);
            if length > f64::from(reach) {
                b = a + (b - a).mul_trunc(f64::from(reach) / length);
            }
            let mut start = Polyline::new(vec![a, b]);
            let offset = self.writer.offset;
            start.translate(Point::new_scale(scale, self.origin[0] - offset[0], self.origin[1] - offset[1]));
            if self.crosses_overhang(&start) { LiftType::Spiral } else { LiftType::Slope }
        };
        if self.last_tag_role.is_perimeter() && self.last_tag_role != Perimeter {
            return Some(lift());
        }
        if matches!(role, SupportMaterial | SupportTransition)
            && self.support_islands().any(|island| {
                let travel_box = BoundingBox::from_points(&travel.points, false);
                island.extents().overlap(travel_box) && diff_pl(travel, std::slice::from_ref(island)).is_empty()
            })
        {
            return Option::None;
        }
        if !role.is_perimeter()
            && self.c.reduce_infill_retraction
            && self.r.sparse_infill_density > 0.
            && let Some((_, regions)) = &self.internal_regions
            && regions.travel_inside_internal_regions(travel, scale)
        {
            return Option::None;
        }
        Some(lift())
    }

    /// Plans around the walls of the layer.
    fn avoid_crossing(&mut self, to: Point) -> Result<Polyline> {
        let line = Line::new(self.last_pos, to);
        let limit = match self.c.max_travel_detour_distance {
            d if d.value <= 0. => Detour::Unlimited,
            d if d.percent => Detour::Percent(d.value),
            d => Detour::Millimeters(d.value),
        };
        let at = self.current.expect("travels around walls belong to a layer");
        let support = at.support.is_some();
        let kept = self.external.as_ref().is_some_and(|e| e.print_z == at.print_z && e.support == support);
        if (self.crossing.use_external || self.crossing.external_once) && !kept {
            let polygons = external(self.print, at.print_z, support, self.fallback_spacing(at.object))?;
            self.external = Some(ExternalBoundary { print_z: at.print_z, support, polygons });
        }
        let origin = Point::new_scale(self.scale, self.origin[0], self.origin[1]);
        let planner = &mut self.planner;
        planner.use_external = self.crossing.use_external;
        planner.external_once = self.crossing.external_once;
        let polygons = self.external.as_ref().map_or(&[][..], |e| &e.polygons);
        Ok(planner.travel_to(line, origin, polygons, limit, false).map_err(|e| fail(format!("{e:?}")))?.path)
    }

    fn travel_acceleration(&self, role: ExtrusionRole, short: bool) -> (u32, f64) {
        let (c, o, ni) = (self.c, self.o, self.ni());
        let round = |a: f64| if a > 0. { (a + 0.5).floor() as u32 } else { 0 };
        let accelerates = *get_at(&o.default_acceleration, ni) > 0.;
        let jerks = *get_at(&o.default_jerk, ni) > 0.;
        let (acceleration, jerk) = if self.is_first_layer() {
            let own = get_at(&c.initial_layer_travel_acceleration, ni).abs_value(*get_at(&o.travel_acceleration, ni));
            let jerk = get_at(&c.initial_layer_travel_jerk, ni).abs_value(*get_at(&o.travel_jerk, ni));
            (f64::from(own as u32), jerk)
        } else {
            let outer = *get_at(&o.outer_wall_acceleration, ni);
            let acceleration = match role {
                OverhangPerimeter if short => get_at(&o.bridge_acceleration, ni).abs_value(outer),
                ExternalPerimeter if short => outer,
                _ => *get_at(&o.travel_acceleration, ni),
            };
            let wall = matches!(role, ExternalPerimeter | OverhangPerimeter) && short;
            (acceleration, *get_at(if wall { &o.outer_wall_jerk } else { &o.travel_jerk }, ni))
        };
        (if accelerates { round(acceleration) } else { 0 }, if jerks { jerk.max(0.) } else { 0. })
    }

    fn route_exclusions(&mut self, travel: &mut Polyline, heights: (f64, f64)) -> bool {
        if self.spaces.is_empty() || self.writer.filament().is_none() {
            return false;
        }
        let tool = self.tool();
        let path = travel
            .points
            .iter()
            .map(|&p| {
                let [x, y] = self.point_to_gcode(p);
                // GCode.cpp constructs Point(double, double) here, which rounds.
                Point::rounded(self.scale.scale(x), self.scale.scale(y))
            })
            .collect();
        let Some(route) = self.spaces.get_mut(tool).and_then(|space| space.route(path, heights)) else { return false };
        travel.points = route
            .into_iter()
            .map(|p| self.gcode_to_point([self.scale.unscaled(p.x), self.scale.unscaled(p.y)]))
            .collect();
        true
    }

    /// Moves to a point, at the height of the layer or at `z`.
    pub fn travel_to(
        &mut self,
        out: &mut String,
        to: Point,
        role: ExtrusionRole,
        text: &str,
        z: Option<f64>,
    ) -> Result<()> {
        let startup = self.startup.filter(|_| !self.last_pos_defined && !self.writer.position_clear);
        let start = startup.map_or(self.last_pos, |p| self.gcode_to_point([p.position[0], p.position[1]]));
        let mut travel = Polyline::new(vec![start, to]);
        let external_once = self.crossing.external_once;
        let mut lift = self.retraction_for(&travel, role);
        let short = travel.length() < self.scale.scale(*get_at(&self.c.retraction_minimum_travel, self.fi()));
        let (acceleration, jerk) = self.travel_acceleration(role, short);
        if self.c.gcode_flavor == GCodeFlavor::Klipper {
            out.push_str(&self.writer.set_accel_and_jerk(acceleration, jerk).map_err(fail)?);
        } else {
            out.push_str(&self.writer.set_acceleration(acceleration, true));
            out.push_str(&self.writer.set_jerk_xy(jerk));
        }
        let avoids = self.c.reduce_crossing_wall && self.current.is_some();
        if avoids && !self.crossing.disabled_once && self.writer.position_clear {
            travel = self.avoid_crossing(to)?;
            lift = self.retraction_for(&travel, role);
        }
        let target = z.unwrap_or(self.nominal_z);
        let start_z = startup.filter(|p| p.axis_known[2]).map_or(self.writer.position[2], |p| p.position[2]);
        let mut rerouted = self.route_exclusions(&mut travel, (start_z, target));
        if rerouted {
            lift = self.retraction_for(&travel, role);
        }
        self.crossing.reset_once();
        if let Some(lift) = lift {
            let before = self.last_pos;
            self.retract(out, false, false, lift, false, role);
            if self.last_pos != before {
                // The wipe moved the nozzle.
                travel = Polyline::new(vec![self.last_pos, to]);
                if avoids {
                    self.crossing.external_once |= external_once;
                    travel = self.avoid_crossing(to)?;
                    if external_once {
                        self.crossing.reset_once();
                    }
                }
            }
            if !self.spaces.is_empty() {
                let [x, y] = self.point_to_gcode(to);
                let heights = self.writer.planned_travel_z([x, y, target], self.need_layer_lift);
                rerouted = self.route_exclusions(&mut travel, heights) || before == self.last_pos && rerouted;
            }
        } else {
            self.wipe.reset();
        }
        self.writer.add_object_change_labels(out);
        if travel.points.len() < 2 {
            return Ok(());
        }

        let lifted = self.writer.lifted > EPSILON && self.writer.position[2] > target + EPSILON;
        let slope = if rerouted && z.is_some() && !lifted {
            let [x, y] = self.point_to_gcode(travel.points[1]);
            (self.writer.planned_travel_z([x, y, target], self.need_layer_lift).1 <= target + EPSILON)
                .then(|| (self.writer.position[2], travel.length().max(1.)))
        } else {
            Option::None
        };
        let mut distance = 0.;
        let layer_z_first = travel.points.len() > 2 && !lifted;
        let last = travel.points.len() - 1;
        for (i, &p) in travel.points.iter().enumerate().skip(1) {
            let [x, y] = self.point_to_gcode(p);
            let height = if let Some((from, length)) = slope {
                distance += p.distance_to(travel.points[i - 1]);
                from + (target - from) * (distance / length).min(1.)
            } else if i == 1 && layer_z_first {
                self.nominal_z
            } else if i == last && (z.is_some() || !layer_z_first) {
                target
            } else {
                out.push_str(&self.writer.travel_to_xy([x, y], text));
                continue;
            };
            out.push_str(&self.writer.travel_to_xyz([x, y, height], text, self.need_layer_lift));
            self.need_layer_lift = false;
        }
        self.set_last_pos(travel.points[last]);
        Ok(())
    }

    /// `role` is what prints next. A lift follows at once or with the next travel.
    pub fn retract(
        &mut self,
        out: &mut String,
        toolchange: bool,
        last: bool,
        lift: LiftType,
        at_once: bool,
        role: ExtrusionRole,
    ) {
        if self.writer.filament().is_none() {
            return;
        }
        let (c, r, fi) = (self.c, self.r, self.fi());
        if on(&c.wipe, fi)
            && !self.wipe.path.points.is_empty()
            && self.scale.scale(*get_at(&c.wipe_distance, fi)) > self.scale.scaled_epsilon()
        {
            let lengths = self.wipe_lengths(toolchange);
            out.push_str(&self.writer.retract(true, lengths.before, toolchange));
            self.wipe(out, lengths.during, last);
        }
        // The turns of a Hilbert curve are too short for retractions.
        let hilbert = InfillPattern::HilbertCurve;
        if (!self.is_first_layer() || r.bottom_surface_pattern != hilbert)
            && (role != TopSolidInfill || r.top_surface_pattern != hilbert)
        {
            out.push_str(&self.writer.retract(false, 0., toolchange));
        }
        out.push_str(&self.writer.reset_e(false));

        let needs_lift =
            toolchange || self.writer.tools.retraction_length(self.filament()) > 0. || c.use_firmware_retraction;
        let after_top = matches!(self.last_role_but_gap_fill, TopSolidInfill | Ironing);
        use RetractLiftEnforceType::*;
        let where_ = RetractLiftEnforceType::from_i32(*get_at(&c.retract_lift_enforce, fi));
        let can_lift = match where_ {
            Some(AllSurfaces) => true,
            Some(BottomOnly | TopAndBottom) if self.layer_index == 0 => true,
            Some(TopOnly | TopAndBottom) => after_top,
            _ => false,
        };
        if needs_lift && can_lift {
            out.push_str(&if at_once {
                self.writer.eager_lift(lift)
            } else {
                self.writer.lazy_lift(lift, self.spiral_vase)
            });
        }
    }
}
