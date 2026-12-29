use Role::*;
use orca_config::{
    DynamicConfig, SubstitutionContext, SubstitutionRule, Value,
    enums::{ImexToolLayout, ImexVizTheme},
    imex::*,
    variants::effective_physical_extruder_map,
};
use std::collections::{BTreeMap, BTreeSet};

fn mode_cfg(names: &[&str], tools: &[&str], gcodes: &[&str]) -> DynamicConfig {
    let mut cfg = DynamicConfig::default();
    for (key, list) in KEYS.into_iter().zip([names, tools, gcodes]) {
        if !list.is_empty() {
            cfg.insert(key, Value::Strings(list.iter().map(|v| (*v).to_owned()).collect()));
        }
    }
    cfg
}

fn index(value: Option<usize>) -> i32 {
    value.map_or(-1, |v| v as i32)
}

const PRIMARY_BOX: ZoneBox = ZoneBox::new([10., 5.], [110., 75.]);

fn near(value: [f64; 2], expected: [f64; 2]) {
    for (v, e) in value.into_iter().zip(expected) {
        assert!((v - e).abs() <= 1e-9, "{v} vs {e}");
    }
}

// tests/libslic3r/test_imex_helpers.cpp:33
#[test]
fn effective_map_idex_ghost_color_regression_guard() {
    let default_pem = &[0];
    let pem = effective_physical_extruder_map(Some(default_pem), 2);
    assert_eq!(index(first_filament_for_physical_head(&pem, 0)), 0);
    assert_eq!(index(first_filament_for_physical_head(&pem, 1)), 1);
}

// tests/libslic3r/test_imex_helpers.cpp:42
#[test]
fn pem_non_parallel_mode_has_no_tool() {
    let pem = &[0, 1, 2];
    assert_eq!(imex_pem_tool_for(0, "", pem), -1);
    assert_eq!(imex_pem_tool_for(1, "primary", pem), -1);
    assert_eq!(imex_pem_tool_for(2, "primary", pem), -1);
}

// tests/libslic3r/test_imex_helpers.cpp:51
#[test]
fn pem_empty_map_has_no_tool() {
    let empty_pem = &[];
    assert_eq!(imex_pem_tool_for(0, "copy_mode", empty_pem), -1);
    assert_eq!(imex_pem_tool_for(3, "mirror_mode", empty_pem), -1);
}

// tests/libslic3r/test_imex_helpers.cpp:59
#[test]
fn pem_identity_pem_routes_filament_to_itself() {
    let pem = &[0, 1];
    assert_eq!(imex_pem_tool_for(0, "copy_mode", pem), 0);
    assert_eq!(imex_pem_tool_for(1, "copy_mode", pem), 1);
}

// tests/libslic3r/test_imex_helpers.cpp:66
#[test]
fn pem_mmu_collapse_routes_multiple_logical_slots_to_one_physical() {
    let pem = &[0, 0, 0, 0, 1, 2, 3];
    assert_eq!(imex_pem_tool_for(0, "copy_mode", pem), 0);
    assert_eq!(imex_pem_tool_for(3, "copy_mode", pem), 0);
    assert_eq!(imex_pem_tool_for(6, "copy_mode", pem), 3);
}

// tests/libslic3r/test_imex_helpers.cpp:284
#[test]
fn first_filament_identity_pem() {
    let pem = &[0, 1, 2, 3];
    assert_eq!(index(first_filament_for_physical_head(pem, 0)), 0);
    assert_eq!(index(first_filament_for_physical_head(pem, 1)), 1);
    assert_eq!(index(first_filament_for_physical_head(pem, 2)), 2);
    assert_eq!(index(first_filament_for_physical_head(pem, 3)), 3);
    assert_eq!(index(first_filament_for_physical_head(pem, 4)), -1);
}

// tests/libslic3r/test_imex_helpers.cpp:293
#[test]
fn first_filament_afc_routing() {
    let pem = &[0, 0, 0, 0, 1, 2, 3];
    assert_eq!(index(first_filament_for_physical_head(pem, 0)), 0);
    assert_eq!(index(first_filament_for_physical_head(pem, 1)), 4);
    assert_eq!(index(first_filament_for_physical_head(pem, 2)), 5);
    assert_eq!(index(first_filament_for_physical_head(pem, 3)), 6);
    assert_eq!(index(first_filament_for_physical_head(pem, 5)), -1);
}

// tests/libslic3r/test_imex_helpers.cpp:303
#[test]
fn first_filament_empty_pem() {
    let pem = &[];
    assert_eq!(index(first_filament_for_physical_head(pem, 0)), 0);
    assert_eq!(index(first_filament_for_physical_head(pem, 1)), -1);
}

// tests/libslic3r/test_imex_helpers.cpp:415
#[test]
fn primary_requires_a_marker_or_bare_index() {
    assert_eq!(primary("0:P,1:C"), Some(0));
    assert_eq!(primary("2:P,0:C,1:C"), Some(2));
    assert_eq!(primary("0:C,1:C"), None);
    assert_eq!(primary(""), None);
}

// tests/libslic3r/test_imex_helpers.cpp:429
#[test]
fn filaments_round_trip() {
    let m = filaments("0:3,4:5");
    assert_eq!(m.len(), 2);
    assert_eq!(m[&0], 3);
    assert_eq!(m[&4], 5);
}

// tests/libslic3r/test_imex_helpers.cpp:436
#[test]
fn filaments_whitespace_empty_tokens() {
    let m = filaments("  0 : 3 , , 4:5  ");
    assert_eq!(m.len(), 2);
    assert_eq!(m[&0], 3);
    assert_eq!(m[&4], 5);
}

// tests/libslic3r/test_imex_helpers.cpp:443
#[test]
fn filaments_empty_string() {
    assert!(filaments("").is_empty());
}

// tests/libslic3r/test_imex_helpers.cpp:447
#[test]
fn filaments_a_high_byte_makes_its_token_unparseable() {
    let m = filaments("ÿ0:3,4:5");
    assert_eq!(m.len(), 1);
    assert!(!m.contains_key(&0));
    assert_eq!(m[&4], 5);

    assert!(filaments("0:ÿ").is_empty());
}

// tests/libslic3r/test_imex_helpers.cpp:466
#[test]
fn filaments_absurd_indices_are_rejected_at_parse() {
    assert!(filaments("1:9999").is_empty());
    assert!(filaments("9999:1").is_empty());
    assert!(filaments("1:0").is_empty());
    assert!(filaments("-1:2").is_empty());
    assert!(filaments("1:-2").is_empty());

    let m = filaments("0:9999,1:2");
    assert_eq!(m.len(), 1);
    assert_eq!(m[&1], 2);
}

// tests/libslic3r/test_imex_helpers.cpp:481
#[test]
fn resolve_filament_override_wins() {
    let pem = &[0, 0, 0, 0, 1, 2, 3];
    let plate_map = BTreeMap::from([(0, 3)]);
    assert_eq!(index(resolve_filament_for_head(&plate_map, pem, 0)), 2);
}

// tests/libslic3r/test_imex_helpers.cpp:487
#[test]
fn resolve_filament_fallback_when_unset() {
    let pem = &[0, 0, 0, 0, 1, 2, 3];
    let plate_map = BTreeMap::from([]);
    assert_eq!(index(resolve_filament_for_head(&plate_map, pem, 0)), 0);
    assert_eq!(index(resolve_filament_for_head(&plate_map, pem, 1)), 4);
}

// tests/libslic3r/test_imex_helpers.cpp:494
#[test]
fn resolve_filament_no_routing_for_head() {
    let pem = &[0, 1];
    let plate_map = BTreeMap::from([]);
    assert_eq!(index(resolve_filament_for_head(&plate_map, pem, 2)), -1);
}

// tests/libslic3r/test_imex_helpers.cpp:500
#[test]
fn resolve_filament_override_past_the_filament_count_is_ignored() {
    let pem = &[0, 0, 0, 0, 1, 2, 3];

    assert_eq!(index(resolve_filament_for_head(&BTreeMap::from([(1, 7)]), pem, 1)), 6);

    assert_eq!(index(resolve_filament_for_head(&BTreeMap::from([(1, 8)]), pem, 1)), 4);
    assert_eq!(index(resolve_filament_for_head(&BTreeMap::from([(1, 9999)]), pem, 1)), 4);

    assert_eq!(index(resolve_filament_for_head(&BTreeMap::from([(5, 9999)]), pem, 5)), -1);
}

// tests/libslic3r/test_imex_helpers.cpp:520
#[test]
fn primary_role_marker_authoritative() {
    assert_eq!(primary("0:P,1:C,2:C"), Some(0));
    assert_eq!(primary("1:C,0:P,2:M"), Some(0));
    assert_eq!(primary("1:C,2:M,3:P"), Some(3));
}

// tests/libslic3r/test_imex_helpers.cpp:527
#[test]
fn primary_backwards_compat_plain_index() {
    assert_eq!(primary("0"), Some(0));
    assert_eq!(primary("2"), Some(2));

    assert_eq!(primary("1,2,3"), Some(1));
}

// tests/libslic3r/test_imex_helpers.cpp:534
#[test]
fn primary_explicit_p_beats_bare_index() {
    assert_eq!(primary("1,2:P,3"), Some(2));
}

// tests/libslic3r/test_imex_helpers.cpp:539
#[test]
fn primary_empty_malformed() {
    assert_eq!(primary(""), None);
    assert_eq!(primary(",,"), None);
    assert_eq!(primary("abc:P"), None);
    assert_eq!(primary("-1:P"), None);
}

// tests/libslic3r/test_imex_helpers.cpp:546
#[test]
fn primary_whitespace_tolerant() {
    assert_eq!(primary("  0 : P , 1 : C "), Some(0));
}

// tests/libslic3r/test_imex_helpers.cpp:793
#[test]
fn resolve_filament_ghost_color_fallback() {
    let pem = &[0, 0, 0, 0, 1, 2, 3];
    let no_override = BTreeMap::from([]);
    assert_eq!(index(resolve_filament_for_head(&no_override, pem, 5)), -1);

    let override_on_5 = BTreeMap::from([(5, 7)]);
    assert_eq!(index(resolve_filament_for_head(&override_on_5, pem, 5)), 6);
}

// tests/libslic3r/test_imex_helpers.cpp:804
#[test]
fn role_letter_the_historical_letters_are_pinned() {
    assert_eq!(Primary.letter(), 'P');
    assert_eq!(Copy.letter(), 'C');
    assert_eq!(Mirror.letter(), 'M');
    assert_eq!(Span.letter(), 'S');
}

// tests/libslic3r/test_imex_helpers.cpp:831
#[test]
fn role_suffix_the_historical_letters_are_pinned() {
    assert_eq!(Role::read("P"), Primary);
    assert_eq!(Role::read("C"), Copy);
    assert_eq!(Role::read("M"), Mirror);
    assert_eq!(Role::read("S"), Span);
}

// tests/libslic3r/test_imex_helpers.cpp:840
#[test]
fn role_suffix_anything_unrecognised_stays_copy() {
    assert_eq!(Role::read(""), Copy);
    assert_eq!(Role::read("X"), Copy);
    assert_eq!(Role::read("p"), Copy);
    assert_eq!(Role::read("PP"), Copy);
}

// tests/libslic3r/test_imex_helpers.cpp:849
#[test]
fn primary_only_an_exact_p_suffix_names_the_primary() {
    assert_eq!(primary("0:C,1:P,2:M"), Some(1));
    assert_eq!(primary("0:PP,1:M"), None);
    assert_eq!(primary("0:p,1:M"), None);
    assert_eq!(primary("0,1,2"), Some(0));
}

// tests/libslic3r/test_imex_helpers.cpp:858
#[test]
fn active_tools_span_role_parsed_from_s_suffix() {
    let out = parse("0:P,1:S,2:M,3:M");
    assert_eq!(out.len(), 4);
    assert_eq!(out[0].0, 0);
    assert_eq!(out[0].1, Primary);
    assert_eq!(out[1].0, 1);
    assert_eq!(out[1].1, Span);
    assert_eq!(out[2].0, 2);
    assert_eq!(out[2].1, Mirror);
    assert_eq!(out[3].0, 3);
    assert_eq!(out[3].1, Mirror);
}

// tests/libslic3r/test_imex_helpers.cpp:871
#[test]
fn active_tools_span_suffix_whitespace_tolerant() {
    let out = parse("  0 : P , 1 : S ");
    assert_eq!(out.len(), 2);
    assert_eq!(out[1].1, Span);
}

// tests/libslic3r/test_imex_helpers.cpp:897
#[test]
fn gantries_paired_gantry_mc_mirror_aggregates() {
    let g = group_by_gantry("0:P,1:S,2:M,3:M", 2);
    assert_eq!(g.primary_phys, 0);
    assert_eq!(g.primary_gantry, 0);
    assert!(g.span_on_primary);
    assert_eq!(g.groups.len(), 2);

    assert_eq!(g.groups[0].gantry_index, 0);
    assert!(!g.groups[0].aggregate);
    assert_eq!(g.groups[0].tools.len(), 2);

    assert_eq!(g.groups[1].gantry_index, 1);
    assert!(g.groups[1].aggregate);
    assert_eq!(g.groups[1].representative_phys, 2);
    assert_eq!(g.groups[1].representative_role, Mirror);
}

// tests/libslic3r/test_imex_helpers.cpp:916
#[test]
fn gantries_4_independent_copies_no_span_stay_per_tool() {
    let g = group_by_gantry("0:P,1:C,2:M,3:M", 2);
    assert!(!g.span_on_primary);
    assert_eq!(g.groups.len(), 2);
    assert!(!g.groups[0].aggregate);
    assert!(!g.groups[1].aggregate);
}

// tests/libslic3r/test_imex_helpers.cpp:927
#[test]
fn gantries_non_primary_gantry_with_single_tool_stays_per_tool() {
    let g = group_by_gantry("0:P,1:S,2:M", 2);
    assert!(g.span_on_primary);
    assert_eq!(g.groups.len(), 2);
    assert_eq!(g.groups[1].gantry_index, 1);
    assert_eq!(g.groups[1].tools.len(), 1);
    assert!(!g.groups[1].aggregate);
}

// tests/libslic3r/test_imex_helpers.cpp:938
#[test]
fn gantries_mixed_role_non_primary_gantry_falls_back() {
    let g = group_by_gantry("0:P,1:S,2:C,3:M", 2);
    assert!(g.span_on_primary);
    assert_eq!(g.groups.len(), 2);
    assert!(!g.groups[1].aggregate);
}

// tests/libslic3r/test_imex_helpers.cpp:947
#[test]
fn gantries_idex_tpg_1_never_aggregates() {
    let g = group_by_gantry("0:P,1:M", 1);
    assert!(!g.span_on_primary);
    assert_eq!(g.groups.len(), 2);
    assert!(!g.groups[0].aggregate);
    assert!(!g.groups[1].aggregate);
}

// tests/libslic3r/test_imex_helpers.cpp:957
#[test]
fn gantries_empty_no_primary_returns_empty_grouping() {
    let g = group_by_gantry("", 2);
    assert_eq!(g.primary_phys, -1);
    assert!(g.groups.is_empty());
}

// tests/libslic3r/test_imex_helpers.cpp:963
#[test]
fn gantries_column_pairing_picks_correct_representative() {
    let g = group_by_gantry("0:S,1:P,2:M,3:M", 2);
    assert_eq!(g.primary_phys, 1);
    assert!(g.span_on_primary);
    assert_eq!(g.groups.len(), 2);
    assert_eq!(g.groups[1].gantry_index, 1);
    assert_eq!(g.groups[1].representative_phys, 3);
}

// tests/libslic3r/test_imex_helpers.cpp:1556
#[test]
fn pem_a_filament_id_past_the_end_of_the_map_has_no_tool() {
    let pem = &[0, 0, 1, 2];

    assert_eq!(imex_pem_tool_for(4, "copy_mode", pem), -1);
    assert_eq!(imex_pem_tool_for(9, "copy_mode", pem), -1);
    assert_eq!(imex_pem_tool_for(usize::MAX, "copy_mode", pem), -1);
}

// tests/libslic3r/test_imex_helpers.cpp:1571
#[test]
fn resolve_filament_answers_in_nozzle_index_space_not_filament_slots() {
    let pem = &[0, 1, 2, 3];

    assert_eq!(index(resolve_filament_for_head(&BTreeMap::new(), pem, 3)), 3);
    assert_eq!(index(resolve_filament_for_head(&BTreeMap::new(), pem, 2)), 2);

    assert_eq!(index(resolve_filament_for_head(&BTreeMap::new(), pem, 9)), -1);
}

// tests/libslic3r/test_imex_helpers.cpp:815
#[test]
fn unique_role_letters() {
    let mut letters = BTreeSet::new();
    let mut roles = BTreeSet::new();
    for role in Role::ALL {
        assert!(letters.insert(role.letter()));
        assert!(roles.insert(role as u8));
    }
    assert_eq!(letters.len(), Role::ALL.len());
}

// tests/libslic3r/test_imex_helpers.cpp:982
#[test]
fn slice_offset_flag_off() {
    for mode in ["copy", "mirror", PRIMARY] {
        near(compute_imex_slice_offset(false, mode, Some(PRIMARY_BOX)), [0., 0.]);
    }
}

// tests/libslic3r/test_imex_helpers.cpp:996
#[test]
fn slice_offset_primary() {
    near(compute_imex_slice_offset(true, PRIMARY, Some(PRIMARY_BOX)), [0., 0.]);
}

// tests/libslic3r/test_imex_helpers.cpp:1002
#[test]
fn slice_offset_empty_mode() {
    near(compute_imex_slice_offset(true, "", Some(PRIMARY_BOX)), [0., 0.]);
}

// tests/libslic3r/test_imex_helpers.cpp:1008
#[test]
fn slice_offset_empty_zone() {
    near(compute_imex_slice_offset(true, "copy", None), [0., 0.]);
}

// tests/libslic3r/test_imex_helpers.cpp:1014
#[test]
fn slice_offset_copy() {
    near(compute_imex_slice_offset(true, "copy", Some(PRIMARY_BOX)), [60., 40.]);
}

// tests/libslic3r/test_imex_helpers.cpp:1020
#[test]
fn slice_offset_mirror() {
    near(compute_imex_slice_offset(true, "mirror", Some(PRIMARY_BOX)), [60., 40.]);
}

// tests/libslic3r/test_imex_helpers.cpp:1026
#[test]
fn slice_offset_custom_mode() {
    near(compute_imex_slice_offset(true, "iq-copy", Some(PRIMARY_BOX)), [60., 40.]);
}

// tests/libslic3r/test_imex_helpers.cpp:1033
#[test]
fn slice_offset_tracks_zone() {
    let right = ZoneBox::new([0., -75.], [160., 75.]);
    near(compute_imex_slice_offset(true, "copy", Some(right)), [80., 0.]);
    let left = ZoneBox::new([-160., -75.], [0., 75.]);
    near(compute_imex_slice_offset(true, "mirror", Some(left)), [-80., 0.]);
}

// tests/libslic3r/test_imex_helpers.cpp:1148
#[test]
fn exact_mode_name() {
    let cfg = mode_cfg(
        &[PRIMARY, "copy", "iq-copy"],
        &["0:P", "0:P,1:C", "0:P,1:C,2:C,3:C"],
        &["", "COPY_SCRIPT", "QUAD_SCRIPT"],
    );
    let m = find_mode(&cfg, "copy").unwrap();
    assert_eq!(m.index, 1);
    assert_eq!(m.name, "copy");
    assert_eq!(m.tools, "0:P,1:C");
    assert_eq!(m.gcode, "COPY_SCRIPT");
    assert!(!m.ragged);
    let m = find_mode(&cfg, "iq-copy").unwrap();
    assert_eq!(m.index, 2);
    assert_eq!(m.tools, "0:P,1:C,2:C,3:C");
    assert_eq!(m.gcode, "QUAD_SCRIPT");
}

// tests/libslic3r/test_imex_helpers.cpp:1170
#[test]
fn renamed_mode_is_missing() {
    let cfg = mode_cfg(&[PRIMARY, "copy"], &["0:P", "0:P,1:C"], &["", "COPY_SCRIPT"]);
    assert_eq!(find_mode(&cfg, "copy-renamed"), None);
}

// tests/libslic3r/test_imex_helpers.cpp:1189
#[test]
fn short_tools_are_padded() {
    let cfg = mode_cfg(&[PRIMARY, "copy"], &["0:P"], &["", "COPY_SCRIPT"]);
    let m = find_mode(&cfg, "copy").unwrap();
    assert_eq!(m.index, 1);
    assert!(m.tools.is_empty());
    assert_eq!(m.gcode, "COPY_SCRIPT");
    assert!(m.ragged);
    assert!(!find_mode(&cfg, PRIMARY).unwrap().ragged);
}

// tests/libslic3r/test_imex_helpers.cpp:1209
#[test]
fn short_gcodes_are_padded() {
    let cfg = mode_cfg(&[PRIMARY, "copy"], &["0:P", "0:P,1:C"], &[""]);
    let m = find_mode(&cfg, "copy").unwrap();
    assert_eq!(m.index, 1);
    assert_eq!(m.tools, "0:P,1:C");
    assert!(m.gcode.is_empty());
    assert!(m.ragged);
}

// tests/libslic3r/test_imex_helpers.cpp:1224
#[test]
fn missing_siblings_are_padded() {
    let cfg = mode_cfg(&[PRIMARY, "copy"], &[], &[]);
    let m = find_mode(&cfg, "copy").unwrap();
    assert_eq!(m.index, 1);
    assert!(m.tools.is_empty());
    assert!(m.gcode.is_empty());
    assert!(m.ragged);
}

// tests/libslic3r/test_imex_helpers.cpp:1237
#[test]
fn missing_table_is_empty() {
    let empty = DynamicConfig::default();
    assert_eq!(find_mode(&empty, "copy"), None);
    assert_eq!(find_mode(&empty, PRIMARY), None);
    assert!(table(&empty).is_empty());
    let no_names = mode_cfg(&[], &["0:P,1:C"], &["COPY_SCRIPT"]);
    assert_eq!(find_mode(&no_names, "copy"), None);
    assert!(table(&no_names).is_empty());
}

// tests/libslic3r/test_imex_helpers.cpp:1251
#[test]
fn duplicate_mode_uses_first_row() {
    let names = &[PRIMARY, "copy", "copy"];
    let gcodes = &["", "FIRST", "SECOND"];
    let cfg = mode_cfg(names, &["0:P", "0:P,1:C", "0:P,1:M"], gcodes);
    let m = find_mode(&cfg, "copy").unwrap();
    assert_eq!(m.index, 1);
    assert_eq!(m.tools, "0:P,1:C");
    assert_eq!(m.gcode, "FIRST");
    let ragged = mode_cfg(names, &["0:P"], gcodes);
    let m = find_mode(&ragged, "copy").unwrap();
    assert_eq!(m.index, 1);
    assert!(m.tools.is_empty());
    assert_eq!(m.gcode, "FIRST");
    assert!(m.ragged);
}

// tests/libslic3r/test_imex_helpers.cpp:1281
#[test]
fn table_size_is_set_by_names() {
    let cfg =
        mode_cfg(&[PRIMARY, "copy", "mirror"], &["0:P", "0:P,1:C"], &["", "COPY_SCRIPT", "MIRROR_SCRIPT", "EXTRA"]);
    let rows = table(&cfg);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].index, 0);
    assert_eq!(rows[0].name, PRIMARY);
    assert_eq!(rows[0].tools, "0:P");
    assert!(!rows[0].ragged);
    assert_eq!(rows[1].index, 1);
    assert_eq!(rows[1].name, "copy");
    assert_eq!(rows[1].tools, "0:P,1:C");
    assert_eq!(rows[1].gcode, "COPY_SCRIPT");
    assert!(!rows[1].ragged);
    assert_eq!(rows[2].index, 2);
    assert_eq!(rows[2].name, "mirror");
    assert!(rows[2].tools.is_empty());
    assert_eq!(rows[2].gcode, "MIRROR_SCRIPT");
    assert!(rows[2].ragged);
    assert!(rows.iter().all(|m| m.gcode != "EXTRA"));
}

// tests/libslic3r/test_imex_helpers.cpp:1316
#[test]
fn lookup_agrees_with_table() {
    let cfg = mode_cfg(&[PRIMARY, "copy", "iq-copy"], &["0:P", "0:P,1:C"], &["", "COPY_SCRIPT"]);
    for row in table(&cfg) {
        let m = find_mode(&cfg, &row.name).unwrap();
        assert_eq!(m.index, row.index);
        assert_eq!(m.tools, row.tools);
        assert_eq!(m.gcode, row.gcode);
        assert_eq!(m.ragged, row.ragged);
    }
}

// tests/libslic3r/test_imex_helpers.cpp:1334
#[test]
fn plate_choices_use_table_order() {
    let cfg = mode_cfg(&["copy", "mirror", "copy", "", "primary", "iq-copy"], &[], &[]);
    assert_eq!(choices(&cfg), [PRIMARY, "copy", "mirror", "iq-copy"]);
    assert_eq!(choices(&mode_cfg(&[], &[], &[])), [PRIMARY]);
}

// tests/libslic3r/test_imex_helpers.cpp:1592
#[test]
fn enums_read_stored_values() {
    let mut cfg = DynamicConfig::default();
    cfg.get_or_create("imex_tool_layout").unwrap();
    cfg.get_or_create("imex_viz_theme").unwrap();
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    cfg.set_deserialize("imex_tool_layout", "rear-left", &mut context).unwrap();
    assert_eq!(cfg_enum::<ImexToolLayout>(&cfg, "imex_tool_layout"), ImexToolLayout::RearLeft);
    cfg.set_deserialize("imex_viz_theme", "deuteranopia", &mut context).unwrap();
    assert_eq!(cfg_enum::<ImexVizTheme>(&cfg, "imex_viz_theme"), ImexVizTheme::Deuteranopia);
    let mut bare = DynamicConfig::default();
    bare.set_deserialize("imex_tool_layout", "rear-right", &mut context).unwrap();
    assert_eq!(cfg_enum::<ImexToolLayout>(&bare, "imex_tool_layout"), ImexToolLayout::RearRight);
}
