//! The last changes to the toolpaths of an object, from LayerRegion.cpp and PrintObject.cpp.
use super::{PrintObject, PrintSettings};
use orca_config::enums::ArcFittingMode;
use orca_geometry::{Join, SPARSE_INFILL_RESOLUTION, diff_ex, offset_ex, offset2_ex};
use orca_toolpath::{ExtrusionEntity, ExtrusionEntityCollection, ExtrusionPath, ExtrusionRole};
use rayon::prelude::*;

/// The part of the line width that may hang over without a lift.
const MIN_OVERHANG_FOR_LIFT: f32 = 0.3;

fn simplify_path(path: &mut ExtrusionPath, print: &PrintSettings) {
    let config = &print.config;
    let resolution = print.scale.scale(config.resolution);
    let sparse = path.role == ExtrusionRole::InternalInfill;
    let arcs = match config.enable_arc_fitting {
        ArcFittingMode::Disabled => false,
        ArcFittingMode::Enabled => true,
        ArcFittingMode::SparseInfill => sparse,
    };
    if arcs && !config.spiral_mode {
        let resolution = if sparse { print.scale.scale(SPARSE_INFILL_RESOLUTION) } else { resolution };
        path.simplify_by_fitting_arc(resolution, |line, tolerance| {
            line.simplify_by_fitting_arc(tolerance, print.scale)
        });
    } else {
        path.simplify(resolution);
    }
}
fn simplify_collection(collection: &mut ExtrusionEntityCollection, print: &PrintSettings) {
    for entity in &mut collection.entities {
        match entity {
            ExtrusionEntity::Path(path) => simplify_path(path, print),
            ExtrusionEntity::MultiPath { paths, .. } => paths.iter_mut().for_each(|p| simplify_path(p, print)),
            ExtrusionEntity::Loop(l) => l.paths.iter_mut().for_each(|p| simplify_path(p, print)),
            ExtrusionEntity::Collection(c) => simplify_collection(c, print),
        }
    }
}

impl PrintObject {
    /// Drops points that the resolution of the print does not need, and replaces curves by arcs.
    pub fn simplify_extrusions(&mut self, print: &PrintSettings) {
        self.layers.par_iter_mut().flat_map(|l| &mut l.regions).for_each(|region| {
            simplify_collection(&mut region.perimeters, print);
            simplify_collection(&mut region.fills, print);
        });
    }

    pub fn detect_overhangs_for_lift(&mut self, print: &PrintSettings) {
        let line_width = self.config.line_width.abs_value(print.config.nozzle_diameter[0]);
        let overlap = print.scale.scale(f64::from((line_width * f64::from(MIN_OVERHANG_FOR_LIFT)) as f32)) as f32;
        let open = (f64::from(0.1f32) * print.scale.scale(line_width)) as f32;
        let layers = &self.layers;
        let first = self.slicing.raft_layers() + 1;
        let overhangs: Vec<_> = (first..layers.len())
            .into_par_iter()
            .map(|i| {
                let below = offset_ex(&layers[i - 1].lslices, overlap, Join::MITER);
                offset2_ex(&diff_ex(&layers[i].lslices, &below), -open, open, Join::MITER)
            })
            .collect();
        self.layers.iter_mut().for_each(|l| l.overhangs_for_lift.clear());
        for (layer, overhangs) in self.layers.iter_mut().skip(first).zip(overhangs) {
            layer.overhangs_for_lift = overhangs;
        }
    }
}
