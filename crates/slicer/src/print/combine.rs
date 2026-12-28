//! Infill across several layers, and the connected bodies of an object, from PrintObject.cpp and ConnectedBodies.cpp.
use super::perimeters::surface_polygons;
use super::surfaces::expolygons;
use super::{PrintObject, PrintSettings, Result};
use orca_config::enums::{CenterOfSurfacePattern, InfillPattern};
use orca_geometry::{
    Aabb, AabbTreeIndirect, BoundingBox, EPSILON, ExPolygon, Join, Point, Surface, SurfaceType, clip_all_to_bbox,
    diff_ex, intersection, intersection_ex, offset,
};
use orca_toolpath::{FlowError, FlowRole};
use rayon::prelude::*;
use std::sync::Arc;

impl PrintObject {
    /// Prints the sparse infill of several thin layers at once, as thick as the nozzle allows.
    pub fn combine_infill(&mut self, print: &PrintSettings) -> Result<()> {
        use InfillPattern::{Grid, Honeycomb, LateralHoneycomb, LateralLattice, Line, Monotonic, Rectilinear};
        let regions = Arc::clone(&self.regions);
        for (region, config) in regions.all.iter().map(|r| &r.config).enumerate() {
            if !config.infill_combination || config.sparse_infill_density == 0. {
                continue;
            }
            let (kind, pattern) = if (config.sparse_infill_density - 100.).abs() < EPSILON {
                (SurfaceType::InternalSolid, config.internal_solid_infill_pattern)
            } else {
                (SurfaceType::Internal, config.sparse_infill_pattern)
            };
            let nozzle = |filament| {
                let nozzle = print.config.nozzle_diameter_for_filament(filament, print.is_bbl_printer);
                nozzle.ok_or(FlowError::Missing("nozzle_diameter"))
            };
            let mut max_height =
                nozzle(config.sparse_infill_filament_id)?.min(nozzle(config.internal_solid_filament_id)?);
            let limit = config.infill_combination_max_layer_height.abs_value(max_height);
            if limit > 0. {
                max_height = max_height.min(limit);
            }

            // How many layers the infill of each layer spans.
            let mut combine = vec![0; self.layers.len()];
            let (mut height, mut count) = (0., 0);
            for (i, layer) in self.layers.iter().enumerate().filter(|(_, l)| l.id != 0) {
                if height + layer.height >= max_height + EPSILON {
                    if i > 0 {
                        combine[i - 1] = count;
                    }
                    (height, count) = (0., 0);
                }
                height += layer.height;
                count += 1;
            }
            if let Some(last) = combine.last_mut() {
                *last = count;
            }

            for (last, count) in combine.into_iter().enumerate().filter(|(_, count)| *count > 1) {
                let layers = last + 1 - count..last + 1;
                let mut shared = expolygons(of_type(self, layers.start, region, kind));
                for i in layers.start + 1..layers.end {
                    let own: Vec<_> = of_type(self, i, region, kind).collect();
                    shared = intersection_ex(&own, &shared);
                }
                let spacing = self.flow(print, &self.layers[layers.start], region, FlowRole::SolidInfill)?;
                let min_area = (spacing.scaled_spacing(print.scale) as f64).powi(2);
                shared.retain(|e| e.area() > min_area);
                if shared.is_empty() {
                    continue;
                }
                // These patterns grow later to overlap with the walls.
                let grows = matches!(
                    pattern,
                    Rectilinear | Monotonic | Grid | LateralLattice | Line | Honeycomb | LateralHoneycomb
                );
                let width = |role| -> Result<f32> {
                    Ok(self.flow(print, &self.layers[last], region, role)?.scaled_width(print.scale) as f32)
                };
                let clearance =
                    0.5 * width(FlowRole::Perimeter)? + if grows { 1.5 } else { 0.5 } * width(FlowRole::SolidInfill)?;
                let cleared: Vec<_> = shared.iter().flat_map(|e| offset(e, clearance, Join::MITER)).collect();
                let thickness = layers.clone().fold(0., |sum, i| sum + self.layers[i].height);
                for i in layers {
                    let fill = &mut self.layers[i].regions[region].fill_surfaces;
                    let internal = surface_polygons(fill.filter_by_types(&[kind]));
                    fill.remove_types(&[kind]);
                    fill.append(diff_ex(&internal, &cleared), kind);
                    if i == last {
                        let template = Surface {
                            surface_type: kind,
                            thickness,
                            thickness_layers: count as u16,
                            ..Surface::default()
                        };
                        fill.append_from(shared.iter().cloned(), &template);
                    } else {
                        fill.append(intersection_ex(&internal, &cleared), SurfaceType::InternalVoid);
                    }
                }
            }
        }
        Ok(())
    }

    /// Finds the parts of the object that do not touch, for infills that are centered on them.
    pub fn separate_bodies(&mut self) {
        let needed = self.regions.all.iter().map(|r| &r.config).any(|c| {
            c.separated_infills
                || c.center_of_surface_pattern == CenterOfSurfacePattern::EachModel
                || c.sparse_infill_density > 0.
                    && matches!(c.sparse_infill_pattern, InfillPattern::AdaptiveCubic | InfillPattern::SupportCubic)
        });
        let mut parts = self.model.volumes.iter().filter(|v| v.is_model_part());
        let mut several = || parts.next().is_some_and(|first| parts.next().is_some() || first.mesh.is_splittable());
        self.separated_body_bboxes.clear();
        for layer in &mut self.layers {
            layer.lslices_separated_component_ids.clear();
        }
        if !(needed && several()) {
            return;
        }
        let islands: Vec<_> = self.layers.iter().map(|l| &l.lslices[..]).collect();
        let (count, bodies) = connected_bodies(&islands);
        self.separated_body_bboxes = vec![BoundingBox::default(); count];
        for (layer, ids) in self.layers.iter_mut().zip(bodies) {
            for (&id, &bbox) in ids.iter().zip(&layer.lslices_bboxes) {
                self.separated_body_bboxes[id].merge_box(bbox);
            }
            layer.lslices_separated_component_ids = ids;
        }
    }
}

fn of_type(object: &PrintObject, layer: usize, region: usize, kind: SurfaceType) -> impl Iterator<Item = &Surface> {
    object.layers[layer].regions[region].fill_surfaces.surfaces.iter().filter(move |s| s.surface_type == kind)
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Whether two islands share some area, which has to lie where their boxes overlap.
fn islands_overlap(a: &ExPolygon, a_box: BoundingBox, b: &ExPolygon, b_box: BoundingBox) -> bool {
    let (a_min, a_max, b_min, b_max) = (a_box.min, a_box.max, b_box.min, b_box.max);
    let shared = BoundingBox::new(
        Point::new(a_min.x.max(b_min.x), a_min.y.max(b_min.y)),
        Point::new(a_max.x.min(b_max.x), a_max.y.min(b_max.y)),
    );
    let a = clip_all_to_bbox(a, shared, false);
    !a.is_empty() && {
        let b = clip_all_to_bbox(b, shared, false);
        !b.is_empty() && !intersection(&a, &b).is_empty()
    }
}

/// Numbers the bodies that the islands of all layers form, and tells the body of each island.
pub fn connected_bodies(layers: &[&[ExPolygon]]) -> (usize, Vec<Vec<usize>>) {
    let first: Vec<_> = layers
        .iter()
        .scan(0, |sum, l| {
            *sum += l.len();
            Some(*sum - l.len())
        })
        .collect();
    let boxes: Vec<Vec<_>> = layers.par_iter().map(|l| l.iter().map(|e| e.extents()).collect()).collect();
    let links: Vec<Vec<_>> = (1..layers.len())
        .into_par_iter()
        .map(|upper| {
            // The tree holds the smaller of the two layers.
            let (a, b) =
                if layers[upper - 1].len() < layers[upper].len() { (upper, upper - 1) } else { (upper - 1, upper) };
            let mut links = vec![];
            if layers[b].is_empty() {
                return links;
            }
            let aabb =
                |b: &BoundingBox| Aabb { min: [b.min.x as f64, b.min.y as f64], max: [b.max.x as f64, b.max.y as f64] };
            let tree: Vec<_> = boxes[b]
                .iter()
                .map(|b| {
                    let c = b.center();
                    (aabb(b), [c.x as f64, c.y as f64])
                })
                .collect();
            let tree = AabbTreeIndirect::new(&tree);
            let mut parent: Vec<_> = (0..layers[a].len() + layers[b].len()).collect();
            for (i, island) in layers[a].iter().enumerate() {
                let query = aabb(&boxes[a][i]);
                let overlaps =
                    |node: Aabb<2>| (0..2).all(|d| node.min[d] <= query.max[d] && query.min[d] <= node.max[d]);
                tree.visit(overlaps, |j| {
                    let (mine, theirs) = (find(&mut parent, i), find(&mut parent, layers[a].len() + j));
                    if mine != theirs && islands_overlap(island, boxes[a][i], &layers[b][j], boxes[b][j]) {
                        parent[mine] = theirs;
                        links.push((first[a] + i, first[b] + j));
                    }
                });
            }
            links
        })
        .collect();
    let mut parent: Vec<_> = (0..layers.iter().map(|l| l.len()).sum()).collect();
    for (a, b) in links.into_iter().flatten() {
        let (a, b) = (find(&mut parent, a), find(&mut parent, b));
        parent[a] = b;
    }
    let mut body = vec![usize::MAX; parent.len()];
    let mut count = 0;
    let ids = layers
        .iter()
        .zip(&first)
        .map(|(layer, first)| {
            let island = |i| {
                let body = &mut body[find(&mut parent, first + i)];
                if *body == usize::MAX {
                    *body = count;
                    count += 1;
                }
                *body
            };
            (0..layer.len()).map(island).collect()
        })
        .collect();
    (count, ids)
}
