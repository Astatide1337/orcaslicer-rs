//! GCode.cpp: the G-code of walls, infill and support.
use crate::exporter::{Exporter, MultiFlow, Tag, fail, on};
use crate::overhang::{ProcessedPoint, SpeedLimits};
use crate::wipe_path::{
    self, WipeInwardSupport, offset_wipe_path_toward_support, wipe_offset_direction, wipe_on_loops_destination,
};
use orca_config::DynamicConfig;
use orca_config::cxx::{format_g, getline_split, stream_f64};
use orca_config::enums::{
    ArcFittingMode, GCodeFlavor, InfillPattern, SeamScarfType, SupportType, WallDirection, WallSequence,
};
use orca_config::option::{FloatOrPercent, Value, get_at};
use orca_gcode::quantize;
use orca_geometry::*;
use orca_slicer::print::Result;
use orca_toolpath::{
    ExtrusionEntity, ExtrusionEntityCollection, ExtrusionLoop, ExtrusionLoopSloped, ExtrusionPath, ExtrusionPathSloped,
    ExtrusionRole::{self, *},
    chain_extrusion_entities,
};
use std::borrow::Cow;
use std::f64::consts::PI;
use std::fmt::Write;

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    (1. - t) * a + t * b
}

/// The part of a line that must lie on the layer below for the fan to run at overhang speed.
fn fan_overlap(threshold: i32) -> f32 {
    match threshold {
        1 => 0.9,
        2 => 0.75,
        3 => 0.5,
        4 => 0.25,
        5 => 0.05,
        _ => -1.,
    }
}
fn overhang_fan_active(overlap: f32, threshold: i32, role: ExtrusionRole) -> bool {
    if matches!(role, BridgeInfill | OverhangPerimeter) {
        return true;
    }
    if threshold == 0 {
        return role == ExternalPerimeter;
    }
    let limit = fan_overlap(threshold);
    limit >= 0. && overlap <= limit
}

/// A polynomial of the layer height and the line width.
fn fitted_volumetric_speed(height: f64, width: f64, coefficients: &str) -> f64 {
    let cs: Vec<f64> = getline_split(coefficients, ' ').map(stream_f64).filter(|v| v.ok).map(|v| v.value).collect();
    let [a, b, c, d, e, f] = cs[..] else { return f64::MAX };
    if cs.iter().all(|c| *c == 0.) {
        return f64::MAX;
    }
    a * height * height + b * width * width + c * height * width + d * height + e * width + f
}

fn parser_role(role: ExtrusionRole) -> &'static str {
    match role {
        Perimeter => "Perimeter",
        ExternalPerimeter => "ExternalPerimeter",
        OverhangPerimeter => "OverhangPerimeter",
        InternalInfill => "InternalInfill",
        SolidInfill => "SolidInfill",
        TopSolidInfill => "TopSolidInfill",
        BottomSurface => "BottomSurface",
        BridgeInfill | InternalBridgeInfill => "BridgeInfill",
        GapFill => "GapFill",
        Ironing => "Ironing",
        Skirt => "Skirt",
        Brim => "Brim",
        SupportMaterial => "SupportMaterial",
        SupportMaterialInterface => "SupportMaterialInterface",
        SupportTransition => "SupportTransition",
        ExtrusionRole::WipeTower => "WipeTower",
        Custom | Mixed | None => "Mixed",
    }
}

/// How to print one path, beyond its own width and flow.
#[derive(Clone, Copy)]
struct Flow {
    mm3_per_mm: f64,
    e_per_mm: f64,
}

/// What stays the same along a path.
struct Run<'p> {
    path: &'p ExtrusionPath,
    sloped: Option<&'p ExtrusionPathSloped>,
    text: String,
    flow: Flow,
    acceleration: u32,
    speed: f64,
    marker: &'static str,
    /// The overhang fan, when it is enabled at all.
    fan: Option<i32>,
    adaptive_pa_overhangs: bool,
}

/// The entities that chaining turned around are copies.
pub(crate) fn chain<'e>(
    mut entities: Vec<&'e ExtrusionEntity>,
    start: Point,
    scale: Scale,
) -> Vec<Cow<'e, ExtrusionEntity>> {
    entities.retain(|e| e.endpoints().is_some());
    chain_extrusion_entities(&entities, Some(start), true, scale)
        .into_iter()
        .map(|(i, reversed)| {
            let mut e = Cow::Borrowed(entities[i]);
            if reversed {
                e.to_mut().reverse();
            }
            e
        })
        .collect()
}

impl<'a> Exporter<'a> {
    fn wipes(&self) -> bool {
        self.wipe.enable && on(&self.c.wipe, self.fi())
    }

    /// The mean flow of paths that share one pressure advance value.
    fn start_multi_flow<'p>(&mut self, paths: impl IntoIterator<Item = &'p ExtrusionPath>) {
        let (mut volume, mut length) = (0., 0.);
        for path in paths.into_iter().filter(|p| !p.no_extrusion) {
            let mm = path.length() * self.scale.factor();
            volume += path.mm3_per_mm * mm;
            length += mm;
        }
        self.multi_flow = MultiFlow { average: if length > 0. { volume / length } else { 0. }, pa_set: false };
    }

    #[allow(clippy::too_many_arguments)]
    pub fn extrude_loop(
        &mut self,
        out: &mut String,
        source: &ExtrusionLoop,
        text: &str,
        speed: Option<f64>,
        region: &[&ExtrusionEntity],
        start: Option<Point>,
        inward: Option<&WipeInwardSupport>,
    ) -> Result<()> {
        let (c, r, scale) = (self.c, self.r, self.scale);
        let mut path = source.clone();
        let hole = path.loop_role & ExtrusionLoop::HOLE != 0;
        if c.spiral_mode && !hole {
            path.set_counter_clockwise(r.wall_direction == WallDirection::CounterClockwise);
        }
        let last = start.unwrap_or(self.last_pos);
        let mut seam_overhang = f32::MIN;
        if !c.spiral_mode && text == "perimeter" {
            let at = self.current.expect("walls belong to a layer");
            let layer = at.id - self.print.objects[at.object].slicing.raft_layers();
            if let Some(overhang) = self.placers[at.object].place(layer, &mut path, last) {
                seam_overhang = overhang;
            }
        } else {
            path.split_at(last, false, scale.scale(0.001), scale);
        }
        let role = path.paths.first().map_or(None, |p| p.role);
        let nozzle = *get_at(&c.nozzle_diameter, self.tool());
        let mut slope = match r.seam_slope_type {
            SeamScarfType::External => !hole,
            SeamScarfType::All => true,
            _ => false,
        } && !c.spiral_mode
            && !c.belt_printer
            && (role == ExternalPerimeter || role == Perimeter && r.seam_slope_inner_walls)
            && self.layer_id() > 0;
        if slope && r.seam_slope_conditional {
            slope = path.is_smooth(f64::from(r.scarf_angle_threshold) * PI / 180., nozzle, scale);
        }
        if slope && r.seam_slope_conditional && r.scarf_overhang_threshold > 0. {
            let width = if role == ExternalPerimeter { r.outer_wall_line_width } else { r.inner_wall_line_width };
            let limit = r.scarf_overhang_threshold * f64::from(0.01f32) * width.abs_value(nozzle);
            slope = f64::from(seam_overhang) < limit;
        }
        let gap = scale.scale(r.seam_gap.abs_value(nozzle));
        let gap_mm = if slope || self.loop_clipping { gap * scale.factor() } else { 0. };
        let mut scarf_mm = 0.;
        let mut paths = path.clip_end(if self.loop_clipping && !slope { gap } else { 0. });
        if paths.is_empty() {
            return Ok(());
        }
        let ni = self.ni();
        let mut small = Option::None;
        let length: f64 = path.paths.iter().fold(0., |sum, p| sum + p.length());
        if speed.is_none() && length <= scale.scale(*get_at(&r.small_perimeter_threshold, ni)) * 2. * PI {
            let outer = *get_at(&r.outer_wall_speed, ni);
            let v = *get_at(&r.small_perimeter_speed, ni);
            small = Some(if v.value == 0. { outer * 0.5 } else { v.abs_value(outer) }).filter(|v| *v > 0.);
        }
        if r.wipe_before_external_loop
            && paths[0].polyline.points.len() > 1
            && paths[paths.len() - 1].polyline.points.len() > 1
            && paths[0].role == ExternalPerimeter
            && region.len() > 1
        {
            self.wipe_before_loop(out, &path, &paths, region, hole, nozzle, speed)?;
        }
        let speed_for = |p: &ExtrusionPath| small.filter(|_| !p.role.is_bridge() && p.role.is_perimeter()).or(speed);
        self.start_multi_flow(&paths);
        if !slope {
            for p in &paths {
                self.extrude(out, p, Option::None, text, speed_for(p))?;
                self.multi_flow.pa_set = true;
            }
        } else {
            let height = r.seam_slope_start_height;
            let mut ratio =
                if height.percent { height.value / 100. } else { height.value / f64::from(paths[0].height) };
            if ratio >= 1. {
                ratio = 0.99;
            }
            let whole = paths.iter().fold(0., |sum, p| sum + p.length() * scale.factor());
            let length = if r.seam_slope_entire_loop { whole } else { r.seam_slope_min_length.min(whole) };
            let segment = scale.scale(length / f64::from(r.seam_slope_steps));
            scarf_mm = length;
            let mut scarf = ExtrusionLoopSloped::new(&mut paths, gap, length, segment, ratio, scale);
            scarf.clip_slope(gap, scale);
            let sloped = |p| (Some(p), &(p as &ExtrusionPathSloped).path);
            let flat = scarf.paths.iter().map(|p| (Option::None, p));
            for (sloped, p) in scarf.starts.iter().map(sloped).chain(flat).chain(scarf.ends.iter().map(sloped)) {
                self.extrude(out, p, sloped, text, speed_for(p))?;
                self.multi_flow.pa_set = true;
            }
            if !scarf.ends.is_empty() {
                paths = scarf.paths;
                paths.extend(scarf.ends.into_iter().map(|p| p.path));
            }
        }
        if text == "perimeter" {
            self.seam_totals.gap += gap_mm as f32;
            self.seam_totals.scarf += scarf_mm as f32;
        }

        let ccw = path.polygon().is_counter_clockwise();
        let (first, last) = (&paths[0], &paths[paths.len() - 1]);
        let mut inside = Option::None;
        if r.wipe_on_loops
            && last.role == ExternalPerimeter
            && self.current.is_some()
            && r.wall_loops > 1
            && first.polyline.points.len() >= 2
            && last.polyline.points.len() >= 2
        {
            inside = wipe_on_loops_destination(&paths, scale.scale(nozzle), ccw, hole, scale);
        }
        if self.wipes() {
            self.wipe.update_path(&paths, false);
            let outer = paths.iter().find(|p| p.role == ExternalPerimeter);
            if r.wipe_inward
                && r.wipe_inward_distance.value > 0.
                && let Some(support) = inward.filter(|s| !s.inner_lines.is_empty())
                && let Some(outer) = outer
                && self.wipe.path.points.len() >= 2
            {
                let width = f64::from(outer.width);
                let limit = width * if r.wall_sequence == WallSequence::InnerOuter { 1. } else { 0.5 };
                let offset = scale.scale(r.wipe_inward_distance.abs_value(width).min(limit));
                if offset > scale.scaled_epsilon() {
                    let seam_end = last.polyline.points[last.polyline.points.len() - 1].xy();
                    let how = wipe_path::Wipe {
                        seam_start: first.polyline.points[0].xy(),
                        seam_end,
                        wipe_start: inside.unwrap_or(seam_end),
                        direction: wipe_offset_direction(ccw, hole),
                        offset,
                        max_length: scale.scale(*get_at(&c.wipe_distance, self.fi())),
                        scale,
                    };
                    let mut moved = self.wipe.path.clone();
                    let own: Vec<_> = moved.lines().collect();
                    let reach = scale.scale(nozzle.max(width));
                    let (inner, printed) = (&support.inner_lines, &support.printed_lines);
                    if offset_wipe_path_toward_support(&mut moved, how, inner, printed, &own, reach) {
                        self.wipe.path = moved;
                    }
                }
            }
        }
        if let Some(p) = inside {
            let to = self.point_to_gcode(p);
            self.writer.extrude_to_xy(out, to, Option::None, "move inwards before travel");
            self.set_last_pos(p);
        }
        Ok(())
    }

    /// Enters the outer wall from inside, where another wall hides the blob.
    #[allow(clippy::too_many_arguments)]
    fn wipe_before_loop(
        &mut self,
        out: &mut String,
        whole: &ExtrusionLoop,
        paths: &[ExtrusionPath],
        region: &[&ExtrusionEntity],
        hole: bool,
        nozzle: f64,
        speed: Option<f64>,
    ) -> Result<()> {
        let scale = self.scale;
        let ccw = whole.polygon().is_counter_clockwise();
        let (first, last) = (&paths[0], &paths[paths.len() - 1].polyline.points);
        let previous = first.polyline.points[1].xy();
        let current = first.polyline.points[0].xy();
        let mut next = last[last.len() - 1].xy();
        if next == current {
            next = last[last.len() - 2].xy();
        }
        // The side of the wall that is inside.
        let flip = ccw != hole;
        let (a, b) = if flip { (previous, next) } else { (next, previous) };
        let mut angle = current.ccw_angle(a, b) / 3.;
        if flip {
            angle *= -1.;
        }
        let d = [next.x as f64 - current.x as f64, next.y as f64 - current.y as f64];
        let norm = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let half = |width: f64| scale.scale(width) as Coord as f64 * 0.5;
        let t = 2. * half(nozzle).min((scale.scaled_f32(first.width)) as f64 * 0.5) / norm;
        let p = Point::new((current.x as f64 + d[0] * t) as Coord, (current.y as f64 + d[1] * t) as Coord)
            .rotated_about(angle, current);
        let radius = scale.scale(nozzle);
        let touching = region.iter().filter_map(|e| e.as_polyline()).filter(|line| {
            let lines = ScaledLines::new(line.lines());
            !lines.all_in_radius_squared(p, radius * radius).is_empty()
        });
        if touching.take(2).count() > 1 {
            let mut path = first.clone();
            path.polyline = Polyline3::from_polyline(&Polyline::new(vec![p, current]), 0);
            path.no_extrusion = true;
            path.mm3_per_mm = 0.;
            self.extrude_path(out, &path, "move inwards before retraction/seam", speed)?;
        }
        Ok(())
    }

    fn extrude_multi_path(
        &mut self,
        out: &mut String,
        paths: &[ExtrusionPath],
        text: &str,
        speed: Option<f64>,
    ) -> Result<()> {
        self.start_multi_flow(paths);
        for path in paths {
            self.extrude(out, path, Option::None, text, speed)?;
            self.multi_flow.pa_set = true;
        }
        if self.wipes() {
            self.wipe.update_path(paths, true);
        }
        Ok(())
    }

    pub fn extrude_path(
        &mut self,
        out: &mut String,
        path: &ExtrusionPath,
        text: &str,
        speed: Option<f64>,
    ) -> Result<()> {
        self.multi_flow = MultiFlow::default();
        self.extrude(out, path, Option::None, text, speed)?;
        if !self.wipes() {
            return Ok(());
        }
        let points = &path.polyline.points;
        self.wipe.path = path.polyline.to_polyline();
        if matches!(self.o.support_type, SupportType::TreeAuto | SupportType::Tree) && path.role.is_support() {
            let last = points[points.len() - 1];
            let near = self.scale.scale(0.2);
            if points[0].xy().distance_to(last.xy()) > near {
                // A tree wall ends beside itself. Go on from there instead of back over it.
                let mut min = near;
                let mut i = 0;
                while i < points.len() {
                    let d = points[i].distance_to(last);
                    min = min.min(d);
                    if min < near && d > min {
                        break;
                    }
                    i += 1;
                }
                self.wipe.path = Polyline3::new(points[i - 1..].to_vec()).to_polyline();
            }
        } else {
            self.wipe.path.reverse();
        }
        Ok(())
    }

    pub fn extrude_entity(
        &mut self,
        out: &mut String,
        entity: &ExtrusionEntity,
        text: &str,
        speed: Option<f64>,
        region: &[&ExtrusionEntity],
        inward: Option<&WipeInwardSupport>,
    ) -> Result<()> {
        match entity {
            ExtrusionEntity::Path(p) => self.extrude_path(out, p, text, speed),
            ExtrusionEntity::MultiPath { paths, .. } => self.extrude_multi_path(out, paths, text, speed),
            ExtrusionEntity::Loop(l) => self.extrude_loop(out, l, text, speed, region, Option::None, inward),
            ExtrusionEntity::Collection(_) => Err(fail("Invalid argument supplied to extrude()")),
        }
    }

    /// The walls of one region of an island. `r` has to be set to the region before.
    pub fn extrude_perimeters(
        &mut self,
        out: &mut String,
        walls: &[&ExtrusionEntity],
        first_layer: bool,
        infill_first: bool,
        unsupported_only: bool,
    ) -> Result<()> {
        let r = self.r;
        if if first_layer { infill_first } else { r.is_infill_first != infill_first } {
            return Ok(());
        }
        // GCode.cpp reapplies this calibration override after object and region settings.
        use orca_calibration::Mode::{PressureLine, PressurePattern, PressureTower, Retraction};
        let calibration_disables_inward =
            matches!(self.calibration, Some((PressureLine | PressurePattern | PressureTower | Retraction, _)));
        let mut inward = (self.wipes()
            && !calibration_disables_inward
            && r.wipe_inward
            && r.wipe_inward_distance.value > 0.
            && self.scale.scale(*get_at(&self.c.wipe_distance, self.fi())) > self.scale.scaled_epsilon())
        .then(WipeInwardSupport::default);
        if let Some(inward) = inward.as_mut().filter(|_| r.wall_sequence != WallSequence::InnerOuter) {
            let mut all = WipeInwardSupport::default();
            for wall in walls {
                all.append(wall);
            }
            inward.inner_lines = all.inner_lines;
            inward.inner_lines_complete = true;
        }
        let waits = |e: &ExtrusionEntity| matches!(e, ExtrusionEntity::Loop(l) if l.print_after_infill);
        if let Some(inward) = inward.as_mut().filter(|_| !infill_first && unsupported_only) {
            for wall in walls.iter().filter(|w| !waits(w)) {
                inward.append(wall);
            }
        }
        for wall in walls {
            if !infill_first && waits(wall) != unsupported_only {
                continue;
            }
            self.extrude_entity(out, wall, "perimeter", Option::None, walls, inward.as_ref())?;
            if let Some(inward) = &mut inward {
                inward.append(wall);
            }
        }
        Ok(())
    }

    /// The infill of one region of an island. `r` has to be set to the region before.
    pub fn extrude_infill(&mut self, out: &mut String, fills: &[&ExtrusionEntity]) -> Result<()> {
        let ironing = fills.first().is_some_and(|f| f.role() == Ironing);
        let text = if ironing { "ironing" } else { "infill" };
        for fill in chain(fills.to_vec(), self.last_pos, self.scale) {
            match fill.as_ref() {
                ExtrusionEntity::Collection(c) if c.no_sort => {
                    for e in &c.entities {
                        self.extrude_entity(out, e, text, Option::None, &[], Option::None)?;
                    }
                }
                ExtrusionEntity::Collection(c) => {
                    for e in chain(c.entities.iter().collect(), self.last_pos, self.scale) {
                        self.extrude_entity(out, &e, text, Option::None, &[], Option::None)?;
                    }
                }
                e => self.extrude_entity(out, e, text, Option::None, &[], Option::None)?,
            }
        }
        Ok(())
    }

    fn support_speed(&self, length: f64, role: ExtrusionRole) -> Option<f64> {
        let (o, ni) = (self.o, self.ni());
        let threshold = self.scale.scale(*get_at(&o.small_support_perimeter_threshold, ni)) * 2. * PI;
        if !role.is_support() || length > threshold {
            return Option::None;
        }
        let interface = role == SupportMaterialInterface;
        let base = *get_at(if interface { &o.support_interface_speed } else { &o.support_speed }, ni);
        let small = *get_at(&o.small_support_perimeter_speed, ni);
        Some(if small.value == 0. { base * 0.5 } else { small.abs_value(base) }).filter(|v| *v > 0.)
    }

    /// Support paths of one role. `Mixed` stands for all but ironing.
    pub fn extrude_support(
        &mut self,
        out: &mut String,
        fills: &ExtrusionEntityCollection,
        role: ExtrusionRole,
    ) -> Result<()> {
        let before = std::mem::replace(&mut self.writer.force_standard_precision, role != Ironing);
        let result = self.extrude_support_paths(out, fills, role);
        self.writer.force_standard_precision = before;
        result
    }
    fn extrude_support_paths(
        &mut self,
        out: &mut String,
        fills: &ExtrusionEntityCollection,
        wanted: ExtrusionRole,
    ) -> Result<()> {
        let selected = |e: &&ExtrusionEntity| e.role() == wanted || wanted == Mixed && e.role() != Ironing;
        let entities: Vec<_> = fills.entities.iter().filter(selected).collect();
        let entities = if fills.no_sort {
            entities.into_iter().map(Cow::Borrowed).collect()
        } else {
            chain(entities, self.last_pos, self.scale)
        };
        for e in entities {
            let role = e.role();
            let text = match role {
                SupportMaterial => "support material",
                SupportMaterialInterface => "support material interface",
                Ironing => "support ironing",
                _ => "support transition",
            };
            if let ExtrusionEntity::Collection(c) = e.as_ref() {
                self.extrude_support(out, c, wanted)?;
                continue;
            }
            let speed = self.support_speed(e.length().unwrap_or(0.), role);
            self.extrude_entity(out, &e, text, speed, &[], Option::None)?;
        }
        Ok(())
    }

    /// Whether short lines of this path get less material.
    fn compensates_small_areas(&self, path: &ExtrusionPath) -> bool {
        let r = self.r;
        let supported = |p| {
            use InfillPattern::*;
            matches!(p, Rectilinear | AlignedRectilinear | Monotonic | MonotonicLine)
        };
        self.small_areas.is_some()
            && r.small_area_infill_flow_compensation
            && (self.is_first_layer() && supported(r.bottom_surface_pattern)
                || path.role == SolidInfill && supported(r.internal_solid_infill_pattern)
                || path.role == TopSolidInfill && supported(r.top_surface_pattern))
    }

    fn print_acceleration(&self, role: ExtrusionRole) -> u32 {
        let (o, ni) = (self.o, self.ni());
        let default = *get_at(&o.default_acceleration, ni);
        if default <= 0. {
            return 0;
        }
        let outer = *get_at(&o.outer_wall_acceleration, ni);
        let first = *get_at(&o.initial_layer_acceleration, ni);
        let own = match role {
            _ if self.path_first() && first > 0. => first,
            role if role.is_bridge() => get_at(&o.bridge_acceleration, ni).abs_value(outer),
            InternalInfill => get_at(&o.sparse_infill_acceleration, ni).abs_value(default),
            SolidInfill => get_at(&o.internal_solid_infill_acceleration, ni).abs_value(default),
            ExternalPerimeter => outer,
            Perimeter => *get_at(&o.inner_wall_acceleration, ni),
            TopSolidInfill => *get_at(&o.top_surface_acceleration, ni),
            _ => 0.,
        };
        ((if own > 0. { own } else { default }) + 0.5).floor() as u32
    }
    fn print_jerk(&self, role: ExtrusionRole) -> f64 {
        let (o, ni) = (self.o, self.ni());
        let default = *get_at(&o.default_jerk, ni);
        if default <= 0. {
            return 0.;
        }
        let first = *get_at(&o.initial_layer_jerk, ni);
        if self.path_first() && first > 0. {
            return first;
        }
        let infill = *get_at(&o.infill_jerk, ni);
        let own = match role {
            ExternalPerimeter => *get_at(&o.outer_wall_jerk, ni),
            Perimeter => *get_at(&o.inner_wall_jerk, ni),
            TopSolidInfill => {
                let top = *get_at(&o.top_surface_jerk, ni);
                if top > 0. { top } else { infill }
            }
            role if role.is_infill() => infill,
            _ => 0.,
        };
        if own > 0. { own } else { default }
    }

    fn flow(&self, path: &ExtrusionPath, sloped: bool) -> Flow {
        let (o, r) = (self.o, self.r);
        let mut v = path.mm3_per_mm * r.print_flow_ratio;
        v *= get_at(&self.c.filament_flow_ratio, self.fi());
        match path.role {
            TopSolidInfill => v *= get_at(&r.top_solid_infill_flow_ratio, self.ni()),
            BottomSurface => v *= r.bottom_solid_infill_flow_ratio,
            InternalBridgeInfill => v *= r.internal_bridge_flow,
            Brim => v *= o.brim_flow_ratio,
            _ if sloped => v *= r.scarf_joint_flow_ratio,
            _ => {}
        }
        if o.set_other_flow_ratios {
            match path.role {
                ExternalPerimeter => v *= r.outer_wall_flow_ratio,
                Perimeter => v *= r.inner_wall_flow_ratio,
                OverhangPerimeter => v *= r.overhang_flow_ratio,
                InternalInfill => v *= r.sparse_infill_flow_ratio,
                SolidInfill => v *= r.internal_solid_infill_flow_ratio,
                GapFill => v *= r.gap_fill_flow_ratio,
                SupportMaterial => v *= o.support_flow_ratio,
                SupportMaterialInterface => v *= o.support_interface_flow_ratio,
                _ => {}
            }
            if self.path_first() && !matches!(path.role, Brim | Skirt) {
                v *= r.first_layer_flow_ratio;
            }
        }
        if let Some((share, _)) = self.sublayer {
            v *= share;
        }
        Flow { mm3_per_mm: v, e_per_mm: v / self.writer.tools.filament_crossection(self.filament()) }
    }

    fn speed(&mut self, path: &ExtrusionPath, sloped: bool, flow: Flow, speed: Option<f64>) -> Result<f64> {
        let (c, o, r) = (self.c, self.o, self.r);
        let (fi, ni) = (self.fi(), self.ni());
        let mm3 = flow.mm3_per_mm;
        let scarf = |v: f64| if sloped { v.min(r.scarf_joint_speed.abs_value(v)) } else { v };
        let mut speed = match speed {
            Some(v) => v,
            Option::None => match path.role {
                Perimeter => scarf(*get_at(&r.inner_wall_speed, ni)),
                ExternalPerimeter => scarf(self.calibration_speed.unwrap_or(*get_at(&r.outer_wall_speed, ni))),
                InternalBridgeInfill => get_at(&r.internal_bridge_speed, ni).abs_value(*get_at(&r.bridge_speed, ni)),
                OverhangPerimeter | SupportTransition | BridgeInfill => *get_at(&r.bridge_speed, ni),
                InternalInfill => *get_at(&r.sparse_infill_speed, ni),
                SolidInfill => *get_at(&r.internal_solid_infill_speed, ni),
                TopSolidInfill => *get_at(&r.top_surface_speed, ni),
                Ironing => {
                    let own = r.filament_ironing_speed.get(fi).or(r.filament_ironing_speed.first());
                    own.copied().filter(|v| !v.is_nan()).unwrap_or(r.ironing_speed)
                }
                BottomSurface => *get_at(&c.initial_layer_infill_speed, ni),
                GapFill => *get_at(&r.gap_infill_speed, ni),
                SupportMaterial => *get_at(&o.support_speed, ni),
                SupportMaterialInterface => *get_at(&o.support_interface_speed, ni),
                _ => return Err(fail("Invalid speed")),
            },
        };
        let limit = *get_at(&c.filament_max_volumetric_speed, fi);
        if speed == 0. {
            let mut limit = limit;
            if on(&c.filament_adaptive_volumetric_speed, fi) {
                let coefficients = get_at(&c.volumetric_speed_coefficients, fi);
                let (height, width) = (f64::from(path.height), f64::from(path.width));
                limit = limit.min(fitted_volumetric_speed(height, width, coefficients));
            }
            speed = limit / mm3;
        }
        let first =
            |walls: bool| *get_at(if walls { &c.initial_layer_speed } else { &c.initial_layer_infill_speed }, ni);
        let layer = self.state.belt_layer.unwrap_or_else(|| if self.path_first() { 0 } else { self.layer_id() });
        let above_raft = layer - o.raft_layers;
        if self.path_first() || self.object_layer_over_raft {
            if path.role != BottomSurface {
                speed = first(path.role.is_perimeter() || path.role == Brim);
            }
        } else if c.slow_down_layers > 1 && above_raft > 0 && above_raft < c.slow_down_layers {
            let first = first(path.role.is_perimeter());
            if first < speed {
                speed = speed.min(lerp(first, speed, f64::from(above_raft) / f64::from(c.slow_down_layers)));
            }
        }
        if path.role == Skirt && c.skirt_speed > 0. {
            speed = c.skirt_speed;
        }
        if limit > 0. {
            speed = speed.min(limit / mm3);
        }
        if path.role == ExternalPerimeter && c.resonance_avoidance {
            let (min, max) = (c.min_resonance_avoidance_speed, c.max_resonance_avoidance_speed);
            if speed > max {
                self.resonance_avoidance = false;
            }
            if self.resonance_avoidance && speed < max {
                speed = if speed < min + ((max - min) / 2.) { speed.min(min) } else { max };
            }
            self.resonance_avoidance = true;
        }
        Ok(speed)
    }

    /// The path in parts that hang over the layer below by different amounts, with a speed for each.
    fn split_at_overhangs(&self, run: &Run) -> Vec<ProcessedPoint> {
        let (c, r) = (self.c, self.r);
        let (fi, ni) = (self.fi(), self.ni());
        let (path, mm3) = (run.path, run.flow.mm3_per_mm);
        let role = path.role;
        let slows = on(&r.enable_overhang_speed, ni);
        let fan = on(&c.enable_overhang_bridge_fan, fi) && self.cooling_markers;
        if !(slows || fan)
            || self.path_first()
            || self.object_layer_over_raft
            || !(role.is_bridge() || role.is_perimeter())
        {
            return vec![];
        }
        let mut reference =
            *get_at(if role == ExternalPerimeter { &r.outer_wall_speed } else { &r.inner_wall_speed }, ni);
        let limit = *get_at(&c.filament_max_volumetric_speed, fi);
        if reference == 0. {
            reference = limit / mm3;
        }
        if limit > 0. {
            reference = reference.min(limit / mm3);
        }
        if run.sloped.is_some() {
            reference = reference.min(r.scarf_joint_speed.abs_value(reference));
        }
        let fan_overlap = if fan && !matches!(role, BridgeInfill | OverhangPerimeter) {
            fan_overlap(*get_at(&c.overhang_fan_threshold, fi))
        } else {
            -1.
        };
        let percent = |v: f64| FloatOrPercent::new(v, true);
        let level = |v: &Vec<FloatOrPercent>| {
            let v = get_at(v, ni).abs_value(reference);
            percent(if v < 0.5 { 100. } else { v * 100. / reference })
        };
        let bridge = percent(*get_at(&r.bridge_speed, ni) * 100. / reference);
        let curled = on(&r.slowdown_for_curled_perimeters, ni);
        let unsupported = if curled && role != BridgeInfill { level(&r.overhang_4_4_speed) } else { bridge };
        let speeds = [
            percent(100.),
            level(&r.overhang_1_4_speed),
            level(&r.overhang_2_4_speed),
            level(&r.overhang_3_4_speed),
            level(&r.overhang_4_4_speed),
            unsupported,
        ];
        let limits = SpeedLimits {
            overlaps: &[90., 75., 50., 25., 13., 0.],
            speeds: &speeds,
            external_perimeter_speed: reference as f32,
            original_speed: run.speed as f32,
            slow_down_for_curled_edges: curled,
            fan_overlap,
        };
        let object = self.current.map_or(usize::MAX, |l| l.object);
        let mut points = self.estimator.estimate(object, path, &limits, self.scale);
        if !slows {
            for p in &mut points {
                p.speed = run.speed as f32;
            }
        }
        points
    }

    fn role_change_gcode(&mut self, out: &mut String, role: ExtrusionRole) -> Result<()> {
        let filament = self.filament();
        let templates = [
            ("change_extrusion_role_gcode", &self.c.change_extrusion_role_gcode),
            ("filament_change_extrusion_role_gcode", get_at(&self.c.filament_change_extrusion_role_gcode, filament)),
            ("process_change_extrusion_role_gcode", &self.c.process_change_extrusion_role_gcode),
        ];
        if templates.iter().all(|(_, t)| t.is_empty()) {
            return Ok(());
        }
        let mut config = DynamicConfig::default();
        config.insert("extrusion_role", Value::String(parser_role(role).into()));
        config.insert("last_extrusion_role", Value::String(parser_role(self.last_role).into()));
        config.insert("layer_num", Value::Int(self.layer_index + 1));
        config.insert("layer_z", Value::Float(self.current.map_or(f64::from(self.last_height), |l| l.print_z)));
        for (name, template) in templates.into_iter().filter(|(_, t)| !t.is_empty()) {
            out.push_str(&self.custom_gcode(name, template, filament, Some(&config)));
            out.push('\n');
        }
        Ok(())
    }

    fn pa_tag(&self, out: &mut String, run: &Run, mm3: f64, role_change: bool, overhang: bool) {
        writeln!(
            out,
            "; PA_CHANGE:T{} MM3MM:{} ACCEL:{} BR:{} RC:{} OV:{}",
            self.fi(),
            format_g(mm3, 6),
            run.acceleration,
            u8::from(matches!(run.path.role, BridgeInfill | OverhangPerimeter)),
            u8::from(role_change),
            u8::from(overhang),
        )
        .unwrap();
    }
    /// A new pressure advance value when the speed changes within a role.
    fn pa_ramp(&mut self, out: &mut String, run: &Run, from: f64, to: f64, notes: [&str; 2]) {
        let mm3 = run.flow.mm3_per_mm;
        if mm3 <= 0. || (from - to).abs() <= EPSILON && (mm3 - self.last_mm3_per_mm).abs() <= EPSILON {
            return;
        }
        let down = from > to;
        if self.c.gcode_comments {
            writeln!(out, "; {}", notes[usize::from(!down)]).unwrap();
        }
        // Not a change of the role, but the processor has to act as if it was one.
        self.pa_tag(out, run, mm3, true, down);
        self.last_mm3_per_mm = mm3;
    }

    fn role_fan(&mut self, out: &mut String, role: ExtrusionRole, name: &str, on: bool) {
        let i = role as usize;
        if on {
            if !self.fans.on[i] || self.fans.layer[i] != self.layer_index {
                writeln!(out, ";{name}_FAN_START").unwrap();
                self.fans.on[i] = true;
                self.fans.layer[i] = self.layer_index;
            }
        } else if self.fans.on[i] {
            writeln!(out, ";{name}_FAN_END").unwrap();
            self.fans.on[i] = false;
            self.fans.layer[i] = -1;
        }
    }
    fn role_fans(&mut self, out: &mut String, run: &Run, overhang: bool) {
        if !self.cooling_markers {
            return;
        }
        let role = run.path.role;
        if run.fan.is_some() {
            self.role_fan(out, OverhangPerimeter, "_OVERHANG", overhang);
            self.role_fan(out, InternalBridgeInfill, "_INTERNAL_BRIDGE", role == InternalBridgeInfill);
        }
        let interface = *get_at(&self.c.support_material_interface_fan_speed, self.fi()) >= 0;
        self.role_fan(out, SupportMaterialInterface, "_SUPP_INTERFACE", interface && role == SupportMaterialInterface);
        let ironing = *get_at(&self.c.ironing_fan_speed, self.fi()) >= 0;
        self.role_fan(out, Ironing, "_IRONING", ironing && role == Ironing);
    }

    /// The filament for one line in mm, and a comment when a small area gets less than usual.
    fn filament_for<'t>(&self, run: &'t Run, length: f64) -> (f64, Cow<'t, str>) {
        let e = run.flow.e_per_mm * length;
        let mut text = Cow::Borrowed(run.text.as_str());
        if !self.compensates_small_areas(run.path) {
            return (e, text);
        }
        let less = self.small_areas.as_ref().unwrap().modify_flow(
            self.state.original_length.unwrap_or(length),
            e,
            run.path.role,
        );
        if self.c.gcode_comments && e > 0. && e != less {
            text = format!("{} | Old Flow Value: {e:.5} Length: {length:.5}", run.text).into();
        }
        (less, text)
    }

    /// Extrudes one line. `along` is the part of the path that lies behind its end.
    #[allow(clippy::too_many_arguments)]
    fn line_to(
        &mut self,
        out: &mut String,
        run: &Run,
        [x, y]: [f64; 2],
        z: Coord,
        length: f64,
        along: f64,
        forced: bool,
    ) -> Result<()> {
        let (e, text) = self.filament_for(run, length);
        let path = run.path;
        let none = path.no_extrusion && forced;
        if path.z_contoured {
            let dz = self.scale.unscaled(z);
            let height = f64::from(path.height);
            let ratio = if path.role == Ironing { 1. } else { (height + dz) / height };
            let z = self.nominal_z + dz;
            if z < 0.1 {
                return Err(fail("GCode: very low z"));
            }
            self.writer.extrude_to_xyz(out, [x, y, z], Some(e * ratio), &text);
        } else if let Some(sloped) = run.sloped {
            let slope = sloped.interpolate(along);
            let z = self.sloped_z(path, slope.z_ratio);
            self.writer.extrude_to_xyz(out, [x, y, z], (!none).then_some(e * slope.e_ratio), &text);
        } else {
            self.writer.extrude_to_xy(out, [x, y], (!none).then_some(e), &text);
        }
        Ok(())
    }
    fn sloped_z(&self, path: &ExtrusionPath, ratio: f64) -> f64 {
        lerp(self.nominal_z - f64::from(path.height), self.nominal_z, ratio)
    }

    fn path_first(&self) -> bool {
        self.state.belt_layer.map_or_else(|| self.is_first_layer(), |l| l == 0)
    }
    fn extrude(
        &mut self,
        out: &mut String,
        path: &ExtrusionPath,
        sloped: Option<&ExtrusionPathSloped>,
        text: &str,
        speed: Option<f64>,
    ) -> Result<()> {
        if let Some(f) = self.floor() {
            self.belt_travel(path);
            if !path.z_contoured && sloped.is_none() {
                let parts = f.split(path, self.c.slow_down_layers);
                if parts.len() > 1 {
                    for (part, lengths) in parts {
                        self.state.uncut = lengths;
                        self.state.belt_layer = Some(f.layer(&part));
                        self.extrude_piece(out, &part, Option::None, text, speed)?;
                    }
                    self.state.uncut.clear();
                    self.state.belt_layer = Option::None;
                    return Ok(());
                }
            }
            self.state.belt_layer = Some(f.layer(path));
        }
        let result = self.extrude_piece(out, path, sloped, text, speed);
        self.state.belt_layer = Option::None;
        result
    }
    fn extrude_piece(
        &mut self,
        out: &mut String,
        path: &ExtrusionPath,
        sloped: Option<&ExtrusionPathSloped>,
        text: &str,
        speed: Option<f64>,
    ) -> Result<()> {
        let mut text = Cow::Borrowed(text);
        if path.role.is_bridge() {
            text = format!("{text} (bridge)").into();
        }
        let role = path.role;
        let first = path.polyline.points[0];
        let start_z =
            (path.z_contoured && path.polyline.points.len() > 1).then(|| self.scale.unscaled(first.z) + self.nominal_z);
        let slope_z = sloped.map(|s| self.sloped_z(path, s.begin.z_ratio));
        let slope_moves = sloped.is_some_and(|s| !s.is_flat()) && self.writer.will_move_z(slope_z.unwrap());
        if !self.last_pos_defined || self.last_pos != first.xy() || self.need_layer_lift || slope_moves {
            let undefined = !self.last_pos_defined;
            let note = format!("move to first {text} point");
            self.travel_to(out, first.xy(), role, &note, slope_z.or(start_z))?;
            if !slope_moves && (undefined || self.need_layer_lift) {
                let note = if undefined { "ensure Z matches planned layer height" } else { "" };
                out.push_str(&self.writer.travel_to_z(self.nominal_z, note, true));
            }
            self.need_layer_lift = false;
        }
        let digits = 3 + usize::from(self.c.high_precision_gcode);
        let differs =
            |z: f64, writer: &orca_gcode::GCodeWriter| quantize(z, digits) != quantize(writer.position[2], digits);
        if let Some(z) = start_z.filter(|z| differs(*z, &self.writer)) {
            out.push_str(&self.writer.travel_to_z(z, "set Z for contouring", true));
        }
        if !path.z_contoured && sloped.is_none() && differs(self.nominal_z, &self.writer) {
            out.push_str(&self.writer.travel_to_z(self.nominal_z, "reset Z after contouring", true));
        }
        self.writer.add_object_change_labels(out);
        self.unretract(out);

        let acceleration = self.print_acceleration(role);
        let jerk = self.print_jerk(role);
        if self.c.gcode_flavor == GCodeFlavor::Klipper {
            out.push_str(&self.writer.set_accel_and_jerk(acceleration, jerk).map_err(fail)?);
        } else {
            out.push_str(&self.writer.set_acceleration(acceleration, false));
            out.push_str(&self.writer.set_jerk_xy(jerk));
        }
        let flow = self.flow(path, sloped.is_some());
        let speed = self.speed(path, sloped.is_some(), flow, speed)?;
        let (c, fi) = (self.c, self.fi());
        let adaptive_pa = !matches!(
            self.calibration,
            Some((orca_calibration::Mode::PressureTower | orca_calibration::Mode::PressurePattern, _))
        ) && on(&c.adaptive_pressure_advance, fi)
            && on(&c.enable_pressure_advance, fi);
        let run = Run {
            path,
            sloped,
            text: text.into_owned(),
            flow,
            acceleration,
            speed,
            marker: match role {
                _ if !self.cooling_markers => "",
                ExternalPerimeter => ";_EXTRUDE_SET_SPEED;_EXTERNAL_PERIMETER",
                _ => ";_EXTRUDE_SET_SPEED",
            },
            fan: on(&c.enable_overhang_bridge_fan, fi).then(|| *get_at(&c.overhang_fan_threshold, fi)),
            adaptive_pa_overhangs: adaptive_pa && on(&c.adaptive_pressure_advance_overhangs, fi),
        };
        let points = self.split_at_overhangs(&run);
        let mut segmented = points.iter().any(|p| (f64::from(p.speed) - speed).abs() > 1.);
        let mut fan_active = false;
        if let Some(threshold) = run.fan
            && self.cooling_markers
            && !matches!(role, BridgeInfill | OverhangPerimeter)
        {
            let limit = fan_overlap(threshold);
            if limit >= 0. && !points.is_empty() {
                fan_active = points[0].overlap <= limit;
                segmented |= points.windows(2).any(|w| (w[0].overlap <= limit) != (w[1].overlap <= limit));
            }
        }
        fan_active |= run.fan.is_some_and(|threshold| {
            matches!(role, BridgeInfill | OverhangPerimeter) || threshold == 0 && role == ExternalPerimeter
        });

        let role_change = self.last_role != role;
        let evaluate_pa = adaptive_pa && (role_change || !self.multi_flow.pa_set);
        if role_change {
            self.role_change_gcode(out, role)?;
            if self.role_markers {
                writeln!(out, ";_EXTRUSION_ROLE:{}", role as u8).unwrap();
            }
        }
        self.last_role = role;
        self.describe(out, path);
        if evaluate_pa {
            let average = self.multi_flow.average;
            let mm3 = if average > 0. { average } else { flow.mm3_per_mm };
            if mm3 > 0. {
                self.pa_tag(out, &run, mm3, role_change, role == OverhangPerimeter);
            }
        }
        if segmented {
            self.extrude_segments(out, &run, &points)?;
        } else {
            let f = speed * 60.;
            if run.adaptive_pa_overhangs && !evaluate_pa {
                let notes = ["Ramp down-non-variable", "Ramp up-non-variable"];
                self.pa_ramp(out, &run, self.writer.current_speed, f, notes);
            }
            self.writer.set_speed(out, f, "", run.marker);
            self.role_fans(out, &run, fan_active);
            self.extrude_lines(out, &run)?;
        }
        if self.cooling_markers {
            out.push_str(";_EXTRUDE_END\n");
        }
        if role != GapFill {
            self.last_role_but_gap_fill = role;
        }
        self.set_last_pos(path.polyline.points[path.polyline.points.len() - 1].xy());
        Ok(())
    }

    /// Comments for the preview.
    fn describe(&mut self, out: &mut String, path: &ExtrusionPath) {
        let after_tower = self.last_tag_role == ExtrusionRole::WipeTower;
        if path.role != self.last_tag_role {
            self.last_tag_role = path.role;
            writeln!(out, ";{}{}", self.tag(Tag::Role), path.role.name()).unwrap();
        }
        if after_tower || self.last_width != path.width {
            self.last_width = path.width;
            writeln!(out, ";{}{}", self.tag(Tag::Width), format_g(path.width.into(), 6)).unwrap();
        }
        let height = self.sublayer.map_or(path.height, |(_, height)| height as f32);
        if after_tower || f64::from((self.last_height - height).abs()) > EPSILON {
            self.last_height = height;
            writeln!(out, ";{}{}", self.tag(Tag::Height), format_g(height.into(), 6)).unwrap();
        }
    }

    /// The whole path at one speed.
    fn extrude_lines(&mut self, out: &mut String, run: &Run) -> Result<()> {
        let path = run.path;
        let factor = self.scale.factor();
        let line = &path.polyline;
        if self.c.enable_arc_fitting == ArcFittingMode::Disabled
            || line.fitting_result.is_empty()
            || self.c.spiral_mode
            || run.sloped.is_some()
            || path.z_contoured
            || !self.writer.kinematics.supports_arc_moves()
        {
            let total = if run.sloped.is_some() { line.length() * factor } else { 0. };
            let mut along = 0.;
            for (i, l) in line.lines().enumerate() {
                let length = l.length() * factor;
                if length < EPSILON {
                    continue;
                }
                along += length;
                let to = self.point_to_gcode(l.b.xy());
                self.belt_tag(out, path, l.midpoint());
                self.state.original_length = self.state.uncut.get(i).copied();
                self.line_to(out, run, to, l.b.z, length, along / total, true)?;
                self.state.original_length = Option::None;
                self.inline_photo(out, l.b.xy());
            }
            return Ok(());
        }
        for part in &line.fitting_result {
            let Some(arc) = &part.arc else {
                for i in part.start + 1..=part.end {
                    let l = Line::new(line.points[i - 1].xy(), line.points[i].xy());
                    let length = l.length() * factor;
                    if length < EPSILON {
                        continue;
                    }
                    let to = self.point_to_gcode(l.b);
                    self.line_to(out, run, to, 0, length, 0., true)?;
                    self.inline_photo(out, l.b);
                }
                continue;
            };
            let length = arc.length * factor;
            if length < EPSILON {
                continue;
            }
            let [cx, cy] = self.point_to_gcode(arc.circle.center);
            let [x, y] = self.point_to_gcode(arc.start);
            let (e, text) = self.filament_for(run, length);
            let to = self.point_to_gcode(arc.end);
            let e = (!path.no_extrusion).then_some(e);
            self.writer.extrude_arc_to_xy(out, to, [cx - x, cy - y], e, arc.ccw, &text);
            self.inline_photo(out, arc.end);
        }
        Ok(())
    }

    /// The path at a speed that changes along overhangs.
    fn extrude_segments(&mut self, out: &mut String, run: &Run, points: &[ProcessedPoint]) -> Result<()> {
        let role = run.path.role;
        let whole = speed_60(run.speed);
        let mut speed = speed_60(points[0].speed.into());
        let total = if run.sloped.is_some() {
            Polyline3::new(points.iter().map(|p| p.p).collect()).length() * self.scale.factor()
        } else {
            0.
        };
        self.writer.set_speed(out, speed, "", run.marker);
        let mut from = self.point_to_gcode_quantized(points[0].p);
        let fan_at = |p: &ProcessedPoint| run.fan.is_some_and(|t| overhang_fan_active(p.overlap, t, role));
        let mut fan_before = role == InternalBridgeInfill || self.cooling_markers && fan_at(&points[0]);
        let mut along = 0.;
        for pair in points.windows(2) {
            let to = self.point_to_gcode_quantized(pair[1].p);
            self.belt_tag(out, run.path, Line3::new(pair[0].p, pair[1].p).midpoint());
            let fan = self.cooling_markers && fan_at(&pair[1]);
            self.role_fans(out, run, fan_before && fan);
            if self.cooling_markers && run.fan.is_some() {
                fan_before = fan;
            }
            let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
            let length = (d[0] * d[0] + (d[1] * d[1] + d[2] * d[2])).sqrt();
            if length < EPSILON {
                continue;
            }
            along += length;
            let next = speed_60(pair[0].speed.into());
            if run.adaptive_pa_overhangs {
                self.pa_ramp(out, run, speed, next, ["Ramp up-variable", "Ramp down-variable"]);
            }
            if (speed - next).abs() > 60. {
                self.writer.set_speed(out, next, "", run.marker);
                speed = next;
            } else if (whole - next).abs() <= 60. {
                self.writer.set_speed(out, whole, "", run.marker);
                speed = whole;
            }
            self.line_to(out, run, [to[0], to[1]], pair[1].p.z, length, along / total, false)?;
            self.inline_photo(out, pair[1].p.xy());
            from = to;
        }
        Ok(())
    }
}

fn speed_60(v: f64) -> f64 {
    v * 60.
}
