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
use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_PI_2, PI},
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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Avoidance {
    Slow,
    FastSafe,
    Fast,
}

/// Cache a column of layers for each distinct collision radius.
pub struct TreeModelVolumes<'a> {
    settings: &'a TreeSettings,
    outlines: Vec<Paths>,
    floors: Paths,
    blockers: Vec<Paths>,
    collisions: BTreeMap<i64, Vec<Paths>>,
    walls: BTreeMap<(i64, i64), Vec<Paths>>,
    holefree: BTreeMap<i64, Vec<Paths>>,
    placeable: BTreeMap<i64, Vec<Paths>>,
    avoidance: BTreeMap<(i64, Avoidance, bool), Vec<Paths>>,
}
impl<'a> TreeModelVolumes<'a> {
    pub fn new(s: &'a TreeSettings, layers: &[Layer], blockers: &[Paths], extra: &[Paths]) -> Self {
        Self::with_offset(s, layers, blockers, extra, 0.)
    }

    fn with_offset(s: &'a TreeSettings, layers: &[Layer], blockers: &[Paths], extra: &[Paths], dz: f64) -> Self {
        let mut outlines = vec![vec![]; s.raft.len()];
        for l in layers {
            let ps: Vec<_> = l.lslices.iter().flat_map(|e| e.contours()).cloned().collect();
            outlines.push(polygons_simplify(&ps, s.resolution));
        }
        let mut masks = vec![vec![]; s.raft.len()];
        masks.extend_from_slice(blockers);
        masks.resize_with(masks.len().max(extra.len()), Vec::new);
        for (m, e) in masks.iter_mut().zip(extra) {
            m.extend_from_slice(e);
            *m = union(m);
        }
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
            collisions: BTreeMap::new(),
            walls: BTreeMap::new(),
            holefree: BTreeMap::new(),
            placeable: BTreeMap::new(),
            avoidance: BTreeMap::new(),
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
    pub fn collision_lower_bound(&self, r: i64, i: usize) -> Option<(i64, &[Polygon])> {
        self.collisions.range(..=r).next_back().and_then(|(&r, ls)| ls.get(i).map(|ps| (r, ps.as_slice())))
    }
    pub fn collision(&mut self, r: i64, minimum: bool) -> &[Paths] {
        let r = self.ceil_radius(r, minimum);
        let s = self.settings;
        self.collisions.entry(r).or_insert_with(|| {
            let expanded: Vec<_> =
                self.outlines
                    .iter()
                    .map(|ps| {
                        if r + s.minimum == 0 {
                            union(ps)
                        } else {
                            offset(&union_ex(ps), (r + s.minimum) as f32, MITER)
                        }
                    })
                    .collect();
            let mut data: Vec<Paths> = Vec::with_capacity(expanded.len());
            let mut places = vec![vec![]; expanded.len()];
            for i in 0..expanded.len() {
                let start = i.saturating_sub(s.bottom);
                let end = (i + s.top + 1).min(expanded.len());
                if start > 0
                    && i + s.top < expanded.len()
                    && self.blockers.get(i) == self.blockers.get(i - 1)
                    && self.outlines[start..end] == self.outlines[start - 1..end - 1]
                    && (r != 0 || !s.on_model)
                {
                    data.push(data[i - 1].clone());
                    continue;
                }
                let mut ps = expanded[start..=i].concat();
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
                data.push(polygons_simplify(&union(&ps), s.resolution));
                if s.on_model && r == 0 && i > s.bottom {
                    let below = i - s.bottom - 1;
                    let mut current = expanded[i].clone();
                    if let Some(mask) = self.blockers.get(below) {
                        current.extend_from_slice(mask);
                        current = union(&current);
                    }
                    let base = offset(&self.outlines[below], s.minimum as f32, Join::MITER);
                    places[i] = polygons_simplify(&diff(&base, &current), s.resolution);
                }
            }
            if s.on_model && r == 0 {
                self.placeable.insert(0, places);
            }
            data
        })
    }
    pub fn placeable(&mut self, r: i64) -> &[Paths] {
        let r = self.ceil_radius(r, true);
        self.collision(0, true);
        if !self.settings.on_model {
            return &self.collisions[&0];
        }
        if !self.placeable.contains_key(&r) {
            let data = self.placeable[&0]
                .iter()
                .map(|ps| offset(&union_ex(ps), -((r + self.settings.xy) as f32), MITER))
                .collect();
            self.placeable.insert(r, data);
        }
        &self.placeable[&r]
    }
    /// Fill caches for radii reached by a branch descending from the highest layer.
    pub fn precalculate(&mut self, max_layer: usize) {
        let s = self.settings;
        let delta = s.xy - s.minimum;
        let mut radii = std::collections::BTreeSet::new();
        for d in 0..=max_layer {
            let r = s.radius(d, 0.);
            for radius in [r, r + delta, s.recommended_min_radius(max_layer - d) + delta] {
                radii.insert(self.ceil_radius(radius, true));
            }
        }
        self.collision(0, true);
        self.collision(0, false);
        self.collision(s.branch, false);
        for r in radii {
            self.collision(r, true);
            if s.on_model {
                self.placeable(r);
            }
            for kind in [Avoidance::Fast, Avoidance::FastSafe, Avoidance::Slow] {
                self.avoidance(r, kind, false, true);
                if s.on_model {
                    self.avoidance(r, kind, true, true);
                }
            }
            if self.outlines.len() < 2 {
                continue;
            }
            self.wall(r, 1, false);
            if delta != 0 {
                self.wall(r, 1, true);
            }
        }
    }
    pub fn clear_all_but_object_collision(&mut self) {
        self.walls.clear();
        self.holefree.clear();
        self.placeable.retain(|&r, _| r == 0);
        self.avoidance.clear();
    }
    pub fn clear(&mut self) {
        self.clear_all_but_object_collision();
        self.placeable.clear();
        self.collisions.clear();
    }
    pub fn next_radius(&self, r: i64, minimum: bool) -> i64 {
        let delta = if minimum { 0 } else { self.settings.xy - self.settings.minimum };
        self.ceil_radius(r + delta, true) - delta
    }
    pub fn wall(&mut self, r: i64, i: usize, minimum: bool) -> &[Polygon] {
        if i == 0 {
            return &self.collision(r, minimum)[0];
        }
        let radius = self.ceil_radius(r, true);
        let zero = self.ceil_radius(0, minimum);
        self.collision(r, true);
        self.collision(0, minimum);
        let key = (radius, zero);
        let layers = self.walls.entry(key).or_insert_with(|| {
            let mut areas = vec![self.collisions[&zero][0].clone()];
            for j in 1..self.outlines.len() {
                if j > 1
                    && self.collisions[&zero][j] == self.collisions[&zero][j - 1]
                    && self.collisions[&radius][j - 1] == self.collisions[&radius][j - 2]
                {
                    areas.push(areas[j - 1].clone());
                    continue;
                }
                areas.push(polygons_simplify(
                    &intersection(&self.collisions[&zero][j], &self.collisions[&radius][j - 1]),
                    self.settings.resolution,
                ));
            }
            areas
        });
        &layers[i]
    }
    pub fn avoidance(&mut self, r: i64, kind: Avoidance, to_model: bool, minimum: bool) -> &[Paths] {
        let s = self.settings;
        let r = self.ceil_radius(r, minimum);
        let small = r < s.branch + s.xy - s.minimum;
        let kind = if !small && kind == Avoidance::FastSafe { Avoidance::Fast } else { kind };
        let key = (r, kind, to_model);
        if !self.avoidance.contains_key(&key) {
            let join = Join::new(JoinType::Round, s.resolution);
            let holefree = small && kind != Avoidance::Fast;
            let large = self.ceil_radius(s.branch, false);
            if holefree {
                self.collision(s.branch, false);
                self.holefree.entry(r).or_insert_with(|| {
                    self.collisions[&large]
                        .iter()
                        .map(|ps| polygons_simplify(&offset(&union_ex(ps), (5 - large + r) as f32, join), s.resolution))
                        .collect()
                });
            }
            if to_model && s.on_model {
                self.placeable(r);
            }
            let mut data = vec![self.collision(r, true)[0].clone()];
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
                let outlines = if holefree { &self.holefree[&r] } else { &self.collisions[&r] };
                if i > 1
                    && data[i - 1] == data[i - 2]
                    && outlines[i] == outlines[i - 1]
                    && (!to_model || !s.on_model || self.placeable[&r][i] == self.placeable[&r][i - 1])
                {
                    data.push(data[i - 1].clone());
                    continue;
                }
                let current = &outlines[i];
                let mut area = data.last().unwrap().clone();
                for j in 0..count {
                    let mut ps = current.clone();
                    ps.extend(offset(&area, -if j + 1 == count { last } else { step }, join));
                    area = union(&ps);
                }
                if to_model && s.on_model {
                    area = diff(&area, &self.placeable[&r][i]);
                }
                data.push(polygons_simplify(&area, s.resolution));
            }
            self.avoidance.insert(key, data);
        }
        &self.avoidance[&key]
    }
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
    let mut volumes = None;

    let mut tips = vec![];
    let mut support_count = s.raft.len();
    let connect = (s.line_width as f64 * 100. / s.top_rate + (2 * s.tip - s.line_width).max(0) as f64).trunc();
    let bed = crate::bed::tree_bed(print, o.instances[0].shift);
    for (i, area) in areas.iter().enumerate() {
        let Some(layer) = (i + s.raft.len()).checked_sub(s.top + 1) else { continue };
        if layer == 0 || (area.areas().next().is_none() && area.vertical.is_empty()) {
            continue;
        }

        support_count = support_count.max(layer + 1);
        let volumes = volumes.get_or_insert_with(|| {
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
        });
        let forbidden = |volumes: &mut TreeModelVolumes<'_>, index: usize| {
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
        let blocked = forbidden(volumes, layer);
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
                let next = diff(&paths, &forbidden(volumes, j));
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
            placer.add_roofs(p, &s, &q.counts, layer, levels);
            if !recovered.is_empty() {
                tips.extend(recovered.into_iter().map(|point| (point, layer - depth, depth)))
            } else if depth == layer {
                placer.add_roof_build_plate(p, &s, &q.counts, layer, paths);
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
        branch::smooth(&s, p, collision, &mut nodes);
        draw::draw(volumes, p, &bed, &nodes, &mut placer, &q.counts, support_count);
    }
    Ok(placer)
}
