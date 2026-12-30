//! Headless calibration projects from Plater.cpp and libslic3r/calib.hpp.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    PressureLine,
    PressurePattern,
    PressureTower,
    Temperature,
    VolumetricSpeed,
    Vfa,
    Retraction,
    Frequency,
    Damping,
    Cornering,
}

#[derive(Debug, Clone)]
pub struct Params {
    pub start: f64,
    pub end: f64,
    pub step: f64,
    pub frequency_x: [f64; 2],
    pub frequency_y: [f64; 2],
    pub shaper_type: String,
    pub extruder: usize,
    pub test_model: usize,
    pub print_numbers: bool,
    pub speeds: Vec<f64>,
    pub accelerations: Vec<f64>,
    pub vfa_layer_height: f64,
    pub nozzle_based_resize: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            start: 0.,
            end: 1.,
            step: 0.1,
            frequency_x: [0., 1.],
            frequency_y: [0., 1.],
            shaper_type: String::new(),
            extruder: 0,
            test_model: 0,
            print_numbers: false,
            speeds: vec![],
            accelerations: vec![],
            vfa_layer_height: 0.,
            nozzle_based_resize: true,
        }
    }
}

mod belt;
pub mod dialog;
pub mod drawing;
pub mod flow;
mod model;
mod pattern;
pub use pattern::{refresh_pressure_pattern, refresh_pressure_pattern_on_plate};
mod setup;
pub use setup::*;

pub struct Project {
    pub model: orca_model::Model,
    /// Plate of each PA pattern handle, in object order. Other tests use plate zero.
    pub object_plates: Vec<usize>,
    /// Merged printer, process and filament presets after Plater's edits.
    pub settings: orca_config::DynamicConfig,
    /// Flow projects use ordinary slicing, with no per-layer calibration.
    pub mode: Option<Mode>,
    pub params: Params,
}

type Result<T> = std::result::Result<T, String>;
