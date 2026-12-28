//! Arachne/WallToolPaths.cpp.
use crate::{ExtrusionLine, Strategy, extrusion::length, graph::Graph, outline::prepare, stitch};
use orca_config::static_config::{PrintConfig, PrintObjectConfig};
use orca_geometry::{FillRule, Polygon, Scale, union_filled};
use orca_voronoi::BvError;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct WallParams {
    pub min_bead_width: f32,
    pub min_feature_size: f32,
    pub min_length_factor: f32,
    pub wall_transition_length: f32,
    pub wall_transition_angle: f32,
    pub wall_transition_filter_deviation: f32,
    pub wall_distribution_count: i32,
    pub is_top_or_bottom_layer: bool,
    pub wall_maximum_resolution: i64,
    pub wall_maximum_deviation: i64,
}
impl WallParams {
    pub fn new(scale: Scale) -> Self {
        Self {
            min_bead_width: 0.,
            min_feature_size: 0.,
            min_length_factor: 0.5,
            wall_transition_length: 0.,
            wall_transition_angle: 10.,
            wall_transition_filter_deviation: 0.,
            wall_distribution_count: 1,
            is_top_or_bottom_layer: false,
            wall_maximum_resolution: scale.scaled(0.5),
            wall_maximum_deviation: scale.scaled(0.025),
        }
    }
    pub fn from_config(layer: i32, obj: &PrintObjectConfig, print: &PrintConfig, scale: Scale) -> Option<Self> {
        let nozzle = print.nozzle_diameter.iter().copied().reduce(f64::min)?;
        let mm = |v: f64| (v * 0.01 * nozzle) as f32;
        Some(Self {
            min_bead_width: mm(if layer == 0 { obj.initial_layer_min_bead_width } else { obj.min_bead_width }),
            min_feature_size: mm(obj.min_feature_size),
            min_length_factor: if obj.min_length_factor == 0. { 0.5 } else { obj.min_length_factor as f32 },
            wall_transition_length: mm(obj.wall_transition_length),
            wall_transition_angle: obj.wall_transition_angle as f32,
            wall_transition_filter_deviation: mm(obj.wall_transition_filter_deviation),
            wall_distribution_count: obj.wall_distribution_count,
            is_top_or_bottom_layer: false,
            wall_maximum_resolution: scale.scaled(if obj.wall_maximum_resolution == 0. {
                0.5
            } else {
                obj.wall_maximum_resolution
            }),
            wall_maximum_deviation: scale.scaled(if obj.wall_maximum_deviation == 0. {
                0.025
            } else {
                obj.wall_maximum_deviation
            }),
        })
    }
}
#[derive(Default, Debug)]
pub struct WallToolPaths {
    pub toolpaths: Vec<Vec<ExtrusionLine>>,
    pub inner_contour: Vec<Polygon>,
}
impl WallToolPaths {
    pub fn generate(
        input: &[Polygon],
        spacing: [i64; 2],
        count: usize,
        offset: i64,
        height: f64,
        p: &WallParams,
        scale: Scale,
    ) -> Result<Self, BvError> {
        if count == 0 {
            return Ok(Self { toolpaths: Vec::new(), inner_contour: input.to_vec() });
        }
        let [outer, inner] = spacing;
        let res = p.wall_maximum_resolution;
        let dev = p.wall_maximum_deviation;
        let polys = prepare(input, res, dev, outer, scale);
        if polys.iter().map(Polygon::area).sum::<f64>() <= 0. {
            return Ok(Self::default());
        }
        // The Flow spacing conversion rounds to float before computing thresholds.
        let width = |w| {
            (scale.unscaled_f32(w) as f64 + height as f32 as f64 * (1. - 0.25 * std::f64::consts::PI)) as f32 as f64
        };
        let min_bead = scale.scaled_f32(p.min_bead_width);
        let min = scale.unscaled(min_bead);
        let s = Strategy {
            scale,
            outer,
            inner,
            transition_length: scale.scaled_f32(p.wall_transition_length),
            angle: std::f32::consts::PI * p.wall_transition_angle / 180.,
            thin_walls: true,
            min_bead,
            min_feature: scale.scaled_f32(p.min_feature_size),
            split: (2. * min / width(outer) - 1.).clamp(0.01, 0.99),
            add: (min / width(inner)).clamp(0.01, 0.99),
            limit: if count < (i64::MAX / 2) as usize { 2 * count as i64 } else { i64::MAX },
            offset,
            radius: p.wall_distribution_count,
            min_ratio: 0.5,
        };
        let mut graph = Graph::construct(&polys, scale.scaled(0.8), s.angle as f64)?;
        graph.transition(&s, false, scale.scaled_f32(100.), scale.scaled_f32(p.wall_transition_filter_deviation));
        let mut out = Self::default();
        for raw in graph.segments(&s, s.transition_length) {
            let mut lines = stitch(&raw, inner, scale);
            let mut i = 0;
            while i < lines.len() {
                let line = &lines[i];
                let min = line.junctions.iter().map(|j| j.width).min().unwrap();
                let threshold =
                    if p.is_top_or_bottom_layer { min / 2 } else { (min as f32 * p.min_length_factor) as i64 };
                // shorterThan includes the return to the first point, even on open lines.
                if line.odd
                    && !line.closed
                    && line.length() + length(line.junctions[0].p, line.junctions.last().unwrap().p) < threshold
                {
                    lines.swap_remove(i);
                } else {
                    i += 1
                }
            }
            let Some(last) = lines.last() else { continue };
            if last.junctions[0].width == 0 {
                for line in lines {
                    if !line.odd && line.closed {
                        out.inner_contour.push(Polygon { points: line.to_points() })
                    }
                }
            } else {
                for line in &mut lines {
                    line.simplify(res * res, dev * dev, scale.scaled(2.), scale)
                }
                out.toolpaths.push(lines)
            }
        }
        out.inner_contour = union_filled(&out.inner_contour, FillRule::EvenOdd);
        Ok(out)
    }
    pub fn region_order(input: &[&ExtrusionLine], outer_first: bool) -> Vec<(usize, usize)> {
        let max = input.iter().flat_map(|l| &l.junctions).map(|j| j.width).max().unwrap_or(0);
        if max == 0 {
            return Vec::new();
        }
        let size = (max as f32 * 1.9) as i64;
        let mut grid = HashMap::<_, Vec<_>>::new();
        let mut order = CellOrder::default();
        for (i, l) in input.iter().enumerate() {
            for j in &l.junctions {
                let key = (j.p.x / size, j.p.y / size);
                let cell = grid.entry(key).or_default();
                order.insert(key, cell.is_empty());
                cell.push((i, j));
            }
        }
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        for key in order.keys() {
            for &(i, j) in grid[&key].iter().rev() {
                for y in (j.p.y - size) / size..=(j.p.y + size) / size {
                    for x in (j.p.x - size) / size..=(j.p.x + size) / size {
                        let Some(other) = grid.get(&(x, y)) else { continue };
                        for &(k, q) in other.iter().rev() {
                            let (a, b) = (input[i].inset, input[k].inset);
                            if a.abs_diff(b) != 1 {
                                continue;
                            }
                            let d = (((j.width + q.width) / 2) as f32 * 1.9) as i64;
                            let v = j.p - q.p;
                            if d < 0 || v.x * v.x + v.y * v.y > d * d {
                                continue;
                            }
                            let pair = if (b < a) == outer_first { (k, i) } else { (i, k) };
                            if seen.insert(pair) {
                                result.push(pair)
                            }
                        }
                    }
                }
            }
        }
        result
    }
}

// libstdc++ unordered_multimap places new buckets and new key groups at
// the front. Rehash visits groups in the old iteration order.
type Key = (i64, i64);
#[derive(Default)]
struct CellOrder {
    count: usize,
    limit: usize,
    buckets: HashMap<usize, Vec<Key>>,
    order: Vec<usize>,
}
impl CellOrder {
    fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.order.iter().rev().flat_map(|i| self.buckets[i].iter().rev().copied())
    }
    fn bucket(key: Key, limit: usize) -> usize {
        let hash = ((89 * 31 + key.0) * 31 + key.1) as usize;
        hash % limit
    }
    fn push(&mut self, key: Key) {
        let id = Self::bucket(key, self.limit);
        let bucket = self.buckets.entry(id).or_default();
        if bucket.is_empty() {
            self.order.push(id)
        }
        bucket.push(key)
    }
    fn insert(&mut self, key: Key, new: bool) {
        const PRIMES: &[usize] = &[
            13,
            29,
            59,
            127,
            257,
            541,
            1109,
            2357,
            5087,
            10273,
            20753,
            42043,
            85229,
            172933,
            351061,
            712697,
            1447153,
            2938679,
            5967347,
            12117689,
            24607243,
            49969847,
            101473717,
            206062531,
            418451333,
            849749479,
            1725587117,
            3504151727,
            8589934583,
            25769803693,
        ];
        if self.count == self.limit {
            let old = std::mem::take(self);
            self.limit = PRIMES.iter().copied().find(|&x| x > old.limit).unwrap_or(usize::MAX);
            self.count = old.count;
            // During rehash a consecutive run in one new bucket stays
            // in order, even if it spans several distinct keys.
            let keys: Vec<_> = old.keys().collect();
            let limit = self.limit;
            for run in keys.chunk_by(|&a, &b| Self::bucket(a, limit) == Self::bucket(b, limit)) {
                for &k in run.iter().rev() {
                    self.push(k)
                }
            }
        }
        if new {
            self.push(key)
        }
        self.count += 1
    }
}
