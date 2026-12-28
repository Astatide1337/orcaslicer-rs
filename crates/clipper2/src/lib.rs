//! OrcaSlicer Clipper2 2.0.1. The same sources compile with Z in [`z`].
pub use orca_clipper2_z as z;
pub mod core;
pub mod libstdcxx_sort;
pub use core::*;
mod engine;
pub use engine::{ClipType, PathType};
#[cfg(using_z)]
pub use engine::{ZCallback64, ZCallbackD};
mod engine_fns;
pub use engine_fns::path2_contains_path1;
pub mod engine_public;
pub use engine_public::*;
pub mod clipper;
pub use clipper::*;
pub mod offset;
pub use offset::*;
pub mod rectclip;
pub use rectclip::*;
pub mod minkowski;
pub use minkowski::*;
pub mod triangulation;
pub use triangulation::*;
