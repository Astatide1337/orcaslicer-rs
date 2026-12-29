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
