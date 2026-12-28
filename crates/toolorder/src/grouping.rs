//! FilamentGroup.cpp. Nozzle assignment by enumeration and TPU print-time matching.
use crate::{
    FlushMatrix, Sequence,
    filament::{Set, limit_indices},
    flow::Assignment,
};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashSet},
};

const SCALE: f64 = 1.26 * 180.0 * 2.0 / 1000.0;

pub fn used_filaments(layers: &[Vec<usize>]) -> Vec<usize> {
    layers.iter().flatten().copied().collect::<Set>().into_iter().collect()
}
pub fn distances(m: &[FlushMatrix], used: &[usize], layers: &[Vec<usize>], p: f64) -> Vec<FlushMatrix> {
    let n = used.len();
    let mut counts = vec![vec![0; n]; n];
    for layer in layers {
        let ids: Vec<_> = layer.iter().filter_map(|f| used.iter().position(|x| x == f)).collect();
        for (i, &a) in ids.iter().enumerate() {
            for &b in &ids[i + 1..] {
                counts[a][b] += 1;
                counts[b][a] += 1;
            }
        }
    }
    let mut result = vec![vec![vec![0.; n]; n]; m.len()];
    for (k, matrix) in m.iter().enumerate() {
        for (i, &a) in used.iter().enumerate() {
            for (j, &b) in used.iter().enumerate().take(i) {
                let x = matrix[a][b] as f64;
                let y = matrix[b][a] as f64;
                let v = ((x.max(y) * p + x.min(y) * (1. - p)) * counts[i][j].max(1) as f64) as f32;
                result[k][i][j] = v;
                result[k][j][i] = v;
            }
        }
    }
    result
}

struct Candidate {
    score: f64,
    map: Vec<usize>,
}
impl PartialEq for Candidate {
    fn eq(&self, b: &Self) -> bool {
        self.cmp(b) == Ordering::Equal
    }
}
impl Eq for Candidate {}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}
impl Ord for Candidate {
    fn cmp(&self, b: &Self) -> Ordering {
        b.score.total_cmp(&self.score)
    }
}

#[derive(Default, Clone)]
pub struct ChangeTimes {
    pub selector_load: f32,
    pub selector_unload: f32,
    pub standard_load: f32,
    pub standard_unload: f32,
    pub preload: Vec<bool>,
}
impl ChangeTimes {
    // In full_evaluate a filament is assigned to one fixed extruder, so a
    // selector group and its extruder always coincide.
    fn simulate(&self, rows: &[Vec<usize>], map: &[usize], ext: &[usize]) -> f64 {
        let mut seq = rows.iter().flatten().copied().collect::<Vec<_>>();
        seq.dedup();
        let mut loaded = vec![None; ext.iter().max().map_or(0, |x| x + 1)];
        let mut preloaded = None;
        let mut time = 0.;
        let load = self.standard_load - self.selector_load;
        let unload = self.standard_unload - self.selector_unload;
        for (i, &f) in seq.iter().enumerate() {
            let e = ext[map[f]];
            if loaded[e].is_some_and(|x| x != f) {
                time += (self.selector_unload + unload) as f64;
            }
            let duration = if loaded[e] == Some(f) {
                0.
            } else if preloaded == Some(f) {
                self.selector_load
            } else {
                load + self.selector_load
            };
            loaded[e] = Some(f);
            preloaded = seq.get(i + 1).copied().filter(|&x| {
                let next = ext[map[x]];
                loaded[next].is_none() && self.preload.get(next) == Some(&true)
            });
            time += duration.max(if preloaded.is_some() { load } else { 0. }) as f64;
        }
        time
    }
}
#[derive(Clone)]
pub struct Grouping<'a> {
    pub sequence: Sequence<'a>,
    pub extruders: &'a [usize],
    pub volumes: &'a [usize],
    pub expected: &'a [usize],
    pub forbidden_extruders: &'a [Set],
    pub forbidden_volumes: &'a [Set],
    pub support_only: &'a [bool],
    pub prefer_support: &'a [bool],
    pub capacity: &'a [usize],
    pub master: usize,
    pub best_fit: bool,
    pub gap: f64,
    pub times: ChangeTimes,
    /// Filaments in the reference print-time map's iteration order.
    pub print_times: &'a [(usize, Vec<f64>)],
    pub timed: bool,
}
pub struct GroupResult {
    pub map: Vec<usize>,
    pub flush: i32,
    pub alternatives: Vec<Vec<usize>>,
}
impl Grouping<'_> {
    fn banned(&self, used: &[usize]) -> crate::flow::Limits {
        let mut limits = limit_indices(self.forbidden_extruders, used);

        for (i, &f) in used.iter().enumerate() {
            let mut banned = limits.remove(&i).unwrap_or_default();
            for (j, &volume) in self.volumes.iter().enumerate() {
                if self.forbidden_volumes[f].contains(&volume) {
                    banned.push(self.extruders[j]);
                }
            }
            banned.sort_unstable();
            banned.dedup();
            if banned.len() == 1 {
                limits.insert(i, banned);
            }
        }
        limits
    }
    pub fn tpu(&self) -> Vec<usize> {
        let used = used_filaments(self.sequence.layers);
        let limits = self.banned(&used);
        let mut costs = vec![vec![0.; 2]; used.len()];
        for (i, &f) in used.iter().enumerate() {
            if let Some((_, times)) = self.print_times.iter().find(|x| x.0 == f) {
                for j in 0..2 {
                    let value = times[j] as f32;
                    costs[i][j] = if self.volumes[j] == 3 { (value as f64 * 0.9) as f32 } else { value };
                }
            }
        }
        let left = (0..used.len() as i32).collect::<Vec<_>>();
        let matched = Assignment {
            left: &left,
            right: &[0, 1],
            right_capacity: &[used.len() as i32; 2],
            exclusions: limits,
            ..Default::default()
        }
        .solve(Some(&costs));
        let mut map = vec![self.master; self.expected.len()];
        for (&f, id) in used.iter().zip(matched) {
            map[f] = usize::try_from(id).unwrap_or(1);
        }
        map
    }
    fn change_budget(&self, used: &[usize]) -> f64 {
        let mut pairs = vec![];
        for m in self.sequence.matrices {
            for (i, &a) in used.iter().enumerate() {
                for &b in &used[i + 1..] {
                    pairs.push(m[a][b].max(m[b][a]));
                }
            }
        }
        if pairs.is_empty() {
            return 0.;
        }
        let mid = pairs.len() / 2;
        pairs.select_nth_unstable_by(mid, f32::total_cmp);
        pairs[mid] as f64 * SCALE * 1.2
    }
    /// Exhaustive path for small sets. Returns None at the k-medoids threshold.
    pub fn enumerate(&self) -> Option<GroupResult> {
        let used = used_filaments(self.sequence.layers);
        let k = self.extruders.len();
        let total = k.checked_pow(used.len() as u32)?;
        if k == 0 || total > 10_000_000 {
            return None;
        }
        let kinds: Vec<_> = (0..k).map(|g| (self.volumes[g], g > 0, self.sequence.status.loaded.get(&g))).collect();
        let mut factor = 1;
        for (i, x) in kinds.iter().enumerate() {
            factor *= 1 + kinds[..i].iter().filter(|&y| x == y).count();
        }
        if total / factor >= 10000 {
            return None;
        }
        let mut seen = HashSet::new();
        let limits = limit_indices(self.forbidden_extruders, &used);
        let tolerance = 60f64.max(self.change_budget(&used) * 5.);
        let mut heap = BinaryHeap::<Candidate>::new();
        let mut best_level = 0;
        let mut result = GroupResult { map: vec![self.master; self.expected.len()], flush: 0, alternatives: vec![] };
        let mut map = result.map.clone();
        for mut mask in 0..total {
            let mut counts = vec![0; k];
            let mut level = 0;
            let mut assignment = Vec::with_capacity(used.len());
            for (i, &f) in used.iter().enumerate() {
                let g = mask % k;
                mask /= k;
                map[f] = g;
                assignment.push((f, g));
                counts[g] += 1;
                if !limits.get(&i).is_some_and(|v| v.contains(&self.extruders[g]))
                    && (self.expected[f] == 2 || self.expected[f] == self.volumes[g])
                    && !self.forbidden_volumes[f].contains(&self.volumes[g])
                {
                    level += 10000
                }
                if self.prefer_support.get(g) == Some(&true) && self.support_only[f] {
                    level += 100;
                }
            }
            if factor > 1 {
                let mut key: Vec<_> = (0..k)
                    .filter(|&g| counts[g] > 0)
                    .map(|g| (kinds[g], assignment.iter().filter(|x| x.1 == g).map(|x| x.0).collect::<Vec<_>>()))
                    .collect();
                key.sort_unstable();
                if !seen.insert(key) {
                    continue;
                }
            }
            if counts.iter().zip(self.capacity).all(|(n, c)| n <= c) {
                level += 5000
            }
            if self.best_fit && counts.iter().zip(self.capacity).all(|(n, c)| n >= c) {
                level += 10
            }
            if level < best_level {
                continue;
            }
            if level > best_level {
                heap.clear();
                best_level = level;
            }
            let (flush, rows) = self.sequence.multi_nozzle(&assignment, self.extruders);
            let mut score = self.score(&map, flush, &rows);
            if self.master < k && counts[self.master] < used.len().div_ceil(2) {
                score += 10.;
            }
            if heap.peek().is_none_or(|top| score < top.score) {
                result.map.clone_from(&map);
                result.flush = flush;
            }
            self.remember(&mut heap, &used, &map, score, tolerance);
        }
        while let Some(item) = heap.pop() {
            result.alternatives.push(item.map)
        }
        Some(result)
    }
}

use crate::{
    color_distance,
    filament::{Filament, MachineFilament},
};
pub struct Inventory<'a> {
    pub switcher: bool,
    pub model: &'a [Filament],
    pub ids: &'a [String],
    pub machine: &'a [Vec<MachineFilament>; 2],
}
fn compatible(a: &Filament, b: &Filament) -> bool {
    a.material == b.material && a.support == b.support
}
impl Grouping<'_> {
    pub fn match_slots(&self, inventory: &Inventory<'_>) -> Option<Vec<usize>> {
        let slots: Vec<_> = inventory.machine.iter().flatten().collect();
        if slots.is_empty() {
            return None;
        }
        let used = used_filaments(self.sequence.layers);
        let banned = self.banned(&used);
        let mut result = vec![self.master; self.expected.len()];
        let mut counts = [0i32; 2];
        let costs: FlushMatrix = used
            .iter()
            .map(|&f| {
                slots
                    .iter()
                    .map(|slot| {
                        let delta = color_distance(inventory.model[f].color, slot.filament.color);
                        let same = inventory.ids.get(f).is_some_and(|s| !s.is_empty() && s == &slot.id);
                        ((delta * 100.).round() as i32 * (used.len().max(1) as i32 + 1) + i32::from(!same)) as f32
                    })
                    .collect()
            })
            .collect();
        let mut left = (0..used.len() as i32).collect::<Vec<_>>();
        let right = (0..slots.len() as i32).collect::<Vec<_>>();
        for pass in 0..3 {
            if left.is_empty() {
                break;
            }
            let mut problem = Assignment {
                left: &left,
                right: &right,
                right_capacity: &vec![used.len() as i32; slots.len()],
                ..Default::default()
            };
            for (i, &idx) in left.iter().enumerate() {
                for (j, slot) in slots.iter().enumerate() {
                    if (pass == 0 && !compatible(&inventory.model[used[idx as usize]], &slot.filament))
                        || (pass < 2 && banned.get(&(idx as usize)).is_some_and(|v| v.contains(&slot.extruder)))
                    {
                        problem.exclusions.entry(i).or_default().push(j);
                    }
                }
            }
            let matched = problem.solve(Some(&costs));
            let mut missing = vec![];
            let mut optimize = vec![];
            for (&idx, j) in left.iter().zip(matched) {
                if j < 0 {
                    missing.push(idx);
                    continue;
                }
                let slot = slots[j as usize];
                let i = idx as usize;
                counts[slot.extruder] += 1;
                result[used[i]] = slot.extruder;
                if !banned.contains_key(&i) {
                    optimize.push((i, slot));
                }
            }
            for (i, old) in optimize {
                let f = used[i];
                counts[old.extruder] -= 1;
                let (_, best) = slots
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.filament == old.filament)
                    .min_by_key(|&(j, s)| {
                        let e = s.extruder;
                        (
                            !(self.support_only[f] && self.prefer_support.get(e) == Some(&true)),
                            costs[i][j] as i32,
                            (counts[e] + 1 - counts[1 - e]).abs(),
                        )
                    })
                    .unwrap();
                counts[best.extruder] += 1;
                result[f] = best.extruder;
            }
            left = missing;
        }
        Some(result)
    }

    pub fn select_for_ams<'a>(
        &self,
        result: &'a GroupResult,
        inventory: &Inventory<'_>,
        threshold: f32,
    ) -> &'a [usize] {
        if inventory.switcher || inventory.machine.iter().all(Vec::is_empty) {
            return &result.map;
        }
        let used = used_filaments(self.sequence.layers);
        let mut best = &result.map;
        let mut best_cost = i32::MAX;
        for map in std::iter::once(&result.map).chain(&result.alternatives) {
            let mut cost = 0;
            for (e, slots) in inventory.machine.iter().enumerate() {
                for &f in &used {
                    if usize::from(self.extruders[map[f]] != 0) != e {
                        continue;
                    }
                    let model = &inventory.model[f];
                    // Every slot can serve the entire group. The flow picks the first
                    // compatible slot at the lowest integer cost, even at a threshold tie.
                    let distance = slots
                        .iter()
                        .filter(|s| compatible(model, &s.filament))
                        .map(|s| color_distance(model.color, s.filament.color))
                        .min_by_key(|&v| v as i32);
                    match distance {
                        Some(v) if v <= threshold => cost = (cost as f32 + v) as i32,
                        _ => cost += 9999,
                    }
                }
            }
            if cost < best_cost {
                best = map;
                best_cost = cost
            }
        }
        best
    }
}

impl Grouping<'_> {
    /// plan_filament_nozzle_mapping_and_order returns the running map, including
    /// entries for filaments last seen on an earlier layer.
    pub fn plan(&self) -> Vec<(Vec<usize>, Vec<usize>)> {
        let k = self.extruders.len();
        let mut loaded: Vec<_> =
            (0..k).map(|g| self.sequence.status.loaded.get(&g).map_or(-1, |&x| x as i32)).collect();
        let mut previous = None;
        let mut reuse = false;
        let mut map = vec![0; self.expected.len()];
        let mut plans = vec![];
        for row in self.sequence.layers {
            let mut left = row.iter().map(|&f| f as i32).collect::<Vec<_>>();
            left.sort_unstable();
            left.dedup();
            if left.is_empty() || k == 0 {
                plans.push((vec![], vec![]));
                continue;
            }
            let mut queues = vec![vec![]; k];
            let mut by_filament = loaded
                .iter()
                .enumerate()
                .filter_map(|(i, &x)| (x >= 0).then_some((x, i)))
                .collect::<std::collections::BTreeMap<_, _>>();
            for _ in 0..left.len().div_ceil(k) {
                let mut taken = vec![false; k];
                left.retain(|f| {
                    if let Some(&g) = by_filament.get(f) {
                        map[*f as usize] = g;
                        queues[g].push(*f as usize);
                        reuse = Some(g) == previous;
                        taken[g] = true;
                        false
                    } else {
                        true
                    }
                });
                let remaining: Vec<_> = (0..k).filter(|&g| !taken[g]).collect();
                let right: Vec<_> = remaining.iter().map(|&g| loaded[g]).collect();
                // The solver returns the right node's value. Upstream then interprets
                // that value as an index into the reduced nozzle list.
                let matches = Assignment { left: &left, right: &right, ..Default::default() }.grouped(
                    self.sequence.matrices,
                    self.extruders,
                    false,
                );
                left = left
                    .into_iter()
                    .zip(matches)
                    .filter_map(|(f, j)| {
                        if let Some(&g) = remaining.get(j as usize) {
                            map[f as usize] = g;
                            loaded[g] = f;
                            queues[g].push(f as usize);
                            by_filament.insert(f, g);
                            None
                        } else {
                            Some(f)
                        }
                    })
                    .collect();
            }
            let start = if reuse { previous.unwrap_or(0) } else { 0 };
            let n = self.extruders.iter().max().unwrap() + 1;
            let mut order = vec![];
            for offset in 0..n {
                let e = (self.extruders[start] + offset) % n;
                for (g, q) in queues.iter().enumerate() {
                    if self.extruders[g] == e && !q.is_empty() {
                        if g == start { order.insert(0, g) } else { order.push(g) }
                    }
                }
            }
            previous = order.last().copied().or(previous);
            plans.push((order.into_iter().flat_map(|g| std::mem::take(&mut queues[g])).collect(), map.clone()));
        }
        plans
    }
}

#[path = "cluster.rs"]
mod cluster;
pub use cluster::Budget;
impl Grouping<'_> {
    fn score(&self, map: &[usize], flush: i32, rows: &[Vec<usize>]) -> f64 {
        let change = self.times.simulate(rows, map, self.extruders);
        let print = if self.timed {
            self.print_times.iter().map(|(f, t)| t.get(map[*f]).copied().unwrap_or(0.)).sum::<f64>()
        } else {
            0.
        };
        flush as f64 * SCALE + (change + print)
    }
    fn remember(&self, heap: &mut BinaryHeap<Candidate>, used: &[usize], map: &[usize], score: f64, tolerance: f64) {
        let mut candidate = Candidate { score, map: vec![0; map.len()] };
        for &f in used {
            candidate.map[f] = map[f];
        }
        if heap.peek().is_none_or(|top| score < top.score) {
            let mut replacement = BinaryHeap::from([candidate]);
            while let Some(old) = heap.pop() {
                if (old.score - score).abs() <= tolerance.max(score * self.gap) {
                    replacement.push(old)
                }
            }
            *heap = replacement;
        } else {
            let best = heap.peek().unwrap().score;
            if (score - best).abs() <= tolerance.max(best * self.gap) {
                heap.push(candidate)
            }
        }
    }
    pub fn manual(&self, manual: &[usize], inventory: &Inventory<'_>) -> Vec<usize> {
        let mut forbidden = self.forbidden_extruders.to_vec();
        for f in used_filaments(self.sequence.layers) {
            forbidden[1 - manual[f]].insert(f);
        }
        let capacity = vec![i32::MAX as usize; self.capacity.len()];
        let restricted = Grouping { forbidden_extruders: &forbidden, capacity: &capacity, ..self.clone() };
        let result = restricted.solve(Budget::default());
        restricted.select_for_ams(&result, inventory, 20.).to_vec()
    }
}
