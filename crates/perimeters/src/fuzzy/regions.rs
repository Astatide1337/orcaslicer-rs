use super::{FuzzySkin, split::split};
use crate::PerimeterGenerator;
use orca_arachne::{ExtrusionLine, Junction};
use orca_config::{placeholder::Mt19937, static_config::PrintRegionConfig};
use orca_geometry::*;
use std::cell::RefCell;

/// Keep one generator per worker across layers, just like the thread-local engine.
pub struct FuzzyInput<'a> {
    pub slice_z: f64,
    pub compatible_regions: &'a [(&'a PrintRegionConfig, &'a [Surface])],
    pub rng: &'a RefCell<Mt19937>,
}
type Region = (FuzzySkin, Vec<ExPolygon>);
pub(crate) struct FuzzyLayer<'a> {
    regions: Vec<Region>,
    supported: Option<Vec<ExPolygon>>,
    width: Coord,
    height: f64,
    input: Option<&'a FuzzyInput<'a>>,
    pub contour: bool,
    pub hole: bool,
}
impl<'a> FuzzyLayer<'a> {
    pub fn new(g: &'a PerimeterGenerator<'_>) -> Self {
        let mut regions: Vec<Region> = vec![];
        let mut contour = false;
        let mut hole = false;
        let mut max_thickness = 0;
        let scale = g.scale;
        let width = g.outer.scaled_width(scale);
        if let Some(input) = &g.fuzzy {
            for &(c, surfaces) in input.compatible_regions {
                let cfg = FuzzySkin {
                    kind: c.fuzzy_skin,
                    first_layer: c.fuzzy_skin_first_layer,
                    layer: g.layer,
                    thickness: scale.scaled(c.fuzzy_skin_thickness),
                    distance: scale.scaled(c.fuzzy_skin_point_distance),
                    mode: c.fuzzy_skin_mode,
                    noise: c.fuzzy_skin_noise_type,
                    noise_scale: c.fuzzy_skin_scale,
                    octaves: c.fuzzy_skin_octaves,
                    persistence: c.fuzzy_skin_persistence,
                    ripples: c.fuzzy_skin_ripples_per_layer,
                    offset: c.fuzzy_skin_ripple_offset,
                    layers_between: c.fuzzy_skin_layers_between_ripple_offset,
                    scale,
                };
                let (a, b) = (cfg.should_fuzzify(0, true), cfg.should_fuzzify(0, false));
                contour |= a;
                hole |= b;
                if a || b {
                    max_thickness = max_thickness.max(cfg.thickness)
                }
                let i = regions.iter().position(|r| r.0 == cfg).unwrap_or_else(|| {
                    regions.push((cfg, vec![]));
                    regions.len() - 1
                });
                if input.compatible_regions.len() > 1 {
                    regions[i].1.extend(surfaces.iter().map(|s| s.expolygon.clone()))
                }
            }
        }
        let supported = if contour || hole {
            g.lower.map(|l| offset_ex(l, (width + max_thickness) as f32, Join::MITER))
        } else {
            None
        };
        if regions.len() == 1 {
            regions[0].1.clear()
        } else {
            for (_, p) in &mut regions {
                *p = union_safety_offset_ex(p)
            }
        }
        Self { regions, supported, width, height: g.layer_height, input: g.fuzzy.as_ref(), contour, hole }
    }
    fn merged(&self, inset: usize, contour: bool, closed: bool) -> Vec<Region> {
        let mut merged: Vec<Region> = vec![];
        for &(cfg, ref areas) in &self.regions {
            if !cfg.should_fuzzify(inset, contour) {
                continue;
            }
            if let Some((_, polys)) =
                merged.iter_mut().find(|(c, _)| FuzzySkin { kind: cfg.kind, first_layer: cfg.first_layer, ..*c } == cfg)
            {
                polys.extend_from_slice(areas);
            } else {
                merged.push((cfg, areas.clone()))
            }
        }
        for (_, p) in &mut merged {
            if !p.is_empty() {
                *p = union_ex(p)
            }
            if !closed {
                *p = offset_ex(p, (self.width / 10) as f32, Join::MITER)
            }
        }
        for i in 0..merged.len() {
            for j in i + 1..merged.len() {
                if !merged[i].1.is_empty() && !merged[j].1.is_empty() {
                    merged[i].1 = diff_ex(&merged[i].1, &merged[j].1)
                }
            }
        }
        if let Some(supported) = &self.supported {
            for (_, p) in &mut merged {
                *p = if p.is_empty() { supported.clone() } else { intersection_ex(p, supported) }
            }
        }
        merged
    }
    pub fn polygon(&self, p: &mut Polygon, inset: usize, contour: bool) {
        let Some(input) = self.input else { return };
        let regions = self.merged(inset, contour, true);
        let direct = regions.len() == 1 && self.supported.is_none() && regions[0].1.is_empty();
        for (cfg, area) in regions {
            let mut parts = split(p.points.clone(), &area, true, cfg.scale);
            if !direct && parts.is_empty() {
                continue;
            }
            let mut rng = input.rng.borrow_mut();
            let Some(start) = parts.iter().position(|v| !v.clipped) else {
                cfg.polyline(&mut p.points, true, input.slice_z, &mut rng);
                continue;
            };
            parts.rotate_left(start);
            let mut segment = vec![];
            p.points.clear();
            for (i, v) in parts.iter().chain(parts.first()).enumerate() {
                if v.clipped {
                    segment.push(v.p)
                } else if !segment.is_empty() {
                    segment.push(v.p);
                    p.points.push(segment[0]);
                    cfg.polyline(&mut segment, false, input.slice_z, &mut rng);
                    p.points.append(&mut segment);
                    p.points.push(v.p);
                } else if i < parts.len() {
                    p.points.push(v.p)
                }
            }
        }
    }
    pub fn line(&self, line: &mut ExtrusionLine, contour: bool) {
        let Some(input) = self.input else { return };
        let regions = self.merged(line.inset, contour, line.closed);
        let direct = regions.len() == 1 && self.supported.is_none() && regions[0].1.is_empty();
        for (cfg, area) in regions {
            let parts = split(line.to_points(), &area, false, cfg.scale);
            if !direct && parts.is_empty() {
                continue;
            }
            let mut rng = input.rng.borrow_mut();
            if parts.iter().all(|p| p.clipped) {
                cfg.extrusion(&mut line.junctions, line.closed, input.slice_z, self.height, &mut rng);
                continue;
            }
            let original = std::mem::take(&mut line.junctions);
            let out = &mut line.junctions;
            let mut segment = Vec::<Junction>::new();
            for (i, v) in parts.iter().enumerate() {
                let j = Junction { p: v.p, ..original[v.src()] };
                if !v.clipped && segment.is_empty() {
                    out.push(j);
                    continue;
                }
                segment.push(j);
                if !v.clipped || i + 1 == parts.len() {
                    let front = segment[0];
                    cfg.extrusion(&mut segment, false, input.slice_z, self.height, &mut rng);
                    if out.first().is_some_and(|q| q.p != front.p) {
                        out.push(front)
                    }
                    out.append(&mut segment);
                    // Upstream compares to the front even when appending the back.
                    if out.last().is_some_and(|q| q.p != front.p) {
                        out.push(j)
                    }
                }
            }
            if line.closed && !out.is_empty() && out[0].p != out.last().unwrap().p {
                let first = out[0];
                let last = out.last_mut().unwrap();
                last.p = first.p;
                last.width = first.width;
            }
        }
    }
}
