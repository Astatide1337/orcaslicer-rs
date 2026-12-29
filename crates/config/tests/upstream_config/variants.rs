use super::{deserialize, strings};
use orca_config::{
    ConfigError, ConfigOption, DynamicConfig, Value,
    defs::PRINT_CONFIG,
    keys::FILAMENT_EXTRUDER_OVERRIDE_KEYS,
    variants::{
        Columns, FILAMENT, MACHINE, find_variant_index, is_filament_extruder_override_key, map_variant_indices,
    },
};

const STANDARD: &str = "Direct Drive Standard";
const HIGH_FLOW: &str = "Direct Drive High Flow";
const BOWDEN: &str = "Bowden Standard";
const PRINTER_VARIANTS: [&str; 4] = [STANDARD, HIGH_FLOW, STANDARD, HIGH_FLOW];

fn config(columns: Columns<'_>, variants: &[&str], ids: &[i32], values: &[(&str, &str)]) -> DynamicConfig {
    let mut config = DynamicConfig::default();
    if !variants.is_empty() {
        config.insert(columns.variant, Value::Strings(strings(variants)));
    }
    if !ids.is_empty() {
        config.insert(columns.id, Value::Ints(ids.to_vec()));
    }
    for (key, value) in values {
        deserialize(&mut config, key, value);
    }
    config
}

fn text(config: &DynamicConfig, key: &str) -> String {
    config.get(key).unwrap().serialize().unwrap()
}

fn restore(project: &mut DynamicConfig, base: &DynamicConfig, changed: &[&str], columns: Columns<'_>) {
    let keys: Vec<_> = project.keys().map(str::to_owned).collect();
    let keys: Vec<_> = keys.iter().map(String::as_str).collect();
    project.update_non_diff_values_to_base_config(base, &keys, changed, columns).unwrap();
}

// test_config.cpp:354
#[test]
fn project_with_more_extruders_preserves_its_vectors() {
    let mut child =
        config(MACHINE, &[STANDARD; 2], &[1, 2], &[("nozzle_diameter", "0.4,0.4"), ("retraction_length", "1.5,1.5")]);
    let parent = config(MACHINE, &[STANDARD], &[1], &[("nozzle_diameter", "0.4"), ("retraction_length", "0.8")]);
    let keys = ["retraction_length", MACHINE.id, MACHINE.variant];
    child.update_non_diff_values_to_base_config(&parent, &keys, &keys, MACHINE).unwrap();
    assert_eq!(child.ints(MACHINE.id).unwrap(), [1, 2]);
    assert_eq!(child.strings(MACHINE.variant).unwrap().len(), 2);
    assert_eq!(child.floats("retraction_length").unwrap().len(), 2);
}

// test_config.cpp:404
#[test]
fn child_machine_limits_override_a_parent_without_variant_metadata() {
    let mut parent = config(MACHINE, &[], &[], &[("nozzle_diameter", "0.4,0.4,0.4,0.4")]);
    parent.insert("machine_max_acceleration_x", Value::Floats(vec![25000.; 8]));
    let mut child = config(MACHINE, &[STANDARD; 4], &[1, 2, 3, 4], &[]);
    child.insert("machine_max_acceleration_x", Value::Floats(vec![8000.; 8]));
    parent.update_diff_values_to_child_config(&child, MACHINE).unwrap();
    assert_eq!(parent.floats("machine_max_acceleration_x").unwrap()[..2], [8000.; 2]);
}

// test_config.cpp:452
#[test]
fn matches_variants_by_name_then_first_variant_of_id() {
    let variants = strings(&[STANDARD, HIGH_FLOW, STANDARD]);
    let ids = [1, 1, 2];
    for (name, id, ids, expected) in [
        (HIGH_FLOW, Some(1), &ids[..], Some(1)),
        (STANDARD, Some(2), &ids, Some(2)),
        (BOWDEN, Some(1), &ids, Some(0)),
        (HIGH_FLOW, Some(2), &ids, Some(2)),
        (STANDARD, Some(3), &ids, None),
        (HIGH_FLOW, None, &ids, Some(1)),
        (HIGH_FLOW, Some(2), &[], Some(1)),
    ] {
        assert_eq!(find_variant_index(name, id, &variants, ids), expected);
    }
    assert_eq!(map_variant_indices(&variants, &[1], &variants, &ids), [Some(0), None, None]);
    assert_eq!(map_variant_indices(&variants, &ids, &[], &[1, 2]), [Some(0), Some(0), Some(1)]);
    assert_eq!(map_variant_indices(&variants, &ids, &[], &[]), [Some(0); 3]);
}

// test_config.cpp:480
#[test]
fn child_overrides_follow_parent_variants() {
    let temperature = "nozzle_temperature";
    let parent = config(FILAMENT, &[STANDARD, BOWDEN, HIGH_FLOW], &[], &[(temperature, "220,220,220")]);
    for (variants, values, expected) in [
        (&[STANDARD][..], "199", "199,199,199"),
        (&[BOWDEN, HIGH_FLOW, STANDARD], "190,205,199", "199,190,205"),
        (&[], "199", "199,199,199"),
    ] {
        let mut merged = parent.clone();
        let child = config(FILAMENT, variants, &[], &[(temperature, values)]);
        merged.update_diff_values_to_child_config(&child, FILAMENT).unwrap();
        assert_eq!(text(&merged, temperature), expected, "{variants:?}");
    }
    let length = "retraction_length";
    let parent = config(MACHINE, &PRINTER_VARIANTS, &[1, 1, 2, 2], &[(length, "0.8,0.8,0.8,0.8")]);
    for (variants, ids, values, expected) in
        [(&[STANDARD; 2][..], &[1, 2][..], "1.1,2.2", "1.1,1.1,2.2,2.2"), (&[], &[], "1.1", "1.1,1.1,0.8,0.8")]
    {
        let mut merged = parent.clone();
        let child = config(MACHINE, variants, ids, &[(length, values)]);
        merged.update_diff_values_to_child_config(&child, MACHINE).unwrap();
        assert_eq!(text(&merged, length), expected, "{variants:?}");
    }
}

// test_config.cpp:555
#[test]
fn project_updates_preserve_changed_values_on_matching_variants() {
    let temperature = "nozzle_temperature";
    let base = config(FILAMENT, &[STANDARD, BOWDEN, HIGH_FLOW], &[], &[(temperature, "220,220,220")]);
    for (variants, values, changed, expected) in [
        (&[STANDARD][..], "199", &[temperature][..], "199,199,199"),
        (&[STANDARD], "199", &[], "220,220,220"),
        (&[BOWDEN, HIGH_FLOW, STANDARD], "190,205,199", &[temperature], "199,190,205"),
        (&[], "199", &[temperature], "199,199,199"),
    ] {
        let mut project = config(FILAMENT, variants, &[], &[(temperature, values)]);
        restore(&mut project, &base, changed, FILAMENT);
        assert_eq!(text(&project, temperature), expected, "{variants:?} {changed:?}");
    }
    let length = "retraction_length";
    let speed = "machine_max_speed_x";
    let base = config(
        MACHINE,
        &PRINTER_VARIANTS,
        &[1, 1, 2, 2],
        &[(length, "0.8,0.8,0.8,0.8"), (speed, "500,200,500,200,500,200,500,200")],
    );
    for (variants, ids, values, expected) in
        [(&[STANDARD; 2][..], &[1, 2][..], "1.1,2.2", "1.1,1.1,2.2,2.2"), (&[], &[], "1.1", "1.1,1.1,0.8,0.8")]
    {
        let mut project = config(MACHINE, variants, ids, &[(length, values)]);
        restore(&mut project, &base, &[length], MACHINE);
        assert_eq!(text(&project, length), expected, "{variants:?}");
    }
    let mut project = config(MACHINE, &[STANDARD; 2], &[1, 2], &[(speed, "300,100,400,150")]);
    restore(&mut project, &base, &[speed, MACHINE.id, MACHINE.variant], MACHINE);
    assert_eq!(project.strings(MACHINE.variant).unwrap(), PRINTER_VARIANTS);
    assert_eq!(project.ints(MACHINE.id).unwrap(), [1, 1, 2, 2]);
    assert_eq!(text(&project, speed), "300,100,300,100,400,150,400,150");
}

// test_config.cpp:1805
#[test]
fn disabled_overrides_survive_the_parent_merge() {
    let wipe = "filament_retract_before_wipe";
    let ironing = "filament_ironing_flow";
    let mut parent = config(FILAMENT, &[], &[], &[(wipe, "100%"), (ironing, "15%")]);
    let child = config(FILAMENT, &[], &[], &[(wipe, "nil"), (ironing, "nil")]);
    parent.update_diff_values_to_child_config(&child, FILAMENT).unwrap();
    assert_eq!(text(&parent, wipe), "nil");
    assert_eq!(text(&parent, ironing), "nil");
}

// test_config.cpp:1820
#[test]
fn disabled_override_columns_follow_the_named_variant() {
    let wipe = "filament_retract_before_wipe";
    let flow = "filament_flow_ratio";
    let parent = config(FILAMENT, &[STANDARD, HIGH_FLOW], &[], &[(wipe, "100%,100%"), (flow, "1,1")]);
    for (variants, wipe_values, flow_values, expected) in [
        ([STANDARD, HIGH_FLOW], "nil,100%", "nil,1.1", "nil,100%"),
        ([HIGH_FLOW, STANDARD], "70%,nil", "1.1,nil", "nil,70%"),
    ] {
        let mut merged = parent.clone();
        let child = config(FILAMENT, &variants, &[], &[(wipe, wipe_values), (flow, flow_values)]);
        merged.update_diff_values_to_child_config(&child, FILAMENT).unwrap();
        assert_eq!(text(&merged, wipe), expected);
        assert_eq!(text(&merged, flow), "1,1.1");
    }
    let mut merged = parent;
    let child = config(FILAMENT, &[STANDARD], &[], &[(wipe, "nil")]);
    merged.update_diff_values_to_child_config(&child, FILAMENT).unwrap();
    assert_eq!(text(&merged, wipe), "nil,nil");
}

// test_config.cpp:1865
#[test]
fn listed_filament_overrides_are_nullable() {
    let extra = [
        "filament_retract_length_nc",
        "filament_ironing_flow",
        "filament_ironing_spacing",
        "filament_ironing_inset",
        "filament_ironing_speed",
    ];
    for def in PRINT_CONFIG.iter() {
        let expected = FILAMENT_EXTRUDER_OVERRIDE_KEYS.contains(&def.key) || extra.contains(&def.key);
        assert_eq!(is_filament_extruder_override_key(def.key), expected, "{}", def.key);
        if expected {
            assert!(def.nullable, "{}", def.key);
        }
    }
}

// test_config.cpp:931, 968, 1013, 1058, 1081, 1106
#[test]
fn set_to_index_copies_groups_and_defaults_missing_entries() {
    for (initial, source, indices, stride, expected) in [
        (&[0.][..], &[10., 20., 30.][..], &[0, 1, 2][..], 1, &[10., 20., 30.][..]),
        (&[0.], &[100., 200., 300.], &[1, 2], 1, &[200., 300.]),
        (&[0.], &[10., 11., 20., 21., 30., 31., 40., 41.], &[0, 1, 3], 2, &[10., 11., 20., 21., 40., 41.]),
        (&[0.], &[50., 60.], &[0], 2, &[50., 60.]),
        (&[0.], &[10., 11., 20., 21.], &[], 2, &[]),
        (&[0.], &[10., 11., 20., 21.], &[0, 3], 2, &[10., 11., 10., 10.]),
        (&[], &[100., 101., 200., 201.], &[-1, 0], 2, &[100., 100., 100., 101.]),
        (&[99.; 4], &[0.5, 0.6, 0.7, 0.8], &[1], 1, &[0.6]),
    ] {
        let mut dest = ConfigOption::from(Value::Floats(initial.to_vec()));
        let source = ConfigOption::from(Value::Floats(source.to_vec()));
        dest.set_to_index(&source, indices, stride).unwrap();
        let Value::Floats(actual) = dest.value else { panic!("expected floats") };
        assert_eq!(actual, expected, "{indices:?}, stride {stride}");
    }
}

// test_config.cpp:1030
#[test]
fn set_to_index_skips_nil_source_elements() {
    let mut dest = ConfigOption::from(Value::Floats(vec![0.]));
    let mut source = ConfigOption::from(Value::Floats(vec![10., 11., f64::NAN, f64::NAN, 30., 31.]));
    dest.nullable = true;
    source.nullable = true;
    dest.set_to_index(&source, &[0, 1, 2], 2).unwrap();
    let Value::Floats(actual) = dest.value else { panic!("expected floats") };
    assert_eq!(actual, [10., 11., 10., 10., 30., 31.]);
}

// test_config.cpp:1125
#[test]
fn set_to_index_rejects_incompatible_types() {
    let mut dest = ConfigOption::from(Value::Floats(vec![0.]));
    let source = ConfigOption::from(Value::Ints(vec![1, 2, 3]));
    assert!(matches!(dest.set_to_index(&source, &[0], 1), Err(ConfigError::Configuration(_))));
}
