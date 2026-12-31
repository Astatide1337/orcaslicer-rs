//! `GCode::process_layer`: everything that prints at one height.
use crate::exporter::{Current, Exporter, Tag, fail, on};
use crate::plate::{Instance, has_infinite_skirt, has_skirt};
use crate::tool::ChangeOptions;
use crate::tools::{LayerTools, by_object, filaments};
use orca_config::DynamicConfig;
use orca_config::cxx::format_g;
use orca_config::enums::{
    self, BedTempFormula, BedType, ConfigEnum, GCodeFlavor, PrinterStructure, SkirtType, ZHopType,
};
use orca_config::option::{Value, get_at};
use orca_config::static_config::PrintConfig;
use orca_gcode::LiftType;
use orca_gcode::processor::scan::last_z;
use orca_geometry::{Coord, EPSILON, Point, PrintOrder, chain_points, order_points_with_strategy};
use orca_model::ObjectId;
use orca_model::custom_gcode::Type;
use orca_slicer::print::tool_ordering::{Gradient, MixedGroup, WipeEntity, WipingExtrusions};
use orca_slicer::print::{Layer, Result, SupportLayer};
use orca_toolpath::{ExtrusionEntity, ExtrusionEntityCollection, ExtrusionLoop, ExtrusionRole};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::rc::Rc;

/// The layers of one object at one height.
#[derive(Clone, Copy)]
pub struct LayerToPrint<'a> {
    pub object: usize,
    pub layer: Option<&'a Layer>,
    pub band: Option<&'a Layer>,
    pub support: Option<&'a SupportLayer>,
}
impl<'a> LayerToPrint<'a> {
    pub fn print_z(&self) -> f64 {
        let z = |z: Option<f64>| z.or_else(|| self.band.map(|l| l.print_z)).unwrap_or(0.);
        match (self.layer, self.support) {
            (Some(l), Some(s)) => 0.5 * (l.print_z + s.print_z),
            (l, s) => z(l.map(|l| l.print_z).or(s.map(|s| s.print_z))),
        }
    }
    /// The object rather than its support.
    pub(crate) fn current(&self) -> Option<Current<'a>> {
        let support = || self.support.map(|s| Current::of_support(self.object, s));
        self.layer.map(|l| Current::of_object(self.object, l)).or_else(support)
    }
}

/// A finished layer on its way to the filters.
#[derive(Clone, Debug, Default)]
pub struct LayerResult {
    pub gcode: String,
    pub id: usize,
    pub spiral_vase: bool,
    pub flush: bool,
    /// Pressure advance values that the adaptive processor takes over before it reads the layer.
    pub pressure_advance: Option<f64>,
}

/// What `process_layer` keeps from one layer to the next.
#[derive(Default)]
pub(crate) struct LayerState {
    pub photos: crate::timelapse::Photos,
    pub max_layer_z: f32,
    pub last_layer_z: f32,
    pub second_layer_done: bool,
    pub belt_in_band: bool,
    pub belt_layer: Option<i32>,
    pub uncut: Vec<f64>,
    pub original_length: Option<f64>,
    pub accumulated_mass: f64,
    /// For each group, the heights where its skirt was printed.
    pub skirt_done: Vec<Vec<f64>>,
    /// Whose brim is not printed yet.
    pub brims: BTreeSet<Instance>,
    pub last_copy: Option<(usize, Point)>,
    pub exclude_objects: bool,
    /// The numbers of all instances for a Bambu Lab printer, and of those that the layer prints.
    pub label_ids: Vec<usize>,
    pub layer_labels: BTreeSet<usize>,
    /// Which instances the next filament change is for.
    pub change_mask: Option<String>,
}

#[derive(Default)]
struct RegionPaths<'a> {
    walls: Vec<Piece<'a>>,
    fills: Vec<Piece<'a>>,
}
#[derive(Clone)]
struct Piece<'a> {
    entity: &'a ExtrusionEntity,
    /// Which filament prints it for each copy, when some copy cleans the nozzle: its number for one that does, and
    /// one less than its negative for one that does not.
    copies: Option<Rc<Vec<i32>>>,
}
impl Piece<'_> {
    /// Whether it prints now. `cleaning` tells whether this is about what cleans the nozzle, if anything does.
    fn is_due(&self, cleaning: Option<bool>, copy: usize, filament: usize) -> bool {
        let Some(cleaning) = cleaning else { return true };
        let own =
            |copies: &Rc<Vec<i32>>| copies[copy] == if cleaning { filament as i32 } else { -(filament as i32) - 1 };
        self.copies.as_ref().map_or(!cleaning, own)
    }
}
/// The part of an island that prints now.
fn due<'a>(island: &Island<'a>, cleaning: Option<bool>, copy: usize, filament: usize) -> Island<'a> {
    let keep = |pieces: &[Piece<'a>]| {
        pieces.iter().filter(|p| p.is_due(cleaning, copy, filament)).cloned().collect::<Vec<_>>()
    };
    island.iter().map(|(id, r)| (*id, RegionPaths { walls: keep(&r.walls), fills: keep(&r.fills) })).collect()
}
/// By the number of the region on the plate.
type Island<'a> = BTreeMap<usize, RegionPaths<'a>>;

/// What one filament prints of an object on this layer.
#[derive(Default)]
struct ObjectPaths<'a> {
    /// One for each slice of the layer and one for paths outside of all slices.
    islands: Vec<Island<'a>>,
    support: Option<(&'a ExtrusionEntityCollection, ExtrusionRole)>,
}

/// A stay at an instance. An instance may get several, each with some of its islands.
struct Visit {
    instance: Instance,
    /// An index into the layers to print.
    at: usize,
    islands: Vec<usize>,
    first: bool,
}

/// What prints during a visit.
#[derive(Clone, Copy)]
struct Pass<'p> {
    tools: &'p LayerTools,
    first_layer: bool,
    filament: usize,
    /// Whether only what cleans the nozzle prints, or only the rest. `None` when nothing cleans it.
    cleaning: Option<bool>,
    wiping: Option<&'p WipingExtrusions>,
}

/// What one component prints of a layer that a mixed filament splits.
#[derive(Clone, Copy)]
struct Split<'p> {
    group: &'p MixedGroup,
    /// The place of the component among those of the group, from the bottom up.
    part: usize,
    print_z: f64,
}
impl Split<'_> {
    /// The height of the part and its top, when everything on the layer has the same shares.
    fn even(&self) -> (f64, f64) {
        self.stacked(&self.group.heights)
    }
    fn stacked(&self, heights: &[f64]) -> (f64, f64) {
        let below = heights[..self.part].iter().fold(0., |a, b| a + b);
        (heights[self.part], self.print_z - self.group.height + below + heights[self.part])
    }
    fn with(&self, gradient: Option<&Gradient>) -> (f64, f64) {
        let Some(gradient) = gradient else { return self.even() };
        let (own, height) = (gradient.ratio(), self.group.height);
        let share = |i| if i == self.group.first_index { own * height } else { (1. - own) * height };
        self.stacked(&(0..self.group.components.len()).map(share).collect::<Vec<_>>())
    }
    /// The last layer of a gradient does not split when the component that rules it would get below the other one.
    /// `None` when the other component has nothing to print then.
    fn of_part(&self, gradient: &Gradient) -> Option<(f64, f64)> {
        let own = gradient.ratio();
        if let (true, &[a, b]) = (gradient.index + 1 == gradient.total, &self.group.components[..]) {
            let (first, second) = if self.group.first_index == 0 { (a, b) } else { (b, a) };
            let (ruling, other) = if own >= 1. - own { (first, second) } else { (second, first) };
            if ruling < other {
                let prints = self.group.components[self.part] == ruling;
                return prints.then_some((self.group.height, self.print_z));
            }
        }
        Some(self.with(Some(gradient)))
    }
}

/// Where the settings have the bed temperatures of a plate, for the first layer second.
pub(crate) fn bed_keys(bed: BedType) -> Option<[&'static str; 2]> {
    Some(match bed {
        BedType::SuperTack => ["supertack_plate_temp", "supertack_plate_temp_initial_layer"],
        BedType::Pc => ["cool_plate_temp", "cool_plate_temp_initial_layer"],
        BedType::Pct => ["textured_cool_plate_temp", "textured_cool_plate_temp_initial_layer"],
        BedType::Ep => ["eng_plate_temp", "eng_plate_temp_initial_layer"],
        BedType::Pei => ["hot_plate_temp", "hot_plate_temp_initial_layer"],
        BedType::Pte => ["textured_plate_temp", "textured_plate_temp_initial_layer"],
        _ => return None,
    })
}
/// The bed temperature for a filament.
pub(crate) fn bed_temperature(c: &PrintConfig, filament: usize, first_layer: bool, bed: BedType) -> i32 {
    let option = bed_keys(bed).and_then(|keys| c.option(keys[usize::from(first_layer)]));
    let Some(Value::Ints(temperatures)) = option.map(|o| o.value) else { return 0 };
    *get_at(&temperatures, filament)
}

/// Where the loops of a skirt begin, seen from the middle of the first one.
fn skirt_start(skirt: &ExtrusionLoop, angle: f32) -> Point {
    let (mut min, mut max) = ([Coord::MAX; 2], [Coord::MIN; 2]);
    let mut points = vec![];
    skirt.paths.iter().for_each(|p| points.extend(p.polyline.points.iter().map(|p| p.xy())));
    for p in points {
        for (i, v) in [p.x, p.y].into_iter().enumerate() {
            // A value that lowers the minimum does not raise the maximum.
            if v < min[i] {
                min[i] = v;
            } else if v > max[i] {
                max[i] = v;
            }
        }
    }
    let middle = |i: usize| (min[i].wrapping_add(max[i]) as f64 / 2.).round();
    let center = Point::new(middle(0) as Coord, middle(1) as Coord);
    let r = center.distance_to(Point::new(min[0], min[1]));
    let angle = f64::from(angle) * std::f64::consts::PI / 180.;
    let coordinate = |c: Coord, shift: f64| (c as f64 + shift).round() as Coord;
    Point::new(coordinate(center.x, r * angle.cos()), coordinate(center.y, r * angle.sin()))
}

impl<'a> Exporter<'a> {
    /// Goes on with another layer of an object. Boundaries for travels stay.
    fn enter(&mut self, at: Current<'a>, over_raft: bool) -> Result<()> {
        self.current = Some(at);
        self.object_layer_over_raft = over_raft;
        self.follow_layer(false)
    }

    pub(crate) fn highest_bed_temperature(&self, first_layer: bool) -> i32 {
        let used = self.plate.first_layer_filaments.iter();
        used.map(|f| bed_temperature(self.c, *f, first_layer, self.c.curr_bed_type)).fold(0, i32::max)
    }

    /// Placeholders that every template around layers gets.
    pub(crate) fn layer_placeholders(&self, layer: i32, z: f64) -> DynamicConfig {
        let mut config = DynamicConfig::default();
        config.insert("layer_num", Value::Int(layer));
        config.insert("layer_z", Value::Float(z));
        config.insert("max_layer_z", Value::Float(f64::from(self.state.max_layer_z)));
        config
    }

    fn timelapse(&mut self, print_z: f64, inline: bool) -> String {
        let filament = self.filament();
        let physical = &self.c.physical_extruder_map;
        let used = *get_at(physical, self.most_used_extruder);
        let current = *get_at(physical, self.tool());
        let mut config = self.layer_placeholders(self.layer_index, print_z);
        config.insert("most_used_physical_extruder_id", Value::Int(used));
        config.insert("curr_physical_extruder_id", Value::Int(current));
        let (pos, clear) = self.snapshot_position(inline);
        config.insert("timelapse_pos_x", Value::Int(pos.x as i32));
        config.insert("timelapse_pos_y", Value::Int(pos.y as i32));
        config.insert("has_timelapse_safe_pos", Value::Bool(pos != Point::default()));
        config.insert("timelapse_inline_photo", Value::Bool(inline));
        config.insert("farthest_point_timelapse_enabled", Value::Bool(self.farthest_enabled()));
        config.insert("clear_to_x0", Value::Bool(clear));
        self.custom_gcode("time_lapse_gcode", &self.c.time_lapse_gcode, filament, Some(&config)) + "\n"
    }
    /// The nozzle may be anywhere after this.
    pub(crate) fn insert_timelapse(&mut self, out: &mut String, print_z: f64, inline: bool) {
        if self.writer.filament().is_none() {
            return;
        }
        let mut gcode = String::new();
        if !self.c.time_lapse_gcode.is_empty() {
            gcode = self.timelapse(print_z, inline);
            self.writer.position_clear = false;
            if let Some(z) = last_z(&gcode) {
                self.writer.position[2] = z;
            }
        }
        // A mask has 64 bits, and nobody skips the only object.
        let ids = &self.state.layer_labels;
        if (2..=64).contains(&self.state.label_ids.len())
            && let Ok(mask) = self.label_mask(ids.iter().copied())
            && !ids.is_empty()
        {
            let list = ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
            let n = self.layer_index + 1;
            let _ = write!(
                out,
                "; object ids of layer {n} start: {list}\nM624 {mask}\n{gcode}; object ids of this layer{n} end: {list}\nM625\n"
            );
        } else {
            out.push_str(&gcode);
        }
    }

    /// Looks for filament around the nozzle.
    fn detect_wrapping(&mut self, out: &mut String, print_z: f64) {
        let c = self.c;
        let mut gcode = String::new();
        if !c.wrapping_detection_gcode.is_empty() {
            let mut config = self.layer_placeholders(self.layer_index, print_z);
            let used = *get_at(&c.physical_extruder_map, self.most_used_extruder);
            config.insert("most_used_physical_extruder_id", Value::Int(used));
            let current = *get_at(&c.physical_extruder_map, self.tool());
            config.insert("curr_physical_extruder_id", Value::Int(current));
            let (template, filament) = (&c.wrapping_detection_gcode, self.filament());
            gcode = self.custom_gcode("wrapping_detection_gcode", template, filament, Some(&config)) + "\n";
        }
        self.writer.position_clear = false;
        if let Some(z) = last_z(&gcode) {
            self.writer.position[2] = z;
        }
        out.push_str(&gcode);
    }

    fn layer_change(&mut self, print_z: f64, has_tower: bool) -> String {
        let filament = self.filament();
        let (c, tools) = (self.c, &self.writer.tools);
        let mut mass = 0.;
        for &f in &self.plate.filaments {
            let tower = if has_tower { self.tower_usage(f)[1] } else { 0. };
            let weight = (tools.extruded_volume(f) + tower) * tools.filament_density(f) * 0.001;
            if weight > 0. {
                mass += weight;
            }
        }
        let mut limit = c.machine_max_acceleration_y.iter().fold(1e10, |limit: f64, a| limit.min(*a));
        if c.machine_max_force_Y > EPSILON && c.machine_bed_mass_Y > EPSILON && mass > EPSILON {
            limit = (c.machine_max_force_Y * 1e6 / (c.machine_bed_mass_Y + mass)).min(limit);
        }
        let layer = Some(mass - self.state.accumulated_mass).filter(|m| *m > EPSILON).unwrap_or(0.);
        self.state.accumulated_mass = mass;
        let mut config = self.layer_placeholders(self.layer_index, print_z);
        let used = *get_at(&c.physical_extruder_map, self.most_used_extruder);
        config.insert("most_used_physical_extruder_id", Value::Int(used));
        config.insert("current_filament_id", Value::Int(filament as i32));
        config.insert("current_nozzle_id", Value::Int(self.nozzle_id(filament)));
        config.insert("curr_y_acceleration_limit", Value::Float(limit));
        config.insert("curr_accumulated_mass", Value::Float(mass));
        config.insert("previous_layer_mass", Value::Float(layer));
        config.insert("curr_layer_mass", Value::Float(layer));
        self.custom_gcode("layer_change_gcode", &c.layer_change_gcode, filament, Some(&config)) + "\n"
    }

    /// The settings of the printer change after the first layer.
    fn after_first_layer(&mut self, out: &mut String, first_filament: usize) {
        let (c, o, ni) = (self.c, self.o, self.ni());
        out.push_str(&self.writer.enable_power_loss_recovery(c.enable_power_loss_recovery));
        if self.bbl() && c.scan_first_layer {
            self.retract(out, false, false, LiftType::Normal, false, ExtrusionRole::None);
            out.push_str("M976 S1 P1 ; scan model before printing 2nd layer\nM400 P100\n");
            self.unretract(out);
        }
        let acceleration = *get_at(&o.default_acceleration, ni);
        if acceleration > 0. && *get_at(&o.initial_layer_acceleration, ni) > 0. {
            out.push_str(&self.writer.set_acceleration((acceleration + 0.5).floor() as u32, false));
        }
        let jerk = *get_at(&o.default_jerk, ni);
        if jerk > 0. && *get_at(&o.initial_layer_jerk, ni) > 0. {
            out.push_str(&self.writer.set_jerk_xy(jerk));
        }
        if self.imex.parallel() {
            for &(head, slot) in &self.imex.heads {
                let logical = if c.physical_extruder_map.get(first_filament) == Some(&head) {
                    Some(first_filament)
                } else {
                    slot
                };
                let Some(slot) = logical.filter(|&f| f < c.filament_diameter.len()) else { continue };
                let temp = *get_at(&c.nozzle_temperature, self.filament_index(slot));
                if temp > 0 {
                    out.push_str(&orca_gcode::GCodeWriter::temperature(
                        temp as u32,
                        c.gcode_flavor,
                        false,
                        head,
                        "set IMEX tool temperature",
                    ));
                }
            }
        } else {
            for &f in &self.plate.filaments {
                if (c.single_extruder_multi_material || self.ooze_prevention) && f != self.filament() {
                    continue;
                }
                let i = self.filament_index(f);
                let temperature = *get_at(&c.nozzle_temperature, i);
                if temperature > 0 && temperature != *get_at(&c.nozzle_temperature_initial_layer, i) {
                    out.push_str(&self.writer.set_temperature(temperature as u32, false, f as i32));
                }
            }
        }
        let bed = if c.bed_temperature_formula == BedTempFormula::BtfHighestTemp {
            self.highest_bed_temperature(false)
        } else {
            bed_temperature(c, first_filament, false, c.curr_bed_type)
        };
        out.push_str(&self.writer.set_bed_temperature(bed, false));
    }

    /// A pause or G-code that the user put at this height.
    fn planned_gcode(&mut self, out: &mut String, tools: &LayerTools) {
        let Some(item) = tools.custom_gcode.map(|i| &self.print.model.custom_gcode.gcodes[i]) else { return };
        let (c, filament) = (self.c, self.filament());
        let tag = if item.kind == Type::PausePrint { Tag::PausePrint } else { Tag::CustomGCode };
        let _ = writeln!(out, ";{}", self.tag(tag));
        match item.kind {
            Type::PausePrint => {
                out.push_str(&self.custom_gcode("machine_pause_gcode", &c.machine_pause_gcode, filament, None));
                out.push('\n');
            }
            Type::Template => {
                out.push_str(&self.custom_gcode("template_custom_gcode", &c.template_custom_gcode, filament, None))
            }
            _ => out.push_str(&item.extra),
        }
        out.push('\n');
    }

    fn spiral_layer(&self, layer: &Layer, regions: &[orca_slicer::print::PrintRegion]) -> bool {
        let c = self.c;
        (layer.id > 0 || !self.print.has_brim())
            && layer.id >= c.skirt_height as usize
            && !has_infinite_skirt(c)
            && !layer.regions.iter().zip(regions).any(|(paths, region)| {
                region.config.bottom_shell_layers as usize > layer.id
                    || paths.perimeters.items_count() > 1
                    || paths.fills.items_count() > 0
            })
    }

    /// Sorts what the layer prints by filament, object, island and region.
    fn collect_paths(
        &self,
        layers: &[LayerToPrint<'a>],
        tools: &LayerTools,
        wiping: Option<&WipingExtrusions>,
    ) -> BTreeMap<usize, Vec<ObjectPaths<'a>>> {
        let used = filaments(&tools.extruders);
        let mut out = BTreeMap::<usize, Vec<ObjectPaths>>::new();
        fn of_filament<'o, 'a>(
            out: &'o mut BTreeMap<usize, Vec<ObjectPaths<'a>>>,
            filament: usize,
            i: usize,
            count: usize,
        ) -> &'o mut ObjectPaths<'a> {
            let objects = out.entry(filament).or_default();
            objects.resize_with(count, Default::default);
            &mut objects[i]
        }
        for (i, at) in layers.iter().enumerate() {
            if let Some(support) = at.support.filter(|s| !s.fills.entities.is_empty()) {
                for (filament, role) in
                    self.support_filaments(at.object, &support.fills, &used, wiping).into_iter().flatten()
                {
                    of_filament(&mut out, filament, i, layers.len()).support = Some((&support.fills, role));
                }
            }
            let Some(layer) = at.layer else { continue };
            let count = layer.lslices.len();
            let mut order: Vec<_> = (0..count).collect();
            let area = |i: &usize| {
                let size = layer.lslices_bboxes[*i].size();
                size.x as f64 * size.y as f64
            };
            orca_clipper2::cxx_sort::sort_by(&mut order, |a, b| area(a).total_cmp(&area(b)));
            let island_of = |p: Point| {
                let inside = |i: &&usize| {
                    let bounds = layer.lslices_bboxes[**i];
                    (bounds.min.x..bounds.max.x).contains(&p.x)
                        && (bounds.min.y..bounds.max.y).contains(&p.y)
                        && layer.lslices[**i].contour.contains(p, true)
                };
                order.iter().find(inside).copied().unwrap_or(count)
            };
            for (r, paths) in layer.regions.iter().enumerate() {
                let region = self.plate.region_ids[at.object][r];
                let config = &self.print.objects[at.object].regions.all[r].config;
                let mixes = config.outer_wall_filament_id != config.inner_wall_filament_id;
                for (walls, entities) in [(false, &paths.fills.entities), (true, &paths.perimeters.entities)] {
                    for (e, entity) in entities.iter().enumerate() {
                        let ExtrusionEntity::Collection(group) = entity else { continue };
                        let mut add = |filament: u32,
                                       start: &ExtrusionEntity,
                                       entities: Vec<&'a ExtrusionEntity>,
                                       key: Option<WipeEntity>| {
                            let filament = filament as usize;
                            // Layers that a mixed filament splits print it on their own.
                            let known =
                                used.contains(&filament) || tools.groups.iter().any(|g| g.slot as usize == filament);
                            let filament = if known { filament } else { used[used.len() - 1] };
                            let Some((start, _)) = start.endpoints() else { return };
                            let instances = self.print.objects[at.object].instances.len();
                            let copies =
                                wiping.zip(key).and_then(|(w, key)| w.overrides(key, filament as i32, instances));
                            let mut filaments = vec![filament];
                            if let Some(copies) = &copies {
                                filaments =
                                    copies.iter().map(|f| if *f >= 0 { *f } else { -*f - 1 } as usize).collect();
                                filaments.sort_unstable();
                                filaments.dedup();
                            }
                            let copies = copies.map(Rc::new);
                            for filament in filaments {
                                let islands = &mut of_filament(&mut out, filament, i, layers.len()).islands;
                                islands.resize_with(count + 1, Default::default);
                                let paths = islands[island_of(start)].entry(region).or_default();
                                let pieces = entities.iter().map(|entity| Piece { entity, copies: copies.clone() });
                                if walls { &mut paths.walls } else { &mut paths.fills }.extend(pieces);
                            }
                        };
                        let (inner, outer): (Vec<_>, Vec<_>) = if walls && mixes {
                            group.entities.iter().partition(|e| e.is_inner_wall())
                        } else {
                            Default::default()
                        };
                        if inner.is_empty() || outer.is_empty() {
                            let whole = if group.no_sort { vec![entity] } else { group.entities.iter().collect() };
                            let key = WipeEntity { object: at.object, region: r, perimeter: walls, entity: e };
                            add(tools.extruder(group, config), entity, whole, Some(key));
                            continue;
                        }
                        // Each kind of wall has its own filament.
                        for part in [outer, inner] {
                            let entities = part.iter().map(|e| (*e).clone()).collect();
                            let own = ExtrusionEntityCollection { entities, ..Default::default() };
                            add(tools.extruder(&own, config), part[0], part, None);
                        }
                    }
                }
            }
        }
        out
    }

    /// Which filament prints what of the support of an object. Support with a filament of 0 takes whatever is there.
    pub(crate) fn support_filaments(
        &self,
        object: usize,
        fills: &ExtrusionEntityCollection,
        used: &[usize],
        wiping: Option<&WipingExtrusions>,
    ) -> [Option<(usize, ExtrusionRole)>; 2] {
        use ExtrusionRole::{Mixed, SupportMaterial, SupportMaterialInterface, SupportTransition};
        let (c, o) = (self.c, &self.print.objects[object].config);
        let first = fills.entities[0].role();
        let role = if fills.entities.iter().all(|e| e.role() == first) { first } else { Mixed };
        let body = matches!(role, Mixed | SupportMaterial | SupportTransition);
        let interface = matches!(role, Mixed | SupportMaterialInterface);
        let given = |f: i32| (f as usize).checked_sub(1);
        let cleaning = |map: fn(&WipingExtrusions) -> &BTreeMap<usize, u32>| {
            wiping.and_then(|w| map(w).get(&object)).map(|f| *f as usize)
        };
        let own = given(o.support_filament).or_else(|| cleaning(|w| &w.support));
        let own_interface = given(o.support_interface_filament).or_else(|| cleaning(|w| &w.interface));
        let any = match (own, own_interface) {
            (None, Some(other)) => used.iter().copied().find(|f| !on(&c.filament_soluble, *f) && *f != other),
            _ => {
                let mut any = used[0];
                for avoided in [&c.filament_soluble, &c.filament_is_support] {
                    if on(avoided, any) {
                        any = used.iter().copied().find(|f| !on(avoided, *f)).unwrap_or(any);
                    }
                }
                Some(any)
            }
        };
        let any = any.unwrap_or(used[0]);
        let (own, own_interface) = (own.unwrap_or(any), own_interface.unwrap_or(any));
        if !body || own == own_interface {
            return [Some((if body { own } else { own_interface }, Mixed)), None];
        }
        [Some((own, SupportMaterial)), interface.then_some((own_interface, SupportMaterialInterface))]
    }

    /// In which order the nozzle visits the instances, and in each its islands.
    fn plan(&self, layers: &[LayerToPrint<'a>], paths: &[ObjectPaths], single: Option<usize>) -> Vec<Visit> {
        let c = self.c;
        let visit =
            |at: usize, copy: usize| Visit { instance: (layers[at].object, copy), at, islands: vec![], first: true };
        if let Some(copy) = single {
            return (0..layers.len()).map(|at| visit(at, copy)).collect();
        }
        if by_object(c) || c.print_order == enums::PrintOrder::AsObjectList {
            let find = |(o, copy): &Instance| Some(visit(layers.iter().position(|l| l.object == *o)?, *copy));
            return self.plate.instances.iter().filter_map(find).collect();
        }
        let grid = self.scale.scale(1.) as Coord;
        let round = |v: Coord| (if v >= 0 { v + grid / 2 } else { v - grid / 2 }) / grid * grid;
        let mut nodes: Vec<(usize, usize, Option<usize>)> = vec![];
        let mut points = vec![];
        for (at, own) in paths.iter().enumerate() {
            if own.islands.is_empty() && own.support.is_none_or(|s| s.0.entities.is_empty()) {
                continue;
            }
            let LayerToPrint { object, layer, .. } = layers[at];
            for (copy, instance) in self.print.objects[object].instances.iter().enumerate() {
                let mut add = |island, p: Point| {
                    nodes.push((at, copy, island));
                    points.push(Point::new(round(p.x), round(p.y)));
                };
                let mut found = false;
                for (i, slice) in layer.iter().flat_map(|l| &l.lslices).enumerate() {
                    if own.islands.get(i).is_some_and(|island| !island.is_empty()) {
                        add(Some(i), slice.contour.centroid().unwrap_or_default() + instance.shift);
                        found = true;
                    }
                }
                if !found {
                    add(None, instance.shift);
                }
            }
        }
        let tower = |v: &[f64]| get_at(v, self.print.settings.plate_index).round() as Coord;
        let start = Point::new(tower(&c.wipe_tower_x), tower(&c.wipe_tower_y));
        let order = match c.print_order {
            enums::PrintOrder::Snake => PrintOrder::Snake,
            enums::PrintOrder::BestOfStrategies => PrintOrder::BestOfStrategies,
            _ => PrintOrder::Default,
        };
        let mut visits: Vec<Visit> = vec![];
        let mut last = BTreeMap::new();
        for n in order_points_with_strategy(&points, order, Some(start), self.scale).into_iter().rev() {
            let (at, copy, island) = nodes[n];
            let instance = (layers[at].object, copy);
            if visits.last().is_none_or(|v| v.instance != instance) {
                visits.push(Visit { first: !last.contains_key(&instance), ..visit(at, copy) });
            }
            let current = visits.len() - 1;
            visits[current].islands.extend(island);
            last.insert(instance, current);
        }
        // What lies outside of all islands comes at the end.
        for visit in last.into_values() {
            let visit = &mut visits[visit];
            let islands = &paths[visit.at].islands;
            if !visit.islands.is_empty() && islands.last().is_some_and(|i| !i.is_empty()) {
                visit.islands.push(islands.len() - 1);
            }
        }
        visits
    }

    fn island_order(&self, visit: &Visit, islands: &[Island], layer: Option<&Layer>) -> Vec<usize> {
        let planned: Vec<_> = visit.islands.iter().copied().filter(|i| *i < islands.len()).collect();
        if !planned.is_empty() {
            return planned;
        }
        let Some(layer) = layer.filter(|l| islands.len() == l.lslices.len() + 1) else {
            return (0..islands.len()).collect();
        };
        let mut order: Vec<_> = (0..layer.lslices.len()).filter(|i| !islands[*i].is_empty()).collect();
        if order.len() > 1 {
            let centers: Vec<_> =
                order.iter().map(|i| layer.lslices[*i].contour.centroid().unwrap_or_default()).collect();
            let start = self.last_pos_defined.then_some(self.last_pos);
            order = chain_points(&centers, start).into_iter().map(|i| order[i]).collect();
        }
        if islands.last().is_some_and(|i| !i.is_empty()) {
            order.push(islands.len() - 1);
        }
        order
    }

    /// One layer of the skirt around a group, if it still needs one.
    fn skirt(&mut self, out: &mut String, group: usize, angle: f64, tools: &LayerTools, first: bool) -> Result<()> {
        let (c, plate) = (self.c, self.plate);
        let loops = &plate.skirts[group].skirt;
        let done = &mut self.state.skirt_done[group];
        let more = match done.last() {
            None => first,
            Some(z) => {
                !first
                    && (done.len() < c.skirt_height as usize || has_infinite_skirt(c))
                    && *z < tools.print_z - EPSILON
            }
        };
        if !more || !(has_skirt(c) || has_infinite_skirt(c)) || loops.is_empty() || !tools.has_skirt {
            return Ok(());
        }
        let below = done.last().copied().unwrap_or(0.);
        done.push(tools.print_z);
        let flow = crate::plate::skirt_flow(self.print)?.with_height((tools.print_z - below) as f32)?;
        let mm3_per_mm = flow.mm3_per_mm()?;
        self.set_origin([0.; 2]);
        self.crossing.use_external = true;
        let speed = *get_at(&self.o.support_speed, self.ni());
        let skipped = if first || !c.single_loop_draft_shield { 0 } else { loops.len() - 1 };
        for (i, skirt) in loops.iter().enumerate().skip(skipped) {
            let mut skirt = skirt.clone();
            for path in &mut skirt.paths {
                path.height = flow.height;
                path.mm3_per_mm = mm3_per_mm;
            }
            let start = (first && i == 0).then(|| skirt_start(&skirt, angle as f32));
            self.extrude_loop(out, &skirt, "skirt", Some(speed), &[], start, None)?;
        }
        self.crossing.use_external = false;
        self.crossing.disabled_once |= first;
        Ok(())
    }

    pub(crate) fn instance_origin(&mut self, shift: Point) {
        self.set_origin([self.scale.unscaled(shift.x), self.scale.unscaled(shift.y)]);
        if self.c.belt_printer {
            let p = self.print.settings.origin;
            let q = self.print.settings.belt().build_forward_transform().transform_point([
                self.origin[0] - p[0],
                self.origin[1] - p[1],
                0.,
            ]);
            self.set_origin([p[0] + q[0], p[1] + q[1]]);
        }
    }
    fn belt_tool(&self, at: &LayerToPrint<'a>) -> usize {
        let o = &self.print.objects[at.object];
        let owner =
            o.regions.all.iter().map(|r| r.config.outer_wall_filament_id).filter(|&id| id > 0).min().unwrap_or(1);
        owner as usize - 1
    }
    fn belt_brim(&mut self, out: &mut String, at: &LayerToPrint<'a>, filament: usize) -> Result<()> {
        let Some(l) = at.band.or(at.layer).filter(|l| !l.belt_brim.is_empty()) else { return Ok(()) };
        if self.belt_tool(at) != filament {
            return Ok(());
        }
        let o = &self.print.objects[at.object];
        self.current = Some(Current::of_object(at.object, l));
        self.o = &o.config;
        self.r = &self.print.settings.default_region_config;
        self.instance_origin(o.instances[0].shift);
        self.crossing.use_external = true;
        for path in &l.belt_brim {
            let speed = *get_at(&self.o.support_speed, self.ni());
            self.extrude_entity(out, path, "brim", Some(speed), &[], None)?;
        }
        self.crossing.use_external = false;
        self.crossing.disabled_once = true;
        Ok(())
    }
    fn brim(&mut self, out: &mut String, instance: Instance, filament: usize) -> Result<()> {
        let plate = self.plate;
        let Some(group) = plate.skirts.iter().find(|g| g.instances.contains(&instance)) else { return Ok(()) };
        for brim in group.brims.iter().filter(|b| b.instances.contains(&instance)) {
            if brim.filament != filament
                && self.print.settings.full_config.active_bed_exclude_volume_mode()
                    != orca_config::enums::BedExcludeVolumeMode::Shared
            {
                continue;
            }
            if brim.paths.is_empty() || !brim.instances.iter().any(|i| self.state.brims.contains(i)) {
                continue;
            }
            self.set_origin([0.; 2]);
            self.crossing.use_external = true;
            for path in &brim.paths {
                let speed = *get_at(&self.o.support_speed, self.ni());
                self.extrude_entity(out, path, "brim", Some(speed), &[], None)?;
            }
            self.crossing.use_external = false;
            self.crossing.disabled_once = true;
            brim.instances.iter().for_each(|i| {
                self.state.brims.remove(i);
            });
        }
        Ok(())
    }

    /// `alone` means that the print holds no other object at any time. `single` is the instance to print when
    /// objects print one after another.
    pub fn process_layer(
        &mut self,
        layers: &[LayerToPrint<'a>],
        tools: &LayerTools,
        last: bool,
        alone: bool,
        single: Option<usize>,
    ) -> Result<LayerResult> {
        let (print, plate, c) = (self.print, self.plate, self.c);
        let object_layer = layers.iter().find_map(|l| Some(Current::of_object(l.object, l.layer?)));
        let support_layer = layers.iter().find_map(|l| Some(Current::of_support(l.object, l.support?)));
        let apron = object_layer.is_none() && support_layer.is_none();
        let layer = object_layer
            .or(support_layer)
            .or_else(|| layers.iter().find_map(|l| Some(Current::of_object(l.object, l.band?))))
            .ok_or_else(|| fail("A layer without content"))?;
        // The rest of the raft counts as long as the first support layer belongs to one.
        let raft = support_layer.is_some_and(|s| s.id < print.objects[s.object].slicing.raft_layers());
        let mut result = LayerResult { id: layer.id, flush: last, ..Default::default() };
        let used = filaments(&tools.extruders);
        // Layers without filaments count as well: what follows the last layer is as on that one.
        self.use_columns(if apron { 0 } else { layer.id });
        let Some(&first_filament) = used.first() else { return Ok(result) };
        let print_z = layer.print_z;
        let first_layer = !apron && layer.is_first();
        self.writer.first_layer = first_layer;
        self.o = &print.objects[layer.object].config;
        self.loop_clipping = true;
        if let Some(own) = layer.layer.filter(|_| self.spiral_vase && alone && support_layer.is_none()) {
            result.spiral_vase = self.spiral_layer(own, &print.objects[layer.object].regions.all);
            self.loop_clipping = !result.spiral_vase;
        }

        let mut out = String::new();
        if apron && self.writer.need_toolchange(first_filament) {
            out += &self.set_extruder(first_filament, print_z, ChangeOptions::default())?;
        }
        let height = if apron {
            layer.height as f32
        } else {
            print_z as f32 - if first_layer { 0. } else { self.state.last_layer_z }
        };
        let _ = writeln!(out, ";{}", self.tag(Tag::LayerChange));
        let _ = writeln!(out, ";{}{}", if self.bbl() { " Z_HEIGHT: " } else { "Z:" }, format_g(print_z, 6));
        let _ = writeln!(out, ";{}{}", self.tag(Tag::Height), format_g(f64::from(height), 6));
        self.state.last_layer_z = print_z as f32;
        self.state.max_layer_z = self.state.max_layer_z.max(self.state.last_layer_z);
        self.last_height = height;
        if !c.before_layer_change_gcode.is_empty() {
            let config = self.layer_placeholders(self.layer_index + 1, print_z);
            let filament = self.filament();
            let template = &c.before_layer_change_gcode;
            out.push_str(&self.custom_gcode("before_layer_change_gcode", template, filament, Some(&config)));
            out.push('\n');
        }

        let i3 = c.printer_structure == PrinterStructure::I3;
        let timelapse = !c.time_lapse_gcode.is_empty();
        let has_tower = tools.has_wipe_tower && self.tower_state.is_some();
        let on_tower = self.tower_state.is_some() && c.timelapse_type == enums::TimelapseType::Smooth;
        let mut timelapse_within =
            (timelapse || self.bbl()) && !on_tower && (i3 && !self.spiral_vase || c.nozzle_diameter.len() > 1);
        let wiping = plate.tower.as_ref().map_or(&plate.belt_wiping, |t| &t.wiping);
        let wiping = plate.tools.layer_index(print_z).and_then(|i| wiping.get(i)).filter(|w| !by_object(c) && w.any());
        let hop = ZHopType::from_i32(*get_at(&c.z_hop_types, self.fi()));
        let lift = if hop == Some(ZHopType::Normal) { LiftType::Normal } else { LiftType::Spiral };
        self.change_layer(&mut out, print_z);
        self.use_nozzles();
        if apron {
            if !c.layer_change_gcode.is_empty() {
                out += &self.layer_change(print_z, has_tower);
            }
            for &filament in &used {
                if self.writer.need_toolchange(filament) {
                    out += &self.set_extruder(filament, print_z, ChangeOptions::default())?;
                }
                for at in layers {
                    self.belt_brim(&mut out, at, filament)?;
                }
            }
            result.gcode = out;
            return Ok(result);
        }
        self.update_filament_placeholders();
        self.enter(layer, false)?;
        let photo_first = self.bbl() && !timelapse_within;
        if timelapse && !timelapse_within && !self.bbl() {
            let gcode = self.timelapse(print_z, false);
            out.push_str(&gcode);
        }
        if !c.layer_change_gcode.is_empty() {
            let gcode = self.layer_change(print_z, has_tower);
            out.push_str(&gcode);
        }
        out.push_str(";_SET_FAN_SPEED_CHANGING_LAYER\n");
        self.calibration_layer(&mut out, print_z, layer.object)?;
        if first_layer {
            self.start_first_layer(&mut out);
        }
        let mut past = !first_layer;
        if c.belt_printer
            && let Some(l) = layer.layer
            && !l.lslices_bboxes.is_empty()
        {
            let s = &print.objects[layer.object].slicing;
            let shear = s.belt_floor_shear_factor;
            if shear.abs() > EPSILON {
                past = l.lslices_bboxes.iter().all(|b| {
                    let p = if shear > 0. { b.max } else { b.min };
                    let u = if s.belt_floor_from_axis == orca_slicer::slicing::BeltAxis::X { p.x } else { p.y };
                    print_z - (shear * self.scale.unscaled(u) + s.belt_floor_z_shift)
                        >= c.initial_layer_print_height - EPSILON
                });
            }
        }
        if past && !self.state.second_layer_done {
            self.after_first_layer(&mut out, first_filament);
            self.state.second_layer_done = true;
        }
        if single.is_none() {
            self.planned_gcode(&mut out, tools);
        }

        let fan = self.cooling_markers && c.enable_overhang_bridge_fan.iter().any(|v| *v != 0);
        for at in layers {
            let Some(layer) = at.layer else { continue };
            let object = &print.objects[at.object];
            let slows = |r: &orca_slicer::print::PrintRegion| r.config.enable_overhang_speed.iter().any(|v| *v != 0);
            let mut regions = layer.regions.iter().zip(&object.regions.all);
            if regions.any(|(paths, r)| crate::plate::has_extrusions(paths) && (fan || slows(r))) {
                let index = object.layers.iter().position(|l| std::ptr::eq(l, layer)).expect("a layer of its object");
                let below = index.checked_sub(1).map(|i| (i, &object.layers[i]));
                self.estimator.prepare(at.object, below, self.scale);
            }
        }
        if let Some(state) = self.tower_state.as_mut().filter(|_| !tools.joins_wipe_tower_layer_below()) {
            state.begin_layer();
        }
        let paths = self.collect_paths(layers, tools, wiping);
        let farthest = self.farthest_enabled();
        if farthest {
            self.compute_farthest(layers, tools, wiping);
            timelapse_within &= !self.state.photos.inline;
        }
        let empty = vec![];
        let mut plans: BTreeMap<usize, Vec<Visit>> = BTreeMap::new();
        let slots = tools.groups.iter().map(|g| g.slot as usize);
        for filament in used.iter().copied().chain(slots) {
            let paths = paths.get(&filament).filter(|p| !p.is_empty());
            plans.insert(filament, paths.map_or(vec![], |p| self.plan(layers, p, single)));
        }
        if first_layer {
            self.first_layer_filaments.extend(plans.iter().filter(|(_, visits)| !visits.is_empty()).map(|(&f, _)| f));
        }
        if self.bbl() {
            self.state.layer_labels = plans.values().flatten().map(|v| self.label_id(v.instance)).collect();
        }
        if photo_first && !(farthest && self.state.photos.inline) {
            if on(&c.retract_when_changing_layer, self.fi()) {
                self.retract(&mut out, false, false, lift, true, ExtrusionRole::None);
            }
            self.insert_timelapse(&mut out, print_z, false);
        }
        // Belt instances are sliced separately, so each entry owns one apron.
        let mut emitted = vec![false; if c.belt_printer { layers.len() } else { 0 }];
        self.state.skirt_done.resize_with(plate.skirts.len(), Vec::new);
        let mut detects = c.enable_wrapping_detection;
        for &filament in &used {
            if c.skirt_type == SkirtType::Combined && filament == first_filament {
                let angle = print.objects[layer.object].config.skirt_start_angle;
                for group in 0..plate.skirts.len() {
                    self.skirt(&mut out, group, angle, tools, first_layer)?;
                }
            }
            let visits = &plans[&filament];
            if !by_object(c) && self.state.exclude_objects && c.support_object_skip_flush {
                let slots = tools.groups.iter().filter(|g| g.components.contains(&(filament as u32)));
                let split = slots.flat_map(|g| &plans[&(g.slot as usize)]);
                let ids: BTreeSet<_> = visits.iter().chain(split).map(|v| self.label_id(v.instance)).collect();
                self.state.change_mask = (!ids.is_empty()).then(|| self.label_mask(ids)).transpose()?;
            }
            let finishes = Some(&filament) == used.last() && tools.wipe_tower_layer_ends;
            let idle = has_tower && self.tower_is_idle(filament, finishes)?;
            let two = c.nozzle_diameter.len() == 2;
            let photo = !two || self.photographs() != farthest;
            let leaves = if has_tower { !idle } else { two && self.writer.need_toolchange(filament) };
            if timelapse_within && leaves && photo {
                self.retract(&mut out, false, false, lift, true, ExtrusionRole::None);
                self.writer.add_object_change_labels(&mut out);
                self.insert_timelapse(&mut out, print_z, false);
                timelapse_within = false;
            }
            if detects && !(has_tower && idle) {
                self.retract(&mut out, false, false, lift, true, ExtrusionRole::None);
                self.detect_wrapping(&mut out, print_z);
                detects = false;
            }
            let change = match (has_tower, idle) {
                (false, _) => self.set_extruder(filament, print_z, ChangeOptions::default())?,
                (true, true) => String::new(),
                (true, false) => self.change_with_tower(filament, finishes)?,
            };
            result.spiral_vase &= change.is_empty();
            out.push_str(&change);
            if has_tower {
                self.last_tag_role = ExtrusionRole::WipeTower;
            }
            let own = paths.get(&filament).unwrap_or(&empty);
            if c.belt_printer {
                for at in layers {
                    if at.band.is_some() {
                        self.belt_brim(&mut out, at, filament)?;
                    }
                }
            }
            // What cleans the nozzle prints before everything else.
            let passes = if wiping.is_some() { &[Some(true), Some(false)][..] } else { &[None] };
            for &cleaning in passes {
                if cleaning == Some(false) {
                    out.push_str("; PURGING FINISHED\n");
                }
                for visit in visits {
                    let at = &layers[visit.at];
                    if c.belt_printer && !emitted[visit.at] && at.band.is_none() && self.belt_tool(at) == filament {
                        self.belt_brim(&mut out, at, filament)?;
                        emitted[visit.at] = true;
                    }
                    let pass = Pass { tools, first_layer, filament, cleaning, wiping };
                    self.visit(&mut out, visit, &layers[visit.at], &own[visit.at], pass, |e, out, fills| {
                        if timelapse_within && !has_tower && i3 && fills {
                            e.retract(out, false, false, lift, true, ExtrusionRole::None);
                            e.insert_timelapse(out, print_z, false);
                            timelapse_within = false;
                        }
                    })?;
                }
            }
            for group in &tools.groups {
                let Some(part) = group.components.iter().position(|c| *c as usize == filament) else { continue };
                let (visits, slot) = (&plans[&(group.slot as usize)], paths.get(&(group.slot as usize)));
                let Some(slot) = slot.filter(|_| !visits.is_empty()) else { continue };
                let split = Split { group, part, print_z };
                let (height, z) = split.even();
                self.sublayer = Some((height / group.height, height));
                self.nominal_z = z;
                out += &self.set_extruder(filament, z, ChangeOptions::default())?;
                let mut visits: Vec<_> = visits.iter().filter(|v| v.first).collect();
                if single.is_none() && !by_object(c) && c.print_order != enums::PrintOrder::AsObjectList {
                    visits.sort_by_key(|v| (v.at, v.instance.1));
                }
                for visit in visits {
                    self.visit_split(
                        &mut out,
                        visit,
                        &layers[visit.at],
                        &slot[visit.at],
                        split,
                        first_layer,
                        |e, out, fills| {
                            if timelapse_within && !has_tower && i3 && fills {
                                e.retract(out, false, false, lift, true, ExtrusionRole::None);
                                e.insert_timelapse(out, print_z, false);
                                timelapse_within = false;
                            }
                        },
                    )?;
                }
                self.sublayer = None;
            }
            if !tools.groups.is_empty() {
                self.writer.add_object_end_label(&mut out);
                self.nominal_z = print_z;
                self.need_layer_lift = true;
            }
        }
        // A coincident brim can have no printable object path on its own tool.
        // Finish those bands after the ordinary passes and restore the origin.
        if c.belt_printer {
            let saved = self.origin;
            for (at, done) in layers.iter().zip(emitted) {
                if !done && at.layer.is_some_and(|l| !l.belt_brim.is_empty()) {
                    let tool = self.belt_tool(at);
                    if self.writer.need_toolchange(tool) {
                        out += &self.set_extruder(tool, print_z, ChangeOptions::default())?;
                    }
                    self.belt_brim(&mut out, at, tool)?;
                }
            }
            self.set_origin(saved);
        }
        if timelapse_within && c.timelapse_type == enums::TimelapseType::Traditional {
            // The photo shows a part or a nozzle change, or leaves a mark on thin walls.
            self.flawed_photos |=
                i3 || c.nozzle_diameter.len() == 2 && self.writer.filament().is_some() && !self.photographs();
        }
        if timelapse_within || self.state.photos.inline {
            if on(&c.retract_when_changing_layer, self.fi()) {
                self.retract(&mut out, false, false, lift, true, ExtrusionRole::None);
            }
            self.writer.add_object_change_labels(&mut out);
            self.insert_timelapse(&mut out, print_z, false);
        }
        self.state.photos.inline = false;
        result.gcode = out;
        result.flush = object_layer.is_some() || raft || last;
        result.pressure_advance = self.pa_reset.take();
        Ok(result)
    }

    fn start_first_layer(&mut self, out: &mut String) {
        let (o, ni) = (self.o, self.ni());
        let acceleration = *get_at(&o.initial_layer_acceleration, ni);
        if *get_at(&o.default_acceleration, ni) > 0. && acceleration > 0. {
            out.push_str(&self.writer.set_acceleration((acceleration + 0.5).floor() as u32, false));
        }
        let jerk = *get_at(&o.initial_layer_jerk, ni);
        if *get_at(&o.default_jerk, ni) > 0. && jerk > 0. {
            out.push_str(&self.writer.set_jerk_xy(jerk));
        }
        let deviation = *get_at(&o.default_junction_deviation, ni);
        if self.c.gcode_flavor == GCodeFlavor::MarlinFirmware && deviation > 0. {
            out.push_str(&self.writer.set_junction_deviation(deviation));
        }
    }

    /// Prints some islands of an instance. `before_infill` gets to know whether the island has infill.
    fn visit(
        &mut self,
        out: &mut String,
        visit: &Visit,
        at: &LayerToPrint<'a>,
        paths: &ObjectPaths<'a>,
        pass: Pass,
        mut before_infill: impl FnMut(&mut Self, &mut String, bool),
    ) -> Result<()> {
        let (print, plate, c) = (self.print, self.plate, self.c);
        let Pass { tools, first_layer, filament, cleaning, wiping } = pass;
        let object = &print.objects[at.object];
        if visit.first && cleaning != Some(false) {
            let group = plate.skirts.iter().position(|g| g.instances.contains(&visit.instance));
            if let Some(group) = group.filter(|_| c.skirt_type == SkirtType::PerObject) {
                self.skirt(out, group, object.config.skirt_start_angle, tools, first_layer)?;
            }
            if !c.belt_printer && first_layer {
                self.brim(out, visit.instance, filament)?;
            }
        }
        let (current, over_raft, end) = self.arrive(out, visit, at)?;
        if let Some((fills, role)) = paths.support.filter(|_| visit.first) {
            let support = at.support.expect("paths of support come from a support layer");
            self.enter(Current::of_support(at.object, support), false)?;
            let map = |w: &WipingExtrusions| {
                let map = if role == ExtrusionRole::SupportMaterialInterface { &w.interface } else { &w.support };
                map.contains_key(&at.object)
            };
            if wiping.is_some_and(map) == (cleaning == Some(true)) {
                self.extrude_support(out, fills, role)?;
                if matches!(role, ExtrusionRole::Mixed | ExtrusionRole::SupportMaterialInterface) {
                    self.extrude_support(out, fills, ExtrusionRole::Ironing)?;
                }
            }
            self.enter(current, over_raft)?;
        }
        for i in self.island_order(visit, &paths.islands, at.layer) {
            let island = &due(&paths.islands[i], cleaning, visit.instance.1, filament);
            self.walls(out, island, first_layer, false, false)?;
            before_infill(self, out, island.values().any(|r| !r.fills.is_empty()));
            self.fills(out, island, false)?;
            self.walls(out, island, first_layer, false, true)?;
            self.walls(out, island, first_layer, true, false)?;
            self.fills(out, island, true)?;
        }
        if c.gcode_label_objects {
            let _ = writeln!(out, "; stop {}", self.instance_note(visit));
        }
        self.leave(end);
        Ok(())
    }

    fn instance_note(&self, visit: &Visit) -> String {
        let (object, copy) = visit.instance;
        format!("printing object {} id:{object} copy {copy}", self.print.objects[object].model.name)
    }

    /// Prepares for an instance. Returns the layer, whether it is the first one over a raft, and the closing label.
    fn arrive(
        &mut self,
        out: &mut String,
        visit: &Visit,
        at: &LayerToPrint<'a>,
    ) -> Result<(Current<'a>, bool, String)> {
        let (print, c) = (self.print, self.c);
        let object = &print.objects[at.object];
        let current = at.current().ok_or_else(|| fail("An object without a layer"))?;
        let over_raft = at.layer.is_some_and(|l| l.id > 0 && l.id == object.slicing.raft_layers());
        self.r = &print.settings.default_region_config;
        self.o = &object.config;
        self.current = Some(current);
        self.object_layer_over_raft = over_raft;
        self.follow_layer(true)?;
        if c.gcode_label_objects {
            let _ = writeln!(out, "; {}", self.instance_note(visit));
        }
        let [start, end] =
            if self.state.exclude_objects { self.exclude_labels(visit.instance)? } else { Default::default() };
        if self.state.exclude_objects && !start.is_empty() {
            self.writer.start_label = start;
        }
        let shift = object.instances[visit.instance.1].shift;
        self.crossing.external_once |= self.state.last_copy.replace((at.object, shift)) != Some((at.object, shift));
        self.instance_origin(shift);
        Ok((current, over_raft, end))
    }
    fn leave(&mut self, end: String) {
        if !self.writer.start_label.is_empty() {
            self.writer.start_label.clear();
        } else if self.state.exclude_objects && !end.is_empty() {
            self.writer.end_label = end;
        }
    }

    /// Prints what one component of a mixed filament has of an instance, all of it at once.
    #[allow(clippy::too_many_arguments)]
    fn visit_split(
        &mut self,
        out: &mut String,
        visit: &Visit,
        at: &LayerToPrint<'a>,
        paths: &ObjectPaths<'a>,
        split: Split,
        first_layer: bool,
        mut before_infill: impl FnMut(&mut Self, &mut String, bool),
    ) -> Result<()> {
        let group = split.group;
        let (_, _, end) = self.arrive(out, visit, at)?;
        let volume = |region: &usize| {
            let (o, r) = self.plate.regions[*region];
            self.print.objects[o].regions.all[r].gradient_volume
        };
        let whole = group.objects.get(&at.object);
        // Parts with a gradient of their own print one after another, then everything else.
        type Place = Option<(f64, f64)>;
        let mut plan: Vec<(Place, Option<Option<ObjectId>>)> = vec![];
        let mut rest = split.even();
        let by_part = group.gradient && group.volumes.keys().any(|(o, _)| *o == at.object);
        if by_part {
            let uses = |region: &usize| {
                let (o, r) = self.plate.regions[*region];
                let c = &self.print.objects[o].regions.all[r].config;
                [
                    c.outer_wall_filament_id,
                    c.inner_wall_filament_id,
                    c.sparse_infill_filament_id,
                    c.internal_solid_filament_id,
                    c.top_surface_filament_id,
                    c.bottom_surface_filament_id,
                ]
                .contains(&(group.slot as i32 + 1))
            };
            let found: BTreeSet<_> =
                paths.islands.iter().flat_map(|i| i.keys()).filter(|r| uses(r)).map(volume).collect();
            for part in found.iter().flatten() {
                if let Some(gradient) = group.volumes.get(&(at.object, *part)) {
                    plan.push((split.of_part(gradient), Some(Some(*part))));
                }
            }
            if found.contains(&None) {
                rest = split.with(whole);
                plan.push((Some(rest), Some(None)));
            }
        } else {
            rest = if group.gradient { split.with(whole) } else { rest };
            plan.push((Some(rest), None));
        }
        let plan: Vec<_> = plan
            .into_iter()
            .filter_map(|(place, part)| {
                let own = |island: &Island<'a>| -> Island<'a> {
                    let mine = |r: &&usize| part.is_none_or(|part| volume(r) == part);
                    let pieces = |r: &usize| {
                        (*r, RegionPaths { walls: island[r].walls.clone(), fills: island[r].fills.clone() })
                    };
                    island.keys().filter(mine).map(pieces).collect()
                };
                Some((place?, paths.islands.iter().map(own).collect::<Vec<_>>()))
            })
            .collect();
        for ((height, z), islands) in plan {
            self.sublayer = Some((height / group.height, height));
            self.nominal_z = z;
            self.need_layer_lift = true;
            for island in &islands {
                self.walls(out, island, first_layer, false, false)?;
                before_infill(self, out, island.values().any(|r| !r.fills.is_empty()));
                self.fills(out, island, false)?;
                self.walls(out, island, first_layer, false, true)?;
                self.walls(out, island, first_layer, true, false)?;
                self.fills(out, island, true)?;
            }
        }
        if let Some((fills, role)) = paths.support {
            if by_part {
                self.nominal_z = rest.1;
                self.need_layer_lift = true;
            }
            self.extrude_support(out, fills, role)?;
            if matches!(role, ExtrusionRole::Mixed | ExtrusionRole::SupportMaterialInterface) {
                self.extrude_support(out, fills, ExtrusionRole::Ironing)?;
            }
        }
        self.leave(end);
        Ok(())
    }

    fn select_region(&mut self, region: usize) {
        let (o, r) = self.plate.regions[region];
        self.r = &self.print.objects[o].regions.all[r].config;
    }
    fn walls(&mut self, out: &mut String, island: &Island, first: bool, infill_first: bool, late: bool) -> Result<()> {
        for (region, paths) in island.iter().filter(|(_, p)| !p.walls.is_empty()) {
            self.select_region(*region);
            let walls: Vec<_> = paths.walls.iter().map(|p| p.entity).collect();
            self.extrude_perimeters(out, &walls, first, infill_first, late)?;
        }
        Ok(())
    }
    fn fills(&mut self, out: &mut String, island: &Island, ironing: bool) -> Result<()> {
        for (region, paths) in island {
            let ironed = |e: &&ExtrusionEntity| (e.role() == ExtrusionRole::Ironing) == ironing;
            let fills: Vec<_> = paths.fills.iter().map(|p| p.entity).filter(ironed).collect();
            if !fills.is_empty() {
                self.select_region(*region);
                self.extrude_infill(out, &fills)?;
            }
        }
        Ok(())
    }
}
