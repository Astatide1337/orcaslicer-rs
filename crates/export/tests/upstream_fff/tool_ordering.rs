//! OrcaSlicer v2.5.5, tests/libslic3r/test_toolordering_nozzle_group.cpp.

use super::{DynamicConfig, Value, apply, cube, set_options, settings};
use orca_config::{
    enums::{FilamentMapMode, NozzleVolumeType},
    variants::{get_extruder_nozzle_stats, save_extruder_nozzle_stats_to_string},
};
use orca_slicer::print::{
    grouping::{AmsSlot, AmsSlots, NozzleGroups, Rules},
    tool_ordering::parse_cyclic_order,
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn nozzle_count_controls_the_multinozzle_gate() {
    let default = settings(&[]);
    assert!(default.get("extruder_nozzle_stats").is_some());
    let count = |config| apply(cube(), config, false).settings.config.extruder_max_nozzle_count;
    let has_multiple = |values: &[i32]| values.iter().any(|&n| n > 1);
    assert!(default.get("extruder_max_nozzle_count").is_some());
    assert!(!has_multiple(&count(default)));
    assert!(has_multiple(&[1, 6]));
}

fn grouping(config: DynamicConfig, layers: &[Vec<usize>], mode: FilamentMapMode) -> NozzleGroups {
    let print = apply(cube(), config, false);
    Rules::of(&print).unwrap().group(&layers.to_vec(), mode).unwrap()
}

#[test]
fn single_nozzle_grouping_follows_the_extruder_map() {
    let single = grouping(
        settings(&[
            ("filament_colour", "#FF0000;#00FF00;#0000FF"),
            ("filament_diameter", "1.75,1.75,1.75"),
            ("filament_map", "1,1,1"),
        ]),
        &[vec![0, 1, 2]],
        FilamentMapMode::Manual,
    );
    for filament in 0..3 {
        assert_eq!(single.row(0)[filament], 0);
        assert_eq!(single.nozzle(filament).unwrap().extruder, 0);
        assert_eq!(single.first_of(filament).unwrap(), 0);
    }
    assert!(!single.moves);

    let dual = grouping(
        settings(&[
            ("nozzle_diameter", "0.4,0.4"),
            ("filament_colour", "#FF0000;#00FF00;#0000FF;#FFFF00"),
            ("filament_diameter", "1.75,1.75,1.75,1.75"),
            ("filament_map", "1,2,1,2"),
        ]),
        &[vec![0, 1, 2, 3]],
        FilamentMapMode::Manual,
    );
    assert_eq!(dual.map, [0, 1, 0, 1]);
    for filament in 0..4 {
        assert_eq!(dual.map[filament], dual.nozzle(filament).unwrap().extruder);
    }
}

#[test]
fn six_nozzle_cluster_resolves_distinct_stable_nozzles() {
    let group = grouping(
        settings(&[
            ("nozzle_diameter", "0.4,0.4"),
            ("extruder_max_nozzle_count", "1,6"),
            ("extruder_nozzle_stats", ";Standard#6"),
            ("filament_colour", "#FF0000;#00FF00;#0000FF;#FFFF00"),
            ("filament_diameter", "1.75,1.75,1.75,1.75"),
            ("filament_map", "2,2,2,2"),
            ("filament_volume_map", "0,0,0,0"),
            ("filament_nozzle_map", "0,1,2,3"),
        ]),
        &[vec![0, 1, 2, 3]],
        FilamentMapMode::NozzleManual,
    );
    let mut distinct = BTreeSet::new();
    for filament in 0..4 {
        assert_eq!(group.nozzle(filament).unwrap().extruder, 1);
        assert!(group.map[filament] < group.nozzles.len());
        distinct.insert(group.map[filament]);
    }
    assert_eq!(distinct.len(), 4);
    for filament in 0..4 {
        let base = group.map[filament];
        assert_eq!(group.row(0)[filament], base);
        assert_eq!(group.row(5)[filament], base);
        let first = group.first_of(filament).unwrap();
        assert_eq!(group.nozzles[first].extruder, 1);
        assert_eq!(first, base);
    }
}

#[test]
fn grouping_context_spans_filament_count_with_mis_sized_arrays() {
    let mut config = settings(&[
        ("nozzle_diameter", "0.4"),
        ("extruder_max_nozzle_count", "6"),
        ("extruder_nozzle_stats", "Standard#6"),
        ("filament_colour", "#FF0000;#00FF00;#0000FF;#FFFF00"),
        ("filament_type", "PLA"),
        ("filament_is_support", "0"),
        ("filament_diameter", "1.75,1.75,1.75,1.75"),
        ("filament_map", "1,1,1,1"),
        ("flush_multiplier", "1"),
    ]);
    config.insert("flush_volumes_matrix", Value::Floats(vec![140.; 16]));
    let model = cube();
    let mut print = apply(model.clone(), config.clone(), false);
    assert!(print.settings.config.filament_type.len() < print.settings.config.filament_colour.len());
    let layers = vec![vec![0, 1], vec![1, 2], vec![2, 3]];
    let group = Rules::of(&print).unwrap().group(&layers, FilamentMapMode::AutoForFlush).unwrap();
    assert_eq!(group.extruders().len(), 4);
    for f in 0..4 {
        assert_eq!(group.nozzle(f).unwrap().extruder, 0);
    }
    set_options(&mut config, &[("filament_ids", "a;b;c;d;e;f")]);
    print.apply(model, config).unwrap();
    let group = Rules::of(&print).unwrap().group(&layers, FilamentMapMode::AutoForFlush).unwrap();
    assert_eq!(group.extruders().len(), 4);
}

fn master_second(nozzles: usize, colours: &[&str], flush: [f64; 2]) -> DynamicConfig {
    let mut config = settings(&[
        ("nozzle_diameter", "0.4,0.4"),
        ("extruder_type", "Direct Drive,Direct Drive"),
        ("nozzle_volume_type", "Standard,Standard"),
        ("extruder_ams_count", "1#0|4#1;1#0|4#1"),
        ("master_extruder_id", "2"),
        ("machine_load_filament_time", "29"),
        ("machine_unload_filament_time", "29"),
        ("flush_multiplier", "1,1"),
    ]);
    let n = colours.len();
    config.insert("extruder_max_nozzle_count", Value::Ints(vec![1, nozzles as i32]));
    config.insert("extruder_nozzle_stats", Value::Strings(vec!["Standard#1".into(), format!("Standard#{nozzles}")]));
    config.insert("filament_colour", Value::Strings(colours.iter().map(|s| (*s).into()).collect()));
    config.insert("filament_type", Value::Strings(vec!["PLA".into(); n]));
    config.insert("filament_is_support", Value::Bools(vec![0; n]));
    config.insert("filament_diameter", Value::Floats(vec![1.75; n]));
    config.insert("filament_map", Value::Ints(vec![2; n]));
    config.insert(
        "flush_volumes_matrix",
        Value::Floats(
            flush
                .into_iter()
                .flat_map(|volume| (0..n * n).map(move |i| if i / n == i % n { 0. } else { volume }))
                .collect(),
        ),
    );
    config
}

fn slot(color: &str, material: &str, tray: &str, id: &str) -> AmsSlot {
    AmsSlot { color: color.into(), material: material.into(), tray: tray.into(), id: id.into(), support: false }
}

fn ams_group(
    config: DynamicConfig,
    slots: Option<AmsSlots>,
    layers: Vec<Vec<usize>>,
    mode: FilamentMapMode,
) -> NozzleGroups {
    let mut print = apply(cube(), config, false);
    print.settings.is_bbl_printer = true;
    print.settings.ams_slots = slots;
    Rules::of(&print).unwrap().group(&layers, mode).unwrap()
}

fn one_pla_slots() -> AmsSlots {
    [
        vec![slot("#F98C36", "PLA", "A1", ""), slot("#BCBCBC", "PETG", "A2", "")],
        vec![slot("#F95D73", "PETG", "Ext", "")],
    ]
}

#[test]
fn filament_saving_grouping_uses_the_loaded_extruder() {
    let group = ams_group(
        master_second(1, &["#F98C36"], [100.; 2]),
        Some(one_pla_slots()),
        vec![vec![0]; 3],
        FilamentMapMode::AutoForFlush,
    );
    assert_eq!(group.nozzle(0).unwrap().extruder, 0);
}

#[test]
fn filament_switcher_keeps_a_lone_filament_on_master() {
    let mut config = master_second(1, &["#F98C36"], [100.; 2]);
    set_options(&mut config, &[("has_filament_switcher", "1")]);
    let group = ams_group(config, Some(one_pla_slots()), vec![vec![0]; 3], FilamentMapMode::AutoForFlush);
    assert_eq!(group.nozzle(0).unwrap().extruder, 1);
}

#[test]
fn without_loaded_filament_a_lone_filament_stays_on_master() {
    let group =
        ams_group(master_second(1, &["#F98C36"], [100.; 2]), None, vec![vec![0]; 3], FilamentMapMode::AutoForFlush);
    assert_eq!(group.nozzle(0).unwrap().extruder, 1);
}

#[test]
fn unmatched_ams_inventory_preserves_master_group_preference() {
    let slots = [vec![slot("#FF0000", "PETG", "A1", "")], vec![slot("#F95D73", "PETG", "Ext", "")]];
    let group = ams_group(
        master_second(1, &["#FFFFFF", "#000000", "#808080"], [10., 100.]),
        Some(slots),
        vec![vec![0], vec![1], vec![2], vec![0], vec![1], vec![2]],
        FilamentMapMode::AutoForFlush,
    );
    assert_eq!((0..3).filter(|&f| group.nozzle(f).unwrap().extruder == 1).count(), 2);
}

#[test]
fn convenience_mode_matches_the_loaded_filament_subtype() {
    for nozzles in [1, 6] {
        let mut config = master_second(nozzles, &["#FFFFFF"], [100.; 2]);
        set_options(&mut config, &[("filament_ids", "GFA00")]);
        let slots = [vec![slot("#FFFFFF", "PLA", "A1", "GFL99")], vec![slot("#FFFFFF", "PLA", "A2", "GFA00")]];
        let group = ams_group(config, Some(slots), vec![vec![0]; 3], FilamentMapMode::AutoForMatch);
        assert_eq!(group.nozzle(0).unwrap().extruder, 1, "{nozzles}");
    }
}

#[test]
fn filament_saving_multinozzle_grouping_uses_the_loaded_extruder() {
    let slots = [
        vec![slot("#F98C36", "PLA", "A1", ""), slot("#FFFFFF", "PLA", "A2", "")],
        vec![slot("#F95D73", "PETG", "Ext", "")],
    ];
    let group = ams_group(
        master_second(6, &["#F98C36", "#FFFFFF"], [100.; 2]),
        Some(slots),
        vec![vec![0], vec![1], vec![0]],
        FilamentMapMode::AutoForFlush,
    );
    assert_eq!(group.nozzle(0).unwrap().extruder, 0);
    assert_eq!(group.nozzle(1).unwrap().extruder, 0);
}

#[test]
fn nozzle_inventory_round_trips_through_save_and_parse() {
    use NozzleVolumeType::{HighFlow, Standard};
    let inventory = [BTreeMap::from([(Standard, 1)]), BTreeMap::from([(Standard, 5), (HighFlow, 1)])];
    assert_eq!(get_extruder_nozzle_stats(&save_extruder_nozzle_stats_to_string(&inventory)), inventory);
}

#[test]
fn only_used_filaments_are_merged() {
    let old = [1, 1, 2, 1];
    let new = [2, 2, 1, 2];
    assert_eq!(orca_toolorder::filament::update_used(&old, &new, &[0, 2]), [2, 1, 1, 1]);
    assert_eq!(orca_toolorder::filament::update_used(&old, &new, &[]), old);
}

#[test]
fn cyclic_order_parses_one_based_user_sequences() {
    for (text, expected) in [
        ("3,2,1,4", &[2, 1, 0, 3][..]),
        (" 3 , 2 ,1, 4 ", &[2, 1, 0, 3]),
        ("0,5,-1,2", &[1]),
        ("2,2,1,2", &[1, 0]),
        ("3,abc,,2,x1", &[2, 1]),
        ("3,2x,1", &[2, 0]),
        ("", &[]),
        ("3,1", &[2, 0]),
    ] {
        assert_eq!(parse_cyclic_order(text, 4), expected, "{text:?}");
    }
}

fn bowden_group(
    master: i32,
    colours: &[&str],
    objects: &[i32],
    layer: Vec<usize>,
    options: &[(&str, &str)],
    volume: impl Fn(usize, usize) -> f64 + Copy,
) -> NozzleGroups {
    let mut config = master_second(1, colours, [100.; 2]);
    config.insert("master_extruder_id", Value::Int(master));
    set_options(&mut config, &[("extruder_type", "Direct Drive,Bowden")]);
    set_options(&mut config, options);
    let n = colours.len();
    let block = (0..n * n).map(move |i| {
        let (from, to) = (i / n, i % n);
        if from == to { 0. } else { volume(from, to) }
    });
    config.insert("flush_volumes_matrix", Value::Floats(block.clone().chain(block).collect()));
    let mut model = super::Model::default();
    for &filament in objects {
        let object = super::add_cube(&mut model, "cube", 0.);
        object.config.insert("extruder", Value::Int(filament));
    }
    let mut print = apply(model, config, false);
    print.settings.is_bbl_printer = true;
    Rules::of(&print).unwrap().group(&vec![layer; 3], FilamentMapMode::AutoForFlush).unwrap()
}

#[test]
fn filament_saving_grouping_puts_the_support_interface_on_bowden() {
    let group = bowden_group(
        1,
        &["#FFFFFF", "#000000"],
        &[1],
        vec![0, 1],
        &[("support_filament", "1"), ("support_interface_filament", "2")],
        |_, _| 100.,
    );
    assert_eq!(group.nozzle(0).unwrap().extruder, 0);
    assert_eq!(group.nozzle(1).unwrap().extruder, 1);
}

#[test]
fn filament_saving_grouping_keeps_support_only_filament_on_bowden() {
    for master in [1, 2] {
        let (model, support) = if master == 1 { (300., 20.) } else { (20., 300.) };
        let group = bowden_group(
            master,
            &["#FFFFFF", "#000000", "#808080"],
            &[1, 2],
            vec![0, 1, 2],
            &[("support_filament", "1"), ("support_interface_filament", "3")],
            |from, to| if from < 2 && to < 2 { model } else { support },
        );
        assert_eq!(group.nozzle(2).unwrap().extruder, 1, "{master}");
    }
}

#[test]
fn model_and_support_filament_is_grouped_as_model_filament() {
    for mixed in [false, true] {
        let mut options = vec![("support_interface_filament", "2")];
        if mixed {
            options.extend([("filament_is_mixed", "0,0,0,1"), ("filament_mixed_components", ";;;1,2")]);
        }
        let objects = if mixed { &[4, 3][..] } else { &[1, 2, 3] };
        let group = bowden_group(
            1,
            &["#FFFFFF", "#000000", "#808080", "#404040"],
            objects,
            vec![0, 1, 2],
            &options,
            |from, to| if matches!((from, to), (1, 2) | (2, 1)) { 20. } else { 300. },
        );
        assert_eq!(group.nozzle(1).unwrap().extruder, 0, "mixed={mixed}");
    }
}

#[test]
fn hybrid_inventory_resolves_only_concrete_nozzle_volumes() {
    use NozzleVolumeType::{HighFlow, Hybrid, Standard};
    let mut config = settings(&[
        ("nozzle_diameter", "0.4,0.4"),
        ("extruder_nozzle_stats", "Standard#1;Standard#1|High Flow#1"),
        ("filament_diameter", "1.75,1.75,1.75"),
        ("filament_colour", "#FF0000;#00FF00;#0000FF"),
        ("filament_map", "1,2,2"),
        ("filament_nozzle_map", "0,1,2"),
    ]);
    let stats = get_extruder_nozzle_stats(config.strings("extruder_nozzle_stats").unwrap());
    assert_eq!(stats.len(), 2);
    assert_eq!(stats[1].len(), 2);
    let volumes = [Standard as i32, HighFlow as i32, Standard as i32];
    config.insert("filament_volume_map", Value::Ints(volumes.to_vec()));
    let group = grouping(config.clone(), &[vec![0, 1, 2]], FilamentMapMode::NozzleManual);
    assert_eq!(group.volumes(), volumes);
    for filament in 0..3 {
        assert_ne!(group.volumes()[filament], Hybrid as i32);
    }

    config.insert("filament_volume_map", Value::Ints(vec![Standard as i32, Hybrid as i32, Standard as i32]));
    let print = apply(cube(), config, false);
    assert!(Rules::of(&print).unwrap().group(&vec![vec![0, 1, 2]], FilamentMapMode::NozzleManual).is_err());
}

#[test]
fn stitched_sequential_blocks_resolve_their_own_per_layer_nozzles() {
    let print = apply(
        cube(),
        settings(&[
            ("nozzle_diameter", "0.4,0.4"),
            ("extruder_max_nozzle_count", "1,2"),
            ("extruder_nozzle_stats", "Standard#1;Standard#2"),
        ]),
        false,
    );
    let maps = vec![vec![usize::MAX, 1], vec![0, 1], vec![0, 2], vec![0, 2]];
    let filaments = vec![vec![1], vec![0, 1], vec![0, 1], vec![0, 1]];
    let group = NozzleGroups::stitched(&print.settings.config, maps, filaments);
    assert_eq!(group.row(0), [0, 1]);
    assert!(group.moves);
    for (layer, nozzle) in [1, 1, 2, 2].into_iter().enumerate() {
        assert_eq!(group.row(layer)[1], nozzle);
    }
    assert_eq!(group.row(999)[0], 0);
    assert_eq!(group.row(999)[1], 1);
}

#[test]
fn dynamic_selector_exposes_each_nozzle_visited_by_a_filament() {
    let print = apply(
        cube(),
        settings(&[
            ("nozzle_diameter", "0.4,0.4"),
            ("extruder_max_nozzle_count", "1,3"),
            ("extruder_nozzle_stats", "Standard#1;Standard#3"),
        ]),
        false,
    );
    let maps = vec![vec![0, 1, 2], vec![0, 1, 2], vec![0, 1, 3], vec![0, 1, 3]];
    let group = NozzleGroups::stitched(&print.settings.config, maps, vec![vec![0, 1, 2]; 4]);
    assert!(group.moves);
    for (layer, nozzle) in [2, 2, 3, 3].into_iter().enumerate() {
        assert_eq!(group.row(layer)[2], nozzle);
    }
    for layer in [0, 2] {
        assert_eq!(group.nozzles[group.row(layer)[2]].extruder, 1);
    }
    for layer in [0, 3] {
        assert_eq!(group.row(layer)[0], 0);
        assert_eq!(group.row(layer)[1], 1);
    }
    assert_eq!(group.first_of(2).unwrap(), 2);
    assert_eq!(group.all_of(2), BTreeSet::from([2, 3]));
}

#[test]
fn multi_nozzle_reorder_tolerates_filaments_without_assigned_nozzles() {
    let group = grouping(
        settings(&[("nozzle_diameter", "0.4,0.4"), ("filament_map", "1")]),
        &[vec![0]],
        FilamentMapMode::Manual,
    );
    let layers = vec![vec![3], vec![3]];
    let sequence = orca_toolorder::Sequence {
        layers: &layers,
        custom: &[],
        matrices: &[vec![vec![0.]], vec![vec![0.]]],
        status: &orca_toolorder::Status::default(),
    };
    let assignments: Vec<_> = [3].into_iter().filter_map(|f| group.map.get(f).map(|&nozzle| (f, nozzle))).collect();
    let heads: Vec<_> = group.nozzles.iter().map(|n| n.extruder).collect();
    let (_, actual) = sequence.multi_nozzle(&assignments, &heads);
    assert_eq!(actual.len(), layers.len());
    assert_eq!(actual[0], [3]);
    assert_eq!(actual[1], [3]);
}

#[test]
fn nozzle_maps_fill_gaps_without_changing_used_layers() {
    let config = Default::default();
    for (maps, uses, expected) in [
        (
            vec![vec![0, 1], vec![0, usize::MAX], vec![0, usize::MAX], vec![0, 2]],
            vec![vec![0, 1], vec![0], vec![0], vec![0, 1]],
            vec![vec![0, 1], vec![0, 1], vec![0, 1], vec![0, 2]],
        ),
        (
            vec![vec![0, usize::MAX], vec![0, usize::MAX], vec![0, 3]],
            vec![vec![0], vec![0], vec![0, 1]],
            vec![vec![0, 3], vec![0, 3], vec![0, 3]],
        ),
        (vec![], vec![], vec![]),
        (vec![vec![0], vec![0, 1, 2]], vec![vec![0]], vec![vec![0], vec![0, 1, 2]]),
        (vec![vec![2, 1, 0]], vec![vec![0, 1, 2]], vec![vec![2, 1, 0]]),
    ] {
        assert_eq!(NozzleGroups::stitched(&config, maps, uses).layers, expected);
    }
}

fn hybrid_config() -> DynamicConfig {
    let mut config = settings(&[
        ("nozzle_diameter", "0.4,0.4"),
        ("extruder_nozzle_stats", "Standard#1;Standard#1|High Flow#2"),
        ("extruder_type", "Direct Drive,Direct Drive"),
        ("nozzle_volume_type", "Standard,Hybrid"),
        (
            "extruder_variant_list",
            "Direct Drive Standard,Direct Drive High Flow;Direct Drive Standard,Direct Drive High Flow",
        ),
        ("print_extruder_id", "1,1,2,2"),
        (
            "print_extruder_variant",
            "Direct Drive Standard;Direct Drive High Flow;Direct Drive Standard;Direct Drive High Flow",
        ),
        ("filament_type", "PLA;PLA;PLA"),
        ("filament_diameter", "1.75,1.75,1.75"),
        ("filament_colour", "#FF0000;#00FF00;#0000FF"),
        ("filament_map", "1,2,2"),
    ]);
    config.insert(
        "filament_volume_map",
        Value::Ints(vec![
            NozzleVolumeType::Standard as i32,
            NozzleVolumeType::Standard as i32,
            NozzleVolumeType::HighFlow as i32,
        ]),
    );
    config
}

#[test]
fn migrating_filament_expansion_emits_one_column_per_nozzle_variant() {
    use NozzleVolumeType::{HighFlow, Standard};
    use orca_config::{
        enums::ExtruderType::DirectDrive,
        variants::{FILAMENT, FilamentVariantUse},
    };
    let mut config = hybrid_config();
    set_options(
        &mut config,
        &[
            ("filament_map", "1,2"),
            ("filament_self_index", "1,1,2,2"),
            (
                "filament_extruder_variant",
                "Direct Drive Standard;Direct Drive High Flow;Direct Drive Standard;Direct Drive High Flow",
            ),
            ("nozzle_temperature", "220,230,240,250"),
        ],
    );
    let standard = FilamentVariantUse { drive: DirectDrive, volume: Standard, extruder_id: 0 };
    let high = FilamentVariantUse { drive: DirectDrive, volume: HighFlow, extruder_id: 1 };
    let columns = orca_config::variants::Columns {
        keys: &["filament_self_index", "filament_extruder_variant", "nozzle_temperature"],
        ..FILAMENT
    };
    for (volume_map, uses, temperatures) in [
        (
            vec![Standard as i32, HighFlow as i32],
            BTreeMap::from([(0, vec![standard, high]), (1, vec![high])]),
            &[220, 230, 250][..],
        ),
        (vec![Standard as i32, HighFlow as i32], BTreeMap::from([(0, vec![standard])]), &[220, 250][..]),
        (vec![HighFlow as i32], BTreeMap::from([(0, vec![standard])]), &[220, 240][..]),
    ] {
        config.insert("filament_volume_map", Value::Ints(volume_map));
        let mut expanded = config.clone();
        let machine =
            expanded.update_filament_config_values_for_multiple_extruders(&config, columns, 2, 3, &uses).unwrap();
        assert_eq!(expanded.ints("nozzle_temperature").unwrap(), temperatures);
        if temperatures.len() == 3 {
            assert_eq!(expanded.ints("filament_self_index").unwrap(), [1, 1, 2]);
            assert_eq!(
                expanded.strings("filament_extruder_variant").unwrap(),
                ["Direct Drive Standard", "Direct Drive High Flow", "Direct Drive High Flow"]
            );
            assert_eq!(machine, [0, 3, 3]);
        } else {
            assert_eq!(expanded.ints("filament_self_index").unwrap(), [1, 2]);
        }
    }
}

#[test]
fn hybrid_grouping_selects_each_filaments_process_column() {
    let mut config = hybrid_config();
    set_options(&mut config, &[("outer_wall_speed", "30,200,50,500")]);
    let mut print = apply(cube(), config, false);
    let group = NozzleGroups::stitched(&print.settings.config, vec![vec![0, 1, 2]], vec![vec![0, 1, 2]]);
    print.settings.assign_nozzles(group).unwrap();
    let region = &print.settings.default_region_config;
    assert_eq!(
        region.print_extruder_variant,
        ["Direct Drive Standard", "Direct Drive Standard", "Direct Drive High Flow"]
    );
    assert_eq!(region.print_extruder_id, [1, 2, 2]);
    assert_eq!(print.settings.config.filament_map_2, [0, 1, 2]);
}
