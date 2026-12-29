use super::*;
use orca_config::static_config::PrintConfig;

fn heater_for(is_imex: bool, map: &[i32], slot: i32) -> i32 {
    heater(&PrintConfig { is_imex, physical_extruder_map: map.to_vec(), ..Default::default() }, slot as usize)
}

fn suppresses(mode: &str, count: i32) -> bool {
    Mode { name: mode.to_owned(), ..Default::default() }.suppress_initial(count)
}

// tests/libslic3r/test_imex_helpers.cpp:88
#[test]
fn imex_physical_heater_for_non_imex_printer_passes_the_logical_id_through_untouched() {
    let pem = &[1, 0];
    assert_eq!(heater_for(false, pem, 0), 0);
    assert_eq!(heater_for(false, pem, 1), 1);

    let afc = &[0, 0, 0, 0, 1, 2, 3];
    assert_eq!(heater_for(false, afc, 3), 3);
    assert_eq!(heater_for(false, afc, 6), 6);
}

// tests/libslic3r/test_imex_helpers.cpp:101
#[test]
fn imex_physical_heater_for_imex_identity_map_is_a_no_op() {
    let pem = &[0, 1, 2, 3];
    for id in 0..4 {
        assert_eq!(heater_for(true, pem, id), id);
    }
}

// tests/libslic3r/test_imex_helpers.cpp:107
#[test]
fn imex_physical_heater_for_imex_permutation_remaps_to_the_physical_heater() {
    let pem = &[1, 0];
    assert_eq!(heater_for(true, pem, 0), 1);
    assert_eq!(heater_for(true, pem, 1), 0);
}

// tests/libslic3r/test_imex_helpers.cpp:114
#[test]
fn imex_physical_heater_for_imex_mmu_collapse_targets_the_shared_heater() {
    let pem = &[0, 0, 0, 0, 1, 2, 3];
    assert_eq!(heater_for(true, pem, 0), 0);
    assert_eq!(heater_for(true, pem, 3), 0);
    assert_eq!(heater_for(true, pem, 4), 1);
    assert_eq!(heater_for(true, pem, 6), 3);
}

// tests/libslic3r/test_imex_helpers.cpp:123
#[test]
fn imex_physical_heater_for_out_of_range_ids_pass_through_instead_of_clamping() {
    let pem = &[1, 0];
    assert_eq!(heater_for(true, pem, -1), -1);
    assert_eq!(heater_for(true, pem, 2), 2);
    assert_eq!(heater_for(true, pem, 99), 99);

    let lone = &[0];
    assert_eq!(heater_for(true, lone, 1), 1);
}

// tests/libslic3r/test_imex_helpers.cpp:136
#[test]
fn imex_physical_heater_for_empty_pem_never_remaps() {
    let empty_pem = &[];
    assert_eq!(heater_for(true, empty_pem, 0), 0);
    assert_eq!(heater_for(false, empty_pem, 2), 2);
}

// tests/libslic3r/test_imex_helpers.cpp:142
#[test]
fn imex_suppresses_bare_toolchange_non_imex_printer_never_suppresses() {
    assert!(!suppresses("", 0));
    assert!(!suppresses("", 1));
    assert!(!suppresses("", 99));
}

// tests/libslic3r/test_imex_helpers.cpp:148
#[test]
fn imex_suppresses_bare_toolchange_primary_mode_never_suppresses_preserves_afc_lane_swap() {
    assert!(!suppresses("primary", 0));
    assert!(!suppresses("primary", 1));
    assert!(!suppresses("primary", 50));
}

// tests/libslic3r/test_imex_helpers.cpp:154
#[test]
fn imex_suppresses_bare_toolchange_parallel_mode_suppresses_at_print_start() {
    assert!(suppresses("copy_mode", 0));
    assert!(suppresses("copy_mode", 1));
    assert!(suppresses("mirror_mode", 0));
    assert!(suppresses("iq-copy", 1));
}

// tests/libslic3r/test_imex_helpers.cpp:165
#[test]
fn imex_suppresses_bare_toolchange_parallel_mode_allows_mid_print_toolchange() {
    assert!(!suppresses("copy_mode", 2));
    assert!(!suppresses("mirror_mode", 5));
    assert!(!suppresses("backup_mode", 100));
}
