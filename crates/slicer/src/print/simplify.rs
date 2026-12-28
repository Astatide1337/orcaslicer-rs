//! The infill and the last changes to the toolpaths of an object, from PrintObject.cpp and LayerRegion.cpp.
use super::{InfillData, Layer, PrintObject, PrintSettings, Result};
use orca_config::enums::ArcFittingMode;
use orca_geometry::{Join, SPARSE_INFILL_RESOLUTION, SUPPORT_RESOLUTION, diff_ex, offset_ex, offset2_ex};
use orca_toolpath::{ExtrusionEntity, ExtrusionEntityCollection, ExtrusionPath, ExtrusionRole};
use rayon::prelude::*;

/// The part of the line width that may hang over without a lift.
const MIN_OVERHANG_FOR_LIFT: f32 = 0.3;

/// `arcs` is the resolution of fitted arcs. Without it, that depends on the role.
fn simplify_path(path: &mut ExtrusionPath, print: &PrintSettings, arcs: Option<f64>) {
    let config = &print.config;
    let resolution = print.scale.scale(config.resolution);
    let sparse = path.role == ExtrusionRole::InternalInfill;
    let fit = match config.enable_arc_fitting {
        ArcFittingMode::Disabled => false,
        ArcFittingMode::Enabled => true,
        ArcFittingMode::SparseInfill => sparse && arcs.is_none(),
    };
    if fit && !config.spiral_mode {
        let own = sparse.then_some(SPARSE_INFILL_RESOLUTION);
        let resolution = arcs.or(own).map_or(resolution, |r| print.scale.scale(r));
        path.simplify_by_fitting_arc(resolution, |line, tolerance| {
            line.simplify_by_fitting_arc(tolerance, print.scale)
        });
    } else {
        path.simplify(resolution);
    }
}
fn simplify_collection(collection: &mut ExtrusionEntityCollection, print: &PrintSettings, arcs: Option<f64>) {
    for entity in &mut collection.entities {
        match entity {
            ExtrusionEntity::Path(path) => simplify_path(path, print, arcs),
            ExtrusionEntity::MultiPath { paths, .. } => paths.iter_mut().for_each(|p| simplify_path(p, print, arcs)),
            ExtrusionEntity::Loop(l) => l.paths.iter_mut().for_each(|p| simplify_path(p, print, arcs)),
            ExtrusionEntity::Collection(c) => simplify_collection(c, print, arcs),
        }
    }
}

impl PrintObject {
    /// Decides what fills each part of each layer, from the shells to the sparse infill.
    pub fn prepare_infill(&mut self, print: &PrintSettings) -> Result<InfillData> {
        self.detect_surfaces_type(print)?;
        self.prepare_fill_surfaces(print);
        self.discover_vertical_shells(print)?;
        self.discover_horizontal_shells(print)?;
        self.process_external_surfaces(print)?;
        self.separate_bodies();
        let data = self.bridge_over_infill(print)?;
        self.combine_infill(print)?;
        Ok(data)
    }

    pub fn infill(&mut self, print: &PrintSettings, data: &InfillData) -> Result<()> {
        let fills = self.for_layers(|layer| layer.make_fills(self, print, data))?;
        for (region, fills) in self.layers.iter_mut().flat_map(|l| &mut l.regions).zip(fills.into_iter().flatten()) {
            region.fills = fills;
        }
        Ok(())
    }

    pub fn ironing(&mut self, print: &PrintSettings) -> Result<()> {
        let ironing = self.for_layers(|layer| layer.make_ironing(self, print))?;
        for (region, new) in self.layers.iter_mut().flat_map(|l| &mut l.regions).zip(ironing.into_iter().flatten()) {
            region.fills.entities.extend(new.entities);
        }
        Ok(())
    }
    fn for_layers<T: Send>(&self, f: impl Fn(&Layer) -> Result<T> + Send + Sync) -> Result<Vec<T>> {
        self.layers.par_iter().map(f).collect()
    }

    /// Drops points that the resolution of the print does not need, and replaces curves by arcs.
    pub fn simplify_extrusions(&mut self, print: &PrintSettings) {
        self.layers.par_iter_mut().flat_map(|l| &mut l.regions).for_each(|region| {
            simplify_collection(&mut region.perimeters, print, None);
            simplify_collection(&mut region.fills, print, None);
        });
        let supports = self.support_layers.par_iter_mut();
        supports.for_each(|layer| simplify_collection(&mut layer.fills, print, Some(SUPPORT_RESOLUTION)));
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
