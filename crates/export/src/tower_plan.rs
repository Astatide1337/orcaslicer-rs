//! `Print::_make_wipe_tower`: what the prime tower has to do on every layer.
use crate::exporter::fail;
use crate::tools;
use orca_config::cxx::format_g;
use orca_config::enums::{PrimeVolumeMode, TimelapseType, WipeTowerType};
use orca_config::keys::EXTRUDER_RETRACT_KEYS;
use orca_config::option::{Value, get_at};
use orca_config::static_config::PrintConfig;
use orca_geometry::*;
use orca_slicer::print::grouping::NozzleGroups;
use orca_slicer::print::tool_ordering::{SupportVolumes, WipingExtrusions};
use orca_slicer::print::{Error, Print, PrintSettings, Result, SupportLayer};
use orca_toolpath::ExtrusionRole;
use orca_wipetower::{PlannedChange, PlannedLayer, TowerData, TowerRequest, build, compact_z, sparse};
use std::collections::BTreeMap;

/// The finished tower, in its own coordinates.
pub struct Tower {
    pub data: TowerData,
    pub kind: WipeTowerType,
    /// What prints with the wrong filament to clean the nozzle, for each layer of the tool ordering.
    pub wiping: Vec<WipingExtrusions>,
    /// The area that all extruders reach.
    pub shared_bed: Vec<Polygon>,
}

/// `Print::get_extruder_shared_printable_polygon`
pub(crate) fn shared_bed(settings: &PrintSettings) -> Vec<Polygon> {
    let c = &settings.config;
    let polygon =
        |area: &[[f64; 2]]| Polygon::new(area.iter().map(|p| Point::new_scale(settings.scale, p[0], p[1])).collect());
    let areas = &c.extruder_printable_area;
    if c.nozzle_diameter.len() < 2 || areas.is_empty() || areas.iter().any(|a| a.len() < 3) {
        return vec![polygon(&c.printable_area)];
    }
    let first = vec![polygon(&areas[0])];
    areas[1..].iter().fold(first, |shared, area| intersection(&shared, &vec![polygon(area)]))
}

/// The settings of the tower as a turn in radians and a place on the plate.
pub(crate) fn place(settings: &PrintSettings) -> (f64, [f64; 2]) {
    let c = &settings.config;
    let plate = settings.plate_index;
    let angle = std::f64::consts::PI * c.wipe_tower_rotation_angle / 180.;
    (angle, [*get_at(&c.wipe_tower_x, plate), *get_at(&c.wipe_tower_y, plate)])
}

/// Layers on which nothing but the tower prints need a layer of support, so that the export finds them.
fn add_virtual_layers(print: &mut Print, order: &mut tools::ToolOrdering) {
    let layers = &mut print.objects[0].support_layers;
    let mut at = 0;
    for i in 0..order.layers.len() {
        let below = if i == 0 { 0. } else { order.layers[i - 1].print_z };
        let tools = &mut order.layers[i];
        if !tools.has_wipe_tower || tools.has_object || tools.has_support {
            continue;
        }
        let z = tools.print_z;
        while layers.get(at).is_some_and(|l| l.print_z + EPSILON < z) {
            at += 1;
        }
        tools.has_support = true;
        if layers.get(at).is_none_or(|l| (l.print_z - z).abs() >= EPSILON) {
            let layer = SupportLayer {
                tree: None,
                id: usize::MAX,
                print_z: z,
                height: z - below,
                interface_id: 0,
                islands: vec![],
                fills: Default::default(),
            };
            layers.insert(at, layer);
        }
        at += 1;
    }
}

/// The volumes of support that each object could spend on cleaning, at one height.
fn support_volumes(print: &Print, z: f64) -> BTreeMap<usize, SupportVolumes> {
    let mut out = BTreeMap::new();
    for (i, o) in print.objects.iter().enumerate() {
        let Some(layer) = o.support_layers.iter().find(|l| (l.print_z - z).abs() < EPSILON) else { continue };
        let volumes = |roles: &[ExtrusionRole]| {
            let entities = layer.fills.entities.iter().filter(|e| roles.contains(&e.role()));
            entities.map(|e| e.total_volume(print.settings.scale)).collect()
        };
        let body = volumes(&[ExtrusionRole::SupportMaterial, ExtrusionRole::SupportTransition]);
        out.insert(i, SupportVolumes { body, interface: volumes(&[ExtrusionRole::SupportMaterialInterface]) });
    }
    out
}

/// How much every change on the tower has to extrude.
struct Volumes<'a> {
    c: &'a PrintConfig,
    kind: WipeTowerType,
    groups: &'a NozzleGroups,
    /// What each nozzle holds.
    loaded: Vec<Option<usize>>,
}
impl Volumes<'_> {
    fn extruder(&self, filament: usize) -> usize {
        (*get_at(&self.c.filament_map, filament) - 1).max(0) as usize
    }
    fn flush(&self, extruder: usize, old: usize, new: usize) -> f32 {
        let (matrix, count) = (&self.c.flush_volumes_matrix, self.c.filament_colour.len());
        matrix.get((extruder * count + old) * count + new).map_or(0., |v| *v as f32)
    }
    /// `mark` takes a volume that may go into the objects instead, and returns the rest.
    fn change(&mut self, layer: usize, old: usize, new: usize, mark: impl FnOnce(f32) -> f32) -> PlannedChange {
        let c = self.c;
        let mut change = PlannedChange { old, new, wipe: c.prime_volume as f32, wipe_nozzle_change: 0., purge: 0. };
        if self.kind == WipeTowerType::Type2 {
            if c.purge_in_prime_tower && c.single_extruder_multi_material {
                let minimal = *get_at(&c.filament_minimal_purge_on_wipe_tower, new) as f32;
                let volume = (f64::from(self.flush(0, old, new)) * get_at(&c.flush_multiplier, 0)) as f32;
                change.wipe = mark(volume - minimal) + minimal;
            }
            return change;
        }
        let nozzle = self.groups.row(layer).get(new).copied().unwrap_or(usize::MAX);
        let before = self.loaded.get_mut(nozzle).and_then(|held| held.replace(new));
        let mut purge = 0.;
        if let Some(before) = before.filter(|before| *before != new) {
            let extruder = self.groups.nozzles[nozzle].extruder;
            let fast = c.prime_volume_mode == PrimeVolumeMode::Fast;
            let multiplier = *get_at(if fast { &c.flush_multiplier_fast } else { &c.flush_multiplier }, extruder);
            purge = mark(self.flush(extruder, before, new) * multiplier as f32);
        }
        // The printer extrudes this much itself to see whether the filament arrived.
        let extruder = self.extruder(new);
        change.purge = (purge - (get_at(&c.grab_length, extruder) * 2.4) as f32).max(0.);
        let volume = |own: &[f64]| match c.prime_volume_mode {
            PrimeVolumeMode::Saving => 15.,
            _ => *own.get(new).unwrap_or(&c.prime_volume) as f32,
        };
        change.wipe = volume(&c.filament_prime_volume);
        change.wipe_nozzle_change = volume(&c.filament_prime_volume_nc);
        change
    }
}

/// Plans the tower and builds it. `None` when nothing needs one. `order` has to know that it may prime.
pub(crate) fn make(print: &mut Print, order: &mut tools::ToolOrdering, kind: WipeTowerType) -> Result<Option<Tower>> {
    if order.first.is_none() || order.layers.first().is_none_or(|l| !l.has_wipe_tower) {
        return Ok(None);
    }
    print.validate_support_wipe_tower_layering()?;
    add_virtual_layers(print, order);
    let settings = &print.settings;
    let c = &settings.config;
    let all = tools::filaments(&order.all);
    let first = order.first.map_or(0, |f| f as usize);
    let ends = |i: usize| order.layers.get(i + 1).is_none_or(|l| l.wipe_tower_partitions == 0);
    let type2 = kind == WipeTowerType::Type2;
    let everywhere = !type2 && (c.enable_wrapping_detection || c.timelapse_type == TimelapseType::Smooth);

    let groups = settings.nozzle_groups.as_ref().ok_or_else(|| fail("No nozzles are assigned"))?;
    let mut volumes = Volumes { c, kind, groups, loaded: vec![None; groups.nozzles.len()] };
    // A tower of the second type begins after all filaments were primed.
    let mut current = if type2 { all[all.len() - 1] } else { first };
    if !type2 {
        volumes.loaded[groups.map[first]] = Some(first);
    }
    let mut wiping: Vec<_> = order.layers.iter().map(|_| WipingExtrusions::default()).collect();
    let mut layers: Vec<PlannedLayer> = vec![];
    let mut used = std::collections::BTreeSet::new();
    for (i, tools) in order.layers.iter().enumerate().filter(|(_, l)| l.has_wipe_tower) {
        let support = support_volumes(print, tools.print_z);
        let arriving = current;
        let mut changes = vec![];
        for new in tools::filaments(&tools.extruders) {
            used.insert(new);
            if new == current && !(type2 && i == 0 && new == all[all.len() - 1]) {
                continue;
            }
            let old = current;
            changes.push(
                volumes.change(i, old, new, |volume| {
                    wiping[i].mark(print, tools, &support, old as u32, new as u32, volume)
                }),
            );
            current = new;
        }
        wiping[i].ensure_order(print, tools);
        let (z, height) = (tools.wipe_tower_print_z as f32, tools.wipe_tower_layer_height as f32);
        // Layers of the print that are too thin for the tower share one of its layers.
        match layers.last_mut().filter(|below| below.z + 1e-3 >= z) {
            Some(below) => below.changes.extend(changes),
            None => layers.push(PlannedLayer { z, height, arriving, changes }),
        }
        if !everywhere && ends(i) {
            break;
        }
    }

    let shared_bed = shared_bed(settings);
    let top = &order.layers[order.layers.len() - 1];
    let origin = settings.origin;
    let mut config = settings.full_config.clone();
    for &key in EXTRUDER_RETRACT_KEYS {
        if let Some(value) = settings.config.option(key) {
            config.insert(key, value);
        }
    }
    config.insert("filament_nozzle_map", Value::Ints(groups.map.iter().map(|n| *n as i32 + 1).collect()));
    // A layer of the tower takes the nozzles of the layer of the print with the same number.
    let mut kinds: Vec<(&[usize], orca_config::DynamicConfig)> = vec![];
    let mut on_layer = vec![];
    for i in 0..if groups.moves { groups.layers.len() } else { 0 } {
        let row = groups.row(i);
        on_layer.push(kinds.iter().position(|k| k.0 == row).unwrap_or_else(|| {
            let (own, mut config) = (groups.on_layer(i), config.clone());
            config.insert("filament_map", Value::Ints(own.extruders()));
            config.insert("filament_nozzle_map", Value::Ints(own.nozzle_map().iter().map(|n| n + 1).collect()));
            kinds.push((row, config));
            kinds.len() - 1
        }));
    }
    let layer_configs: Vec<_> = on_layer.into_iter().map(|k| &kinds[k].1).collect();
    let request = TowerRequest {
        config: &config,
        layer_configs: &layer_configs,
        scale: settings.scale,
        plate: settings.plate_index,
        origin: [origin[0], origin[1], origin[2]],
        first,
        filaments: &all,
        used: &used.into_iter().collect::<Vec<_>>(),
        prime_height: c.initial_layer_print_height as f32,
        layers: &layers,
        top: top.print_z,
        reaches_top: top.wipe_tower_partitions > 0,
        layer_height: print.objects[0].config.layer_height,
        has_tpu: all.iter().any(|f| get_at(&c.filament_type, *f) == "TPU"),
        shared_bed: &shared_bed,
    };
    let data = build(&request).map_err(fail)?;
    check_place(settings, &data, &shared_bed)?;
    check_compacted_clearance(print, kind, &data)?;
    Ok(Some(Tower { data, kind, wiping, shared_bed }))
}

/// Print.cpp: use the emitted tower footprint and compacted heights for the clearance check.
fn check_compacted_clearance(print: &Print, kind: WipeTowerType, data: &TowerData) -> Result<()> {
    let settings = &print.settings;
    let c = &settings.config;
    if !skips_sparse_layers(c) || c.print_sequence != orca_config::enums::PrintSequence::ByLayer {
        return Ok(());
    }
    let (angle, [x, y]) = place(settings);
    let (sin, cos) = angle.sin_cos();
    let (x, y) = (x + settings.origin[0], y + settings.origin[1]);
    let [rx, ry] = data.rib_offset.map(f64::from);
    let turn = |x, y| (cos * x - sin * y, sin * x + cos * y);
    let project = |pos: [f32; 2]| {
        let [u, v] = pos.map(f64::from);
        // Type 2 applies the rib offset before rotation. Type 1 applies it after rotation.
        let (u, v) = if kind == WipeTowerType::Type2 {
            let (u, v) = turn(u + rx, v + ry);
            (u + x, v + y)
        } else {
            let (u, v) = turn(u, v);
            (u + x + rx, v + y + ry)
        };
        Point::new_scale(settings.scale, u, v)
    };
    let mut points = Vec::new();
    let mut visits = Vec::new();
    for (layer, z) in data.layers.iter().zip(compact_z(&data.layers, c.z_offset as f32)) {
        if layer.is_empty() || sparse(layer) {
            continue;
        }
        visits.push((f64::from(layer[0].print_z), f64::from(z)));
        for change in layer {
            for (i, extrusion) in change.extrusions.iter().enumerate() {
                if extrusion.width != 0. || change.extrusions.get(i + 1).is_some_and(|e| e.width != 0.) {
                    points.push(project(extrusion.pos));
                }
            }
        }
    }
    print.validate_compacted_tower_clearance(convex_hull(points), &visits)
}

fn check_place(settings: &PrintSettings, data: &TowerData, shared_bed: &[Polygon]) -> Result<()> {
    let (angle, [x, y]) = place(settings);
    let mut footprint = data.footprint.clone();
    footprint.rotate(angle, Point::default());
    footprint.translate(Point::new(settings.scale.scale(x).round() as Coord, settings.scale.scale(y).round() as Coord));
    let footprint = vec![footprint];
    if !shared_bed.is_empty() && !diff(&footprint, shared_bed).is_empty() {
        let corners = |polygons: &[Polygon]| {
            let b = polygons.extents();
            [b.min, b.max].map(|p| {
                let [x, y] = [p.x, p.y].map(|v| format_g(settings.scale.unscaled(v), 6));
                format!("[{x},{y}]")
            })
        };
        let ([a, b], [c, d]) = (corners(&footprint), corners(shared_bed));
        return Err(Error::Logged {
            line: format!("wipe tower footprint {a}-{b} leaves printable {c}-{d}"),
            message: "Prime tower is partially outside the printable area, and it cannot be printed.\n".into(),
        });
    }
    let excluded = settings.full_config.get_bed_excluded_area();
    let polygon = |points: Vec<[i32; 2]>| {
        Polygon::new(points.into_iter().map(|p| Point::new(Coord::from(p[0]), Coord::from(p[1]))).collect())
    };
    let excluded: Vec<_> = excluded.into_iter().map(polygon).collect();
    if !intersection(&excluded, &footprint).is_empty() {
        return Err(fail("Prime tower is too close to an exclusion area, and collisions will be caused.\n"));
    }
    Ok(())
}

/// Whether the tower prints only the layers that change a filament, on top of each other.
pub(crate) fn skips_sparse_layers(c: &PrintConfig) -> bool {
    c.wipe_tower_no_sparse_layers && c.timelapse_type != TimelapseType::Smooth && !c.enable_wrapping_detection
}
/// Whether layers without a change of filament join into thicker ones.
pub(crate) fn combines_sparse_layers(c: &PrintConfig) -> bool {
    c.wipe_tower_sparse_layers_combination
        && !skips_sparse_layers(c)
        && c.timelapse_type != TimelapseType::Smooth
        && !c.enable_wrapping_detection
}
pub(crate) fn primes(c: &PrintConfig, kind: WipeTowerType) -> bool {
    kind == WipeTowerType::Type2 && c.single_extruder_multi_material_priming
}

/// A managed belt purge prism is a real model object. All participating objects
/// have to agree on the phase of its layer grid before tool ordering.
pub(crate) fn align_belt(print: &mut Print) -> Option<usize> {
    if !print.has_belt_purge_tower() {
        return None;
    }
    let prism = print.objects.iter().position(|o| o.config.belt_purge_tower_object && !o.layers.is_empty())?;
    let h = print.objects[prism].config.layer_height;
    if h <= EPSILON {
        return Some(prism);
    }
    let phase = |z: f64| z - (z / h).floor() * h;
    let mut top = f64::MIN;
    let mut reference = None;
    for o in print.objects.iter().filter(|o| !o.config.belt_purge_tower_object) {
        if let Some(l) = o.layers.last().filter(|l| l.print_z > top) {
            top = l.print_z;
            reference = Some(phase(o.layers[0].print_z));
        }
    }
    if let Some(reference) = reference {
        for o in print.objects.iter_mut().filter(|o| !o.layers.is_empty()) {
            let mut d = reference - phase(o.layers[0].print_z);
            if d > 0.5 * h {
                d -= h;
            } else if d <= -0.5 * h {
                d += h;
            }
            if d.abs() < EPSILON {
                continue;
            }
            for l in o.layers.iter_mut().chain(&mut o.belt_prologue) {
                l.print_z += d;
            }
            for l in o.support_layers.iter_mut() {
                l.print_z += d;
            }
            o.slicing.belt_floor_z_shift += d;
            o.belt_global_z += d;
        }
    }
    Some(prism)
}

pub(crate) fn belt_purge(print: &mut Print, order: &tools::ToolOrdering, prism: usize) -> Vec<WipingExtrusions> {
    let Some(first) = order.first else {
        return vec![];
    };
    let mut current = first;
    let mut changed = false;
    let mut last = -1f64;
    let top = print
        .objects
        .iter()
        .filter(|o| !o.config.belt_purge_tower_object)
        .flat_map(|o| [o.layers.last().map(|l| l.print_z), o.support_layers.last().map(|l| l.print_z)])
        .flatten()
        .fold(-1., f64::max);
    for layer in &order.layers {
        for &id in &layer.extruders {
            if id != current {
                changed = true;
                current = id;
                if top < 0. || layer.print_z <= top + EPSILON {
                    last = layer.print_z;
                }
            }
        }
    }
    if !changed {
        return vec![];
    }
    if last >= 0. {
        let layers = &mut print.objects[prism].layers;
        let keep = layers.partition_point(|l| l.print_z <= last + EPSILON);
        layers.truncate(keep);
    }
    let c = &print.settings.config;
    let count = c.filament_colour.len();
    current = first;
    let mut total = 0f32;
    let mut worst = (0f32, 0.);
    let mut wiping = vec![];
    for tools in &order.layers {
        let mut w = WipingExtrusions::default();
        let support = support_volumes(print, tools.print_z);
        let mut left = 0.;
        for &new in &tools.extruders {
            if new == current {
                continue;
            }
            let volume = if c.purge_in_prime_tower && c.single_extruder_multi_material {
                let i = current as usize * count + new as usize;
                c.flush_volumes_matrix.get(i).copied().unwrap_or_default() as f32
                    * *get_at(&c.flush_multiplier, 0) as f32
            } else {
                c.prime_volume as f32
            };
            left += w.mark(print, tools, &support, current, new, volume);
            current = new;
        }
        if let Some(layer) =
            print.objects[prism].layers.iter_mut().find(|l| (l.print_z - tools.print_z).abs() <= EPSILON)
        {
            w.retain_purge_fills(prism, layer);
        }
        w.ensure_order(print, tools);
        wiping.push(w);
        if left > 0. {
            total += left;
        }
        if left > worst.0 {
            worst = (left, tools.print_z);
        }
    }
    if total > 1. {
        print.objects[prism].warnings.push(format!("The belt purge tower cannot absorb the full purge volume: {} mm³ in total could not be purged (worst layer: {} mm³ at height {:.2}). The print may show color bleeding. Increase the belt purge tower width, or reduce flushing volumes.",total.ceil() as i32,worst.0.ceil() as i32,worst.1));
    }
    wiping
}
