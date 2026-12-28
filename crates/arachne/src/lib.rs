//! Variable-width walls from libslic3r/Arachne.
mod beading;
pub use beading::{Beading, Strategy};
mod extrusion;
pub use extrusion::{ExtrusionLine, ExtrusionSource, Junction, extrusion_paths_append, stitch};
pub mod graph;
mod outline;
mod walls;
pub use walls::{WallParams, WallToolPaths};
