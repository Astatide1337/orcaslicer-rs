//! Dynamic print configuration rules from PrintConfig.cpp.
use crate::{ConfigError, DynamicConfig, Value, enums::*, keys::*};
use std::collections::BTreeSet;

pub(crate) fn at<T>(v: &[T], i: usize) -> Option<&T> {
    v.get(i).or(v.first())
}
pub(crate) fn split_variants(s: &str) -> Vec<&str> {
    let mut v = vec![];
    for (i, x) in s.split(',').enumerate() {
        if i == 0 || !x.is_empty() {
            v.push(x)
        }
    }
    if s.ends_with(',') {
        v.push("")
    }
    v
}
impl DynamicConfig {
    pub fn bools(&self, key: &str) -> Option<&[u8]> {
        match &self.get(key)?.value {
            Value::Bools(v) => Some(v),
            _ => None,
        }
    }
    pub fn enums(&self, key: &str) -> Option<&[i32]> {
        match &self.get(key)?.value {
            Value::Enums(v) => Some(v),
            _ => None,
        }
    }
    pub fn min_object_distance(&self) -> f64 {
        if self.enumeration("printer_technology") == Some(PrinterTechnology::Sla) {
            return 6.;
        }
        match (self.float("extruder_clearance_radius"), self.enumeration::<PrintSequence>("print_sequence")) {
            (Some(r), Some(PrintSequence::ByObject)) if r > 6. => r,
            (Some(_), Some(_)) => 6.,
            _ => 0.,
        }
    }
    pub fn normalize_fdm_1(&mut self) {
        if let Some(id) = self.remove("extruder").and_then(|v| v.get_int().ok()).filter(|i| *i != 0) {
            for k in ["sparse_infill", "outer_wall", "inner_wall", "internal_solid", "top_surface", "bottom_surface"] {
                let key = format!("{k}_filament_id");
                if self.int(&key).unwrap_or(0) == 0 {
                    self.insert(&key, Value::Int(id));
                }
            }
        }
        if self.bool("spiral_mode") == Some(true) {
            for k in ["retract_when_changing_layer", "filament_retract_when_changing_layer"] {
                if let Some(Value::Bools(v)) = self.get_or_create(k).map(|o| &mut o.value) {
                    v.fill(0)
                }
            }
            self.insert("wall_loops", Value::Int(1));
            self.insert("alternate_extra_wall", Value::Bool(false));
            self.insert("top_shell_layers", Value::Int(0));
            self.insert("sparse_infill_density", Value::Percent(0.));
        }
        if self.float("resolution").is_some_and(|x| x < 0.001) {
            self.insert("resolution", Value::Float(0.001))
        }
    }
    pub fn normalize_fdm(&mut self, used: i32) {
        self.normalize_fdm_1();
        self.normalize_tower(None, used);
    }
    pub fn normalize_fdm_2(&mut self, objects: i32, used: i32) -> Vec<&'static str> {
        self.normalize_tower(Some(objects), used)
    }
    fn normalize_tower(&mut self, objects: Option<i32>, used: i32) -> Vec<&'static str> {
        let tower = "enable_prime_tower";
        let independent = "independent_support_layer_height";
        if used <= 0 || !self.has(tower) {
            return vec![];
        }
        self.get_or_create(independent);
        if self.bool(tower) != Some(true) {
            return vec![];
        }
        let mixed = objects.is_some() && self.bools("filament_is_mixed").is_some_and(|v| v.iter().any(|x| *x != 0));
        let wrapping = objects.is_some() && self.bool("enable_wrapping_detection") == Some(true);
        let by_object = self.enumeration("print_sequence") == Some(PrintSequence::ByObject);
        let key = if self.enumeration("timelapse_type") != Some(TimelapseType::Smooth)
            && !wrapping
            && ((used == 1 && !mixed) || (by_object && objects.is_none_or(|n| n > 1)))
        {
            tower
        } else if self.bool(independent) == Some(true) {
            independent
        } else {
            return vec![];
        };
        self.insert(key, Value::Bool(false));
        vec![key]
    }
    pub fn handle_legacy_sla(&mut self) {
        for k in ["relative_correction", "material_correction"] {
            for (axis, i) in [("x", 0), ("y", 0), ("z", 1)] {
                let key = format!("{k}_{axis}");
                if !self.has(&key)
                    && let Some(&x) = self.floats(k).and_then(|v| v.get(i))
                {
                    self.insert(&key, Value::Float(x))
                }
            }
        }
    }
    pub fn get_parameter_size(&self, key: &str, n: usize) -> usize {
        let len = |k| self.strings(k).map_or(1, <[String]>::len);
        if PRINTER_OPTIONS_WITH_VARIANT_1.contains(&key) {
            len("printer_extruder_variant")
        } else if PRINTER_OPTIONS_WITH_VARIANT_2.contains(&key) {
            2 * len("printer_extruder_variant")
        } else if FILAMENT_OPTIONS_WITH_VARIANT.contains(&key) {
            len("filament_extruder_variant")
        } else if PRINT_OPTIONS_WITH_VARIANT.contains(&key) {
            len("print_extruder_variant")
        } else {
            n
        }
    }
    pub(crate) fn resize_option(&mut self, k: &str, n: usize) -> Result<(), ConfigError> {
        let default = self.def().get(k).map(|d| d.default_option());
        if let Some(o) = self.get_mut(k).filter(|o| o.is_vector()) {
            o.resize(n, default.as_ref())?
        }
        Ok(())
    }
    pub fn set_num_extruders(&mut self, n: usize) -> Result<(), ConfigError> {
        let mut list = self.strings("extruder_variant_list").unwrap_or_default().to_vec();
        list.resize(n, list.first().cloned().unwrap_or_else(|| "Direct Drive Standard".into()));
        let mut ids = vec![];
        let mut variants = vec![];
        for (i, s) in list.iter().enumerate() {
            for v in split_variants(s) {
                ids.push(i as i32 + 1);
                variants.push(v.into())
            }
        }
        self.insert("extruder_variant_list", Value::Strings(list));
        self.insert("printer_extruder_id", Value::Ints(ids));
        self.insert("printer_extruder_variant", Value::Strings(variants));
        for &k in PRINTER_OPTIONS_WITH_VARIANT_2.iter().chain(EXTRUDER_OPTION_KEYS) {
            if k != "default_filament_profile" {
                self.resize_option(k, self.get_parameter_size(k, n))?
            }
        }
        Ok(())
    }
    /// PrintConfigDef never calls init_filament_option_keys in v2.5.5,
    /// so set_num_filaments iterates an empty list, even for full profiles.
    pub fn set_num_filaments(&mut self, _n: usize) {}
    /// (internal type, displayed type)
    pub fn get_filament_type(&self, i: usize) -> (&str, &str) {
        let string = |k| self.strings(k).and_then(|v| at(v, i)).map(String::as_str);
        let Some(t) = string("filament_type") else { return ("", "") };
        if self.bools("filament_is_support").and_then(|v| at(v, i)).is_some_and(|x| *x != 0) {
            match string("filament_id") {
                Some("GFS00") => return ("PLA-S", "Sup.PLA"),
                Some("GFS01") => return ("PA-S", "Sup.PA"),
                _ => match t {
                    "PLA" => return ("PLA-S", "Sup.PLA"),
                    "PA" => return ("PA-S", "Sup.PA"),
                    _ => (),
                },
            }
        }
        (t, t)
    }
    pub fn is_using_different_extruders(&self) -> bool {
        let n = self.floats("nozzle_diameter").unwrap_or_default().len();
        match (self.enums("extruder_type"), self.enums("nozzle_volume_type")) {
            (Some(a), Some(b)) => [a, b].iter().any(|v| v.iter().take(n).any(|x| Some(x) != v.first())),
            _ => false,
        }
    }
    pub fn has_multi_variant_filament(&self) -> bool {
        self.strings("filament_extruder_variant")
            .zip(self.floats("filament_diameter"))
            .is_some_and(|(v, d)| v.len() > d.len())
    }
    pub fn support_different_extruders(&self) -> (bool, usize) {
        let n = self.floats("nozzle_diameter").unwrap_or_default().len();
        let variants = self
            .strings("extruder_variant_list")
            .unwrap_or_default()
            .iter()
            .take(n)
            .flat_map(|s| split_variants(s))
            .collect::<BTreeSet<_>>();
        (variants.len() > 1, n)
    }
    pub fn has_skirt(&self) -> bool {
        self.int("skirt_height").unwrap_or(0) > 0 && self.int("skirt_loops").unwrap_or(0) > 0
            || self.int("draft_shield").unwrap_or(0) != 0
    }
    pub fn get_real_skirt_dist(&self) -> f32 {
        if !self.has_skirt() {
            return 0.;
        }
        let loops = match self.int("skirt_loops").unwrap_or(0) {
            0 => 1,
            n => n,
        };
        let nozzle =
            self.floats("nozzle_diameter").unwrap_or_default().iter().copied().reduce(f64::max).unwrap_or(0.4) as f32;
        let width = ["initial_layer_line_width", "line_width"]
            .iter()
            .filter_map(|k| self.width(k, nozzle.into()).map(|v| v as f32))
            .find(|x| *x > 0.)
            .unwrap_or(nozzle);
        self.float("skirt_distance").unwrap_or(0.) as f32 + loops as f32 * width
    }
    pub(crate) fn width(&self, k: &str, nozzle: f64) -> Option<f64> {
        match self.get(k)?.value {
            Value::FloatOrPercent(x) => Some(x.abs_value(nozzle)),
            Value::Float(x) => Some(x),
            _ => None,
        }
    }
    pub fn is_xl_printer(&self) -> bool {
        self.string("printer_notes").is_some_and(xl_notes)
    }
}

fn xl_notes(s: &str) -> bool {
    s.contains("PRINTER_VENDOR_PRUSA3D") && s.contains("PRINTER_MODEL_XL")
}

impl crate::static_config::PrintConfig {
    pub fn is_xl_printer(&self) -> bool {
        xl_notes(&self.printer_notes)
    }
}
