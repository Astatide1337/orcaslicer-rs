//! ArrangeJob.cpp and FillBedJob.cpp: how the window arranges parts and fills a plate.
use super::*;
use crate::arrangement::{belt_params, belt_regions, obstacle, rectangle};
use orca_arrange::{
    ArrangeParams, ArrangePolygon, Bed, Callbacks, apply_arrange_result, arrange, bed_exclusion_applies,
    compacted_tower_arrange_clearance, configured_instance, get_shrink_bedpts, has_bed_exclusion_regions,
    imex::{ImexArrangeInput, ImexArranger, imex_arrange_zones},
    update_arrange_items, update_arrange_params, update_selected_items_inflation, update_unselected_items_inflation,
};
use orca_config::{
    DynamicConfig,
    bed::bed_exclusion_extruder_for_filament,
    enums::{BedExcludeVolumeMode, DraftShield, FilamentMapMode, PrintSequence, SkirtType, TimelapseType},
};
use orca_geometry::{BoundingBox, Join, JoinType, Point, Polygon, convex_hull, offset};
use orca_wipetower::{auto_brim, outline, resolve_type};
use std::collections::{BTreeMap, BTreeSet};

const HULL: &str = "convex hull merge required";

/// The options of the arrange menu, `GLCanvas3D::ArrangeSettings`.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowOptions {
    /// Millimeters between parts. Zero chooses the distance automatically.
    pub distance: f32,
    pub rotations: bool,
    pub multi_material: bool,
    pub avoid_calibration: bool,
    pub align_to_y: bool,
    /// The printer is from Bambu Lab.
    pub bambu: bool,
}
impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            distance: 0.,
            rotations: false,
            multi_material: true,
            avoid_calibration: true,
            align_to_y: false,
            bambu: false,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Every chosen object is on a locked plate.
    Locked,
    PlateLocked,
    NothingToArrange,
    ZeroSize(String),
    /// Some parts found no place.
    Unpackable,
}

fn round(p: &Polygon, by: f64, s: orca_geometry::Scale) -> Vec<Polygon> {
    offset(std::slice::from_ref(p), by as f32, Join::new(JoinType::Round, s.scale(0.1)))
}

/// `Print::object_skirt_offset` with the settings of the model.
fn skirt_offset(m: &Model, c: &DynamicConfig) -> f32 {
    let float = |key| c.float(key).unwrap_or_default();
    let loops = c.int("skirt_loops").unwrap_or_default();
    if loops == 0 || c.enumeration("skirt_type") != Some(SkirtType::PerObject) || m.objects.is_empty() {
        return 0.;
    }
    let widest = |key| c.floats(key).unwrap_or_default().iter().copied().fold(0., f64::max);
    let nozzle = widest("nozzle_diameter");
    let width = |key: &str| match c.get(key).map(|o| &o.value) {
        Some(orca_config::Value::FloatOrPercent(v)) => Some(v.abs_value(nozzle)).filter(|w| *w > 0.),
        _ => None,
    };
    let first = width("initial_layer_line_width");
    let line = first.or_else(|| width("line_width")).unwrap_or(nozzle * 1.125) as f32;
    let spacing = line - float("initial_layer_print_height") as f32 * (1. - std::f32::consts::FRAC_PI_4);
    let total = float("skirt_distance") + f64::from(line + (loops - 1) as f32 * spacing);
    let low = |o: &ModelObject| {
        o.instances
            .iter()
            .all(|i| o.instance_convex_hull_bounding_box(i, false).is_ok_and(|b| b.size()[2] <= float("nozzle_height")))
    };
    let shield = c.enumeration("draft_shield") == Some(DraftShield::Enabled);
    let tall = c.int("skirt_height").unwrap_or_default() as f32 * widest("max_layer_height") as f32;
    if m.objects.iter().all(low) {
        total as f32
    } else if shield || f64::from(tall) > float("nozzle_height") {
        (float("skirt_distance") + first.unwrap_or_default()) as f32
    } else {
        (total - float("extruder_clearance_radius") / 2.).max(0.) as f32
    }
}

fn window_params(m: &Model, c: &DynamicConfig, plate: Option<&PartPlate>, o: &WindowOptions) -> ArrangeParams {
    let setting = |key| c.float(key).unwrap_or_default() as f32;
    let scale = plate.map_or_else(Default::default, |p| p.scale);
    let skirt = skirt_offset(m, c);
    let mut distance = scale.scaled_f32(o.distance);
    let mut seq = c.enumeration("print_sequence") == Some(PrintSequence::ByObject);
    if let Some(p) = plate {
        let (own, same) = p.get_real_print_seq(c);
        seq = own == PrintSequence::ByObject;
        if !same {
            distance = 0;
        }
    }
    let flag = |key| c.bool(key) == Some(true);
    let mut p = ArrangeParams {
        scale,
        min_obj_distance: distance,
        allow_rotations: o.rotations,
        allow_multi_materials_on_same_plate: o.multi_material,
        avoid_extrusion_cali_region: o.avoid_calibration,
        align_to_y_axis: o.align_to_y,
        align_center: match c.get("best_object_pos").map(|o| &o.value) {
            Some(orca_config::Value::Point(p)) => *p,
            _ => [0.5; 2],
        },
        is_seq_print: seq,
        bed_shrink: if seq { [5.; 2] } else { [1.; 2] },
        clearance_height_to_rod: setting("extruder_clearance_height_to_rod"),
        clearance_height_to_lid: setting("extruder_clearance_height_to_lid"),
        clearance_dist_to_rod: setting("extruder_clearance_dist_to_rod"),
        clearance_radius: setting("extruder_clearance_radius") + skirt * 2.,
        object_skirt_offset: skirt,
        nozzle_height: setting("nozzle_height"),
        printable_height: setting("printable_height"),
        compacted_tower: !seq
            && flag("wipe_tower_no_sparse_layers")
            && c.enumeration("timelapse_type") != Some(TimelapseType::Smooth)
            && !flag("enable_wrapping_detection"),
        ..Default::default()
    };
    if flag("belt_printer") {
        belt_params(c, &mut p);
    }
    p
}

impl PartPlate {
    /// `get_object_filament_extruders`: the nozzles an object prints with, starting at zero.
    fn object_extruders(&self, o: &ModelObject, c: &DynamicConfig, count: usize, bambu: bool) -> BTreeSet<usize> {
        let int = |key: &str| o.config.int(key).or_else(|| c.int(key)).unwrap_or_default();
        let float = |key: &str| o.config.float(key).or_else(|| c.float(key)).unwrap_or_default();
        let brim = int("brim_type") != orca_config::enums::BrimType::NoBrim as i32 && float("brim_width") > 0.;
        let (walls, infill) = (int("wall_loops"), float("sparse_infill_density") > 0.);
        let (top, bottom) = (int("top_shell_layers") > 0, int("bottom_shell_layers") > 0);
        let features: Vec<&str> = [
            ("outer_wall_filament_id", walls > 0 || brim),
            ("inner_wall_filament_id", walls > 1),
            ("sparse_infill_filament_id", infill),
            ("internal_solid_filament_id", infill || top || bottom),
            ("top_surface_filament_id", top),
            ("bottom_surface_filament_id", bottom),
        ]
        .into_iter()
        .filter_map(|(key, used)| used.then_some(key))
        .collect();
        let own = |c: &DynamicConfig| {
            features.iter().copied().chain(["extruder"]).filter_map(|key| c.int(key)).collect::<Vec<_>>()
        };
        let mut ids: BTreeSet<i32> = own(&o.config).into_iter().collect();
        for v in &o.volumes {
            ids.extend(v.get_extruders(&o.config));
            ids.extend(own(&v.config));
        }
        ids.extend(o.layer_config_ranges.iter().flat_map(|(_, range)| own(range)));
        ids.extend(features.iter().filter(|key| !o.config.has(key)).filter_map(|key| c.int(key)));
        if o.config.bool("enable_support").or_else(|| c.bool("enable_support")) == Some(true) || int("raft_layers") > 0
        {
            ids.extend([int("support_filament"), int("support_interface_filament")]);
        }
        let ids: Vec<i32> = ids.into_iter().filter(|&id| id > 0).collect();
        let mut ids = if c.has("filament_mixed_components") { c.expand_mixed_filament_ids(&ids) } else { ids };
        if ids.is_empty() {
            ids.push(1);
        }
        let mode = self.get_real_filament_map_mode(c).0;
        let map = self.get_real_filament_maps(c).0;
        let resolved =
            mode >= FilamentMapMode::Manual || self.config.ints("filament_map").is_some_and(|v| !v.is_empty());
        ids.into_iter()
            .filter_map(|id| bed_exclusion_extruder_for_filament(id as usize - 1, map, mode, bambu, resolved, count))
            .collect()
    }
    /// Which nozzles have to keep the object off their excluded volumes. Empty stands for all of them.
    fn exclusion_extruders(&self, o: &ModelObject, c: &DynamicConfig, bambu: bool) -> Vec<i32> {
        let count = c.floats("nozzle_diameter").unwrap_or_default().len();
        let automatic = self.get_real_filament_map_mode(c).0 < FilamentMapMode::Manual;
        if c.active_bed_exclude_volume_mode() == BedExcludeVolumeMode::Shared || count == 0 || bambu && automatic {
            return vec![];
        }
        self.object_extruders(o, c, count, bambu).into_iter().map(|e| e as i32).collect()
    }
}

impl PartPlateList {
    /// Whether the window shows a prime tower on the plate, and its size.
    pub fn prime_tower(&self, m: &Model, c: &DynamicConfig, i: usize) -> Result<Option<TowerPolygon>> {
        let Some(plate) = self.plates.get(i) else { return Ok(None) };
        let flag = |key| c.bool(key) == Some(true);
        let needed =
            c.enumeration("timelapse_type") == Some(TimelapseType::Smooth) || flag("enable_wrapping_detection");
        let filaments = c.strings("filament_colour").map_or(0, |v| v.len());
        let seq = plate.get_real_print_seq(c).0 == PrintSequence::ByObject;
        if !flag("enable_prime_tower")
            || flag("belt_printer")
            || !(needed || filaments > 1)
            || seq && plate.printable_instance_size(m) != 1
            || plate.instances().next().is_none()
        {
            return Ok(None);
        }
        let t = plate.estimate_wipe_tower_polygon(m, c, 0, false, true)?;
        Ok((t.size[1] > 0.).then_some(t))
    }
    /// The box of a shown tower. The original widens it by the brim two more times.
    fn shown_tower(&self, m: &Model, c: &DynamicConfig, i: usize) -> Result<Option<ArrangePolygon>> {
        let Some(t) = self.prime_tower(m, c, i)? else { return Ok(None) };
        let s = self.shapes.scale;
        let [w, d, h] = t.size.map(|v| v as f32);
        let f = self.plates[i].estimate_wipe_tower_footprint(m, c, 0, false)?;
        let mut b = BoundingBox::new(Point::default(), Point::new(s.scaled_f32(w), s.scaled_f32(d)));
        if f.brim_width > 0. {
            let first = outline(c, resolve_type(c), f, s);
            for p in offset(std::slice::from_ref(&first), s.scaled_f32(f.brim_width as f32) as f32, Join::default()) {
                p.points.iter().for_each(|&p| b.merge(p));
            }
        }
        let mut brim = c.float("prime_tower_brim_width").unwrap_or_default() as f32;
        if brim < 0. {
            brim = auto_brim(h.max(if f.brim_width > 0. { 0.2 } else { 0.1 }));
        }
        b.offset(2. * s.scale(f64::from(brim)));
        let size = [s.unscaled(b.size().x), s.unscaled(b.size().y)];
        let at = [0, 1].map(|k| t.position[k].min(self.size[k] - size[k]).max(0.));
        let mut a = obstacle(b.polygon(), 0, "WipeTower");
        a.translation = Point::new_scale(s, at[0], at[1]);
        a.is_wipe_tower = true;
        a.priority = 1;
        a.height = 0.;
        Ok(Some(a))
    }
    /// The place of a tower that does not exist yet, on plate `bed`, which may not exist yet either.
    fn estimated_tower(&self, m: &Model, c: &DynamicConfig, bed: usize, count: usize) -> Result<ArrangePolygon> {
        let plate = &self.plates[bed.min(self.plates.len() - 1)];
        let f = plate.estimate_wipe_tower_footprint(m, c, count, false)?;
        let mut there = plate.clone();
        there.index = bed;
        let mut a = obstacle(there.place_wipe_tower(c, f, None)?.polygon, 0, "WipeTower");
        a.is_wipe_tower = true;
        a.height = 0.;
        Ok(a)
    }
    /// `prepare_wipe_tower` of all plates.
    fn window_towers(
        &self,
        m: &Model,
        c: &DynamicConfig,
        p: &mut ArrangeParams,
        items: &[ArrangePolygon],
    ) -> Result<Vec<ArrangePolygon>> {
        if c.bool("enable_prime_tower") != Some(true) || p.is_seq_print || p.is_belt {
            return Ok(vec![]);
        }
        let mut by_heat: BTreeMap<i32, BTreeSet<i32>> = BTreeMap::new();
        for a in items {
            by_heat.entry(a.bed_temp).or_default().extend(&a.extrude_ids);
        }
        let mixed = |a: &ArrangePolygon| a.extrude_ids.iter().collect::<BTreeSet<_>>().len() > 1;
        let needed = c.enumeration("timelapse_type") == Some(TimelapseType::Smooth)
            || items.iter().any(mixed)
            || p.allow_multi_materials_on_same_plate && by_heat.values().any(|v| v.len() > 1);
        let mut ids = BTreeSet::new();
        for plate in &self.plates {
            ids.extend(plate.extruders(m, c, true, true, false)?);
        }
        let mut out: Vec<ArrangePolygon> = vec![];
        for bed in 0..MAX_PLATES {
            if self.plates.get(bed).is_some_and(|p| p.locked) {
                continue;
            }
            let mut a = match self.shown_tower(m, c, bed)? {
                Some(a) => a,
                None if needed => self.estimated_tower(m, c, bed, ids.len())?,
                None => {
                    out.push(ArrangePolygon { name: String::new(), ..Default::default() });
                    continue;
                }
            };
            grow_tower(c, &mut a, p, items);
            a.bed_idx = out.len() as i32;
            out.push(a);
        }
        out.retain(|a| a.is_wipe_tower);
        Ok(out)
    }
    /// The fixed items of `beds` plates besides the tower.
    fn window_regions(
        &self,
        c: &DynamicConfig,
        p: &ArrangeParams,
        items: &[ArrangePolygon],
        beds: usize,
    ) -> Vec<ArrangePolygon> {
        let on = |a: ArrangePolygon| (0..beds).map(move |bed| ArrangePolygon { bed_idx: bed as i32, ..a.clone() });
        let mut out: Vec<_> = self.exclusions(c, &wrapping(c)).into_iter().flat_map(on).collect();
        if p.is_belt && !p.is_seq_print {
            let used: BTreeSet<_> = items.iter().flat_map(|a| a.extrude_ids.iter().copied()).collect();
            let regions = belt_regions(c, p.belt_axis, used.len());
            for bed in 0..beds {
                out.extend(
                    regions
                        .iter()
                        .enumerate()
                        .map(|(i, r)| obstacle(rectangle(r, p.scale), bed, &format!("BeltRegion{i}"))),
                );
            }
        }
        out
    }
    fn calibration_regions(&self, c: &DynamicConfig, o: &WindowOptions) -> Vec<ArrangePolygon> {
        if !o.bambu || !o.avoid_calibration || c.bool("scan_first_layer") != Some(true) {
            return vec![];
        }
        let region = |bed| {
            let mut a = obstacle(rectangle(&[[18., 0.], [240., 15.]], self.shapes.scale), bed, "NonpreferedRegion0");
            a.is_extrusion_cali_object = true;
            a
        };
        (0..MAX_PLATES).map(region).collect()
    }
}

fn wrapping(c: &DynamicConfig) -> ArrangeOptions {
    let on = c.bool("enable_wrapping_detection") == Some(true);
    ArrangeOptions {
        wrapping_exclude_area: if on { c.points("wrapping_exclude_area").to_vec() } else { vec![] },
        ..Default::default()
    }
}

/// Keeps the parts away from a tower that stays lower than they do.
fn grow_tower(c: &DynamicConfig, a: &mut ArrangePolygon, p: &mut ArrangeParams, items: &[ArrangePolygon]) {
    if !p.compacted_tower || a.poly.contour.points.is_empty() {
        return;
    }
    let s = p.scale;
    let nozzle = c.floats("nozzle_diameter").and_then(|v| v.first()).copied().unwrap_or_default();
    let mut hull = a.poly.contour.clone();
    let Some(padded) =
        offset(std::slice::from_ref(&hull), s.scale(2. * nozzle) as f32, Join::default()).into_iter().next()
    else {
        return;
    };
    hull.clone_from(&padded);
    let slopes = c.floats("travel_slope").unwrap_or_default();
    let reach = c
        .floats("z_hop")
        .unwrap_or_default()
        .iter()
        .zip(slopes)
        .filter(|&(&h, &a)| h >= EPSILON && a >= EPSILON)
        .map(|(&h, &a)| 2. * h.min(5.) / (2. * std::f64::consts::PI * a.atan()))
        .fold(0., f64::max);
    if reach > EPSILON {
        let grown = round(&hull, s.scale(reach), s);
        if !grown.is_empty() {
            hull = convex_hull(grown.into_iter().flat_map(|p| p.points).collect());
        }
    }
    let radius = c.float("extruder_clearance_radius").unwrap_or_default();
    let clearance = compacted_tower_arrange_clearance(items, p, radius);
    let (mut copies, mut params) = (items.to_vec(), p.clone());
    update_selected_items_inflation(&mut copies, &c.get_bed_shape_with_share(true), &mut params);
    let gap = copies.iter().map(|a| a.inflation).min().map_or(0., |v| s.unscaled(v));
    let growth = s.scaled((clearance - gap).max(0.));
    if let Some(grown) = round(&hull, growth as f32 as f64, s).into_iter().next() {
        a.poly.contour = grown;
        p.compacted_tower_growth = growth;
    }
}

/// Arranges the parts of one plate or, with none given, of all plates that are not locked.
pub fn arrange_window(
    m: &mut Model,
    list: &mut PartPlateList,
    c: &DynamicConfig,
    current: Option<usize>,
    o: &WindowOptions,
) -> Result<Vec<Notice>> {
    let s = list.shapes.scale;
    let mut notices = vec![];
    if let Some(i) = current {
        let plate = list.plates.get(i).ok_or("invalid plate")?;
        if plate.instances().next().is_none() {
            return Ok(notices);
        }
        if plate.locked {
            return Ok(vec![Notice::PlateLocked]);
        }
    }
    let mut params = window_params(m, c, current.map(|i| &list.plates[i]), o);
    params.scale = s;
    // Plates with a print sequence of their own stay as they are.
    let mut kept = vec![];
    if current.is_none() {
        for p in &mut list.plates {
            if !p.locked && !p.get_real_print_seq(c).1 {
                p.locked = true;
                kept.push(p.index);
            }
        }
    }
    let plates = list.plates.iter().filter(|p| current.map_or(!p.locked, |i| p.index == i));
    let mut zones = ImexArrangeInput {
        beds: plates.map(|p| imex_arrange_zones(&p.imex_zones(c))).collect(),
        adds_plates: current.is_none(),
        ..Default::default()
    };
    zones.read_config(c);
    let unlock = |list: &mut PartPlateList| kept.iter().for_each(|&i| list.plates[i].locked = false);
    let (mut selected, mut unprintable, mut locked) = (vec![], vec![], vec![]);
    for (j, obj) in m.objects.iter().enumerate() {
        if obj.config.bool("belt_purge_tower_object") == Some(true) {
            continue;
        }
        let tools = |p: &PartPlate| p.exclusion_extruders(obj, c, o.bambu);
        let tools = if let Some(i) = current {
            tools(&list.plates[i])
        } else {
            let all: Vec<_> = list.plates.iter().map(tools).collect();
            let known = all.iter().all(|v| !v.is_empty());
            let all: BTreeSet<_> = all.into_iter().flatten().filter(|_| known).collect();
            all.into_iter().collect()
        };
        for (k, inst) in obj.instances.iter().enumerate() {
            let key = (j, k);
            let mut a = configured_instance(obj, inst, c, s).map_err(|_| HULL)?;
            a.bed_exclusion_extruder_ids.clone_from(&tools);
            let owner = list.find_instance(key);
            let keep = match current {
                Some(i) => owner != Some(i) && !list.plates[i].intersect_instance(m, key)?,
                None => owner.is_some_and(|i| list.plates[i].locked),
            };
            let group = if keep {
                a.bed_idx = owner.unwrap_or(MAX_PLATES) as i32;
                if let Some(i) = owner {
                    a.translation -= list.bed_offset(i);
                }
                &mut locked
            } else if inst.printable {
                &mut selected
            } else {
                &mut unprintable
            };
            a.itemid = group.len();
            group.push((key, a));
        }
    }
    if current.is_none() && selected.is_empty() {
        notices.push(if locked.is_empty() { Notice::NothingToArrange } else { Notice::Locked });
    }
    let items: Vec<_> = selected.iter().map(|(_, a)| a.clone()).collect();
    let mut fixed = if let Some(i) = current {
        let mut towers: Vec<_> = list.shown_tower(m, c, i)?.into_iter().collect();
        towers.iter_mut().for_each(|a| grow_tower(c, a, &mut params, &items));
        towers
    } else {
        list.window_towers(m, c, &mut params, &items)?
    };
    fixed.extend(list.window_regions(c, &params, &items, current.map_or(MAX_PLATES, |i| i + 1)));
    let (selected, misfits): (Vec<_>, Vec<_>) = selected.into_iter().partition(|(_, a)| {
        let empty = a.poly.area() < 0.001;
        if empty {
            notices.push(Notice::ZeroSize(a.name.clone()));
        }
        !empty && a.height <= f64::from(params.printable_height) + EPSILON
    });
    unprintable.extend(misfits);
    let (keys, mut selected): (Vec<_>, Vec<_>) = selected.into_iter().unzip();

    fixed.extend(list.calibration_regions(c, o));
    update_arrange_items(&mut selected, &mut fixed, c, &mut params);
    let bed = Bed::from_points(get_shrink_bedpts(c.get_bed_shape_with_share(true), &params), s);
    // Parts for a printer with several gantries stay in the zone of the head that prints them.
    let imex = ImexArranger::new(&zones, &params, &bed);
    imex.add_keep_outs(&mut fixed);
    params.excluded_regions = list.exclusions(c, &wrapping(c));
    params.excluded_regions.iter_mut().for_each(|a| a.inflation = s.scaled(1.));
    let before = if imex.active() { selected.clone() } else { vec![] };
    arrange(&mut selected, &fixed, &imex.bed_shape(), &params, &mut ());
    imex.finish(&mut selected, &before, &fixed, &params);

    if selected.iter().any(|a| a.bed_idx < 0) {
        notices.push(Notice::Unpackable);
        // Nothing found a place: everything stays exactly where it was.
        if selected.iter().all(|a| a.bed_idx < 0) {
            unlock(list);
            return Ok(notices);
        }
    }
    let mut last = 0;
    for a in selected.iter_mut().filter(|a| a.bed_idx >= 0) {
        a.bed_idx = match current {
            Some(i) if a.bed_idx == 0 => i,
            Some(_) => list.plates.len(),
            None => {
                let i = list.selected_bed(a.bed_idx as usize);
                while list.plates.len() <= i && list.plates.len() < MAX_PLATES {
                    list.create_plate(m, false)?;
                }
                i
            }
        } as i32;
        last = last.max(a.bed_idx);
    }
    last = locked.iter().map(|(_, a)| a.bed_idx).fold(last, i32::max);
    unprintable.iter_mut().for_each(|(_, a)| a.bed_idx = last + 1);
    let mut order = vec![0; m.objects.len()];
    let rejected = unprintable.iter().map(|(key, _)| *key).collect::<BTreeSet<_>>();
    for ((j, k), mut a) in locked.into_iter().chain(keys.into_iter().zip(selected)).chain(unprintable) {
        if a.bed_idx < 0 {
            continue;
        }
        if a.bed_idx != MAX_PLATES as i32 || rejected.contains(&(j, k)) {
            a.translation += list.bed_offset(a.bed_idx as usize);
        }
        apply_arrange_result(&mut m.objects[j].instances[k], &a, s);
        if k == 0 {
            order[j] = a.itemid;
        }
    }
    list.rebuild_plates_after_arrangement(m, &order, false)?;
    unlock(list);
    Ok(notices)
}

/// Stops once a copy needs a second plate.
struct Fill {
    full: bool,
}
impl Callbacks for Fill {
    fn on_packed(&mut self, a: &ArrangePolygon) {
        self.full = a.bed_idx > 0 && a.priority == 0;
    }
    fn stopped(&self) -> bool {
        self.full
    }
}

/// Fills the plate of an object with copies of it, as instances or as objects of their own. Returns how many it added.
pub fn fill_bed(
    m: &mut Model,
    list: &PartPlateList,
    c: &DynamicConfig,
    (object, instance): Key,
    o: &WindowOptions,
    as_instances: bool,
) -> Result<usize> {
    let s = list.shapes.scale;
    lookup(m, (object, instance))?;
    let Some(current) = list.find_instance((object, instance)) else { return Ok(0) };
    let plate = &list.plates[current];
    let mut params = window_params(m, c, Some(plate), o);
    params.scale = s;
    let origin = list.bed_offset(current);
    let shape = plate.volume.polygon.clone();
    let area = BoundingBox::from_points(&shape.points, false);
    let inside = |a: &ArrangePolygon| {
        let b = BoundingBox::from_points(&a.transformed_poly().contour.points, true);
        area.min.x <= b.min.x && area.min.y <= b.min.y && b.max.x <= area.max.x && b.max.y <= area.max.y
    };
    let (mut keys, mut selected, mut fixed) = (vec![], vec![], vec![]);
    for (j, obj) in m.objects.iter().enumerate() {
        for (k, inst) in obj.instances.iter().enumerate() {
            let mut a = configured_instance(obj, inst, c, s).map_err(|_| HULL)?;
            a.bed_exclusion_extruder_ids = plate.exclusion_extruders(obj, c, o.bambu);
            if j == object && inst.printable {
                a.priority += 1;
                a.itemid = selected.len();
                keys.push(k);
                selected.push(a);
            } else if inside(&a) {
                a.bed_idx = 0;
                a.itemid = fixed.len();
                a.translation -= origin;
                fixed.push(a);
            }
        }
    }
    let Some(front) = selected.first().cloned() else { return Ok(0) };
    params.excluded_regions = list.exclusions(c, &wrapping(c));
    let regions = params.excluded_regions.clone();
    params.excluded_regions.iter_mut().for_each(|a| a.inflation = s.scaled(1.));
    fixed
        .extend(regions.into_iter().flat_map(|a| (0..16).map(move |bed| ArrangePolygon { bed_idx: bed, ..a.clone() })));
    if let Some(mut a) = list.shown_tower(m, c, current)? {
        grow_tower(c, &mut a, &mut params, &selected);
        fixed.push(a);
    }
    let grown = orca_geometry::offset_ex(&front.poly, (params.min_obj_distance / 2) as f32, Join::default());
    let unit = s.scale(1.) * s.scale(1.);
    let each = grown.first().unwrap_or(&front.poly).area() / unit;
    // The original compares the plate with items that all count as on the first one.
    let taken = fixed
        .iter()
        .filter(|a| a.bed_idx == current as i32 && (!a.is_bed_exclusion || bed_exclusion_applies(&front, a)))
        .map(|a| a.poly.area())
        .sum::<f64>()
        / unit;
    let points = c.get_bed_shape_with_share(true);
    let room = Polygon::new(points.clone()).area() / unit;
    let more = ((room - (taken + selected.len() as f64 * each)) / each) as i32;
    let (obj, source) = lookup(m, (object, instance))?;
    let mut copy = configured_instance(obj, source, c, s).map_err(|_| HULL)?;
    copy.bed_exclusion_extruder_ids = plate.exclusion_extruders(obj, c, o.bambu);
    copy.poly.clone_from(&front.poly);
    copy.bed_idx = MAX_PLATES as i32;
    selected.extend((0..more).map(|_| copy.clone()));

    update_arrange_params(&mut params, c);
    fixed.extend(list.calibration_regions(c, o));
    update_selected_items_inflation(&mut selected, &points, &mut params);
    update_unselected_items_inflation(&mut fixed, &params);
    let bed = Bed::from_points(get_shrink_bedpts(points, &params), s);
    params.do_final_align = !o.bambu;
    let grid = selected.len() > 100;
    if grid {
        fill_grid(plate, &mut selected, &fixed, s);
    } else {
        arrange(&mut selected, &fixed, &bed, &params, &mut Fill { full: false });
    }
    let added = selected.iter().filter(|a| a.priority == 0 && a.bed_idx == 0).count();
    if added == 0 {
        return Ok(0);
    }
    let source = m.objects[object].instances[instance].clone();
    // A copy is made from the object as it is at that moment, with all the instances it has by then.
    for (i, mut a) in selected.into_iter().enumerate() {
        if a.bed_idx != 0 {
            continue;
        }
        if !grid {
            a.translation += origin;
        }
        if let Some(&k) = keys.get(i) {
            apply_arrange_result(&mut m.objects[object].instances[k], &a, s);
        } else if as_instances {
            let obj = &mut m.objects[object];
            let new = obj.add_instance(source.transform);
            new.printable = source.printable;
            apply_arrange_result(new, &a, s);
        } else {
            let mut new = m.objects[object].duplicate();
            new.name = format!("{} {}", m.objects[object].name, a.itemid);
            new.instances.iter_mut().for_each(|inst| apply_arrange_result(inst, &a, s));
            m.objects.push(new);
        }
    }
    Ok(added)
}

/// Puts many copies into the free cells of a grid. The first copies stay where they are.
fn fill_grid(plate: &PartPlate, items: &mut [ArrangePolygon], fixed: &[ArrangePolygon], s: orca_geometry::Scale) {
    let outline = |a: &ArrangePolygon| {
        let b = BoundingBox::from_points(&a.transformed_poly().contour.points, true);
        let by = a.inflation.max(0);
        let low = [s.unscaled(b.min.x - by), s.unscaled(b.min.y - by)];
        [low, [s.unscaled(b.max.x + by), s.unscaled(b.max.y + by)]]
    };
    let shift = |b: [[f64; 2]; 2]| b.map(|p| [p[0] + plate.origin[0], p[1] + plate.origin[1]]);
    let mut taken: Vec<_> = fixed
        .iter()
        .filter(|f| f.bed_idx == 0 && !f.is_extrusion_cali_object)
        .filter(|f| !f.is_bed_exclusion || items.iter().any(|a| bed_exclusion_applies(a, f)))
        .map(|f| shift(outline(f)))
        .collect();
    taken.extend(items.iter().filter(|a| a.priority != 0 && a.bed_idx == 0).map(outline));
    if !has_bed_exclusion_regions(fixed) {
        taken.extend(plate.excluded_boxes());
    }
    let first = &items[0];
    let b = BoundingBox::from_points(&first.poly.contour.points, true).size();
    let brim = first.brim_width as f32;
    let step = [s.unscaled_f32(b.x) + brim, s.unscaled_f32(b.y) + brim];
    let area = plate.get_build_volume(true);
    let cells = |k: usize| {
        let start = (f64::from(step[k] / 2.) + area.min[k]) as f32;
        let end = area.max[k] - f64::from(step[k] / 2.);
        std::iter::successors(Some(start), move |v| Some(v + step[k])).take_while(move |v| f64::from(*v) < end)
    };
    let mut free = cells(0).flat_map(|x| cells(1).map(move |y| [x, y])).filter(|c| {
        let low = [0, 1].map(|k| f64::from(c[k] - step[k] / 2.));
        let high = [0, 1].map(|k| f64::from(c[k] + step[k] / 2.));
        !taken.iter().any(|t| (0..2).all(|k| t[1][k] >= low[k] && t[0][k] <= high[k]))
    });
    for a in items.iter_mut().filter(|a| a.priority == 0) {
        a.bed_idx = -1;
        if let Some([x, y]) = free.next() {
            a.translation = Point::new_scale(s, f64::from(x), f64::from(y));
            a.bed_idx = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::Value;
    use orca_model::ModelVolumeType;

    fn scene(sizes: &[f64]) -> (Model, PartPlateList, DynamicConfig) {
        let bed = vec![[0., 0.], [200., 0.], [200., 200.], [0., 200.]];
        let mut c = DynamicConfig::full_print_config();
        c.set("printable_area", Value::Points(bed.clone())).unwrap();
        c.set("printable_height", Value::Float(200.)).unwrap();
        let mut list = PartPlateList::new([200.; 3], Shapes { bed, ..Default::default() });
        let mut m = Model::default();
        for (j, &side) in sizes.iter().enumerate() {
            let obj = m.add_object();
            obj.name = j.to_string();
            obj.add_volume(orca_mesh::its_make_cube(side, side, 10.), ModelVolumeType::ModelPart);
            obj.center_around_origin(false);
            obj.add_instance(Default::default());
        }
        list.reload_all_objects(&m).unwrap();
        (m, list, c)
    }
    fn place(m: &Model, name: &str) -> [f64; 3] {
        m.objects.iter().find(|o| o.name == name).unwrap().instances[0].transform.offset()
    }

    #[test]
    fn options_and_plates_decide_what_moves() {
        let o = WindowOptions::default();
        let (mut m, mut list, mut c) = scene(&[20., 20.]);
        assert_eq!(arrange_window(&mut m, &mut list, &c, None, &o).unwrap(), []);
        let gap = |m: &Model| {
            let (a, b) = (place(m, "0"), place(m, "1"));
            (a[0] - b[0]).abs().max((a[1] - b[1]).abs()) - 20.
        };
        assert!((1. ..3.).contains(&gap(&m)), "{}", gap(&m));
        let far = WindowOptions { distance: 30., ..o.clone() };
        arrange_window(&mut m, &mut list, &c, None, &far).unwrap();
        assert!((29.9..30.1).contains(&gap(&m)), "{}", gap(&m));
        // A locked plate stays as it is, and says so.
        let before = place(&m, "0");
        list.plates[0].locked = true;
        assert_eq!(arrange_window(&mut m, &mut list, &c, None, &o).unwrap(), [Notice::Locked]);
        assert_eq!(arrange_window(&mut m, &mut list, &c, Some(0), &o).unwrap(), [Notice::PlateLocked]);
        list.plates[0].locked = false;
        // So does a plate with a print sequence of its own, unless it is arranged alone.
        list.plates[0].config.set("print_sequence", Value::Enum(PrintSequence::ByObject as i32)).unwrap();
        assert_eq!(arrange_window(&mut m, &mut list, &c, None, &o).unwrap(), [Notice::Locked]);
        assert_eq!((place(&m, "0"), list.plates[0].locked), (before, false));
        assert_eq!(arrange_window(&mut m, &mut list, &c, Some(0), &o).unwrap(), []);
        let radius = c.float("extruder_clearance_radius").unwrap();
        assert!((gap(&m) - radius).abs() < 0.1, "{} {radius}", gap(&m));
        c.set("printable_height", Value::Float(5.)).unwrap();
        arrange_window(&mut m, &mut list, &c, Some(0), &o).unwrap();
        assert_eq!(list.plates[0].instances().count(), 0);
    }
    #[test]
    fn oversized_parts_stay_and_the_rest_gets_new_plates() {
        let o = WindowOptions::default();
        let (mut m, mut list, c) = scene(&[300.]);
        assert_eq!(arrange_window(&mut m, &mut list, &c, None, &o).unwrap(), [Notice::Unpackable]);
        assert_eq!(place(&m, "0"), [0.; 3]);
        let (mut m, mut list, c) = scene(&[300., 150., 150.]);
        assert_eq!(arrange_window(&mut m, &mut list, &c, None, &o).unwrap(), [Notice::Unpackable]);
        assert_eq!((list.plates.len(), place(&m, "0")), (2, [0.; 3]));
        // Unlike on the command line, an empty plate remains.
        m.objects.retain(|o| o.name == "1");
        list.reload_all_objects(&m).unwrap();
        arrange_window(&mut m, &mut list, &c, None, &o).unwrap();
        assert_eq!(list.plates.len(), 2);
    }
    #[test]
    fn copies_fill_the_plate_around_what_is_there() {
        let o = WindowOptions::default();
        for (size, instances) in [(60., true), (60., false), (8., true)] {
            let (mut m, mut list, c) = scene(&[size, 90.]);
            arrange_window(&mut m, &mut list, &c, None, &o).unwrap();
            let j = m.objects.iter().position(|o| o.name == "0").unwrap();
            let other = place(&m, "1");
            let added = fill_bed(&mut m, &list, &c, (j, 0), &o, instances).unwrap();
            assert_eq!(place(&m, "1"), other);
            list.reload_all_objects(&m).unwrap();
            let copies = list.plates[0].instances().count();
            assert_eq!(copies, added + 2);
            assert_eq!(if instances { m.objects[j].instances.len() } else { m.objects.len() - 1 }, added + 1);
            assert!(if size == 8. { added > 100 } else { (1..=5).contains(&added) }, "{size} {added}");
            let boxes: Vec<_> = list.plates[0].instances().map(|k| bounds(&m, k).unwrap()).collect();
            for (i, a) in boxes.iter().enumerate() {
                assert!((0..2).all(|k| a.min[k] >= 0. && a.max[k] <= 200.), "{a:?}");
                for b in &boxes[..i] {
                    assert!((0..2).any(|k| a.max[k] <= b.min[k] || b.max[k] <= a.min[k]), "{a:?} {b:?}");
                }
            }
        }
    }
    #[test]
    fn parts_for_two_heads_stay_in_their_zone() {
        let o = WindowOptions::default();
        let (mut m, mut list, mut c) = scene(&[60., 60., 60.]);
        let names = |v: &[&str]| Value::Strings(v.iter().map(|s| s.to_string()).collect());
        for (key, value) in [
            ("is_imex", Value::Bool(true)),
            ("imex_tools_per_gantry", Value::Int(2)),
            ("imex_gantry_count", Value::Int(1)),
            ("imex_mode_names", names(&["Copy", "Mirror"])),
            ("imex_mode_active_tools", names(&["0:P,1:C", "0:P,1:M"])),
            ("imex_mode_gcodes", names(&["", ""])),
            ("imex_parallel_mode", Value::String("Copy".into())),
        ] {
            c.set(key, value).unwrap();
        }
        arrange_window(&mut m, &mut list, &c, None, &o).unwrap();
        for plate in &list.plates {
            for key in plate.instances() {
                let x = bounds(&m, key).unwrap().max[0] - plate.origin[0];
                assert!(x <= 100., "{key:?} reaches {x}");
            }
        }
        // The other head copies the part half a bed further, or mirrors it at the middle.
        let at = |list: &PartPlateList| {
            let ghosts = list.plates[0].imex_ghosts(&c);
            let [(1, t)] = ghosts[..] else { panic!("{ghosts:?}") };
            t.transform_point([30., 40., 5.])
        };
        assert_eq!(at(&list), [130., 40., 5.]);
        list.plates[0].config.set("imex_parallel_mode", Value::String("Mirror".into())).unwrap();
        assert_eq!(at(&list), [170., 40., 5.]);
    }
    #[test]
    fn a_prime_tower_keeps_its_place() {
        let o = WindowOptions::default();
        let (mut m, mut list, mut c) = scene(&[60., 60., 60.]);
        c.set("filament_colour", Value::Strings(vec!["#FF0000".into(), "#00FF00".into()])).unwrap();
        c.set("enable_prime_tower", Value::Bool(true)).unwrap();
        for (j, object) in m.objects.iter_mut().enumerate() {
            object.config.set("extruder", Value::Int(1 + j as i32 % 2)).unwrap();
        }
        arrange_window(&mut m, &mut list, &c, None, &o).unwrap();
        let tower = list.prime_tower(&m, &c, 0).unwrap().expect("a tower for two filaments");
        let b = BoundingBox::from_points(&tower.polygon.points, false);
        let s = list.shapes.scale;
        assert_eq!(list.plates[0].instances().count(), 3);
        for key in list.plates[0].instances() {
            let a = bounds(&m, key).unwrap();
            let clear = |k: usize, low: i64, high: i64| a.max[k] < s.unscaled(low) || a.min[k] > s.unscaled(high);
            assert!(clear(0, b.min.x, b.max.x) || clear(1, b.min.y, b.max.y), "{a:?} {b:?}");
        }
    }
}
