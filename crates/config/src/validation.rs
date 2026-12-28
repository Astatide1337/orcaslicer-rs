//! FullPrintConfig validation, in PrintConfig.cpp insertion order (first error wins).
use crate::{
    DynamicConfig, Value,
    bed::is_valid_bed_exclude_volumes_string,
    cxx::ostream_f64,
    enums::{BedExcludeVolumeMode as Mode, PrinterTechnology},
    static_config::{FullPrintConfig, StaticConfig},
};
use std::collections::BTreeMap;
impl DynamicConfig {
    /// DynamicPrintConfig(const StaticPrintConfig&).
    pub fn from_static<T: StaticConfig>(source: &T) -> Self {
        let mut result = Self::default();
        for key in T::keys() {
            if let Some(value) = source.option(key) {
                result.insert(key, value);
            }
        }
        result
    }
    pub fn full_print_config() -> Self {
        let mut config = Self::default();
        for key in FullPrintConfig::keys() {
            config.get_or_create(key);
        }
        config
    }
    pub fn new_from_defaults_keys(keys: &[&str]) -> Self {
        let mut config = Self::default();
        let available = FullPrintConfig::keys();
        for &k in keys {
            if available.binary_search(&k).is_ok() {
                config.get_or_create(k);
            }
        }
        config
    }
    pub fn validate(&self, under_cli: bool) -> BTreeMap<String, String> {
        if self.enumeration::<PrinterTechnology>("printer_technology").is_some_and(|v| v != PrinterTechnology::Fff) {
            return BTreeMap::new();
        }
        let mut full = Self::full_print_config();
        for (k, v) in self.iter() {
            if full.has(k) {
                full.insert(k, v.clone())
            }
        }
        full.validate_full(under_cli)
    }
    fn validate_full(&self, cli: bool) -> BTreeMap<String, String> {
        let mut errors = BTreeMap::new();
        let mut add = |k: &str, msg: String| {
            errors.entry(k.to_string()).or_insert(msg);
        };
        let float = |k| self.float(k).unwrap_or_default();
        let int = |k| self.int(k).unwrap_or_default();
        let floats = |k| self.floats(k).unwrap_or_default();
        let serialized = |k| self.get(k).and_then(|o| o.serialize().ok()).unwrap_or_default();
        for k in [
            "layer_height",
            "initial_layer_print_height",
            "bridge_flow",
            "internal_bridge_flow",
            "extruder_clearance_radius",
            "extruder_clearance_height_to_rod",
            "extruder_clearance_height_to_lid",
            "nozzle_height",
        ] {
            if float(k) <= 0. {
                add(k, format!("invalid value {:.6}", float(k)))
            }
        }
        for k in ["filament_diameter", "nozzle_diameter", "filament_flow_ratio"] {
            if floats(k).iter().any(|&v| match k {
                "filament_diameter" => v < 1.,
                "nozzle_diameter" => v < 0.005,
                _ => v <= 0.,
            }) {
                add(k, format!("invalid value {}", serialized(k)))
            }
        }
        let mode = self.enumeration("bed_exclude_volume_mode").unwrap_or(Mode::Shared);
        let valid = |s: &str| is_valid_bed_exclude_volumes_string(s, float("printable_height"));
        if mode != Mode::PerExtruder && !valid(self.string("bed_exclude_volumes").unwrap_or_default()) {
            add("bed_exclude_volumes", "Invalid collision volume definition.".into())
        }
        if self.has_bed_exclude_volumes() {
            if mode == Mode::ToolheadOffset && self.points("extruder_offset").len() < floats("nozzle_diameter").len() {
                add(
                    "extruder_offset",
                    "A nozzle offset is required for every extruder when toolhead-relative collision volumes are enabled.".into(),
                )
            }
            if mode == Mode::PerExtruder
                && self.strings("extruder_bed_exclude_volumes").unwrap_or_default().iter().any(|s| !valid(s))
            {
                add("extruder_bed_exclude_volumes", "Invalid per-extruder collision volume definition.".into())
            }
        }
        for k in ["wall_loops", "top_shell_layers", "bottom_shell_layers", "skirt_height"] {
            if int(k) < 0 {
                add(k, format!("invalid value {}", int(k)))
            }
        }
        if self.bool("use_firmware_retraction") == Some(true) {
            if !matches!(int("gcode_flavor"), 0..=5 | 10 | 11) {
                add(
                    "use_firmware_retraction",
                    "--use-firmware-retraction is only supported by Klipper, Marlin, Smoothie, RepRapFirmware, Repetier and Machinekit firmware".into(),
                )
            }
            if self.bools("wipe").unwrap_or_default().iter().any(|v| *v != 0) {
                add("use_firmware_retraction", "--use-firmware-retraction is not compatible with --wipe".into())
            }
        }
        for k in [
            "gcode_flavor",
            "sparse_infill_pattern",
            "top_surface_pattern",
            "bottom_surface_pattern",
            "internal_solid_infill_pattern",
        ] {
            let s = serialized(k);
            if self.def().get(k).is_some_and(|d| !d.enum_values.contains(&s.as_str())) {
                add(k, format!("invalid value {s}"))
            }
        }
        if cli && self.bool("spiral_mode") == Some(true) {
            let msg = "Invalid value when spiral vase mode is enabled: ";
            for k in ["wall_loops", "top_shell_layers", "enforce_support_layers"] {
                let invalid = if k == "wall_loops" { int(k) != 1 } else { int(k) > 0 };
                if invalid {
                    add(k, format!("{msg}{}", int(k)))
                }
            }
            if let Some(Value::Percent(x)) = self.get("sparse_infill_density").map(|o| &o.value)
                && *x > 0.
            {
                add("sparse_infill_density", format!("{msg}{x:.6}"))
            }
            if self.bool("enable_support") == Some(true) {
                add("enable_support", format!("{msg}1"))
            }
        }
        let nozzles = floats("nozzle_diameter");
        let max = nozzles.iter().copied().fold(0., f64::max);
        let min = nozzles.iter().copied().fold(f64::MAX, f64::min);
        for key in [
            "outer_wall_line_width",
            "inner_wall_line_width",
            "sparse_infill_line_width",
            "internal_solid_infill_line_width",
            "bridge_line_width",
            "top_surface_line_width",
            "support_line_width",
            "initial_layer_line_width",
            "skin_infill_line_width",
            "skeleton_infill_line_width",
        ] {
            let w = self.width(key, max).unwrap_or_default();
            if key == "bridge_line_width" {
                if w > min {
                    add(key, format!("Bridge line width must not exceed nozzle diameter: {w:.6}"))
                }
            } else if w > 5. * max {
                add(key, format!("too large line width {w:.6}"))
            }
        }
        for (k, v) in self.iter() {
            let Some(d) = self.def().get(k) else { continue };
            let invalid = |x: f64| !d.is_value_valid(x);
            if match &v.value {
                Value::Float(x) | Value::Percent(x) => invalid(*x),
                Value::FloatOrPercent(x) => invalid(x.value),
                Value::Floats(v) | Value::Percents(v) => v.iter().copied().any(invalid),
                Value::Int(x) => invalid(*x as f64),
                Value::Ints(v) => v.iter().any(|x| invalid(*x as f64)),
                _ => false,
            } {
                add(
                    k,
                    format!(
                        "{} not in range [{}, {}]",
                        serialized(k),
                        ostream_f64(d.min.into()),
                        ostream_f64(d.max.into())
                    ),
                )
            }
        }
        for (k, v) in self.validate_mixed_filament_params() {
            add(&k, v)
        }
        errors
    }
}
impl FullPrintConfig {
    pub fn validate(&self, cli: bool) -> BTreeMap<String, String> {
        DynamicConfig::from_static(self).validate_full(cli)
    }
}
