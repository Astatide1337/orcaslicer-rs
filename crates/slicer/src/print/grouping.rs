//! Which nozzle every filament prints with: `ToolOrdering::get_recommended_filament_maps`.
use super::perimeters::polygons;
use super::{Error, Print, PrintObject, PrintSettings, Result};
use orca_config::enums::{ConfigEnum, ExtruderType, FilamentMapMode, NozzleVolumeType, PrimeVolumeMode, PrintSequence};
use orca_config::mixer::expand_mixed_filaments;
use orca_config::option::get_at;
use orca_config::static_config::PrintConfig;
use orca_config::variants::{
    FilamentVariantUse, convert_to_nvt_type, get_extruder_ams_count, get_extruder_nozzle_stats,
};
use orca_geometry::{BoundingBox, MultiPoint, Point, Polygon, diff, intersection};
use orca_toolorder::filament::{Set, max_group_size, remove_intersection, unprintable_limits, update_used};
use orca_toolorder::flow::Assignment;
use orca_toolorder::{
    filament::{Color, Filament, MachineFilament, Slot, filament_type, machine_filaments},
    grouping::{Budget, ChangeTimes, GroupResult, Grouping, Inventory, used_filaments},
};

/// An occupied AMS slot from the connected printer, scoped to a slice job.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct AmsSlot {
    pub color: String,
    pub material: String,
    pub tray: String,
    pub id: String,
    pub support: bool,
}

pub type AmsSlots = [Vec<AmsSlot>; 2];
use orca_toolorder::{FlushMatrix, Layers, Sequence, Status};
use std::collections::BTreeMap;

/// One nozzle that filaments can print with. An extruder may change between several.
#[derive(Clone, Debug, PartialEq)]
pub struct Nozzle {
    pub diameter: f64,
    pub volume: NozzleVolumeType,
    pub extruder: usize,
}
/// `LayeredNozzleGroupResult`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NozzleGroups {
    pub nozzles: Vec<Nozzle>,
    /// For each filament its place in `nozzles`.
    pub map: Vec<usize>,
    pub used: Vec<usize>,
    /// When filaments may move to other nozzles, the same for each layer. Layers without filaments have none.
    pub layers: Vec<Vec<usize>>,
    /// The filaments of each of these layers in order.
    pub sequences: Layers,
    /// Whether a filament that prints really has several nozzles.
    pub moves: bool,
}
impl NozzleGroups {
    fn layered(nozzles: Vec<Nozzle>, used: Vec<usize>, layers: Vec<Vec<usize>>, sequences: Layers) -> Self {
        let several = |f: &usize| {
            let mut own = layers.iter().filter_map(|l| l.get(*f));
            own.next().is_some_and(|first| own.any(|n| n != first))
        };
        let moves = used.iter().any(several);
        Self { nozzles, map: layers.first().cloned().unwrap_or_default(), used, layers, sequences, moves }
    }
    /// `build_sequential_group_result`: the plans of objects that print one after another. Between its layers a
    /// filament keeps the nozzle that it had last.
    pub fn stitched(c: &PrintConfig, mut layers: Vec<Vec<usize>>, sequences: Layers) -> Self {
        let mut last: BTreeMap<usize, usize> = BTreeMap::new();
        let mut first: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        for (i, (row, used)) in layers.iter_mut().zip(&sequences).enumerate() {
            for (f, nozzle) in row.iter_mut().enumerate() {
                if used.contains(&f) {
                    last.insert(f, *nozzle);
                    first.entry(f).or_insert((i, *nozzle));
                } else if let Some(last) = last.get(&f) {
                    *nozzle = *last;
                }
            }
        }
        for (i, row) in layers.iter_mut().enumerate() {
            for (f, nozzle) in row.iter_mut().enumerate() {
                if let Some((_, first)) = first.get(&f).filter(|(layer, _)| i < *layer) {
                    *nozzle = *first;
                }
            }
        }
        Self::layered(all_nozzles(c), used_filaments(&sequences), layers, sequences)
    }
    /// The nozzles of all filaments on a layer.
    pub fn row(&self, layer: usize) -> &[usize] {
        self.layers.get(layer).unwrap_or(&self.map)
    }
    /// With the nozzles of one layer, for all layers.
    pub fn on_layer(&self, layer: usize) -> Self {
        Self {
            nozzles: self.nozzles.clone(),
            map: self.row(layer).to_vec(),
            used: self.used.clone(),
            ..Self::default()
        }
    }
    /// All nozzles of a filament.
    pub fn all_of(&self, filament: usize) -> Set {
        let rows = if self.moves { &self.layers[..] } else { std::slice::from_ref(&self.map) };
        rows.iter().filter_map(|l| l.get(filament)).copied().filter(|n| *n < self.nozzles.len()).collect()
    }
    /// The nozzle that a filament prints with first.
    pub fn first_of(&self, filament: usize) -> Option<usize> {
        if !self.moves {
            return self.map.get(filament).copied();
        }
        let prints = |(_, s): &(&Vec<usize>, &Vec<usize>)| s.contains(&filament);
        self.layers.iter().zip(&self.sequences).filter(prints).find_map(|(l, _)| l.get(filament).copied())
    }
    pub fn nozzle(&self, filament: usize) -> Option<&Nozzle> {
        self.nozzles.get(*self.map.get(filament)?)
    }
    fn each(&self, value: impl Fn(&Nozzle) -> i32) -> Vec<i32> {
        self.map.iter().map(|&n| self.nozzles.get(n).map_or(-1, &value)).collect()
    }
    /// `collect_filament_variant_uses`.
    fn variants(&self, c: &PrintConfig) -> BTreeMap<usize, Vec<FilamentVariantUse>> {
        let uses = |f: usize| {
            // The same kind of nozzle in two extruders counts once.
            let mut own = BTreeMap::new();
            for nozzle in self.all_of(f).into_iter().filter_map(|n| self.nozzles.get(n)) {
                if let Some(drive) = c.extruder_type.get(nozzle.extruder) {
                    own.entry((*drive, nozzle.volume as i32)).or_insert(nozzle.extruder);
                }
            }
            let variant = |((drive, volume), extruder_id)| {
                Some(FilamentVariantUse {
                    extruder_id,
                    drive: ExtruderType::from_i32(drive)?,
                    volume: NozzleVolumeType::from_i32(volume)?,
                })
            };
            (f, own.into_iter().filter_map(variant).collect::<Vec<_>>())
        };
        // The original counts the filaments by their types.
        (0..c.filament_type.len()).map(uses).filter(|(_, own)| !own.is_empty()).collect()
    }
    /// The extruder of each filament, counted from 1. Those that nothing uses keep what the settings say.
    pub fn extruders_of_used(&self, map: &[i32]) -> Vec<i32> {
        let map = if map.len() == self.map.len() { map.to_vec() } else { vec![1; self.map.len()] };
        update_used(&map, &self.extruders(), &self.used)
    }
    /// Counted from 1.
    pub fn extruders(&self) -> Vec<i32> {
        self.each(|n| n.extruder as i32 + 1)
    }
    pub fn volumes(&self) -> Vec<i32> {
        self.each(|n| n.volume as i32)
    }
    pub fn nozzle_map(&self) -> Vec<i32> {
        self.map.iter().map(|&n| n as i32).collect()
    }
}

/// `format_diameter_to_str`: printers know nozzles of these sizes only.
fn known_diameter(diameter: f64) -> f64 {
    let known = [0.2, 0.4, 0.6, 0.8f64];
    known.into_iter().min_by(|a, b| (a - diameter).abs().total_cmp(&(b - diameter).abs())).unwrap_or(diameter)
}
fn volume_type(c: &PrintConfig, extruder: usize) -> NozzleVolumeType {
    let volume = c.nozzle_volume_type.get(extruder).and_then(|v| NozzleVolumeType::from_i32(*v));
    volume.unwrap_or(NozzleVolumeType::Standard)
}
/// One nozzle for each extruder.
fn plain_nozzles(c: &PrintConfig) -> Vec<Nozzle> {
    let nozzle = |(extruder, d): (usize, &f64)| Nozzle {
        diameter: known_diameter(*d),
        volume: volume_type(c, extruder),
        extruder,
    };
    c.nozzle_diameter.iter().enumerate().map(nozzle).collect()
}
fn repeat(diameter: f64, volume: NozzleVolumeType, extruder: usize, count: i32) -> impl Iterator<Item = Nozzle> {
    std::iter::repeat_n(Nozzle { diameter, volume, extruder }, count.max(0) as usize)
}
/// No printer has more nozzles. Settings without a number say so with the largest one.
const MOST_NOZZLES: i32 = 1000;
/// Every nozzle that the printer has, also those in its rack. None if their number makes no sense.
fn all_nozzles(c: &PrintConfig) -> Vec<Nozzle> {
    let stats = get_extruder_nozzle_stats(&c.extruder_nozzle_stats);
    let mut out = vec![];
    for (e, d) in c.nozzle_diameter.iter().enumerate() {
        let (d, volume) = (known_diameter(*d), volume_type(c, e));
        let own = stats.get(e).filter(|s| !s.is_empty());
        let counts = own.map_or(c.extruder_max_nozzle_count.get(e).copied().unwrap_or(1), |own| {
            own.values().copied().max().unwrap_or(0)
        });
        if counts > MOST_NOZZLES {
            return vec![];
        }
        match own {
            None => out.extend(repeat(d, volume, e, counts)),
            Some(own) if volume == NozzleVolumeType::Hybrid => {
                own.iter().for_each(|(v, count)| out.extend(repeat(d, *v, e, *count)));
            }
            Some(own) => out.extend(repeat(d, volume, e, own.get(&volume).copied().unwrap_or(0))),
        }
    }
    out
}

/// The filaments of a layer in the order that the settings give, counted from 1.
pub(super) fn custom_order(c: &PrintConfig, layer: usize) -> Option<Vec<usize>> {
    let sequence = &c.other_layers_print_sequence;
    let count = c.other_layers_print_sequence_nums.max(0) as usize;
    let size = if count != 0 && sequence.len().is_multiple_of(count) { sequence.len() / count } else { 0 };
    let has = |v: &&[i32]| (v[0]..=v[1]).contains(&(layer as i32 + 1));
    let range = sequence.chunks_exact(size.max(1)).rev().filter(|_| size >= 3).find(has)?;
    Some(range[2..].iter().map(|f| *f as usize).collect())
}

/// How much each change of filament flushes, for each extruder.
pub(super) fn flush_matrices(c: &PrintConfig, flushes: bool) -> Result<Vec<FlushMatrix>> {
    let (n, count) = (c.filament_colour.len(), c.nozzle_diameter.len());
    if count == 0 || n == 0 || (flushes && c.flush_volumes_matrix.len() / count < n * n) {
        return Err(Error::Slicing("Invalid tool or flush matrix dimensions".into()));
    }
    let fast = c.prime_volume_mode == PrimeVolumeMode::Fast;
    let multipliers = if fast { &c.flush_multiplier_fast } else { &c.flush_multiplier };
    let matrix = |extruder: usize| {
        let multiplier = multipliers.get(extruder).copied().unwrap_or(1.);
        let base = extruder * (c.flush_volumes_matrix.len() / count);
        let volume = |i: usize| if flushes { c.flush_volumes_matrix[base + i] } else { c.prime_volume };
        let cell = |i: usize| (f64::from(volume(i) as f32) * multiplier) as f32;
        (0..n).map(|from| (0..n).map(|to| cell(from * n + to)).collect()).collect()
    };
    Ok((0..count).map(matrix).collect())
}

fn extents(polygons: &[Polygon]) -> BoundingBox {
    BoundingBox::from_points(&polygons.iter().flat_map(|p| p.points.iter().copied()).collect::<Vec<_>>(), false)
}

/// `PrintObject::detect_extruder_geometric_unprintables`: filaments with extrusions that an extruder cannot reach.
fn out_of_reach(print: &Print, o: &PrintObject, out: &mut [Set]) {
    let settings = &print.settings;
    let (c, scale) = (&settings.config, settings.scale);
    let used = print.printing_filaments(o);
    for (set, regions) in out.iter_mut().zip(settings.full_config.get_bed_excluded_regions_by_extruder()) {
        if print.intersects_exclusions(o, &regions) {
            set.extend(used.iter().map(|&f| f as usize));
        }
    }
    // The parallel printable-area pass uses a separate set, then merges it.
    let mut area_hits = vec![Set::new(); out.len()];
    let area = |points: &[[f64; 2]]| Polygon::new(points.iter().map(|p| Point::new_scale(scale, p[0], p[1])).collect());
    let bed = vec![area(&c.printable_area)];
    let place = o.instances.first().map_or(Point::default(), |i| i.shift);
    let origin = Point::new(scale.scaled(settings.origin[0]), scale.scaled(settings.origin[1]));
    let mut forbidden = vec![];
    for own in &c.extruder_printable_area {
        let mut outside = diff(&bed, &vec![area(own)]);
        outside.iter_mut().for_each(|p| p.translate(origin - place));
        let bounds = extents(&outside);
        forbidden.push((outside, bounds));
    }
    let hits = |shape: &[Polygon], (outside, bounds): &(Vec<Polygon>, BoundingBox)| {
        !shape.is_empty()
            && !outside.is_empty()
            && extents(shape).overlap(*bounds)
            && !intersection(shape, outside).is_empty()
    };
    for layer in o.layers.iter() {
        for (index, region) in layer.regions.iter().enumerate() {
            let r = &o.regions.all[index].config;
            let ids =
                |list: &[i32]| -> Vec<usize> { list.iter().filter(|f| **f > 0).map(|f| *f as usize - 1).collect() };
            let infill = ids(&[
                r.internal_solid_filament_id,
                r.top_surface_filament_id,
                r.bottom_surface_filament_id,
                r.sparse_infill_filament_id,
            ]);
            let walls = ids(&[r.outer_wall_filament_id, r.inner_wall_filament_id]);
            let (has_infill, has_walls) = (!region.fills.entities.is_empty(), !region.perimeters.entities.is_empty());
            for (extruder, set) in out.iter_mut().enumerate() {
                if c.extruder_printable_height.get(extruder).is_some_and(|h| layer.print_z > *h) {
                    set.extend(infill.iter().filter(|_| has_infill));
                    set.extend(walls.iter().filter(|_| has_walls));
                }
            }
            for (extruder, area) in forbidden.iter().enumerate().take(out.len()) {
                let set = &mut area_hits[extruder];
                let mut bad = has_infill && infill.iter().any(|f| set.contains(f));
                if has_infill
                    && !infill.iter().all(|f| set.contains(f))
                    && hits(&polygons(&region.fill_expolygons), area)
                {
                    set.extend(&infill);
                    bad = true;
                }
                if has_walls && !walls.iter().all(|f| set.contains(f)) {
                    let shape =
                        || orca_geometry::diff_ex(&polygons(&region.raw_slices), &polygons(&region.fill_expolygons));
                    if bad || hits(&polygons(&shape()), area) {
                        set.extend(&walls);
                    }
                }
            }
        }
    }
    for (set, hits) in out.iter_mut().zip(area_hits) {
        set.extend(hits);
    }
}

/// What decides where filaments go, apart from the order in which they print.
pub struct Rules<'a> {
    c: &'a PrintConfig,
    pub bambu: bool,
    /// The assignment is already in the settings.
    fixed: bool,
    /// Filaments that cannot print everywhere they have to, for each extruder.
    geometric: Vec<Set>,
    support_only: Vec<bool>,
    /// Kinds of nozzles that a filament does not go through.
    volumes: Vec<Set>,
    switcher: bool,
    ams_slots: Option<&'a AmsSlots>,
    /// `is_dynamic_group_reorder`: filaments may move to other nozzles from one layer to the next.
    pub moves: bool,
}
impl<'a> Rules<'a> {
    /// Without a print: every filament can go to every nozzle.
    pub fn of_config(c: &'a PrintConfig, bambu: bool) -> Self {
        let n = c.filament_colour.len();
        Self {
            c,
            bambu,
            fixed: false,
            geometric: vec![],
            support_only: vec![false; n],
            volumes: vec![Set::new(); n],
            switcher: false,
            ams_slots: None,
            moves: false,
        }
    }
    pub fn of(print: &'a Print) -> Result<Self> {
        let mut rules = Self::before_objects(print)?;
        rules.fixed = rules.c.print_sequence == PrintSequence::ByObject && print.objects.len() > 1;
        Ok(rules)
    }
    /// Those for all objects together, when they print one after another.
    pub fn before_objects(print: &'a Print) -> Result<Self> {
        let settings = &print.settings;
        let mut rules = Self::of_config(&settings.config, settings.is_bbl_printer);
        rules.ams_slots = settings.ams_slots.as_ref();
        let c = rules.c;
        let mixed = |f: &u32| c.filament_is_mixed.get(*f as usize).is_some_and(|v| *v != 0);
        rules.moves = settings.full_config.bool("enable_filament_dynamic_map") == Some(true)
            && c.filament_map_mode == FilamentMapMode::AutoForFlush
            && c.nozzle_diameter.len() > 1
            && !print.filaments(false).iter().any(mixed);
        if !rules.groups() && !rules.moves {
            return Ok(rules);
        }
        rules.switcher = settings.full_config.bool("has_filament_switcher") == Some(true);
        let expand = |ids: &[u32]| expand_mixed_filaments(ids, &c.filament_is_mixed, &c.filament_mixed_components);
        rules.geometric = vec![Set::new(); c.nozzle_diameter.len()];
        if c.nozzle_diameter.len() > 1 {
            for o in &print.objects {
                out_of_reach(print, o, &mut rules.geometric);
            }
            for set in &mut rules.geometric {
                let ids: Vec<u32> = set.iter().map(|f| *f as u32).collect();
                *set = expand(&ids).into_iter().map(|f| f as usize).collect();
            }
        }
        let (mut model, mut support) = (Set::new(), Set::new());
        for o in &print.objects {
            let own = o.object_filaments(c.filament_diameter.len(), print.has_brim());
            model.extend(expand(&own).into_iter().map(|f| f as usize));
            let own = [o.config.support_filament, o.config.support_interface_filament];
            let own: Vec<u32> = own.iter().filter(|f| **f > 0).map(|f| *f as u32 - 1).collect();
            support.extend(expand(&own).into_iter().map(|f| f as usize));
        }
        rules.support_only =
            (0..c.filament_colour.len()).map(|f| support.contains(&f) && !model.contains(&f)).collect();
        rules.volumes = unprintable_volumes(settings);
        Ok(rules)
    }
    fn several(&self) -> bool {
        self.c.extruder_max_nozzle_count.iter().any(|n| *n > 1)
    }
    /// Whether filaments are free to go to different nozzles.
    fn groups(&self) -> bool {
        self.several() || self.bambu && self.c.nozzle_diameter.len() > 1
    }

    /// The nozzles as the settings assign them.
    fn configured(&self, used: Vec<usize>) -> Option<NozzleGroups> {
        let c = self.c;
        let map: Vec<usize> = c.filament_map.iter().map(|m| (m - 1).max(0) as usize).collect();
        Some(NozzleGroups { nozzles: plain_nozzles(c), map, used, ..Default::default() })
    }
    /// The nozzle of every filament comes from the settings, which number the nozzles in their own way.
    fn chosen(&self, used: Vec<usize>) -> Option<NozzleGroups> {
        let c = self.c;
        let n = c.filament_colour.len();
        if c.filament_volume_map.len() != n || c.filament_nozzle_map.len() != n {
            return None;
        }
        let diameter = known_diameter(c.nozzle_diameter.first().copied().unwrap_or(0.4));
        let mut nozzles = vec![];
        let all = get_extruder_nozzle_stats(&c.extruder_nozzle_stats);
        if all.iter().flat_map(|stats| stats.values()).any(|count| *count > MOST_NOZZLES) {
            return None;
        }
        for (extruder, stats) in all.iter().enumerate() {
            stats.iter().for_each(|(v, count)| nozzles.extend(repeat(diameter, *v, extruder, *count)));
        }
        let mut names = std::collections::BTreeMap::new();
        let mut map = vec![0; n];
        for &f in &used {
            let name = c.filament_nozzle_map[f];
            if !names.contains_key(&name) {
                let fits = |(i, nozzle): &(usize, &Nozzle)| {
                    !names.values().any(|taken| taken == i)
                        && nozzle.extruder as i32 == c.filament_map[f] - 1
                        && nozzle.volume as i32 == c.filament_volume_map[f]
                };
                let at = nozzles.iter().enumerate().find(fits)?.0;
                names.insert(name, at);
            }
            map[f] = names[&name];
        }
        Some(NozzleGroups { nozzles, map, used, ..Default::default() })
    }

    pub fn group(&self, layers: &Layers, mode: FilamentMapMode) -> Result<NozzleGroups> {
        let c = self.c;
        let (n, extruders) = (c.filament_colour.len(), c.nozzle_diameter.len());
        let used = used_filaments(layers);
        let several = self.several();
        let failed = || Error::Slicing("Failed to build nozzle group result from filament nozzle map!".into());
        if self.fixed {
            let chosen = if several { self.chosen(used.clone()) } else { None };
            return chosen.or_else(|| self.configured(used)).ok_or_else(failed);
        }
        match mode {
            FilamentMapMode::Manual if !several => return self.configured(used).ok_or_else(failed),
            FilamentMapMode::NozzleManual => return self.chosen(used).ok_or_else(failed),
            _ => {}
        }
        let master = (c.master_extruder_id - 1).max(0) as usize;
        let mut map = vec![master; n];
        if extruders > 1 && !self.bambu {
            // Every filament has an extruder of its own.
            (0..n.min(extruders)).for_each(|f| map[f] = f);
        } else if extruders > 1 || several {
            let physical = self.physical(&used);
            return self.free(layers, mode, used, master, &physical, &Status::default());
        }
        Ok(NozzleGroups { nozzles: plain_nozzles(c), map, used, ..Default::default() })
    }

    fn physical(&self, used: &[usize]) -> Vec<Set> {
        let extruders = self.c.nozzle_diameter.len();
        let mut out = vec![Set::new(); extruders];
        if extruders > 1 {
            for &f in used {
                let status = *get_at(&self.c.filament_printable, f);
                if let Some(e) = (0..extruders.min(32)).find(|e| status >> e & 1 == 0) {
                    out[e].insert(f);
                }
            }
        }
        out
    }

    /// Filaments that cannot go to each of the two extruders.
    fn forbidden(&self, physical: &[Set], used: &[usize], nozzles: &[Nozzle]) -> [Set; 2] {
        let (_, mut forbidden) = unprintable_limits(physical, &self.geometric);
        if !self.several() {
            for nozzle in nozzles {
                // ToolOrdering.cpp bounds the volume exclusions by the two
                // left/right limits even when the nozzle list is longer.
                let Some(limit) = forbidden.get_mut(nozzle.extruder) else { continue };
                limit.extend(used.iter().filter(|f| self.volumes[**f].contains(&(nozzle.volume as usize))));
            }
            let [a, b] = &mut forbidden;
            let both: Set = used.iter().copied().filter(|f| a.contains(f) && b.contains(f)).collect();
            [a, b].into_iter().for_each(|set| set.retain(|f| !both.contains(f)));
        }
        forbidden
    }

    /// `plan_filament_mapping_and_order_by_combo_ranges`: groups the filaments anew whenever other ones print, with
    /// what the nozzles hold by then. `custom` has the orders that the settings give, counted from 1.
    pub(super) fn plan(&self, layers: &Layers, custom: &Layers, status: &mut Status) -> Result<NozzleGroups> {
        let c = self.c;

        let master = (c.master_extruder_id - 1).max(0) as usize;
        let used = used_filaments(layers);
        let physical = self.physical(&used);
        let nozzles = all_nozzles(c);
        // The original uses such a number as it is and reads beyond its lists.
        if nozzles.is_empty() || master >= nozzles.len() {
            return Err(Error::Slicing("No valid nozzle found. Please check nozzle count.".into()));
        }
        let forbidden = self.forbidden(&physical, &used, &nozzles);
        let heads: Vec<usize> = nozzles.iter().map(|n| n.extruder).collect();
        let matrices = flush_matrices(c, true)?;
        let sets: Vec<Set> = layers.iter().map(|l| l.iter().copied().collect()).collect();
        let mut held = vec![None; c.filament_colour.len()];
        let mut first = held.clone();
        let mut rows = vec![vec![]; layers.len()];
        let mut sequences = vec![vec![]; layers.len()];
        let mut start = 0;
        while start < layers.len() {
            let end = (start..layers.len()).find(|i| sets[*i] != sets[start]).unwrap_or(layers.len());
            let range = start..end;
            start = end;
            if sets[range.start].is_empty() {
                continue;
            }
            let own = layers[range.clone()].to_vec();
            let before = Status {
                loaded: status.loaded.clone(),
                // The original goes through its hash map from the last nozzle to the first, which remains.
                nozzle: status.begun.iter().rev().map(|n| (heads[*n], *n)).collect(),
                ..Default::default()
            };
            let ids: Vec<usize> = sets[range.start].iter().copied().collect();
            let mut map = if self.groups() {
                self.free(&own, FilamentMapMode::AutoForFlush, ids.clone(), master, &physical, &before)?.map
            } else {
                // Other printers have a filament for each extruder.
                (0..c.filament_colour.len()).map(|f| if f < nozzles.len() { f } else { master }).collect()
            };
            self.keep_nozzles(&mut map, &ids, &nozzles, &forbidden, &matrices, status);
            let pairs: Vec<_> = own[0].iter().map(|f| (*f, map[*f])).collect();
            let sequence = Sequence { layers: &own, custom: &custom[range.clone()], matrices: &matrices, status };
            let (_, ordered) = sequence.multi_nozzle(&pairs, &heads);
            for &f in ordered.last().into_iter().flatten() {
                let nozzle = map[f];
                held[f] = Some(nozzle);
                first[f] = first[f].or(held[f]);
                if status.loaded.insert(nozzle, f).is_none() {
                    status.begun.push(nozzle);
                }
                status.nozzle.insert(heads[nozzle], nozzle);
                status.extruder = Some(heads[nozzle]);
            }
            for (layer, order) in range.zip(ordered) {
                rows[layer].clone_from(&held);
                sequences[layer] = order;
            }
        }
        let fill = |row: Vec<Option<usize>>| -> Vec<usize> {
            row.into_iter().enumerate().map(|(f, n)| n.or(first[f]).unwrap_or(0)).collect()
        };
        Ok(NozzleGroups::layered(nozzles, used, rows.into_iter().map(fill).collect(), sequences))
    }

    /// `refine_groups_by_Nozzle_State`: swaps nozzles of the same extruder where that flushes less.
    fn keep_nozzles(
        &self,
        map: &mut [usize],
        used: &[usize],
        nozzles: &[Nozzle],
        forbidden: &[Set; 2],
        matrices: &[FlushMatrix],
        status: &Status,
    ) {
        let own = |n: usize| used.iter().copied().filter(|f| map[*f] == n).collect::<Vec<_>>();
        let mut target: Vec<usize> = (0..nozzles.len()).collect();
        for extruder in 0..2 {
            let list: Vec<usize> = (0..nozzles.len()).filter(|n| nozzles[*n].extruder == extruder).collect();
            let mut exclusions = std::collections::BTreeMap::new();
            let mut costs = vec![vec![f32::MAX; list.len()]; list.len()];
            for (i, &from) in list.iter().enumerate() {
                let filaments = own(from);
                let fits = |to: &usize| {
                    filaments.iter().all(|f| {
                        !forbidden[extruder].contains(f) && !self.volumes[*f].contains(&(nozzles[*to].volume as usize))
                    })
                };
                exclusions.insert(i, (0..list.len()).filter(|j| !fits(&list[*j])).collect::<Vec<_>>());
                for (j, &to) in list.iter().enumerate().filter(|(_, to)| fits(to)) {
                    costs[i][j] = match status.loaded.get(&to) {
                        Some(held) if filaments.contains(held) => -1.,
                        Some(&held) if !filaments.is_empty() => {
                            let volumes = filaments.iter().map(|f| matrices[extruder][*f][held]);
                            volumes.fold(0., |sum: f32, v| sum + v) / filaments.len() as f32
                        }
                        _ => 0.,
                    };
                }
            }
            let places: Vec<i32> = (0..list.len() as i32).collect();
            let matched =
                Assignment { left: &places, right: &places, exclusions, ..Default::default() }.solve(Some(&costs));
            for (i, to) in matched.into_iter().enumerate() {
                if let Some(to) = usize::try_from(to).ok().and_then(|to| list.get(to)) {
                    target[list[i]] = *to;
                }
            }
        }
        for &f in used {
            map[f] = target[map[f]];
        }
    }

    fn free(
        &self,
        layers: &Layers,
        mode: FilamentMapMode,
        used: Vec<usize>,
        master: usize,
        physical: &[Set],
        status: &Status,
    ) -> Result<NozzleGroups> {
        let c = self.c;
        let n = c.filament_colour.len();
        let several = self.several();

        let nozzles = all_nozzles(c);
        if nozzles.is_empty() {
            return Err(Error::Slicing("No valid nozzle found. Please check nozzle count.".into()));
        }
        let forbidden = self.forbidden(physical, &used, &nozzles);
        let changers = get_extruder_ams_count(&c.extruder_ams_count).unwrap_or_default();
        let mut capacity = max_group_size(&changers, false).map(|x| x as usize);
        if self.switcher {
            capacity = capacity.map(|size| size.max(n));
        }
        let hybrid = NozzleVolumeType::Hybrid as usize;
        let expected: Vec<usize> = if mode == FilamentMapMode::Manual && c.filament_volume_map.len() == n {
            c.filament_volume_map.iter().map(|v| *v as usize).collect()
        } else {
            vec![hybrid; n]
        };
        let heads: Vec<usize> = nozzles.iter().map(|n| n.extruder).collect();
        let kinds: Vec<usize> = nozzles.iter().map(|n| n.volume as usize).collect();
        let bowden = |e: usize| c.extruder_type.get(e) == Some(&(ExtruderType::Bowden as i32));
        let prefer_support: Vec<_> = (0..c.nozzle_diameter.len()).map(bowden).collect();
        let (load, unload) = (c.machine_load_filament_time, c.machine_unload_filament_time);
        let matrices = flush_matrices(c, true)?;
        let custom: Layers = (0..layers.len()).map(|i| custom_order(c, i).unwrap_or_default()).collect();
        let grouping = Grouping {
            sequence: Sequence { layers, custom: if several { &[] } else { &custom }, matrices: &matrices, status },
            extruders: &heads,
            volumes: &kinds,
            expected: &expected,
            forbidden_extruders: &forbidden,
            forbidden_volumes: &self.volumes,
            support_only: &self.support_only,
            prefer_support: &prefer_support,
            capacity: &capacity,
            master,
            best_fit: false,
            gap: 0.01,
            times: ChangeTimes {
                standard_load: load as f32,
                standard_unload: unload as f32,
                selector_load: (load / 2.) as f32,
                selector_unload: (unload / 2.) as f32,
                preload: vec![],
            },
            print_times: &[],
            timed: false,
        };
        let is_tpu = |f: &usize| get_at(&c.filament_type, *f) == "TPU";
        let map = if several && mode == FilamentMapMode::Manual {
            let mut forbidden = forbidden.clone();
            for &f in &used {
                let other = 1 - (c.filament_map[f] - 1).clamp(0, 1) as usize;
                forbidden[other].insert(f);
            }
            let capacity = [i32::MAX as usize; 2];
            let grouping = Grouping { forbidden_extruders: &forbidden, capacity: &capacity, ..grouping };
            let map = grouping.solve(Budget::default()).map;
            if used.iter().any(|f| nozzles[map[*f]].extruder as i32 != c.filament_map[*f] - 1) {
                return Err(Error::Slicing("Group error in manual mode. Please check nozzle count or regroup.".into()));
            }
            map
        } else if !several && master < 2 && used.iter().any(is_tpu) {
            (0..n).map(|f| if used.contains(&f) && is_tpu(&f) { master } else { 1 - master }).collect()
        } else if mode == FilamentMapMode::AutoForMatch && (several || self.ams_slots.is_some()) {
            let (model, machine) = self.ams_inventory();
            let inventory =
                Inventory { switcher: self.switcher, model: &model, ids: &c.filament_ids, machine: &machine };
            let matched = grouping
                .match_slots(&inventory)
                .ok_or_else(|| Error::Slicing("Empty ams filament in For-Match mode.".into()))?;
            if several {
                let mut forbidden = forbidden.clone();
                for &f in &used {
                    forbidden[1 - matched[f]].insert(f);
                }
                let capacity = [i32::MAX as usize; 2];
                Grouping { forbidden_extruders: &forbidden, capacity: &capacity, ..grouping }
                    .solve(Budget::default())
                    .map
            } else {
                matched
            }
        } else {
            let result = grouping.solve(Budget::default());
            let (model, machine) = self.ams_inventory();
            let inventory =
                Inventory { switcher: self.switcher, model: &model, ids: &c.filament_ids, machine: &machine };
            let best = grouping.select_for_ams(&result, &inventory, 20.).to_vec();
            if mode == FilamentMapMode::AutoForMatch {
                best
            } else {
                // The master extruder is preferred unless the other way fits the loaded filaments better.
                let map = self.prefer_master(&grouping, &used, best.clone());
                let both = GroupResult { map, alternatives: vec![best], ..result };
                grouping.select_for_ams(&both, &inventory, 20.).to_vec()
            }
        };
        let nozzles = if several { nozzles } else { plain_nozzles(c) };
        Ok(NozzleGroups { nozzles, map, used, ..Default::default() })
    }

    fn ams_inventory(&self) -> (Vec<Filament>, [Vec<MachineFilament>; 2]) {
        let c = self.c;
        let model: Vec<_> = (0..c.filament_colour.len())
            .map(|i| Filament {
                color: Color::parse(&c.filament_colour[i]),
                material: filament_type(get_at(&c.filament_type, i).as_str()).into(),
                support: *get_at(&c.filament_is_support, i) != 0,
            })
            .collect();
        let slots: Vec<Vec<_>> = self
            .ams_slots
            .into_iter()
            .flatten()
            .map(|slots| {
                slots
                    .iter()
                    .map(|slot| Slot {
                        color: &slot.color,
                        material: &slot.material,
                        tray: &slot.tray,
                        id: &slot.id,
                        support: slot.support,
                    })
                    .collect()
            })
            .collect();
        (model, machine_filaments(&slots, false))
    }

    /// Swaps the extruders when the master has fewer filaments than the other one.
    fn prefer_master(&self, g: &Grouping<'_>, used: &[usize], mut map: Vec<usize>) -> Vec<usize> {
        let master = g.master;
        if master > 1 || !(0..2).all(|e| g.extruders.contains(&e)) || g.extruders.iter().any(|e| *e > 1) {
            return map;
        }
        let of = |extruder: usize| -> Vec<usize> {
            used.iter().copied().filter(|f| g.extruders[map[*f]] == extruder).collect()
        };
        let groups = [of(0), of(1)];
        let other = 1 - master;
        let [own, rest] = [groups[master].len(), groups[other].len()];
        let holds_support =
            |e: usize| g.prefer_support.get(e) == Some(&true) && groups[e].iter().any(|f| g.support_only[*f]);
        let (mut a, mut b) = (g.forbidden_extruders[0].clone(), g.forbidden_extruders[1].clone());
        remove_intersection(&mut a, &mut b);
        let forbidden = [a, b];
        let fits = groups[other].iter().all(|f| !forbidden[master].contains(f))
            && groups[master].iter().all(|f| !forbidden[other].contains(f));
        let sizes = g.capacity;
        let overfills = sizes[other] >= rest && sizes[master] >= own && (sizes[other] < own || sizes[master] < rest);
        if rest <= own || holds_support(0) || holds_support(1) || !fits || overfills {
            return map;
        }
        for (group, target) in [(&groups[other], master), (&groups[master], other)] {
            let nozzles = (0..g.extruders.len()).filter(|n| g.extruders[*n] == target);
            for (f, nozzle) in group.iter().zip(nozzles.collect::<Vec<_>>().into_iter().cycle()) {
                map[*f] = nozzle;
            }
        }
        map
    }

    /// `check_filament_printable_after_group`, for the extruders counted from 1.
    pub(super) fn check(&self, used: &[usize], map: &[i32]) -> Result<()> {
        for &f in used.iter().filter(|_| self.bambu) {
            let extruder = map[f] - 1;
            if !(0..32).contains(&extruder) || *get_at(&self.c.filament_printable, f) >> extruder & 1 == 0 {
                let (name, side) = (get_at(&self.c.filament_type, f), if extruder == 0 { "left" } else { "right" });
                return Err(Error::Slicing(format!("Grouping error: {name} cannot be placed in the {side} nozzle")));
            }
        }
        Ok(())
    }
}

/// `Print::get_filament_unprintable_flow`: the kinds of nozzles of the printer that a filament has no settings for.
fn unprintable_volumes(settings: &PrintSettings) -> Vec<Set> {
    let c = &settings.config;
    let mut out = vec![Set::new(); c.filament_colour.len()];
    let original = &settings.original_full_config;
    let Some(names) = original.strings("filament_extruder_variant") else { return out };
    let ids = original.ints("filament_self_index");
    let kinds = |names: &[String]| -> Vec<NozzleVolumeType> { names.iter().map(|n| convert_to_nvt_type(n)).collect() };
    let printer = kinds(&c.printer_extruder_variant);
    let own = kinds(names);
    for (f, out) in out.iter_mut().enumerate() {
        let known = |i: usize| ids.map_or(1, |ids| ids.get(i).copied().unwrap_or(1)) == f as i32 + 1;
        let own: Vec<_> = own.iter().enumerate().filter(|(i, _)| known(*i)).map(|(_, v)| *v).collect();
        let own: Vec<_> = own.into_iter().filter(|v| *v != NozzleVolumeType::Hybrid).collect();
        if !own.is_empty() {
            let missing = printer.iter().filter(|v| **v != NozzleVolumeType::Hybrid && !own.contains(v));
            out.extend(missing.map(|v| *v as usize));
        }
    }
    out
}

impl PrintSettings {
    /// Writes down where the filaments go, so that everything after it uses the settings for their nozzles.
    pub fn assign_nozzles(&mut self, groups: NozzleGroups) -> Result<()> {
        if groups.moves {
            self.update_filament_variants(groups.extruders(), &groups.variants(&self.config))?;
            self.nozzle_groups = Some(groups);
            return Ok(());
        }
        let sized = |map: &[i32], default| {
            if map.len() == groups.map.len() { map.to_vec() } else { vec![default; groups.map.len()] }
        };
        let c = &self.config;
        let extruders = groups.extruders_of_used(&c.filament_map);
        let volumes = update_used(&sized(&c.filament_volume_map, 0), &groups.volumes(), &groups.used);
        self.update_filament_maps(extruders, volumes, groups.nozzle_map())?;
        self.nozzle_groups = Some(groups);
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn matches_the_connected_ams_colors() -> Result<()> {
    let c = PrintConfig {
        nozzle_diameter: vec![0.4, 0.4],
        filament_colour: vec!["#FF0000".into(), "#00FF00".into()],
        filament_type: vec!["PLA".into(), "PLA".into()],
        filament_printable: vec![3, 3],
        ..PrintConfig::default()
    };
    let slot = |color: &str| AmsSlot {
        color: color.into(),
        material: "PLA".into(),
        tray: "A1".into(),
        id: String::new(),
        support: false,
    };
    let inventory = [vec![slot("#00FF00")], vec![slot("#FF0000")]];
    let mut rules = Rules::of_config(&c, true);
    rules.ams_slots = Some(&inventory);
    assert_eq!(rules.group(&vec![vec![0, 1]], FilamentMapMode::AutoForMatch)?.extruders(), [2, 1]);
    Ok(())
}
