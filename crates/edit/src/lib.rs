//! Model editing operations for the 3D view.
mod cut;
pub use cut::*;

use orca_model::ModelVolume;
pub use orca_model::{PaintStroke, PaintTool};

#[derive(Clone, Copy, Debug)]
pub enum PaintChannel {
    Support,
    Seam,
    Colour,
    FuzzySkin,
}

pub fn paint(
    volume: &mut ModelVolume,
    channel: PaintChannel,
    stroke: PaintStroke,
    progress: impl FnMut(usize, usize) -> bool,
) -> Result<(), &'static str> {
    let paint = match channel {
        PaintChannel::Support => &mut volume.supported_facets,
        PaintChannel::Seam => &mut volume.seam_facets,
        PaintChannel::Colour => &mut volume.mmu_segmentation_facets,
        PaintChannel::FuzzySkin => &mut volume.fuzzy_skin_facets,
    };
    *paint = stroke.apply(&volume.mesh, paint, progress)?;
    Ok(())
}

mod simplify;
pub use simplify::*;

mod face;
pub use face::*;
mod layout;
pub use layout::*;

mod repair;
pub use repair::*;

/// Model.cpp operations that create replacements for a single object.
#[derive(Clone, Copy, Debug)]
pub enum ObjectEdit<'a> {
    SplitObjects { keep_paint: bool },
    SplitParts { volume: usize, keep_paint: bool },
    Merge,
    Convert { units: orca_model::ConversionType, selected: &'a [usize] },
    Repair { volume: usize },
}

pub fn edit_object(
    model: &orca_model::Model,
    index: usize,
    operation: ObjectEdit<'_>,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Vec<orca_model::ModelObject>, String> {
    let source = model.objects.get(index).ok_or("missing model object")?;
    if !progress(0, 1) {
        return Err("edit cancelled".into());
    }
    let result = match operation {
        ObjectEdit::SplitObjects { keep_paint } => source.split_with_paint(keep_paint).map_err(|e| e.to_string())?,
        ObjectEdit::Convert { units, selected } => {
            if selected.iter().any(|&i| i >= source.volumes.len()) {
                return Err("missing volume".into());
            }
            vec![source.convert_units(units, selected, index)]
        }
        ObjectEdit::SplitParts { volume, keep_paint } => {
            let mut obj = source.clone();
            obj.volumes.get(volume).ok_or("missing volume")?;
            obj.split_volume_with_paint(volume, keep_paint).map_err(|_| "complex convex hull merge required")?;
            vec![obj]
        }
        ObjectEdit::Merge => {
            let mut obj = source.clone();
            obj.merge();
            vec![obj]
        }
        ObjectEdit::Repair { volume } => {
            let mut obj = source.clone();
            let v = obj.volumes.get_mut(volume).ok_or("missing volume")?;
            let (mesh, stats) = repair_mesh(&v.mesh, &mut progress)?;
            if stats.modified {
                v.mesh = mesh.into();
                v.id = orca_model::ObjectId::allocate(14);
                v.loaded_stats = None;
                v.supported_facets = Default::default();
                v.seam_facets = Default::default();
                v.mmu_segmentation_facets = Default::default();
                v.fuzzy_skin_facets = Default::default();
                v.texture_displacement_facets = Default::default();
            }
            vec![obj]
        }
    };
    if !progress(1, 1) {
        return Err("edit cancelled".into());
    }
    Ok(result)
}

mod boolean;
pub use boolean::*;
pub mod bake;
pub mod emboss;
pub mod measure;
pub mod texture;
pub mod uv;
