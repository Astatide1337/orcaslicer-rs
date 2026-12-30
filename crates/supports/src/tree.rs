//! Shared layer geometry and collision queries for tree branches.
mod branch;
mod draw;
mod route;
mod sample;
use crate::{GeneratorLayer, InterfaceCounts, Kind};
use orca_config::static_config::{PrintConfig, PrintObjectConfig};
use orca_geometry::{
    EPSILON, Join, JoinType, Polygon, Scale, diff, intersection, offset, polygons_simplify, union, union_ex,
};
use orca_slicer::{print::Layer, slicing::SlicingParameters};
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, HashMap},
    f64::consts::{FRAC_PI_2, PI},
    hash::Hash,
    ops::Deref,
    sync::{Arc, Mutex, OnceLock},
};

type Paths = Vec<Polygon>;
const MITER: Join = Join::new(JoinType::Miter, 1.2);

pub const CIRCLE_RESOLUTION: usize = 25;
pub const TINY_AREA: f64 = 1_000_000.;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStatus {
    Invalid,
    ToModel,
    ToModelGracious,
    ToModelGraciousSafe,
    ToBuildPlate,
    ToBuildPlateSafe,
}

pub struct TreeSettings {
    pub belt: Option<crate::BeltFloor>,
    pub line_width: i64,
    pub layer_height: i64,
    pub wall_count: i32,
    pub branch_distance: i64,
    pub top_rate: f64,
    pub min_feature_size: i64,
    pub support_angle: f64,
    pub base_spacing: i64,
    pub first_gap: i64,
    pub bottom_layers: usize,
    pub roof_layers: usize,
    pub min_distance_to_model: usize,
    pub max_model_growth: i64,
    pub raft: Vec<f64>,
    pub branch: i64,
    pub tip: i64,
    pub tip_layers: usize,
    pub growth: f64,
    pub bed_growth: f64,
    pub bed_start: i64,
    pub fast: i64,
    pub slow: i64,
    pub xy: i64,
    pub minimum: i64,
    pub resolution: f64,
    pub top: usize,
    pub bottom: usize,
    pub on_model: bool,
}
impl TreeSettings {
    pub fn new(print: &PrintConfig, c: &PrintObjectConfig, p: &SlicingParameters, width: i64, external: f64) -> Self {
        let scale = |x| Scale::Standard.scaled(x);
        let h = scale(c.layer_height);
        let branch = scale(c.tree_support_branch_diameter_organic) / 2;
        let tip = scale(c.tree_support_tip_diameter).clamp(0, branch * 2 + 1) / 2;
        let tip_layers = ((branch - tip) / (width / 3)).max(branch / h) as usize;
        let angle = |a: f64| (a * PI / 180.).clamp(0., FRAC_PI_2 - EPSILON);
        let fast = angle(c.tree_support_branch_angle_organic);
        let slow = angle(c.tree_support_angle_slow).min((fast - EPSILON).max(0.));
        let growth = angle(c.tree_support_branch_diameter_angle).tan() * h as f64;
        let bed_growth = (0.7_f64.tan() * h as f64).min(0.5 * width as f64);
        let xy = scale(c.support_object_xy_distance);
        let mut raft = vec![];
        if p.raft_layers() > 0 {
            let mut z = p.first_print_layer_height;
            raft.push(z);
            for _ in 1..p.base_raft_layers {
                z += p.base_raft_layer_height;
                raft.push(z);
            }
            for _ in 1..p.interface_raft_layers {
                z += p.interface_raft_layer_height;
                raft.push(z);
            }
            if p.raft_layers() > 1 {
                z = p.raft_contact_top_z;
                raft.push(z);
            }
            let gap = p.object_print_z_min - z;
            if gap > EPSILON {
                let steps = ((gap - EPSILON) / p.max_support_layer_height).ceil() as usize;
                for _ in 0..steps {
                    z += gap / steps as f64;
                    raft.push(z);
                }
            }
        }
        let layers = |gap| (scale(gap) as f64 / h as f64).round() as usize;
        Self {
            belt: crate::BeltFloor::new(p, print.belt_support_floor_offset),
            line_width: width,
            layer_height: h,
            wall_count: c.tree_support_wall_count.max(1),
            branch_distance: scale(c.tree_support_branch_distance_organic),
            top_rate: c.tree_support_top_rate,
            min_feature_size: scale(c.min_feature_size),
            support_angle: FRAC_PI_2 - ((c.support_threshold_angle + 1) as f64 * PI / 180.).clamp(0., FRAC_PI_2),
            base_spacing: scale(c.support_base_pattern_spacing),
            first_gap: scale(c.support_object_first_layer_gap),
            bottom_layers: usize::try_from(c.support_interface_bottom_layers)
                .unwrap_or(c.support_interface_top_layers.max(0) as usize),
            roof_layers: c.support_interface_top_layers.max(0) as usize,
            min_distance_to_model: ((1_000_000 + h - 1) / h) as usize,
            max_model_growth: 500_000,
            raft,
            branch,
            tip,
            tip_layers,
            growth,
            bed_growth,
            bed_start: ((scale(7.5) / 2 - branch) as f64 / bed_growth) as i64,
            fast: (fast.tan() * h as f64) as i64,
            slow: (slow.tan() * h as f64) as i64,
            xy,
            minimum: xy.min(scale(0.5 * external)),
            resolution: scale(print.resolution) as f64,
            top: layers(p.gap_support_object),
            bottom: layers(p.gap_object_support),
            on_model: !c.support_on_build_plate_only,
        }
    }
    pub fn radius(&self, distance: usize, foot: f64) -> i64 {
        let r = if distance <= self.tip_layers {
            (self.tip + (self.branch - self.tip) * distance as i64 / self.tip_layers.max(1) as i64) as f64
        } else {
            self.branch as f64 + (distance - self.tip_layers) as f64 * self.growth
        };
        (r + foot * (self.bed_growth - self.growth).max(0.)) as i64
    }
    pub fn recommended_min_radius(&self, i: usize) -> i64 {
        let n = self.bed_start - i as i64;
        if n > 0 { (self.branch as f64 + n as f64 * self.bed_growth) as i64 } else { 0 }
    }
    pub fn layer_z(&self, p: &SlicingParameters, i: usize) -> f64 {
        self.raft.get(i).copied().unwrap_or_else(|| {
            p.object_print_z_min + p.first_object_layer_height + (i - self.raft.len()) as f64 * p.layer_height
        })
    }
    pub fn layer_index(&self, p: &SlicingParameters, z: f64, ceil: bool) -> usize {
        let first = p.object_print_z_min + p.first_object_layer_height;
        if !self.raft.is_empty() && z < first - EPSILON {
            return if ceil {
                self.raft.partition_point(|&x| x < z - EPSILON)
            } else {
                self.raft.partition_point(|&x| x <= z + EPSILON).saturating_sub(1)
            };
        }
        let i = (z - first) / p.layer_height;
        self.raft.len() + if ceil { i.ceil() } else { i.floor() } as usize
    }
    pub fn layer(&self, p: &SlicingParameters, i: usize, kind: Kind) -> GeneratorLayer {
        let print_z = self.layer_z(p, i);
        let bottom_z = if i > 0 {
            self.layer_z(p, i - 1)
        } else if print_z < 0. {
            print_z - p.layer_height
        } else {
            0.
        };
        GeneratorLayer { kind, print_z, bottom_z, height: print_z - bottom_z, ..Default::default() }
    }
}

#[derive(Default)]
pub struct InterfacePlacer {
    pub base: Vec<GeneratorLayer>,
    pub bottom: Vec<GeneratorLayer>,
    pub contacts: BTreeMap<usize, GeneratorLayer>,
    pub interfaces: BTreeMap<usize, GeneratorLayer>,
    pub transitions: BTreeMap<usize, GeneratorLayer>,
}
impl InterfacePlacer {
    pub fn add_roofs(
        &mut self,
        p: &SlicingParameters,
        s: &TreeSettings,
        counts: &InterfaceCounts,
        layer: usize,
        roofs: Vec<Paths>,
    ) {
        for (depth, paths) in roofs.into_iter().enumerate() {
            if !paths.is_empty() {
                self.add_roof(p, s, counts, layer - depth, depth, paths);
            }
        }
    }
    pub fn add_roof_build_plate(
        &mut self,
        p: &SlicingParameters,
        s: &TreeSettings,
        counts: &InterfaceCounts,
        depth: usize,
        paths: Paths,
    ) {
        self.add_roof(p, s, counts, 0, depth.min(counts.top), paths);
    }
    pub fn add_roof(
        &mut self,
        p: &SlicingParameters,
        s: &TreeSettings,
        counts: &InterfaceCounts,
        i: usize,
        depth: usize,
        paths: Paths,
    ) {
        let threshold = counts.top.saturating_sub(counts.top_base + usize::from(counts.top_base > 0));
        let layers = if depth == 0 {
            &mut self.contacts
        } else if depth <= threshold {
            &mut self.interfaces
        } else {
            &mut self.transitions
        };
        let kind = if depth == 0 { Kind::TopContact } else { Kind::TopInterface };
        layers.entry(i).or_insert_with(|| s.layer(p, i, kind)).polygons.extend(paths);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Avoidance {
    Slow,
    FastSafe,
    Fast,
}

type Column = Arc<Vec<Paths>>;

/// Columns that threads may ask for at the same time. The first one computes it and the others wait.
struct Cache<K>(Mutex<HashMap<K, Arc<OnceLock<Column>>>>);
impl<K> Default for Cache<K> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}
impl<K: Eq + Hash> Cache<K> {
    /// `compute` must not hand work to other threads: this one could then wait for itself.
    fn get(&self, key: K, compute: impl FnOnce() -> Vec<Paths>) -> Column {
        let cell = self.0.lock().unwrap().entry(key).or_default().clone();
        cell.get_or_init(|| Arc::new(compute())).clone()
    }
    fn has(&self, key: &K) -> bool {
        self.0.lock().unwrap().get(key).is_some_and(|c| c.get().is_some())
    }
    fn insert(&self, key: K, column: Vec<Paths>) {
        self.0.lock().unwrap().insert(key, Arc::new(OnceLock::from(Arc::new(column))));
    }
    fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) {
        self.0.get_mut().unwrap().retain(|k, _| keep(k))
    }
}

/// One layer of a column.
pub struct AtLayer(Column, usize);
impl Deref for AtLayer {
    type Target = [Polygon];
    fn deref(&self) -> &[Polygon] {
        &self.0[self.1]
    }
}

/// Cache a column of layers for each distinct collision radius.
pub struct TreeModelVolumes<'a> {
    settings: &'a TreeSettings,
    outlines: Vec<Paths>,
    floors: Paths,
    blockers: Vec<Paths>,
    collisions: Cache<i64>,
    walls: Cache<(i64, i64)>,
    holefree: Cache<i64>,
    placeable: Cache<i64>,
    avoidance: Cache<(i64, Avoidance, bool)>,
}
impl<'a> TreeModelVolumes<'a> {
    pub fn new(s: &'a TreeSettings, layers: &[Layer], blockers: &[Paths], extra: &[Paths]) -> Self {
        Self::with_offset(s, layers, blockers, extra, 0.)
    }

    fn with_offset(s: &'a TreeSettings, layers: &[Layer], blockers: &[Paths], extra: &[Paths], dz: f64) -> Self {
        let mut outlines = vec![vec![]; s.raft.len()];
        outlines.par_extend(layers.par_iter().map(|l| {
            let ps: Vec<_> = l.lslices.iter().flat_map(|e| e.contours()).cloned().collect();
            polygons_simplify(&ps, s.resolution)
        }));
        let mut masks = vec![vec![]; s.raft.len()];
        masks.extend_from_slice(blockers);
        masks.resize_with(masks.len().max(extra.len()), Vec::new);
        masks.par_iter_mut().zip(extra).for_each(|(m, e)| {
            m.extend_from_slice(e);
            *m = union(m);
        });
        Self {
            settings: s,
            outlines,
            floors: s
                .belt
                .map(|mut b| {
                    b.shift -= dz;
                    s.raft
                        .iter()
                        .copied()
                        .chain(layers.iter().map(|l| l.print_z - dz))
                        .map(|z| b.half_plane(z, true))
                        .collect()
                })
                .unwrap_or_default(),
            blockers: masks,
            collisions: Cache::default(),
            walls: Cache::default(),
            holefree: Cache::default(),
            placeable: Cache::default(),
            avoidance: Cache::default(),
        }
    }
    pub fn ceil_radius(&self, r: i64, minimum: bool) -> i64 {
        let s = self.settings;
        let delta = if minimum { 0 } else { s.xy - s.minimum };
        if r == 0 {
            return delta;
        }
        let mut out = s.tip;
        if r + delta > out {
            if out < 1_000_000 {
                out = if r + delta <= 1_500_000 { 1_500_000 } else { 3_000_000 - out };
            } else {
                out += 500_000;
            }
            while out < r + delta {
                out = out.saturating_add(out / 2);
            }
        }
        out
    }
    pub fn collision(&self, r: i64, minimum: bool) -> Column {
        let r = self.ceil_radius(r, minimum);
        self.collisions.get(r, || {
            let expanded: Vec<_> = self.outlines.iter().map(|ps| self.expand(ps, r)).collect();
            let mut data: Vec<Paths> = Vec::with_capacity(expanded.len());
            for i in 0..expanded.len() {
                data.push(if self.repeats(i) { data[i - 1].clone() } else { self.collide(&expanded, r, i) });
            }
            data
        })
    }
    fn expand(&self, outline: &Paths, r: i64) -> Paths {
        let d = r + self.settings.minimum;
        if d == 0 { union(outline) } else { offset(&union_ex(outline), d as f32, MITER) }
    }
    /// Whether everything that the collision of a layer depends on is the same one layer below.
    fn repeats(&self, i: usize) -> bool {
        let s = self.settings;
        let start = i.saturating_sub(s.bottom);
        let end = i + s.top + 1;
        start > 0
            && end <= self.outlines.len()
            && self.blockers.get(i) == self.blockers.get(i - 1)
            && self.outlines[start..end] == self.outlines[start - 1..end - 1]
    }
    fn collide(&self, expanded: &[Paths], r: i64, i: usize) -> Paths {
        let s = self.settings;
        let mut ps = expanded[i.saturating_sub(s.bottom)..=i].concat();
        for (j, above) in self.outlines[i + 1..].iter().take(s.top).enumerate() {
            let d = if s.top == 1 {
                s.minimum / 2
            } else {
                (s.minimum as f64 - (j + 1) as f64 * s.minimum as f64 / s.top as f64) as i64
            };
            ps.extend(offset(&union_ex(above), (r + d) as f32, MITER));
        }
        if let Some(mask) = self.blockers.get(i) {
            ps.extend(offset(&union_ex(mask), r as f32, MITER));
        }
        polygons_simplify(&union(&ps), s.resolution)
    }
    /// Where the model leaves room for a branch without a radius.
    fn place(&self, i: usize) -> Paths {
        let s = self.settings;
        let Some(below) = i.checked_sub(s.bottom + 1) else { return vec![] };
        let mut current = self.expand(&self.outlines[i], 0);
        if let Some(mask) = self.blockers.get(below) {
            current.extend_from_slice(mask);
            current = union(&current);
        }
        let base = offset(&self.outlines[below], s.minimum as f32, Join::MITER);
        polygons_simplify(&diff(&base, &current), s.resolution)
    }
    pub fn placeable(&self, r: i64) -> Column {
        let r = self.ceil_radius(r, true);
        if !self.settings.on_model {
            return self.collision(0, true);
        }
        if r == 0 {
            return self.placeable.get(0, || (0..self.outlines.len()).map(|i| self.place(i)).collect());
        }
        let smallest = self.placeable(0);
        self.placeable.get(r, || smallest.iter().map(|ps| self.shrink(ps, r)).collect())
    }
    fn shrink(&self, place: &Paths, r: i64) -> Paths {
        offset(&union_ex(place), -((r + self.settings.xy) as f32), MITER)
    }
    /// Fill caches for radii reached by a branch descending from the highest layer.
    pub fn precalculate(&self, max_layer: usize) {
        let s = self.settings;
        let delta = s.xy - s.minimum;
        let mut radii = std::collections::BTreeSet::new();
        for d in 0..=max_layer {
            let r = s.radius(d, 0.);
            for radius in [r, r + delta, s.recommended_min_radius(max_layer - d) + delta] {
                radii.insert(self.ceil_radius(radius, true));
            }
        }
        let radii: Vec<_> = radii.into_iter().collect();
        let count = self.outlines.len();
        let mut wide = radii.clone();
        wide.extend([self.ceil_radius(0, true), self.ceil_radius(0, false), self.ceil_radius(s.branch, false)]);
        wide.sort_unstable();
        wide.dedup();
        wide.par_iter().filter(|r| !self.collisions.has(r)).for_each(|&r| {
            let expanded: Vec<_> = self.outlines.par_iter().map(|ps| self.expand(ps, r)).collect();
            let mut data: Vec<Option<Paths>> =
                (0..count).into_par_iter().map(|i| (!self.repeats(i)).then(|| self.collide(&expanded, r, i))).collect();
            for i in 1..count {
                if data[i].is_none() {
                    data[i] = data[i - 1].clone()
                }
            }
            self.collisions.insert(r, data.into_iter().flatten().collect());
        });
        if s.on_model {
            if !self.placeable.has(&0) {
                self.placeable.insert(0, (0..count).into_par_iter().map(|i| self.place(i)).collect());
            }
            let smallest = self.placeable(0);
            radii.par_iter().filter(|r| !self.placeable.has(r)).for_each(|&r| {
                self.placeable.insert(r, smallest.par_iter().map(|ps| self.shrink(ps, r)).collect());
            });
        }
        radii.par_iter().for_each(|&r| {
            if self.is_small(r) {
                self.holefree(r);
            }
        });
        let mut columns = vec![];
        for &r in &radii {
            for kind in [Avoidance::Fast, Avoidance::FastSafe, Avoidance::Slow] {
                if kind != Avoidance::FastSafe || self.is_small(r) {
                    columns.push((r, Some((kind, false)), false));
                    if s.on_model {
                        columns.push((r, Some((kind, true)), false));
                    }
                }
            }
            if count > 1 {
                columns.push((r, None, false));
                if delta != 0 {
                    columns.push((r, None, true));
                }
            }
        }
        // A column takes its layers one after the other, so there is nothing to gain from splitting further.
        columns.into_par_iter().with_max_len(1).for_each(|(r, avoidance, minimum)| {
            if let Some((kind, to_model)) = avoidance {
                self.avoidance(r, kind, to_model, true);
            } else {
                self.wall(r, 1, minimum);
            }
        });
    }
    pub fn clear_all_but_object_collision(&mut self) {
        self.walls = Cache::default();
        self.holefree = Cache::default();
        self.placeable.retain(|&r| r == 0);
        self.avoidance = Cache::default();
    }
    pub fn clear(&mut self) {
        self.clear_all_but_object_collision();
        self.placeable = Cache::default();
        self.collisions = Cache::default();
    }
    pub fn next_radius(&self, r: i64, minimum: bool) -> i64 {
        let delta = if minimum { 0 } else { self.settings.xy - self.settings.minimum };
        self.ceil_radius(r + delta, true) - delta
    }
    pub fn wall(&self, r: i64, i: usize, minimum: bool) -> AtLayer {
        if i == 0 {
            return AtLayer(self.collision(r, minimum), 0);
        }
        let wide = self.collision(r, true);
        let narrow = self.collision(0, minimum);
        let key = (self.ceil_radius(r, true), self.ceil_radius(0, minimum));
        let column = self.walls.get(key, || {
            let mut areas = vec![narrow[0].clone()];
            for j in 1..self.outlines.len() {
                if j > 1 && narrow[j] == narrow[j - 1] && wide[j - 1] == wide[j - 2] {
                    areas.push(areas[j - 1].clone());
                    continue;
                }
                areas.push(polygons_simplify(&intersection(&narrow[j], &wide[j - 1]), self.settings.resolution));
            }
            areas
        });
        AtLayer(column, i)
    }
    /// `r` is a radius of a column.
    fn is_small(&self, r: i64) -> bool {
        r < self.settings.branch + self.settings.xy - self.settings.minimum
    }
    fn holefree(&self, r: i64) -> Column {
        let s = self.settings;
        let large = self.ceil_radius(s.branch, false);
        let collision = self.collision(s.branch, false);
        let join = Join::new(JoinType::Round, s.resolution);
        self.holefree.get(r, || {
            collision
                .iter()
                .map(|ps| polygons_simplify(&offset(&union_ex(ps), (5 - large + r) as f32, join), s.resolution))
                .collect()
        })
    }
    pub fn avoidance(&self, r: i64, kind: Avoidance, to_model: bool, minimum: bool) -> Column {
        let s = self.settings;
        let r = self.ceil_radius(r, minimum);
        let small = self.is_small(r);
        let kind = if !small && kind == Avoidance::FastSafe { Avoidance::Fast } else { kind };
        let key = (r, kind, to_model);
        self.avoidance.get(key, || {
            let join = Join::new(JoinType::Round, s.resolution);
            let collision = self.collision(r, true);
            let outlines = if small && kind != Avoidance::Fast { self.holefree(r) } else { collision.clone() };
            let places = (to_model && s.on_model).then(|| self.placeable(r));
            let mut data = vec![collision[0].clone()];
            let distance = ((if kind == Avoidance::Slow { s.slow } else { s.fast }) - 2).max(0) as f32;
            let mut step = (1.9 * r.max(s.minimum) as f64) as f32;
            let mut count = (distance as i64 + step as i64 - 1) / (step as i64).max(1);
            count = count.max(1);
            let mut last = distance - (count - 1) as f32 * step;
            if last < 50_000. && count > 1 {
                count -= 1;
                step = distance / count as f32;
                last = step;
            }
            for i in 1..self.outlines.len() {
                if i > 1
                    && data[i - 1] == data[i - 2]
                    && outlines[i] == outlines[i - 1]
                    && places.as_ref().is_none_or(|p| p[i] == p[i - 1])
                {
                    data.push(data[i - 1].clone());
                    continue;
                }
                let mut area = data.last().unwrap().clone();
                for j in 0..count {
                    let mut ps = outlines[i].clone();
                    ps.extend(offset(&area, -if j + 1 == count { last } else { step }, join));
                    area = union(&ps);
                }
                if let Some(places) = &places {
                    area = diff(&area, &places[i]);
                }
                data.push(polygons_simplify(&area, s.resolution));
            }
            data
        })
    }
}

/// What the overhangs of one layer start: roofs, roofs that reach the bed, and points for branches.
#[derive(Default)]
struct Starts {
    roofs: Vec<Vec<Paths>>,
    plates: Vec<Paths>,
    tips: Vec<(orca_geometry::Point, usize, usize)>,
}

/// Grow organic supports from projected roofs and isolated contact points.
pub(crate) fn organic_supports(
    print: &orca_slicer::print::PrintSettings,
    o: &orca_slicer::print::PrintObject,
    q: &crate::SupportParameters,
    masks: &crate::Annotations,
    areas: &[crate::Overhangs],
) -> orca_slicer::print::Result<InterfacePlacer> {
    use orca_geometry::{ExPolygon, Safety, diff_clipped};

    use orca_toolpath::FlowRole;
    let p = &o.slicing;
    let c = &o.config;
    let mut external = 0_f64;
    for region in &o.regions.all {
        external =
            external.max(region.flow(print, c, FlowRole::ExternalPerimeter, c.layer_height, false)?.width as f64);
    }
    let scale = print.scale;
    let s = TreeSettings::new(&print.config, c, p, q.base.scaled_width(scale), external);
    let mut placer = InterfacePlacer::default();
    if p.has_raft() {
        let i = s.raft.partition_point(|&z| z <= p.raft_contact_top_z + EPSILON).saturating_sub(1);
        let slices = &o.layers[0].lslices;
        let paths = if c.raft_expansion > 0. {
            offset(slices, scale.scale(c.raft_expansion) as f32, Join::MITER)
        } else {
            slices.iter().flat_map(ExPolygon::contours).cloned().collect()
        };
        placer.add_roof(p, &s, &q.counts, i, 0, paths);
    }
    let mut tips = vec![];
    let connect = (s.line_width as f64 * 100. / s.top_rate + (2 * s.tip - s.line_width).max(0) as f64).trunc();
    let bed = crate::bed::tree_bed(print, o.instances[0].shift);
    let supported: Vec<_> = areas
        .iter()
        .enumerate()
        .filter(|(_, area)| area.areas().next().is_some() || !area.vertical.is_empty())
        .filter_map(|(i, area)| Some(((i + s.raft.len()).checked_sub(s.top + 1)?, area)))
        .filter(|&(layer, _)| layer > 0)
        .collect();
    let support_count = supported.iter().map(|&(layer, _)| layer + 1).fold(s.raft.len(), usize::max);
    let mut volumes = None;
    if let Some(&(highest, _)) = supported.last() {
        let build = || {
            let filaments = o.object_filaments(print.config.filament_diameter.len(), o.has_brim());
            let extra = crate::bed::exclusions(
                print,
                o,
                &filaments,
                s.raft
                    .iter()
                    .scan(0., |prev, &z| Some((Kind::Unknown, std::mem::replace(prev, z), z)))
                    .chain(o.layers.iter().map(|l| (Kind::Unknown, l.print_z - l.height, l.print_z))),
            );
            TreeModelVolumes::with_offset(&s, &o.layers, &masks.blockers, &extra, o.belt_global_z)
        };
        volumes.insert(build()).precalculate(highest);
    }
    let start = |volumes: &TreeModelVolumes<'_>, layer: usize, area: &crate::Overhangs| {
        let mut out = Starts::default();
        let tips = &mut out.tips;
        let forbidden = |index: usize| {
            let min = s.xy > s.minimum;
            let paths = if s.on_model {
                volumes.collision(s.tip, min)
            } else {
                volumes.avoidance(s.tip, Avoidance::Fast, false, min)
            };
            offset(&union_ex(&paths[index]), 5000., MITER)
        };
        let mut raw: Paths =
            area.detected.iter().chain(&area.enforced).flat_map(ExPolygon::contours).cloned().collect();
        for tail in &area.tails {
            raw.extend(offset(std::slice::from_ref(tail), 200_000., Join::MITER))
        }
        raw.extend(area.vertical.iter().map(|&(p, _)| route::circle(p, 500000.)));
        let blocked = forbidden(layer);
        let mut roofs = diff_clipped(&union(&raw), &blocked, Safety::None, scale);
        let remaining =
            intersection(&diff(&raw, &offset(&union_ex(&roofs), s.line_width as f32 * 0.5, MITER)), &blocked);
        let mut regular_tips = vec![];
        if !remaining.is_empty() {
            let collision_column = volumes.collision(0, true);
            let collision = &collision_column[layer];
            let extra = (s.tip - s.line_width / 2).max(0) + if s.xy > s.minimum { s.line_width / 2 } else { 0 };
            let mut distance = 0;
            let mut remaining = remaining;
            let mut regular = roofs.clone();
            while !remaining.is_empty() && distance + s.line_width / 8 < extra {
                let step = if distance + 2 * s.line_width > s.tip {
                    s.line_width / 8
                } else {
                    ((s.tip as f64).powi(2) - ((s.tip - s.line_width / 2) as f64).powi(2)).sqrt() as i64
                };
                distance = (distance + step.max(1)).min(extra);
                let grow = |paths: &[Polygon], amount: i64| {
                    let mut paths = union(paths);
                    let step = (s.minimum + s.line_width).max(1);
                    let round = Join::new(JoinType::Round, 10_000.);
                    for _ in 0..amount / step {
                        paths = diff(&offset(&paths, step as f32, round), collision)
                    }
                    if amount % step > 100 {
                        paths = offset(&paths, (amount % step) as f32, round)
                    }
                    diff(&polygons_simplify(&paths, 15000.), collision)
                };
                remaining = diff(&remaining, &grow(&regular, distance * 3 / 2));
                regular.extend(diff(&grow(&remaining, distance), &blocked));
                regular = union(&regular);
            }
            if s.roof_layers == 0 {
                roofs = regular;
            } else {
                for part in union_ex(&orca_geometry::diff_with(&regular, &roofs, Safety::Offset)) {
                    for point in sample::overhang(
                        &s,
                        q,
                        &part.contours().cloned().collect::<Vec<_>>(),
                        layer,
                        false,
                        connect,
                        false,
                    ) {
                        regular_tips.push((point, layer, 0))
                    }
                }
            }
        }
        for roof in union_ex(&roofs) {
            let mut paths: Paths = roof.contours().cloned().collect();
            let mut levels = vec![];
            for j in (0..layer).rev().take(s.roof_layers) {
                let next = diff(&paths, &forbidden(j));
                if next.iter().map(Polygon::area).sum::<f64>() < 1e12 {
                    break;
                }
                levels.push(paths);
                paths = next;
            }
            let mut depth = levels.len();
            let mut recovered = vec![];
            if depth > 0 && depth < s.roof_layers && depth < layer {
                let i = layer - depth + 1;
                for l in crate::toolpaths::organic_lines(q, &levels[depth - 1], true, i, s.branch_distance) {
                    for point in sample::tips(l.points, connect, 1) {
                        let status = volumes.status(point, i);
                        if status != LineStatus::Invalid && volumes.can_descend(point, i, status) {
                            recovered.push(point)
                        }
                    }
                }
            }
            if recovered.is_empty()
                && depth > 0
                && crate::toolpaths::organic_lines(q, &paths, true, layer - depth + 1, s.branch_distance).is_empty()
                && let Some(idx) = levels.iter().enumerate().position(|(i, roof)| {
                    crate::toolpaths::organic_lines(q, roof, true, layer - i, s.branch_distance).is_empty()
                })
            {
                depth = idx;
                levels.truncate(idx)
            }
            out.roofs.push(levels);
            if !recovered.is_empty() {
                tips.extend(recovered.into_iter().map(|point| (point, layer - depth, depth)))
            } else if depth == layer {
                out.plates.push(paths);
            } else {
                for point in sample::overhang(
                    &s,
                    q,
                    &paths,
                    layer - depth.saturating_sub(1),
                    depth > 0,
                    connect,
                    depth == 0 && s.roof_layers > 0,
                ) {
                    tips.push((point, layer - depth, depth))
                }
            }
        }
        tips.extend(regular_tips);
        out
    };
    if let Some(volumes) = &volumes {
        let starts: Vec<_> = supported.par_iter().map(|&(layer, area)| start(volumes, layer, area)).collect();
        for (&(layer, _), out) in supported.iter().zip(starts) {
            for levels in out.roofs {
                placer.add_roofs(p, &s, &q.counts, layer, levels)
            }
            for paths in out.plates {
                placer.add_roof_build_plate(p, &s, &q.counts, layer, paths)
            }
            tips.extend(out.tips)
        }
    }
    if let Some(volumes) = volumes.as_mut() {
        let mut seen = std::collections::HashSet::new();
        let mut ready = vec![];

        for (point, mut layer, depth) in tips {
            let status = volumes.status(point, layer);
            if status == LineStatus::Invalid {
                continue;
            }
            let mut depth = depth;
            let force = p.zero_gap_interface_top || (s.tip as f64).powi(2) * PI > 1e12;
            if force {
                while depth < s.roof_layers {
                    if layer == 0 || !volumes.can_descend(point, layer, status) {
                        break;
                    }
                    let mut circle = route::circle(orca_geometry::Point::default(), 10000.);
                    for corner in &mut circle.points {
                        *corner = point + corner.mul_trunc((s.tip / 10000) as f64)
                    }
                    placer.add_roof(p, &s, &q.counts, layer, depth, vec![circle]);
                    layer -= 1;
                    depth += 1;
                }
            }
            let grid = ((s.tip + 1) / 10).max(1);
            if !seen.insert((point.x / grid, point.y / grid, layer)) {
                continue;
            }
            ready.push((point, layer, status, depth, s.roof_layers.saturating_sub(depth), force))
        }
        if p.has_raft() {
            use orca_geometry::EdgeGrid;
            let first = p.raft_layers() - 1;
            placer.contacts.retain(|&i, _| i >= first);
            ready.retain(|&(_, i, ..)| i >= first);
            if c.raft_expansion > 0.
                && let Some(raft) = placer.contacts.get_mut(&first)
            {
                let paths = raft.polygons.iter().map(|p| p.points.clone()).collect::<Vec<_>>();
                let threshold = scale.scaled(2. * c.raft_expansion);
                if let Ok(grid) = EdgeGrid::new(&paths, 10_000_000, false) {
                    ready.retain(|&(pos, i, ..)| {
                        i != first || !grid.signed_distance(pos, threshold).is_some_and(|d| d < 0.)
                    });
                }
            }
        }

        let mut nodes = route::route(volumes, ready);
        let collision = volumes.collision(0, true);
        branch::smooth(&s, p, &collision, &mut nodes);
        draw::draw(volumes, p, &bed, &nodes, &mut placer, &q.counts, support_count);
    }
    Ok(placer)
}
