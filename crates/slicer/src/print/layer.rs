//! Layer.cpp and Layer.hpp
use super::region::PrintRegion;
use orca_geometry::{
    BoundingBox, ExPolygon, Join, Line, Polygon, Surface, SurfaceCollection, SurfaceType, chain_points, offset,
    offset_ex, union_ex, union_safety_offset_ex,
};
use orca_toolpath::ExtrusionEntityCollection;

/// The part of a layer that prints with the settings of one region.
#[derive(Clone, Debug, Default)]
pub struct LayerRegion {
    /// Collection of expolygons that the perimeters and the infill share.
    pub slices: SurfaceCollection,
    /// The slices before anything split them by type.
    pub raw_slices: Vec<ExPolygon>,
    /// One collection for each island.
    pub perimeters: ExtrusionEntityCollection,
    /// What fills the gaps between perimeters.
    pub thin_fills: ExtrusionEntityCollection,
    /// One collection for each infilled surface.
    pub fills: ExtrusionEntityCollection,
    /// What the perimeters leave for the infill, split by type.
    pub fill_surfaces: SurfaceCollection,
    /// `fill_surfaces` as the perimeters left it.
    pub fill_expolygons: Vec<ExPolygon>,
    /// The part of the infill that does not overlap with the perimeters.
    pub fill_no_overlap_expolygons: Vec<ExPolygon>,
}

#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub belt_brim: Vec<orca_toolpath::ExtrusionEntity>,
    /// Counts the raft layers too.
    pub id: usize,
    /// The height at which the object was cut, without raft.
    pub slice_z: f64,
    /// The top of the layer.
    pub print_z: f64,
    pub height: f64,
    /// One for each region of the object.
    pub regions: Vec<LayerRegion>,
    /// The islands of all regions together.
    pub lslices: Vec<ExPolygon>,
    pub lslices_bboxes: Vec<BoundingBox>,
    /// The connected body that each island belongs to, an index into `PrintObject::separated_body_bboxes`.
    /// Empty unless an infill needs it.
    pub lslices_separated_component_ids: Vec<usize>,
    /// What hangs over the layer below, for lifting the nozzle only where that helps.
    pub overhangs_for_lift: Vec<ExPolygon>,
    /// Extrusions that are likely to curl up, which slows down what crosses them on the next layer.
    pub curled_lines: Vec<CurledLine>,
}

/// TreeSupport.cpp keeps the branch bases separate from the brim and skirt contours.
#[derive(Clone, Debug, Default)]
pub struct TreeSupport {
    pub base_areas: Vec<ExPolygon>,
    pub lslices: Vec<ExPolygon>,
}

/// The support of an object at one height, `SupportLayer` in Layer.hpp.
#[derive(Clone, Debug, Default)]
pub struct SupportLayer {
    pub tree: Option<TreeSupport>,
    /// Its number among the layers of support. Layers that only the prime tower prints have none, `usize::MAX`.
    pub id: usize,
    pub islands: Vec<ExPolygon>,
    pub fills: ExtrusionEntityCollection,
    pub print_z: f64,
    pub height: f64,
    pub interface_id: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct CurledLine {
    pub line: Line,
    pub height: f32,
}

pub(super) fn surfaces(src: Vec<ExPolygon>, surface_type: SurfaceType) -> Vec<Surface> {
    src.into_iter().map(|expolygon| Surface { surface_type, expolygon, ..Default::default() }).collect()
}
pub(super) fn chain_islands(mut islands: Vec<ExPolygon>) -> Vec<ExPolygon> {
    let first: Vec<_> = islands.iter().map(|e| e.contour.points[0]).collect();
    chain_points(&first, None).into_iter().map(|i| std::mem::take(&mut islands[i])).collect()
}

impl LayerRegion {
    pub(super) fn set_slices(&mut self, src: Vec<ExPolygon>) {
        self.slices.surfaces = surfaces(src, SurfaceType::Internal);
    }
    pub(super) fn expolygons(&self) -> Vec<ExPolygon> {
        self.slices.surfaces.iter().map(|s| s.expolygon.clone()).collect()
    }
    pub(super) fn take_expolygons(&mut self) -> Vec<ExPolygon> {
        std::mem::take(&mut self.slices.surfaces).into_iter().map(|s| s.expolygon).collect()
    }
}

impl Layer {
    pub fn is_empty(&self) -> bool {
        self.regions.iter().all(|r| r.slices.surfaces.is_empty())
    }

    /// Unites the slices of all regions and sorts the islands into a short path.
    pub(super) fn make_slices(&mut self) {
        let islands = if let [region] = &self.regions[..] {
            region.expolygons()
        } else {
            let polygons: Vec<Polygon> = self
                .regions
                .iter()
                .flat_map(|r| &r.slices.surfaces)
                .flat_map(|s| s.expolygon.contours().cloned())
                .collect();
            union_safety_offset_ex(&polygons)
        };
        self.lslices = chain_islands(islands);
    }

    pub(super) fn backup_untyped_slices(&mut self) {
        for region in &mut self.regions {
            region.raw_slices = region.expolygons();
        }
    }

    /// The union of all regions that print anything, grown by `delta`.
    pub fn merged(&self, regions: &[PrintRegion], delta: f32) -> Vec<ExPolygon> {
        // Without growth, small gaps between the regions close all the same.
        let epsilon = orca_geometry::EPSILON as f32;
        let (grow, shrink) = if delta == 0. { (epsilon, Some(-epsilon)) } else { (delta, None) };
        let mut polygons = vec![];
        for (layer_region, region) in self.regions.iter().zip(regions) {
            let c = &region.config;
            if c.bottom_shell_layers > 0 || c.top_shell_layers > 0 || c.sparse_infill_density > 0. || c.wall_loops > 0 {
                polygons.extend(offset(&layer_region.slices.surfaces, grow, Join::MITER));
            }
        }
        let out = union_ex(&polygons);
        shrink.map_or_else(|| out.clone(), |d| offset_ex(&out, d, Join::MITER))
    }
}
