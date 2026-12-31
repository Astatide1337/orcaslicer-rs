//! OrcaSlicer v2.5.5, tests/fff_print/test_gcodeprocessor.cpp: the cases that
//! need no slicing. Those that do are in
//! crates/export/tests/upstream_fff/gcodeprocessor.rs.
//!
//! Not applicable:
//! - Reloaded moves name their lines in rewritten G-code, and rewritten G-code
//!   that cannot be re-read keeps the moves: `Print::reload_gcode_moves` serves
//!   the G-code preview window, which the port does not have.
//! - A belt print's mass takes its center to the model's frame:
//!   `ObjectMass::transform` serves the preview's center of mass marker, which
//!   the port does not have.
use orca_config::{enums::GCodeFlavor, enums::WipeTowerType, static_config::PrintConfig};
use orca_gcode::processor::scan::reserved_tags;
use orca_gcode::processor::{GCodeProcessor, MoveType, MoveVertex, PrintCheck, PrintLimits, ProcessorResult, Sum};
use orca_geometry::{Point, Polygon, Scale, diff};
use orca_toolpath::ExtrusionRole;
use std::f64::consts::PI;

#[track_caller]
fn within_abs(value: f64, expected: f64, margin: f64) {
    assert!((value - expected).abs() <= margin, "{value} is not within {margin} of {expected}");
}

#[track_caller]
fn within_rel(value: f64, expected: f64, epsilon: f64) {
    assert!(
        (value - expected).abs() <= epsilon * value.abs().max(expected.abs()),
        "{value} is not within {epsilon} relative of {expected}"
    );
}

#[test]
fn reserved_keyword_detection_follows_the_printer_kind() {
    for (name, gcode, on_bbl, on_other) in [
        ("compatible feature tag", ";TYPE:Prime tower", false, true),
        ("compatible layer tag", ";LAYER_CHANGE", false, true),
        ("bbl feature tag", "; FEATURE: Outer wall", true, false),
        ("tag shared by both lists", ";_GP_FIRST_LINE_M73_PLACEHOLDER", true, true),
        ("bbl spells this one with a leading space", ";COLOR_CHANGE", false, true),
        ("ordinary comment", "; heat the bed", false, false),
        ("not a comment at all", "G1 X10 Y10 F3000", false, false),
        ("tag text later in the comment", "; the TYPE:Prime tower marker", false, false),
        ("tag trailing a command", "G1 X10 ;TYPE:Prime tower", false, false),
        ("indented tag", "  ;TYPE:Prime tower", false, true),
    ] {
        assert_eq!(!reserved_tags(gcode, 5, true).is_empty(), on_bbl, "{name}");
        assert_eq!(!reserved_tags(gcode, 5, false).is_empty(), on_other, "{name}");
    }
}

#[test]
fn reserved_keyword_detection_reports_every_offending_line() {
    let gcode = ";TYPE:Prime tower\nG1 X10\n;LAYER_CHANGE\n";
    assert_eq!(reserved_tags(gcode, 5, false), ["TYPE:Prime tower", "LAYER_CHANGE"]);
    assert_eq!(reserved_tags(gcode, 1, false), ["TYPE:Prime tower"]);
    assert_eq!(reserved_tags(gcode, 0, false).len(), 1);
    assert!(reserved_tags("G28\n; home all axes\n", 5, false).is_empty());
}

fn marlin() -> PrintConfig {
    PrintConfig { gcode_flavor: GCodeFlavor::MarlinFirmware, ..Default::default() }
}

fn process(config: PrintConfig, gcode: &str, bbl: bool) -> ProcessorResult {
    let mut processor = GCodeProcessor::with_printer(config, bbl);
    processor.process_buffer(gcode);
    processor.finalize()
}

/// The upstream helper: the built-in Marlin configuration of a Bambu printer.
fn process_gcode(gcode: &str) -> ProcessorResult {
    process(marlin(), gcode, true)
}

/// Closed outer wall squares, each between a fast travel and an inner wall.
fn process_squares(squares: u32, virtual_moves: bool) -> ProcessorResult {
    let mut gcode = String::from("M83\nG90\n");
    for i in 0..squares {
        gcode += &format!(
            "G1 X10 Y10 Z{} F12000\n; FEATURE: Outer wall\nG1 X50 Y10 E2 F3000\nG1 X50 Y50 E2\nG1 X10 Y50 E2\n\
             G1 X10 Y10 E2\n; FEATURE: Inner wall\nG1 X12 Y12 E0.1\nG1 X30 Y12 E1\n",
            0.2 * f64::from(i + 1)
        );
        if virtual_moves {
            gcode += "VG1 X20 Y30 F12000\n";
        }
    }
    process_gcode(&gcode)
}

fn is_block_move(m: &MoveVertex) -> bool {
    !m.internal_only && matches!(m.kind, MoveType::Extrude | MoveType::Travel)
}

#[test]
fn actual_speed_moves_are_inserted_on_their_blocks_segment() {
    for (squares, virtual_moves) in [(10, false), (10, true), (60, false), (60, true)] {
        let moves = process_squares(squares, virtual_moves).moves;
        let mut inserted = 0;
        for i in 1..moves.len() {
            if !moves[i].internal_only {
                continue;
            }
            inserted += 1;
            if !virtual_moves {
                assert_eq!(moves[i].time[0], 0.);
            }
            let block = (i + 1..moves.len()).find(|&j| !moves[j].internal_only).expect("a block follows");
            let previous = (1..i).rev().find(|&j| !moves[j].internal_only).unwrap_or(0);
            assert_eq!(moves[block].gcode_id, moves[i].gcode_id);
            let from = moves[previous].position;
            let [a, b, c]: [f32; 3] = std::array::from_fn(|k| moves[block].position[k] - from[k]);
            let [x, y, z]: [f32; 3] = std::array::from_fn(|k| moves[i].position[k] - from[k]);
            let cross = [b * z - c * y, c * x - a * z, a * y - b * x];
            let norm = |v: [f32; 3]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!(norm(cross) / norm([a, b, c]) < 1e-3);
        }
        assert!(inserted > 0);
    }
}

#[test]
fn a_seam_takes_the_actual_speed_of_the_move_it_follows() {
    let moves = process_squares(10, false).moves;
    let mut seams = 0;
    for pair in moves.windows(2) {
        if pair[1].kind == MoveType::Seam && is_block_move(&pair[0]) {
            seams += 1;
            within_abs(pair[1].actual_feedrate.into(), pair[0].actual_feedrate.into(), 1e-4);
        }
    }
    assert!(seams > 0);
}

#[test]
fn a_pause_keeps_the_moves_around_it_in_order_and_on_their_layers() {
    let mut gcode = String::from("M83\nG90\n");
    for layer in 1..=3 {
        gcode += "; CHANGE_LAYER\n; LAYER_HEIGHT: 0.2\n";
        if layer == 2 {
            gcode += "G1 E-0.8 F3000\n; PAUSE_PRINTING\nM601\n";
        }
        gcode += &format!("G1 X10 Y10 F12000\nG1 Z{}\n", 0.2 * f64::from(layer));
        if layer == 2 {
            gcode += "G1 E0.8 F3000\n";
        }
        gcode += "; FEATURE: Outer wall\nG1 X50 Y10 E2 F3000\nG1 X50 Y50 E2\nG1 X10 Y50 E2\nG1 X10 Y10 E2\n";
    }
    let result = process_gcode(&gcode);
    let moves = &result.moves;
    assert_eq!(result.custom.len(), 1);
    within_abs(result.custom[0].z, 0.4, 1e-4);
    assert!(moves.iter().any(|m| m.internal_only));
    let pause = moves.iter().find(|m| m.kind == MoveType::PausePrint).expect("a pause");
    assert_eq!(pause.layer_id, 1);
    within_abs(pause.position[2].into(), 0.4, 1e-4);
    let ordered: Vec<_> = moves.iter().filter(|m| m.kind != MoveType::PausePrint).collect();
    for pair in ordered.windows(2) {
        assert!(pair[1].layer_id >= pair[0].layer_id);
        assert!(pair[1].gcode_id >= pair[0].gcode_id);
    }
}

/// Objects A and B on the first layer and A again on the second, with A's brim and support.
const TWO_OBJECTS: &str = "M83\nG90\n\
; CHANGE_LAYER\n; LAYER_HEIGHT: 0.2\nG1 Z0.2 F12000\n\
; FEATURE: Skirt\nG1 X0 Y100 E5 F3000\n\
; FEATURE: Brim\nG1 X8 Y8 F12000\nG1 X12 Y8 E1 F3000\n\
; FEATURE: Support\nG1 X10 Y20 F12000\nG1 X10 Y30 E1 F3000\n\
; FEATURE: Outer wall\nG1 X10 Y10 F12000\nG1 X20 Y10 E1 F3000\n\
; FEATURE: Outer wall\nG1 X50 Y50 F12000\nG1 X60 Y50 E2 F3000\n\
; FEATURE: Prime tower\nG1 X80 Y80 F12000\nG1 X90 Y80 E1 F3000\n\
; CHANGE_LAYER\n; LAYER_HEIGHT: 0.2\nG1 Z0.4 F12000\n\
; FEATURE: Outer wall\nG1 X10 Y10 F12000\nG1 X20 Y10 E1 F3000\n";

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

fn weighted_center(beads: &[(f64, [f64; 3])]) -> [f64; 3] {
    let mass: f64 = beads.iter().map(|b| b.0).sum();
    std::array::from_fn(|i| beads.iter().map(|&(e, c)| e * c[i]).sum::<f64>() / mass)
}

#[test]
fn the_plates_center_of_mass_takes_every_extrusion_without_a_print() {
    let result = process_gcode(TWO_OBJECTS);
    assert!(result.object_masses.is_empty());
    assert!(result.body_masses.is_empty());
    let plate = &result.plate_mass;
    assert_eq!(plate.layers.len(), 2);
    let center = |s: Sum| s.moment.map(|m| m / s.mass);
    let (a_brim, a_support) = ([10., 8., 0.1], [10., 25., 0.1]);
    let (a_wall_0, a_wall_1, b_wall) = ([15., 10., 0.1], [15., 10., 0.3], [55., 50., 0.1]);
    let mut beads = vec![(1., a_brim), (1., a_support), (1., a_wall_0), (2., b_wall)];
    within_abs(distance(center(plate.layers[0]), weighted_center(&beads)), 0., 1e-5);
    beads.push((1., a_wall_1));
    within_abs(distance(center(plate.layers[1]), weighted_center(&beads)), 0., 1e-5);

    let total = plate.total();
    // DEFAULT_FILAMENT_DENSITY is a float.
    within_rel(total.mass / total.volume, f64::from(1.245f32), 1e-6);
    let second = total.second.map(|s| s / total.mass);
    within_rel(second[0], (304. / 3. + 100. + 2. * 700. / 3. + 2. * 9100. / 3.) / 6., 1e-6);
    within_rel(second[1], (64. + 1900. / 3. + 2. * 100. + 2. * 2500.) / 6., 1e-6);
    within_rel(second[2], (5. * 0.01 + 0.09) / 6., 1e-5);
    within_rel(total.cross[0] / total.mass, (8. * 10. + 10. * 25. + 2. * 10. * 15. + 2. * 50. * 55.) / 6., 1e-6);
    let [min, max] = plate.extent.expect("a box");
    within_abs(distance(min, [8., 8., 0.]), 0., 1e-5);
    within_abs(distance(max, [60., 50., 0.4]), 0., 1e-5);
    assert!(plate.belt_extent.is_none());
}

#[test]
fn prime_tower_volume_is_credited_to_the_filament_that_extruded_it() {
    for own_nozzles in [false, true] {
        let mut config = PrintConfig {
            filament_diameter: vec![1.75, 1.75],
            filament_map: if own_nozzles { vec![1, 2] } else { vec![1, 1] },
            ..marlin()
        };
        if own_nozzles {
            config.nozzle_diameter = vec![0.4, 0.4];
            config.nozzle_volume = vec![0., 0.];
        }
        let tower = format!("; FEATURE: {}\n", ExtrusionRole::WipeTower.name());
        let gcode = format!(
            "M83\nG90\nT0\n; CHANGE_LAYER\nG1 X10 Y10 Z0.2 F12000\n{tower}G1 X20 Y10 E1\nG1 X20 Y20 E1\n\
             ; WIPE_TOWER_START\nT1\n{tower}G1 X30 Y20 E1\n; WIPE_TOWER_END\n"
        );
        let volumes = process(config, &gcode, true).filament.usage.prime_tower;
        let mm3_per_mm = PI / 4. * 1.75 * 1.75;
        within_rel(volumes[&0], 2. * mm3_per_mm, 0.01);
        within_rel(volumes[&1], mm3_per_mm, 0.01);
    }
}

fn square_bed() -> Vec<[f64; 2]> {
    vec![[0., 0.], [200., 0.], [200., 200.], [0., 200.]]
}

fn polygon(points: &[[f64; 2]]) -> Polygon {
    Polygon::new(points.iter().map(|&[x, y]| Point::new_scale(Scale::Standard, x, y)).collect())
}

/// The unprintable region of a nozzle that reaches `area` of the bed.
fn outside(area: &[[f64; 2]]) -> Vec<Polygon> {
    let (bed, area) = (vec![polygon(&square_bed())], vec![polygon(area)]);
    diff(bed.as_slice(), area.as_slice())
}

/// A nozzle's area inset from the bed on two adjacent sides.
const CORNER_AREA: [[f64; 2]; 4] = [[0., 50.], [150., 50.], [150., 200.], [0., 200.]];

/// Filament 1 extrudes through `path`, on a plate with the origin `origin`.
fn path_result(path: &[[f64; 2]], origin: [f64; 2], z: f32) -> ProcessorResult {
    let mut result = ProcessorResult::default();
    for &[x, y] in path {
        result.moves.push(MoveVertex {
            kind: MoveType::Extrude,
            role: ExtrusionRole::ExternalPerimeter,
            object_label_id: Some(1),
            position: [(x + origin[0]) as f32, (y + origin[1]) as f32, z],
            print_z: z,
            ..Default::default()
        });
    }
    result
}

/// Nozzle 1 reaches `area` of a 200 mm square bed and nozzle 2 all of it.
fn check_path(area: &[[f64; 2]], path: &[[f64; 2]], origin: [f64; 2], nozzle: i32) -> PrintCheck {
    let exclusions = [outside(area), vec![]];
    let bed = square_bed();
    path_result(path, origin, 0.2).check_multi_extruder_gcode_valid(
        &PrintConfig::default(),
        &PrintLimits {
            extruders: 2,
            plate: &bed,
            height: 100.,
            offset: origin,
            exclusions: &exclusions,
            heights: &[100., 100.],
            filament_map: &[nozzle],
            forbidden: &[vec![], vec![]],
            scale: Scale::Standard,
        },
    )
}

#[test]
fn a_path_flush_against_the_area_edge_fails_and_one_inside_passes() {
    for x_edge in [true, false] {
        for flush in [true, false] {
            for line in [false, true] {
                for origin in [[0., 0.], [240., -240.]] {
                    let gap = if flush { 0. } else { 0.1 };
                    let a: [f64; 2] = if x_edge { [150. - gap, 100.] } else { [100., 50. + gap] };
                    let b: [f64; 2] = if x_edge { [150. - gap, 120.] } else { [120., 50. + gap] };
                    let inward = if x_edge { [-20., 0.] } else { [0., 20.] };
                    let back = |p: [f64; 2]| [p[0] + inward[0], p[1] + inward[1]];
                    let path = if line { vec![a, b] } else { vec![a, b, back(b), back(a)] };
                    let check = check_path(&CORNER_AREA, &path, origin, 1);
                    let expected = u32::from(flush);
                    assert_eq!(check.error_code & 1, expected, "{x_edge} {flush} {line} {origin:?}");
                    assert_eq!(check.limit_filament_maps[0] & 1, u64::from(expected));
                }
            }
        }
    }
}

#[test]
fn a_filament_mapped_to_no_nozzle_has_no_errors_listed_under_a_nozzle() {
    let path = [[210., 100.], [230., 100.], [230., 120.], [210., 120.]];
    let check = check_path(&CORNER_AREA, &path, [0., 0.], 0);
    // The key is the nozzle counted from 0, so none may stand for the missing one.
    assert!(check.area.is_empty());
}

#[test]
fn nozzles_up_to_the_64th_are_marked_as_unable_to_print_a_filament() {
    const NOZZLES: usize = 64;
    let bed = square_bed();
    let path = [[160., 100.], [180., 100.], [180., 120.], [160., 120.]];
    for nozzle in [1, 31, 32, 63] {
        for (section, expected) in [("area", 1), ("height", 1 << 1), ("type", 0)] {
            let mut exclusions = vec![vec![]; NOZZLES];
            let mut heights = vec![100.; NOZZLES];
            let mut forbidden = vec![vec![]; NOZZLES];
            match section {
                "area" => exclusions[nozzle] = outside(&[[0., 0.], [150., 0.], [150., 200.], [0., 200.]]),
                "height" => heights[nozzle] = 5.,
                _ => forbidden[nozzle] = vec![0],
            }
            let check = path_result(&path, [0., 0.], 10.).check_multi_extruder_gcode_valid(
                &PrintConfig::default(),
                &PrintLimits {
                    extruders: NOZZLES,
                    plate: &bed,
                    height: 100.,
                    offset: [0., 0.],
                    exclusions: &exclusions,
                    heights: &heights,
                    filament_map: &[nozzle as i32 + 1],
                    forbidden: &forbidden,
                    scale: Scale::Standard,
                },
            );
            assert_eq!(check.error_code, expected, "{nozzle} {section}");
            assert_eq!(check.limit_filament_maps, [1u64 << nozzle], "{nozzle} {section}");
        }
    }
}

fn klipper_moves(gcode: &str) -> Vec<MoveVertex> {
    let config = PrintConfig { gcode_flavor: GCodeFlavor::Klipper, ..Default::default() };
    process(config, gcode, false).moves
}

fn extrusions_of(moves: &[MoveVertex]) -> Vec<MoveVertex> {
    moves.iter().copied().filter(|m| m.kind == MoveType::Extrude).collect()
}

fn restored_height(save: &str, restore: &str) -> f64 {
    let gcode = format!(
        "G90\nM83\nG1 Z12 F600\nSAVE_GCODE_STATE{save}\nG92 Z0\nRESTORE_GCODE_STATE{restore}\n\
         G1 X10 Y10 Z0.25 F3000\nG1 X30 Y10 E1\n"
    );
    extrusions_of(&klipper_moves(&gcode)).last().expect("an extrusion").position[2].into()
}

#[test]
fn klipper_restore_gcode_state_undoes_a_later_g92() {
    for name in ["", " NAME=preview_test"] {
        within_abs(restored_height(name, name), 0.25, 1e-5);
    }
}

#[test]
fn klipper_restore_gcode_state_restores_only_the_state_with_its_name() {
    within_abs(restored_height(" NAME=a", " NAME=b"), 12.25, 1e-5);
}

#[test]
fn klipper_restore_gcode_state_reads_its_name_up_to_a_comment() {
    within_abs(restored_height(" NAME=park", " NAME=park;back"), 0.25, 1e-5);
}

#[test]
fn klipper_restore_gcode_state_move_travels_back_to_the_saved_position() {
    for (move_speed, travel_speed) in [("", 50.), (" MOVE_SPEED=80", 80.)] {
        let moves = klipper_moves(&format!(
            "G90\nM83\nG1 X20 Y20 Z1 F3000\nSAVE_GCODE_STATE NAME=park\nG1 X100 Y100 Z5 F6000\n\
             RESTORE_GCODE_STATE NAME=park MOVE=1{move_speed}\nG91\nG1 X10 E1\n"
        ));
        let last = moves.iter().rposition(|m| m.kind == MoveType::Travel).expect("a travel");
        assert!(last + 1 < moves.len());
        assert!(moves[last + 1..].iter().all(|m| m.kind == MoveType::Extrude));
        let (travel, extrusion) = (moves[last], moves[moves.len() - 1]);
        for (value, expected) in travel.position.into_iter().zip([20., 20., 1.]) {
            within_abs(value.into(), expected, 1e-5);
        }
        within_abs(travel.feedrate.into(), travel_speed, 1e-3);
        assert_eq!(extrusion.kind, MoveType::Extrude);
        for (value, expected) in extrusion.position.into_iter().zip([30., 20., 1.]) {
            within_abs(value.into(), expected, 1e-5);
        }
        within_abs(extrusion.feedrate.into(), 50., 1e-3);
    }
}

/// Nozzle temperatures of the extrusions of Marlin G-code with `filaments` filaments.
fn extrusion_temperatures(gcode: &str, filaments: usize, bbl: bool, imex: bool) -> Vec<f64> {
    let config = PrintConfig {
        filament_diameter: vec![1.75; filaments],
        filament_map: vec![1; filaments],
        is_imex: imex,
        ..marlin()
    };
    extrusions_of(&process(config, gcode, bbl).moves).iter().map(|m| m.temperature.into()).collect()
}

const EXTRUDE_ONCE: &str = "G90\nM83\nG1 X10 Y10 Z0.2 F3000\nG1 X20 Y10 E1 F1200\n";

#[test]
fn pressure_advance_is_local_to_the_processed_job() {
    let check = |result: ProcessorResult, expected| {
        let pressures: Vec<_> =
            result.moves.iter().filter(|v| v.kind == MoveType::Extrude).map(|v| v.pressure_advance).collect();
        assert!(!pressures.is_empty());
        assert_eq!(pressures, vec![expected; pressures.len()]);
    };
    let with_advance = format!("M900 K0.05\n{EXTRUDE_ONCE}");
    check(process(marlin(), &with_advance, false), 0.05);
    check(process(marlin(), EXTRUDE_ONCE, false), 0.0);
    let path = std::env::temp_dir().join(format!("orca-pressure-advance-{}.gcode", std::process::id()));
    std::fs::write(&path, with_advance).unwrap();
    check(GCodeProcessor::process_file(&path).unwrap(), 0.05);
    std::fs::write(&path, EXTRUDE_ONCE).unwrap();
    let result = GCodeProcessor::process_file(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    check(result, 0.0);
}

#[test]
fn turning_off_another_tools_heater_keeps_the_selected_temperature() {
    for off in ["M104 S0 T1\n", "M109 S0 T1\n", "M109 R0 T1\n"] {
        let t = extrusion_temperatures(&format!("M104 S210 T0\n{off}{EXTRUDE_ONCE}"), 1, false, false);
        within_abs(*t.last().expect("an extrusion"), 210., 1e-3);
    }
}

#[test]
fn a_temperature_for_the_selected_tool_reaches_its_filament() {
    let t = extrusion_temperatures(&format!("T1\nM109 T1 S215\n{EXTRUDE_ONCE}"), 1, false, false);
    within_abs(*t.last().expect("an extrusion"), 215., 1e-3);
}

#[test]
fn a_temperature_set_for_another_tool_is_the_one_its_filament_prints_at() {
    let gcode = format!("T0\nM104 S200\nM104 S230 T1\n{EXTRUDE_ONCE}T1\nG1 X30 Y10 E1\n");
    let t = extrusion_temperatures(&gcode, 2, false, false);
    assert!(t.len() >= 2);
    within_abs(t[0], 200., 1e-3);
    within_abs(t[t.len() - 1], 230., 1e-3);
}

#[test]
fn on_bambu_and_idex_printers_a_temperatures_t_does_not_choose_the_filament() {
    for bbl in [true, false] {
        let t = extrusion_temperatures(&format!("T0\nM104 S220 T1\n{EXTRUDE_ONCE}"), 2, bbl, !bbl);
        within_abs(*t.last().expect("an extrusion"), 220., 1e-3);
    }
}

#[test]
fn indented_virtual_commands_and_tags_count_like_unindented_ones() {
    let estimate = |indent: &str, load_from_file: bool| {
        let gcode = format!(
            "M83\nG90\nG1 X10 Y10 Z0.2 F3000\nG1 X20 Y10 E1 F1200\n{indent}; VFLUSH_START\n{indent};VG1 E4 F200\n\
             {indent}; VFLUSH_END\nG1 X30 Y10 E1 F1200\n"
        );
        let result = if load_from_file {
            let kind = if indent == "\t" {
                "tab"
            } else if indent.is_empty() {
                "flat"
            } else {
                "spaces"
            };
            let path = std::env::temp_dir().join(format!("orca-indented-{}-{kind}.gcode", std::process::id()));
            std::fs::write(&path, &gcode).unwrap();
            let result = GCodeProcessor::process_file(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            result
        } else {
            process(PrintConfig { filament_diameter: vec![1.75], ..marlin() }, &gcode, true)
        };
        (result.times[0], result.filament.usage.flush.values().sum::<f64>())
    };
    for load_from_file in [false, true] {
        for indent in ["  ", "\t"] {
            let flat = estimate("", load_from_file);
            let indented = estimate(indent, load_from_file);
            within_rel(flat.1, PI * 0.875 * 0.875 * 4., 1e-4);
            within_rel(indented.1, flat.1, 1e-6);
            within_rel(indented.0, flat.0, 1e-6);
        }
    }
}

#[test]
fn semm_type_2_cooling_stamping_and_load_moves_do_not_inflate_tower_statistics() {
    let config = PrintConfig {
        single_extruder_multi_material: true,
        enable_prime_tower: true,
        wipe_tower_type: WipeTowerType::Type2,
        enable_filament_ramming: true,
        parking_pos_retraction: 84.,
        extra_loading_move: -52.,
        filament_diameter: vec![1.75, 1.75],
        filament_density: vec![1.24, 1.24],
        filament_colour: vec!["#FF0000".into(), "#00FF00".into()],
        filament_type: vec!["PLA".into(), "PLA".into()],
        filament_cost: vec![20., 20.],
        filament_map: vec![1, 1],
        nozzle_diameter: vec![0.4],
        nozzle_volume: vec![0.],
        ..marlin()
    };
    let gcode = "G90\nM83\nT0\nG1 E32 F1000\n;TYPE:Outer wall\nG1 X10 Y10 Z0.2 F6000\nG1 X20 Y10 E5 F1800\n\
        ;WIPE_TOWER_START\n;TYPE:Prime tower\nG1 X40 Y10 E3 F1800\nG1 E-55 F4200\nG1 X60 Y10 E20 F1200\n\
        G1 X40 Y10 E-20 F1200\nG1 X60 Y10 E50 F1200\nG1 X40 Y10 E5 F6000\nG1 E-55 F4200\nG1 X60 Y10 E20 F1200\n\
        G1 X40 Y10 E-20 F1200\nG1 E-29 F4200\nT1\n; CP TOOLCHANGE LOAD\nG1 E6.4 F1000\nG1 X60 Y10 E22.4 F1800\n\
        G1 X40 Y10 E3.2 F300\n; CP TOOLCHANGE WIPE\nG1 X60 Y10 E10 F1800\n;WIPE_TOWER_END\n";
    let usage = process(config, gcode, false).filament.usage;
    let area = PI * 0.875 * 0.875;
    within_rel(usage.model[&0], area * 5., 1e-4);
    within_rel(usage.prime_tower[&0], area * 3., 1e-4);
    within_rel(usage.prime_tower[&1], area * 10., 1e-4);
    within_rel(usage.total[&0], area * 8., 1e-4);
    within_rel(usage.total[&1], area * 10., 1e-4);
}

#[test]
fn retraction_aware_filament_tracking_stays_disabled_for_bambu_printers() {
    let config = PrintConfig {
        single_extruder_multi_material: true,
        enable_prime_tower: true,
        enable_filament_ramming: true,
        parking_pos_retraction: 92.,
        extra_loading_move: -2.,
        filament_diameter: vec![1.75, 1.75],
        filament_density: vec![1.24, 1.24],
        filament_colour: vec!["#FF0000".into(), "#00FF00".into()],
        filament_type: vec!["PLA".into(), "PLA".into()],
        filament_cost: vec![20., 20.],
        filament_map: vec![1, 1],
        ..marlin()
    };
    let gcode = "G90\nM83\nT0\n; FEATURE: Outer wall\nG1 X10 Y10 Z0.2 F6000\nG1 X20 Y10 E5 F1800\n";
    let usage = process(config, gcode, true).filament.usage;
    within_rel(usage.model[&0], PI * 0.875 * 0.875 * 5., 1e-4);
}
