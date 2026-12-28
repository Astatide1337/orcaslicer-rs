//! The part of PrintObjectSlice.cpp that moves painted areas to the regions of their paint.
use super::regions::LayerRangeRegions;
use super::{Layer, PrintObject, PrintSettings, Result};
use orca_config::option::get_at;
use orca_config::static_config::{PrintObjectConfig, PrintRegionConfig};
use orca_geometry::{
    BoundingBox, EPSILON, ExPolygon, Extents, Join, Polygon, Scale, Surface, closing_ex, diff, intersection_ex,
    opening, union_ex,
};
use orca_slices::painting::{
    self, Painting, Segmentation, fuzzy_skin_segmentation_by_painting, multi_material_segmentation_by_painting,
};
use orca_toolpath::{Flow, FlowRole};
use rayon::prelude::*;
use std::mem::take;

/// The new slices of a region.
#[derive(Clone, Default)]
struct Slices {
    expolygons: Vec<ExPolygon>,
    needs_merge: bool,
}
impl Slices {
    fn add(&mut self, new: Vec<ExPolygon>) {
        self.needs_merge |= !self.expolygons.is_empty();
        self.expolygons.extend(new);
    }
}
struct Painted {
    expolygons: Vec<ExPolygon>,
    bbox: BoundingBox,
}
impl Painted {
    fn new(expolygons: Vec<ExPolygon>) -> Self {
        Self { bbox: expolygons[..].extents(), expolygons }
    }
    fn touches(&self, bbox: BoundingBox) -> bool {
        self.bbox.defined && bbox.overlap(self.bbox)
    }
}

fn extents(surfaces: &[Surface]) -> BoundingBox {
    surfaces.iter().fold(BoundingBox::default(), |mut all, s| {
        all.merge_box(std::slice::from_ref(&s.expolygon).extents());
        all
    })
}

fn outer_wall_width(region: &PrintRegionConfig, object: &PrintObjectConfig, nozzles: &[f64]) -> f64 {
    let nozzle = *get_at(nozzles, region.outer_wall_filament_id.wrapping_sub(1) as usize);
    let own = region.outer_wall_line_width;
    let width = if own.value == 0. { object.line_width } else { own };
    if width.percent {
        nozzle * width.value / 100.
    } else if width.value <= 0. {
        Flow::auto_extrusion_width(FlowRole::ExternalPerimeter, nozzle as f32).into()
    } else {
        width.value
    }
}

/// Drops the slivers that subtracting paint leaves, because the paint has been simplified.
fn printable(polygons: Vec<Polygon>, scale: Scale) -> Vec<Polygon> {
    if polygons.is_empty() {
        return polygons;
    }
    let delta = scale.scale(5. * EPSILON) as f32;
    opening(&union_ex(&polygons), delta, delta, Join::MITER)
}

fn set_slices(layer: &mut Layer, by_region: Vec<Slices>, scale: Scale) {
    for (region, new) in layer.regions.iter_mut().zip(by_region) {
        region.set_slices(if new.needs_merge {
            let closing = scale.scale(10. * EPSILON) as f32;
            closing_ex(&new.expolygons, closing, closing, Join::MITER)
        } else {
            new.expolygons
        });
    }
}

fn apply_colors(layer: &mut Layer, range: &LayerRangeRegions, colors: Vec<Vec<ExPolygon>>, scale: Scale) {
    if colors.iter().all(Vec::is_empty) {
        return;
    }
    let colors: Vec<_> = colors.into_iter().map(Painted::new).collect();
    let mut by_region = vec![Slices::default(); layer.regions.len()];
    // Sorted by region and filament.
    let mut painted = &range.painted[..];
    for (r, region) in layer.regions.iter().enumerate() {
        let slices = &region.slices.surfaces;
        let Some(first) = painted.iter().position(|p| range.volumes[p.parent].region == Some(r)) else { continue };
        if slices.is_empty() {
            continue;
        }
        painted = &painted[first..];
        let bbox = extents(slices);
        let mut own = None;
        for (i, color) in colors.iter().enumerate().filter(|(_, c)| c.touches(bbox)) {
            let Some(target) = painted.iter().position(|p| p.filament as usize > i) else { break };
            painted = &painted[target..];
            if painted[0].region == r {
                own = Some(i);
                continue;
            }
            let stolen = intersection_ex(slices, &color.expolygons);
            if !stolen.is_empty() {
                by_region[painted[0].region].add(stolen);
            }
        }
        let mut rest: Vec<Polygon> = slices.iter().flat_map(|s| s.expolygon.contours().cloned()).collect();
        for (_, color) in colors.iter().enumerate().filter(|(i, c)| Some(*i) != own && c.touches(bbox)) {
            rest = diff(&rest, &color.expolygons);
            if rest.is_empty() {
                break;
            }
        }
        let rest = printable(rest, scale);
        if !rest.is_empty() {
            by_region[r].add(union_ex(&rest));
        }
    }
    set_slices(layer, by_region, scale);
}

/// Returns true when anything moved to another region.
fn apply_fuzzy_skin(layer: &mut Layer, range: &LayerRangeRegions, paint: Vec<ExPolygon>, scale: Scale) -> bool {
    if paint.is_empty() {
        return false;
    }
    let paint = Painted::new(paint);
    let mut moved = false;
    let mut by_region = vec![Slices::default(); layer.regions.len()];
    // Sorted by region.
    let mut fuzzy = &range.fuzzy_skin[..];
    for (r, region) in layer.regions.iter().enumerate() {
        let slices = &region.slices.surfaces;
        let Some(first) = fuzzy.iter().position(|f| range.fuzzy_skin_parent_region(f) == r) else { continue };
        if slices.is_empty() {
            continue;
        }
        let target = fuzzy[first].region;
        fuzzy = &fuzzy[first + 1..];
        let mut rest: Vec<Polygon> = slices.iter().flat_map(|s| s.expolygon.contours().cloned()).collect();
        if target != r && extents(slices).overlap(paint.bbox) {
            let stolen = intersection_ex(slices, &paint.expolygons);
            if !stolen.is_empty() {
                moved = true;
                by_region[target].add(stolen);
            }
            rest = printable(diff(&rest, &paint.expolygons), scale);
        }
        if !rest.is_empty() {
            by_region[r].add(union_ex(&rest));
        }
    }
    set_slices(layer, by_region, scale);
    moved
}

impl PrintObject {
    fn segment(
        &self,
        settings: &PrintSettings,
        widths: &[f64],
        run: fn(&Painting<'_>) -> Segmentation,
    ) -> Segmentation {
        let print = &settings.config;
        let slices: Vec<Vec<Vec<ExPolygon>>> =
            self.layers.iter().map(|l| l.regions.iter().map(super::LayerRegion::expolygons).collect()).collect();
        let layers: Vec<_> = self
            .layers
            .iter()
            .zip(&slices)
            .map(|(layer, slices)| {
                let regions = self.regions.all.iter().zip(slices).zip(widths).map(|((region, slices), &width)| {
                    let c = &region.config;
                    let filament = c.outer_wall_filament_id.wrapping_sub(1) as usize;
                    let extruder = print.filament_map.get(filament).map_or(0, |e| e.wrapping_sub(1) as usize);
                    let shells = |paint: i32, shell: i32| if paint > 0 { paint } else { shell }.max(0) as usize;
                    painting::Region {
                        slices,
                        outer_wall_filament_id: c.outer_wall_filament_id as usize,
                        outer_wall_width: width,
                        gap_infill_speed: *get_at(&c.gap_infill_speed, extruder),
                        top_layers: shells(c.top_color_penetration_layers, c.top_shell_layers),
                        bottom_layers: shells(c.bottom_color_penetration_layers, c.bottom_shell_layers),
                    }
                });
                painting::Layer {
                    slice_z: layer.slice_z,
                    print_z: layer.print_z,
                    height: layer.height,
                    regions: regions.collect(),
                }
            })
            .collect();
        run(&Painting {
            layers: &layers,
            volumes: &self.model.volumes,
            centered: self.trafo_centered(settings.scale),
            filaments: print.filament_diameter.len(),
            max_width: self.config.mmu_segmented_region_max_width as f32,
            interlocking_depth: self.config.mmu_segmented_region_interlocking_depth as f32,
            interlocking_beam: self.config.interlocking_beam,
            scale: settings.scale,
        })
    }

    /// Returns true when the object has painted colors that print.
    pub(super) fn apply_color_painting(&mut self, settings: &PrintSettings) -> bool {
        if settings.config.filament_diameter.len() <= 1 || !self.is_mm_painted() {
            return false;
        }
        let nozzles = &settings.config.nozzle_diameter;
        let widths: Vec<_> =
            self.regions.all.iter().map(|r| outer_wall_width(&r.config, &self.config, nozzles)).collect();
        let segmentation = self.segment(settings, &widths, multi_material_segmentation_by_painting);
        let regions = &self.regions;
        self.layers.par_iter_mut().zip(segmentation).for_each(|(layer, colors)| {
            apply_colors(layer, regions.range_at(layer.slice_z), colors, settings.scale);
        });
        true
    }

    /// Returns true when the object has painted fuzzy skin that prints.
    pub(super) fn apply_fuzzy_skin_painting(&mut self, settings: &PrintSettings) -> Result<bool> {
        if !self.is_fuzzy_skin_painted() {
            return Ok(false);
        }
        let mut widths = vec![];
        for region in &self.regions.all {
            let height = self.config.layer_height;
            let flow = region.flow(settings, &self.config, FlowRole::ExternalPerimeter, height, false)?;
            widths.push(flow.width.into());
        }
        let segmentation = self.segment(settings, &widths, fuzzy_skin_segmentation_by_painting);
        let regions = &self.regions;
        let moved = self.layers.par_iter_mut().zip(segmentation).map(|(layer, mut paint)| {
            apply_fuzzy_skin(layer, regions.range_at(layer.slice_z), take(&mut paint[0]), settings.scale)
        });
        Ok(moved.reduce(|| false, |a, b| a | b))
    }
}
