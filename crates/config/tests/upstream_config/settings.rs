use super::{deserialize, strict, strings};
use orca_config::{
    ConfigError, DynamicConfig, FloatOrPercent, OptionType, SubstitutionContext, SubstitutionRule, Value,
    defs::{DefaultValue, PRINT_CONFIG},
    enums::{
        AdaptiveInfillGradient, AdaptiveInfillMode, ArcFittingMode, ConfigEnum, ImexToolLayout, ImexVizTheme,
        PrintSequence, PrinterTechnology,
    },
};

// test_config.cpp:41
#[test]
fn validates_widths_and_wall_counts() {
    let mut config = DynamicConfig::full_print_config();
    deserialize(&mut config, "outer_wall_line_width", "250%");
    assert!(config.validate(false).is_empty());
    let mut invalid_width = config.clone();
    invalid_width.set("outer_wall_line_width", Value::Int(-10)).unwrap();
    assert!(!invalid_width.validate(false).is_empty());
    config.set("wall_loops", Value::Int(-10)).unwrap();
    assert!(!config.validate(false).is_empty());
}

// test_config.cpp:66
#[test]
fn reads_and_writes_typed_options() {
    let mut config = DynamicConfig::full_print_config();
    let comments = "gcode_comments";
    assert!(matches!(config.set(comments, Value::String("Z".into())), Err(ConfigError::BadType(_))));
    assert_eq!(config.bool(comments), Some(false));
    assert!(matches!(config.set(comments, Value::Int(1)), Err(ConfigError::BadType(_))));
    let mut parsed = config.clone();
    deserialize(&mut parsed, comments, "1");
    assert_eq!(parsed.bool(comments), Some(true));
    config.set(comments, Value::Bool(true)).unwrap();
    assert_eq!(config.bool(comments), Some(true));

    assert_eq!(config.float("layer_height"), Some(0.2));
    assert_eq!(config.int("raft_layers"), Some(0));
    assert_eq!(config.bool("reduce_crossing_wall"), Some(false));
    config.set("layer_height", Value::Float(0.4)).unwrap();
    assert_eq!(config.float("layer_height"), Some(0.4));
    deserialize(&mut config, "raft_layers", "20");
    assert_eq!(config.int("raft_layers"), Some(20));
    config.set("raft_layers", Value::Int(100)).unwrap();
    assert_eq!(config.int("raft_layers"), Some(100));
    assert!(matches!(config.set("top_shell_layers", Value::Float(5.5)), Err(ConfigError::BadType(_))));

    let bridge = "max_bridge_length";
    for (input, expected) in [(Value::Int(10), 10.), (Value::Float(5.5), 5.5)] {
        config.set(bridge, input).unwrap();
        assert_eq!(config.float(bridge), Some(expected));
    }
    assert!(matches!(config.set_deserialize(bridge, "zzzz", &mut strict()), Err(ConfigError::BadValue(_))));
    assert_eq!(config.float(bridge), Some(5.5));

    for (input, expected) in
        [(Value::String("100".into()), "100"), (Value::Int(100), "100"), (Value::Float(100.5), "100.5")]
    {
        config.set("machine_end_gcode", input).unwrap();
        assert_eq!(config.string("machine_end_gcode"), Some(expected));
    }

    let width = "initial_layer_line_width";
    let check_width = |config: &DynamicConfig, expected, is_percent| {
        let Value::FloatOrPercent(FloatOrPercent { value, percent }) = config.get(width).unwrap().value else {
            panic!("expected a float or percent");
        };
        assert_eq!(value, expected);
        assert_eq!(percent, is_percent);
    };
    for (input, percent) in [("100%", true), ("100", false)] {
        deserialize(&mut config, width, input);
        check_width(&config, 100., percent);
    }
    for (input, expected) in [(Value::Int(100), 100.), (Value::Float(100.5), 100.5)] {
        config.set(width, input).unwrap();
        check_width(&config, expected, false);
    }

    let vitrification = "temperature_vitrification";
    deserialize(&mut config, vitrification, "10,20");
    assert_eq!(config.ints(vitrification).unwrap(), [10, 20]);
    config.insert(vitrification, Value::Ints(vec![10, 20]));
    assert_eq!(config.ints(vitrification).unwrap(), [10, 20]);

    let unknown = "deadbeef_invalid_option";
    for value in [Value::Int(1), Value::Float(1.), Value::String("1".into()), Value::Bool(true)] {
        assert_eq!(config.set(unknown, value), Err(ConfigError::UnknownOption(unknown.into())));
    }
    assert!(config.get(unknown).is_none());
    assert!(config.get_or_create(unknown).is_none());
    assert_eq!(config.string(unknown), None);
    assert_eq!(config.float(unknown), None);
    assert_eq!(config.int(unknown), None);
    assert_eq!(config.bool(unknown), None);
}

// test_config.cpp:309
#[test]
fn copied_enum_list_defaults_keep_their_names() {
    let mut config = DynamicConfig::full_print_config();
    assert_eq!(config.get("z_hop_types").unwrap().serialize().unwrap(), "Slope Lift");
    deserialize(&mut config, "z_hop_types", "Normal Lift");
    assert_eq!(config.get("z_hop_types").unwrap().serialize().unwrap(), "Normal Lift");
}

// test_config.cpp:896
#[test]
fn multi_nozzle_and_preheat_options_have_the_expected_types_and_defaults() {
    use OptionType::{Bool, Float, Floats, Ints};
    let config = DynamicConfig::full_print_config();
    for (key, kind, nullable) in [
        ("extruder_max_nozzle_count", Ints, true),
        ("enable_pre_heating", Bool, false),
        ("hotend_cooling_rate", Floats, true),
        ("hotend_heating_rate", Floats, true),
        ("machine_hotend_change_time", Float, false),
        ("machine_prepare_compensation_time", Float, false),
        ("filament_pre_cooling_temperature", Ints, true),
        ("filament_pre_cooling_temperature_nc", Ints, true),
        ("filament_preheat_temperature_delta", Floats, true),
        ("filament_retract_length_nc", Floats, true),
        ("filament_change_length_nc", Floats, false),
        ("filament_prime_volume_nc", Floats, false),
        ("filament_ramming_travel_time", Floats, true),
        ("filament_ramming_travel_time_nc", Floats, true),
        ("filament_ramming_volumetric_speed", Floats, true),
        ("filament_ramming_volumetric_speed_nc", Floats, true),
    ] {
        let option = config.get(key).unwrap_or_else(|| panic!("missing {key}"));
        assert_eq!(option.option_type(), kind, "{key}");
        assert_eq!(option.nullable, nullable, "{key}");
    }
    assert_eq!(config.ints("extruder_max_nozzle_count").unwrap(), [1]);
    assert_eq!(config.bool("enable_pre_heating"), Some(false));
    assert_eq!(config.floats("filament_retract_length_nc").unwrap(), [10.]);
    assert_eq!(config.floats("filament_prime_volume_nc").unwrap(), [60.]);
    assert_eq!(config.ints("filament_pre_cooling_temperature_nc").unwrap(), [0]);
    assert_eq!(config.floats("filament_ramming_volumetric_speed").unwrap(), [-1.]);
}

// test_config.cpp:1414
#[test]
fn empty_filament_vectors_are_absent() {
    for (types, support, ids, expected) in [
        (&[][..], &[][..], &[][..], ("", "")),
        (&["PETG"], &[], &[], ("PETG", "PETG")),
        (&["PLA"], &[1], &[], ("PLA-S", "Sup.PLA")),
        (&["PETG"], &[1], &["GFS00"], ("PLA-S", "Sup.PLA")),
    ] {
        let mut config = DynamicConfig::default();
        config.insert("filament_type", Value::Strings(strings(types)));
        config.insert("filament_is_support", Value::Bools(support.to_vec()));
        config.insert("filament_id", Value::Strings(strings(ids)));
        assert_eq!(config.get_filament_type(0), expected);
    }
}

fn spacing(technology: Option<PrinterTechnology>, sequence: Option<PrintSequence>, radius: Option<f64>) -> f64 {
    let mut config = DynamicConfig::default();
    if let Some(technology) = technology {
        config.insert("printer_technology", Value::Enum(technology.to_i32()));
    }
    if let Some(sequence) = sequence {
        config.insert("print_sequence", Value::Enum(sequence.to_i32()));
    }
    if let Some(radius) = radius {
        config.insert("extruder_clearance_radius", Value::Float(radius));
    }
    config.min_object_distance()
}

// test_config.cpp:1466
#[test]
fn spacing_depends_on_print_sequence_and_technology() {
    use PrintSequence::{ByLayer, ByObject};
    use PrinterTechnology::{Fff, Sla};
    for (technology, sequence, radius, expected) in [
        (Fff, ByObject, 12., 12.),
        (Fff, ByObject, 6., 6.),
        (Fff, ByObject, 4., 6.),
        (Fff, ByLayer, 12., 6.),
        (Sla, ByObject, 12., 6.),
        (Sla, ByLayer, 12., 6.),
    ] {
        assert!((spacing(Some(technology), Some(sequence), Some(radius)) - expected).abs() <= 1e-9);
    }
}

// test_config.cpp:1493
#[test]
fn spacing_handles_missing_options() {
    let fff = Some(PrinterTechnology::Fff);
    let sequential = Some(PrintSequence::ByObject);
    for (tech, seq, radius, expected) in [
        (fff, sequential, None, 0.),
        (fff, None, Some(12.), 0.),
        (None, None, None, 0.),
        (None, sequential, Some(12.), 12.),
    ] {
        assert!((spacing(tech, seq, radius) - expected).abs() <= 1e-9);
    }
}

// test_config.cpp:1522
#[test]
fn arc_fitting_migrates_boolean_values() {
    for (input, mode) in [
        ("0", ArcFittingMode::Disabled),
        ("false", ArcFittingMode::Disabled),
        ("1", ArcFittingMode::Enabled),
        ("true", ArcFittingMode::Enabled),
        ("sparse_infill", ArcFittingMode::SparseInfill),
    ] {
        let mut config = DynamicConfig::default();
        deserialize(&mut config, "enable_arc_fitting", input);
        assert_eq!(config.enumeration("enable_arc_fitting"), Some(mode), "{input}");
    }
}

// test_config.cpp:1537
#[test]
fn adaptive_tpms_keys_migrate_without_substitution() {
    let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
    let mut config = DynamicConfig::default();
    for (key, value) in
        [("tpms_adaptive", "stepped_shells"), ("tpms_interior_density", "12%"), ("tpms_adaptive_gradient", "quadratic")]
    {
        config.set_deserialize(key, value, &mut context).unwrap();
    }
    assert_eq!(config.enumeration("adaptive_infill_mode"), Some(AdaptiveInfillMode::SteppedShells));
    assert!(matches!(config.get("adaptive_infill_interior_density").unwrap().value, Value::Percent(12.)));
    assert_eq!(config.enumeration("adaptive_infill_gradient"), Some(AdaptiveInfillGradient::Quadratic));
    assert!(context.substitutions.is_empty());
}

// test_config.cpp:1550
#[test]
fn normalize_keeps_feature_filaments_on_default() {
    let mut config = DynamicConfig::default();
    config.insert("sparse_infill_filament_id", Value::Int(2));
    config.insert("internal_solid_filament_id", Value::Int(0));
    config.insert("top_surface_filament_id", Value::Int(3));
    config.normalize_fdm(0);
    assert_eq!(config.int("internal_solid_filament_id"), Some(0));
    assert!(!config.has("bottom_surface_filament_id"));
}

// test_config.cpp:1560
#[test]
fn silent_mode_is_absent_from_defaults_and_reported_when_loaded() {
    assert!(!DynamicConfig::full_print_config().has("silent_mode"));
    let mut config = DynamicConfig::default();
    let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
    config.set_deserialize("silent_mode", "0", &mut context).unwrap();
    assert!(!config.has("silent_mode"));
    assert_eq!(context.unrecognized_keys, ["silent_mode"]);
}

// test_config.cpp:1573
#[test]
fn imex_legacy_keys_keep_their_values() {
    let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
    let mut era1 = DynamicConfig::default();
    for (key, value) in [
        ("is_ixex", "1"),
        ("ixex_gantry_count", "2"),
        ("ixex_tools_per_gantry", "2"),
        ("ixex_carriage_width_x", "12.5"),
        ("ixex_carriage_width_y", "7.25"),
        ("ixex_carriage_margin", "1.5"),
        ("ixex_tool_layout", "front-right"),
        ("ixex_viz_theme", "deuteranopia"),
        ("ixex_parallel_mode", "copy"),
        ("ixex_mode_names", r#""Duplicate";"Mirror""#),
        ("ixex_mode_active_tools", r#""0:P,1:C";"0:P,1:M""#),
        ("ixex_mode_gcodes", r#""M118 copy";"M118 mirror""#),
    ] {
        era1.set_deserialize(key, value, &mut context).unwrap();
    }
    assert_eq!(era1.bool("is_imex"), Some(true));
    assert_eq!(era1.int("imex_gantry_count"), Some(2));
    assert_eq!(era1.int("imex_tools_per_gantry"), Some(2));
    assert_eq!(era1.float("imex_nozzle_clearance_x"), Some(12.5));
    assert_eq!(era1.float("imex_nozzle_clearance_y"), Some(7.25));
    assert_eq!(era1.float("imex_carriage_margin"), Some(1.5));
    assert_eq!(era1.string("imex_parallel_mode"), Some("copy"));
    assert_eq!(era1.enumeration("imex_tool_layout"), Some(ImexToolLayout::FrontRight));
    assert_eq!(era1.enumeration("imex_viz_theme"), Some(ImexVizTheme::Deuteranopia));
    assert_eq!(era1.strings("imex_mode_names").unwrap(), ["Duplicate", "Mirror"]);
    assert_eq!(era1.strings("imex_mode_active_tools").unwrap()[0], "0:P,1:C");
    assert_eq!(era1.strings("imex_mode_gcodes").unwrap()[1], "M118 mirror");

    for (key, input, expected) in [("ixex_nozzle_clearance_x", "3.5", 3.5), ("imex_nozzle_clearance_x", "9.0", 9.)] {
        let mut config = DynamicConfig::default();
        config.set_deserialize(key, input, &mut context).unwrap();
        assert_eq!(config.float("imex_nozzle_clearance_x"), Some(expected));
    }

    let mut obsolete_context = SubstitutionContext::new(SubstitutionRule::Enable);
    let mut obsolete = DynamicConfig::default();
    for key in ["ixex_primary_col", "ixex_primary_row"] {
        obsolete.set_deserialize(key, "1", &mut obsolete_context).unwrap();
    }
    assert!(!obsolete.has("imex_primary_col"));
    assert!(!obsolete.has("imex_primary_row"));
    assert_eq!(obsolete_context.unrecognized_keys, ["ixex_primary_col", "ixex_primary_row"]);
}

// test_config.cpp:1764
#[test]
fn enum_list_defaults_attach_definition_maps() {
    let mut count = 0;
    for def in PRINT_CONFIG.iter().filter(|def| def.option_type == OptionType::Enums && def.default.is_some()) {
        let Some(DefaultValue::Enums(default)) = def.default else { panic!("expected enum list") };
        let option = def.default_option();
        assert!(option.equals(&Value::Enums(default.to_vec()).into()).unwrap(), "{}", def.key);
        assert_eq!(option.enum_map.unwrap(), def.enum_map.unwrap(), "{}", def.key);
        count += 1;
    }
    assert!(count > 0);
}

// test_config.cpp:1877
#[test]
fn indexed_apply_copies_entries_into_an_empty_list() {
    for ids in [&["GFA00"][..], &["GFA00", "GFA01"]] {
        let mut edited = DynamicConfig::default();
        edited.insert("filament_ids", Value::Strings(strings(ids)));
        let mut saved = DynamicConfig::default();
        saved.insert("filament_ids", Value::Strings(vec![]));
        let keys = ["filament_ids#0", "filament_ids#1"];
        saved.apply_only(&edited, keys[..ids.len()].iter().copied(), false).unwrap();
        assert_eq!(saved.strings("filament_ids").unwrap(), ids);
    }
}

// test_config.cpp:1892
#[test]
fn indexed_apply_replaces_the_target_with_an_empty_list() {
    let mut saved = DynamicConfig::default();
    saved.insert("filament_ids", Value::Strings(vec![]));
    for target_exists in [false, true] {
        let mut edited = DynamicConfig::default();
        if target_exists {
            edited.insert("filament_ids", Value::Strings(strings(&["GFA00"])));
        }
        edited.apply_only(&saved, ["filament_ids#0"], false).unwrap();
        assert!(edited.strings("filament_ids").unwrap().is_empty());
    }
}

// test_config.cpp:259
#[test]
fn flush_warnings_only_check_transitions_between_used_filaments() {
    use orca_config::flush::has_zero_flush_volume_for_used_filaments;
    let zero = [0.; 4];
    let non_zero = [0., 280., 280., 0.];
    assert!(!has_zero_flush_volume_for_used_filaments(&zero, &[1.], &[1]));
    assert!(has_zero_flush_volume_for_used_filaments(&zero, &[1.], &[1, 2]));
    assert!(!has_zero_flush_volume_for_used_filaments(&non_zero, &[1.], &[1, 2]));
    assert!(has_zero_flush_volume_for_used_filaments(&non_zero, &[0.], &[1, 2]));
}

// test_config.cpp:1782
#[test]
fn custom_gcode_placeholders_are_keyed_by_config_options() {
    use orca_config::placeholder::CUSTOM_GCODE_SPECIFIC_PLACEHOLDERS;
    use std::collections::BTreeSet;
    let fields: BTreeSet<_> = CUSTOM_GCODE_SPECIFIC_PLACEHOLDERS.iter().map(|&(key, _)| key).collect();
    assert!(!fields.is_empty());
    assert_eq!(fields.len(), CUSTOM_GCODE_SPECIFIC_PLACEHOLDERS.len());
    for key in &fields {
        assert!(PRINT_CONFIG.has(key), "{key}");
    }
    let not_gcode = [
        "notes",
        "filament_notes",
        "printer_notes",
        "post_process",
        "adaptive_pressure_advance_model",
        "small_area_infill_flow_compensation_model",
    ];
    let expected: BTreeSet<_> =
        PRINT_CONFIG.iter().filter(|def| def.multiline && !not_gcode.contains(&def.key)).map(|def| def.key).collect();
    assert_eq!(fields, expected);
}
