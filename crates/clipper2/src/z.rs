//! Port of clipper2_z.hpp and clipper2_z.cpp.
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
