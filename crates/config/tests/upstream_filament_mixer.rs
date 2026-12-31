//! tests/libslic3r/test_filament_mixer.cpp
use orca_config::mixer::*;
use orca_config::{DynamicConfig, Value};

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|&s| s.into()).collect()
}

fn near(values: &[f64], expected: &[f64]) {
    assert_eq!(values.len(), expected.len());
    assert!(values.iter().zip(expected).all(|(a, b)| (a - b).abs() <= 1e-9), "{values:?} != {expected:?}");
}

#[test]
fn parse_mixed_components_reads_one_based_ids() {
    assert_eq!(parse_mixed_components("1,3"), [1, 3]);
    assert_eq!(parse_mixed_components("2, 4 ,5"), [2, 4, 5]);
    assert!(parse_mixed_components("").is_empty());
    assert!(parse_mixed_components("abc").is_empty());
}

#[test]
fn parse_mixed_ratios_normalizes_to_one() {
    near(&parse_mixed_ratios("0.7,0.3", 2), &[0.7, 0.3]);
    near(&parse_mixed_ratios("2,2", 2), &[0.5, 0.5]);
    near(&parse_mixed_ratios("", 3), &[1. / 3.; 3]);
}

#[test]
fn mixed_slots_are_detected_and_expanded_into_their_components() {
    assert!(!has_any_mixed_filament(&[]));
    assert!(!has_any_mixed_filament(&[0, 0, 0]));
    assert!(has_any_mixed_filament(&[0, 1, 0]));

    let components = strings(&["", "", "1,2"]);
    assert_eq!(expand_mixed_filaments(&[2], &[0, 0, 1], &components), [0, 1]);
    assert_eq!(expand_mixed_filaments(&[2, 0], &[0, 0, 1], &components), [0, 1]);
}

#[test]
fn mixed_filament_ids_are_replaced_by_their_components() {
    let mut c = DynamicConfig::default();
    c.insert("filament_is_mixed", Value::Bools(vec![0, 0, 0, 1]));
    c.insert("filament_mixed_components", Value::Strings(strings(&["", "", "", "2,3"])));
    assert_eq!(c.expand_mixed_filament_ids(&[4]), [2, 3]);
    assert_eq!(c.expand_mixed_filament_ids(&[4, 0, 3, 1]), [1, 2, 3]);
    assert_eq!(DynamicConfig::default().expand_mixed_filament_ids(&[4, 1]), [1, 4]);
}

#[test]
fn the_belt_purge_tower_counts_no_island_for_a_virtual_slot() {
    let flags = [0, 0, 0, 0, 1];
    let components = strings(&["", "", "", "", "2,4"]);
    let assigned = [0, 1, 2, 3, 4];
    assert_eq!(expand_mixed_filaments(&assigned, &flags, &components), [0, 1, 2, 3]);
    // Components that are otherwise unused still count.
    assert_eq!(expand_mixed_filaments(&[4], &flags, &components), [1, 3]);
    assert_eq!(expand_mixed_filaments(&assigned, &[0; 5], &strings(&[""; 5])), assigned);
}

#[test]
fn integrity_flags_dangling_components() {
    assert!(check_mixed_filament_integrity(&[0, 0, 1], &strings(&["", "", "1,2"]), 2).is_empty());
    assert_eq!(check_mixed_filament_integrity(&[0, 0, 1], &strings(&["", "", "1,9"]), 2), [2]);
}

#[test]
fn deleting_a_filament_rewrites_the_component_ids() {
    for (deleted, expected) in [(2, "1,2"), (1, "0,2")] {
        let mut components = strings(&["", "", "", "1,3"]);
        remap_mixed_components_on_delete(&[0, 0, 0, 1], &mut components, deleted);
        assert_eq!(components[3], expected);
    }
}

#[test]
fn mismatched_component_types_are_flagged() {
    let components = strings(&["", "", "1,2"]);
    let check = |types: &[&str]| check_mixed_filament_type_consistency(&[0, 0, 1], &components, &strings(types));
    assert!(check(&["PLA", "PLA"]).is_empty());
    assert_eq!(check(&["PLA", "PETG"]), [2]);
    // A support-flagged component reads as its own filament type.
    assert_eq!(check(&["PLA", "PLA-S"]), [2]);
}

#[test]
fn a_support_flag_makes_pla_its_own_type() {
    let mut c = DynamicConfig::default();
    c.insert("filament_type", Value::Strings(strings(&["PLA"])));
    c.insert("filament_is_support", Value::Bools(vec![0]));
    assert_eq!(c.get_filament_type(0).0, "PLA");
    c.insert("filament_is_support", Value::Bools(vec![1]));
    assert_eq!(c.get_filament_type(0), ("PLA-S", "Sup.PLA"));
}

#[test]
fn gradient_curves_round_trip_and_sample_monotonically() {
    assert!(parse_gradient_curve("").is_empty());
    assert!(serialize_gradient_curve(&[]).is_empty());

    let curve = parse_gradient_curve("0,0.15|0.5,0.5|1,0.85");
    assert_eq!(curve.len(), 3);
    let text = serialize_gradient_curve(&curve);
    assert!(!text.contains(",nan"));
    let again = parse_gradient_curve(&text);
    assert_eq!(again.len(), curve.len());
    assert!(curve.iter().zip(&again).all(|(a, b)| (a.x - b.x).abs() <= 1e-4 && (a.y - b.y).abs() <= 1e-4));

    let ends = [0., 1., -1., 2.].map(|t| sample_gradient_curve(&curve, t));
    near(&ends, &[0.15, 0.85, 0.15, 0.85]);
    let samples: Vec<_> = (0..=20).map(|i| sample_gradient_curve(&curve, f64::from(i) / 20.)).collect();
    assert!(samples.windows(2).all(|w| w[1] >= w[0] - 1e-9));
    near(&[sample_gradient_curve(&parse_gradient_curve("0.5,0.7"), 0.3)], &[0.5]);
}

fn channels(hex: &str) -> [i32; 3] {
    assert!(hex.starts_with('#') && hex.len() == 7);
    [1, 3, 5].map(|i| i32::from_str_radix(&hex[i..i + 2], 16).unwrap())
}

#[test]
fn blend_color_mixes_two_colors_as_pigments() {
    assert_eq!(blend_color("#FF0000", "#0000FF", 0.), "#FF0000");
    assert_eq!(blend_color("#FF0000", "#0000FF", 1.), "#0000FF");
    let [r, g, b] = channels(&blend_color("#0021D0", "#FCD300", 0.5));
    assert!(g > r && g > b);
}

#[test]
fn blend_color_multi_weights_components() {
    assert_eq!(blend_color_multi(&strings(&["#FF0000"]), &[1]), "#FF0000");
    let mixed = channels(&blend_color_multi(&strings(&["#123456"; 2]), &[1, 1]));
    assert!(mixed.iter().zip(channels("#123456")).all(|(a, b)| (a - b).abs() <= 8));
}

#[test]
fn format_mixed_ratios_normalizes_weights_to_four_decimals() {
    assert_eq!(format_mixed_components(&[1, 3]), "1,3");
    assert_eq!(format_mixed_ratios(&[50, 50]), "0.5000,0.5000");
    assert_eq!(format_mixed_ratios(&[1, 2]), "0.3333,0.6667");
    assert_eq!(format_mixed_ratios(&[1, 1]), format_mixed_ratios(&[50, 50]));
}

#[test]
fn only_a_fixed_slot_of_the_same_blend_is_reused() {
    // Slot 2 blends 0 and 1 as a gradient, slot 3 at a fixed 50:50.
    let half = format_mixed_ratios(&[50, 50]);
    let mut c = DynamicConfig::default();
    c.insert("filament_is_mixed", Value::Bools(vec![0, 0, 1, 1]));
    c.insert("filament_mixed_components", Value::Strings(strings(&["", "", "1,2", "1,2"])));
    c.insert("filament_mixed_sublayer_ratios", Value::Strings(strings(&["", "", &half, &half])));
    c.insert("filament_mixed_gradient", Value::Bools(vec![0, 0, 1, 0]));
    assert_eq!(c.find_fixed_mixed_filament(&[1, 2], &[50, 50]), Some(3));
    assert_eq!(c.find_fixed_mixed_filament(&[1, 2], &[1, 1]), Some(3));
    assert_eq!(c.find_fixed_mixed_filament(&[1, 2], &[1, 2]), None);
    assert_eq!(c.find_fixed_mixed_filament(&[2, 1], &[50, 50]), None);

    let mut gradient_only = c.clone();
    gradient_only.insert("filament_is_mixed", Value::Bools(vec![0, 0, 1, 0]));
    assert_eq!(gradient_only.find_fixed_mixed_filament(&[1, 2], &[50, 50]), None);

    c.insert("filament_is_mixed", Value::Bools(vec![0, 0, 1, 0]));
    c.remove("filament_mixed_gradient");
    assert_eq!(c.find_fixed_mixed_filament(&[1, 2], &[50, 50]), Some(2));
}
