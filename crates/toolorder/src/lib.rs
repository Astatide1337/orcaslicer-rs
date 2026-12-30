//! Filament assignment and flush sequencing from OrcaSlicer v2.5.5.
pub mod flow;
mod order;
pub use order::*;
pub type FlushMatrix = Vec<Vec<f32>>;
mod color;
pub mod filament;
pub mod grouping;
pub use color::color_distance;
mod transport;
