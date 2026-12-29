//! Scaled geometry, paths, transformations and spatial queries.
mod tessellate;
pub use tessellate::*;
mod calipers;
pub use calipers::*;
mod circle_fit;
pub use circle_fit::*;
mod arc;
pub use arc::*;
mod bounds;
mod chain;
mod clip;
mod clip_z;
pub use clip_z::*;
mod decomposition;
mod geometry;
mod grid;
#[doc(hidden)]
pub mod libstdcxx_sort;
mod line;
mod medial_axis;
pub use medial_axis::medial_axis;
mod expolygon_index;
mod path;
mod point;
mod polygon;
pub use expolygon_index::{ExPolygonIndices, ExPolygonPoint};
mod region_expansion;
mod spatial;
mod surface;

pub use bounds::*;
pub use chain::*;
pub use clip::*;
pub use decomposition::*;
pub use geometry::*;
pub use grid::*;
pub use line::*;
pub use path::*;
pub use point::*;
pub use polygon::*;
pub use region_expansion::*;
pub use spatial::*;
pub use surface::*;

// libslic3r.h and Point.hpp. Keep the per-printer scale explicit.
pub type Coord = i64;
pub const EPSILON: f64 = 1e-4;
pub const SCALING_FACTOR_INTERNAL: f64 = 1e-6;
pub const SCALING_FACTOR_INTERNAL_LARGE_PRINTER: f64 = 1e-5;
pub const LARGE_BED_THRESHOLD: f64 = 2147.;
pub const RESOLUTION: f64 = 0.0125;
pub const SUPPORT_RESOLUTION: f64 = 0.0375;
pub const SPARSE_INFILL_RESOLUTION: f64 = 0.04;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Standard,
    Large,
}
impl Scale {
    pub fn factor(self) -> f64 {
        match self {
            Self::Standard => SCALING_FACTOR_INTERNAL,
            Self::Large => SCALING_FACTOR_INTERNAL_LARGE_PRINTER,
        }
    }
    pub fn scale(self, x: f64) -> f64 {
        x / self.factor()
    }
    pub fn scaled(self, x: f64) -> Coord {
        self.scale(x) as Coord
    }
    pub fn scaled_f32(self, x: f32) -> Coord {
        (x / self.factor() as f32) as Coord
    }
    pub fn unscaled(self, x: Coord) -> f64 {
        x as f64 * self.factor()
    }
    pub fn unscaled_f32(self, x: Coord) -> f32 {
        x as f32 * self.factor() as f32
    }
    pub fn scaled_epsilon(self) -> f64 {
        self.scale(EPSILON)
    }
}
pub fn fast_round_up(x: f64) -> Coord {
    if x == 0.49999999999999994 { 0 } else { (x + 0.5).floor() as Coord }
}
pub fn align_to_grid(x: Coord, spacing: Coord, base: Coord) -> Coord {
    base + (x - base).div_euclid(spacing) * spacing
}
pub fn is_zero(x: f64) -> bool {
    x.abs() < 1e-6
}
pub fn is_approx(a: f64, b: f64, precision: f64) -> bool {
    (a - b).abs() < precision
}
pub mod triangulation;
