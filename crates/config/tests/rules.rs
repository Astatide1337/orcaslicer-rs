//! Offline C++ answers from oracle/config/run.sh generate.
#[path = "../examples/rules.rs"]
mod rules;

use orca_config::{
    DynamicConfig, Value,
    keys::PRINTER_OPTIONS_WITH_VARIANT_2,
    variants::{Columns, PROCESS},
};
#[test]
fn matches_print_config_and_filament_mixer() {
    let cases = include_str!("rules.txt");
    assert!(cases.lines().count() >= 70);
    for (i, line) in cases.lines().enumerate() {
        let (request, expected) = line.split_once('\t').unwrap();
        let result = rules::run(&serde_json::from_str(request).unwrap()).unwrap();
        assert_eq!(result.to_string(), expected, "fixture {}: {request}", i + 1);
    }
}
#[test]
fn short_child_pair_preserves_missing_member() {
    let mut parent = DynamicConfig::default();
    parent.insert(PROCESS.id, Value::Ints(vec![1, 2]));
    parent.insert(PROCESS.variant, Value::Strings(vec!["A".into(), "B".into()]));
    parent.insert("machine_max_speed_x", Value::Floats(vec![7., 20., 78., 105.]));
    let mut child = DynamicConfig::default();
    child.insert(PROCESS.id, Value::Ints(vec![1]));
    child.insert(PROCESS.variant, Value::Strings(vec!["B".into()]));
    child.insert("machine_max_speed_x", Value::Floats(vec![87.]));
    parent
        .update_diff_values_to_child_config(&child, Columns { pairs: PRINTER_OPTIONS_WITH_VARIANT_2, ..PROCESS })
        .unwrap();
    assert_eq!(parent.floats("machine_max_speed_x").unwrap(), [87., 20., 78., 105.]);
}
#[test]
fn missing_options_have_neutral_defaults() {
    let mut config = DynamicConfig::default();
    config.insert("enable_prime_tower", Value::Bool(true));
    config.normalize_fdm(2);
    assert_eq!(config.bool("enable_prime_tower"), Some(true));
    config.set_num_extruders(2).unwrap();
    assert_eq!(config.ints("printer_extruder_id").unwrap(), [1, 2]);
    config.insert("relative_correction", Value::Floats(vec![2.]));
    config.handle_legacy_sla();
    assert_eq!(config.float("relative_correction_y"), Some(2.));
    assert!(!config.has("relative_correction_z"));
}
