//! G-code generation.
mod extruder;
pub mod kinematics;
pub use extruder::Extruders;

const EPSILON: f64 = 1e-4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GCodeError(pub String);
impl std::fmt::Display for GCodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for GCodeError {}

const SCALE: [u64; 10] = [1, 10, 100, 1000, 10000, 100000, 1000000, 10000000, 100000000, 1000000000];

/// GCodeWriter.hpp multiplies by the rounded reciprocal.
pub fn quantize(v: f64, digits: usize) -> f64 {
    let scale = SCALE[digits] as f64;
    (v * scale).round() * (1. / scale)
}

/// GCodeWriter.cpp, GCodeFormatter::emit_axis. Sub-unit words omit the leading zero.
pub fn emit_axis(out: &mut String, axis: char, v: f64, digits: usize) {
    use std::fmt::Write;
    let scale = SCALE[digits];
    let n = (v * scale as f64).round() as i64;
    out.push(' ');
    out.push(axis);
    if n < 0 {
        out.push('-')
    }
    let n = n.unsigned_abs();
    if n == 0 || n >= scale {
        write!(out, "{}", n / scale).unwrap();
    }
    let frac = n % scale;
    if frac != 0 {
        write!(out, ".{frac:0digits$}").unwrap();
        while out.ends_with('0') {
            out.pop();
        }
    }
}
mod writer;
pub use writer::{GCodeWriter, LiftType};
mod reader;
pub use reader::{AXES, Axis, GCodeLine, GCodeReader};
mod spiral;
pub use spiral::SpiralVase;
mod interpolation;
pub use interpolation::{AdaptivePAInterpolator, PchipInterpolator, SmallAreaInfillFlowCompensator};
mod adaptive;
pub use adaptive::AdaptivePAProcessor;
mod fan;
pub use fan::FanMover;
mod pressure;
pub use pressure::PressureEqualizer;
mod cooling;
pub use cooling::{CoolingBuffer, arc_length};
pub mod conflict;
pub mod elegoo;
pub mod extents;
pub mod post;
pub mod processor;
pub mod statistics;
pub mod thumbnail;
pub mod timelapse;
