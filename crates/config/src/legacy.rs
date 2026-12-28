//! Renamed, converted and dropped options of older files
//! (`PrintConfigDef::handle_legacy`).

use crate::cxx::getline_split;
use crate::defs::PRINT_CONFIG;
use crate::keys::OBSOLETE_KEYS;

/// Options that moved without a change of value.
const RENAMED: &[(&str, &str)] = &[
    ("enable_wipe_tower", "enable_prime_tower"),
    ("wipe_tower_width", "prime_tower_width"),
    ("wiping_volume", "prime_volume"),
    ("wipe_tower_brim_width", "prime_tower_brim_width"),
    ("tool_change_gcode", "change_filament_gcode"),
    ("bridge_fan_speed", "overhang_fan_speed"),
    ("tpms_adaptive", "adaptive_infill_mode"),
    ("tpms_interior_density", "adaptive_infill_interior_density"),
    ("tpms_adaptive_gradient", "adaptive_infill_gradient"),
    ("wipe_tower_extruder", "wipe_tower_filament"),
    ("support_material_extruder", "support_filament"),
    ("support_material_interface_extruder", "support_interface_filament"),
    ("support_material_angle", "support_angle"),
    ("support_material_enforce_layers", "enforce_support_layers"),
    ("inherits_cummulative", "inherits_group"),
    ("compatible_printers_condition_cummulative", "compatible_machine_expression_group"),
    ("compatible_prints_condition_cummulative", "compatible_process_expression_group"),
    ("cooling", "slow_down_for_layer_cooling"),
    ("timelapse_no_toolhead", "timelapse_type"),
    ("sparse_infill_anchor", "infill_anchor"),
    ("sparse_infill_anchor_max", "infill_anchor_max"),
    ("chamber_temperatures", "chamber_temperature"),
    ("thumbnail_size", "thumbnails"),
    ("initial_layer_flow_ratio", "bottom_solid_infill_flow_ratio"),
    ("ironing_direction", "ironing_angle"),
    ("counterbole_hole_bridging", "counterbore_hole_bridging"),
    ("prime_tower_extra_rib_length", "wipe_tower_extra_rib_length"),
    ("prime_tower_rib_width", "wipe_tower_rib_width"),
    ("prime_tower_fillet_wall", "wipe_tower_fillet_wall"),
    ("extruder_clearance_max_radius", "extruder_clearance_radius"),
    ("machine_switch_extruder_time", "machine_tool_change_time"),
    ("is_ixex", "is_imex"),
];

/// Filament selectors whose old default "1" now is "0", inherit from the object.
const FILAMENT_SELECTORS: &[(&str, &str)] = &[
    ("infill_extruder", "sparse_infill_filament_id"),
    ("sparse_infill_filament", "sparse_infill_filament_id"),
    ("solid_infill_extruder", "internal_solid_filament_id"),
    ("solid_infill_filament", "internal_solid_filament_id"),
    ("top_solid_infill_filament", "top_surface_filament_id"),
    ("bottom_solid_infill_filament", "bottom_surface_filament_id"),
    ("perimeter_extruder", "outer_wall_filament_id"),
    ("wall_filament", "outer_wall_filament_id"),
    ("wall_filament_id", "outer_wall_filament_id"),
    ("inner_wall_filament", "inner_wall_filament_id"),
    ("outer_wall_filament", "outer_wall_filament_id"),
];

/// Options whose former percentage values cannot be converted.
const NO_LONGER_PERCENT: &[&str] = &[
    "initial_layer_print_height",
    "initial_layer_speed",
    "internal_solid_infill_speed",
    "top_surface_speed",
    "support_interface_speed",
    "outer_wall_speed",
    "support_object_xy_distance",
];

fn lookup(table: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(old, _)| *old == key).map(|(_, new)| *new)
}

/// Converts an option of an older version. `None` means that the option is
/// unknown or obsolete and has to be ignored.
pub fn handle_legacy(key: &str, value: &str) -> Option<(String, String)> {
    let (key, value) = convert(key, value);
    if OBSOLETE_KEYS.binary_search(&key.as_str()).is_ok() || !PRINT_CONFIG.has(&key) {
        None
    } else {
        Some((key, value))
    }
}

fn convert(key: &str, value: &str) -> (String, String) {
    let new_key = |k: &str| (k.to_string(), value.to_string());
    let new_value = |v: &str| (key.to_string(), v.to_string());
    let is = |v: &str| value.eq_ignore_ascii_case(v);
    if let Some(k) = lookup(FILAMENT_SELECTORS, key) {
        return (k.into(), if value == "1" { "0" } else { value }.into());
    }
    if let Some(k) = lookup(RENAMED, key) {
        return new_key(k);
    }
    if NO_LONGER_PERCENT.contains(&key) && value.contains('%') {
        return new_key("");
    }
    if let Some(rest) = key.strip_prefix("ixex_") {
        return new_key(&match rest {
            "carriage_width_x" => "imex_nozzle_clearance_x".into(),
            "carriage_width_y" => "imex_nozzle_clearance_y".into(),
            _ => format!("imex_{rest}"),
        });
    }
    match (key, value) {
        ("curr_bed_type", "SuperTack Plate") => new_value("Supertack Plate"),
        // "2" was Traditional and "0" None; now "0" is Traditional.
        ("timelapse_type", "2") => new_value("0"),
        ("support_type", "normal") => new_value("normal(manual)"),
        ("support_type", "tree") => new_value("tree(manual)"),
        ("support_type", "hybrid(auto)") => new_value("tree(auto)"),
        ("support_base_pattern", "none") => new_value("hollow"),
        ("tree_support_wall_count", "-1") => new_value("0"),
        ("different_settings_to_system", _) => new_value(&rename_listed_keys(value)),
        ("overhang_fan_threshold", "5%") => new_value("10%"),
        ("wall_infill_order", _) => (
            "wall_sequence".into(),
            match value {
                "inner wall/outer wall/infill" | "infill/inner wall/outer wall" => "inner wall/outer wall",
                "outer wall/inner wall/infill" | "infill/outer wall/inner wall" => "outer wall/inner wall",
                "inner-outer-inner wall/infill" => "inner-outer-inner wall",
                v => v,
            }
            .into(),
        ),
        (
            "nozzle_volume_type"
            | "default_nozzle_volume_type"
            | "printer_extruder_variant"
            | "print_extruder_variant"
            | "filament_extruder_variant"
            | "extruder_variant_list",
            _,
        ) => new_value(&value.replace("Normal", "Standard").replace("Big Traffic", "High Flow")),
        ("extruder_type", _) => new_value(&value.replace("DirectDrive", "Direct Drive")),
        ("enable_power_loss_recovery", _) if value == "1" || is("true") => new_value("enable"),
        ("enable_power_loss_recovery", _) if value == "0" || is("false") => new_value("disable"),
        ("enable_arc_fitting", _) if value == "1" || is("true") => new_value("enabled"),
        ("enable_arc_fitting", _) if value == "0" || is("false") => new_value("disabled"),
        ("ensure_vertical_shell_thickness", "1") => new_value("ensure_all"),
        ("ensure_vertical_shell_thickness", "0") => new_value("ensure_moderate"),
        ("rotate_solid_infill_direction", _) => {
            ("solid_infill_rotate_template".into(), if value == "1" { "0,90" } else { value }.into())
        }
        ("top_one_wall_type", v) if v != "none" => ("only_one_wall_top".into(), "1".into()),
        ("ironing_angle", v) if v.starts_with('-') => new_value("0"),
        ("draft_shield", "limited") => new_value("disabled"),
        (
            "sparse_infill_pattern"
            | "top_surface_pattern"
            | "bottom_surface_pattern"
            | "internal_solid_infill_pattern"
            | "ironing_pattern"
            | "support_ironing_pattern",
            "zig-zag",
        ) => new_value("rectilinear"),
        ("filament_map_mode", "Auto") => new_value("Auto For Flush"),
        ("filament_type", _) => new_value(&rename_asa_aero(value)),
        ("prime_tower_rib_wall", "1") => ("wipe_tower_wall_type".into(), "rib".into()),
        ("prime_tower_rib_wall", _) => new_key(""),
        ("wall_direction", "auto") => new_value("ccw"),
        _ => new_key(key),
    }
}

/// Renames the options listed in `different_settings_to_system`.
fn rename_listed_keys(value: &str) -> String {
    let unquoted = value.replace('"', "");
    let mut names: Vec<&str> = if unquoted.is_empty() { vec![] } else { unquoted.split(';').collect() };
    names.sort_unstable();
    names.dedup();
    let mut out = value.to_string();
    for name in names {
        let new = handle_legacy(name, "").map(|(k, _)| k).unwrap_or_default();
        // An empty name makes upstream's search-and-replace find nothing useful.
        if new != name && !name.is_empty() {
            out = out.replace(name, &new);
        }
    }
    out
}

fn rename_asa_aero(value: &str) -> String {
    let names: Vec<&str> = getline_split(value, ';')
        .map(|t| if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') { &t[1..t.len() - 1] } else { t })
        .collect();
    if !names.contains(&"ASA-Aero") {
        return value.to_string();
    }
    names.iter().map(|n| format!("\"{}\"", if *n == "ASA-Aero" { "ASA-AERO" } else { n })).collect::<Vec<_>>().join(";")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions() {
        let c = |k, v| handle_legacy(k, v).map(|(k, v)| format!("{k}={v}"));
        assert_eq!(c("perimeter_extruder", "1").unwrap(), "outer_wall_filament_id=0");
        assert_eq!(c("perimeter_extruder", "2").unwrap(), "outer_wall_filament_id=2");
        assert_eq!(c("outer_wall_speed", "50%"), None);
        assert_eq!(c("prime_tower_rib_wall", "0"), None);
        assert_eq!(c("adaptive_layer_height", "1"), None);
        assert_eq!(c("filament_type", "PLA;\"ASA-Aero\"").unwrap(), "filament_type=\"PLA\";\"ASA-AERO\"");
        assert_eq!(
            c("different_settings_to_system", "\"wall_filament;layer_height\";").unwrap(),
            "different_settings_to_system=\"outer_wall_filament_id;layer_height\";"
        );
    }
}
