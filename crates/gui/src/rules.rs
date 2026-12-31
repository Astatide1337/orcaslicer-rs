//! ConfigManipulation::toggle_print_fff_options. The last call for a row and
//! the last call for a control are independent, including in nested groups.
use orca_config::{DynamicConfig, Value, enums::*};
use orca_i18n::Language;
use std::collections::BTreeMap;

#[derive(Default, Debug)]
pub struct Rules {
    /// Why a row is hidden, by setting.
    pub hidden: BTreeMap<&'static str, &'static str>,
    /// Why a control is greyed out, by setting.
    pub disabled: BTreeMap<&'static str, &'static str>,
    pub corrections: Vec<(&'static str, Value)>,
}
impl Rules {
    fn field(&mut self, key: &'static str, enabled: bool, why: &'static str) {
        if enabled {
            self.disabled.remove(key);
        } else {
            self.disabled.insert(key, why);
        }
    }
    fn line(&mut self, key: &'static str, visible: bool, why: &'static str) {
        if visible {
            self.hidden.remove(key);
        } else {
            self.hidden.insert(key, why);
        }
    }
    pub fn visible(&self, key: &str) -> bool {
        !self.hidden.contains_key(key)
    }
    pub fn enabled(&self, key: &str) -> bool {
        !self.disabled.contains_key(key)
    }
    /// `OptionStateRegistry::description`: why a setting is not available.
    pub fn description(&self, key: &str, cat: &Language) -> String {
        let state = |reasons: &BTreeMap<_, &'static str>, reason, plain| match reasons.get(key).copied() {
            None => String::new(),
            Some("") => cat.tr(plain).to_string(),
            Some(why) => cat.tr(reason).replacen("%1%", cat.tr(why), 1),
        };
        let hidden = state(&self.hidden, "Hidden: %1%", "Hidden by the current configuration.");
        let disabled = state(&self.disabled, "Disabled: %1%", "Disabled by the current configuration.");
        if hidden.is_empty() || disabled.is_empty() { hidden + &disabled } else { hidden + "\n\n" + &disabled }
    }
}
pub fn number(c: &DynamicConfig, key: &str, i: usize) -> f64 {
    let Some(v) = c.get(key) else { return 0. };
    let j = if v.len().is_some_and(|len| i < len && !v.is_nil_at(i)) { i } else { 0 };
    match &v.value {
        Value::Float(x) | Value::Percent(x) => *x,
        Value::Int(x) | Value::Enum(x) => *x as f64,
        Value::Bool(x) => u8::from(*x) as f64,
        Value::FloatOrPercent(x) => x.value,
        Value::Floats(x) | Value::Percents(x) => x.get(j).copied().unwrap_or_default(),
        Value::Ints(x) | Value::Enums(x) => x.get(j).copied().unwrap_or_default() as f64,
        Value::Bools(x) => x.get(j).copied().unwrap_or_default() as f64,
        Value::FloatsOrPercents(x) => x.get(j).map_or(0., |x| x.value),
        _ => 0.,
    }
}
pub fn process(c: &DynamicConfig, variant: usize, is_global_config: bool, bambu: bool, wrapping: bool) -> Rules {
    let mut r = Rules::default();
    let n = |k| number(c, k, variant);
    let e = |k| n(k) as i32;
    let b = |k| n(k) != 0.;
    let has = |k| c.get(k).is_some();
    let string = |k| c.string(k).unwrap_or_default();
    let mut multiline = e("fill_multiline");
    let gcf_is_klipper = e("gcode_flavor") == GCodeFlavor::Klipper as i32;
    let machine_supports_junction_deviation =
        e("gcode_flavor") == GCodeFlavor::MarlinFirmware as i32 && number(c, "machine_max_junction_deviation", 0) > 0.;
    let is_belt_printer = b("belt_printer");
    let is_belt_tilted = is_belt_printer
        && matches!(
            c.enumeration::<BeltRotationAxis>("belt_slice_rotation"),
            Some(BeltRotationAxis::X | BeltRotationAxis::Y)
        )
        && (1.0..=85.0).contains(&n("belt_slice_rotation_angle").abs());
    let is_tree = |p| matches!(SupportType::from_i32(p), Some(SupportType::TreeAuto | SupportType::Tree));
    let is_auto = |p| matches!(SupportType::from_i32(p), Some(SupportType::TreeAuto | SupportType::NormalAuto));
    use InfillPattern::*;
    let is_adaptive_infill_pattern = |p| matches!(InfillPattern::from_i32(p), Some(Gyroid | TpmsD | TpmsFk));
    let is_separable_infill_pattern = |p| {
        matches!(
            InfillPattern::from_i32(p),
            Some(
                Monotonic
                    | MonotonicLine
                    | Rectilinear
                    | AlignedRectilinear
                    | ZigZag
                    | CrossZag
                    | LockedZag
                    | Line
                    | Grid
                    | Triangles
                    | Stars
                    | Cubic
                    | QuarterCubic
                    | Honeycomb
                    | N3DHoneycomb
                    | LateralHoneycomb
                    | LateralLattice
                    | CrossHatch
                    | TpmsD
                    | TpmsFk
                    | Gyroid
                    | HilbertCurve
                    | ArchimedeanChords
                    | OctagramSpiral
            )
        )
    };
    let is_smoothable_infill_pattern = |p, m| match InfillPattern::from_i32(p) {
        Some(HilbertCurve | OctagramSpiral | Lightning | Honeycomb | N3DHoneycomb | Concentric | CrossHatch) => true,
        Some(Grid | Triangles | Stars | Cubic) => m > 1,
        _ => false,
    };
    let have_volumetric_extrusion_rate_slope = n("max_volumetric_extrusion_rate_slope") > 0.;
    let have_volumetric_extrusion_rate_slope_segment_length = n("max_volumetric_extrusion_rate_slope_segment_length");
    r.field(
        "enable_arc_fitting",
        !have_volumetric_extrusion_rate_slope && !is_belt_printer,
        "Arc fitting is unavailable for belt printers and when extrusion rate smoothing is enabled.",
    );
    r.line(
        "max_volumetric_extrusion_rate_slope_segment_length",
        have_volumetric_extrusion_rate_slope,
        "Set the maximum volumetric extrusion rate slope above zero to use extrusion rate smoothing.",
    );
    r.line(
        "extrusion_rate_smoothing_external_perimeter_only",
        have_volumetric_extrusion_rate_slope,
        "Set the maximum volumetric extrusion rate slope above zero to use extrusion rate smoothing.",
    );
    let have_perimeters = n("wall_loops") > 0.;
    for el in [
        "extra_perimeters_on_overhangs",
        "ensure_vertical_shell_thickness",
        "detect_thin_wall",
        "detect_overhang_wall",
        "seam_position",
        "staggered_inner_seams",
        "wall_sequence",
        "outer_wall_line_width",
    ] {
        r.field(el, have_perimeters, "Set wall loops above zero to use this setting.");
    }
    for el in ["inner_wall_speed", "outer_wall_speed", "small_perimeter_speed", "small_perimeter_threshold"] {
        r.field(el, have_perimeters, "Set wall loops above zero to use this setting.");
    }
    let have_infill = n("sparse_infill_density") > 0.;
    for el in [
        "sparse_infill_pattern",
        "infill_combination",
        "fill_multiline",
        "infill_direction",
        "infill_complete_top",
        "minimum_sparse_infill_area",
        "sparse_infill_filament_id",
        "infill_shift_step",
        "sparse_infill_rotate_template",
        "symmetric_infill_y_axis",
    ] {
        r.line(el, have_infill, "This setting is hidden because sparse infill density is zero.");
    }
    let pattern = e("sparse_infill_pattern");
    let have_infill_anchor =
        have_infill && pattern != InfillPattern::Concentric as i32 && pattern != InfillPattern::SpiralInset as i32;
    r.line(
        "infill_anchor",
        have_infill_anchor,
        "Infill anchors require nonzero sparse infill density and a pattern other than Concentric or Spiral Inset.",
    );
    r.line(
        "infill_anchor_max",
        have_infill_anchor,
        "Infill anchors require nonzero sparse infill density and a pattern other than Concentric or Spiral Inset.",
    );
    let have_combined_infill = b("infill_combination") && have_infill;
    r.line(
        "infill_combination_max_layer_height",
        have_combined_infill,
        "Enable infill combination and use nonzero sparse infill density to show this setting.",
    );
    let have_multiline_infill_pattern = pattern == InfillPattern::Gyroid as i32
        || pattern == InfillPattern::Grid as i32
        || pattern == InfillPattern::Rectilinear as i32
        || pattern == InfillPattern::TpmsD as i32
        || pattern == InfillPattern::TpmsFk as i32
        || pattern == InfillPattern::CrossHatch as i32
        || pattern == InfillPattern::Honeycomb as i32
        || pattern == InfillPattern::LateralLattice as i32
        || pattern == InfillPattern::LateralHoneycomb as i32
        || pattern == InfillPattern::Concentric as i32
        || pattern == InfillPattern::Cubic as i32
        || pattern == InfillPattern::Stars as i32
        || pattern == InfillPattern::AlignedRectilinear as i32
        || pattern == InfillPattern::Lightning as i32
        || pattern == InfillPattern::N3DHoneycomb as i32
        || pattern == InfillPattern::AdaptiveCubic as i32
        || pattern == InfillPattern::SupportCubic as i32
        || pattern == InfillPattern::Triangles as i32
        || pattern == InfillPattern::QuarterCubic as i32
        || pattern == InfillPattern::ArchimedeanChords as i32
        || pattern == InfillPattern::HilbertCurve as i32
        || pattern == InfillPattern::OctagramSpiral as i32;
    let have_adaptive_infill_pattern =
        have_infill && n("sparse_infill_density") < 100. && is_adaptive_infill_pattern(pattern);
    r.line(
        "adaptive_infill_mode",
        have_adaptive_infill_pattern,
        "Select Gyroid, TPMS-D or TPMS-FK infill with sparse infill density greater than zero and less than 100%.",
    );
    let have_adaptive_infill =
        have_adaptive_infill_pattern && e("adaptive_infill_mode") != AdaptiveInfillMode::Disabled as i32;
    r.line("adaptive_infill_interior_density", have_adaptive_infill, "Enable adaptive density for Gyroid, TPMS-D or TPMS-FK infill with sparse infill density greater than zero and less than 100%.");
    r.line("adaptive_infill_gradient", have_adaptive_infill, "Enable adaptive density for Gyroid, TPMS-D or TPMS-FK infill with sparse infill density greater than zero and less than 100%.");
    r.line(
        "gyroid_optimized",
        have_infill && pattern == InfillPattern::Gyroid as i32 && !have_adaptive_infill,
        "Select Gyroid infill with nonzero sparse infill density and disable adaptive density to use this setting.",
    );
    if have_infill {
        r.field(
            "fill_multiline",
            have_multiline_infill_pattern,
            "The selected sparse infill pattern does not support multiline infill.",
        );
        if !have_multiline_infill_pattern {
            multiline = 1;
        }
        let infill_anchor = e("sparse_infill_pattern") != InfillPattern::Line as i32;
        r.field("infill_anchor_max", infill_anchor, "The Line infill pattern does not support infill anchors.");
        let has_infill_anchors = infill_anchor && n("infill_anchor_max") > 0.;
        r.field(
            "infill_anchor",
            has_infill_anchors,
            "Select an infill pattern other than Line and set the maximum infill anchor length above zero.",
        );
    }
    let is_cross_zag = e("sparse_infill_pattern") == InfillPattern::CrossZag as i32;
    let is_locked_zig = e("sparse_infill_pattern") == InfillPattern::LockedZag as i32;
    r.line(
        "infill_shift_step",
        is_cross_zag || is_locked_zig,
        "Select the Cross Zag or Locked Zag sparse infill pattern to use this setting.",
    );
    for el in [
        "skeleton_infill_density",
        "skin_infill_density",
        "infill_lock_depth",
        "skin_infill_depth",
        "skin_infill_line_width",
        "skeleton_infill_line_width",
    ] {
        r.line(el, is_locked_zig, "Select the Locked Zag sparse infill pattern to use this setting.");
    }
    let is_zig_zag = e("sparse_infill_pattern") == InfillPattern::ZigZag as i32;
    r.line(
        "symmetric_infill_y_axis",
        is_zig_zag || is_cross_zag || is_locked_zig,
        "Select the Zig Zag, Cross Zag or Locked Zag sparse infill pattern to use this setting.",
    );
    let is_3d_honeycomb = e("sparse_infill_pattern") == InfillPattern::N3DHoneycomb as i32;
    r.line(
        "infill_complete_top",
        have_infill && is_3d_honeycomb,
        "Select 3D Honeycomb infill with nonzero sparse infill density to use this setting.",
    );
    let has_spiral_vase = b("spiral_mode");
    r.line("spiral_mode_smooth", has_spiral_vase, "Enable spiral vase mode to use this setting.");
    r.line(
        "spiral_mode_max_xy_smoothing",
        has_spiral_vase && b("spiral_mode_smooth"),
        "Enable spiral vase mode and spiral smoothing to use this setting.",
    );
    r.line("spiral_starting_flow_ratio", has_spiral_vase, "Enable spiral vase mode to use this setting.");
    r.line("spiral_finishing_flow_ratio", has_spiral_vase, "Enable spiral vase mode to use this setting.");
    let has_top_shell_layers = n("top_shell_layers") > 0. || (has_spiral_vase && n("bottom_shell_layers") > 1.);
    let has_top_shell = has_top_shell_layers && n("top_surface_density") > 0.;
    let has_bottom_shell = n("bottom_shell_layers") > 0.;
    let has_solid_infill = has_top_shell_layers || has_bottom_shell;
    r.line(
        "sparse_infill_smooth_factor",
        have_infill && is_smoothable_infill_pattern(pattern, multiline),
        "Use nonzero sparse infill density and an infill pattern and multiline setting that support infill smoothing.",
    );
    r.field(
        "top_surface_pattern",
        has_top_shell,
        "This setting requires a top shell with nonzero top surface density.",
    );
    r.field("bottom_surface_pattern", has_bottom_shell, "Set bottom shell layers above zero to use this setting.");
    r.field(
        "top_surface_density",
        has_top_shell_layers,
        "This setting requires top shell layers, or more than one bottom shell layer in spiral vase mode.",
    );
    r.field("bottom_surface_density", has_bottom_shell, "Set bottom shell layers above zero to use this setting.");
    r.field(
        "top_layer_direction",
        has_top_shell,
        "This setting requires a top shell with nonzero top surface density.",
    );
    r.field("bottom_layer_direction", has_bottom_shell, "Set bottom shell layers above zero to use this setting.");
    r.line(
        "top_surface_expansion",
        has_top_shell,
        "This setting requires a top shell with nonzero top surface density.",
    );
    r.line(
        "top_surface_expansion_margin",
        has_top_shell,
        "This setting requires a top shell with nonzero top surface density.",
    );
    let has_top_surface_expansion = n("top_surface_expansion") > 0.;
    r.field(
        "top_surface_expansion_margin",
        has_top_surface_expansion,
        "Set top surface expansion above zero to use this setting.",
    );
    r.line(
        "top_surface_expansion_direction",
        has_top_shell,
        "This setting requires a top shell with nonzero top surface density.",
    );
    r.field(
        "top_surface_expansion_direction",
        has_top_surface_expansion,
        "Set top surface expansion above zero to use this setting.",
    );
    let is_centered_pattern =
        |p| p == InfillPattern::ArchimedeanChords as i32 || p == InfillPattern::OctagramSpiral as i32;
    let is_top_centered = is_centered_pattern(e("top_surface_pattern"));
    let is_bottom_centered = is_centered_pattern(e("bottom_surface_pattern"));
    let has_centered_surface = (has_top_shell && is_top_centered) || (has_bottom_shell && is_bottom_centered);
    r.line(
        "center_of_surface_pattern",
        has_centered_surface,
        "Use a top or bottom shell with the Archimedean Chords or Octagram Spiral surface pattern.",
    );
    r.line(
        "separated_infills",
        is_separable_infill_pattern(pattern),
        "The selected sparse infill pattern does not support separated infills.",
    );
    let is_centered_fill = |p| {
        p == InfillPattern::Concentric as i32
            || p == InfillPattern::SpiralInset as i32
            || p == InfillPattern::ArchimedeanChords as i32
            || p == InfillPattern::OctagramSpiral as i32
    };
    r.line("top_surface_fill_order", has_top_shell && is_centered_fill(e("top_surface_pattern")), "Use a top shell with nonzero surface density and the Concentric, Spiral Inset, Archimedean Chords or Octagram Spiral surface pattern.");
    r.line("bottom_surface_fill_order", has_bottom_shell && is_centered_fill(e("bottom_surface_pattern")), "Use bottom shell layers and the Concentric, Spiral Inset, Archimedean Chords or Octagram Spiral surface pattern.");
    for el in [
        "infill_direction",
        "sparse_infill_line_width",
        "gap_fill_target",
        "filter_out_gap_fill",
        "infill_wall_overlap",
        "bridge_angle",
        "internal_bridge_angle",
        "relative_bridge_angle",
        "solid_infill_direction",
        "solid_infill_rotate_template",
        "internal_solid_infill_pattern",
        "internal_solid_filament_id",
        "top_surface_filament_id",
        "bottom_surface_filament_id",
    ] {
        r.field(
            el,
            have_infill || has_solid_infill,
            "Use nonzero sparse infill density or top or bottom shell layers to edit this setting.",
        );
    }
    for el in ["sparse_infill_speed", "bridge_speed", "internal_bridge_speed"] {
        r.field(
            el,
            have_infill || has_solid_infill,
            "Use nonzero sparse infill density or top or bottom shell layers to edit this setting.",
        );
    }
    r.field(
        "top_shell_thickness",
        !has_spiral_vase && has_top_shell_layers,
        "Disable spiral vase mode and set top shell layers above zero to edit top shell thickness.",
    );
    r.field("bottom_shell_thickness", has_bottom_shell, "Set bottom shell layers above zero to use this setting.");
    r.field("gap_infill_speed", have_perimeters, "Set wall loops above zero to use this setting.");
    r.field(
        "top_surface_line_width",
        has_top_shell,
        "This setting requires a top shell with nonzero top surface density.",
    );
    r.field("top_surface_speed", has_top_shell, "This setting requires a top shell with nonzero top surface density.");
    let have_default_acceleration = n("default_acceleration") > 0.;
    for el in [
        "outer_wall_acceleration",
        "inner_wall_acceleration",
        "initial_layer_acceleration",
        "initial_layer_travel_acceleration",
        "top_surface_acceleration",
        "travel_acceleration",
        "bridge_acceleration",
        "sparse_infill_acceleration",
        "internal_solid_infill_acceleration",
    ] {
        r.field(
            el,
            have_default_acceleration,
            "Set default acceleration above zero to edit acceleration for individual extrusion roles.",
        );
    }
    r.line(
        "default_junction_deviation",
        e("gcode_flavor") == GCodeFlavor::MarlinFirmware as i32,
        "This setting requires the Marlin firmware G-code flavor.",
    );
    if machine_supports_junction_deviation {
        r.field("default_junction_deviation", true, "");
        r.field("default_jerk", false, "Jerk settings are unavailable while the printer uses junction deviation.");
        for el in [
            "outer_wall_jerk",
            "inner_wall_jerk",
            "initial_layer_jerk",
            "initial_layer_travel_jerk",
            "top_surface_jerk",
            "travel_jerk",
            "infill_jerk",
        ] {
            r.line(el, false, "Jerk settings are unavailable while the printer uses junction deviation.");
        }
    } else {
        r.field("default_junction_deviation", false, "Set the printer junction deviation limit above zero with the Marlin firmware G-code flavor to edit this setting.");
        r.field("default_jerk", true, "");
        let have_default_jerk = has("default_jerk") && n("default_jerk") > 0.;
        for el in [
            "outer_wall_jerk",
            "inner_wall_jerk",
            "initial_layer_jerk",
            "initial_layer_travel_jerk",
            "top_surface_jerk",
            "travel_jerk",
            "infill_jerk",
        ] {
            r.line(el, true, "");
            r.field(el, have_default_jerk, "Set default jerk above zero to edit jerk for individual extrusion roles.");
        }
    }
    let have_skirt = n("skirt_loops") > 0. && !is_belt_printer;
    r.field("skirt_height", have_skirt && e("draft_shield") != DraftShield::Enabled as i32, "Use a non-belt printer with skirt loops above zero and disable the full-height draft shield to edit skirt height.");
    r.line(
        "single_loop_draft_shield",
        have_skirt,
        "Use a non-belt printer with skirt loops above zero to use this setting.",
    );
    for el in ["skirt_type", "min_skirt_length", "skirt_distance", "skirt_start_angle", "skirt_speed", "draft_shield"] {
        r.field(el, have_skirt, "Use a non-belt printer with skirt loops above zero to use this setting.");
    }
    if is_belt_printer {
        r.field("skirt_loops", false, "Skirts are unavailable for belt printers.");
        r.field("skirt_height", false, "Skirts are unavailable for belt printers.");
    }
    let have_brim = e("brim_type") != BrimType::NoBrim as i32;
    r.field("brim_object_gap", have_brim, "Select a brim type other than No brim to use this setting.");
    r.field(
        "brim_use_efc_outline",
        have_brim && !is_belt_tilted,
        "Enable a brim on a printer without a tilted belt to use this setting.",
    );
    r.field(
        "combine_brims",
        have_brim && !is_belt_tilted,
        "Enable a brim on a printer without a tilted belt to use this setting.",
    );
    let have_brim_width =
        have_brim && e("brim_type") != BrimType::AutoBrim as i32 && e("brim_type") != BrimType::Painted as i32;
    r.field(
        "brim_width",
        have_brim_width || (have_brim && is_belt_tilted),
        "Select a brim type with an editable width, or enable a brim on a tilted belt printer.",
    );
    r.field("brim_flow_ratio", have_brim, "Select a brim type other than No brim to use this setting.");
    for el in ["leading_brim_length", "extra_brim_width"] {
        r.line(el, is_belt_tilted, "This setting requires a belt printer with a tilted slicing plane.");
        r.field(
            el,
            is_belt_tilted && have_brim,
            "Enable a brim on a belt printer with a tilted slicing plane to use this setting.",
        );
    }
    r.field(
        "outer_wall_filament_id",
        have_perimeters || have_brim,
        "Enable walls or a brim to select the wall filament.",
    );
    r.field(
        "inner_wall_filament_id",
        have_perimeters || have_brim,
        "Enable walls or a brim to select the wall filament.",
    );
    let brim_type = e("brim_type");
    let have_auto_brim_ear = brim_type == BrimType::Ear as i32 && !is_belt_tilted;
    let have_painted_brim_ear = brim_type == BrimType::Painted as i32 && !is_belt_tilted;
    let brim_width = n("brim_width");
    r.field("brim_ears_max_angle", brim_width > 0.0, "Set brim width above zero to edit brim ear detection.");
    r.field("brim_ears_detection_length", brim_width > 0.0, "Set brim width above zero to edit brim ear detection.");
    r.field(
        "brim_ears_outer_only",
        have_painted_brim_ear || brim_width > 0.0,
        "Use painted brim ears or set brim width above zero to edit this setting.",
    );
    r.line(
        "brim_ears_max_angle",
        have_auto_brim_ear,
        "Select automatic brim ears on a printer without a tilted belt to use this setting.",
    );
    r.line(
        "brim_ears_detection_length",
        have_auto_brim_ear,
        "Select automatic brim ears on a printer without a tilted belt to use this setting.",
    );
    r.line(
        "brim_ears_outer_only",
        have_auto_brim_ear || have_painted_brim_ear,
        "Select automatic or painted brim ears on a printer without a tilted belt to use this setting.",
    );
    r.line(
        "elefant_foot_compensation_layers",
        n("elefant_foot_compensation") > 0. || n("elefant_foot_layers_density") < 100.,
        "Enable elephant foot compensation or set elephant foot layer density below 100% to use this setting.",
    );
    let have_raft = n("raft_layers") > 0. && !is_belt_printer;
    if is_belt_printer {
        r.field("raft_layers", false, "Rafts are unavailable for belt printers.");
    }
    let have_support_material = b("enable_support") || have_raft;
    let support_type = e("support_type");
    let have_support_interface = n("support_interface_top_layers") > 0. || n("support_interface_bottom_layers") > 0.;
    let have_support_soluble = have_support_material && n("support_top_z_distance") == 0.;
    let support_style = e("support_style");
    for el in [
        "support_style",
        "support_base_pattern",
        "support_base_pattern_spacing",
        "support_expansion",
        "support_angle",
        "support_interface_pattern",
        "support_interface_top_layers",
        "support_interface_bottom_layers",
        "bridge_no_support",
        "max_bridge_length",
        "support_top_z_distance",
        "support_bottom_z_distance",
        "support_type",
        "support_on_build_plate_only",
        "support_critical_regions_only",
        "support_interface_not_for_body",
        "support_object_xy_distance",
        "support_object_first_layer_gap",
        "independent_support_layer_height",
    ] {
        r.field(
            el,
            have_support_material,
            if is_belt_printer {
                "Enable support to edit this setting."
            } else {
                "Enable support or add raft layers to edit this setting."
            },
        );
    }
    r.field(
        "support_threshold_angle",
        have_support_material && is_auto(support_type),
        if !have_support_material {
            if is_belt_printer {
                "Enable support to edit this setting."
            } else {
                "Enable support or add raft layers to edit this setting."
            }
        } else {
            "Select an automatic support type to edit the threshold angle."
        },
    );
    r.field(
        "support_threshold_overlap",
        n("support_threshold_angle") == 0. && have_support_material && is_auto(support_type),
        if !have_support_material {
            if is_belt_printer {
                "Enable support to edit this setting."
            } else {
                "Enable support or add raft layers to edit this setting."
            }
        } else {
            "Select an automatic support type and set the threshold angle to zero to edit threshold overlap."
        },
    );
    let support_is_tree = b("enable_support") && is_tree(support_type);
    let support_is_organic = support_is_tree
        && (support_style == SupportMaterialStyle::TreeOrganic as i32
            || support_style == SupportMaterialStyle::Default as i32);
    let support_is_normal_tree = support_is_tree && !support_is_organic;
    r.line("support_threshold_overlap", !support_is_tree, "Threshold overlap is unavailable for tree supports.");
    for el in [
        "tree_support_branch_angle",
        "tree_support_branch_distance",
        "tree_support_branch_diameter",
        "tree_support_auto_brim",
        "tree_support_brim_width",
    ] {
        r.line(
            el,
            support_is_normal_tree,
            "Enable tree supports and select a style other than Organic or Default to show this setting.",
        );
    }
    for el in [
        "tree_support_branch_angle_organic",
        "tree_support_branch_distance_organic",
        "tree_support_branch_diameter_organic",
        "tree_support_angle_slow",
        "tree_support_tip_diameter",
        "tree_support_top_rate",
        "tree_support_branch_diameter_angle",
    ] {
        r.line(el, support_is_organic, "Enable tree supports with the Organic or Default style to show this setting.");
    }
    r.line(
        "independent_support_layer_height",
        have_support_material && !support_is_organic,
        if !have_support_material {
            if is_belt_printer {
                "Enable support to edit this setting."
            } else {
                "Enable support or add raft layers to edit this setting."
            }
        } else {
            "Independent support layer height is unavailable for organic tree supports."
        },
    );
    r.field(
        "tree_support_brim_width",
        support_is_tree && !b("tree_support_auto_brim"),
        "Enable tree supports and turn off automatic brim width to edit the tree support brim width.",
    );
    r.line("max_bridge_length", support_is_tree, "Enable tree supports to show the maximum bridge length.");
    r.line(
        "bridge_no_support",
        !support_is_tree,
        "Tree supports use maximum bridge length instead of the bridge support setting.",
    );
    r.line(
        "support_critical_regions_only",
        is_auto(support_type) && support_is_tree,
        "Enable automatic tree supports to show this setting.",
    );
    for el in ["support_interface_filament", "support_interface_loop_pattern", "support_bottom_interface_spacing"] {
        r.field(
            el,
            have_support_material && have_support_interface,
            if !have_support_material {
                if is_belt_printer {
                    "Enable support to edit this setting."
                } else {
                    "Enable support or add raft layers to edit this setting."
                }
            } else {
                "Set top or bottom support interface layers above zero to edit this setting."
            },
        );
    }
    let can_ironing_support = have_raft || (have_support_material && n("support_interface_top_layers") > 0.);
    r.field(
        "support_ironing",
        can_ironing_support,
        "Enable a raft, or enable supports with top interface layers, to use support ironing.",
    );
    let has_support_ironing = can_ironing_support && b("support_ironing");
    for el in ["support_ironing_pattern", "support_ironing_flow", "support_ironing_spacing"] {
        r.line(
            el,
            has_support_ironing,
            "Enable support ironing with a raft or top support interface layers to show this setting.",
        );
    }
    r.field(
        "support_interface_spacing",
        have_support_material && have_support_interface && !has_support_ironing,
        if !have_support_material {
            if is_belt_printer {
                "Enable support to edit this setting."
            } else {
                "Enable support or add raft layers to edit this setting."
            }
        } else {
            if !have_support_interface {
                "Set top or bottom support interface layers above zero to edit interface spacing."
            } else {
                "Support ironing requires a solid interface, so interface spacing cannot be edited."
            }
        },
    );
    for el in ["small_support_perimeter_speed", "small_support_perimeter_threshold"] {
        r.field(el, b("enable_support"), "Enable support to edit this setting.");
    }
    r.field(
        "inner_wall_line_width",
        have_perimeters || have_skirt || have_brim,
        "Enable walls, a skirt or a brim to edit inner wall line width.",
    );
    r.field(
        "support_filament",
        have_support_material || have_skirt,
        "Enable support, a raft, or a skirt to select the support filament.",
    );
    r.line(
        "raft_contact_distance",
        have_raft && !have_support_soluble,
        if !have_raft {
            "Add raft layers to show raft contact distance."
        } else {
            "Raft contact distance is unavailable when the top support Z distance is zero."
        },
    );
    r.line("raft_expansion", have_raft, "Add raft layers to show raft expansion.");
    r.field(
        "raft_expansion",
        !(is_tree(support_type)
            && (support_style == SupportMaterialStyle::TreeSlim as i32
                || support_style == SupportMaterialStyle::TreeStrong as i32
                || support_style == SupportMaterialStyle::TreeHybrid as i32)),
        "Slim, Strong and Hybrid tree supports use first layer expansion instead of raft expansion.",
    );
    r.field(
        "raft_first_layer_density",
        have_support_material,
        if is_belt_printer {
            "Enable support to edit this setting."
        } else {
            "Enable support or add raft layers to edit this setting."
        },
    );
    r.field(
        "raft_first_layer_expansion",
        have_support_material
            && ((!support_is_normal_tree || support_style == SupportMaterialStyle::TreeHybrid as i32) || have_raft),
        if !have_support_material {
            if is_belt_printer {
                "Enable support to edit this setting."
            } else {
                "Enable support or add raft layers to edit this setting."
            }
        } else {
            "Add a raft or choose a tree support style other than Slim or Strong to edit first layer expansion."
        },
    );
    let has_ironing = e("ironing_type") != IroningType::NoIroning as i32;
    for el in
        ["ironing_pattern", "ironing_flow", "ironing_spacing", "ironing_angle", "ironing_inset", "ironing_angle_fixed"]
    {
        r.line(el, has_ironing, "Enable ironing to use this setting.");
    }
    let has_rectilinear_ironing = e("ironing_pattern") == InfillPattern::Rectilinear as i32;
    for el in ["ironing_angle", "ironing_angle_fixed"] {
        r.field(
            el,
            has_ironing && has_rectilinear_ironing,
            "Enable ironing with the Rectilinear pattern to edit ironing angles.",
        );
    }
    r.line(
        "ironing_speed",
        has_ironing || has_support_ironing,
        "Enable ironing or support ironing to edit ironing speed.",
    );
    let has_zaa = b("zaa_enabled");
    for el in ["zaa_minimize_perimeter_height", "zaa_min_z", "zaa_dont_alternate_fill_direction", "ironing_expansion"] {
        r.line(el, has_zaa, "Enable Z contouring to use this setting.");
    }
    let have_sequential_printing = e("print_sequence") == PrintSequence::ByObject as i32;
    r.field(
        "print_order",
        !have_sequential_printing,
        "Print order cannot be edited when the print sequence is By object.",
    );
    r.field("single_extruder_multi_material", !bambu, "This setting is unavailable for Bambu Lab printers.");
    let semm = b("single_extruder_multi_material");
    let supports_wipe_tower_2 = !bambu && e("wipe_tower_type") == WipeTowerType::Type2 as i32;
    r.field("ooze_prevention", !semm, "This setting is unavailable in single extruder multimaterial mode.");
    let have_ooze_prevention = b("ooze_prevention");
    r.line("standby_temperature_delta", have_ooze_prevention, "Enable ooze prevention to use this setting.");
    r.line("preheat_time", have_ooze_prevention, "Enable ooze prevention to use this setting.");
    let preheat_steps = n("preheat_steps");
    r.line(
        "preheat_steps",
        have_ooze_prevention && (preheat_steps > 0.),
        "Enable ooze prevention and use a positive number of preheat steps to show this setting.",
    );
    let have_prime_tower = b("enable_prime_tower");
    let have_belt_purge_tower = is_belt_printer && has("enable_belt_purge_tower") && b("enable_belt_purge_tower");
    r.line(
        "belt_purge_tower_width",
        have_belt_purge_tower,
        "Enable the belt purge tower in the belt printer settings to use this setting.",
    );
    for el in [
        "prime_tower_width",
        "prime_tower_brim_width",
        "prime_tower_skip_points",
        "wipe_tower_wall_type",
        "prime_tower_infill_gap",
        "prime_tower_enable_framework",
        "enable_tower_interface_features",
    ] {
        r.line(
            el,
            have_prime_tower && !is_belt_printer,
            "Enable the prime tower on a non-belt printer to use this setting.",
        );
    }
    r.line(
        "enable_tower_interface_cooldown_during_tower",
        have_prime_tower && !is_belt_printer && b("enable_tower_interface_features"),
        "Enable the prime tower and tower interface features on a non-belt printer to use this setting.",
    );
    let purge_in_primetower = b("purge_in_prime_tower");
    for el in [
        "wipe_tower_rotation_angle",
        "wipe_tower_cone_angle",
        "wipe_tower_extra_spacing",
        "wipe_tower_max_purge_speed",
        "wipe_tower_bridging",
        "wipe_tower_extra_flow",
    ] {
        r.line(
            el,
            have_prime_tower && supports_wipe_tower_2 && !is_belt_printer,
            "Enable the prime tower and select wipe tower Type 2 on a non-Bambu, non-belt printer.",
        );
    }
    r.line(
        "wipe_tower_no_sparse_layers",
        have_prime_tower && !is_belt_printer,
        "Enable the prime tower on a non-belt printer to use this setting.",
    );
    r.line(
        "wipe_tower_sparse_layers_combination",
        have_prime_tower && !is_belt_printer && !b("wipe_tower_no_sparse_layers"), "Enable the prime tower on a non-belt printer and turn off skipping sparse tower layers to use layer combination.");
    let wipe_tower_wall_type = e("wipe_tower_wall_type");
    let have_rib_wall = (wipe_tower_wall_type == WipeTowerWallType::Rib as i32) && have_prime_tower && !is_belt_printer;
    r.line(
        "wipe_tower_cone_angle",
        have_prime_tower
            && supports_wipe_tower_2
            && !is_belt_printer
            && wipe_tower_wall_type == WipeTowerWallType::Cone as i32,
        "Enable a Type 2 prime tower with Cone walls on a non-Bambu, non-belt printer.",
    );
    r.line(
        "wipe_tower_extra_rib_length",
        have_rib_wall,
        "Enable the prime tower with Rib walls on a non-belt printer to use this setting.",
    );
    r.line(
        "wipe_tower_rib_width",
        have_rib_wall,
        "Enable the prime tower with Rib walls on a non-belt printer to use this setting.",
    );
    r.line(
        "wipe_tower_fillet_wall",
        have_rib_wall,
        "Enable the prime tower with Rib walls on a non-belt printer to use this setting.",
    );
    r.field(
        "prime_tower_width",
        have_prime_tower && !have_rib_wall && !is_belt_printer,
        "Enable the prime tower on a non-belt printer and choose a wall type other than Rib to edit tower width.",
    );
    r.line(
        "single_extruder_multi_material_priming",
        !semm && have_prime_tower && supports_wipe_tower_2 && !is_belt_printer,
        "Enable a Type 2 prime tower on a non-Bambu, non-belt printer and disable single extruder multimaterial mode.",
    );
    let use_cyclic_ordering = e("toolchange_ordering") == ToolChangeOrderingType::Cyclic as i32;
    r.line("toolchange_cyclic_order", use_cyclic_ordering, "Select Cyclic tool change ordering to use this setting.");
    r.line(
        "toolchange_cyclic_first_layer",
        use_cyclic_ordering,
        "Select Cyclic tool change ordering to use this setting.",
    );
    r.line("prime_volume", have_prime_tower && (!purge_in_primetower || !semm), "Enable the prime tower and either disable purging in the prime tower or disable single extruder multimaterial mode.");
    r.field(
        "prime_volume",
        supports_wipe_tower_2,
        "The Type 1 prime tower takes the prime volume from each filament, on its Multimaterial page.",
    );
    for el in ["flush_into_infill", "flush_into_support", "flush_into_objects"] {
        r.field(el, have_prime_tower, "Enable the prime tower to use this setting.");
    }
    let have_avoid_crossing_perimeters = b("reduce_crossing_wall");
    r.line(
        "max_travel_detour_distance",
        have_avoid_crossing_perimeters,
        "Enable avoiding crossing walls to edit the maximum travel detour distance.",
    );
    let has_set_other_flow_ratios = b("set_other_flow_ratios");
    for el in [
        "first_layer_flow_ratio",
        "outer_wall_flow_ratio",
        "inner_wall_flow_ratio",
        "overhang_flow_ratio",
        "sparse_infill_flow_ratio",
        "internal_solid_infill_flow_ratio",
        "gap_fill_flow_ratio",
        "support_flow_ratio",
        "support_interface_flow_ratio",
    ] {
        r.line(el, has_set_other_flow_ratios, "Enable setting other flow ratios to use this setting.");
    }
    let has_overhang_speed = b("enable_overhang_speed");
    for el in ["overhang_1_4_speed", "overhang_2_4_speed", "overhang_3_4_speed", "overhang_4_4_speed"] {
        r.line(el, has_overhang_speed, "Enable slowing down for overhangs to use this setting.");
    }
    r.line(
        "slowdown_for_curled_perimeters",
        has_overhang_speed,
        "Enable slowing down for overhangs to use this setting.",
    );
    r.line(
        "flush_into_objects",
        !is_global_config,
        "This setting is available in object settings rather than global print settings.",
    );
    r.line(
        "support_interface_not_for_body",
        b("support_interface_filament") && !b("support_filament"),
        "Select a specific support interface filament and use the default support filament to show this setting.",
    );
    let has_fuzzy_skin = e("fuzzy_skin") != FuzzySkinType::DisabledFuzzy as i32;
    for el in [
        "fuzzy_skin_mode",
        "fuzzy_skin_noise_type",
        "fuzzy_skin_point_distance",
        "fuzzy_skin_thickness",
        "fuzzy_skin_first_layer",
    ] {
        r.line(el, has_fuzzy_skin, "Enable fuzzy skin to use this setting.");
    }
    let fuzzy_skin_noise_type = e("fuzzy_skin_noise_type");
    let is_ripple = fuzzy_skin_noise_type == NoiseType::Ripple as i32;
    r.line(
        "fuzzy_skin_scale",
        fuzzy_skin_noise_type != NoiseType::Classic as i32 && has_fuzzy_skin && !is_ripple,
        "Enable fuzzy skin and select a noise type other than Classic or Ripple to edit noise scale.",
    );
    r.line(
        "fuzzy_skin_octaves",
        fuzzy_skin_noise_type != NoiseType::Classic as i32
            && fuzzy_skin_noise_type != NoiseType::Voronoi as i32
            && has_fuzzy_skin
            && !is_ripple,
        "Enable fuzzy skin and select a noise type other than Classic, Voronoi or Ripple to edit noise octaves.",
    );
    r.line(
        "fuzzy_skin_persistence",
        (fuzzy_skin_noise_type == NoiseType::Perlin as i32 || fuzzy_skin_noise_type == NoiseType::Billow as i32)
            && has_fuzzy_skin
            && !is_ripple,
        "Enable fuzzy skin with Perlin or Billow noise to edit persistence.",
    );
    r.line(
        "fuzzy_skin_ripples_per_layer",
        is_ripple && has_fuzzy_skin,
        "Enable fuzzy skin with Ripple noise to use this setting.",
    );
    r.line(
        "fuzzy_skin_ripple_offset",
        is_ripple && has_fuzzy_skin,
        "Enable fuzzy skin with Ripple noise to use this setting.",
    );
    r.line(
        "fuzzy_skin_layers_between_ripple_offset",
        is_ripple && has_fuzzy_skin,
        "Enable fuzzy skin with Ripple noise to use this setting.",
    );
    let have_arachne = e("wall_generator") == PerimeterGeneratorType::Arachne as i32;
    for el in [
        "wall_transition_length",
        "wall_transition_filter_deviation",
        "wall_transition_angle",
        "min_feature_size",
        "min_length_factor",
        "min_bead_width",
        "wall_distribution_count",
        "initial_layer_min_bead_width",
        "wall_maximum_resolution",
        "wall_maximum_deviation",
    ] {
        r.line(el, have_arachne, "Select the Arachne wall generator to use this setting.");
    }
    r.field("detect_thin_wall", !have_arachne, "Thin wall detection is unavailable with the Arachne wall generator.");
    let is_role_based_wipe_speed = b("role_based_wipe_speed");
    r.field("wipe_speed", !is_role_based_wipe_speed, "Disable role-based wipe speed to edit wipe speed manually.");
    let have_wipe_inward = b("wipe_inward");
    r.line("wipe_inward_distance", have_wipe_inward, "Enable inward wiping to edit inward wipe distance.");
    for el in ["accel_to_decel_enable", "accel_to_decel_factor"] {
        r.line(el, gcf_is_klipper, "This setting requires the Klipper G-code flavor.");
    }
    if gcf_is_klipper {
        r.field(
            "accel_to_decel_factor",
            b("accel_to_decel_enable"),
            "Enable acceleration to deceleration to edit its factor.",
        );
    }
    r.line(
        "exclude_object_tolerance",
        gcf_is_klipper && b("exclude_object"),
        "Enable excluding objects with the Klipper G-code flavor to edit the outline tolerance.",
    );
    let have_make_overhang_printable = b("make_overhang_printable");
    r.line(
        "make_overhang_printable_angle",
        have_make_overhang_printable,
        "Enable making overhangs printable to use this setting.",
    );
    r.line(
        "make_overhang_printable_hole_size",
        have_make_overhang_printable,
        "Enable making overhangs printable to use this setting.",
    );
    r.line("only_one_wall_first_layer", has_bottom_shell, "Set bottom shell layers above zero to use this setting.");
    r.line(
        "only_one_wall_top",
        has_top_shell_layers,
        "This setting requires top shell layers, or more than one bottom shell layer in spiral vase mode.",
    );
    r.line(
        "min_width_top_surface",
        (has_top_shell_layers && b("only_one_wall_top")) || ((n("min_length_factor") > 0.5) && have_arachne), "Enable only one wall on top surfaces with top shell layers, or use Arachne with a minimum wall length factor above 0.5.");
    for el in ["hole_to_polyhole_threshold", "hole_to_polyhole_twisted", "hole_to_polyhole_max_edges"] {
        r.line(el, b("hole_to_polyhole"), "Enable converting holes to polyholes to use this setting.");
    }
    let has_detect_overhang_wall = b("detect_overhang_wall");
    let has_overhang_reverse = b("overhang_reverse");
    let allow_overhang_reverse = !has_spiral_vase;
    r.line("unsupported_wall_last", has_detect_overhang_wall, "Enable overhang wall detection to use this setting.");
    r.line(
        "overhang_reverse",
        allow_overhang_reverse,
        "Reverse overhang direction is unavailable in spiral vase mode.",
    );
    r.line(
        "overhang_reverse_internal_only",
        allow_overhang_reverse && has_overhang_reverse,
        "Disable spiral vase mode and enable reverse overhang direction to use this setting.",
    );
    let has_overhang_reverse_internal_only = b("overhang_reverse_internal_only");
    r.line(
        "overhang_reverse_threshold",
        has_detect_overhang_wall
            && allow_overhang_reverse
            && has_overhang_reverse
            && !has_overhang_reverse_internal_only, "Enable overhang wall detection and reverse overhang direction, disable spiral vase mode, and turn off reversing internal perimeters only.");
    r.line("timelapse_type", bambu, "This setting requires a Bambu Lab printer.");
    let have_small_area_infill_flow_compensation = b("small_area_infill_flow_compensation");
    r.line(
        "small_area_infill_flow_compensation_model",
        have_small_area_infill_flow_compensation,
        "Enable small area infill flow compensation to edit its model.",
    );
    r.field(
        "seam_slope_type",
        !has_spiral_vase && !is_belt_printer,
        "Scarf seams are unavailable in spiral vase mode and for belt printers.",
    );
    let has_seam_slope = !has_spiral_vase && !is_belt_printer && e("seam_slope_type") != SeamScarfType::None as i32;
    r.line(
        "seam_slope_conditional",
        has_seam_slope,
        "Enable scarf seams on a non-belt printer with spiral vase mode disabled to use this setting.",
    );
    r.line(
        "seam_slope_start_height",
        has_seam_slope,
        "Enable scarf seams on a non-belt printer with spiral vase mode disabled to use this setting.",
    );
    r.line(
        "seam_slope_entire_loop",
        has_seam_slope,
        "Enable scarf seams on a non-belt printer with spiral vase mode disabled to use this setting.",
    );
    r.line(
        "seam_slope_min_length",
        has_seam_slope,
        "Enable scarf seams on a non-belt printer with spiral vase mode disabled to use this setting.",
    );
    r.line(
        "seam_slope_steps",
        has_seam_slope,
        "Enable scarf seams on a non-belt printer with spiral vase mode disabled to use this setting.",
    );
    r.line(
        "seam_slope_inner_walls",
        has_seam_slope,
        "Enable scarf seams on a non-belt printer with spiral vase mode disabled to use this setting.",
    );
    r.line(
        "scarf_joint_speed",
        has_seam_slope,
        "Enable scarf seams on a non-belt printer with spiral vase mode disabled to use this setting.",
    );
    r.line(
        "scarf_joint_flow_ratio",
        has_seam_slope,
        "Enable scarf seams on a non-belt printer with spiral vase mode disabled to use this setting.",
    );
    r.field(
        "seam_slope_min_length",
        !b("seam_slope_entire_loop"),
        "Disable scarfing the entire loop to edit the minimum scarf length.",
    );
    r.line(
        "scarf_angle_threshold",
        has_seam_slope && b("seam_slope_conditional"),
        "Enable conditional scarf seams on a non-belt printer with spiral vase mode disabled to use this setting.",
    );
    r.line(
        "scarf_overhang_threshold",
        has_seam_slope && b("seam_slope_conditional"),
        "Enable conditional scarf seams on a non-belt printer with spiral vase mode disabled to use this setting.",
    );
    let use_beam_interlocking = b("interlocking_beam");
    r.line(
        "mmu_segmented_region_interlocking_depth",
        !use_beam_interlocking,
        "Disable beam interlocking to edit segmented region interlocking depth.",
    );
    r.line("interlocking_beam_width", use_beam_interlocking, "Enable beam interlocking to use this setting.");
    r.line("interlocking_orientation", use_beam_interlocking, "Enable beam interlocking to use this setting.");
    r.line("interlocking_beam_layer_count", use_beam_interlocking, "Enable beam interlocking to use this setting.");
    r.line("interlocking_depth", use_beam_interlocking, "Enable beam interlocking to use this setting.");
    r.line("interlocking_boundary_avoidance", use_beam_interlocking, "Enable beam interlocking to use this setting.");
    let lattice_options = e("sparse_infill_pattern") == InfillPattern::LateralLattice as i32;
    for el in ["lateral_lattice_angle_1", "lateral_lattice_angle_2"] {
        r.line(el, lattice_options, "Select the Lateral Lattice sparse infill pattern to use this setting.");
    }
    let lightning_options = e("sparse_infill_pattern") == InfillPattern::Lightning as i32 && have_infill;
    for el in ["lightning_overhang_angle", "lightning_prune_angle", "lightning_straightening_angle"] {
        r.line(el, lightning_options, "Select the Lightning sparse infill pattern to use this setting.");
    }
    let fill_adaptive = pattern == InfillPattern::AdaptiveCubic as i32 || pattern == InfillPattern::SupportCubic as i32;
    r.field(
        "sparse_infill_rotate_template",
        !fill_adaptive,
        "Infill rotation templates are unavailable for Adaptive Cubic and Support Cubic infill.",
    );
    r.field("infill_direction", string("sparse_infill_rotate_template").is_empty() && !fill_adaptive, "Clear the sparse infill rotation template and choose a pattern other than Adaptive Cubic or Support Cubic to edit infill direction.");
    r.field(
        "solid_infill_direction",
        string("solid_infill_rotate_template").is_empty(),
        "Clear the solid infill rotation template to edit solid infill direction.",
    );
    r.line(
        "infill_overhang_angle",
        e("sparse_infill_pattern") == InfillPattern::LateralHoneycomb as i32,
        "Select the Lateral Honeycomb sparse infill pattern to use this setting.",
    );
    r.line("enable_wrapping_detection", wrapping, "The selected printer does not support wrapping detection.");
    if have_volumetric_extrusion_rate_slope {
        r.corrections.push(("enable_arc_fitting", Value::Enum(ArcFittingMode::Disabled as i32)));
    }
    if (have_volumetric_extrusion_rate_slope_segment_length as f32) < 0.5 {
        r.corrections.push(("max_volumetric_extrusion_rate_slope_segment_length", Value::Float(1.)));
    }
    if have_infill && !have_multiline_infill_pattern {
        r.corrections.push(("fill_multiline", Value::Int(multiline)));
    }
    if has_overhang_reverse_internal_only {
        r.corrections.push((
            "overhang_reverse_threshold",
            Value::FloatOrPercent(orca_config::option::FloatOrPercent::new(0., true)),
        ));
    }
    r
}

pub fn filament(c: &DynamicConfig, i: usize, bambu: bool) -> Rules {
    let mut r = Rules::default();
    let b = |key| number(c, key, i) != 0.;
    let cooling = |key| number(c, key, 0) != 0.;
    let long = c.int("enable_long_retraction_when_cut") == Some(2);
    r.line(
        "filament_long_retractions_when_cut",
        long,
        "The printer profile must allow filament overrides for long retraction when cutting.",
    );
    r.line(
        "filament_retraction_distances_when_cut",
        long && b("filament_long_retractions_when_cut"),
        "Allow long retraction when cutting in the printer profile and enable it in the filament profile to use this setting.",
    );
    for key in ["overhang_fan_speed", "overhang_fan_threshold", "internal_bridge_fan_speed"] {
        r.field(
            key,
            cooling("enable_overhang_bridge_fan"),
            "Enable cooling for overhangs and bridges to edit this setting.",
        );
    }
    r.field(
        "dont_slow_down_outer_wall",
        cooling("slow_down_for_layer_cooling"),
        "Enable slowing down for layer cooling to use this setting.",
    );
    let initial = number(c, "close_fan_the_first_x_layers", 0) <= 0.;
    r.line(
        "initial_layer_fan_speed",
        initial,
        "Set the number of initial layers without cooling to zero to override the first layer fan speed.",
    );
    if !initial
        && let Some(values) = c.ints("initial_layer_fan_speed")
        && values.iter().any(|&v| v != -1)
    {
        r.corrections.push(("initial_layer_fan_speed", Value::Ints(vec![-1; values.len()])));
    }
    r.line(
        "additional_cooling_fan_speed",
        b("auxiliary_fan"),
        "Enable the auxiliary fan in the printer profile to use this setting.",
    );
    let filter = b("support_air_filtration");
    r.line("activate_air_filtration", filter, "The selected printer does not support air filtration.");
    for (key, speed, why) in [
        (
            "activate_air_filtration_during_print",
            "during_print_exhaust_fan_speed",
            "Activate air filtration and enable it during printing to edit the exhaust fan speed.",
        ),
        (
            "activate_air_filtration_on_completion",
            "complete_print_exhaust_fan_speed",
            "Activate air filtration and enable it on completion to edit the exhaust fan speed.",
        ),
    ] {
        r.line(speed, filter, "The selected printer does not support air filtration.");
        if filter {
            r.field(key, cooling("activate_air_filtration"), "Activate air filtration to edit this setting.");
            r.field(speed, cooling("activate_air_filtration") && cooling(key), why);
        }
    }
    let pa = b("enable_pressure_advance");
    for key in ["pressure_advance", "adaptive_pressure_advance", "adaptive_pressure_advance_overhangs"] {
        r.field(key, pa, "Enable pressure advance to use this setting.");
    }
    for key in
        ["adaptive_pressure_advance_overhangs", "adaptive_pressure_advance_model", "adaptive_pressure_advance_bridges"]
    {
        r.line(
            key,
            pa && b("adaptive_pressure_advance"),
            "Enable pressure advance and adaptive pressure advance to use this setting.",
        );
    }
    let bed = c.enumeration::<BedType>("curr_bed_type").unwrap_or(BedType::Default);
    for (kind, key) in [
        (BedType::SuperTack, "supertack_plate_temp_initial_layer"),
        (BedType::Pc, "cool_plate_temp_initial_layer"),
        (BedType::Pct, "textured_cool_plate_temp_initial_layer"),
        (BedType::Ep, "eng_plate_temp_initial_layer"),
        (BedType::Pte, "textured_plate_temp_initial_layer"),
        (BedType::Pei, "hot_plate_temp_initial_layer"),
    ] {
        r.line(key, bambu || b("support_multi_bed_types") || bed == BedType::Default || bed == kind, "Select this bed type or enable support for multiple bed types in the printer profile to show its temperature settings.");
    }
    r.line(
        "pellet_flow_coefficient",
        b("pellet_modded_printer"),
        "Enable the pellet printer option in the printer profile to use this setting.",
    );
    r.line("filament_diameter", !b("pellet_modded_printer"), "Filament diameter is unavailable for pellet printers.");
    r.line(
        "activate_chamber_temp_control",
        b("support_chamber_temp_control"),
        "The selected printer does not support chamber temperature control.",
    );
    let coefficients = c.strings("volumetric_speed_coefficients").and_then(|v| v.get(i).or(v.first()));
    r.field(
        "filament_adaptive_volumetric_speed",
        coefficients.is_none_or(|s| s != "0 0 0 0 0 0"),
        "Set nonzero volumetric speed coefficients before enabling adaptive volumetric speed.",
    );
    let type1 = bambu || c.enumeration("wipe_tower_type") == Some(WipeTowerType::Type1);
    r.line("filament_prime_volume", type1, "Select wipe tower Type 1 in the printer settings to use this setting.");
    r.line(
        "filament_prime_volume_nc",
        type1 && c.ints("extruder_max_nozzle_count").is_some_and(|v| v.iter().any(|&n| n > 1 && n != i32::MAX)),
        "Select wipe tower Type 1 on a printer whose extruder holds more than one nozzle to use this setting.",
    );
    for key in [
        "filament_minimal_purge_on_wipe_tower",
        "filament_loading_speed_start",
        "filament_loading_speed",
        "filament_unloading_speed_start",
        "filament_unloading_speed",
        "filament_toolchange_delay",
        "filament_cooling_moves",
        "filament_cooling_initial_speed",
        "filament_cooling_final_speed",
    ] {
        r.field(key, !bambu, "This setting is unavailable for Bambu Lab printers.");
    }
    for key in ["filament_multitool_ramming_volume", "filament_multitool_ramming_flow"] {
        r.field(key, b("filament_multitool_ramming"), "Enable multitool ramming to edit this setting.");
    }
    let multi = bambu && c.floats("nozzle_diameter").is_some_and(|v| v.len() > 1);
    r.line("long_retractions_when_ec", multi, "This setting requires a Bambu Lab printer with multiple extruders.");
    r.line(
        "retraction_distances_when_ec",
        multi && b("long_retractions_when_ec"),
        "Use a Bambu Lab printer with multiple extruders and enable long retraction when the extruder changes.",
    );
    r
}

pub fn printer(c: &DynamicConfig, i: usize, bambu: bool, expert: bool, wrapping: bool) -> Rules {
    let mut r = Rules::default();
    let n = |key| number(c, key, i);
    let b = |key| n(key) != 0.;
    let count = c.floats("nozzle_diameter").map_or(0, <[f64]>::len);
    let flavor = c.enumeration("gcode_flavor");
    let marlin = flavor == Some(GCodeFlavor::MarlinFirmware);
    let legacy = flavor == Some(GCodeFlavor::MarlinLegacy);
    let reprap = flavor == Some(GCodeFlavor::RepRapFirmware);
    let belt = b("belt_printer");
    for key in ["scan_first_layer", "bbl_calib_mark_logo", "bbl_use_printhost"] {
        r.line(key, bambu, "This setting requires a Bambu Lab printer.");
    }
    for key in [
        "use_firmware_retraction",
        "use_relative_e_distances",
        "support_multi_bed_types",
        "pellet_modded_printer",
        "bed_mesh_max",
        "bed_mesh_min",
        "bed_mesh_probe_distance",
        "adaptive_bed_mesh_margin",
        "thumbnails",
    ] {
        r.line(key, !bambu, "This setting is unavailable for Bambu Lab printers.");
    }
    r.line(
        "enable_power_loss_recovery",
        bambu || marlin,
        "Power loss recovery requires a Bambu Lab printer or the Marlin firmware G-code flavor.",
    );
    for key in ["build_plate_tilt_x", "build_plate_tilt_y"] {
        r.field(key, !belt, "Build plate tilt is derived from the belt tilt on belt printers.");
    }
    for key in [
        "belt_printer_infinite_y",
        "belt_slice_rotation_angle",
        "belt_slice_rotation",
        "gcode_remap_x",
        "gcode_remap_y",
        "gcode_remap_z",
        "belt_support_floor_offset",
    ] {
        r.line(key, belt, "Enable belt printer mode to use this setting.");
    }
    r.line("enable_belt_purge_tower", belt, "Enable belt printer mode to use the belt purge tower.");
    r.field(
        "belt_slice_rotation_angle",
        belt && c.enumeration("belt_slice_rotation") != Some(BeltRotationAxis::None),
        "Enable belt printer mode and select a belt rotation axis to edit its angle.",
    );
    r.line(
        "belt_frame_tilt_decouple",
        belt && expert,
        "Enable belt printer mode and select Expert or Developer settings visibility to use this setting.",
    );
    r.line("belt_frame_tilt_angle", belt && expert && b("belt_frame_tilt_decouple"), "Enable belt printer mode, select Expert or Developer settings visibility, and decouple the machine frame tilt to edit its angle.");
    r.line(
        "parallel_printheads_count",
        b("support_parallel_printheads"),
        "Enable support for parallel printheads to edit their count.",
    );
    r.field("bed_exclude_area", true, "");
    let per = count > 1 && c.enumeration("bed_exclude_volume_mode") == Some(BedExcludeVolumeMode::PerExtruder);
    r.line("bed_exclude_volume_mode", count > 1, "Collision volume mode selection requires multiple extruders.");
    r.line(
        "bed_exclude_volumes",
        !per,
        "Select a shared collision volume mode or use a single-extruder printer to edit this setting.",
    );
    r.line(
        "extruder_bed_exclude_volumes",
        per,
        "Select per-extruder collision volumes on a printer with multiple extruders to edit this setting.",
    );
    r.line("fan_direction", b("auxiliary_fan"), "Enable the auxiliary fan to edit its direction.");
    r.line("support_air_filtration", !b("support_cooling_filter"), "Air filtration and the cooling filter are alternative accessories; disable cooling filter support to use air filtration.");
    r.line(
        "cooling_filter_enabled",
        b("support_cooling_filter"),
        "Enable cooling filter support in the printer profile to use this setting.",
    );
    r.line("wrapping_detection_gcode", wrapping, "The selected printer does not support wrapping detection.");
    let type2 = !bambu && c.enumeration("wipe_tower_type") == Some(WipeTowerType::Type2);
    r.line(
        "wipe_tower_type",
        !bambu && !belt,
        "Wipe tower type selection is unavailable for Bambu Lab printers and belt printers.",
    );
    for key in [
        "enable_filament_ramming",
        "cooling_tube_retraction",
        "cooling_tube_length",
        "parking_pos_retraction",
        "extra_loading_move",
        "high_current_on_filament_swap",
    ] {
        r.field(key, type2, "Select wipe tower Type 2 on a non-Bambu printer to use this setting.");
    }
    let semm = b("single_extruder_multi_material");
    if !semm && b("manual_filament_change") {
        r.corrections.push(("manual_filament_change", Value::Bool(false)));
    }
    r.field("extruders_count", !semm, "Extruder count cannot be edited in single extruder multimaterial mode.");
    r.field(
        "manual_filament_change",
        semm,
        "Enable single extruder multimaterial mode to use manual filament changes.",
    );
    r.field(
        "purge_in_prime_tower",
        semm && type2,
        "Enable single extruder multimaterial mode with wipe tower Type 2 on a non-Bambu printer to use this setting.",
    );
    for key in [
        "imex_gantry_count",
        "imex_tools_per_gantry",
        "imex_nozzle_clearance_x",
        "imex_nozzle_clearance_y",
        "imex_carriage_margin",
        "imex_tool_layout",
        "imex_viz_theme",
        "imex_firmware_managed_zones",
    ] {
        r.field(key, b("is_imex"), "Enable IDEX/IQEX printer mode to use this setting.");
    }
    for key in ["tool_change_on_wipe_tower", "wait_for_temp_on_wipe_tower"] {
        r.field(key, !semm && type2 && count > 1, "Use multiple extruders with wipe tower Type 2 on a non-Bambu printer and disable single extruder multimaterial mode.");
    }
    for key in ["extruder_printable_area", "extruder_printable_height"] {
        r.field(key, false, "The extruder printable area and height are fixed by the printer profile.");
        r.line(key, count == 2, "This setting is shown for printers with exactly two extruders.");
    }
    if b("is_imex") && n("imex_gantry_count") < 2. {
        let normalized = match c.enumeration("imex_tool_layout") {
            Some(ImexToolLayout::RearLeft) => Some(ImexToolLayout::FrontLeft),
            Some(ImexToolLayout::RearRight) => Some(ImexToolLayout::FrontRight),
            _ => None,
        };
        if let Some(layout) = normalized {
            r.corrections.push(("imex_tool_layout", Value::Enum(layout as i32)));
        }
    }
    let firmware = b("use_firmware_retraction");
    let retract = n("retraction_length") > 0. || firmware;
    for key in ["retraction_minimum_travel", "z_hop", "retract_when_changing_layer"] {
        r.field(key, retract, "Set retraction length above zero or enable firmware retraction to use this setting.");
    }
    for key in ["retract_lift_above", "retract_lift_below", "retract_lift_enforce"] {
        r.field(key, retract && n("z_hop") > 0., "Enable retraction and set Z hop above zero to use this setting.");
    }
    for key in ["retraction_speed", "deretraction_speed", "retract_length", "retract_restart_extra"] {
        r.field(
            key,
            retract && !firmware,
            "Set retraction length above zero and disable firmware retraction to edit this setting.",
        );
    }
    let wipe = retract && b("wipe");
    r.field(
        "retract_before_wipe",
        wipe && (n("retract_after_wipe") - 100.).abs() >= 1e-4,
        "Enable retraction and wiping, and set retract after wipe below 100% to edit retract before wipe.",
    );
    r.field(
        "retract_after_wipe",
        wipe && (n("retract_before_wipe") - 100.).abs() >= 1e-4,
        "Enable retraction and wiping, and set retract before wipe below 100% to edit retract after wipe.",
    );
    r.field("wipe_distance", wipe, "Enable retraction and wiping to edit wipe distance.");
    r.field("retract_length_toolchange", true, "This setting requires multiple extruders.");
    r.field(
        "retract_restart_extra_toolchange",
        n("retract_length_toolchange") > 0.,
        "Use multiple extruders and set tool change retraction length above zero to edit this setting.",
    );
    r.field(
        "long_retractions_when_cut",
        !firmware && b("enable_long_retraction_when_cut"),
        "Disable firmware retraction and allow long retraction when cutting to use this setting.",
    );
    r.line(
        "retraction_distances_when_cut",
        b("long_retractions_when_cut"),
        "Enable long retraction when cutting to edit the retraction distance.",
    );
    r.field(
        "travel_slope",
        n("z_hop_types") as i32 != ZHopType::Normal as i32,
        "Select a Z hop type other than Normal to edit travel slope.",
    );
    r.field(
        "machine_max_acceleration_travel",
        !legacy && flavor != Some(GCodeFlavor::Klipper),
        "Travel acceleration limits are unavailable for the Marlin legacy and Klipper G-code flavors.",
    );
    r.field("machine_max_junction_deviation", marlin, "This setting requires the Marlin firmware G-code flavor.");
    let jerk = !marlin || c.floats("machine_max_junction_deviation").is_none_or(|v| v.iter().all(|&x| x == 0.));
    for key in ["machine_max_jerk_x", "machine_max_jerk_y", "machine_max_jerk_z", "machine_max_jerk_e"] {
        r.field(key, jerk, "Jerk limits are unavailable while Marlin uses nonzero junction deviation.");
    }
    r.field(
        "emit_machine_limits_to_gcode",
        legacy || marlin || reprap,
        "Emitting machine limits requires the Marlin legacy, Marlin or RepRapFirmware G-code flavor.",
    );
    for key in ["min_resonance_avoidance_speed", "max_resonance_avoidance_speed"] {
        r.field(key, b("resonance_avoidance"), "Enable resonance avoidance to edit its speed range.");
    }
    for key in [
        "input_shaping_emit",
        "input_shaping_type",
        "input_shaping_freq_x",
        "input_shaping_freq_y",
        "input_shaping_damp_x",
        "input_shaping_damp_y",
    ] {
        r.line(
            key,
            marlin || reprap,
            "This input shaping setting requires the Marlin or RepRapFirmware G-code flavor.",
        );
        if marlin || reprap {
            let emit = b("emit_machine_limits_to_gcode");
            let why = match key {
                "input_shaping_emit" => "Enable emitting machine limits to G-code to emit input shaping settings.",
                "input_shaping_freq_y" | "input_shaping_damp_y" => {
                    "Enable emitting machine limits and input shaping to G-code with the Marlin firmware G-code flavor to edit separate Y-axis values."
                }
                _ => "Enable emitting machine limits and input shaping to G-code to edit this setting.",
            };
            r.field(
                key,
                emit && (key == "input_shaping_emit" || b("input_shaping_emit") && !(reprap && key.ends_with("_y"))),
                why,
            );
        }
    }
    r
}
