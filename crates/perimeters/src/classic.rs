//! Classic perimeter offsets, nesting, gap filling and infill boundaries.
use orca_config::{
    enums::{ArcFittingMode, WallDirection, WallSequence},
    static_config::{PrintConfig, PrintObjectConfig, PrintRegionConfig},
};
use orca_fill::variable_width;
use orca_geometry::*;
use orca_toolpath::*;

pub struct PerimeterGenerator<'a> {
    pub fuzzy: Option<crate::fuzzy::FuzzyInput<'a>>,
    pub slices: &'a [Surface],
    pub layer: i32,
    pub layer_height: f64,
    pub model_rotation_rad: f64,
    pub scale: Scale,
    pub outer: Flow,
    pub inner: Flow,
    pub solid: Flow,
    pub overhang: Flow,
    pub upper: Option<&'a [ExPolygon]>,
    pub upper_same_region: Option<&'a [Surface]>,
    pub lower: Option<&'a [ExPolygon]>,
    pub region: &'a PrintRegionConfig,
    pub object: &'a PrintObjectConfig,
    pub print: &'a PrintConfig,
    pub spiral: bool,
}
#[derive(Default)]
pub struct Perimeters {
    pub loops: ExtrusionEntityCollection,
    pub gaps: ExtrusionEntityCollection,
    pub fill: SurfaceCollection,
    pub no_overlap: Vec<ExPolygon>,
}
#[derive(Debug)]
pub enum PerimeterError {
    Flow(FlowError),
    Geometry(orca_voronoi::BvError),
}
impl From<FlowError> for PerimeterError {
    fn from(e: FlowError) -> Self {
        Self::Flow(e)
    }
}
impl From<orca_voronoi::BvError> for PerimeterError {
    fn from(e: orca_voronoi::BvError) -> Self {
        Self::Geometry(e)
    }
}
#[derive(Default)]
struct Ring {
    polygon: Polygon,
    depth: i32,
    hole: bool,
    thin: bool,
    narrow: bool,
    small: bool,
    children: Vec<Ring>,
}
fn nest(mut contours: Vec<Vec<Ring>>, mut holes: Vec<Vec<Ring>>) -> Vec<Ring> {
    for d in 0..holes.len() {
        for ring in std::mem::take(&mut holes[d]) {
            let q = ring.polygon.points[0];
            if let Some(parent) = holes[d + 1..]
                .iter_mut()
                .flatten()
                .chain(contours.iter_mut().rev().flatten())
                .find(|r| r.polygon.contains(q, true))
            {
                parent.children.push(ring)
            }
        }
    }
    for d in (1..contours.len()).rev() {
        for ring in std::mem::take(&mut contours[d]) {
            if let Some(parent) =
                contours[..d].iter_mut().rev().flatten().find(|r| r.polygon.contains(ring.polygon.points[0], true))
            {
                parent.children.push(ring)
            }
        }
    }
    contours.into_iter().next().unwrap_or_default()
}
fn depth(e: &ExtrusionEntity) -> i32 {
    match e {
        ExtrusionEntity::Loop(l) => l.inset_idx,
        ExtrusionEntity::Path(p) => p.inset_idx,
        _ => -1,
    }
}
fn sandwich(entities: &mut [ExtrusionEntity]) {
    let mut sorted = vec![];
    let mut skipped = vec![];
    for e in entities.iter() {
        if depth(e) == 0 {
            sorted.append(&mut skipped)
        }
        if matches!(depth(e), 0 | 1) { sorted.push(e) } else { skipped.push(e) }
    }
    sorted.append(&mut skipped);
    let mut pos = 0;
    let mut changes = vec![];
    while pos < sorted.len() {
        let mut outer = false;
        let mut first = false;
        let mut second = None;
        let mut end = sorted.len();
        for (i, e) in sorted.iter().enumerate().skip(pos) {
            match depth(e) {
                0 if outer && first && second.is_some() => {
                    end = i;
                    break;
                }
                0 => outer = true,
                1 if outer => first = true,
                2 if outer && second.is_none() => second = Some(i),
                _ => {}
            }
        }
        let Some(mid) = second.filter(|_| first) else { break };
        changes.extend(sorted[mid..end].iter().rev().chain(&sorted[pos..mid]).map(|e| (*e).clone()));
        pos = end;
    }
    drop(sorted);
    for (dst, src) in entities.iter_mut().zip(changes) {
        *dst = src
    }
}
impl PerimeterGenerator<'_> {
    fn traverse(
        &self,
        rings: &[Ring],
        thin: &[ThickPolyline],
        small: Flow,
        support: &mut crate::overhang::Support,
    ) -> Result<Vec<ExtrusionEntity>, FlowError> {
        let mut paths = vec![];
        for ring in rings {
            let (role, flow) = if ring.depth > 0 {
                (ExtrusionRole::Perimeter, self.inner)
            } else {
                (ExtrusionRole::ExternalPerimeter, if ring.small { small } else { self.outer })
            };
            let loop_role = if ring.hole {
                ExtrusionLoop::HOLE
            } else if ring.children.iter().any(|r| !r.hole) {
                0
            } else {
                ExtrusionLoop::INTERNAL
            };
            let attr = ExtrusionAttributes {
                role,
                width: flow.width,
                height: self.layer_height as f32,
                mm3_per_mm: flow.mm3_per_mm()?,
            };
            let mut polygon = std::borrow::Cow::Borrowed(&ring.polygon);
            if support.fuzzy.contour || support.fuzzy.hole {
                support.fuzzy.polygon(polygon.to_mut(), ring.depth as usize, !ring.hole);
            }
            let segments = self.segments(&polygon, ring.hole, attr, support)?;
            paths.push(ExtrusionEntity::Loop(ExtrusionLoop {
                paths: segments,
                inset_idx: ring.depth,
                loop_role,
                ..Default::default()
            }));
        }
        let thin: Vec<_> = thin
            .iter()
            .map(|path| {
                // Upstream reads the first n segment widths as junction widths.
                let mut line = orca_arachne::ExtrusionLine {
                    closed: path.path.points.first() == path.path.points.last(),
                    odd: true,
                    junctions: path
                        .path
                        .points
                        .iter()
                        .zip(&path.width)
                        .map(|(&p, &w)| orca_arachne::Junction { p, width: w as Coord, perimeter_index: 0 })
                        .collect(),
                    ..Default::default()
                };
                support.fuzzy.line(&mut line, true);
                line.to_thick_polyline()
            })
            .collect();
        paths.extend(variable_width(&thin, ExtrusionRole::ExternalPerimeter, self.outer, self.scale)?);
        let order = chain_extrusion_entities(&paths, Some(Point::new(0, 0)), false, self.scale);
        let mut paths: Vec<_> = paths.into_iter().map(Some).collect();
        let mut out = vec![];
        for (i, reverse) in order {
            let mut path = paths[i].take().unwrap();
            let Some(r) = rings.get(i) else {
                if reverse {
                    path.reverse()
                }
                out.push(path);
                continue;
            };
            let mut children = self.traverse(&r.children, &[], small, support)?;
            let ccw = (self.region.wall_direction == WallDirection::CounterClockwise) == (!r.hole || r.thin);
            if let ExtrusionEntity::Loop(l) = &path
                && l.polygon().is_counter_clockwise() != ccw
            {
                path.reverse()
            }
            if !r.hole {
                out.append(&mut children)
            }
            out.push(path);
            out.append(&mut children);
        }
        Ok(out)
    }
    /// Classic islands with optional lower-layer support.
    pub fn process_classic(&self) -> Result<Perimeters, PerimeterError> {
        let s = self.scale;
        let cfg = self.region;
        let mut out = Perimeters::default();
        let mut support = self.support();
        let ew = self.outer.scaled_width(s);
        let es = self.outer.scaled_spacing(s);
        let iw = self.inner.scaled_width(s);
        let is = self.inner.scaled_spacing(s);
        let solid = self.solid.scaled_spacing(s);
        let first = s.scaled_f32(
            0.5 * if cfg.precise_outer_wall && cfg.wall_sequence == WallSequence::InnerOuter {
                self.outer.width + self.inner.width
            } else {
                self.outer.spacing + self.inner.spacing
            },
        );
        let min = (is as f64 * 0.6) as Coord;
        let emin = (es as f64 * 0.6) as Coord;
        let narrow = (es as f64 * 0.78) as Coord;
        let small = self.outer.with_width((s.factor() * (ew as f64 - 0.11 * es as f64)) as f32)?;
        let gap_min = 0.2 * iw.min(ew) as f64 * 0.6;
        let extruder = self.print.get_extruder_index((cfg.outer_wall_filament_id - 1) as usize);
        let gap = cfg.gap_infill_speed.get(extruder).or(cfg.gap_infill_speed.first()).is_some_and(|&v| v > 0.);
        let resolution = s.scale(self.print.resolution.max(EPSILON));
        let tolerance = if self.print.enable_arc_fitting == ArcFittingMode::Enabled && !support.fuzzy.contour {
            0.2 * resolution
        } else {
            resolution
        };
        let all = self.counterbores(&mut out.fill);
        let surfaces: Vec<_> = all.iter().map(|p| p.expolygon.clone()).collect();
        for idx in chain_expolygons(&surfaces) {
            let surface = &all[idx];
            let mut count = cfg.wall_loops + i32::from(surface.extra_perimeters);
            if cfg.alternate_extra_wall && self.layer % 2 == 1 && !self.spiral && cfg.sparse_infill_density as i32 > 0 {
                count += 1
            }
            if self.layer == self.object.raft_layers && cfg.only_one_wall_first_layer && cfg.bottom_shell_layers > 0 {
                count = 1
            }
            let single_top = cfg.only_one_wall_top && cfg.top_shell_layers > 0;
            if single_top && self.upper.is_none() {
                count = count.min(1)
            }
            let mut p = surface.expolygon.clone();
            p.douglas_peucker(tolerance);
            let mut last = union_ex(&union(&p));
            let mut top = vec![];
            let mut has_top = false;
            let mut reclaimed = vec![];
            let mut gaps = vec![];
            let mut thin = vec![];
            let mut contours = vec![];
            let mut holes = vec![];
            if count > 0 {
                let requested = count;
                for i in 0..=requested {
                    let mut offsets = vec![];
                    let mut smaller = vec![];
                    if i == 0 {
                        if cfg.detect_thin_wall {
                            let half = emin as f64 / 2. - 1.;
                            offsets = offset2_ex(&last, -((ew as f64 / 2. + half) as f32), half as f32, Join::MITER);
                            let width = s.scaled((self.outer.nozzle_diameter / 3.) as f64);
                            let rest = diff_ex(&last, &offset(&offsets, ew as f32 / 2. + 10., Join::MITER));
                            for ex in opening_ex(&rest, width as f32 / 2., Join::MITER) {
                                thin.extend(ex.medial_axis(width as f64, (ew + first) as f64, s)?);
                            }
                        } else {
                            for ex in &last {
                                if offset2_ex(
                                    std::slice::from_ref(ex),
                                    -((ew + narrow) as f32 / 2.),
                                    narrow as f32 / 2.,
                                    Join::MITER,
                                )
                                .is_empty()
                                    && ex.area() < (ew + narrow) as f64 * s.scale(10.)
                                {
                                    smaller.extend(offset_ex(ex, -(small.scaled_width(s) as f32 / 2.), Join::MITER))
                                } else {
                                    offsets.extend(offset_ex(ex, -(ew as f32 / 2.), Join::MITER))
                                }
                            }
                        }
                        if self.spiral && (offsets.len() > 1 || smaller.len() > 1) {
                            keep_largest_contour_only(&mut offsets);
                            if offsets.is_empty() { keep_largest_contour_only(&mut smaller) } else { smaller.clear() }
                        }
                    } else {
                        let distance = if i == 1 { first } else { is };
                        let half = min as f64 / 2. - 1.;
                        offsets = offset2_ex(&last, -((distance as f64 + half) as f32), half as f32, Join::MITER);
                        if gap {
                            gaps.extend(diff_ex(
                                &offset(&last, -(distance as f32 / 2.), Join::MITER),
                                &offset(&offsets, distance as f32 / 2. + 10., Join::MITER),
                            ))
                        }
                    }
                    if offsets.is_empty() && smaller.is_empty() {
                        count = i;
                        last.clear();
                        break;
                    }
                    if i == count {
                        break;
                    }
                    let mut cs = vec![];
                    let mut hs = vec![];
                    for (polys, small) in [(&offsets, false), (&smaller, true)] {
                        for ex in polys {
                            cs.push(Ring { polygon: ex.contour.clone(), depth: i, small, ..Default::default() });
                            hs.extend(ex.holes.iter().map(|p| Ring {
                                polygon: p.clone(),
                                depth: i,
                                small,
                                hole: true,
                                ..Default::default()
                            }))
                        }
                    }
                    last = offsets;
                    if i == 0 && !hs.is_empty() {
                        let reach = |room: f64| {
                            offset2_ex(&last, -(room as f32), room as f32 + s.scaled_epsilon() as f32, Join::MITER)
                        };
                        let gap_reach = reach(0.5 * (first as f64 + gap_min));
                        let wall_reach = reach(first as f64 + min as f64 / 2.);
                        for h in &mut hs {
                            let line = h.polygon.split_at_index(0).unwrap();
                            h.thin = intersection_pl(&line, &gap_reach).is_empty();
                            h.narrow = cfg.wall_sequence == WallSequence::InnerOuterInner
                                && intersection_pl(&line, &wall_reach).is_empty();
                        }
                    }
                    if i == 0 && count > 1 && single_top && !surface.surface_type.is_bridge() && self.upper.is_some() {
                        let (area, other, active) = self.split_top(&last, gap);
                        top = area;
                        has_top = active;
                        if !self.replace_top() {
                            last = other
                        }
                    }
                    contours.push(cs);
                    holes.push(hs);
                    if i + 1 == count && (!gap || cfg.sparse_infill_density == 0.) {
                        break;
                    }
                }
                if has_top && self.replace_top() {
                    let mut kept = vec![];
                    let mut dropped = vec![];
                    for group in contours.iter_mut().skip(1).chain(holes.iter_mut().skip(1)) {
                        group.retain(|r| {
                            let line = r.polygon.split_at_index(0).unwrap();
                            let over: f64 = intersection_pl(&line, &top).iter().map(MultiPoint::length).sum();
                            if over <= 0. {
                                return true;
                            }
                            let mut poly = r.polygon.clone();
                            poly.set_counter_clockwise(true);
                            let band = diff(
                                &offset_polygon(&poly, is as f32 / 2., Join::MITER),
                                &offset_polygon(&poly, -(is as f32 / 2.), Join::MITER),
                            );
                            if over < r.polygon.length() - s.scaled_epsilon() && over < 2. * iw as f64 {
                                kept.extend(band);
                                true
                            } else {
                                dropped.extend(band);
                                false
                            }
                        })
                    }
                    if !gaps.is_empty() {
                        gaps = diff_ex(&gaps, &top)
                    }
                    if !dropped.is_empty() {
                        reclaimed = diff_ex(&dropped, &top)
                    }
                    if !kept.is_empty() {
                        top = diff_ex(&top, &kept)
                    }
                }
                let rings = nest(contours, holes);
                let single = rings.len() == 1 && rings[0].children.len() == 1 && rings[0].children[0].narrow;
                support.steep = [false; 2];
                let mut entities = self.traverse(&rings, &thin, small, &mut support)?;
                self.reorient(&mut entities, support.steep);
                if !entities.is_empty() {
                    let mut island =
                        ExtrusionEntity::Collection(ExtrusionEntityCollection { entities, ..Default::default() });
                    if cfg.wall_sequence == WallSequence::OuterInner
                        || self.layer == 0
                            && super::brim_puts_outer_walls_first(self.object.brim_type, self.object.brim_width)
                    {
                        island.reverse()
                    } else if cfg.wall_sequence == WallSequence::InnerOuterInner && self.layer > 0 && !single {
                        island.reverse();
                        if let ExtrusionEntity::Collection(c) = &mut island
                            && c.entities.len() > 2
                        {
                            sandwich(&mut c.entities)
                        }
                    }
                    if let ExtrusionEntity::Collection(c) = &mut island {
                        self.defer(&mut c.entities)
                    }
                    out.loops.entities.push(island)
                }
            }
            if !gaps.is_empty() {
                let mut lines = vec![];
                for mut ex in diff_ex(
                    &opening_ex(&gaps, (gap_min / 2.) as f32, Join::MITER),
                    &offset2_ex(&gaps, -(is as f32), is as f32 + 10., Join::MITER),
                ) {
                    ex.douglas_peucker(tolerance);
                    lines.extend(ex.medial_axis(gap_min, (2 * is) as f64, s)?);
                }
                lines.retain(|l| l.path.length() >= s.scale(cfg.filter_out_gap_fill));
                if !lines.is_empty() {
                    let fills = variable_width(&lines, ExtrusionRole::GapFill, self.solid, s)?;
                    let mut covered = vec![];
                    for e in &fills {
                        covered.extend(e.covered(false, 10., s)?)
                    }
                    last = diff_ex(&last, &covered);
                    if !reclaimed.is_empty() {
                        reclaimed = diff_ex(&reclaimed, &covered)
                    }
                    out.gaps.entities.extend(fills);
                }
            }
            let mut inset = match count {
                ..=0 => 0,
                1 => es / 2,
                _ => is / 2,
            };
            let interior = self.layer != 0 && self.upper.is_some();
            let top_overlap = if interior && inset > 0 {
                s.scaled(s.unscaled(inset + solid / 2) * cfg.top_bottom_infill_wall_overlap / 100.)
            } else {
                0
            };
            let overlap = if inset > 0 {
                s.scaled(
                    s.unscaled(inset + solid / 2)
                        * if interior { cfg.infill_wall_overlap } else { cfg.top_bottom_infill_wall_overlap }
                        / 100.,
                )
            } else {
                0
            };
            inset -= overlap;
            let mut pp = vec![];
            for mut ex in last {
                ex.douglas_peucker(resolution);
                pp.extend(union(&ex))
            }
            let rest = union_ex(&pp);
            let min = (solid as f64 * 0.6) as Coord;
            let shrink = (-inset as f64 - min as f64 / 2.) as f32;
            let mut infill = offset2_ex(&rest, shrink, min as f32 / 2., Join::MITER);
            if has_top {
                infill = union_ex_pair(&infill, &offset_ex(&top, top_overlap as f32, Join::MITER))
            }
            if !reclaimed.is_empty() {
                infill = union_ex_pair(&infill, &reclaimed)
            }
            self.append_fill(&mut out, infill, support.grown.as_deref())?;
            let mut without = if min / 2 > overlap {
                offset2_ex(&rest, shrink, (min / 2 - overlap) as f32, Join::MITER)
            } else {
                offset_ex(&rest, (-inset - overlap) as f32, Join::MITER)
            };
            if has_top {
                without = union_ex_pair(&without, &top)
            }
            if !reclaimed.is_empty() {
                without = union_ex_pair(&without, &reclaimed)
            }
            out.no_overlap.extend(without);
        }
        Ok(out)
    }
}

impl PerimeterGenerator<'_> {
    pub(crate) fn replace_top(&self) -> bool {
        self.region.top_surface_density > 0.
            && self.region.top_surface_expansion > 0.
            && self.region.top_shell_layers > 0
    }
    pub(crate) fn upper_clip(&self, bbox: BoundingBox) -> Vec<Polygon> {
        if self.object.interface_shells {
            clip_all_to_bbox(self.upper_same_region.unwrap_or_default(), bbox, false)
        } else {
            clip_all_to_bbox(self.upper.unwrap_or_default(), bbox, false)
        }
    }
    fn split_top(&self, orig: &[ExPolygon], gap: bool) -> (Vec<ExPolygon>, Vec<ExPolygon>, bool) {
        let s = self.scale;
        let cfg = self.region;
        let width = self.inner.scaled_width(s);
        let spacing = self.inner.scaled_spacing(s);
        let ew = self.outer.scaled_width(s);
        let es = self.outer.scaled_spacing(s);
        let inner = spacing * Coord::from((cfg.wall_loops - 1).max(0));
        let top_offset = if cfg.wall_loops == 0 {
            0
        } else {
            s.scaled(0.9 * s.unscaled(ew + inner)) - (0.9 * inner as f64) as Coord
        };
        let mut bbox = orig.extents();
        bbox.offset(s.scaled_epsilon());
        let min = (es as f64 / 2. + 10.).max(s.scale(cfg.min_width_top_surface.abs_value(s.unscaled(width))));
        let upper = offset(&self.upper_clip(bbox), min as f32, Join::MITER);
        let clip = offset_ex(orig, -(es as f32), Join::MITER);
        let id = (cfg.outer_wall_filament_id - 1) as usize;
        let nozzles = &self.print.nozzle_diameter;
        let nozzle = nozzles.get(id).or(nozzles.first()).copied().unwrap_or_default();
        let mut bridges = vec![];
        if let Some(lower) = self.lower {
            let lower = clip_all_to_bbox(lower, bbox, false);
            let margin = (s.scale(1.) as f32).min(s.scale(nozzle / 0.4) as f32);
            bridges = offset_ex(
                &diff_ex_with(orig, &lower, Safety::Offset),
                (1.5 * es.max(width) as f64 + margin as f64 + spacing as f64 / 2.) as f32,
                Join::MITER,
            );
        }
        let exposed = diff_ex_with(&diff_ex_with(orig, &bridges, Safety::Offset), &upper, Safety::Offset);
        let narrow = diff_ex(&exposed, &clip);
        let inner = diff_ex_with(
            orig,
            &offset_ex(&exposed, (top_offset as f64 + min - es as f64 / 2.) as f32, Join::MITER),
            Safety::Offset,
        );
        let top = union_ex_pair(&Vec::<ExPolygon>::new(), &diff_ex_with(&clip, &inner, Safety::Offset));
        let mut line_width = cfg.sparse_infill_line_width.abs_value(nozzle);
        if line_width == 0. {
            line_width = Flow::auto_extrusion_width(FlowRole::Infill, nozzle as f32) as f64
        }
        let clip = offset_ex(orig, (es as f64 / 2. - s.scale(line_width / 2.)) as f32, Join::MITER);
        let mut other = intersection_ex(&inner, orig);
        if gap {
            other = union_ex_pair(&other, &narrow)
        }
        (intersection_ex(&clip, &offset_ex(&top, (es / 2) as f32, Join::MITER)), other, !top.is_empty())
    }
}
