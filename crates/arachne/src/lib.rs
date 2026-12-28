//! Variable-width walls from libslic3r/Arachne.
mod beading;
pub use beading::{Beading, Strategy};
mod extrusion;
pub use extrusion::{ExtrusionLine, Junction, stitch};
pub mod graph;
