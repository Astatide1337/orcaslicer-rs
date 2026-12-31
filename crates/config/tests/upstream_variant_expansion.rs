//! Scenarios from the pinned tests/libslic3r/test_config_variant_expansion.cpp.

use orca_config::{
    ConfigOption, DynamicConfig, SubstitutionContext, SubstitutionRule, Value,
    enums::{ConfigEnum, ExtruderType as Drive, NozzleVolumeType as Volume, SupportMaterialInterfacePattern},
    keys::{FILAMENT_OPTIONS_WITH_VARIANT, PRINTER_OPTIONS_WITH_VARIANT_2},
    variants::{
        Columns, FILAMENT, MACHINE, PROCESS, find_variant_index, get_config_index_base, get_extruder_variant_string,
    },
};

const STD: &str = "Direct Drive Standard";
const HF: &str = "Direct Drive High Flow";
const BOTH: &str = "Direct Drive Standard,Direct Drive High Flow";

fn strs(items: &[&str]) -> Value {
    Value::Strings(items.iter().map(|s| (*s).into()).collect())
}
fn text(c: &DynamicConfig, key: &str) -> Option<String> {
    c.get(key).map(|o| o.serialize().unwrap())
}
fn floats(items: &[f64]) -> Value {
    Value::Floats(items.to_vec())
}
fn config(values: Vec<(&str, Value)>) -> DynamicConfig {
    let mut c = DynamicConfig::default();
    for (key, value) in values {
        c.insert(key, value);
    }
    c
}
fn drives(d: &[Drive]) -> Value {
    Value::Enums(d.iter().map(|d| *d as i32).collect())
}
fn volumes(v: &[Volume]) -> Value {
    Value::Enums(v.iter().map(|v| *v as i32).collect())
}
fn floats_of<'a>(c: &'a DynamicConfig, key: &str) -> &'a [f64] {
    c.floats(key).unwrap()
}

fn hybrid_printer() -> DynamicConfig {
    config(vec![
        ("extruder_nozzle_stats", strs(&["Standard#1", "Standard#3|High Flow#2"])),
        ("extruder_type", drives(&[Drive::DirectDrive; 2])),
        ("nozzle_volume_type", volumes(&[Volume::Standard, Volume::Hybrid])),
        ("extruder_variant_list", strs(&[BOTH, BOTH])),
    ])
}

fn add_print_columns(c: &mut DynamicConfig) {
    c.insert("print_extruder_id", Value::Ints(vec![1, 1, 2, 2]));
    c.insert("print_extruder_variant", strs(&[STD, HF, STD, HF]));
    c.insert("outer_wall_speed", floats(&[30., 200., 50., 500.]));
}

/// `update_values_to_printer_extruders` of a configuration against itself.
fn expand_self(c: &mut DynamicConfig, columns: Columns<'_>, extruders: usize) -> Vec<i32> {
    let (total, types) = c.get_extruder_nozzle_volume_count(extruders);
    let printer = c.clone();
    c.update_values_to_printer_extruders(&printer, columns, &types, total, None).unwrap()
}

#[test]
fn filament_settings_follow_the_selected_nozzle_variant() {
    let settings = [
        ("enable_pressure_advance", "0", "1"),
        ("pressure_advance", "0.04", "0.02"),
        ("fan_min_speed", "15", "10"),
        ("fan_max_speed", "15", "60"),
        ("additional_cooling_fan_speed", "70", "0"),
        ("filament_minimal_purge_on_wipe_tower", "0", "15"),
        ("filament_multitool_ramming", "0", "1"),
        ("filament_multitool_ramming_volume", "0", "5"),
        ("filament_multitool_ramming_flow", "10", "30"),
        ("nozzle_temperature_range_low", "190", "210"),
        ("nozzle_temperature_range_high", "255", "280"),
    ];
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    for variant in 0..4 {
        let volume = if variant % 2 != 0 { Volume::HighFlow } else { Volume::Standard };
        for (key, standard, high_flow) in settings {
            let mut printer = hybrid_printer();
            if variant >= 2 {
                printer.insert("extruder_type", drives(&[Drive::DirectDrive, Drive::Bowden]));
            }
            let mut filament =
                config(vec![("filament_extruder_variant", strs(&[STD, HF, "Bowden Standard", "Bowden High Flow"]))]);
            let values = format!("{standard},{high_flow},{standard},{high_flow}");
            filament.set_deserialize(key, &values, &mut context).unwrap();

            let (total, types) = printer.get_extruder_nozzle_volume_count(2);
            let columns =
                Columns { id: "", variant: FILAMENT.variant, keys: FILAMENT_OPTIONS_WITH_VARIANT, pairs: &[] };
            filament.update_values_to_printer_extruders(&printer, columns, &types, total, Some((2, volume))).unwrap();

            let mut expected = DynamicConfig::default();
            let value = if variant % 2 != 0 { high_flow } else { standard };
            expected.set_deserialize(key, value, &mut context).unwrap();
            assert_eq!(text(&filament, key), text(&expected, key), "{key} variant={variant}");
        }
    }
}

#[test]
fn apply_override_fills_nil_entries_from_the_default_index() {
    let machine = ConfigOption::from(floats(&[10., 20., 30.]));
    let resolve = |machine: &ConfigOption, rhs: &[f64], index: &[i32]| {
        let mut filament = ConfigOption::from(floats(rhs));
        filament.nullable = true;
        let mut resolved = machine.clone();
        let changed = resolved.apply_override(&filament, index).unwrap();
        let Value::Floats(values) = resolved.value else { panic!("not floats") };
        (changed, values)
    };
    let nil = f64::NAN;
    assert_eq!(resolve(&machine, &[nil, 42.], &[2, 0]), (true, vec![30., 42.]));
    assert_eq!(resolve(&machine, &[nil, 42.], &[5, 0]), (true, vec![10., 42.]));
    assert_eq!(resolve(&machine, &[nil; 3], &[2, -1, 0]), (false, vec![30., 20., 10.]));
    let per_extruder = ConfigOption::from(floats(&[100., 70., 70., 70., 100.]));
    assert_eq!(resolve(&per_extruder, &[nil; 5], &[0, -1, -1, -1, 0]), (false, vec![100., 70., 70., 70., 100.]));
}

#[test]
fn support_different_extruders_needs_more_than_one_variant() {
    let dual = [0.4, 0.4];
    let c = config(vec![("nozzle_diameter", floats(&dual)), ("extruder_variant_list", strs(&[STD, STD]))]);
    assert_eq!(c.support_different_extruders(), (false, 2));
    let h2d = strs(&[BOTH, "Direct Drive Standard,Direct Drive High Flow,Direct Drive TPU High Flow"]);
    let c = config(vec![("nozzle_diameter", floats(&dual)), ("extruder_variant_list", h2d)]);
    assert_eq!(c.support_different_extruders(), (true, 2));
    let c = config(vec![("nozzle_diameter", floats(&[0.4; 4]))]);
    assert_eq!(c.support_different_extruders(), (false, 4));
}

#[test]
fn get_config_index_base_resolves_to_a_slot() {
    let names: Vec<String> = [STD, HF, STD, HF].map(String::from).into();
    let ids = [1, 1, 2, 2];
    let slot = |v, d, id| get_config_index_base(v, d, id, &names, &ids);
    assert_eq!(slot(Volume::Standard, Drive::DirectDrive, 1), 0);
    assert_eq!(slot(Volume::HighFlow, Drive::DirectDrive, 1), 1);
    assert_eq!(slot(Volume::Standard, Drive::DirectDrive, 2), 2);
    assert_eq!(slot(Volume::HighFlow, Drive::DirectDrive, 2), 3);
    assert_eq!(slot(Volume::Standard, Drive::Bowden, 1), 0);
    assert_eq!(slot(Volume::Standard, Drive::Bowden, 2), 2);
    assert_eq!(slot(Volume::Standard, Drive::DirectDrive, 3), 0);
    assert_eq!(slot(Volume::Hybrid, Drive::DirectDrive, 2), 2);
    let mixed: Vec<String> = [STD, HF, STD].map(String::from).into();
    assert_eq!(get_config_index_base(Volume::HighFlow, Drive::DirectDrive, 1, &mixed, &[1, 1, 2]), 1);
    assert_eq!(get_config_index_base(Volume::HighFlow, Drive::DirectDrive, 2, &mixed, &[1, 1, 2]), 2);
}

#[test]
fn support_interface_patterns_include_spiral_inset() {
    assert_eq!(
        SupportMaterialInterfacePattern::MAP.value("spiralinset"),
        Some(SupportMaterialInterfacePattern::SpiralInset as i32)
    );
}

#[test]
fn nozzle_volume_count_reads_the_per_extruder_layout() {
    assert_eq!(DynamicConfig::default().get_extruder_nozzle_volume_count(2), (2, vec![vec![], vec![]]));
    let count =
        |stats: &[&str]| config(vec![("extruder_nozzle_stats", strs(stats))]).get_extruder_nozzle_volume_count(2);
    assert_eq!(count(&["Standard#1"]), (2, vec![vec![], vec![]]));
    assert_eq!(count(&["Standard#1", "High Flow#1"]), (2, vec![vec![Volume::Standard], vec![Volume::HighFlow]]));
    assert_eq!(
        count(&["Standard#3", "High Flow#3|Standard#3"]),
        (3, vec![vec![Volume::Standard], vec![Volume::Standard, Volume::HighFlow]])
    );
}

#[test]
fn one_slot_per_extruder_and_volume_type() {
    let mut c = hybrid_printer();
    add_print_columns(&mut c);
    assert_eq!(c.get_extruder_nozzle_volume_count(2).0, 3);
    assert_eq!(expand_self(&mut c, PROCESS, 2), [0, 2, 3]);
    assert_eq!(floats_of(&c, "outer_wall_speed"), [30., 50., 500.]);
    assert_eq!(c.ints("print_extruder_id").unwrap(), [1, 2, 2]);
    assert_eq!(c.strings("print_extruder_variant").unwrap(), [STD, STD, HF]);

    // (normal, silent) pairs stay together
    let mut c = hybrid_printer();
    c.insert("printer_extruder_id", Value::Ints(vec![1, 1, 2, 2]));
    c.insert("printer_extruder_variant", strs(&[STD, HF, STD, HF]));
    c.insert("machine_max_speed_x", floats(&[100., 50., 110., 55., 120., 60., 130., 65.]));
    let columns = Columns { keys: &[], pairs: PRINTER_OPTIONS_WITH_VARIANT_2, ..MACHINE };
    assert_eq!(expand_self(&mut c, columns, 2), [0, 2, 3]);
    assert_eq!(floats_of(&c, "machine_max_speed_x"), [100., 50., 120., 60., 130., 65.]);
}

#[test]
fn single_slot_expansion_resolves_via_the_filament_volume_type() {
    let printer = hybrid_printer();
    let (total, types) = printer.get_extruder_nozzle_volume_count(2);
    let columns = Columns { id: "", variant: FILAMENT.variant, keys: FILAMENT_OPTIONS_WITH_VARIANT, pairs: &[] };
    for (volume, index, speed) in [(Volume::Standard, 0, 12.), (Volume::HighFlow, 1, 20.)] {
        let mut filament = config(vec![
            ("filament_extruder_variant", strs(&[STD, HF])),
            ("filament_max_volumetric_speed", floats(&[12., 20.])),
        ]);
        let slots =
            filament.update_values_to_printer_extruders(&printer, columns, &types, total, Some((2, volume))).unwrap();
        assert_eq!(slots, [index]);
        assert_eq!(floats_of(&filament, "filament_max_volumetric_speed"), [speed]);
    }
}

#[test]
fn an_extruder_without_stats_does_not_overrun_the_slot_table() {
    let mut c = hybrid_printer();
    c.insert("extruder_nozzle_stats", strs(&["", "Standard#3|High Flow#3"]));
    add_print_columns(&mut c);
    let (total, types) = c.get_extruder_nozzle_volume_count(2);
    assert_eq!(total, 2);
    assert!(types[0].is_empty());
    assert_eq!(expand_self(&mut c, PROCESS, 2), [0, 2, 3]);
    assert_eq!(floats_of(&c, "outer_wall_speed"), [30., 50., 500.]);
}

#[test]
fn without_extra_slots_the_expansion_matches_per_extruder_resolution() {
    let mut c = config(vec![
        ("extruder_type", drives(&[Drive::DirectDrive; 2])),
        ("nozzle_volume_type", volumes(&[Volume::Standard, Volume::HighFlow])),
        ("extruder_variant_list", strs(&[BOTH, BOTH])),
    ]);
    add_print_columns(&mut c);
    let expected: Vec<i32> = [(1, Volume::Standard), (2, Volume::HighFlow)]
        .iter()
        .map(|&(id, v)| c.get_index_for_extruder(id, PROCESS, Drive::DirectDrive, v, 1).unwrap() as i32)
        .collect();
    assert_eq!(expected, [0, 3]);
    assert_eq!(c.get_extruder_nozzle_volume_count(2).0, 2);
    assert_eq!(expand_self(&mut c, PROCESS, 2), expected);
    assert_eq!(floats_of(&c, "outer_wall_speed"), [30., 500.]);
}

fn dual_standard(list: &[&str; 2]) -> DynamicConfig {
    config(vec![
        ("extruder_type", drives(&[Drive::DirectDrive; 2])),
        ("nozzle_volume_type", volumes(&[Volume::Standard; 2])),
        ("extruder_variant_list", strs(list)),
    ])
}

fn add_degenerate_columns(c: &mut DynamicConfig) {
    c.insert("print_extruder_id", Value::Ints(vec![1]));
    c.insert("print_extruder_variant", strs(&[STD]));
    c.insert("outer_wall_speed", floats(&[30.]));
}

#[test]
fn degenerate_process_columns_are_synthesized() {
    let mut c = dual_standard(&[STD, STD]);
    add_degenerate_columns(&mut c);
    assert_eq!(expand_self(&mut c, PROCESS, 2), [0, 1]);
    assert_eq!(c.ints("print_extruder_id").unwrap(), [1, 2]);
    assert_eq!(c.strings("print_extruder_variant").unwrap(), [STD, STD]);
    assert_eq!(floats_of(&c, "outer_wall_speed"), [30., 30.]);

    // a second expansion leaves the synthesized layout unchanged
    let once = c.clone();
    expand_self(&mut c, PROCESS, 2);
    for key in ["print_extruder_id", "print_extruder_variant", "outer_wall_speed"] {
        assert_eq!(text(&c, key), text(&once, key), "{key}");
    }

    let mut c = hybrid_printer();
    add_degenerate_columns(&mut c);
    assert_eq!(c.get_extruder_nozzle_volume_count(2).0, 3);
    assert_eq!(expand_self(&mut c, PROCESS, 2), [0, 2, 3]);
    assert_eq!(c.ints("print_extruder_id").unwrap(), [1, 2, 2]);
    assert_eq!(c.strings("print_extruder_variant").unwrap(), [STD, STD, HF]);
    assert_eq!(floats_of(&c, "outer_wall_speed"), [30., 30., 30.]);

    let mut c = config(vec![
        ("extruder_type", drives(&[Drive::DirectDrive])),
        ("nozzle_volume_type", volumes(&[Volume::Standard])),
        ("extruder_variant_list", strs(&[STD])),
    ]);
    add_degenerate_columns(&mut c);
    expand_self(&mut c, PROCESS, 1);
    assert_eq!(c.ints("print_extruder_id").unwrap(), [1]);
    assert_eq!(floats_of(&c, "outer_wall_speed"), [30.]);
}

fn add_filament_arrays(c: &mut DynamicConfig) {
    c.insert("filament_self_index", Value::Ints(vec![1, 1, 2, 2]));
    c.insert("filament_extruder_variant", strs(&[STD, HF, STD, HF]));
    c.insert("filament_max_volumetric_speed", floats(&[12., 20., 13., 21.]));
    c.insert("fan_max_speed", floats(&[15., 60., 20., 80.]));
    c.insert("filament_multitool_ramming", Value::Bools(vec![0, 1, 0, 1]));
}

fn expand_filaments(c: &mut DynamicConfig, extruders: usize) {
    let mut keys = FILAMENT_OPTIONS_WITH_VARIANT.to_vec();
    keys.push("filament_self_index");
    let (total, _) = c.get_extruder_nozzle_volume_count(extruders);
    let printer = c.clone();
    let columns = Columns { keys: &keys, ..FILAMENT };
    c.update_values_to_printer_extruders_for_multiple_filaments(&printer, columns, extruders, total).unwrap();
}

fn mapped(mut c: DynamicConfig, map: &[i32], volume_map: &[Volume]) -> DynamicConfig {
    c.insert("filament_map", Value::Ints(map.to_vec()));
    if !volume_map.is_empty() {
        c.insert("filament_volume_map", Value::Ints(volume_map.iter().map(|v| *v as i32).collect()));
    }
    c
}

fn standard_and_high_flow() -> DynamicConfig {
    config(vec![
        ("extruder_type", drives(&[Drive::DirectDrive; 2])),
        ("nozzle_volume_type", volumes(&[Volume::Standard, Volume::HighFlow])),
        ("extruder_variant_list", strs(&[BOTH, BOTH])),
    ])
}

#[test]
fn multiple_filaments_resolve_per_filament_slots() {
    let mut c = mapped(hybrid_printer(), &[2, 2], &[Volume::Standard, Volume::HighFlow]);
    add_filament_arrays(&mut c);
    expand_filaments(&mut c, 2);
    assert_eq!(floats_of(&c, "filament_max_volumetric_speed"), [12., 21.]);
    assert_eq!(floats_of(&c, "fan_max_speed"), [15., 80.]);
    assert_eq!(c.bools("filament_multitool_ramming").unwrap(), [0, 1]);
    assert_eq!(c.strings("filament_extruder_variant").unwrap(), [STD, HF]);
    assert_eq!(c.ints("filament_self_index").unwrap(), [1, 2]);

    // a volume map not sized to the filament count is ignored
    let mut c = mapped(hybrid_printer(), &[2, 2], &[Volume::Standard]);
    add_filament_arrays(&mut c);
    expand_filaments(&mut c, 2);
    assert_eq!(floats_of(&c, "filament_max_volumetric_speed"), [12., 13.]);
    assert_eq!(c.ints("filament_self_index").unwrap(), [1, 2]);

    let mut c = mapped(hybrid_printer(), &[2], &[Volume::HighFlow]);
    c.insert("filament_self_index", Value::Ints(vec![1, 1]));
    c.insert("filament_extruder_variant", strs(&[STD, HF]));
    c.insert("filament_max_volumetric_speed", floats(&[12., 20.]));
    expand_filaments(&mut c, 2);
    assert_eq!(floats_of(&c, "filament_max_volumetric_speed"), [20.]);
    assert_eq!(c.ints("filament_self_index").unwrap(), [1]);

    // without Hybrid or extra slots the volume map is not consulted
    let mut c = mapped(standard_and_high_flow(), &[1, 2], &[Volume::HighFlow, Volume::Standard]);
    add_filament_arrays(&mut c);
    assert_eq!(c.get_extruder_nozzle_volume_count(2).0, 2);
    expand_filaments(&mut c, 2);
    assert_eq!(floats_of(&c, "filament_max_volumetric_speed"), [12., 21.]);
    assert_eq!(c.ints("filament_self_index").unwrap(), [1, 2]);
}

#[test]
fn a_variant_option_shorter_than_the_slots_keeps_its_first_value() {
    let mut c = mapped(standard_and_high_flow(), &[1, 2], &[]);
    add_filament_arrays(&mut c);
    for (key, values) in
        [("filament_cooling_before_tower", &[10.][..]), ("filament_ramming_volumetric_speed", &[-1., -2.])]
    {
        let mut option = ConfigOption::from(floats(values));
        option.nullable = true;
        c.insert(key, option);
    }
    expand_filaments(&mut c, 2);
    assert_eq!(floats_of(&c, "filament_cooling_before_tower"), [10., 10.]);
    assert_eq!(floats_of(&c, "filament_ramming_volumetric_speed"), [-1., -1.]);
    assert_eq!(floats_of(&c, "filament_max_volumetric_speed"), [12., 21.]);
}

fn single_variant(volume: Volume, variant: &str) -> DynamicConfig {
    config(vec![
        ("extruder_type", drives(&[Drive::DirectDrive])),
        ("nozzle_volume_type", volumes(&[volume])),
        ("extruder_variant_list", strs(&[variant])),
        ("filament_diameter", floats(&[1.75, 1.75])),
        ("filament_self_index", Value::Ints(vec![1, 1, 2])),
        ("filament_extruder_variant", strs(&[STD, HF, STD])),
        ("filament_max_volumetric_speed", floats(&[12., 20., 13.])),
        ("filament_map", Value::Ints(vec![1, 1])),
    ])
}

#[test]
fn a_single_variant_printer_picks_each_filaments_variant() {
    for (volume, variant, speeds) in [(Volume::Standard, STD, [12., 13.]), (Volume::HighFlow, HF, [20., 13.])] {
        let mut c = single_variant(volume, variant);
        c.insert("nozzle_diameter", floats(&[0.4]));
        assert!(!c.support_different_extruders().0);
        assert!(c.has_multi_variant_filament());
        expand_filaments(&mut c, 1);
        assert_eq!(floats_of(&c, "filament_max_volumetric_speed"), speeds);
        assert_eq!(c.ints("filament_self_index").unwrap(), [1, 2]);
    }
    // a filament map shorter than the filament count keeps every filament
    let mut c = single_variant(Volume::Standard, STD);
    c.insert("filament_map", Value::Ints(vec![1]));
    expand_filaments(&mut c, 1);
    assert_eq!(floats_of(&c, "filament_max_volumetric_speed"), [12., 13.]);
    assert_eq!(c.ints("filament_self_index").unwrap(), [1, 2]);
}

#[test]
fn has_multi_variant_filament_needs_more_than_one_variant() {
    let mut c = config(vec![("filament_diameter", floats(&[1.75, 1.75]))]);
    c.insert("filament_extruder_variant", strs(&[STD, "Bowden Standard"]));
    assert!(!c.has_multi_variant_filament());
    c.insert("filament_extruder_variant", strs(&[STD, HF, STD]));
    assert!(c.has_multi_variant_filament());
}

#[test]
fn multi_to_multi_2_sizes_the_destination_row() {
    let dst_variants: Vec<String> = [STD, HF, STD, HF].map(String::from).into();
    let source: Vec<String> = [STD].map(String::from).into();
    let keys = ["outer_wall_speed"];
    let nullable = |values: &[f64]| {
        let mut option = ConfigOption::from(floats(values));
        option.nullable = true;
        config(vec![("outer_wall_speed", option.value)])
    };
    let run = |old: &[String], new: &[String], dst: &[f64]| {
        let mut object = nullable(&[42.]);
        object.update_values_from_multi_to_multi_2(old, new, &nullable(dst), &keys).map(|()| object)
    };

    let out = run(&source, &dst_variants, &[200.]).unwrap();
    let out = floats_of(&out, "outer_wall_speed");
    assert_eq!(out.len(), 4);
    assert_eq!((out[0], out[2]), (42., 42.));
    assert!(out[1].is_nan() && out[3].is_nan(), "{out:?}");

    let out = run(&source, &dst_variants, &[200., 500., 210., 510.]).unwrap();
    assert_eq!(floats_of(&out, "outer_wall_speed"), [42., 500., 42., 510.]);

    let two: Vec<String> = [STD, STD].map(String::from).into();
    let out = run(&two, &dst_variants[..2], &[200., 500.]).unwrap();
    assert_eq!(floats_of(&out, "outer_wall_speed"), [42., 500.]);

    assert!(run(&source, &[], &[200.]).is_err());
}

#[test]
fn get_index_for_extruder_without_a_matching_column() {
    let mut c = config(vec![("print_extruder_id", Value::Ints(vec![1])), ("print_extruder_variant", strs(&[STD]))]);
    let index = |c: &DynamicConfig, id, drive| c.get_index_for_extruder(id, PROCESS, drive, Volume::Standard, 1);
    assert_eq!(index(&c, 1, Drive::DirectDrive), Some(0));
    assert_eq!(index(&c, 2, Drive::DirectDrive), None);
    for variant in [STD, "Bowden"] {
        c.insert("print_extruder_variant", strs(&[variant]));
        assert_eq!(index(&c, 1, Drive::Bowden), None);
        let name = get_extruder_variant_string(Drive::Bowden, Volume::Standard);
        let names = c.strings("print_extruder_variant").unwrap();
        assert_eq!(find_variant_index(&name, Some(1), names, c.ints("print_extruder_id").unwrap()), Some(0));
    }
}

#[test]
fn get_index_for_extruder_scales_by_the_stride() {
    let c =
        config(vec![("printer_extruder_id", Value::Ints(vec![1, 2])), ("printer_extruder_variant", strs(&[STD, HF]))]);
    for stride in [1, 2] {
        let index = |id, v| c.get_index_for_extruder(id, MACHINE, Drive::DirectDrive, v, stride);
        assert_eq!(index(1, Volume::Standard), Some(0));
        assert_eq!(index(2, Volume::HighFlow), Some(stride));
    }
}

#[test]
fn a_single_value_goes_to_every_filament_variant() {
    let mut c = config(vec![("filament_self_index", Value::Ints(vec![1, 1, 2]))]);
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    c.load_ini("pressure_advance = 0.021", &mut context).unwrap();
    assert_eq!(floats_of(&c, "pressure_advance"), [0.021; 3]);
}

#[test]
fn set_num_extruders_gives_every_variant_a_pair_of_machine_limits() {
    let speed = |c: &DynamicConfig| floats_of(c, "machine_max_speed_x").to_vec();
    let mut full = DynamicConfig::full_print_config();

    let mut c = full.clone();
    c.insert("machine_max_speed_x", floats(&[500., 200.]));
    c.set_num_extruders(3).unwrap();
    assert_eq!(c.strings("printer_extruder_variant").unwrap().len(), 3);
    assert_eq!(speed(&c), [500., 200., 500., 500., 500., 500.]);

    let mut c = full.clone();
    c.insert("machine_max_speed_x", floats(&[500., 200., 400., 150., 300., 100.]));
    c.set_num_extruders(3).unwrap();
    assert_eq!(speed(&c), [500., 200., 400., 150., 300., 100.]);
    c.set_num_extruders(2).unwrap();
    assert_eq!(speed(&c), [500., 200., 400., 150.]);

    full.insert("extruder_variant_list", strs(&[BOTH, BOTH]));
    let per_variant = [500., 200., 510., 210., 520., 220., 530., 230.];
    full.insert("machine_max_speed_x", floats(&per_variant));
    full.set_num_extruders(2).unwrap();
    assert_eq!(speed(&full), per_variant);
    full.insert("machine_max_speed_x", floats(&[500., 200.]));
    full.set_num_extruders(2).unwrap();
    assert_eq!(speed(&full), [500., 200., 500., 500., 500., 500., 500., 500.]);
}

#[test]
fn drying_options_are_rebuilt_in_slot_order() {
    const LIMITS: &str = "filament_dev_ams_drying_ams_limitations";
    const TEMPERATURE: &str = "filament_dev_ams_drying_temperature";
    const TIME: &str = "filament_dev_chamber_drying_time";
    let two = config(vec![(LIMITS, strs(&["1", "0"])), (TEMPERATURE, floats(&[45., 45., 55., 55.]))]);
    let one = config(vec![(LIMITS, strs(&["1"])), (TEMPERATURE, floats(&[65., 65., 75., 75.]))]);
    let mut none = DynamicConfig::default();
    let mut c = config(vec![(LIMITS, strs(&["0", "0", "0"])), (TIME, floats(&[12., 8., 12.]))]);

    c.set_filament_dev_options(&[&two, &one, &two], &[]).unwrap();
    assert_eq!(c.strings(LIMITS).unwrap(), ["1", "0", "1", "1", "0"]);
    assert_eq!(floats_of(&c, TEMPERATURE), [45., 45., 55., 55., 65., 65., 75., 75., 45., 45., 55., 55.]);
    assert_eq!(floats_of(&c, TIME), [12., 8., 12.]);

    c.set_filament_dev_options(&[&two, &none], &[]).unwrap();
    assert_eq!(c.strings(LIMITS).unwrap(), ["1", "0", ""]);

    c.set_filament_dev_options(&[&one, &two], &[TEMPERATURE]).unwrap();
    let mut counts = c.strings("filament_dev_value_count").unwrap().to_vec();
    counts.sort();
    assert_eq!(counts, [format!("{LIMITS}:1,2"), format!("{TEMPERATURE}:4,1")]);
    assert_eq!(c.strings(LIMITS).unwrap(), ["1", "1", "0"]);

    none.insert(LIMITS, strs(&[]));
    c.set_filament_dev_options(&[&none, &two], &[]).unwrap();
    assert_eq!(c.strings(LIMITS).unwrap(), ["", "1", "0"]);
}

#[test]
fn mixed_filament_metadata_is_sized_to_the_filament_count() {
    let mut c = config(vec![
        ("filament_is_mixed", Value::Bools(vec![0, 0, 1])),
        ("filament_mixed_components", strs(&["", "", "1,2"])),
        ("filament_mixed_gradient", Value::Bools(vec![0])),
        ("filament_mixed_gradient_range", strs(&[""])),
    ]);
    c.resize_mixed_filament_metadata(3, 3);
    assert_eq!(c.bools("filament_is_mixed").unwrap(), [0, 0, 1]);
    assert_eq!(c.strings("filament_mixed_components").unwrap(), ["", "", "1,2"]);
    assert_eq!(c.bools("filament_mixed_gradient").unwrap(), [0, 0, 0]);
    assert_eq!(c.strings("filament_mixed_gradient_range").unwrap(), ["", "", ""]);
    assert_eq!(c.strings("filament_mixed_gradient_curve").unwrap(), ["", "", ""]);
    c.resize_mixed_filament_metadata(2, 4);
    assert_eq!(c.bools("filament_is_mixed").unwrap(), [0; 4]);
    assert_eq!(c.strings("filament_mixed_components").unwrap(), ["", "", "", ""]);
}

#[test]
fn every_filament_gets_a_variant_column_unless_the_index_does_not_cover_them() {
    let run = |ids: &[i32], variants: &[&str], n| {
        let mut c = config(vec![
            ("filament_self_index", Value::Ints(ids.to_vec())),
            ("filament_extruder_variant", strs(variants)),
        ]);
        c.ensure_filament_variant_columns(n);
        (c.ints("filament_self_index").unwrap().to_vec(), c.strings("filament_extruder_variant").unwrap().to_vec())
    };
    let same = |ids: &[i32], variants: &[&str]| (ids.to_vec(), variants.iter().map(|s| (*s).to_owned()).collect());
    assert_eq!(run(&[1, 2], &[STD], 2), same(&[1, 2], &[STD, STD]));
    assert_eq!(run(&[1], &[HF], 3), same(&[1], &[HF]));
    assert_eq!(run(&[1, 1], &[HF], 2), same(&[1, 1], &[HF]));
    assert_eq!(run(&[1, 1, 2, 2], &[STD, HF, STD, HF], 2), same(&[1, 1, 2, 2], &[STD, HF, STD, HF]));
}
