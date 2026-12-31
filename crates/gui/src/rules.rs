//! ConfigManipulation::toggle_print_fff_options. The last call for a row and
//! the last call for a control are independent, including in nested groups.
use orca_config::{DynamicConfig, Value, enums::*};
use std::collections::BTreeMap;

#[derive(Default, Debug)]
pub struct Rules {
    pub hidden: BTreeMap<&'static str, bool>,
    pub disabled: BTreeMap<&'static str, bool>,
    pub corrections: Vec<(&'static str, Value)>,
}
impl Rules {
    fn field(&mut self, key: &'static str, enabled: bool) {
        self.disabled.insert(key, !enabled);
    }
    fn line(&mut self, key: &'static str, visible: bool) {
        self.hidden.insert(key, !visible);
    }
    pub fn visible(&self, key: &str) -> bool {
        !self.hidden.get(key).copied().unwrap_or(false)
    }
    pub fn enabled(&self, key: &str) -> bool {
        !self.disabled.get(key).copied().unwrap_or(false)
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
    r.field("enable_arc_fitting", !have_volumetric_extrusion_rate_slope && !is_belt_printer);
    r.line("max_volumetric_extrusion_rate_slope_segment_length", have_volumetric_extrusion_rate_slope);
    r.line("extrusion_rate_smoothing_external_perimeter_only", have_volumetric_extrusion_rate_slope);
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
        r.field(el, have_perimeters);
    }
    for el in ["inner_wall_speed", "outer_wall_speed", "small_perimeter_speed", "small_perimeter_threshold"] {
        r.field(el, have_perimeters);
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
        r.line(el, have_infill);
    }
    let pattern = e("sparse_infill_pattern");
    let have_infill_anchor =
        have_infill && pattern != InfillPattern::Concentric as i32 && pattern != InfillPattern::SpiralInset as i32;
    r.line("infill_anchor", have_infill_anchor);
    r.line("infill_anchor_max", have_infill_anchor);
    let have_combined_infill = b("infill_combination") && have_infill;
    r.line("infill_combination_max_layer_height", have_combined_infill);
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
    r.line("adaptive_infill_mode", have_adaptive_infill_pattern);
    let have_adaptive_infill =
        have_adaptive_infill_pattern && e("adaptive_infill_mode") != AdaptiveInfillMode::Disabled as i32;
    r.line("adaptive_infill_interior_density", have_adaptive_infill);
    r.line("adaptive_infill_gradient", have_adaptive_infill);
    r.line("gyroid_optimized", have_infill && pattern == InfillPattern::Gyroid as i32 && !have_adaptive_infill);
    if have_infill {
        r.field("fill_multiline", have_multiline_infill_pattern);
        if !have_multiline_infill_pattern {
            multiline = 1;
        }
        let infill_anchor = e("sparse_infill_pattern") != InfillPattern::Line as i32;
        r.field("infill_anchor_max", infill_anchor);
        let has_infill_anchors = infill_anchor && n("infill_anchor_max") > 0.;
        r.field("infill_anchor", has_infill_anchors);
    }
    let is_cross_zag = e("sparse_infill_pattern") == InfillPattern::CrossZag as i32;
    let is_locked_zig = e("sparse_infill_pattern") == InfillPattern::LockedZag as i32;
    r.line("infill_shift_step", is_cross_zag || is_locked_zig);
    for el in [
        "skeleton_infill_density",
        "skin_infill_density",
        "infill_lock_depth",
        "skin_infill_depth",
        "skin_infill_line_width",
        "skeleton_infill_line_width",
    ] {
        r.line(el, is_locked_zig);
    }
    let is_zig_zag = e("sparse_infill_pattern") == InfillPattern::ZigZag as i32;
    r.line("symmetric_infill_y_axis", is_zig_zag || is_cross_zag || is_locked_zig);
    let is_3d_honeycomb = e("sparse_infill_pattern") == InfillPattern::N3DHoneycomb as i32;
    r.line("infill_complete_top", have_infill && is_3d_honeycomb);
    let has_spiral_vase = b("spiral_mode");
    r.line("spiral_mode_smooth", has_spiral_vase);
    r.line("spiral_mode_max_xy_smoothing", has_spiral_vase && b("spiral_mode_smooth"));
    r.line("spiral_starting_flow_ratio", has_spiral_vase);
    r.line("spiral_finishing_flow_ratio", has_spiral_vase);
    let has_top_shell_layers = n("top_shell_layers") > 0. || (has_spiral_vase && n("bottom_shell_layers") > 1.);
    let has_top_shell = has_top_shell_layers && n("top_surface_density") > 0.;
    let has_bottom_shell = n("bottom_shell_layers") > 0.;
    let has_solid_infill = has_top_shell_layers || has_bottom_shell;
    r.line("sparse_infill_smooth_factor", have_infill && is_smoothable_infill_pattern(pattern, multiline));
    r.field("top_surface_pattern", has_top_shell);
    r.field("bottom_surface_pattern", has_bottom_shell);
    r.field("top_surface_density", has_top_shell_layers);
    r.field("bottom_surface_density", has_bottom_shell);
    r.field("top_layer_direction", has_top_shell);
    r.field("bottom_layer_direction", has_bottom_shell);
    r.line("top_surface_expansion", has_top_shell);
    r.line("top_surface_expansion_margin", has_top_shell);
    let has_top_surface_expansion = n("top_surface_expansion") > 0.;
    r.field("top_surface_expansion_margin", has_top_surface_expansion);
    r.line("top_surface_expansion_direction", has_top_shell);
    r.field("top_surface_expansion_direction", has_top_surface_expansion);
    let is_centered_pattern =
        |p| p == InfillPattern::ArchimedeanChords as i32 || p == InfillPattern::OctagramSpiral as i32;
    let is_top_centered = is_centered_pattern(e("top_surface_pattern"));
    let is_bottom_centered = is_centered_pattern(e("bottom_surface_pattern"));
    let has_centered_surface = (has_top_shell && is_top_centered) || (has_bottom_shell && is_bottom_centered);
    r.line("center_of_surface_pattern", has_centered_surface);
    r.line("separated_infills", is_separable_infill_pattern(pattern));
    let is_centered_fill = |p| {
        p == InfillPattern::Concentric as i32
            || p == InfillPattern::SpiralInset as i32
            || p == InfillPattern::ArchimedeanChords as i32
            || p == InfillPattern::OctagramSpiral as i32
    };
    r.line("top_surface_fill_order", has_top_shell && is_centered_fill(e("top_surface_pattern")));
    r.line("bottom_surface_fill_order", has_bottom_shell && is_centered_fill(e("bottom_surface_pattern")));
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
        r.field(el, have_infill || has_solid_infill);
    }
    for el in ["sparse_infill_speed", "bridge_speed", "internal_bridge_speed"] {
        r.field(el, have_infill || has_solid_infill);
    }
    r.field("top_shell_thickness", !has_spiral_vase && has_top_shell_layers);
    r.field("bottom_shell_thickness", has_bottom_shell);
    r.field("gap_infill_speed", have_perimeters);
    r.field("top_surface_line_width", has_top_shell);
    r.field("top_surface_speed", has_top_shell);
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
        r.field(el, have_default_acceleration);
    }
    r.line("default_junction_deviation", e("gcode_flavor") == GCodeFlavor::MarlinFirmware as i32);
    if machine_supports_junction_deviation {
        r.field("default_junction_deviation", true);
        r.field("default_jerk", false);
        for el in [
            "outer_wall_jerk",
            "inner_wall_jerk",
            "initial_layer_jerk",
            "initial_layer_travel_jerk",
            "top_surface_jerk",
            "travel_jerk",
            "infill_jerk",
        ] {
            r.line(el, false);
        }
    } else {
        r.field("default_junction_deviation", false);
        r.field("default_jerk", true);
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
            r.line(el, true);
            r.field(el, have_default_jerk);
        }
    }
    let have_skirt = n("skirt_loops") > 0. && !is_belt_printer;
    r.field("skirt_height", have_skirt && e("draft_shield") != DraftShield::Enabled as i32);
    r.line("single_loop_draft_shield", have_skirt);
    for el in ["skirt_type", "min_skirt_length", "skirt_distance", "skirt_start_angle", "skirt_speed", "draft_shield"] {
        r.field(el, have_skirt);
    }
    if is_belt_printer {
        r.field("skirt_loops", false);
        r.field("skirt_height", false);
    }
    let have_brim = e("brim_type") != BrimType::NoBrim as i32;
    r.field("brim_object_gap", have_brim);
    r.field("brim_use_efc_outline", have_brim && !is_belt_tilted);
    r.field("combine_brims", have_brim && !is_belt_tilted);
    let have_brim_width =
        have_brim && e("brim_type") != BrimType::AutoBrim as i32 && e("brim_type") != BrimType::Painted as i32;
    r.field("brim_width", have_brim_width || (have_brim && is_belt_tilted));
    r.field("brim_flow_ratio", have_brim);
    for el in ["leading_brim_length", "extra_brim_width"] {
        r.line(el, is_belt_tilted);
        r.field(el, is_belt_tilted && have_brim);
    }
    r.field("outer_wall_filament_id", have_perimeters || have_brim);
    r.field("inner_wall_filament_id", have_perimeters || have_brim);
    let brim_type = e("brim_type");
    let have_auto_brim_ear = brim_type == BrimType::Ear as i32 && !is_belt_tilted;
    let have_painted_brim_ear = brim_type == BrimType::Painted as i32 && !is_belt_tilted;
    let brim_width = n("brim_width");
    r.field("brim_ears_max_angle", brim_width > 0.0);
    r.field("brim_ears_detection_length", brim_width > 0.0);
    r.field("brim_ears_outer_only", have_painted_brim_ear || brim_width > 0.0);
    r.line("brim_ears_max_angle", have_auto_brim_ear);
    r.line("brim_ears_detection_length", have_auto_brim_ear);
    r.line("brim_ears_outer_only", have_auto_brim_ear || have_painted_brim_ear);
    r.line(
        "elefant_foot_compensation_layers",
        n("elefant_foot_compensation") > 0. || n("elefant_foot_layers_density") < 100.,
    );
    let have_raft = n("raft_layers") > 0. && !is_belt_printer;
    if is_belt_printer {
        r.field("raft_layers", false);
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
        r.field(el, have_support_material);
    }
    r.field("support_threshold_angle", have_support_material && is_auto(support_type));
    r.field(
        "support_threshold_overlap",
        n("support_threshold_angle") == 0. && have_support_material && is_auto(support_type),
    );
    let support_is_tree = b("enable_support") && is_tree(support_type);
    let support_is_organic = support_is_tree
        && (support_style == SupportMaterialStyle::TreeOrganic as i32
            || support_style == SupportMaterialStyle::Default as i32);
    let support_is_normal_tree = support_is_tree && !support_is_organic;
    r.line("support_threshold_overlap", !support_is_tree);
    for el in [
        "tree_support_branch_angle",
        "tree_support_branch_distance",
        "tree_support_branch_diameter",
        "tree_support_auto_brim",
        "tree_support_brim_width",
    ] {
        r.line(el, support_is_normal_tree);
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
        r.line(el, support_is_organic);
    }
    r.line("independent_support_layer_height", have_support_material && !support_is_organic);
    r.field("tree_support_brim_width", support_is_tree && !b("tree_support_auto_brim"));
    r.line("max_bridge_length", support_is_tree);
    r.line("bridge_no_support", !support_is_tree);
    r.line("support_critical_regions_only", is_auto(support_type) && support_is_tree);
    for el in ["support_interface_filament", "support_interface_loop_pattern", "support_bottom_interface_spacing"] {
        r.field(el, have_support_material && have_support_interface);
    }
    let can_ironing_support = have_raft || (have_support_material && n("support_interface_top_layers") > 0.);
    r.field("support_ironing", can_ironing_support);
    let has_support_ironing = can_ironing_support && b("support_ironing");
    for el in ["support_ironing_pattern", "support_ironing_flow", "support_ironing_spacing"] {
        r.line(el, has_support_ironing);
    }
    r.field("support_interface_spacing", have_support_material && have_support_interface && !has_support_ironing);
    for el in ["small_support_perimeter_speed", "small_support_perimeter_threshold"] {
        r.field(el, b("enable_support"));
    }
    r.field("inner_wall_line_width", have_perimeters || have_skirt || have_brim);
    r.field("support_filament", have_support_material || have_skirt);
    r.line("raft_contact_distance", have_raft && !have_support_soluble);
    r.line("raft_expansion", have_raft);
    r.field(
        "raft_expansion",
        !(is_tree(support_type)
            && (support_style == SupportMaterialStyle::TreeSlim as i32
                || support_style == SupportMaterialStyle::TreeStrong as i32
                || support_style == SupportMaterialStyle::TreeHybrid as i32)),
    );
    r.field("raft_first_layer_density", have_support_material);
    r.field(
        "raft_first_layer_expansion",
        have_support_material
            && ((!support_is_normal_tree || support_style == SupportMaterialStyle::TreeHybrid as i32) || have_raft),
    );
    let has_ironing = e("ironing_type") != IroningType::NoIroning as i32;
    for el in
        ["ironing_pattern", "ironing_flow", "ironing_spacing", "ironing_angle", "ironing_inset", "ironing_angle_fixed"]
    {
        r.line(el, has_ironing);
    }
    let has_rectilinear_ironing = e("ironing_pattern") == InfillPattern::Rectilinear as i32;
    for el in ["ironing_angle", "ironing_angle_fixed"] {
        r.field(el, has_ironing && has_rectilinear_ironing);
    }
    r.line("ironing_speed", has_ironing || has_support_ironing);
    let has_zaa = b("zaa_enabled");
    for el in ["zaa_minimize_perimeter_height", "zaa_min_z", "zaa_dont_alternate_fill_direction", "ironing_expansion"] {
        r.line(el, has_zaa);
    }
    let have_sequential_printing = e("print_sequence") == PrintSequence::ByObject as i32;
    r.field("print_order", !have_sequential_printing);
    r.field("single_extruder_multi_material", !bambu);
    let semm = b("single_extruder_multi_material");
    let supports_wipe_tower_2 = !bambu && e("wipe_tower_type") == WipeTowerType::Type2 as i32;
    r.field("ooze_prevention", !semm);
    let have_ooze_prevention = b("ooze_prevention");
    r.line("standby_temperature_delta", have_ooze_prevention);
    r.line("preheat_time", have_ooze_prevention);
    let preheat_steps = n("preheat_steps");
    r.line("preheat_steps", have_ooze_prevention && (preheat_steps > 0.));
    let have_prime_tower = b("enable_prime_tower");
    let have_belt_purge_tower = is_belt_printer && has("enable_belt_purge_tower") && b("enable_belt_purge_tower");
    r.line("belt_purge_tower_width", have_belt_purge_tower);
    for el in [
        "prime_tower_width",
        "prime_tower_brim_width",
        "prime_tower_skip_points",
        "wipe_tower_wall_type",
        "prime_tower_infill_gap",
        "prime_tower_enable_framework",
        "enable_tower_interface_features",
    ] {
        r.line(el, have_prime_tower && !is_belt_printer);
    }
    r.line(
        "enable_tower_interface_cooldown_during_tower",
        have_prime_tower && !is_belt_printer && b("enable_tower_interface_features"),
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
        r.line(el, have_prime_tower && supports_wipe_tower_2 && !is_belt_printer);
    }
    r.line("wipe_tower_no_sparse_layers", have_prime_tower && !is_belt_printer);
    r.line(
        "wipe_tower_sparse_layers_combination",
        have_prime_tower && !is_belt_printer && !b("wipe_tower_no_sparse_layers"),
    );
    let wipe_tower_wall_type = e("wipe_tower_wall_type");
    let have_rib_wall = (wipe_tower_wall_type == WipeTowerWallType::Rib as i32) && have_prime_tower && !is_belt_printer;
    r.line(
        "wipe_tower_cone_angle",
        have_prime_tower
            && supports_wipe_tower_2
            && !is_belt_printer
            && wipe_tower_wall_type == WipeTowerWallType::Cone as i32,
    );
    r.line("wipe_tower_extra_rib_length", have_rib_wall);
    r.line("wipe_tower_rib_width", have_rib_wall);
    r.line("wipe_tower_fillet_wall", have_rib_wall);
    r.field("prime_tower_width", have_prime_tower && !have_rib_wall && !is_belt_printer);
    r.line(
        "single_extruder_multi_material_priming",
        !semm && have_prime_tower && supports_wipe_tower_2 && !is_belt_printer,
    );
    let use_cyclic_ordering = e("toolchange_ordering") == ToolChangeOrderingType::Cyclic as i32;
    r.line("toolchange_cyclic_order", use_cyclic_ordering);
    r.line("toolchange_cyclic_first_layer", use_cyclic_ordering);
    r.line("prime_volume", have_prime_tower && (!purge_in_primetower || !semm));
    r.field("prime_volume", supports_wipe_tower_2);
    for el in ["flush_into_infill", "flush_into_support", "flush_into_objects"] {
        r.field(el, have_prime_tower);
    }
    let have_avoid_crossing_perimeters = b("reduce_crossing_wall");
    r.line("max_travel_detour_distance", have_avoid_crossing_perimeters);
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
        r.line(el, has_set_other_flow_ratios);
    }
    let has_overhang_speed = b("enable_overhang_speed");
    for el in ["overhang_1_4_speed", "overhang_2_4_speed", "overhang_3_4_speed", "overhang_4_4_speed"] {
        r.line(el, has_overhang_speed);
    }
    r.line("slowdown_for_curled_perimeters", has_overhang_speed);
    r.line("flush_into_objects", !is_global_config);
    r.line("support_interface_not_for_body", b("support_interface_filament") && !b("support_filament"));
    let has_fuzzy_skin = e("fuzzy_skin") != FuzzySkinType::DisabledFuzzy as i32;
    for el in [
        "fuzzy_skin_mode",
        "fuzzy_skin_noise_type",
        "fuzzy_skin_point_distance",
        "fuzzy_skin_thickness",
        "fuzzy_skin_first_layer",
    ] {
        r.line(el, has_fuzzy_skin);
    }
    let fuzzy_skin_noise_type = e("fuzzy_skin_noise_type");
    let is_ripple = fuzzy_skin_noise_type == NoiseType::Ripple as i32;
    r.line("fuzzy_skin_scale", fuzzy_skin_noise_type != NoiseType::Classic as i32 && has_fuzzy_skin && !is_ripple);
    r.line(
        "fuzzy_skin_octaves",
        fuzzy_skin_noise_type != NoiseType::Classic as i32
            && fuzzy_skin_noise_type != NoiseType::Voronoi as i32
            && has_fuzzy_skin
            && !is_ripple,
    );
    r.line(
        "fuzzy_skin_persistence",
        (fuzzy_skin_noise_type == NoiseType::Perlin as i32 || fuzzy_skin_noise_type == NoiseType::Billow as i32)
            && has_fuzzy_skin
            && !is_ripple,
    );
    r.line("fuzzy_skin_ripples_per_layer", is_ripple && has_fuzzy_skin);
    r.line("fuzzy_skin_ripple_offset", is_ripple && has_fuzzy_skin);
    r.line("fuzzy_skin_layers_between_ripple_offset", is_ripple && has_fuzzy_skin);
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
        r.line(el, have_arachne);
    }
    r.field("detect_thin_wall", !have_arachne);
    let is_role_based_wipe_speed = b("role_based_wipe_speed");
    r.field("wipe_speed", !is_role_based_wipe_speed);
    let have_wipe_inward = b("wipe_inward");
    r.line("wipe_inward_distance", have_wipe_inward);
    for el in ["accel_to_decel_enable", "accel_to_decel_factor"] {
        r.line(el, gcf_is_klipper);
    }
    if gcf_is_klipper {
        r.field("accel_to_decel_factor", b("accel_to_decel_enable"));
    }
    r.line("exclude_object_tolerance", gcf_is_klipper && b("exclude_object"));
    let have_make_overhang_printable = b("make_overhang_printable");
    r.line("make_overhang_printable_angle", have_make_overhang_printable);
    r.line("make_overhang_printable_hole_size", have_make_overhang_printable);
    r.line("only_one_wall_first_layer", has_bottom_shell);
    r.line("only_one_wall_top", has_top_shell_layers);
    r.line(
        "min_width_top_surface",
        (has_top_shell_layers && b("only_one_wall_top")) || ((n("min_length_factor") > 0.5) && have_arachne),
    );
    for el in ["hole_to_polyhole_threshold", "hole_to_polyhole_twisted", "hole_to_polyhole_max_edges"] {
        r.line(el, b("hole_to_polyhole"));
    }
    let has_detect_overhang_wall = b("detect_overhang_wall");
    let has_overhang_reverse = b("overhang_reverse");
    let allow_overhang_reverse = !has_spiral_vase;
    r.line("unsupported_wall_last", has_detect_overhang_wall);
    r.line("overhang_reverse", allow_overhang_reverse);
    r.line("overhang_reverse_internal_only", allow_overhang_reverse && has_overhang_reverse);
    let has_overhang_reverse_internal_only = b("overhang_reverse_internal_only");
    r.line(
        "overhang_reverse_threshold",
        has_detect_overhang_wall
            && allow_overhang_reverse
            && has_overhang_reverse
            && !has_overhang_reverse_internal_only,
    );
    r.line("timelapse_type", bambu);
    let have_small_area_infill_flow_compensation = b("small_area_infill_flow_compensation");
    r.line("small_area_infill_flow_compensation_model", have_small_area_infill_flow_compensation);
    r.field("seam_slope_type", !has_spiral_vase && !is_belt_printer);
    let has_seam_slope = !has_spiral_vase && !is_belt_printer && e("seam_slope_type") != SeamScarfType::None as i32;
    r.line("seam_slope_conditional", has_seam_slope);
    r.line("seam_slope_start_height", has_seam_slope);
    r.line("seam_slope_entire_loop", has_seam_slope);
    r.line("seam_slope_min_length", has_seam_slope);
    r.line("seam_slope_steps", has_seam_slope);
    r.line("seam_slope_inner_walls", has_seam_slope);
    r.line("scarf_joint_speed", has_seam_slope);
    r.line("scarf_joint_flow_ratio", has_seam_slope);
    r.field("seam_slope_min_length", !b("seam_slope_entire_loop"));
    r.line("scarf_angle_threshold", has_seam_slope && b("seam_slope_conditional"));
    r.line("scarf_overhang_threshold", has_seam_slope && b("seam_slope_conditional"));
    let use_beam_interlocking = b("interlocking_beam");
    r.line("mmu_segmented_region_interlocking_depth", !use_beam_interlocking);
    r.line("interlocking_beam_width", use_beam_interlocking);
    r.line("interlocking_orientation", use_beam_interlocking);
    r.line("interlocking_beam_layer_count", use_beam_interlocking);
    r.line("interlocking_depth", use_beam_interlocking);
    r.line("interlocking_boundary_avoidance", use_beam_interlocking);
    let lattice_options = e("sparse_infill_pattern") == InfillPattern::LateralLattice as i32;
    for el in ["lateral_lattice_angle_1", "lateral_lattice_angle_2"] {
        r.line(el, lattice_options);
    }
    let lightning_options = e("sparse_infill_pattern") == InfillPattern::Lightning as i32 && have_infill;
    for el in ["lightning_overhang_angle", "lightning_prune_angle", "lightning_straightening_angle"] {
        r.line(el, lightning_options);
    }
    let fill_adaptive = pattern == InfillPattern::AdaptiveCubic as i32 || pattern == InfillPattern::SupportCubic as i32;
    r.field("sparse_infill_rotate_template", !fill_adaptive);
    r.field("infill_direction", string("sparse_infill_rotate_template").is_empty() && !fill_adaptive);
    r.field("solid_infill_direction", string("solid_infill_rotate_template").is_empty());
    r.line("infill_overhang_angle", e("sparse_infill_pattern") == InfillPattern::LateralHoneycomb as i32);
    r.line("enable_wrapping_detection", wrapping);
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
    for key in ["overhang_fan_speed", "overhang_fan_threshold", "internal_bridge_fan_speed"] {
        r.field(key, cooling("enable_overhang_bridge_fan"));
    }
    r.field("dont_slow_down_outer_wall", cooling("slow_down_for_layer_cooling"));
    let initial = number(c, "close_fan_the_first_x_layers", 0) <= 0.;
    r.line("initial_layer_fan_speed", initial);
    if !initial
        && let Some(values) = c.ints("initial_layer_fan_speed")
        && values.iter().any(|&v| v != -1)
    {
        r.corrections.push(("initial_layer_fan_speed", Value::Ints(vec![-1; values.len()])));
    }
    r.line("additional_cooling_fan_speed", b("auxiliary_fan"));
    // The overrides for cutting show only where the printer leaves them to the filament.
    let cut = c.int("enable_long_retraction_when_cut") == Some(2);
    r.line("filament_long_retractions_when_cut", cut);
    r.line("filament_retraction_distances_when_cut", cut && b("filament_long_retractions_when_cut"));
    let filter = b("support_air_filtration");
    r.line("activate_air_filtration", filter);
    for (key, speed) in [
        ("activate_air_filtration_during_print", "during_print_exhaust_fan_speed"),
        ("activate_air_filtration_on_completion", "complete_print_exhaust_fan_speed"),
    ] {
        r.line(speed, filter);
        if filter {
            r.field(key, cooling("activate_air_filtration"));
            r.field(speed, cooling("activate_air_filtration") && cooling(key));
        }
    }
    let pa = b("enable_pressure_advance");
    for key in ["pressure_advance", "adaptive_pressure_advance", "adaptive_pressure_advance_overhangs"] {
        r.field(key, pa);
    }
    for key in
        ["adaptive_pressure_advance_overhangs", "adaptive_pressure_advance_model", "adaptive_pressure_advance_bridges"]
    {
        r.line(key, pa && b("adaptive_pressure_advance"));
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
        r.line(key, bambu || b("support_multi_bed_types") || bed == BedType::Default || bed == kind);
    }
    r.line("pellet_flow_coefficient", b("pellet_modded_printer"));
    r.line("filament_diameter", !b("pellet_modded_printer"));
    r.line("activate_chamber_temp_control", b("support_chamber_temp_control"));
    let coefficients = c.strings("volumetric_speed_coefficients").and_then(|v| v.get(i).or(v.first()));
    r.field("filament_adaptive_volumetric_speed", coefficients.is_none_or(|s| s != "0 0 0 0 0 0"));
    let type1 = bambu || c.enumeration("wipe_tower_type") == Some(WipeTowerType::Type1);
    r.line("filament_prime_volume", type1);
    r.line(
        "filament_prime_volume_nc",
        type1 && c.ints("extruder_max_nozzle_count").is_some_and(|v| v.iter().any(|&n| n > 1 && n != i32::MAX)),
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
        r.field(key, !bambu);
    }
    for key in ["filament_multitool_ramming_volume", "filament_multitool_ramming_flow"] {
        r.field(key, b("filament_multitool_ramming"));
    }
    let multi = bambu && c.floats("nozzle_diameter").is_some_and(|v| v.len() > 1);
    r.line("long_retractions_when_ec", multi);
    r.line("retraction_distances_when_ec", multi && b("long_retractions_when_ec"));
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
        r.line(key, bambu);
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
        r.line(key, !bambu);
    }
    r.line("enable_power_loss_recovery", bambu || marlin);
    for key in ["build_plate_tilt_x", "build_plate_tilt_y"] {
        r.field(key, !belt);
    }
    for key in [
        "belt_printer_infinite_y",
        "belt_slice_rotation_angle",
        "belt_slice_rotation",
        "gcode_remap_x",
        "gcode_remap_y",
        "gcode_remap_z",
        "belt_support_floor_offset",
        "enable_belt_purge_tower",
    ] {
        r.line(key, belt);
    }
    r.field("belt_slice_rotation_angle", belt && c.enumeration("belt_slice_rotation") != Some(BeltRotationAxis::None));
    r.line("belt_frame_tilt_decouple", belt && expert);
    r.line("belt_frame_tilt_angle", belt && expert && b("belt_frame_tilt_decouple"));
    r.line("parallel_printheads_count", b("support_parallel_printheads"));
    r.field("bed_exclude_area", true);
    let per = count > 1 && c.enumeration("bed_exclude_volume_mode") == Some(BedExcludeVolumeMode::PerExtruder);
    r.line("bed_exclude_volume_mode", count > 1);
    r.line("bed_exclude_volumes", !per);
    r.line("extruder_bed_exclude_volumes", per);
    r.line("fan_direction", b("auxiliary_fan"));
    r.line("support_air_filtration", !b("support_cooling_filter"));
    r.line("cooling_filter_enabled", b("support_cooling_filter"));
    r.line("wrapping_detection_gcode", wrapping);
    let type2 = !bambu && c.enumeration("wipe_tower_type") == Some(WipeTowerType::Type2);
    r.line("wipe_tower_type", !bambu && !belt);
    for key in [
        "enable_filament_ramming",
        "cooling_tube_retraction",
        "cooling_tube_length",
        "parking_pos_retraction",
        "extra_loading_move",
        "high_current_on_filament_swap",
    ] {
        r.field(key, type2);
    }
    let semm = b("single_extruder_multi_material");
    if !semm && b("manual_filament_change") {
        r.corrections.push(("manual_filament_change", Value::Bool(false)));
    }
    r.field("extruders_count", !semm);
    r.field("manual_filament_change", semm);
    r.field("purge_in_prime_tower", semm && type2);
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
        r.field(key, b("is_imex"));
    }
    for key in ["tool_change_on_wipe_tower", "wait_for_temp_on_wipe_tower"] {
        r.field(key, !semm && type2 && count > 1);
    }
    for key in ["extruder_printable_area", "extruder_printable_height"] {
        r.field(key, false);
        r.line(key, count == 2);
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
        r.field(key, retract);
    }
    for key in ["retract_lift_above", "retract_lift_below", "retract_lift_enforce"] {
        r.field(key, retract && n("z_hop") > 0.);
    }
    for key in ["retraction_speed", "deretraction_speed", "retract_length", "retract_restart_extra"] {
        r.field(key, retract && !firmware);
    }
    let wipe = retract && b("wipe");
    r.field("retract_before_wipe", wipe && (n("retract_after_wipe") - 100.).abs() >= 1e-4);
    r.field("retract_after_wipe", wipe && (n("retract_before_wipe") - 100.).abs() >= 1e-4);
    r.field("wipe_distance", wipe);
    r.field("retract_length_toolchange", true);
    r.field("retract_restart_extra_toolchange", n("retract_length_toolchange") > 0.);
    r.field("long_retractions_when_cut", !firmware && b("enable_long_retraction_when_cut"));
    r.line("retraction_distances_when_cut", b("long_retractions_when_cut"));
    r.field("travel_slope", n("z_hop_types") as i32 != ZHopType::Normal as i32);
    r.field("machine_max_acceleration_travel", !legacy && flavor != Some(GCodeFlavor::Klipper));
    r.field("machine_max_junction_deviation", marlin);
    let jerk = !marlin || c.floats("machine_max_junction_deviation").is_none_or(|v| v.iter().all(|&x| x == 0.));
    for key in ["machine_max_jerk_x", "machine_max_jerk_y", "machine_max_jerk_z", "machine_max_jerk_e"] {
        r.field(key, jerk);
    }
    r.field("emit_machine_limits_to_gcode", legacy || marlin || reprap);
    for key in ["min_resonance_avoidance_speed", "max_resonance_avoidance_speed"] {
        r.field(key, b("resonance_avoidance"));
    }
    for key in [
        "input_shaping_emit",
        "input_shaping_type",
        "input_shaping_freq_x",
        "input_shaping_freq_y",
        "input_shaping_damp_x",
        "input_shaping_damp_y",
    ] {
        r.line(key, marlin || reprap);
        if marlin || reprap {
            let emit = b("emit_machine_limits_to_gcode");
            r.field(
                key,
                emit && (key == "input_shaping_emit" || b("input_shaping_emit") && !(reprap && key.ends_with("_y"))),
            );
        }
    }
    r
}
