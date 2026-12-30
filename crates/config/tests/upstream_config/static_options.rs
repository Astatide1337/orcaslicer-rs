use orca_config::{
    DynamicConfig, Value,
    enums::{ConfigEnum, GCodeFlavor, InfillPattern, PerimeterGeneratorType, SeamPosition, ZHopType},
    static_config::{FullPrintConfig, PrintConfig, PrintObjectConfig, PrintRegionConfig, StaticConfig},
};

// test_config.cpp:1639
#[test]
fn static_equality_and_lookup_follow_option_values() {
    let a = PrintObjectConfig::default();
    let mut b = PrintObjectConfig::default();
    assert!(a.same(&b));
    assert!(matches!(a.option("layer_height").unwrap().value, Value::Float(value) if value == a.layer_height));
    assert!(matches!(a.option("brim_object_gap").unwrap().value, Value::Float(value) if value == a.brim_object_gap));
    b.layer_height += 0.05;
    assert!(!a.same(&b));

    let mut earlier = PrintObjectConfig::default();
    let later = PrintObjectConfig::default();
    earlier.brim_object_gap = later.brim_object_gap + 1.0;
    earlier.layer_height = later.layer_height - 0.05;
    let first_difference = PrintObjectConfig::DECLARATION_ORDER
        .iter()
        .copied()
        .find(|key| !earlier.option(key).unwrap().equals(&later.option(key).unwrap()).unwrap());
    assert_eq!(first_difference, Some("brim_object_gap"));

    let a = PrintConfig::default();
    let mut b = PrintConfig::default();
    assert!(a.same(&b));
    b.gcode_flavor =
        if b.gcode_flavor == GCodeFlavor::MarlinLegacy { GCodeFlavor::Klipper } else { GCodeFlavor::MarlinLegacy };
    assert!(!a.same(&b));

    let mut d = PrintConfig::default();
    d.skirt_distance += 1.;
    assert!(!a.same(&d));
    assert!(matches!(a.option("skirt_distance").unwrap().value, Value::Float(value) if value == a.skirt_distance));
    assert!(matches!(a.option("gcode_flavor").unwrap().value, Value::Enum(value) if value == a.gcode_flavor.to_i32()));
}

fn check_full_apply(source: &impl StaticConfig, expected: &[(&str, &str)]) {
    let source = DynamicConfig::from_static(source);
    let mut applied = FullPrintConfig::default();
    applied.apply(&source).unwrap();
    let mut by_key = FullPrintConfig::default();
    let keys: Vec<_> = source.keys().collect();
    by_key.apply_only(&source, &keys).unwrap();
    assert!(applied.same(&by_key));
    assert!(!applied.same(&FullPrintConfig::default()));
    for &(key, expected) in expected {
        assert_eq!(applied.option(key).unwrap().serialize().unwrap(), expected, "{key}");
    }
}

// test_config.cpp:1720
#[test]
fn applying_static_configs_to_full_config_preserves_values_and_enum_names() {
    let region = PrintRegionConfig {
        sparse_infill_pattern: InfillPattern::Gyroid,
        outer_wall_speed: vec![37.],
        sparse_infill_density: 35.,
        ..PrintRegionConfig::default()
    };
    check_full_apply(
        &region,
        &[("sparse_infill_pattern", "gyroid"), ("outer_wall_speed", "37"), ("sparse_infill_density", "35%")],
    );

    let object = PrintObjectConfig {
        seam_position: SeamPosition::Rear,
        wall_generator: PerimeterGeneratorType::Arachne,
        support_speed: vec![33.],
        enable_support: true,
        ..PrintObjectConfig::default()
    };
    check_full_apply(
        &object,
        &[("seam_position", "back"), ("wall_generator", "arachne"), ("support_speed", "33"), ("enable_support", "1")],
    );

    let printer = PrintConfig {
        z_hop_types: vec![ZHopType::Spiral.to_i32()],
        retraction_length: vec![1.5],
        ..PrintConfig::default()
    };
    check_full_apply(&printer, &[("z_hop_types", "Spiral Lift"), ("retraction_length", "1.5")]);
}

// test_config.cpp:1754
#[test]
fn applying_a_static_config_to_dynamic_uses_its_named_options() {
    let region = PrintRegionConfig { sparse_infill_pattern: InfillPattern::Gyroid, ..PrintRegionConfig::default() };
    let mut dynamic = DynamicConfig::default();
    dynamic.apply(&DynamicConfig::from_static(&region), false).unwrap();
    assert_eq!(dynamic.get("sparse_infill_pattern").unwrap().serialize().unwrap(), "gyroid");
}
