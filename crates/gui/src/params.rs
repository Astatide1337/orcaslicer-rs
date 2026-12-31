//! How `OG_CustomCtrl` places settings in the window of the printer and filament settings.
use eframe::egui::*;

/// `Line`s of `Tab.cpp` with several options: the label, its tooltip and the keys.
type Line = (&'static str, &'static str, &'static [&'static str]);
const LINES: &[Line] = &[
    (
        "Recommended nozzle temperature",
        "Recommended nozzle temperature range of this filament. 0 means not set",
        &["nozzle_temperature_range_low", "nozzle_temperature_range_high"],
    ),
    (
        "Chamber temperature",
        "Target chamber temperature, and the minimal chamber temperature at which printing should start",
        &["chamber_temperature", "chamber_minimal_temperature"],
    ),
    ("Nozzle", "Nozzle temperature when printing", &["nozzle_temperature_initial_layer", "nozzle_temperature"]),
    (
        "Cool Plate (SuperTack)",
        "Bed temperature when the Cool Plate SuperTack is installed. A value of 0 means the filament does not support printing on the Cool Plate SuperTack.",
        &["supertack_plate_temp_initial_layer", "supertack_plate_temp"],
    ),
    (
        "Cool Plate",
        "This is the bed temperature when the Cool Plate is installed. A value of 0 means the filament does not support printing on the Cool Plate.",
        &["cool_plate_temp_initial_layer", "cool_plate_temp"],
    ),
    (
        "Textured Cool Plate",
        "This is the bed temperature when the Textured Cool Plate is installed. A value of 0 means the filament does not support printing on the Textured Cool Plate.",
        &["textured_cool_plate_temp_initial_layer", "textured_cool_plate_temp"],
    ),
    (
        "Engineering Plate",
        "This is the bed temperature when the engineering plate is installed. A value of 0 means the filament does not support printing on the Engineering Plate.",
        &["eng_plate_temp_initial_layer", "eng_plate_temp"],
    ),
    (
        "Smooth PEI Plate / High Temp Plate",
        "This is the bed temperature when the Smooth PEI Plate/High Temperature Plate is installed. A value of 0 means the filament does not support printing on the Smooth PEI Plate/High Temp Plate.",
        &["hot_plate_temp_initial_layer", "hot_plate_temp"],
    ),
    (
        "Textured PEI Plate",
        "This is the bed temperature when the Textured PEI Plate is installed. A value of 0 means the filament does not support printing on the Textured PEI Plate.",
        &["textured_plate_temp_initial_layer", "textured_plate_temp"],
    ),
    (
        "Min fan speed threshold",
        "The part cooling fan will run at the minimum fan speed when the estimated layer time is longer than the threshold value. When the layer time is shorter than the threshold, the fan speed will be interpolated between the minimum and maximum fan speed according to layer printing time.",
        &["fan_min_speed", "fan_cooling_layer_time"],
    ),
    (
        "Max fan speed threshold",
        "The part cooling fan will run at maximum speed when the estimated layer time is shorter than the threshold value.",
        &["fan_max_speed", "slow_down_layer_time"],
    ),
    ("During print", "", &["activate_air_filtration_during_print", "during_print_exhaust_fan_speed"]),
    ("Complete print", "", &["activate_air_filtration_on_completion", "complete_print_exhaust_fan_speed"]),
    ("Fan speed-up time", "", &["fan_speedup_time", "fan_speedup_overhangs"]),
    ("Resonance Avoidance Speed", "", &["min_resonance_avoidance_speed", "max_resonance_avoidance_speed"]),
    (
        "Frequency",
        "The frequency of the anti-vibration signal will correspond to the natural frequency of the frame.",
        &["input_shaping_freq_x", "input_shaping_freq_y"],
    ),
    ("Damping", "Damping ratio for the input shaping filter.", &["input_shaping_damp_x", "input_shaping_damp_y"]),
];

pub fn line(key: &str) -> Option<&'static Line> {
    LINES.iter().find(|l| l.2.contains(&key))
}

/// The words before one field of a line.
pub fn sublabel(key: &str, label: &'static str) -> &'static str {
    match key {
        "chamber_temperature" => "Target",
        "chamber_minimal_temperature" => "Minimal",
        _ => label,
    }
}

/// Where one field of the window goes.
pub struct Place {
    pub row: Rect,
    /// The label of the row and its tooltip, with the first field of it.
    pub label: Option<(String, String)>,
    pub sub: Option<String>,
    /// Which field of a line.
    pub column: usize,
    /// The line starts with a box to tick that has no words before it.
    pub ticked: bool,
}
impl Place {
    pub const LABEL: f32 = 32.;
    pub const LABEL_WIDTH: f32 = 236.;
    fn shift(&self) -> f32 {
        self.column as f32 * 287. - if self.ticked && self.column > 0 { 210. } else { 0. }
    }
    pub fn sub_left(&self) -> f32 {
        self.row.left() + 274. + self.shift()
    }
    pub fn field_left(&self) -> f32 {
        let start = if self.sub.is_some() { 388. } else { 270. };
        self.row.left() + start + self.shift()
    }
}

/// The height of a box over the whole width (`Option::height` in `em`), for the options that have one.
pub fn box_height(key: &str) -> Option<f32> {
    match key {
        "file_start_gcode" => Some(96.),
        "printer_notes" | "filament_notes" => Some(300.),
        "thumbnails" | "bed_exclude_area" | "bed_exclude_volumes" => None,
        "adaptive_pressure_advance_model" => Some(180.),
        k if edits_gcode(k) => Some(180.),
        _ => None,
    }
}

/// Whether the box holds G-code, which has a button for the editor above it.
pub fn edits_gcode(key: &str) -> bool {
    key.ends_with("_gcode") && !matches!(key, "emit_machine_limits_to_gcode" | "disable_m73")
}

/// Single lines over the whole width.
pub fn wide(key: &str) -> bool {
    matches!(key, "thumbnails" | "bed_exclude_area" | "bed_exclude_volumes")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_key_of_a_line_is_on_the_pages() {
        for (_, _, keys) in LINES {
            for key in *keys {
                let found = ["Printer", "Filament"].iter().any(|tab| crate::settings::fields(tab).any(|f| f.2 == *key));
                assert!(found, "{key}");
            }
        }
    }
}

#[cfg(test)]
mod overrides {
    use orca_config::{DynamicConfig, Value};
    #[test]
    fn overrides_for_cutting_need_the_printer_to_allow_them() {
        let mut c = DynamicConfig::full_print_config();
        let keys = ["filament_long_retractions_when_cut", "filament_retraction_distances_when_cut"];
        let shown = |c: &DynamicConfig| keys.map(|k| crate::rules::filament(c, 0, false).visible(k));
        c.insert("filament_long_retractions_when_cut", Value::Bools(vec![true.into()]));
        c.insert("enable_long_retraction_when_cut", Value::Int(1));
        assert_eq!(shown(&c), [false, false]);
        c.insert("enable_long_retraction_when_cut", Value::Int(2));
        assert_eq!(shown(&c), [true, true]);
    }
}
