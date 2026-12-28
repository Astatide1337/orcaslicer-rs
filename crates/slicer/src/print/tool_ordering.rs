//! Layer and tool scheduling, from OrcaSlicer GCode/ToolOrdering.cpp.
use super::{Print, PrintConfig, PrintObject, PrintRegionConfig};
use orca_config::enums::{TimelapseType, ToolChangeOrderingType};
use orca_geometry::EPSILON;
use orca_model::custom_gcode::{Info, Mode, Type};
use orca_toolpath::{ExtrusionEntity, ExtrusionEntityCollection, ExtrusionRole};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug, Clone)]
pub struct LayerTools {
    pub print_z: f64,
    pub has_object: bool,
    pub has_support: bool,
    pub extruders: Vec<u32>,
    pub extruder_override: u32,
    pub has_skirt: bool,
    pub has_wipe_tower: bool,
    pub wipe_tower_partitions: usize,
    pub wipe_tower_layer_height: f64,
    pub wipe_tower_print_z: f64,
    pub wipe_tower_layer_ends: bool,
    /// Index into the model's custom G-code list.
    pub custom_gcode: Option<usize>,
    pub resolution: BTreeMap<u32, u32>,
    pub groups: Vec<MixedGroup>,
}
impl LayerTools {
    pub fn new(print_z: f64) -> Self {
        Self { print_z, wipe_tower_layer_ends: true, ..Default::default() }
    }
    pub fn is_extruder_order(&self, a: u32, b: u32) -> bool {
        a != b && self.extruders.iter().find(|&&x| x == a || x == b) == Some(&a)
    }
    pub fn joins_wipe_tower_layer_below(&self) -> bool {
        self.has_wipe_tower && self.wipe_tower_print_z != self.print_z
    }
    pub fn extruder(&self, e: &ExtrusionEntityCollection, c: &PrintRegionConfig) -> u32 {
        if self.extruder_override != 0 { self.extruder_override - 1 } else { region_filament(e, c).saturating_sub(1) }
    }
}
fn region_filament(e: &ExtrusionEntityCollection, c: &PrintRegionConfig) -> u32 {
    use ExtrusionRole::*;
    let id = if e.has_infill() {
        if !e.has_solid_infill() {
            c.sparse_infill_filament_id
        } else {
            let role = e
                .entities
                .iter()
                .map(ExtrusionEntity::role)
                .filter(|&v| v != GapFill)
                .fold(None, |a, b| if a == None || a == b { b } else { Mixed });
            match role {
                TopSolidInfill | Ironing => c.top_surface_filament_id,
                BottomSurface => c.bottom_surface_filament_id,
                _ => c.internal_solid_filament_id,
            }
        }
    } else if !e.entities.is_empty()
        && (if e.entities.iter().all(|x| x.role() == GapFill) {
            c.wall_loops > 1
        } else {
            e.entities.iter().all(ExtrusionEntity::is_inner_wall)
        })
    {
        c.inner_wall_filament_id
    } else {
        c.outer_wall_filament_id
    };
    id as u32
}
#[derive(Debug, Clone, Copy)]
pub struct SupportLayer {
    pub print_z: f64,
    pub body: bool,
    pub interface: bool,
}

#[derive(Default, Debug)]
pub struct ToolOrdering {
    pub layers: Vec<LayerTools>,
    pub first: Option<u32>,
    pub last: Option<u32>,
    pub all: Vec<u32>,
    pub used_mixed: Vec<u32>,
    pub single_stats: ChangeStats,
    relevant: BTreeMap<u32, BTreeSet<usize>>,
    last_z: BTreeMap<u32, f64>,
}

pub fn parse_cyclic_order(text: &str, count: usize) -> Vec<u32> {
    let mut result = vec![];
    for token in text.split(',') {
        if let Ok(id) = token
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '\x0b')
            .trim_end_matches([' ', '\t', '\r', '\n'])
            .parse::<i32>()
            && id > 0
            && id as usize <= count
            && !result.contains(&(id as u32 - 1))
        {
            result.push(id as u32 - 1)
        }
    }
    result
}

fn at<T: Copy + Default>(values: &[T], i: usize) -> T {
    values.get(i).or_else(|| values.first()).copied().unwrap_or_default()
}

impl ToolOrdering {
    pub fn new(mut zs: Vec<f64>) -> Self {
        zs.sort_unstable_by(f64::total_cmp);
        zs.dedup();
        let mut layers = vec![];
        let mut i = 0;
        while i < zs.len() {
            let j = i + zs[i..].partition_point(|&z| z <= zs[i] + EPSILON);
            layers.push(LayerTools::new(0.5 * (zs[i] + zs[j - 1])));
            i = j;
        }
        Self { layers, ..Default::default() }
    }
    pub fn layer_index(&self, z: f64) -> Option<usize> {
        let mut i = self.layers.partition_point(|l| l.print_z < z - EPSILON);
        let mut d = (self.layers.get(i)?.print_z - z).abs();
        while let Some(next) = self.layers.get(i + 1) {
            let new = (next.print_z - z).abs();
            if new >= d {
                break;
            }
            d = new;
            i += 1;
        }
        (d < EPSILON).then_some(i)
    }
    /// Collect one-based tools before resolving the zero (any extruder) sentinel.
    pub fn collect(print: &Print, support: &[Vec<SupportLayer>], switches: &[(f64, u32)]) -> Self {
        let mut zs = vec![];
        for o in &print.objects {
            zs.extend(o.layers.iter().map(|l| l.print_z))
        }
        zs.extend(support.iter().flatten().map(|l| l.print_z));
        let mut out = Self::new(zs);
        for (i, o) in print.objects.iter().enumerate() {
            out.collect_object(print, o, support.get(i).map_or(&[], Vec::as_slice), switches)
        }
        out
    }
    fn collect_object(&mut self, print: &Print, o: &PrintObject, support: &[SupportLayer], switches: &[(f64, u32)]) {
        let config = &print.settings.config;
        let mut slots = BTreeSet::new();
        let mut switches = switches.iter().peekable();
        let mut id = 0;
        for layer in &o.layers {
            let i = self.layer_index(layer.print_z).unwrap();
            let row = &mut self.layers[i];
            while switches.peek().is_some_and(|v| v.0 < layer.print_z + EPSILON) {
                id = switches.next().unwrap().1
            }
            row.extruder_override = id;
            let before = row.extruders.len();
            for (r, region) in layer.regions.iter().zip(&o.regions.all) {
                let c = &region.config;
                let overridable = |e: &ExtrusionEntity| row.overridable(config, o, c, e);
                let walls = &r.perimeters.entities;
                let keep_walls = walls.iter().any(|e| !overridable(e));
                let keep_fill = r.fills.entities.iter().any(|e| !overridable(e));
                row.has_object |= !walls.is_empty();
                if keep_walls {
                    row.extruders.push(if id != 0 { id } else { c.outer_wall_filament_id as u32 });
                    let inner = |e: &ExtrusionEntity| matches!(e,ExtrusionEntity::Collection(w) if w.entities.iter().any(ExtrusionEntity::is_inner_wall));
                    if id == 0 && c.wall_loops > 1 && walls.iter().any(inner) {
                        row.extruders.push(c.inner_wall_filament_id as u32)
                    }
                }
                for e in &r.fills.entities {
                    if let ExtrusionEntity::Collection(fill) = e
                        && !fill.entities.is_empty()
                    {
                        row.has_object = true;
                        if keep_fill {
                            row.extruders.push(if id != 0 { id } else { region_filament(fill, c) })
                        }
                    }
                }
            }
            for &id in &row.extruders[before..] {
                if id > 0 && config.filament_is_mixed.get(id as usize - 1).is_some_and(|&x| x != 0) {
                    slots.insert(id - 1);
                }
            }
        }
        for slot in slots {
            let indices = o.layers.iter().filter_map(|l| self.layer_index(l.print_z)).collect::<Vec<_>>();
            self.relevant.entry(slot).or_default().extend(indices);
        }
        for s in support {
            let i = self.layer_index(s.print_z).unwrap();
            let l = &mut self.layers[i];
            l.has_support |= s.body || s.interface;
            if s.body {
                let mut body = o.config.support_filament as u32;
                let interface = o.config.support_interface_filament as u32;
                if body == 0 && s.interface && interface > 0 && !l.has_object {
                    let n = ((config.flush_volumes_matrix.len() / config.nozzle_diameter.len().max(1)) as f64).sqrt()
                        as usize;
                    let skip = if o.config.support_interface_not_for_body { interface } else { 0 };
                    body = print
                        .filaments(true)
                        .into_iter()
                        .filter(|&id| id + 1 != skip && at(&config.filament_soluble, id as usize) == 0)
                        .filter_map(|id| {
                            config
                                .flush_volumes_matrix
                                .get((interface as usize - 1) * n + id as usize)
                                .map(|&x| (id + 1, x as f32))
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map_or(skip, |v| v.0);
                }
                l.extruders.push(body)
            }
            if s.interface {
                l.extruders.push(o.config.support_interface_filament as u32)
            }
        }
        for l in &mut self.layers {
            l.extruders.sort_unstable();
            l.extruders.dedup()
        }
    }
    /// Resolve automatic assignments and convert one-based tools to zero-based IDs.
    pub fn resolve(&mut self, c: &PrintConfig, first: Option<u32>, order: &[u32]) {
        if self.layers.is_empty() {
            return;
        }
        let mut last = if !order.is_empty() {
            let tools = &mut self.layers[0].extruders;
            let mut pending = std::mem::take(tools);
            for &id in order {
                if let Some(i) = pending.iter().position(|&v| v == id) {
                    tools.push(pending.remove(i))
                }
            }
            tools.extend(pending.into_iter().filter(|&x| x != 0));
            if tools.is_empty() {
                tools.push(order[0])
            }
            *tools.last().unwrap()
        } else if let Some(x) = first {
            x + 1
        } else if let Some(&x) = self.layers.iter().flat_map(|l| &l.extruders).find(|&&id| id > 0) {
            x
        } else {
            return;
        };
        for (i, l) in self.layers.iter_mut().enumerate().skip(usize::from(!order.is_empty())) {
            let v = &mut l.extruders;
            if v.is_empty() {
                continue;
            }
            if v == &[0] {
                v[0] = last;
                continue;
            }
            if v[0] == 0 {
                v.remove(0);
            }
            if c.toolchange_ordering == ToolChangeOrderingType::Default
                && let Some(j) = v.iter().position(|&x| x == last)
            {
                v[..=j].rotate_right(1)
            }
            if i == 0 {
                if c.enable_prime_tower
                    && let Some(j) = v.iter().position(|&x| at(&c.filament_soluble, x as usize - 1) != 0)
                {
                    v.swap(0, j)
                }
                let seq = &c.first_layer_print_sequence;
                if seq.len() >= v.len() {
                    apply_first_order(v, seq);
                }
            }
            last = *v.last().unwrap();
        }
        for x in self.layers.iter_mut().flat_map(|l| &mut l.extruders) {
            *x -= 1
        }
    }
    pub fn fill_wipe_tower_partitions(&mut self, c: &PrintConfig, bottom: f64, max: f64) {
        let rows = &mut self.layers;
        if rows.is_empty() {
            return;
        }
        assert!(max > 0.);
        let mut last = None;
        for l in rows.iter_mut() {
            l.wipe_tower_partitions = l.extruders.len();
            if let Some(&first) = l.extruders.first() {
                if last.is_none() || last == Some(first) {
                    l.wipe_tower_partitions -= 1
                }
                last = l.extruders.last().copied();
            }
        }
        let mut needed = 0;
        for l in rows.iter_mut().rev() {
            needed = needed.max(l.wipe_tower_partitions);
            l.wipe_tower_partitions = needed
        }
        for l in rows.iter_mut().take(c.wrapping_detection_layers as usize) {
            l.has_wipe_tower = c.enable_wrapping_detection
        }
        for l in rows.iter_mut() {
            l.has_wipe_tower |= ((l.has_object || l.has_support)
                && (c.timelapse_type == TimelapseType::Smooth || l.wipe_tower_partitions > 0))
                || (!c.belt_printer && l.print_z < bottom + EPSILON);
        }
        let start = rows.partition_point(|l| l.print_z < bottom + EPSILON);
        if !c.belt_printer
            && start > 0
            && let Some(top) = rows[start..].iter().find(|l| l.has_wipe_tower)
            && top.print_z - rows[start - 1].print_z > max + EPSILON
        {
            let z = 0.5 * (top.print_z + rows[start - 1].print_z);
            let j = rows.partition_point(|l| l.print_z < z - EPSILON);
            if (rows[j].print_z - z).abs() < EPSILON {
                rows[j].has_wipe_tower = true
            } else {
                rows.insert(
                    j,
                    LayerTools {
                        has_wipe_tower: true,
                        extruders: rows[j].extruders.first().copied().into_iter().collect(),
                        wipe_tower_partitions: rows[j].wipe_tower_partitions,
                        ..LayerTools::new(z)
                    },
                );
            }
        }
        if let (Some(first), Some(last)) =
            (rows.iter().position(|l| l.has_wipe_tower), rows.iter().rposition(|l| l.has_wipe_tower))
        {
            for i in first + 1..last {
                rows[i].has_wipe_tower = true;
                if rows[i].extruders.is_empty()
                    && let Some(&x) = rows[..i]
                        .iter()
                        .rev()
                        .find_map(|l| l.extruders.last())
                        .or_else(|| rows[i + 1..].iter().find_map(|l| l.extruders.first()))
                {
                    rows[i].extruders.push(x)
                }
            }
        }
        let mut i = 0;
        while i + 1 < rows.len() {
            let a = &rows[i];
            let b = &rows[i + 1];
            if a.has_wipe_tower && b.has_wipe_tower && b.print_z - a.print_z > max + EPSILON {
                let mut mid = LayerTools::new(0.5 * (a.print_z + b.print_z));
                mid.has_wipe_tower = true;
                mid.extruders.extend(b.extruders.first().or_else(|| a.extruders.last()));
                mid.wipe_tower_partitions = b.wipe_tower_partitions;
                rows.insert(i + 1, mid);
            } else {
                i += 1
            }
        }
        for i in 1..rows.len() {
            if rows[i - 1].extruders.is_empty() || rows[i].extruders.is_empty() {
                break;
            }
            if rows[i].extruders.first() != rows[i - 1].extruders.last() || rows[i].extruders.len() > 1 {
                rows[i].has_wipe_tower = true
            }
            let mut prev = rows[i].print_z;
            for j in i + 1..rows.len() - 1 {
                if rows[j].has_wipe_tower {
                    break;
                }
                if rows[j + 1].print_z - prev > max + EPSILON {
                    if !c.enable_wrapping_detection {
                        rows[j].has_wipe_tower = true
                    }
                    prev = rows[j].print_z;
                }
            }
        }
        let min =
            (0..c.nozzle_diameter.len()).map(|i| at(&c.min_layer_height, i)).reduce(f64::min).unwrap_or(0.).max(0.001);
        let mut prev = 0.;
        let mut end: Option<usize> = None;
        let mut changes = false;
        let mut current = None;
        for i in 0..rows.len() {
            rows[i].wipe_tower_layer_ends = true;
            let tools = &rows[i].extruders;
            let changed = !tools.is_empty() && (tools.len() > 1 || tools.first().copied() != current);
            current = tools.last().copied().or(current);
            if !rows[i].has_wipe_tower {
                continue;
            }
            if let Some(j) = end
                && !tools.is_empty()
                && rows[i].print_z - prev + EPSILON < min
            {
                rows[i].wipe_tower_print_z = rows[j].wipe_tower_print_z;
                rows[i].wipe_tower_layer_height = rows[j].wipe_tower_layer_height;
                if changed || !changes {
                    rows[j].wipe_tower_layer_ends = false;
                    end = Some(i)
                } else {
                    rows[i].wipe_tower_layer_ends = false
                }
                changes |= changed;
            } else {
                rows[i].wipe_tower_print_z = rows[i].print_z;
                rows[i].wipe_tower_layer_height = rows[i].print_z - prev;
                prev = rows[i].print_z;
                end = Some(i);
                changes = changed;
            }
        }
    }
    pub fn insert_wipe_tower_extruder(&mut self, c: &PrintConfig) -> bool {
        if !c.enable_prime_tower || c.belt_printer || c.wipe_tower_filament <= 0 {
            return false;
        }
        let x = c.wipe_tower_filament as u32 - 1;
        let mut changed = false;
        for l in &mut self.layers {
            if l.wipe_tower_partitions > 0 && !l.extruders.contains(&x) {
                l.extruders.push(x);
                changed = true
            }
        }
        changed
    }
    pub fn mark_skirt_layers(&mut self, max: f64) {
        let rows = &mut self.layers;
        if rows.first().is_none_or(|l| l.extruders.is_empty()) {
            return;
        }
        let mut i = 0;
        loop {
            rows[i].has_skirt = true;
            let Some(j) = (i + 1..rows.len()).find(|&k| rows[k].has_object) else { break };
            let mut z = rows[i].print_z;
            let mut k = i + 1;
            while k < j {
                if rows[k + 1].print_z - z > max + EPSILON {
                    while k > 0 && rows[k].extruders.is_empty() {
                        k -= 1
                    }
                    if rows[k].has_skirt {
                        break;
                    }
                    rows[k].has_skirt = true;
                    z = rows[k].print_z;
                }
                k += 1;
            }
            i = j;
        }
    }
    pub fn statistics(&mut self, prime: bool) {
        self.first = self.layers.iter().find_map(|l| l.extruders.first().copied());
        self.last = self.layers.iter().rev().find_map(|l| l.extruders.last().copied());
        self.last_z.clear();
        for l in &self.layers {
            for &x in &l.extruders {
                self.last_z.insert(x, l.print_z);
            }
        }
        self.all = self.last_z.keys().copied().collect();
        if prime && let Some(x) = self.first {
            self.all.retain(|&id| id != x);
            self.all.push(x);
            self.first = self.all.first().copied();
        }
    }
    pub fn is_last_extrusion_layer(&self, z: f64, id: u32) -> bool {
        self.last_z.get(&id).is_none_or(|&last| z >= last - EPSILON)
    }
    pub fn most_used_extruder(&self, c: &PrintConfig) -> usize {
        let mut counts = vec![0; c.nozzle_diameter.len()];
        for l in &self.layers {
            let ids = l.extruders.iter().map(|&id| at(&c.filament_map, id as usize) - 1).collect::<BTreeSet<_>>();
            for id in ids {
                if let Some(v) = counts.get_mut(id as usize) {
                    *v += 1
                }
            }
        }
        (0..counts.len()).max_by_key(|&i| counts[i]).unwrap_or(0)
    }
    pub fn max_additional_fan(&self, c: &PrintConfig) -> f32 {
        let used = self.layers.iter().flat_map(|l| l.extruders.iter().copied()).collect::<BTreeSet<_>>();
        let Some(&last) = used.last() else { return 0. };
        let columns = c.additional_cooling_fan_speed.len().max(last as usize + 1);
        (0..columns)
            .filter_map(|i| {
                let id = if c.filament_self_index.len() == columns {
                    (c.filament_self_index[i] - 1) as u32
                } else {
                    i as u32
                };
                used.contains(&id).then(|| at(&c.additional_cooling_fan_speed, i))
            })
            .max()
            .unwrap_or(0)
            .max(0) as f32
    }
    pub fn assign_custom_gcodes(&mut self, info: &Info, filaments: usize, single_object_tool: bool) {
        let mode = if filaments == 1 {
            Mode::SingleExtruder
        } else if single_object_tool {
            Mode::MultiAsSingle
        } else {
            Mode::MultiExtruder
        };
        let compatible = (mode == Mode::MultiExtruder) == (info.mode == Mode::MultiExtruder);
        let mut above = BTreeSet::new();
        let mut ticks = info.gcodes.iter().enumerate().rev().peekable();
        let mut upper = f64::MIN;
        for i in (0..self.layers.len()).rev() {
            let below = if i == 0 { 0. } else { self.layers[i - 1].print_z };
            let l = &mut self.layers[i];
            above.extend(l.extruders.iter().copied());
            while ticks.peek().is_some_and(|(_, t)| {
                t.kind == Type::ToolChange || (upper > l.print_z && t.print_z > 0.5 * (upper + l.print_z))
            }) {
                ticks.next();
            }
            upper = l.print_z;
            let Some(&(idx, t)) = ticks.peek() else { break };
            if t.print_z > 0.5 * (below + l.print_z) {
                if t.kind != Type::ColorChange
                    || (compatible
                        && (filaments == 1
                            || (t.extruder > 0
                                && t.extruder as usize <= filaments
                                && above.contains(&(t.extruder - 1)))))
                {
                    l.custom_gcode = Some(idx)
                }
                ticks.next();
            }
        }
    }
}

impl ToolOrdering {
    /// Reorder with a fixed filament map. Automatic grouping must run before this stage.
    pub fn reorder(&mut self, c: &PrintConfig, bambu: bool, reorder_first: bool) -> super::Result<()> {
        use orca_config::enums::{PrimeVolumeMode, WipeTowerType};
        use orca_toolorder::{Layers, Sequence, Status};
        if self.layers.is_empty() {
            return Ok(());
        }
        let n = c.filament_colour.len();
        let count = c.nozzle_diameter.len();
        let use_matrix = bambu
            || c.wipe_tower_type == WipeTowerType::Type1
            || (c.purge_in_prime_tower && c.single_extruder_multi_material);
        if count == 0
            || n == 0
            || (use_matrix && c.flush_volumes_matrix.len() / count < n * n)
            || self.layers.iter().flat_map(|l| &l.extruders).any(|&x| x as usize >= n)
        {
            return Err(super::Error::Slicing("Invalid tool or flush matrix dimensions".into()));
        }
        let multipliers =
            if c.prime_volume_mode == PrimeVolumeMode::Fast { &c.flush_multiplier_fast } else { &c.flush_multiplier };
        let mut matrices = Vec::new();
        for head in 0..count {
            let mult = multipliers.get(head).copied().unwrap_or(1.);
            let base = head * (c.flush_volumes_matrix.len() / count);
            let mut matrix = vec![vec![0.; n]; n];
            for (i, v) in matrix.iter_mut().flatten().enumerate() {
                let amount = if use_matrix { c.flush_volumes_matrix[base + i] } else { c.prime_volume };
                *v = (amount as f32 as f64 * mult) as f32;
            }
            matrices.push(matrix);
        }
        let layers: Layers = self.layers.iter().map(|l| l.extruders.iter().map(|&x| x as usize).collect()).collect();
        let cyclic = c.toolchange_ordering == ToolChangeOrderingType::Cyclic;
        let cycle = parse_cyclic_order(&c.toolchange_cyclic_order, n);
        let nums = c.other_layers_print_sequence_nums.max(0) as usize;
        let seq = &c.other_layers_print_sequence;
        let size = if nums != 0 && seq.len().is_multiple_of(nums) { seq.len() / nums } else { 0 };
        let custom: Layers = layers
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let fixed = i == 0 && !reorder_first;
                if !fixed
                    && size >= 3
                    && let Some(range) = seq.chunks_exact(size).rev().find(|v| (v[0]..=v[1]).contains(&(i as i32 + 1)))
                {
                    return range[2..].iter().map(|&v| v as usize).collect();
                }
                let mut row = l.clone();
                if cyclic && (i > 0 || c.toolchange_cyclic_first_layer) {
                    row.sort_by_key(|&x| (cycle.iter().position(|&v| v as usize == x).unwrap_or(cycle.len()), x));
                } else if !fixed {
                    return vec![];
                }
                row.iter().map(|x| x + 1).collect()
            })
            .collect();
        let map: Vec<_> = (0..n).map(|x| (x, if bambu { (at(&c.filament_map, x) - 1) as usize } else { 0 })).collect();
        if map.iter().any(|&(_, g)| g >= count || g > 1) {
            return Err(super::Error::Unported("dynamic nozzle grouping"));
        }
        let status = Status::default();
        let seq = Sequence { layers: &layers, custom: &custom, matrices: &matrices, status: &status };
        let (_, ordered) = seq.minimum_flush(&map);
        self.single_stats = if map.iter().all(|&(_, g)| g == 0) {
            ChangeStats::single(c, &ordered, &matrices[0])
        } else {
            let single = (0..n).map(|id| (id, 0)).collect::<Vec<_>>();
            ChangeStats::single(c, &seq.minimum_flush(&single).1, &matrices[0])
        };
        for (l, ids) in self.layers.iter_mut().zip(ordered) {
            l.extruders = ids.into_iter().map(|x| x as u32).collect()
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct MixedGroup {
    pub slot: u32,
    pub components: Vec<u32>,
    pub heights: Vec<f64>,
    pub height: f64,
    pub gradient: bool,
    pub first_index: usize,
}

fn snap(r: f64) -> f64 {
    (1..=10)
        .map(|q| q as f64)
        .map(|q| (r * q).round().clamp(0., q) / q)
        .min_by(|a, b| (a - r).abs().total_cmp(&(b - r).abs()))
        .unwrap()
}

impl ToolOrdering {
    pub fn resolve_mixed(&mut self, c: &PrintConfig) {
        use orca_config::mixer::{
            parse_gradient_curve, parse_mixed_components, parse_mixed_ratios, sample_gradient_curve,
        };
        let flags = &c.filament_is_mixed;
        self.used_mixed.clear();
        if !flags.iter().any(|&v| v != 0) {
            return;
        }
        let slots = self
            .layers
            .iter()
            .flat_map(|l| l.extruders.iter().copied())
            .filter(|&x| flags.get(x as usize).is_some_and(|&v| v != 0))
            .collect::<BTreeSet<_>>();
        self.used_mixed.extend(&slots);
        for slot in slots {
            let s = slot as usize;
            let field = |v: &Vec<String>| v.get(s).cloned().unwrap_or_default();
            let mut ids = parse_mixed_components(&field(&c.filament_mixed_components));
            if ids.len() < 2 || ids.iter().any(|&id| id == 0 || flags.get(id as usize - 1) != Some(&0)) {
                continue;
            }
            for id in &mut ids {
                *id -= 1
            }
            let mut ratios = parse_mixed_ratios(&field(&c.filament_mixed_sublayer_ratios), ids.len());
            if !c.enable_mixed_color_sublayer {
                for v in &mut ratios {
                    *v = snap(*v)
                }
                let sum = ratios.iter().sum::<f64>();
                if sum > 0. {
                    for v in &mut ratios {
                        *v /= sum
                    }
                }
            }
            let gradient = ids.len() == 2 && c.filament_mixed_gradient.get(s).is_some_and(|&x| x != 0);
            let curve = parse_gradient_curve(&field(&c.filament_mixed_gradient_curve));
            let (start, end) = field(&c.filament_mixed_gradient_range)
                .split_once(',')
                .and_then(|(a, b)| Some((a.trim().parse::<f32>().ok()? as f64, b.trim().parse::<f32>().ok()? as f64)))
                .filter(|&(a, b)| a > 0. && a < 1. && b > 0. && b < 1.)
                .unwrap_or((0.1, 0.9));
            let relevant = self.relevant.get(&slot);
            let on_object = |i| relevant.is_some_and(|set| set.contains(&i));
            let mut runs = vec![0usize];
            for (i, l) in self.layers.iter().enumerate().skip(1) {
                if l.extruders.contains(&slot) {
                    *runs.last_mut().unwrap() += 1
                } else if on_object(i) {
                    runs.push(0)
                }
            }
            let mut run = 0;
            let mut idx = 0;
            let mut accum = vec![0i64; ids.len()];
            let mut prev = 0.;
            let mut base = None;
            for (i, l) in self.layers.iter_mut().enumerate() {
                let height = l.print_z - base.unwrap_or(prev);
                let height = if height > 0. { height } else { 0.2 };
                prev = l.print_z;
                let Some(pos) = l.extruders.iter().position(|&x| x == slot) else {
                    if on_object(i) {
                        if i > 0 {
                            run += 1;
                            idx = 0;
                        }
                        if base.is_some() {
                            base = Some(prev)
                        }
                    }
                    continue;
                };
                base = Some(prev);
                if i == 0 || !c.enable_mixed_color_sublayer {
                    let units = (height * 1e6).round() as i64;
                    for (k, v) in accum.iter_mut().enumerate() {
                        let ratio =
                            if i == 0 && gradient { if k == 0 { start } else { 1. - start } } else { ratios[k] };
                        *v += (ratio * units as f64).round() as i64;
                    }
                    let k = (0..ids.len()).rev().max_by_key(|&k| accum[k]).unwrap();
                    accum[k] -= units;
                    l.resolution.insert(slot, ids[k]);
                    l.extruders[pos] = ids[k];
                    continue;
                }
                let mut components: Vec<_> = ids.iter().copied().zip(ratios.iter().map(|r| r * height)).collect();
                if gradient {
                    let t = (2 * idx + 1) as f64 / (2 * runs[run]) as f64;
                    idx += 1;
                    let r = if curve.is_empty() { start + (end - start) * t } else { sample_gradient_curve(&curve, t) };
                    let k = usize::from(r < 1. - r);
                    if idx == runs[run] && ids[k] < ids[1 - k] {
                        l.resolution.insert(slot, ids[k]);
                        l.extruders[pos] = ids[k];
                        continue;
                    }
                    components[0].1 = r * height;
                    components[1].1 = (1. - r) * height;
                }
                components.sort_by_key(|v| v.0);
                let (components, heights): (Vec<_>, Vec<_>) = components.into_iter().unzip();
                let first_index = if gradient { components.iter().position(|&id| id == ids[0]).unwrap() } else { 0 };
                l.extruders.splice(pos..pos + 1, components.iter().copied());
                l.groups.push(MixedGroup { slot, components, heights, height, gradient, first_index });
            }
        }
        for l in &mut self.layers {
            l.extruders.sort_unstable();
            l.extruders.dedup();
        }
    }
    pub fn enforce_mixed_order(&mut self) {
        for l in &mut self.layers {
            if l.groups.is_empty() {
                continue;
            }
            let mut remaining = l.extruders.clone();
            let mut out = Vec::new();
            while let Some(i) = remaining.iter().position(|&id| {
                !l.groups
                    .iter()
                    .any(|g| g.components.windows(2).any(|edge| edge[1] == id && remaining.contains(&edge[0])))
            }) {
                out.push(remaining.remove(i))
            }
            if remaining.is_empty() {
                l.extruders = out
            }
        }
    }
}

fn apply_first_order(v: &mut [u32], seq: &[i32]) {
    if seq.len() >= v.len() {
        let rank = |x: &u32| seq.iter().position(|&y| y == *x as i32);
        orca_clipper2::libstdcxx_sort::sort_by(v, |a, b| match (rank(a), rank(b)) {
            (Some(a), Some(b)) => a.cmp(&b),
            _ => std::cmp::Ordering::Equal,
        })
    }
}
fn first_order(print: &Print, selected: Option<&PrintObject>) -> Vec<u32> {
    use orca_geometry::{ExPolygon, Join, offset_ex};
    let c = &print.settings.config;
    let line = selected.map_or(c.initial_layer_line_width, |o| o.config.line_width);
    let printable =
        |p: &ExPolygon, w: f64| !offset_ex(p, (-0.2 * print.settings.scale.scale(w)) as f32, Join::MITER).is_empty();
    let mut areas = BTreeMap::<u32, f64>::new();
    for object in selected.map_or(print.objects.as_slice(), std::slice::from_ref) {
        let Some(layer) = object
            .layers
            .iter()
            .find(|l| l.regions.iter().any(|r| r.raw_slices.iter().any(|p| printable(p, line.value))))
        else {
            return vec![];
        };
        for (r, region) in layer.regions.iter().zip(&object.regions.all) {
            let id = region.config.outer_wall_filament_id as u32;
            for p in &r.raw_slices {
                if printable(p, line.abs_value(at(&c.nozzle_diameter, 0))) {
                    let a = p.contour.area();
                    areas.entry(id).and_modify(|v| *v = v.min(a)).or_insert(a);
                }
            }
        }
    }
    let mut ids = areas.keys().copied().collect::<Vec<_>>();
    ids.sort_by(|a, b| areas[b].total_cmp(&areas[a]));
    apply_first_order(&mut ids, &c.first_layer_print_sequence);
    ids
}

impl ToolOrdering {
    /// By-layer scheduling for an already sliced print with fixed filament assignments.
    pub fn for_print(
        print: &Print,
        support: &[Vec<SupportLayer>],
        first: Option<u32>,
        prime: bool,
    ) -> super::Result<Self> {
        let c = &print.settings.config;
        let info = &print.model.custom_gcode;
        let count = c.filament_diameter.len();
        let single = print.object_filaments().len() == 1;
        let switches = if count > 1 && single && info.mode == Mode::MultiAsSingle {
            info.custom_tool_changes(count)
        } else {
            vec![]
        };
        let mut order = Self::collect(print, support, &switches);
        let ids = if first.is_none() { first_order(print, None) } else { vec![] };
        order.resolve(c, first, &ids);
        let mut bottom = 0.;
        let mut height = 0f64;
        for obj in &print.objects {
            if let Some(l) = obj
                .layers
                .iter()
                .find(|l| l.regions.iter().any(|r| !r.perimeters.entities.is_empty() || !r.fills.entities.is_empty()))
            {
                bottom = l.print_z - l.height;
            }
            height = height.max(obj.config.layer_height)
        }
        order.build(print, first, prime, bottom, height)?;
        order.assign_custom_gcodes(info, count, single);
        Ok(order)
    }
    /// Schedule one object independently when printing by object.
    pub fn for_object(
        print: &Print,
        object: &PrintObject,
        support: &[SupportLayer],
        first: Option<u32>,
        prime: bool,
    ) -> super::Result<Self> {
        let Some(layer) = object.layers.first() else { return Ok(Self::default()) };
        let mut order =
            Self::new(object.layers.iter().map(|l| l.print_z).chain(support.iter().map(|s| s.print_z)).collect());
        order.collect_object(print, object, support, &[]);
        let ids = if first.is_none() { first_order(print, Some(object)) } else { vec![] };
        order.resolve(&print.settings.config, first, &ids);
        order.build(print, first, prime, layer.print_z - layer.height, object.config.layer_height)?;
        Ok(order)
    }
    fn build(&mut self, print: &Print, first: Option<u32>, prime: bool, bottom: f64, height: f64) -> super::Result<()> {
        let c = &print.settings.config;
        let max = c
            .nozzle_diameter
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let h = at(&c.max_layer_height, i);
                if h == 0. { 0.75 * d } else { h }
            })
            .fold(f64::MAX, f64::min)
            .max(height);
        self.mark_skirt_layers(max);
        self.resolve_mixed(c);
        self.reorder(c, print.settings.is_bbl_printer, first.is_some())?;
        self.enforce_mixed_order();
        self.fill_wipe_tower_partitions(c, bottom, max);
        if self.insert_wipe_tower_extruder(c) {
            self.reorder(c, print.settings.is_bbl_printer, first.is_some())?;
            self.enforce_mixed_order();
            self.fill_wipe_tower_partitions(c, bottom, max);
        }
        self.statistics(prime);
        Ok(())
    }
    pub fn initial_filaments(&self, c: &PrintConfig) -> InitialFilaments {
        let n = c.nozzle_diameter.len();
        let mut out =
            InitialFilaments { complete: false, first: u32::MAX, non_support: vec![-1; n], initial: vec![-1; n] };
        let has = self.all.iter().any(|&id| at(&c.filament_is_support, id as usize) == 0);
        for &id in self.layers.iter().flat_map(|l| &l.extruders) {
            let head = c.filament_map.get(id as usize).copied().unwrap_or(0).wrapping_sub(1) as usize;
            if head < n && out.initial[head] == -1 {
                out.initial[head] = id as i32
            }
            if has && at(&c.filament_is_support, id as usize) == 0 {
                if out.first == u32::MAX {
                    out.first = id
                }
                if head < n && out.non_support[head] == -1 {
                    out.non_support[head] = id as i32
                }
                if c.filament_map.is_empty() || !out.non_support.contains(&-1) {
                    out.complete = true;
                    break;
                }
            }
        }
        out
    }
}

/// An extrusion on the current layer, identified without pointers into the print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WipeEntity {
    pub object: usize,
    pub region: usize,
    pub perimeter: bool,
    pub entity: usize,
}
/// Per-entity volumes for the matching support layer of one object.
#[derive(Default, Debug)]
pub struct SupportVolumes {
    pub body: Vec<f64>,
    pub interface: Vec<f64>,
}

#[derive(Default, Debug)]
pub struct WipingExtrusions {
    assignments: BTreeMap<WipeEntity, Vec<i32>>,
    pub support: BTreeMap<usize, u32>,
    pub interface: BTreeMap<usize, u32>,
}

impl LayerTools {
    fn material(&self, configured: i32) -> u32 {
        let id = if self.extruder_override == 0 { configured as u32 } else { self.extruder_override }.saturating_sub(1);
        self.resolution.get(&id).copied().unwrap_or(id)
    }
    fn overridable(&self, c: &PrintConfig, o: &PrintObject, r: &PrintRegionConfig, e: &ExtrusionEntity) -> bool {
        let ExtrusionEntity::Collection(paths) = e else { return false };
        at(&c.filament_soluble, self.extruder(paths, r) as usize) == 0
            && (o.config.flush_into_objects
                || (o.config.flush_into_infill && e.role() == ExtrusionRole::InternalInfill))
    }
}
impl WipingExtrusions {
    pub fn any(&self) -> bool {
        !(self.assignments.is_empty() && self.support.is_empty() && self.interface.is_empty())
    }
    /// Negative values encode the original tool as -id-1, positive and zero are purge assignments.
    pub fn overrides(&mut self, key: WipeEntity, original: i32, copies: usize) -> Option<&[i32]> {
        let ids = self.assignments.get_mut(&key)?;
        ids.resize(copies, -1);
        for v in ids.iter_mut() {
            if *v == -1 {
                *v = -original - 1
            }
        }
        Some(ids)
    }
    fn assign(&mut self, key: WipeEntity, copy: usize, copies: usize, id: i32) -> bool {
        let ids = self.assignments.entry(key).or_insert_with(|| vec![-1; copies]);
        if ids[copy] != -1 {
            return false;
        }
        ids[copy] = id;
        true
    }
    /// Assign complete collections, in print order. Return the volume still owed by the tower.
    pub fn mark(
        &mut self,
        print: &Print,
        lt: &LayerTools,
        support: &BTreeMap<usize, SupportVolumes>,
        old: u32,
        new: u32,
        mut volume: f32,
    ) -> f32 {
        let c = &print.settings.config;
        if volume <= 0.
            || [old, new]
                .iter()
                .any(|&id| at(&c.filament_soluble, id as usize) != 0 || at(&c.filament_is_support, id as usize) != 0)
        {
            return volume.max(0.);
        }
        let mut objects = print.objects.iter().enumerate().collect::<Vec<_>>();
        objects.sort_by_key(|(_, o)| (!o.config.flush_into_objects, o.model.id.0));
        for second in [false, true] {
            for &(object, o) in &objects {
                let cfg = &o.config;
                if !second && !cfg.flush_into_objects {
                    break;
                }
                let Some(layer) = o.layers.iter().find(|l| (l.print_z - lt.print_z).abs() < EPSILON) else { continue };
                let copies = o.instances.len();
                for copy in 0..copies {
                    for (region, (lr, r)) in layer.regions.iter().zip(&o.regions.all).enumerate() {
                        let rc = &r.config;
                        let only = cfg.flush_into_infill && !cfg.flush_into_objects;
                        let perimeter = rc.is_infill_first == second && !only;
                        if perimeter && !cfg.flush_into_objects {
                            continue;
                        }
                        if only
                            && !rc.is_infill_first
                            && !lt.is_extruder_order(lt.material(rc.outer_wall_filament_id), new)
                        {
                            continue;
                        }
                        let group = if perimeter { &lr.perimeters } else { &lr.fills };
                        for (entity, e) in group.entities.iter().enumerate() {
                            if !lt.overridable(c, o, rc, e) {
                                continue;
                            }
                            let amount = e.total_volume(print.settings.scale);
                            if amount > 0.
                                && self.assign(
                                    WipeEntity { object, region, perimeter, entity },
                                    copy,
                                    copies,
                                    new as i32,
                                )
                            {
                                volume -= amount as f32;
                                if volume <= 0. {
                                    return 0.;
                                }
                            }
                        }
                    }
                    if cfg.flush_into_support
                        && let Some(s) = support.get(&object)
                    {
                        let interface = cfg.support_interface_filament;
                        let avoid = cfg.support_interface_not_for_body
                            && interface != 0
                            && [old, new].contains(&(interface as u32 - 1));
                        for (eligible, map, amounts) in [
                            (cfg.support_filament == 0 && !avoid, &mut self.support, &s.body),
                            (interface == 0, &mut self.interface, &s.interface),
                        ] {
                            if eligible && let std::collections::btree_map::Entry::Vacant(slot) = map.entry(object) {
                                slot.insert(new);
                                for amount in amounts {
                                    volume = (volume as f64 - amount) as f32;
                                    if volume <= 0. {
                                        return 0.;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        volume
    }
    pub fn ensure_order(&mut self, print: &Print, lt: &LayerTools) {
        let c = &print.settings.config;
        let mut ids =
            lt.extruders.iter().copied().filter(|&id| {
                at(&c.filament_soluble, id as usize) == 0 && at(&c.filament_is_support, id as usize) == 0
            });
        let first = ids.next().unwrap_or(u32::MAX);
        let last = ids.next_back().unwrap_or(first);
        for (object, o) in print.objects.iter().enumerate() {
            let Some(l) = o.layers.iter().find(|l| (l.print_z - lt.print_z).abs() < EPSILON) else { continue };
            for (region, (lr, r)) in l.regions.iter().zip(&o.regions.all).enumerate() {
                let rc = &r.config;
                // In ToolOrdering.cpp the logical OR is inside is_extruder_order's second argument.
                let other = u32::from(last != 0 || !lt.extruders.contains(&lt.material(rc.sparse_infill_filament_id)));
                for (perimeter, group) in [(false, &lr.fills), (true, &lr.perimeters)] {
                    if !perimeter
                        && !rc.is_infill_first
                        && !lt.is_extruder_order(lt.material(rc.outer_wall_filament_id), other)
                    {
                        continue;
                    }
                    let id = if perimeter != rc.is_infill_first { first } else { last };
                    for (entity, e) in group.entities.iter().enumerate() {
                        if lt.overridable(c, o, rc, e) {
                            for copy in 0..o.instances.len() {
                                self.assign(
                                    WipeEntity { object, region, perimeter, entity },
                                    copy,
                                    o.instances.len(),
                                    id as i32,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Debug)]
pub struct InitialFilaments {
    pub complete: bool,
    pub first: u32,
    pub non_support: Vec<i32>,
    pub initial: Vec<i32>,
}
#[derive(Debug, Default)]
pub struct ChangeStats {
    pub changes: i32,
    pub flushes: i32,
    pub weight: i32,
}
impl ChangeStats {
    fn single(c: &PrintConfig, layers: &orca_toolorder::Layers, matrix: &[Vec<f32>]) -> Self {
        let mut prev: Option<usize> = None;
        let mut changes = 0;
        let mut totals = vec![0i32; matrix.len()];
        let mut ids = Vec::new();
        for &id in layers.iter().flatten() {
            if let Some(old) = prev
                && old != id
            {
                changes += 1;
                if !ids.contains(&id) {
                    ids.push(id)
                }
                totals[id] += matrix[old][id] as i32;
            }
            prev = Some(id);
        }
        let weight = ids
            .into_iter()
            .rev()
            .map(|id| (at(&c.filament_density, id) * 0.001 * totals[id] as f64) as f32)
            .sum::<f32>() as i32;
        Self { changes, flushes: changes, weight }
    }
}
