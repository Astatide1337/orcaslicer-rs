//! PrintObjectSlice.cpp: cuts the volumes of an object into layers and sorts the slices into regions.
use super::layer::chain_islands;
use super::regions::{LayerRangeRegions, VolumeRegion, solid_or_modifier};
use super::{Error, Layer, LayerRegion, PrintObject, PrintRegion, PrintSettings, Result};
use crate::slicing::{SlicingParameters, generate_object_layers, layer_height_profile_from_ranges};
use orca_config::enums::SlicingMode;
use orca_geometry::libstdcxx_sort::sort;
use orca_geometry::{
    BoundingBox, Coord, EPSILON, ExPolygon, Extents, Join, MultiPoint, Point, Polygon, Safety, Scale, closing_ex,
    diff_ex, diff_ex_with, intersection_ex, offset_ex, offset_polygon, union, union_ex, xor_ex,
};
use orca_mesh::slicer::{self, MeshSlicingParams, MeshSlicingParamsEx, slice_mesh_ex};
use orca_model::{ModelObject, ModelVolume, ModelVolumeType};
use orca_perimeters::interlocking::{InterlockingRegion, interlock};
use orca_slices::elephant_foot_compensation_all;
use orca_toolpath::FlowRole;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::mem::take;

/// Volumes that touch each other on the first layer.
#[derive(Clone, Debug, Default)]
pub struct VolumeGroup {
    pub id: usize,
    pub volumes: Vec<usize>,
    pub slices: Vec<ExPolygon>,
}
/// The slices of one volume, by layer.
#[derive(Clone, Debug, Default)]
pub struct VolumeSlices {
    pub volume: usize,
    pub slices: Vec<Vec<ExPolygon>>,
}

fn slice_volume(volume: &ModelVolume, zs: &[f32], mut params: MeshSlicingParamsEx) -> Vec<Vec<ExPolygon>> {
    if zs.is_empty() || volume.mesh.indices().is_empty() {
        return vec![];
    }
    // Upstream means to flip a mirrored mesh, but tests a rotation that never contains a mirror.
    params.base.trafo = params.base.trafo.compose(volume.transform);
    slice_mesh_ex(&volume.mesh, zs, params)
}

/// Cuts a volume in some height ranges only. The other layers stay empty.
fn slice_volume_in_ranges(
    volume: &ModelVolume,
    zs: &[f32],
    ranges: &[[f64; 2]],
    params: MeshSlicingParamsEx,
) -> Vec<Vec<ExPolygon>> {
    let (Some(&first), Some(&last)) = (zs.first(), zs.last()) else { return vec![] };
    if let [[lo, hi]] = ranges
        && f64::from(first) >= *lo
        && f64::from(last) < *hi
    {
        return slice_volume(volume, zs, params);
    }
    let mut inside = vec![];
    let mut i = 0;
    for &[lo, hi] in ranges {
        i += zs[i..].iter().take_while(|&&z| f64::from(z) < lo).count();
        let n = zs[i..].iter().take_while(|&&z| f64::from(z) < hi).count();
        inside.extend(i..i + n);
        i += n;
    }
    if inside.is_empty() {
        return vec![];
    }
    let heights: Vec<f32> = inside.iter().map(|&i| zs[i]).collect();
    let mut out = vec![vec![]; zs.len()];
    for (i, layer) in inside.into_iter().zip(slice_volume(volume, &heights, params)) {
        out[i] = layer;
    }
    out
}

fn shrink_contour_holes(contour_delta: f32, hole_delta: f32, src: &[ExPolygon]) -> Vec<ExPolygon> {
    let mut out = vec![];
    for expolygon in src {
        let mut holes = vec![];
        for hole in &expolygon.holes {
            let grown =
                if hole_delta == 0. { vec![hole.clone()] } else { offset_polygon(hole, -hole_delta, Join::MITER) };
            for mut hole in grown {
                hole.set_counter_clockwise(true);
                holes.push(hole);
            }
        }
        let contours = if contour_delta == 0. {
            vec![expolygon.contour.clone()]
        } else {
            offset_polygon(&expolygon.contour, contour_delta, Join::MITER)
        };
        if !contours.is_empty() {
            out.extend(diff_ex(&union(&contours), &union(&holes)));
        }
    }
    union_ex(&out)
}

/// Grows first, then shrinks, contours and holes on their own.
fn compensate_xy(contour: f32, hole: f32, mut src: Vec<ExPolygon>) -> Vec<ExPolygon> {
    if contour > 0. || hole > 0. {
        src = shrink_contour_holes(contour.max(0.), hole.max(0.), &src);
    }
    if contour < 0. || hole < 0. {
        src = shrink_contour_holes(contour.min(0.), hole.min(0.), &src);
    }
    src
}

struct Slicer<'a> {
    model: &'a ModelObject,
    regions: &'a super::PrintObjectRegions,
    zs: &'a [f32],
    rotated: bool,
}
impl Slicer<'_> {
    fn slice(
        &self,
        settings: &PrintSettings,
        object: &PrintObject,
        trafo: orca_geometry::Transformation,
    ) -> Vec<VolumeSlices> {
        let print = &settings.config;
        let mode = match object.config.slicing_mode {
            SlicingMode::Regular => slicer::SlicingMode::Regular,
            SlicingMode::EvenOdd => slicer::SlicingMode::EvenOdd,
            SlicingMode::CloseHoles => slicer::SlicingMode::Positive,
        };
        let params = MeshSlicingParamsEx {
            base: MeshSlicingParams { mode, mode_below: mode, trafo, scale: settings.scale, ..Default::default() },
            closing_radius: object.config.slice_closing_radius as f32,
            extra_offset: 0.,
            resolution: if print.resolution <= 0.001 { 0. } else { 0.0025 },
        };
        let mut order: Vec<usize> = (0..self.model.volumes.len()).collect();
        order.sort_by_key(|&i| self.model.volumes[i].id);
        let ranges = &self.regions.ranges;
        let mut out = vec![];
        for i in order {
            let volume = &self.model.volumes[i];
            if !solid_or_modifier(volume) {
                continue;
            }
            let mut params = params;
            if volume.is_model_part()
                && print.spiral_mode
                && let Some(range) = ranges.iter().find(|r| r.extents_of(i).is_some())
                && let Some(region) = range.volumes.iter().find(|v| v.volume == i).and_then(|v| v.region)
            {
                // A vase keeps the largest contour, except in its solid bottom.
                params.base.mode = slicer::SlicingMode::PositiveLargestContour;
                let config = &self.regions.all[region].config;
                let solid = config.bottom_shell_thickness - EPSILON;
                let mut below = config.bottom_shell_layers as usize;
                while self.zs.get(below).is_some_and(|&z| f64::from(z) < solid) {
                    below += 1;
                }
                params.base.slicing_mode_normal_below_layer = below;
            }
            let slices = if ranges.len() == 1 {
                if ranges[0].extents_of(i).is_none() { vec![] } else { slice_volume(volume, self.zs, params) }
            } else {
                let own: Vec<_> = ranges.iter().filter(|r| r.extents_of(i).is_some()).map(|r| r.heights).collect();
                slice_volume_in_ranges(volume, self.zs, &own, params)
            };
            if !slices.is_empty() {
                out.push(VolumeSlices { volume: i, slices });
            }
        }
        out
    }

    /// Whether volumes of the range may overlap at this height, so that they have to be clipped.
    /// Otherwise the volume regions that print there.
    fn separate_parts(&self, range: &LayerRangeRegions, z: f64) -> Option<Vec<usize>> {
        let here = |v: &VolumeRegion| self.rotated || f64::from(v.bbox.min[2]) <= z && f64::from(v.bbox.max[2]) >= z;
        let is_part = |v: &VolumeRegion| self.model.volumes[v.volume].is_model_part();
        if self.rotated && range.volumes.iter().filter(|v| is_part(v)).nth(1).is_some() {
            return None;
        }
        let mut parts = vec![];
        for (i, v) in range.volumes.iter().enumerate().filter(|(_, v)| here(v)) {
            if let Some(&first) = parts.first()
                && range.volumes[first..i].iter().any(|w| here(w) && v.bbox.overlaps_xy(&w.bbox))
            {
                return None;
            }
            if is_part(v) {
                parts.push(i);
            }
        }
        Some(parts)
    }

    /// The slices by region and layer.
    fn sort_into_regions(&self, volumes: Vec<VolumeSlices>) -> Vec<Vec<Vec<ExPolygon>>> {
        // volume_slices_find_by_id uses lower_bound. At a range boundary a
        // modifier can have no slice planes and be absent from the sorted
        // list. In release builds the next volume then supplies its slices.
        let id = |i: usize| self.model.volumes[i].id;
        let source: Vec<_> =
            (0..self.model.volumes.len()).map(|i| volumes.partition_point(|v| id(v.volume) < id(i))).collect();
        let mut by_volume: Vec<_> = volumes.into_iter().map(|v| v.slices).collect();
        // A lookup past the last volume has no geometry.
        by_volume.push(vec![vec![]; self.zs.len()]);
        let mut out = vec![vec![vec![]; self.zs.len()]; self.regions.all.len()];
        let mut overlapping = vec![];
        let mut layer = 0;
        for range in &self.regions.ranges {
            layer += self.zs[layer..].iter().take_while(|&&z| f64::from(z) < range.heights[0]).count();
            if range.volumes.is_empty() {
                continue;
            }
            let count = self.zs[layer..].iter().take_while(|&&z| f64::from(z) < range.heights[1]).count();
            if let [only] = &range.volumes[..] {
                if let Some(region) = only.region {
                    for i in layer..layer + count {
                        out[region][i] = take(&mut by_volume[source[only.volume]][i]);
                    }
                    layer += count;
                }
                continue;
            }
            for i in layer..layer + count {
                match self.separate_parts(range, f64::from(self.zs[i])) {
                    None => {
                        let range = self.regions.range_at(f64::from(self.zs[i]));
                        overlapping.push((i, range, take_layer(&mut by_volume, &source, range, i)));
                    }
                    Some(parts) => {
                        for v in parts.into_iter().map(|p| &range.volumes[p]) {
                            out[v.region.expect("a part has a region")][i].append(&mut by_volume[source[v.volume]][i]);
                        }
                    }
                }
            }
            layer += count;
        }
        let clipped: Vec<_> =
            overlapping.into_par_iter().map(|(i, range, slices)| (i, self.clip(range, slices))).collect();
        for (i, regions) in clipped {
            for (region, slices) in regions {
                out[region][i] = slices;
            }
        }
        out
    }

    /// Cuts the volumes of one layer out of each other. `slices` belong to the volume regions.
    fn clip(&self, range: &LayerRangeRegions, mut slices: Vec<Vec<ExPolygon>>) -> Vec<(usize, Vec<ExPolygon>)> {
        let kind = |i: usize| self.model.volumes[range.volumes[i].volume].kind;
        for (i, v) in range.volumes.iter().enumerate() {
            if slices[i].is_empty() {
                continue;
            }
            if kind(i) == ModelVolumeType::ParameterModifier {
                let source = take(&mut slices[i]);
                if let Some(parent) = v.parent.filter(|&p| !slices[p].is_empty()) {
                    slices[i] = intersection_ex(&slices[parent], &source);
                    slices[parent] = diff_ex(&slices[parent], &source);
                }
                // The next region of the same modifier changes another parent.
                if range.volumes.get(i + 1).is_some_and(|next| next.volume == v.volume) {
                    slices[i + 1] = source;
                }
                continue;
            }
            // Later volumes win over earlier ones.
            let (before, rest) = slices.split_at_mut(i);
            for (j, lower) in before.iter_mut().enumerate().filter(|(_, s)| !s.is_empty()) {
                if kind(j) != ModelVolumeType::NegativeVolume && v.bbox.overlaps_xy(&range.volumes[j].bbox) {
                    *lower = diff_ex(&*lower, &rest[0]);
                }
            }
        }
        // By region and volume, with everything empty at the end.
        let mut sorted: Vec<usize> = (0..slices.len()).collect();
        sort(&mut sorted, |&i| {
            let v = &range.volumes[i];
            let key =
                v.region.filter(|_| !slices[i].is_empty()).map(|region| (region, self.model.volumes[v.volume].id));
            (key.is_none(), key)
        });
        let mut out: Vec<(usize, Vec<ExPolygon>, bool)> = vec![];
        for i in sorted {
            let own = take(&mut slices[i]);
            let Some(region) = range.volumes[i].region.filter(|_| !own.is_empty()) else { break };
            match out.last_mut().filter(|o| o.0 == region) {
                Some(o) => {
                    o.1.extend(own);
                    o.2 = true;
                }
                None => out.push((region, own, false)),
            }
        }
        out.into_iter()
            .map(|(region, slices, several)| {
                let closing = Scale::Standard.scaled_epsilon() as f32;
                (region, if several { closing_ex(&slices, closing, closing, Join::MITER) } else { slices })
            })
            .collect()
    }
}
fn take_layer(
    by_volume: &mut [Vec<Vec<ExPolygon>>],
    source: &[usize],
    range: &LayerRangeRegions,
    layer: usize,
) -> Vec<Vec<ExPolygon>> {
    range.volumes.iter().map(|v| take(&mut by_volume[source[v.volume]][layer])).collect()
}

/// Whether slices of two volumes touch on the same or on adjacent layers.
fn volumes_touch(a: &[(Vec<ExPolygon>, BoundingBox)], b: &[(Vec<ExPolygon>, BoundingBox)]) -> bool {
    let overlap = |i: usize, j: usize| {
        let (Some(a), Some(b)) = (a.get(i), b.get(j)) else { return false };
        a.1.defined && b.1.defined && a.1.overlap(b.1) && a.0.iter().any(|p| b.0.iter().any(|q| p.overlaps(q)))
    };
    a.len() == b.len() && (0..a.len()).any(|i| overlap(i, i) || overlap(i, i + 1) || i > 0 && overlap(i, i - 1))
}
fn simplify(slices: &mut [ExPolygon], resolution: f64) {
    slices.iter_mut().for_each(|e| e.douglas_peucker(resolution));
}

/// A circle in several turned versions, so that the corners of layers do not lie on each other.
fn polyholes(center: Point, radius: Coord, nozzle: Coord, twisted: bool, max_edges: i32, scale: Scale) -> Vec<Polygon> {
    use std::f32::consts::PI;
    let edges = (4. * scale.unscaled(radius) * 0.4 / scale.unscaled(nozzle)).round() as i32;
    let edges = max_edges.min(edges.max(3)) as usize;
    let count = if twisted { 5 } else { 1 };
    let turn = if twisted { 2. * PI / (edges * count) as f32 } else { 0. };
    let mut out = vec![Polygon::default(); count];
    for i in 0..count {
        let radius = radius as f32 / (std::f64::consts::PI / edges as f64).cos() as f32;
        let points = (0..edges)
            .map(|edge| {
                let angle = turn * i as f32 + (PI * 2. * edge as f32) / edges as f32;
                let at = |c: Coord, d: f32| f64::from(c as f32 + radius * d).round() as Coord;
                Point::new(at(center.x, angle.cos()), at(center.y, angle.sin()))
            })
            .collect();
        let mut polygon = Polygon::new(points);
        polygon.set_counter_clockwise(false);
        out[if i % 2 == 0 { i / 2 } else { count.div_ceil(2) + i / 2 }] = polygon;
    }
    out
}

/// What the holes that become the same polyhole have in common.
#[derive(Clone, Copy)]
struct HoleShape {
    center: Point,
    radius: f32,
    filament: i32,
    tolerance: Coord,
    twisted: bool,
    max_edges: i32,
}
impl HoleShape {
    fn of(hole: &Polygon, config: &orca_config::static_config::PrintRegionConfig, scale: Scale) -> Option<Self> {
        if hole.points.len() <= 8 || !hole.angle_points(std::f64::consts::PI, true).is_empty() {
            return None;
        }
        let center = hole.centroid()?;
        let spread = |distances: &mut dyn Iterator<Item = f64>| {
            distances.fold((f64::from(f32::MAX), 0f64, 0.), |(min, max, sum), d| (min.min(d), max.max(d), sum + d))
        };
        let distance = |p: Point| (p - center).norm_squared().sqrt();
        let (min, max, sum) = spread(&mut hole.points.iter().map(|&p| distance(p)));
        // The middles of the edges tell a circle from a rectangle.
        let middle = |a: Point, b: Point| Point::new((a.x + b.x) / 2, (a.y + b.y) / 2);
        let (edge_min, edge_max, _) = spread(&mut hole.lines().map(|l| distance(middle(l.a, l.b))));
        let mean = sum / hole.points.len() as f64 * scale.factor();
        let threshold = config.hole_to_polyhole_threshold;
        let threshold = if threshold.percent { mean * threshold.value / 100. } else { threshold.value };
        let tolerance = scale.scaled_epsilon().max(scale.scale(threshold)) as Coord;
        let limit = (tolerance * 2) as f64;
        (max - min < limit && edge_max - edge_min < limit).then_some(Self {
            center,
            radius: max as f32,
            filament: config.outer_wall_filament_id,
            tolerance,
            twisted: config.hole_to_polyhole_twisted,
            max_edges: config.hole_to_polyhole_max_edges,
        })
    }
    fn continues(&self, other: &Self) -> bool {
        self.filament == other.filament
            && (self.center - other.center).norm_squared().sqrt() < self.tolerance as f64
            && (self.radius - other.radius).abs() < self.tolerance as f32
    }
    fn key(&self) -> (Point, u32, i32, Coord, bool, i32) {
        // The radius is positive, so that its bits sort like the number.
        (self.center, self.radius.to_bits(), self.filament, self.tolerance, self.twisted, self.max_edges)
    }
}

impl PrintObject {
    fn new_layers(&self, heights: &[f64]) -> Result<Vec<Layer>> {
        let offsets = self.regions.all.iter().filter(|r| r.config.zaa_enabled).map(|r| r.config.zaa_min_z);
        // Contoured layers are cut at a fixed height above their bottom.
        let offset = offsets.reduce(|a, b| if b < a { b } else { a });
        let mut layers = vec![];
        for (i, pair) in heights.chunks_exact(2).enumerate() {
            let (lo, hi) = (pair[0], pair[1]);
            let slice_z = match offset {
                Some(offset) if i > 0 => {
                    let z = lo + offset;
                    let approx = |a: f64, b: f64| (a - b).abs() < EPSILON;
                    if z < lo && !approx(z, lo) || z > hi && !approx(z, hi) {
                        return Err(Error::Slicing("Bad min Z value".into()));
                    }
                    z
                }
                _ => 0.5 * (lo + hi),
            };
            layers.push(Layer {
                id: self.slicing.raft_layers() + i,
                slice_z,
                print_z: hi + self.slicing.object_print_z_min,
                height: hi - lo,
                regions: vec![LayerRegion::default(); self.regions.all.len()],
                ..Default::default()
            });
        }
        Ok(layers)
    }

    /// `posSlice`: the layers with their slices, which all later steps work on.
    pub fn slice(&mut self, settings: &PrintSettings) -> Result<()> {
        let profile = layer_height_profile(&self.model, &self.slicing);
        self.warnings.clear();
        let zs = generate_object_layers(&self.slicing, &profile, self.config.precise_z_height);
        self.layers = self.new_layers(&zs)?.into();
        let scale = settings.scale;
        let mut trafo = self.trafo_centered(scale);
        let mut global_z = 0.;
        if settings.config.belt_printer {
            let belt = settings.belt();
            let volumes: Vec<_> = self
                .model
                .volumes
                .iter()
                .map(|v| orca_slices::belt::BeltVolume {
                    vertices: v.mesh.vertices(),
                    transform: v.transform,
                    model_part: v.is_model_part(),
                })
                .collect();
            let (rotated, min) = belt.apply_preslice_transforms(trafo, &volumes);
            trafo = rotated;
            let shift = min.unwrap_or_default().min(0.);
            if self.slicing.belt_floor_shear_factor.abs() > EPSILON {
                self.slicing.belt_floor_z_shift = -shift;
            }
            // Keep local slice Z for mesh operations. Only print Z includes the plate position.
            let origin = settings.origin;
            let d = self.instances[0].shift
                - Point::new(scale.scaled(origin[0]), scale.scaled(origin[1]))
                - self.center_offset;
            let rotation = belt.build_forward_transform();
            let z = |p: Point| rotation.transform_point([scale.unscaled(p.x), scale.unscaled(p.y), 0.])[2];
            global_z = shift + z(self.center_offset) + z(d);
        }
        self.belt_trafo = settings.config.belt_printer.then_some(trafo);
        self.belt_global_z = global_z;
        self.slice_volumes(settings, trafo)?;
        if global_z.abs() > EPSILON {
            self.slicing.belt_floor_z_shift += global_z;
            for layer in self.layers.iter_mut() {
                layer.print_z += global_z;
            }
        }
        self.holes_to_polyholes(settings);
        self.group_first_layer(settings);
        self.layers.par_iter_mut().for_each(|layer| {
            layer.lslices_bboxes = layer.lslices.iter().map(|e| std::slice::from_ref(e).extents()).collect();
            layer.backup_untyped_slices();
        });
        if self.layers.is_empty() {
            return Err(Error::Slicing(
                "No layers were detected. You might want to repair the model or check its size or thickness and retry.\n"
                    .into(),
            ));
        }
        Ok(())
    }

    fn slice_volumes(&mut self, settings: &PrintSettings, trafo: orca_geometry::Transformation) -> Result<()> {
        let zs: Vec<f32> = self.layers.iter().map(|l| l.slice_z as f32).collect();
        let slicer = Slicer {
            model: &self.model,
            regions: &self.regions,
            zs: &zs,
            rotated: settings.config.belt_printer && settings.belt().has_rotation(),
        };
        let volumes = if zs.is_empty() { vec![] } else { slicer.slice(settings, self, trafo) };
        let by_region = slicer.sort_into_regions(volumes.clone());
        self.first_layer_slices = volumes;
        for (region, layers) in by_region.into_iter().enumerate() {
            for (layer, slices) in self.layers.iter_mut().zip(layers) {
                layer.regions[region].set_slices(slices);
            }
        }
        while self.layers.last().is_some_and(Layer::is_empty) {
            self.layers.pop();
        }
        self.make_overhangs_printable(settings.scale);

        // Paint splits the slices as they were cut, so the XY compensation does not go with it.
        let has_compensation = self.config.xy_hole_compensation != 0. || self.config.xy_contour_compensation != 0.;
        let colors = self.apply_color_painting(settings);
        if colors && has_compensation {
            self.warnings.push(
                "An object's XY size compensation will not be used because it is also color-painted.\nXY Size \
                 compensation cannot be combined with color-painting."
                    .into(),
            );
        }
        let fuzzy = self.apply_fuzzy_skin_painting(settings)?;
        if fuzzy && has_compensation {
            self.warnings.push(format!(
                "An object has enabled XY Size compensation which will not be used because it is also fuzzy skin \
                 painted.\nXY Size compensation cannot be combined with fuzzy skin painting.\nObject name: {}",
                self.model.name
            ));
        }
        self.interlock(settings)?;
        self.compensate_size(settings, !(colors || fuzzy))
    }

    /// Lets parts of different filaments grip each other with beams.
    fn interlock(&mut self, settings: &PrintSettings) -> Result<()> {
        if !self.config.interlocking_beam {
            return Ok(());
        }
        let role = FlowRole::ExternalPerimeter;
        let region = |r: &PrintRegion| {
            let flow = r.flow(settings, &self.config, role, 0.1, false)?;
            let external_extruder = r.filament(role).unwrap_or(0);
            Ok(InterlockingRegion { external_extruder, line_width: flow.scaled_width(settings.scale) })
        };
        let regions = self.regions.all.iter().map(region).collect::<Result<Vec<_>>>()?;
        let slices = |l: &mut Layer| l.regions.iter_mut().map(LayerRegion::take_expolygons).collect();
        let mut layers: Vec<_> = self.layers.iter_mut().map(slices).collect();
        interlock(&mut layers, &regions, &self.config, settings.scale);
        for (layer, slices) in self.layers.iter_mut().zip(layers) {
            layer.regions.iter_mut().zip(slices).for_each(|(region, slices)| region.set_slices(slices));
        }
        Ok(())
    }

    /// Grows each layer by what the layer above needs under it.
    fn make_overhangs_printable(&mut self, scale: Scale) {
        let angle = self.config.make_overhang_printable_angle;
        if angle == 90. || self.layers.is_empty() {
            return;
        }
        let reach = (angle * std::f64::consts::PI / 180.).tan() * self.config.layer_height;
        let reach = -(scale.scale(reach) as f32);
        let hole_area = f64::from(scale.scale(scale.scale(self.config.make_overhang_printable_hole_size)) as f32);
        let regions = &self.regions.all;
        let epsilon = scale.scaled_epsilon() as f32;
        for i in (0..self.layers.len() - 1).rev() {
            let (layers, above) = self.layers.split_at_mut(i + 1);
            let (layer, above) = (&mut layers[i], &above[0]);
            let enabled = |r: usize| regions[r].config.make_overhang_printable;
            if above.is_empty()
                || layer.regions.iter().enumerate().all(|(r, l)| l.slices.surfaces.is_empty() || !enabled(r))
            {
                continue;
            }
            // Offset all regions together, so that nothing breaks along their borders.
            let mut upper = union_ex(&above.merged(regions, epsilon));
            let current = union_ex(&layer.merged(regions, epsilon));
            if hole_area > 0. {
                // The layer above closes a hole: leave it open.
                for hole in current.iter().flat_map(|e| &e.holes).filter(|h| h.area().abs() < hole_area) {
                    let hole = ExPolygon { contour: hole.clone(), holes: vec![] };
                    let covered = intersection_ex(&upper, &hole);
                    if !covered.is_empty() && xor_ex(&covered, &hole).is_empty() {
                        upper = diff_ex(&upper, &hole);
                    }
                }
            }
            let upper = offset_ex(&upper, reach, Join::MITER);
            for r in (0..regions.len()).filter(|&r| enabled(r)) {
                let mut added = union_ex(&intersection_ex(&above.regions[r].slices.surfaces, &upper));
                added.retain(|e| !diff_ex(e, &current).is_empty());
                let own = layer.regions[r].take_expolygons();
                layer.regions[r].set_slices(union_ex(&[&own[..], &added[..]].concat()));
                for other in (0..regions.len()).filter(|&o| o != r) {
                    let slices = layer.regions[other].take_expolygons();
                    layer.regions[other].set_slices(diff_ex_with(&slices, &added, Safety::Offset));
                }
            }
        }
    }

    /// The compensation of contour, hole and elephant foot, then the islands of each layer.
    fn compensate_size(&mut self, settings: &PrintSettings, xy: bool) -> Result<()> {
        let scale = settings.scale;
        let scaled = |v: f64| scale.scale(v) as f32;
        let config = &self.config;
        let hole = if xy { scaled(config.xy_hole_compensation) } else { 0. };
        let contour = if xy { scaled(config.xy_contour_compensation) } else { 0. };
        let foot = if config.raft_layers == 0 { scaled(config.elefant_foot_compensation) } else { 0. };
        let foot_layers = config.elefant_foot_compensation_layers;
        let regions = &self.regions.all;
        self.layers.par_iter_mut().enumerate().try_for_each(|(i, layer)| -> Result<()> {
            let foot = if foot > 0. && (i as i64) < i64::from(foot_layers) {
                foot - (foot / foot_layers as f32) * i as f32
            } else {
                0.
            };
            // The first layers without the compensation of the elephant foot.
            let mut uncompensated = None;
            let first_layer = layer.id == 0;
            let mut squeeze = |slices: Vec<ExPolygon>| -> Result<Vec<ExPolygon>> {
                let flow = regions[0].flow(settings, config, FlowRole::ExternalPerimeter, layer.height, first_layer)?;
                let out = elephant_foot_compensation_all(&slices, &flow, scale.factor() * f64::from(foot), scale);
                uncompensated = Some(slices);
                Ok(out)
            };
            if let [region] = &mut layer.regions[..] {
                if foot > 0. || contour != 0. || hole != 0. {
                    let mut slices = compensate_xy(contour, hole, region.take_expolygons());
                    if foot > 0. {
                        slices = union_ex(&squeeze(slices)?);
                    }
                    region.set_slices(slices);
                }
            } else {
                let grow = hole.max(contour);
                if grow > 0. {
                    // Grow the layer as a whole, then share it out again. The first regions get the most.
                    let merged = union_ex(&layer.merged(regions, scale.scaled_epsilon() as f32));
                    let merged = shrink_contour_holes(contour.max(0.), hole.max(0.), &merged);
                    let mut done: Vec<Polygon> = vec![];
                    for (i, region) in layer.regions.iter_mut().enumerate() {
                        let grown = offset_ex(&region.take_expolygons(), grow, Join::MITER);
                        let mut slices = intersection_ex(&grown, &merged);
                        if i > 0 {
                            slices = diff_ex(&slices, &done);
                        }
                        done.extend(slices.iter().flat_map(|e| e.contours().cloned()));
                        region.set_slices(slices);
                    }
                }
                let shrink = hole.min(contour);
                if shrink < 0. || foot > 0. {
                    let mut trimming = if foot > 0. {
                        let eps = (scale.scale(config.slice_closing_radius) * 1.5) as f32;
                        squeeze(offset_ex(&layer.merged(regions, eps), -eps, Join::MITER))?
                    } else {
                        layer.merged(regions, scale.scaled_epsilon() as f32)
                    };
                    if shrink < 0. {
                        trimming = shrink_contour_holes(contour.min(0.), hole.min(0.), &trimming);
                    }
                    for region in &mut layer.regions {
                        let slices = region.take_expolygons();
                        region.set_slices(intersection_ex(&slices, &trimming));
                    }
                }
            }
            layer.make_slices();
            if let Some(slices) = uncompensated {
                layer.lslices = chain_islands(slices);
            }
            Ok(())
        })
    }

    /// Replaces round holes by polygons that print to size.
    fn holes_to_polyholes(&mut self, settings: &PrintSettings) {
        type Place = (usize, usize, usize);
        let regions = &self.regions.all;
        if !regions.iter().any(|r| r.config.hole_to_polyhole) {
            return;
        }
        let mut found: Vec<Vec<(HoleShape, Place)>> = self
            .layers
            .par_iter()
            .map(|layer| {
                let mut out = vec![];
                for (r, region) in layer.regions.iter().enumerate().filter(|(r, _)| regions[*r].config.hole_to_polyhole)
                {
                    for (s, surface) in region.slices.surfaces.iter().enumerate() {
                        for (h, hole) in surface.expolygon.holes.iter().enumerate() {
                            let shape = HoleShape::of(hole, &regions[r].config, settings.scale);
                            out.extend(shape.map(|shape| (shape, (r, s, h))));
                        }
                    }
                }
                out
            })
            .collect();
        let mut by_shape = BTreeMap::new();
        for i in 0..self.layers.len() {
            for (shape, place) in take(&mut found[i]) {
                let mut top = self.layers[i].print_z as f32;
                let mut holes = vec![(i, place)];
                for (j, above) in self.layers.iter().enumerate().skip(i + 1) {
                    if above.print_z - above.height - f64::from(top) > EPSILON {
                        break;
                    }
                    if let Some(at) = found[j].iter().position(|(other, _)| shape.continues(other)) {
                        top = above.print_z as f32;
                        holes.push((j, found[j].remove(at).1));
                    }
                }
                // One layer alone may be the edge of a cavity, unless it lies on the bed.
                if holes.len() >= 2 || i == 0 {
                    by_shape.entry(shape.key()).or_insert((shape, holes));
                }
            }
        }
        for (shape, holes) in by_shape.into_values() {
            let diameters = &settings.config.nozzle_diameter;
            let nozzle = *orca_config::option::get_at(diameters, shape.filament.wrapping_sub(1) as usize);
            let nozzle = settings.scale.scaled(nozzle);
            let polygons =
                polyholes(shape.center, shape.radius as Coord, nozzle, shape.twisted, shape.max_edges, settings.scale);
            for (i, (r, s, h)) in holes {
                let layer = &mut self.layers[i];
                let hole = &mut layer.regions[r].slices.surfaces[s].expolygon.holes[h];
                let old = std::mem::replace(hole, polygons[i % polygons.len()].clone());
                for island in layer.lslices.iter_mut().flat_map(|e| &mut e.holes).filter(|h| **h == old) {
                    *island = hole.clone();
                }
            }
        }
    }

    /// Groups the parts that touch, so that each group gets a brim of its own.
    fn group_first_layer(&mut self, settings: &PrintSettings) {
        let Some(first) = self.layers.first_mut() else { return };
        let resolution = settings.scale.scale(settings.config.resolution);
        let reach = 0.05 / settings.scale.factor();
        let kind = |v: &VolumeSlices| self.model.volumes[v.volume].kind;
        let parts: Vec<_> = self.first_layer_slices.iter().filter(|v| kind(v) == ModelVolumeType::ModelPart).collect();
        let grown: Vec<Vec<(Vec<ExPolygon>, BoundingBox)>> = parts
            .par_iter()
            .map(|v| {
                let grow = |slices: &Vec<ExPolygon>| {
                    let mut slices = slices.clone();
                    simplify(&mut slices, resolution);
                    let slices = offset_ex(&slices, reach as f32, Join::MITER);
                    let bbox = slices[..].extents();
                    (slices, bbox)
                };
                v.slices.par_iter().map(grow).collect()
            })
            .collect();
        let mut group: Vec<Option<usize>> = vec![None; parts.len()];
        for i in 0..parts.len() {
            group[i].get_or_insert(i);
            for j in i + 1..parts.len() {
                if !volumes_touch(&grown[i], &grown[j]) {
                    continue;
                }
                let a = group[i].unwrap();
                let b = *group[j].get_or_insert(a);
                if a != b {
                    group.iter_mut().filter(|g| **g == Some(a.max(b))).for_each(|g| *g = Some(a.min(b)));
                }
            }
        }
        let mut groups: Vec<VolumeGroup> = vec![];
        for (i, id) in group.iter().enumerate().map(|(i, id)| (i, id.unwrap())) {
            let at = groups.iter().position(|g| g.id == id).unwrap_or_else(|| {
                groups.push(VolumeGroup { id, ..Default::default() });
                groups.len() - 1
            });
            groups[at].volumes.push(parts[i].volume);
            groups[at].slices.extend(grown[i][0].0.iter().cloned());
        }
        let negative = self.first_layer_slices.iter().filter(|v| kind(v) == ModelVolumeType::NegativeVolume);
        let negative: Vec<ExPolygon> = negative.flat_map(|v| v.slices[0].iter().cloned()).collect();
        for group in &mut groups {
            group.slices = offset_ex(&union_ex(&group.slices), -reach as f32, Join::MITER);
            simplify(&mut group.slices, resolution);
            group.slices = diff_ex(&group.slices, &negative);
            simplify(&mut group.slices, resolution);
        }

        // Share the islands of the first layer out to the groups that cover them best.
        let shapes: Vec<Vec<ExPolygon>> = groups
            .iter_mut()
            .map(|g| {
                simplify(&mut g.slices, resolution);
                take(&mut g.slices)
            })
            .collect();
        for island in &first.lslices {
            let mut simple = island.clone();
            simple.douglas_peucker(resolution);
            let mut least = simple.area();
            if least <= 0. {
                continue;
            }
            let mut best = None;
            for (i, shape) in shapes.iter().enumerate() {
                let rest = diff_ex(&simple, shape).iter().fold(0., |sum, e| sum + e.area());
                if rest < least {
                    least = rest;
                    best = Some(i);
                }
            }
            if let Some(i) = best {
                groups[i].slices.push(island.clone());
            }
        }
        self.first_layer_groups = groups;
    }
}

/// `update_layer_height_profile`: the profile of the object, or the one that its height ranges give.
pub fn layer_height_profile(model: &ModelObject, slicing: &SlicingParameters) -> Vec<f64> {
    let own = model.layer_height_profile.get();
    let fits = own.len() >= 2
        && own.len().is_multiple_of(2)
        && (own[own.len() - 2] - slicing.object_print_z_uncompensated_max + slicing.object_print_z_min).abs() <= 1e-3
        && own[1] == slicing.first_object_layer_height;
    if fits { own.to_vec() } else { layer_height_profile_from_ranges(slicing, &model.layer_config_ranges) }
}
