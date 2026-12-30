//! The walls of a layer: the rest of Layer.cpp, LayerRegion::make_perimeters and PrintObject::make_perimeters.
use super::layer::surfaces;
use super::{Layer, LayerRegion, PrintObject, PrintRegion, PrintSettings, Result};
use orca_clipper2::libstdcxx_sort::sort_by;
use orca_config::enums::{CounterboreHoleBridgingOption, PerimeterGeneratorType};
use orca_config::option::get_at;
use orca_config::placeholder::Mt19937;
use orca_geometry::{
    Coord, EPSILON, ExPolygon, Join, MultiPoint, Polygon, Polyline, Polyline3, SAFETY_OFFSET, Safety, Scale, Surface,
    SurfaceCollection, SurfaceType, closing_ex, diff, diff_ex, diff_ex_with, diff_pl, intersection, intersection_ex,
    offset, offset_ex, opening_ex, union, union_ex, union_ex_pair,
};
use orca_perimeters::fuzzy::FuzzyInput;
use orca_perimeters::{PerimeterGenerator, Perimeters, printable_slices};
use orca_toolpath::{ExtrusionEntity, ExtrusionEntityCollection, ExtrusionPath, Flow, FlowRole};
use rayon::prelude::*;
use std::cell::RefCell;

// FuzzySkin.cpp::random_value keeps the engine across objects and layers.
// Use the thread ID only if the operating system cannot supply a seed.
thread_local! {
    static FUZZY_RNG: RefCell<Mt19937> = RefCell::new(Mt19937::new(getrandom::u32().unwrap_or_else(|_| {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        std::thread::current().id().hash(&mut hash);
        hash.finish() as u32
    })));
}

fn with_fuzzy_rng<T>(seed: Option<u32>, layer: usize, draw: impl FnOnce(&RefCell<Mt19937>) -> T) -> T {
    match seed {
        Some(seed) => draw(&RefCell::new(Mt19937::new(seed.wrapping_add(layer as u32)))),
        None => FUZZY_RNG.with(draw),
    }
}

#[test]
fn fuzzy_skin_continues_the_worker_stream_across_layers_and_objects() {
    // Exercise a fresh worker so the test cannot change another slice's generator.
    std::thread::spawn(|| {
        FUZZY_RNG.with(|rng| rng.replace(Mt19937::new(42)));
        let mut expected = Mt19937::new(42);
        let draw = |rng: &RefCell<Mt19937>| rng.borrow_mut().real(0., 1.);
        for layer in [0, 4, 0] {
            assert_eq!(with_fuzzy_rng(None, layer, draw), expected.real(0., 1.));
            assert_eq!(with_fuzzy_rng(Some(42), layer, draw), Mt19937::new(42 + layer as u32).real(0., 1.));
        }
    })
    .join()
    .unwrap();
}

/// How far solid surfaces reach into the infill around them, in mm.
const EXTERNAL_INFILL_MARGIN: f64 = 3.;

pub(super) fn polygons<'a>(src: impl IntoIterator<Item = &'a ExPolygon>) -> Vec<Polygon> {
    src.into_iter().flat_map(|e| e.contours().cloned()).collect()
}
pub(super) fn surface_polygons<'a>(src: impl IntoIterator<Item = &'a Surface>) -> Vec<Polygon> {
    polygons(src.into_iter().map(|s| &s.expolygon))
}

impl PrintObject {
    pub fn flow(&self, print: &PrintSettings, layer: &Layer, region: usize, role: FlowRole) -> Result<Flow> {
        Ok(self.regions.all[region].flow(print, &self.config, role, layer.height, layer.id == 0)?)
    }

    /// Round threads in thick bridges, otherwise normal extrusions with less or more flow.
    pub fn bridging_flow(
        &self,
        print: &PrintSettings,
        layer: &Layer,
        region: usize,
        role: FlowRole,
        thick: bool,
    ) -> Result<Flow> {
        let print_region = &self.regions.all[region];
        let filament = print_region.filament(role).unwrap_or(0);
        let nozzle = print.config.nozzle_diameter_for_filament(filament, print.is_bbl_printer);
        let nozzle = nozzle.ok_or(orca_toolpath::FlowError::Missing("nozzle_diameter"))? as f32;
        let width = print_region.config.bridge_line_width.abs_value(nozzle.into());
        let ratio = print_region.config.bridge_flow;
        if thick {
            let mut thread = if width > 0. { width as f32 } else { nozzle };
            if ratio > 0. {
                thread *= ratio.sqrt() as f32;
            }
            return Ok(Flow::bridging_flow(thread, nozzle));
        }
        let mut flow = self.flow(print, layer, region, role)?;
        if width > 0. {
            flow = Flow::new(width as f32, flow.height, nozzle)?;
        }
        Ok(flow.with_flow_ratio(ratio)?)
    }

    /// Whether the infill turns with the object, and by how much.
    pub(super) fn model_rotation(&self, region: &PrintRegion) -> f64 {
        let m = &self.trafo.matrix;
        if region.config.align_infill_direction_to_model { m[1][0].atan2(m[0][0]) } else { 0. }
    }

    /// Changes the regions of each layer with a view of the other layers without their regions.
    fn change_regions(&mut self, f: impl Fn(&Self, usize, &mut [LayerRegion]) -> Result<()> + Sync) -> Result<()> {
        let mut regions: Vec<_> = self.layers.iter_mut().map(|l| std::mem::take(&mut l.regions)).collect();
        let this = &*self;
        let done = regions.par_iter_mut().enumerate().try_for_each(|(i, r)| f(this, i, r));
        for (layer, regions) in self.layers.iter_mut().zip(regions) {
            layer.regions = regions;
        }
        done
    }

    /// A bridge that ends at another region would hang on its own walls only. Hands it a strip of
    /// the supported neighbours to rest on.
    pub(super) fn anchor_bridges_in_neighbours(&mut self, print: &PrintSettings) -> Result<()> {
        if self.regions.all.len() < 2 {
            return Ok(());
        }
        self.change_regions(|object, i, regions| {
            // On the last layer every anchor would be a top surface.
            let (Some(lower), Some(upper)) = (i.checked_sub(1).map(|i| &object.layers[i]), object.layers.get(i + 1))
            else {
                return Ok(());
            };
            let layer = &object.layers[i];
            let width = |region| -> Result<f32> {
                Ok(object.flow(print, layer, region, FlowRole::ExternalPerimeter)?.scaled_width(print.scale) as f32)
            };
            for bridge in 0..regions.len() {
                let own_width = width(bridge)?;
                let slices = regions[bridge].expolygons();
                let overhangs = bridged_overhangs(Some(lower), &slices, own_width);
                if overhangs.is_empty() {
                    continue;
                }
                // An anchor in a visible top surface would show the filament of the bridge.
                let top = opening_ex(&diff_ex(&layer.lslices, &upper.lslices), own_width / 2., Join::MITER);
                let mut anchors = vec![];
                for (i, neighbour) in regions.iter().enumerate() {
                    if i == bridge || neighbour.slices.surfaces.is_empty() {
                        continue;
                    }
                    let width = width(i)?;
                    let mut reach = intersection(
                        &offset(&overhangs, width, Join::MITER),
                        &offset(&layer.lslices, -width, Join::MITER),
                    );
                    if !top.is_empty() {
                        reach = diff(&reach, &top);
                    }
                    let supported = intersection_ex(&neighbour.slices.surfaces, &lower.lslices);
                    anchors.extend(intersection_ex(&supported, &reach));
                }
                if anchors.is_empty() {
                    continue;
                }
                // Gaps narrower than a wall go to the bridge too, or they would get walls.
                let inside = offset(&layer.lslices, -own_width, Join::MITER);
                let anchored = union_ex_pair(&slices, &anchors);
                let mut gaps = intersection_ex(
                    &diff_ex(&closing_ex(&anchored, own_width / 2., own_width / 2., Join::MITER), &anchored),
                    &intersection(&offset(&anchors, own_width, Join::MITER), &inside),
                );
                if !top.is_empty() {
                    gaps.retain(|gap| intersection_ex(gap, &top).is_empty());
                }
                anchors.extend(gaps);
                for (i, neighbour) in regions.iter_mut().enumerate() {
                    if i != bridge && !neighbour.slices.surfaces.is_empty() {
                        neighbour.set_slices(diff_ex(&neighbour.slices.surfaces, &anchors));
                    }
                }
                regions[bridge].set_slices(union_ex_pair(&slices, &anchors));
            }
            Ok(())
        })
    }

    /// Generates walls, gap fills and the areas that remain for the infill. `seed` starts the random
    /// numbers of fuzzy skin for deterministic replays. Live slices pass None.
    pub fn make_perimeters(&mut self, print: &PrintSettings, seed: impl Into<Option<u32>>) -> Result<()> {
        let seed = seed.into();
        for region in self.layers.iter_mut().flat_map(|l| &mut l.regions) {
            region.slices.surfaces = surfaces(region.raw_slices.clone(), SurfaceType::Internal);
        }
        self.anchor_bridges_in_neighbours(print)?;
        let this = &*self;
        let walls: Vec<_> = (0..self.layers.len())
            .into_par_iter()
            .map(|i| with_fuzzy_rng(seed, i, |rng| this.layer_perimeters(print, i, rng)))
            .collect::<Result<_>>()?;
        for (layer, walls) in self.layers.iter_mut().zip(walls) {
            for (region, walls) in layer.regions.iter_mut().zip(walls) {
                region.fill_expolygons =
                    walls.fill_expolygons.unwrap_or_else(|| walls.fill.iter().map(|s| s.expolygon.clone()).collect());
                region.perimeters = walls.perimeters;
                region.thin_fills = walls.thin_fills;
                region.fills = ExtrusionEntityCollection::default();
                region.fill_surfaces.surfaces = walls.fill;
                region.fill_no_overlap_expolygons = walls.no_overlap;
            }
        }
        Ok(())
    }

    /// Regions with the same wall settings share their walls, which go to one of them. What remains
    /// for the infill is split among the regions again.
    fn layer_perimeters(
        &self,
        print: &PrintSettings,
        layer_index: usize,
        rng: &RefCell<Mt19937>,
    ) -> Result<Vec<RegionWalls>> {
        let layer = &self.layers[layer_index];
        let regions = &layer.regions;
        let all = &self.regions.all;
        let mut out: Vec<_> = regions.iter().map(|_| RegionWalls::default()).collect();
        let mut done = vec![false; regions.len()];
        for first in 0..regions.len() {
            if done[first] || regions[first].slices.surfaces.is_empty() {
                continue;
            }
            let mut group = vec![first];
            for other in first + 1..regions.len() {
                // A group that is taken already cannot be compatible.
                if !regions[other].slices.surfaces.is_empty()
                    && all[first].gradient_volume == all[other].gradient_volume
                    && is_perimeter_compatible(print, &all[first], &all[other])
                {
                    done[other] = true;
                    group.push(other);
                }
            }

            // Walls over the neighbours along a bridge, and over the strips handed to the bridges of
            // others, are generated first and removed afterwards.
            let mut clipped = self.neighbours_along_overhangs(print, layer_index, &group)?;
            let group_slices = surface_polygons(group.iter().flat_map(|&g| &regions[g].slices.surfaces));
            for &g in &group {
                if regions[g].expolygons() != regions[g].raw_slices {
                    clipped.extend(diff_ex(&regions[g].raw_slices, &group_slices));
                }
            }
            let clipped = union_ex(&clipped);
            if group.len() == 1 && clipped.is_empty() {
                let walls =
                    self.region_perimeters(print, layer_index, first, &regions[first].slices.surfaces, &group, rng)?;
                out[first] = RegionWalls {
                    perimeters: walls.loops,
                    thin_fills: walls.gaps,
                    fill: walls.fill.surfaces,
                    fill_expolygons: None,
                    no_overlap: walls.no_overlap,
                };
                continue;
            }

            // The infill decides on the gap fill, so the region with the most of it leads.
            let density = |g: usize| all[g].config.sparse_infill_density;
            let lead = group.iter().copied().fold(first, |lead, g| if density(g) > density(lead) { g } else { lead });
            let mut merged: Vec<_> = group.iter().flat_map(|&g| regions[g].slices.surfaces.iter().cloned()).collect();
            let template = merged[0].clone();
            merged.extend(clipped.iter().map(|e| template.with_expolygon(e.clone())));
            let mut slices = SurfaceCollection::default();
            slices.append_from(offset_ex(&merged, SAFETY_OFFSET, Join::MITER), &template);
            let mut walls = self.region_perimeters(print, layer_index, lead, &slices.surfaces, &group, rng)?;
            if !clipped.is_empty() {
                let area = polygons(&clipped);
                remove_extrusions_over(&mut walls.loops, &area, print.scale);
                remove_extrusions_over(&mut walls.gaps, &area, print.scale);
            }
            out[lead].perimeters = walls.loops;
            out[lead].thin_fills = walls.gaps;
            let fill = walls.fill.surfaces;
            let Some(template) = fill.first() else { continue };
            for &g in &group {
                let own = &regions[g].slices.surfaces;
                let mut split = SurfaceCollection::default();
                split.append_from(intersection_ex(&fill, own), template);
                out[g].fill = split.surfaces;
                out[g].no_overlap = intersection_ex(own, &walls.no_overlap);
            }
            // The sacrificial layer that closes a counterbore hole lies outside of all slices.
            if all[lead].config.counterbore_hole_bridging != CounterboreHoleBridgingOption::None {
                let mut covered = group_slices;
                covered.extend(polygons(&clipped));
                let extra = diff_ex_with(&fill, &covered, Safety::Offset);
                if !extra.is_empty() {
                    let mut expolygons: Vec<_> = out[first].fill.iter().map(|s| s.expolygon.clone()).collect();
                    expolygons.extend(extra.iter().cloned());
                    out[first].fill_expolygons = Some(union_ex(&expolygons));
                    out[first].fill.extend(extra.into_iter().map(|e| template.with_expolygon(e)));
                }
            }
        }
        Ok(out)
    }

    fn region_perimeters(
        &self,
        print: &PrintSettings,
        layer_index: usize,
        region: usize,
        slices: &[Surface],
        group: &[usize],
        rng: &RefCell<Mt19937>,
    ) -> Result<Perimeters> {
        let scale = print.scale;
        let layer = &self.layers[layer_index];
        let upper = self.layers.get(layer_index + 1);
        let config = &self.regions.all[region].config;
        let spiral = print.config.spiral_mode
            && layer.id as i64 >= i64::from(config.bottom_shell_layers)
            && layer.print_z >= config.bottom_shell_thickness - EPSILON;
        let lower = layer_index
            .checked_sub(1)
            .map(|i| {
                printable_slices(&self.layers[i].lslices, layer.id as i32, &self.config, &print.config, scale)
                    .ok_or(orca_toolpath::FlowError::Missing("nozzle_diameter"))
            })
            .transpose()?;
        let compatible: Vec<_> =
            group.iter().map(|&g| (&self.regions.all[g].config, &layer.regions[g].slices.surfaces[..])).collect();
        let flow = |role| self.flow(print, layer, region, role);
        let generator = PerimeterGenerator {
            fuzzy: Some(FuzzyInput { slice_z: layer.slice_z, compatible_regions: &compatible, rng }),
            slices,
            layer: layer.id as i32,
            layer_height: layer.height,
            model_rotation_rad: self.model_rotation(&self.regions.all[region]),
            scale,
            outer: flow(FlowRole::ExternalPerimeter)?,
            inner: flow(FlowRole::Perimeter)?,
            solid: flow(FlowRole::SolidInfill)?,
            overhang: self.bridging_flow(print, layer, region, FlowRole::Perimeter, self.config.thick_bridges)?,
            upper: upper.map(|l| &l.lslices[..]),
            upper_same_region: upper.map(|l| &l.regions[region].slices.surfaces[..]),
            lower: lower.as_deref(),
            region: config,
            object: &self.config,
            print: &print.config,
            spiral,
        };
        let arachne = self.config.wall_generator == PerimeterGeneratorType::Arachne && !spiral;
        Ok(if arachne { generator.process_arachne()? } else { generator.process_classic()? })
    }

    /// The parts of other regions that the walls of `group` would reach along its overhangs. A bridge
    /// in a region of its own would otherwise get walls in mid air, where a single region has none.
    fn neighbours_along_overhangs(
        &self,
        print: &PrintSettings,
        layer_index: usize,
        group: &[usize],
    ) -> Result<Vec<ExPolygon>> {
        let scale = print.scale;
        let layer = &self.layers[layer_index];
        let wall_loops = self.regions.all[group[0]].config.wall_loops;
        let Some(lower) = layer_index.checked_sub(1).map(|i| &self.layers[i]).filter(|_| wall_loops > 0) else {
            return Ok(vec![]);
        };
        let (mut own, mut others) = (vec![], vec![]);
        for (i, region) in layer.regions.iter().enumerate() {
            if group.contains(&i) { &mut own } else { &mut others }.extend(region.expolygons());
        }
        if others.is_empty() {
            return Ok(vec![]);
        }
        let flow = |role| self.flow(print, layer, group[0], role);
        let wall_width = flow(FlowRole::ExternalPerimeter)?.scaled_width(scale);
        let overhangs = bridged_overhangs(Some(lower), &own, wall_width as f32);
        if overhangs.is_empty() {
            return Ok(vec![]);
        }
        let spacing = flow(FlowRole::Perimeter)?.scaled_spacing(scale);
        let walls = (wall_width + Coord::from(wall_loops) * spacing) as f32;
        let margin = (wall_width as f64 + scale.scale(EXTERNAL_INFILL_MARGIN)) as f32;
        let mut out = intersection_ex(&others, &offset(&overhangs, walls + margin, Join::MITER));
        let along = offset(&overhangs, (2 * wall_width) as f32, Join::MITER);
        out.retain(|e| !intersection(&along, e).is_empty());
        // Neighbours may be thinner than the walls. The void past their outline takes the rest.
        if !out.is_empty() {
            let mut covered = polygons(&layer.lslices);
            covered.extend(offset(&own, (wall_width / 2) as f32, Join::MITER));
            let void = diff_ex(&offset(&out, walls, Join::MITER), &union(&covered));
            out.extend(void);
        }
        Ok(out)
    }
}

/// What the walls of a layer leave in one region.
#[derive(Default)]
struct RegionWalls {
    perimeters: ExtrusionEntityCollection,
    thin_fills: ExtrusionEntityCollection,
    fill: Vec<Surface>,
    /// When it differs from the shapes of `fill`.
    fill_expolygons: Option<Vec<ExPolygon>>,
    no_overlap: Vec<ExPolygon>,
}

fn is_perimeter_compatible(print: &PrintSettings, a: &PrintRegion, b: &PrintRegion) -> bool {
    let (a, b) = (&a.config, &b.config);
    // The filament counts from 1 here, but the map from 0. The reference compares these values too.
    let map = &print.config.filament_map;
    let extruder = map.get(a.outer_wall_filament_id as usize).map_or(0, |e| (e - 1) as usize);
    macro_rules! same {
        ($($key:ident)*) => { $(a.$key == b.$key)&&* };
    }
    macro_rules! same_speed {
        ($($key:ident)*) => { $(get_at(&a.$key, extruder) == get_at(&b.$key, extruder))&&* };
    }
    let same_text = |key| a.option(key).unwrap().serialize().ok() == b.option(key).unwrap().serialize().ok();
    same!(outer_wall_filament_id inner_wall_filament_id wall_loops wall_sequence is_infill_first)
        && same_speed!(inner_wall_speed outer_wall_speed small_perimeter_speed gap_infill_speed)
        && same!(filter_out_gap_fill detect_overhang_wall unsupported_wall_last overhang_reverse
            overhang_reverse_threshold wall_direction)
        && same_text("inner_wall_line_width")
        && same_text("outer_wall_line_width")
        && same!(detect_thin_wall infill_wall_overlap top_bottom_infill_wall_overlap only_one_wall_first_layer
            only_one_wall_top min_width_top_surface seam_slope_type seam_slope_conditional scarf_angle_threshold
            scarf_overhang_threshold scarf_joint_speed scarf_joint_flow_ratio seam_slope_start_height
            seam_slope_entire_loop seam_slope_min_length seam_slope_steps seam_slope_inner_walls)
}

/// The parts over the void that are wide enough for a bridge. The walls print narrower ones.
fn bridged_overhangs(lower: Option<&Layer>, slices: &[ExPolygon], wall_width: f32) -> Vec<ExPolygon> {
    lower.map_or(vec![], |lower| opening_ex(&diff_ex(slices, &lower.lslices), wall_width, Join::MITER))
}

/// The runs of a line outside `area`, in the order and direction of the line.
fn runs_outside(line: Polyline, area: &[Polygon], scale: Scale) -> Vec<Polyline> {
    let whole = diff_pl(&line, area);
    let length = whole.iter().fold(0., |sum, l| sum + l.length());
    if whole.is_empty() {
        return vec![];
    }
    if (length - line.length()).abs() < scale.scaled_epsilon() {
        return vec![line];
    }
    let mut runs: Vec<Polyline> = vec![];
    for segment in line.points.windows(2) {
        let (a, dir) = (segment[0], segment[1] - segment[0]);
        let mut pieces = diff_pl(&Polyline::new(segment.to_vec()), area);
        for piece in &mut pieces {
            if dir.dot(piece.points[piece.points.len() - 1] - piece.points[0]) < 0. {
                piece.points.reverse();
            }
        }
        sort_by(&mut pieces, |l, r| dir.dot(l.points[0] - a).partial_cmp(&dir.dot(r.points[0] - a)).unwrap());
        for piece in pieces {
            match runs.last_mut() {
                Some(run) if run.points.last() == piece.points.first() => run.points.extend(piece.points.last()),
                _ => runs.push(piece),
            }
        }
    }
    runs
}

/// Removes what extrusions lay over `area`, splitting them at its boundary.
fn remove_extrusions_over(collection: &mut ExtrusionEntityCollection, area: &[Polygon], scale: Scale) {
    let end = |path: &ExtrusionPath| path.polyline.points.last().map(|p| p.xy());
    for mut entity in std::mem::take(&mut collection.entities) {
        if let ExtrusionEntity::Collection(child) = &mut entity {
            remove_extrusions_over(child, area, scale);
            if !child.entities.is_empty() {
                collection.entities.push(entity);
            }
            continue;
        }
        let mut runs: Vec<Vec<ExtrusionPath>> = vec![];
        let (mut length, mut whole) = (0., 0.);
        for path in entity.paths() {
            whole += path.length();
            for run in runs_outside(path.polyline.to_polyline(), area, scale) {
                length += run.length();
                let start = run.points.first().copied();
                let piece =
                    ExtrusionPath { polyline: Polyline3::from_polyline(&run, 0), inset_idx: -1, ..path.clone() };
                match runs.last_mut() {
                    Some(last) if last.last().and_then(end) == start => last.push(piece),
                    _ => runs.push(vec![piece]),
                }
            }
        }
        if entity.paths().is_empty() || f64::abs(length - whole) < scale.scaled_epsilon() {
            collection.entities.push(entity);
            continue;
        }
        let inset_idx = match &entity {
            ExtrusionEntity::Path(p) => p.inset_idx,
            ExtrusionEntity::MultiPath { inset_idx, .. } => *inset_idx,
            ExtrusionEntity::Loop(l) => l.inset_idx,
            ExtrusionEntity::Collection(c) => c.inset_idx,
        };
        // The last run of a loop goes on in its first one.
        if matches!(entity, ExtrusionEntity::Loop(_))
            && runs.len() > 1
            && runs.last().and_then(|r| r.last()).and_then(end) == runs[0][0].polyline.points.first().map(|p| p.xy())
        {
            let mut last = runs.pop().unwrap();
            last.append(&mut runs[0]);
            runs[0] = last;
        }
        for mut run in runs {
            let length = run.iter().fold(0., |sum, p| sum + p.length());
            // A stub no longer than it is wide would only leave a blob.
            if length <= scale.scale(run[0].width.into()) {
                continue;
            }
            collection.entities.push(if run.len() == 1 {
                ExtrusionEntity::Path(ExtrusionPath { inset_idx, ..run.remove(0) })
            } else {
                ExtrusionEntity::MultiPath { paths: run, can_reverse: true, inset_idx }
            });
        }
    }
}
