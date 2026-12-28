//! Bridges of solid infill over sparse infill, from PrintObject::bridge_over_infill in PrintObject.cpp.
use super::fills::InfillData;
use super::perimeters::{polygons, surface_polygons};
use super::rotation::calculate_infill_rotation_angle;
use super::surfaces::{expolygons, inflated, of_type, typed};
use super::{Layer, LayerRegion, PrintObject, PrintSettings, Result};
use orca_clipper2::libstdcxx_sort::sort_by;
use orca_config::enums::{EnableExtraBridgeLayer, InfillPattern, InternalBridgeFilter};
use orca_config::static_config::PrintRegionConfig;
use orca_geometry::{
    BoundingBox, Coord, EPSILON, ExPolygon, Extents, Join, Line, MultiPoint, Point, Polygon, Polyline, Safety, Scale,
    ScaledLines, Surface, SurfaceType, clip_all_to_bbox, closing, closing_ex, deg2rad, diff, diff_ex, diff_ex_with,
    diff_expanded, intersection, intersection_ex, intersection_ex_with, intersection_pl, offset, offset_ex, opening,
    union, union_ex, union_safety_offset, union_safety_offset_ex,
};
use orca_toolpath::{Flow, FlowRole};
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::sync::Arc;

/// Bridges may be this much thicker than the sparse infill below them is deep.
const TARGET_FLOW_HEIGHT_FACTOR: f32 = 0.9;

/// Solid infill that should become a bridge.
#[derive(Clone, Debug)]
struct Candidate {
    region: usize,
    /// The index of the solid infill among the fill surfaces of the region.
    surface: usize,
    area: Vec<Polygon>,
    angle: f64,
}
/// By layer. A layer where all candidates turned out to be useless stays here without any.
type Candidates = BTreeMap<usize, Vec<Candidate>>;

fn grow(src: &[Polygon], delta: f32) -> Vec<Polygon> {
    offset(src, delta, Join::MITER)
}
fn open_ex(src: &[ExPolygon], delta: f32) -> Vec<ExPolygon> {
    offset_ex(&offset_ex(src, -delta, Join::MITER), delta, Join::MITER)
}
fn area(src: &[Polygon]) -> f64 {
    src.iter().fold(0., |sum, p| sum + p.area())
}
fn near(src: &[Polygon], bbox: BoundingBox) -> Vec<Polygon> {
    clip_all_to_bbox(src, bbox, false)
}
fn closed_lines(src: &[Polygon]) -> Vec<Polyline> {
    let close = |p: &Polygon| p.points.iter().chain(p.points.first()).copied().collect();
    src.iter().map(|p| Polyline::new(close(p))).collect()
}

/// Whether a fill surface prints without gaps.
fn prints_dense(kind: SurfaceType, region: &PrintRegionConfig, object: &PrintObject, layer_id: usize) -> bool {
    use SurfaceType::*;
    let object = &object.config;
    let bridges = region.bridge_density == 100. && object.internal_bridge_density == 100.;
    match kind {
        Internal => region.sparse_infill_density == 100.,
        Top => region.top_surface_density == 100.,
        Bottom => region.bottom_surface_density == 100.,
        BottomBridge => region.bridge_density == 100.,
        InternalSolid => {
            // The compensation of the elephant foot thins the layers just above the first one.
            let thinned = object.elefant_foot_layers_density < 100.
                && (1..=object.elefant_foot_compensation_layers as usize).contains(&layer_id);
            !region.infill_combination && !thinned && bridges
        }
        InternalBridge | SecondInternalBridge | InternalAfterExternalBridge => bridges,
        InternalVoid | Perimeter => false,
    }
}

impl PrintObject {
    /// Turns the first solid layer over sparse infill into bridges that reach from one infill line or wall to
    /// another. Returns what the infill needs to know about the whole object.
    pub fn bridge_over_infill(&mut self, print: &PrintSettings) -> Result<InfillData> {
        let mut candidates = self.unsupported_solids(print)?;

        let lightning = if self.regions.all.iter().any(|r| r.config.sparse_infill_pattern == InfillPattern::Lightning) {
            self.lightning_below_bridges(print, &candidates)
        } else {
            vec![]
        };
        let this = &*self;
        let surfaces: Vec<_> = candidates
            .iter()
            .flat_map(|(&i, c)| c.iter().map(move |c| (&this.layers[i], c)))
            .map(|(layer, c)| (&layer.regions[c.region].fill_surfaces.surfaces[c.surface], layer))
            .collect();
        let fields = this.prepare_adaptive_infill_fields(print);
        let mut data = InfillData { fields, lightning, ..Default::default() };
        this.prepare_adaptive_infill_data(print, &surfaces, &mut data)?;
        let layers: Vec<_> = candidates.keys().copied().collect();
        let infill: BTreeMap<_, _> = layers
            .par_iter()
            .map(|&i| {
                let lines = this.layers[i - 1].generate_sparse_infill_polylines_for_anchoring(this, print, &data)?;
                Ok((i, lines))
            })
            .collect::<Result<_>>()?;

        let clusters = self.cluster_layers(print, &candidates)?;
        let expanded: Vec<_> = clusters
            .into_par_iter()
            .map(|cluster| {
                let mut done: Vec<(usize, Vec<Candidate>)> = vec![];
                for i in cluster {
                    let expanded = self.expand_bridges(print, i, candidates[&i].clone(), &infill[&i], &done)?;
                    done.push((i, expanded));
                }
                Ok(done)
            })
            .collect::<Result<Vec<_>>>()?;
        candidates.extend(expanded.into_iter().flatten());

        self.insert_bridges(print, &candidates)?;
        let extra = self.config.enable_extra_bridge_layer;
        if matches!(extra, EnableExtraBridgeLayer::ApplyToAll | EnableExtraBridgeLayer::InternalBridgeOnly) {
            self.add_second_internal_bridges(print)?;
        }
        Ok(data)
    }

    /// Finds the solid infill that has only sparse infill below.
    fn unsupported_solids(&self, print: &PrintSettings) -> Result<Candidates> {
        let filter = self.config.dont_filter_internal_bridges;
        let epsilon = print.scale.scaled_epsilon() as f32;
        let layers: Vec<_> = (1..self.layers.len())
            .into_par_iter()
            .map(|i| {
                let (lower, layer) = (&self.layers[i - 1], &self.layers[i]);
                let spacing = self.flow(print, layer, 0, FlowRole::SolidInfill)?.scaled_spacing(print.scale) as f64;
                let (mut unsupported, mut solids, mut dense) = (vec![], vec![], true);
                for (region, print_region) in lower.regions.iter().zip(&self.regions.all) {
                    let config = &print_region.config;
                    unsupported.extend(polygons(&region.fill_expolygons));
                    for s in &region.fill_surfaces.surfaces {
                        if s.surface_type != SurfaceType::Internal || config.sparse_infill_density == 100. {
                            solids.extend(surface_polygons([s]));
                        }
                        dense &= prints_dense(s.surface_type, config, self, lower.id);
                    }
                }
                let mut unsupported = closing(&unsupported, epsilon, epsilon, Join::MITER);
                // Tiny overhangs rest on the solid parts around them. Solid parts that are too thin hold nothing.
                let expansion = if filter == InternalBridgeFilter::Disabled { 3. } else { 1. };
                let solids = grow(&solids, -(spacing as f32));
                unsupported = grow(&unsupported, -((expansion * spacing) as f32));
                let reach = ((1. + expansion) * spacing) as f32;
                unsupported = if dense {
                    diff_expanded(&unsupported, &solids, reach)
                } else {
                    diff(&unsupported, &grow(&solids, reach))
                };

                let mut out = vec![];
                for (r, region) in layer.regions.iter().enumerate() {
                    for (surface, s) in region.fill_surfaces.surfaces.iter().enumerate() {
                        if s.surface_type != SurfaceType::InternalSolid {
                            continue;
                        }
                        let own = surface_polygons([s]);
                        let own_unsupported = intersection(&own, &unsupported);
                        let reach = (4. * spacing) as f32;
                        if filter == InternalBridgeFilter::Nofilter {
                            let area = grow(&own_unsupported, reach);
                            out.push(Candidate { region: r, surface, area, angle: 0. });
                            continue;
                        }
                        // Partly supported areas touch solids for sure, so that small ones need no bridge.
                        let size = area(&own_unsupported);
                        let partly_supported = size < area(&own) - EPSILON;
                        if own_unsupported.is_empty() || partly_supported && size <= 3. * 3. * spacing * spacing {
                            continue;
                        }
                        let mut bridged = intersection(&own, &grow(&own_unsupported, reach));
                        // Tiny leftovers join the bridge.
                        let left = diff(&own, &grow(&bridged, spacing as f32));
                        bridged.extend(left.into_iter().filter(|p| {
                            let area = p.area();
                            area < spacing * print.scale.scale(12.) && area > spacing * spacing
                        }));
                        let bridged = intersection(&closing(&bridged, epsilon, epsilon, Join::MITER), &s.expolygon);
                        out.push(Candidate { region: r, surface, area: bridged, angle: 0. });
                    }
                }
                Ok((i, out))
            })
            .collect::<Result<_>>()?;
        Ok(layers.into_iter().filter(|(_, c)| !c.is_empty()).collect())
    }

    /// Lightning infill that also supports the surroundings of the bridges, where they need their anchors.
    fn lightning_below_bridges(
        &mut self,
        print: &PrintSettings,
        candidates: &Candidates,
    ) -> Vec<orca_fill::lightning::Layer> {
        use SurfaceType::{Internal, InternalSolid};
        let regions = Arc::clone(&self.regions);
        let has_lightning = |layer: &Layer| {
            layer.regions.iter().zip(&regions.all).any(|(region, r)| {
                r.config.sparse_infill_pattern == InfillPattern::Lightning && region.fill_surfaces.has(Internal)
            })
        };
        let reach = print.scale.scale(3.) as f32;
        let mut originals = vec![];
        // Decided for all layers before anything changes.
        let below: Vec<_> = candidates.iter().filter(|(i, _)| has_lightning(&self.layers[**i - 1])).collect();
        for (&i, candidates) in below {
            for (r, region) in self.layers[i].regions.iter_mut().enumerate() {
                let fill = &mut region.fill_surfaces;
                let sparse = expolygons(of_type(&fill.surfaces, Internal));
                let mut solid = expolygons(of_type(&fill.surfaces, InternalSolid));
                // The reference skips the other regions too.
                if sparse.is_empty() {
                    break;
                }
                for c in candidates.iter().filter(|c| c.region == r) {
                    solid.extend(intersection_ex(&sparse, &grow(&c.area, reach)));
                }
                let solid = union_safety_offset_ex(&solid);
                let sparse = diff_ex(&sparse, &solid);
                originals.push((i, r, fill.clone()));
                fill.remove_types(&[InternalSolid, Internal]);
                fill.append(solid, InternalSolid);
                fill.append(sparse, Internal);
            }
        }
        let lightning = self.prepare_lightning_infill_data(print);
        for (layer, region, fill) in originals {
            self.layers[layer].regions[region].fill_surfaces = fill;
        }
        lightning
    }

    /// Groups layers whose bridges may run into each other, as these have to be computed from the bottom up.
    fn cluster_layers(&self, print: &PrintSettings, candidates: &Candidates) -> Result<Vec<Vec<usize>>> {
        let covered: BTreeMap<usize, Vec<Polygon>> = candidates
            .par_iter()
            .map(|(&i, candidates)| {
                let margin = print.scale.scale(7.);
                let add = |mut all: Vec<Polygon>, c: &Candidate| {
                    all.push(inflated(c.area.extents(), margin).polygon());
                    union(&all)
                };
                (i, candidates.iter().fold(vec![], add))
            })
            .collect();
        let mut clusters: Vec<Vec<usize>> = vec![];
        for &i in candidates.keys() {
            let layer = &self.layers[i];
            if let Some(cluster) = clusters.last_mut()
                && let Some(&last) = cluster.last()
            {
                let height = self.bridging_flow(print, layer, 0, FlowRole::SolidInfill, true)?.height;
                let bottom = layer.print_z - f64::from(height * TARGET_FLOW_HEIGHT_FACTOR) - EPSILON;
                if self.layers[last].print_z >= bottom && !intersection(&covered[&last], &covered[&i]).is_empty() {
                    cluster.push(i);
                    continue;
                }
            }
            clusters.push(vec![i]);
        }
        Ok(clusters)
    }

    /// The sparse infill below a layer that is deep enough for a thick bridge.
    fn deep_infill(&self, layer: usize, flow_height: f32, epsilon: f32) -> Vec<Polygon> {
        let bottom = self.layers[layer].print_z - f64::from(flow_height * TARGET_FLOW_HEIGHT_FACTOR) - EPSILON;
        let (mut sparse, mut other) = (vec![], vec![]);
        for (i, lower) in self.layers[..layer].iter().enumerate().rev() {
            if lower.print_z < bottom && i + 1 < layer {
                break;
            }
            for (region, print_region) in lower.regions.iter().zip(&self.regions.all) {
                let low_density = print_region.config.sparse_infill_density < 100.;
                for s in &region.fill_surfaces.surfaces {
                    let is_sparse = match s.surface_type {
                        SurfaceType::Internal => low_density,
                        kind => kind == SurfaceType::InternalVoid,
                    };
                    if is_sparse { &mut sparse } else { &mut other }.push(s.expolygon.clone());
                }
            }
        }
        let merge = |src: Vec<ExPolygon>| closing_ex(&union_ex(&src), epsilon, epsilon, Join::MITER);
        diff(&merge(sparse), &merge(other))
    }

    /// Lets the bridges of a layer grow until they rest on something. `infill` are the lines of the sparse infill
    /// below, and `done` the lower layers whose bridges may be in the way.
    fn expand_bridges(
        &self,
        print: &PrintSettings,
        index: usize,
        mut candidates: Vec<Candidate>,
        infill: &[Polyline],
        done: &[(usize, Vec<Candidate>)],
    ) -> Result<Vec<Candidate>> {
        use SurfaceType::{Internal, InternalSolid, Top};
        let scale = print.scale;
        let epsilon = scale.scaled_epsilon();
        let layer = &self.layers[index];
        sort_candidates(&mut candidates);
        let bridging_flow = |c: &Candidate| self.bridging_flow(print, layer, c.region, FlowRole::SolidInfill, true);

        let first = bridging_flow(&candidates[0])?;
        let spacing = first.scaled_spacing(scale) as f64;
        let flow_height = first.height * TARGET_FLOW_HEIGHT_FACTOR;
        let bottom = layer.print_z - f64::from(flow_height) - EPSILON;
        let filled_below: Vec<Polygon> = done
            .iter()
            .rev()
            .take_while(|(i, _)| self.layers[*i].print_z >= bottom)
            .flat_map(|(_, candidates)| candidates.iter().flat_map(|c| c.area.iter().cloned()))
            .collect();
        let deep = diff(&self.deep_infill(index, flow_height, epsilon as f32), &filled_below);
        let deep = grow(&deep, (spacing * 1.5) as f32);

        let (mut lightning, mut expansion, mut all, mut top) = (vec![], vec![], vec![], vec![]);
        for (region, print_region) in layer.regions.iter().zip(&self.regions.all) {
            top.extend(surface_polygons(region.fill_surfaces.filter_by_types(&[Top])));
            expansion.extend(surface_polygons(region.fill_surfaces.filter_by_types(&[Internal, InternalSolid])));
            all.extend(polygons(&region.fill_expolygons));
            if print_region.config.sparse_infill_pattern == InfillPattern::Lightning {
                lightning.extend(surface_polygons(region.fill_surfaces.filter_by_types(&[Internal])));
            }
        }
        let close = |src: &[Polygon]| closing(src, epsilon as f32, epsilon as f32, Join::MITER);
        let all = close(&all);
        let mut expansion = intersection(&close(&expansion), &deep);
        let anchors = intersection_pl(infill, &grow(&expansion, -(spacing as f32)));
        let inner_unsupported = grow(&deep, -((spacing * 4.5) as f32));

        let mut out: Vec<Candidate> = vec![];
        let mut outlines: BTreeMap<Coord, Vec<Polyline>> = BTreeMap::new();
        for c in &candidates {
            let config = &self.regions.all[c.region].config;
            let turning =
                matches!(config.sparse_infill_pattern, InfillPattern::HilbertCurve | InfillPattern::OctagramSpiral);
            let flow = bridging_flow(c)?;
            let step = flow.scaled_spacing(scale);
            let grown = grow(&c.area, step as f32);
            if grown.is_empty() {
                continue;
            }
            let mut parts = intersection_ex(&grown, &near(&deep, inflated(grown.extents(), epsilon)));
            parts.retain(|part| {
                let bbox = inflated(part.extents(), epsilon);
                !intersection_ex(part, &near(&inner_unsupported, bbox)).is_empty()
            });
            let bridged = polygons(&parts);
            if bridged.is_empty() {
                continue;
            }

            let mut limit = bridged.clone();
            limit.extend(expansion.iter().cloned());
            let limit = union(&limit);
            let outline =
                outlines.entry(step).or_insert_with(|| closed_lines(&grow(&all, 1.3f32 * step as f32))).iter();
            let mut boundary: Vec<_> = outline.cloned().collect();
            boundary.extend(closed_lines(&grow(&limit, 0.3f32 * step as f32)));

            let mut angle = None;
            if !anchors.is_empty() && turning {
                angle = self.turning_infill_angle(print, index, c.region, &bridged);
            }
            let mut angle = angle.unwrap_or_else(|| {
                let lines = if anchors.is_empty() { &boundary } else { &anchors };
                bridging_angle(&bridged, lines, scale)
            });
            // The user may turn the bridge.
            if config.internal_bridge_angle > 0. {
                let custom = deg2rad(config.internal_bridge_angle);
                if config.relative_bridge_angle {
                    angle += custom;
                } else {
                    angle = custom + self.model_rotation(&self.regions.all[c.region]);
                }
            }

            boundary.extend(anchors.iter().cloned());
            if !lightning.is_empty() && !intersection(&bridged, &lightning).is_empty() {
                boundary = intersection_pl(&boundary, &grow(&bridged, scale.scale(10.) as f32));
            }
            let boundary: Vec<Line> = boundary.iter().flat_map(|l| l.lines()).collect();
            // A finer scan follows the round corners of the curves below.
            let scan = Scan { boundary: &boundary, flow, spacing: (step / if turning { 4 } else { 1 }).max(1), scale };
            let mut area = scan.reach_anchors(&bridged, angle, false);

            // Bridges that touch have to run in the same direction.
            let surroundings = grow(&area, (3. * step as f64) as f32);
            let bbox = surroundings.extents();
            let touches =
                |s: &&Candidate| s.area.extents().overlap(bbox) && !intersection(&s.area, &surroundings).is_empty();
            if let Some(neighbour) = out.iter().find(touches) {
                angle = neighbour.angle;
                area = scan.reach_anchors(&bridged, angle, false);
            }

            let opened = step as f32 * 0.75;
            area = opening(&area, opened, opened, Join::MITER);
            area = closing(&area, step as f32, step as f32, Join::MITER);
            // That pulls round ends away from what they rest on.
            if turning && !area.is_empty() {
                let restored = scan.reach_anchors(&area, angle, true);
                area.extend(restored);
                area = union(&area);
            }
            if !area.is_empty() {
                let bbox = inflated(area.extents(), epsilon);
                area = intersection(&area, &near(&limit, bbox));
                area = intersection(&area, &near(&all, bbox));
                area = diff(&area, &near(&top, bbox));
            }
            if !area.is_empty() {
                let bbox = inflated(area.extents(), epsilon);
                let (cut, mut kept): (Vec<_>, Vec<_>) =
                    expansion.into_iter().partition(|p| std::slice::from_ref(p).extents().overlap(bbox));
                kept.extend(diff(&cut, &area));
                expansion = kept;
            }
            out.push(Candidate { area, angle, ..*c });
        }
        Ok(out)
    }

    /// The direction for bridges over infill with many turns, from the rotation of the infill below. Neighbours stay
    /// aligned that way. `None` if another region prints below the bridge.
    fn turning_infill_angle(
        &self,
        print: &PrintSettings,
        layer: usize,
        region: usize,
        bridged: &[Polygon],
    ) -> Option<f64> {
        let lower = &self.layers[layer - 1];
        let sparse = surface_polygons(lower.regions[region].fill_surfaces.filter_by_types(&[SurfaceType::Internal]));
        if intersection(bridged, &sparse).is_empty() {
            return None;
        }
        let print_region = &self.regions.all[region];
        let config = &print_region.config;
        let (direction, template) = (config.infill_direction, &config.sparse_infill_rotate_template);
        let angle = calculate_infill_rotation_angle(self, print, lower.id, direction, template) + 0.5 * PI;
        let angle = (angle + self.model_rotation(print_region)) % PI;
        Some(if angle < 0. { angle + PI } else { angle })
    }

    /// Replaces solid and sparse infill with the bridges, and puts a solid rim below their ends.
    fn insert_bridges(&mut self, print: &PrintSettings, candidates: &Candidates) -> Result<()> {
        use SurfaceType::{Internal, InternalBridge, InternalSolid};
        self.change_fill_surfaces(|this, i, r| {
            let (own, above) = (candidates.get(&i), candidates.get(&(i + 1)));
            if own.is_none() && above.is_none() {
                return Ok(None);
            }
            let spacing = |layer: usize, region| -> Result<f32> {
                let flow = this.flow(print, &this.layers[layer], region, FlowRole::SolidInfill)?;
                Ok(flow.scaled_spacing(print.scale) as f32)
            };
            let own = own.map_or(&[][..], |c| c);
            let cut: Vec<_> = own.iter().flat_map(|c| c.area.iter().cloned()).collect();
            let mut rims = vec![];
            for c in above.into_iter().flatten() {
                rims.extend(diff(&c.area, &grow(&c.area, -spacing(i + 1, c.region)?)));
            }
            let fill = &this.layers[i].regions[r].fill_surfaces;
            let area = polygons(&union_safety_offset_ex(&surface_polygons(&fill.surfaces)));
            let near_walls = diff(&area, &grow(&area, -spacing(i, r)?));
            let rims = intersection_ex(&rims, &near_walls);

            let sparse: Vec<_> = of_type(&fill.surfaces, Internal).collect();
            let sparse = diff_ex(&diff_ex(&sparse, &cut), &rims);
            let mut new = typed(sparse, Internal);
            for c in own.iter().filter(|c| c.region == r) {
                let bridge = Surface {
                    surface_type: InternalBridge,
                    bridge_angle: c.angle,
                    ..fill.surfaces[c.surface].with_expolygon(ExPolygon::default())
                };
                new.extend(union_ex(&c.area).into_iter().map(|e| bridge.with_expolygon(e)));
            }
            let mut solid = expolygons(of_type(&fill.surfaces, InternalSolid));
            solid.extend(rims);
            new.extend(typed(union_safety_offset_ex(&diff_ex(&solid, &cut)), InternalSolid));

            let mut out = fill.clone();
            out.remove_types(&[InternalSolid, Internal]);
            out.surfaces.extend(new);
            Ok(Some(out))
        })
    }

    /// Repeats every bridge on the next layer, turned by 90 degrees.
    fn add_second_internal_bridges(&mut self, print: &PrintSettings) -> Result<()> {
        use SurfaceType::{Internal, InternalBridge, InternalSolid, SecondInternalBridge};
        let bridges = |this: &Self, i: usize| -> Result<Option<(Vec<ExPolygon>, f64, f32)>> {
            let layer = &this.layers[i];
            let width = this.flow(print, layer, 0, FlowRole::SolidInfill)?.scaled_width(print.scale) as f32;
            let of_region = |r: &'_ LayerRegion| of_type(&r.fill_surfaces.surfaces, InternalBridge).cloned().collect();
            let bridges: Vec<Surface> = layer.regions.iter().flat_map(|r| -> Vec<_> { of_region(r) }).collect();
            let Some(last) = bridges.last() else { return Ok(None) };
            let area = open_ex(&expolygons(&bridges), width);
            Ok((!area.is_empty()).then(|| (union_safety_offset_ex(&area), last.bridge_angle + PI / 2., width)))
        };
        let layers = 0..self.layers.len().saturating_sub(1);
        let bridges = layers.into_par_iter().map(|i| bridges(self, i)).collect::<Result<Vec<_>>>()?;
        self.change_fill_surfaces(|this, i, r| {
            let Some((bridges, angle, width)) = i.checked_sub(1).and_then(|i| bridges[i].as_ref()) else {
                return Ok(None);
            };
            let fill = &this.layers[i].regions[r].fill_surfaces;
            let is_infill = |s: &&Surface| matches!(s.surface_type, Internal | InternalSolid);
            let mut kept: Vec<_> = fill.surfaces.iter().filter(|s| !is_infill(s)).cloned().collect();
            let mut new = vec![];
            for s in fill.surfaces.iter().filter(is_infill) {
                let own = std::slice::from_ref(&s.expolygon);
                let mut overlap = open_ex(&intersection_ex_with(own, bridges, Safety::Offset), *width);
                if overlap.is_empty() {
                    kept.push(s.clone());
                    continue;
                }
                let left = open_ex(&diff_ex_with(own, bridges, Safety::Offset), *width);
                // Solid infill between the two would leave a hole where it touches the bridge.
                if s.surface_type == InternalSolid {
                    let epsilon = print.scale.scaled_epsilon();
                    let grown = offset_ex(&overlap, 2. * epsilon as f32, Join::MITER);
                    let min_contact = 0.5 * f64::from(*width) * 2. * epsilon;
                    let lost = diff_ex(&diff_ex(own, &overlap), &left);
                    overlap.extend(lost.into_iter().filter(|e| {
                        let contact = intersection_ex(e, &grown);
                        contact.iter().fold(0., |sum, e| sum + e.area()) > min_contact
                    }));
                    overlap = union_ex(&overlap);
                }
                let bridge = Surface {
                    surface_type: SecondInternalBridge,
                    bridge_angle: *angle,
                    ..s.with_expolygon(ExPolygon::default())
                };
                new.extend(overlap.into_iter().map(|e| bridge.with_expolygon(e)));
                if !left.is_empty() {
                    new.extend(union_safety_offset_ex(&left).into_iter().map(|e| s.with_expolygon(e)));
                }
            }
            kept.append(&mut new);
            Ok(Some(orca_geometry::SurfaceCollection { surfaces: kept }))
        })?;
        // The rest of the program knows only one kind of internal bridge.
        for region in self.layers.iter_mut().flat_map(|l| &mut l.regions) {
            region.fill_surfaces.change_to_new_type(SecondInternalBridge, InternalBridge);
        }
        Ok(())
    }
}

/// Starts at the lower left and goes on with what is close to it, so that neighbours choose the same direction.
fn sort_candidates(candidates: &mut [Candidate]) {
    let corner = |c: &Candidate| c.area.extents().min;
    sort_by(candidates, |a, b| {
        let (a, b) = (corner(a), corner(b));
        (a.x, a.y).cmp(&(b.x, b.y))
    });
    if let [first, rest @ ..] = candidates
        && rest.len() > 1
    {
        let origin = first.area.extents().max;
        rest.sort_by(|a, b| {
            let distance = |c| (origin - corner(c)).norm_squared();
            distance(a).partial_cmp(&distance(b)).unwrap()
        });
    }
}

/// The direction across most of the lines that surround an area.
fn bridging_angle(bridged: &[Polygon], anchors: &[Polyline], scale: Scale) -> f64 {
    let lines: Vec<Line> = anchors.iter().flat_map(|l| l.lines()).collect();
    let tree = ScaledLines::new(lines.iter().copied());
    let sample = scale.scaled(2.) as f64;
    let mut found = vec![];
    for polygon in bridged {
        let mut distance = 0.;
        for w in polygon.points.windows(2) {
            let [start, next] = [w[0], w[1]].map(|p| [p.x as f64, p.y as f64]);
            let v = [next[0] - start[0], next[1] - start[1]];
            let length = (v[0] * v[0] + v[1] * v[1]).sqrt();
            distance += length;
            if distance <= sample {
                continue;
            }
            distance = 0.;
            let v = if length > 0. { v.map(|x| x / length) } else { v };
            let count = (length / sample).ceil() as i32;
            let step = (length / f64::from(count)) as f32;
            for i in 0..count {
                let along = f64::from(i as f32 * step);
                let p = Point::new((start[0] + v[0] * along) as Coord, (start[1] + v[1] * along) as Coord);
                let Some(line) = tree.closest(p) else { continue };
                let mut angle = lines[line].orientation();
                if angle > PI {
                    angle -= PI;
                }
                found.push(angle + PI * 0.5);
            }
        }
    }
    found.sort_by(f64::total_cmp);
    let counted: Vec<(f64, i32)> = found.chunk_by(|a, b| a == b).map(|c| (c[0], c.len() as i32)).collect();

    // Directions repeat after half a turn, and all lie between a quarter and three quarters of a turn.
    let (mut best, mut best_score) = (0., 0);
    for &(direction, _) in &counted {
        let (from, to) = (direction - PI * 0.1, direction + PI * 0.1);
        let (mut score, mut sum) = (0, 0.);
        let mut add = |part: &[(f64, i32)], turn: f64| {
            for &(angle, count) in part {
                sum += (angle + turn) * f64::from(count);
                score += count;
            }
        };
        let first_from = |x: f64| counted.partition_point(|c| c.0 < x);
        let first_after = |x: f64| counted.partition_point(|c| c.0 <= x);
        add(&counted[first_from(from)..first_after(to)], 0.);
        if from < 0.5 * PI {
            add(&counted[first_from(1.5 * PI - (0.5 * PI - from))..], -PI);
        }
        if from > 1.5 * PI {
            add(&counted[..first_after(from - 1.5 * PI)], PI);
        }
        if score > best_score {
            (best, best_score) = (sum / f64::from(score), score);
        }
    }
    if best == 0. { 0.001 } else { best }
}

/// Cuts an area into strips along the bridge and extends each strip to the nearest anchors.
struct Scan<'a> {
    boundary: &'a [Line],
    flow: Flow,
    /// The width of a strip.
    spacing: Coord,
    scale: Scale,
}
/// `std::upper_bound`, which finds some position even if the items are not in order.
fn upper_bound<T>(items: &[T], after: impl Fn(&T) -> bool) -> usize {
    let (mut first, mut len) = (0, items.len());
    while len > 0 {
        let half = len / 2;
        if after(&items[first + half]) {
            len = half;
        } else {
            first += half + 1;
            len -= half + 1;
        }
    }
    first
}
fn rotate_points(points: &mut [Point], c: f64, s: f64) {
    points.iter_mut().for_each(|p| *p = p.rotated_cs(c, s));
}
impl Scan<'_> {
    /// With `restore`, the area may reach over its anchors already.
    fn reach_anchors(&self, area: &[Polygon], angle: f64, restore: bool) -> Vec<Polygon> {
        let mut area = area.to_vec();
        // Strips run along the y axis.
        let turn = -angle + PI * 0.5;
        let (s, c) = turn.sin_cos();
        area.iter_mut().for_each(|p| rotate_points(&mut p.points, c, s));
        let mut anchors: Vec<_> =
            self.boundary.iter().map(|l| Line::new(l.a.rotated_cs(c, s), l.b.rotated_cs(c, s))).collect();
        let sections = self.sections(&area, &mut anchors, restore);
        let mut out = union_safety_offset(&self.trace(&sections));
        let (s, c) = (-turn).sin_cos();
        out.iter_mut().for_each(|p| rotate_points(&mut p.points, c, s));
        out
    }

    /// The part of each strip that is covered.
    fn sections(&self, area: &[Polygon], anchors: &mut Vec<Line>, restore: bool) -> Vec<Vec<Line>> {
        let width = self.flow.scaled_width(self.scale);
        let margin = self.flow.scaled_spacing(self.scale);
        let bbox = area.extents();
        let mut span = BoundingBox::default();
        anchors.iter().flat_map(|l| [l.a, l.b]).for_each(|p| span.merge(p));
        let count = (bbox.max.x - bbox.min.x + self.spacing - 1) / self.spacing;
        let (left, right) = (bbox.min.x, bbox.min.x + count * self.spacing);
        anchors.retain(|l| l.a.x.max(l.b.x) >= left && l.a.x.min(l.b.x) <= right);
        let anchors = ScaledLines::new(anchors.iter().copied());
        let area = ScaledLines::new(area.iter().flat_map(|p| p.lines()));
        let overlap = if restore { (width as f64 + self.scale.scaled_epsilon()) as Coord } else { 0 };
        (0..count)
            .map(|i| {
                let x = (left as f64 + (i as f64 + 0.5) * self.spacing as f64) as Coord;
                let strip = Line::new(Point::new(x, span.min.y - margin), Point::new(x, span.max.y + margin));
                let crossings = area.intersections(strip);
                let middle = |a: Point, b: Point| Line::new(a, b).midpoint();
                let mut sections: Vec<_> = crossings
                    .windows(2)
                    .filter(|w| area.outside(middle(w[0], w[1])) < 0)
                    .map(|w| Line::new(w[0], w[1]))
                    .collect();

                let mut anchors = anchors.intersections(strip);
                let mut above = vec![];
                for section in &sections {
                    let i = upper_bound(&anchors, |p| section.b.y - overlap < p.y);
                    above.push(anchors.get(i).copied());
                }
                anchors.reverse();
                for (section, above) in sections.iter_mut().zip(above) {
                    let i = upper_bound(&anchors, |p| section.a.y + overlap > p.y);
                    if let Some(&below) = anchors.get(i) {
                        section.a = below - Point::new(0, width);
                    }
                    if let Some(above) = above {
                        section.b = above + Point::new(0, width);
                    }
                }

                // Sections that meet become one.
                for i in 1..sections.len() {
                    let (a, b) = (sections[i - 1], sections[i]);
                    let within = |y, l: Line| (l.a.y..=l.b.y).contains(&y);
                    if within(a.a.y, b) || within(a.b.y, b) || within(b.a.y, a) || within(b.b.y, a) {
                        sections[i].a = if a.a.y < b.a.y { a.a } else { b.a };
                        sections[i].b = if a.b.y < b.b.y { b.b } else { a.b };
                        sections[i - 1].a = a.b;
                    }
                }
                sections.retain(|l| l.a != l.b);
                sort_by(&mut sections, |a, b| if a != b && a.a.y < b.b.y { Ordering::Less } else { Ordering::Greater });
                sections
            })
            .collect()
    }

    /// Joins the sections of neighbouring strips to polygons.
    fn trace(&self, strips: &[Vec<Line>]) -> Vec<Polygon> {
        let half = Point::new(self.spacing / 2, 0);
        let spacing = self.flow.scaled_spacing(self.scale) as f64;
        let max_step = 36. * spacing * spacing;
        let follow = |side: &mut Vec<Point>, next: Point| {
            let last = side[side.len() - 1];
            if (last - next).norm_squared() >= max_step {
                side.extend([last + half, next - half]);
            }
            side.push(next);
        };
        let finish = |[mut lows, highs]: [Vec<Point>; 2]| {
            lows.extend(highs.into_iter().rev());
            Polygon::new(lows)
        };
        let mut out = vec![];
        let mut open: Vec<[Vec<Point>; 2]> = vec![];
        for strip in strips {
            let mut used = vec![false; strip.len()];
            open.retain_mut(|shape| {
                let [low, high] = [0, 1].map(|i| shape[i][shape[i].len() - 1].y);
                let first = upper_bound(strip, |l| l.b.y > low);
                let end = upper_bound(strip, |l| l.a.y > high);
                if let Some(i) = (first..end).find(|&i| !used[i]) {
                    used[i] = true;
                    follow(&mut shape[0], strip[i].a);
                    follow(&mut shape[1], strip[i].b);
                    return true;
                }
                for side in shape.iter_mut() {
                    side.push(side[side.len() - 1] + half);
                }
                out.push(finish(std::mem::take(shape)));
                false
            });
            for (l, _) in strip.iter().zip(used).filter(|(_, used)| !used) {
                open.push([vec![l.a - half, l.a], vec![l.b - half, l.b]]);
            }
        }
        out.extend(open.into_iter().map(finish));
        out
    }
}
