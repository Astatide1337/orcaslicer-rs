//! OrcaSlicer v2.5.5, tests/fff_print/test_gcode_timing.cpp.
//!
//! All 26 cases. The C++ writes the text to a temporary file without a producer
//! marker, so that `process_file` keeps the applied configuration. Here the text
//! goes to the same processor through `process_buffer`.
use orca_config::enums::{ExtruderType, GCodeFlavor, NozzleVolumeType};
use orca_config::static_config::PrintConfig;
use orca_gcode::processor::{GCodeProcessor, MoveType, NozzleGroup, ProcessorResult};
use std::collections::BTreeMap;
use std::f64::consts::PI;

fn make_config(load_time: f64, unload_time: f64, tool_change_time: f64) -> PrintConfig {
    PrintConfig {
        gcode_flavor: GCodeFlavor::MarlinFirmware,
        // Two filaments on one extruder: T1 after T0 costs unload and load time.
        filament_diameter: vec![1.75, 1.75],
        filament_map: vec![1, 1],
        machine_load_filament_time: load_time,
        machine_unload_filament_time: unload_time,
        machine_tool_change_time: tool_change_time,
        ..Default::default()
    }
}

fn run_processor(config: &PrintConfig, gcode: &str, bbl: bool) -> ProcessorResult {
    let mut processor = GCodeProcessor::with_printer(config.clone(), bbl);
    processor.process_buffer(gcode);
    processor.finalize()
}

fn run(config: &PrintConfig, gcode: &str) -> ProcessorResult {
    run_processor(config, gcode, true)
}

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

fn time(r: &ProcessorResult) -> f64 {
    r.times[0]
}

fn role_times(r: &ProcessorResult) -> BTreeMap<String, f64> {
    let mut times = BTreeMap::new();
    for m in r.moves.iter().filter(|m| m.kind == MoveType::Extrude) {
        *times.entry(format!("{:?}", m.role)).or_insert(0.) += f64::from(m.time[0]);
    }
    times
}

fn tool_change_times(r: &ProcessorResult) -> Vec<f64> {
    r.moves.iter().filter(|m| m.kind == MoveType::ToolChange).map(|m| m.time[0].into()).collect()
}

fn sum_tool_change_time(r: &ProcessorResult) -> f64 {
    tool_change_times(r).iter().sum()
}

fn filament_change_delay(r: &ProcessorResult) -> f64 {
    f64::from(r.load_time) + f64::from(r.unload_time) + f64::from(r.change_time)
}

#[track_caller]
fn same_role_times(zero: &ProcessorResult, delayed: &ProcessorResult, at_least: usize) {
    let (zero, delayed) = (role_times(zero), role_times(delayed));
    assert!(zero.len() >= at_least);
    assert_eq!(zero.len(), delayed.len());
    for (role, time) in zero {
        within_abs(delayed[&role], time, 1e-2);
    }
}

#[test]
fn g29_preparation_time_is_added_only_once() {
    let config = make_config(0., 0., 0.);
    let estimate = |bbl: bool, commands: &str| {
        let mut gcode = String::from(if bbl { "; FEATURE: Custom\n" } else { ";TYPE:Custom\n" });
        gcode += "G1 X10 Y10 Z0.2 F600\nG1 X20 Y10 F600\n";
        if bbl {
            gcode += "M622 J1\n";
        }
        gcode += commands;
        if bbl {
            gcode += "M623\n";
        }
        gcode += "G1 X20 Y20 F600\nG1 X10 Y20 F600\n";
        let r = run_processor(&config, &gcode, bbl);
        (time(&r), f64::from(r.prepare[0]))
    };

    let (baseline_time, baseline_prepare) = estimate(false, "G4 S0\n");
    let (one_time, one_prepare) = estimate(false, "G29\n");
    let (repeated_time, repeated_prepare) = estimate(
        false,
        "G29 P9 X10 Y-4 W32 H4\nG29 P1\nG29 P1 X0 Y0 W50 H20 C\nG29 P3.2\nG29 P3.13\nG29 A\n",
    );
    within_abs(one_time - baseline_time, 260., 1e-2);
    within_abs(one_prepare - baseline_prepare, 260., 1e-2);
    within_abs(repeated_time, one_time, 1e-2);
    within_abs(repeated_prepare, one_prepare, 1e-2);

    let (baseline_time, baseline_prepare) = estimate(true, "G4 S0\n");
    let (one_time, one_prepare) = estimate(true, "G29\n");
    let (repeated_time, repeated_prepare) = estimate(true, "G29\nG29\n");
    within_abs(one_time - baseline_time, 260., 1e-2);
    within_abs(one_prepare - baseline_prepare, 260., 1e-2);
    within_abs(repeated_time, one_time, 1e-2);
    within_abs(repeated_prepare, one_prepare, 1e-2);
}

#[test]
fn filament_change_time_is_attributed_to_tool_change_moves() {
    let gcode = "M83\n\
        ; FEATURE: Outer wall\n\
        G1 X10 Y10 Z0.2 F600\n\
        G1 X0 Y0 F6000\n\
        T0\n\
        ; FEATURE: Outer wall\n\
        G1 X50 Y0 E5 F1800\n\
        G1 X50 Y50 E5\n\
        ; FEATURE: Sparse infill\n\
        G1 X0 Y50 E5\n\
        G1 X0 Y0 E5\n\
        T1\n\
        ; FEATURE: Inner wall\n\
        G1 X50 Y0 E5\n\
        G1 X50 Y50 E5\n";
    let zero = run(&make_config(0., 0., 0.), gcode);
    let delayed = run(&make_config(10., 5., 0.), gcode);
    let delay = filament_change_delay(&delayed);
    assert!(delay > 0.);
    within_abs(filament_change_delay(&zero), 0., 1e-9);
    same_role_times(&zero, &delayed, 3);
    within_abs(sum_tool_change_time(&delayed), delay, 1e-2);
    within_abs(f64::from(delayed.initial_layer_time - zero.initial_layer_time), delay, 1e-2);
}

#[test]
fn filament_change_time_is_not_dropped_after_few_motion_blocks() {
    let gcode = "; FEATURE: Outer wall\nG1 X10 Y10 Z0.2 F600\nT0\nG1 X50 Y0 E5 F1800\nG1 X50 Y50 E5\nT1\n\
        G1 X0 Y50 E5\nG1 X0 Y0 E5\n";
    let zero = run(&make_config(0., 0., 0.), gcode);
    let delayed = run(&make_config(10., 5., 0.), gcode);
    let delay = filament_change_delay(&delayed);
    assert!(delay > 0.);
    within_abs(time(&delayed) - time(&zero), delay, 1e-2);
}

#[test]
fn back_to_back_tool_changes_merge_into_one_tool_change_block() {
    let gcode = "T0\nT1\nG1 X10 Y0 Z0.2 F6000\nG1 X10 Y10\nG1 X0 Y10\n";
    let zero = run(&make_config(0., 0., 0.), gcode);
    let delayed = run(&make_config(10., 5., 0.), gcode);
    let delay = filament_change_delay(&delayed);
    assert!(delay > 0.);
    within_abs(delay, 25., 1e-6);
    within_abs(filament_change_delay(&zero), 0., 1e-9);
    within_abs(time(&delayed) - time(&zero), delay, 1e-2);
    within_abs(sum_tool_change_time(&delayed), 25., 1e-2);
    within_abs(sum_tool_change_time(&zero), 0., 1e-9);
    let changes = tool_change_times(&delayed);
    assert!(changes.len() >= 2);
    within_abs(changes[0], 25., 1e-2);
    within_abs(changes[1], 0., 1e-9);
}

#[test]
fn trailing_tool_change_at_end_of_file_is_drained() {
    let gcode = "G1 X10 Y0 Z0.2 F6000\nG1 X10 Y10\nG1 X0 Y10\nG4 S0\nT0\n";
    let zero = run(&make_config(0., 0., 0.), gcode);
    let delayed = run(&make_config(10., 5., 0.), gcode);
    let delay = filament_change_delay(&delayed);
    assert!(delay > 0.);
    within_abs(delay, 10., 1e-6);
    within_abs(time(&delayed) - time(&zero), delay, 1e-2);
    within_abs(sum_tool_change_time(&delayed), 10., 1e-2);
    within_abs(sum_tool_change_time(&zero), 0., 1e-9);
}

#[test]
fn carried_forward_tool_change_delay_reaches_the_total_without_polluting_roles() {
    let gcode = "M83\nG4 S3\nT0\n; FEATURE: Inner wall\nG1 X20 Y0 Z0.2 E5 F1800\nG4 S0\nG1 X20 Y20 E5\n\
        G1 X0 Y20 E5\n";
    let zero = run(&make_config(0., 0., 0.), gcode);
    let delayed = run(&make_config(10., 5., 0.), gcode);
    let delay = filament_change_delay(&delayed);
    assert!(delay > 0.);
    within_abs(delay, 10., 1e-6);
    within_abs(time(&delayed) - time(&zero), delay, 1e-2);
    same_role_times(&zero, &delayed, 1);
}

#[test]
fn per_slot_machine_limits_follow_the_active_nozzle() {
    let both = |v: f64| vec![v; 2];
    let speeds = vec![200., 200., 50., 50.];
    let config = PrintConfig {
        extruder_type: vec![ExtruderType::DirectDrive as i32],
        printer_extruder_id: vec![1, 1],
        printer_extruder_variant: vec!["Direct Drive Standard".into(), "Direct Drive High Flow".into()],
        machine_max_speed_x: speeds.clone(),
        machine_max_speed_y: speeds.clone(),
        machine_max_speed_z: speeds.clone(),
        machine_max_speed_e: speeds,
        machine_max_acceleration_x: vec![100000.; 4],
        machine_max_acceleration_y: vec![100000.; 4],
        machine_max_acceleration_z: vec![100000.; 4],
        machine_max_acceleration_e: vec![100000.; 4],
        machine_max_acceleration_travel: both(100000.),
        machine_max_acceleration_extruding: both(100000.),
        machine_max_jerk_x: both(10000.),
        machine_max_jerk_y: both(10000.),
        machine_max_jerk_z: both(10000.),
        machine_max_jerk_e: both(10000.),
        ..make_config(0., 0., 0.)
    };
    // Filament 0 is on the Standard nozzle (slot 0), filament 1 on the High Flow
    // one (slot 1), both on extruder 0.
    let group = || NozzleGroup {
        extruders: BTreeMap::from([(0, 0), (1, 0)]),
        first: vec![0, 1],
        volumes: BTreeMap::from([(0, NozzleVolumeType::Standard), (1, NozzleVolumeType::HighFlow)]),
        ..Default::default()
    };
    let gcode = "M83\nT0 H0\nG1 X100 F30000\nT1 H1\nG1 X0 F30000\nG1 X1 F30000\n";
    let travel_times_by_tool = |group: Option<NozzleGroup>, gcode: &str| {
        let mut processor = GCodeProcessor::with_printer(config.clone(), true);
        processor.result.nozzle_group = group;
        processor.process_buffer(gcode);
        let mut times = vec![0.];
        for m in &processor.finalize().moves {
            match m.kind {
                MoveType::ToolChange => times.push(0.),
                MoveType::Travel => *times.last_mut().unwrap() += f64::from(m.time[0]),
                _ => {}
            }
        }
        times
    };

    // The move on the High Flow nozzle is clamped by its own slot.
    let times = travel_times_by_tool(Some(group()), gcode);
    assert_eq!(times.len(), 3);
    within_rel(times[1], 100. / 200., 0.10);
    within_rel(times[2], 101. / 50., 0.10);
    // An emitted envelope line reaches every slot.
    let times = travel_times_by_tool(Some(group()), &format!("M201 X20000\nM203 X80\n{gcode}"));
    assert_eq!(times.len(), 3);
    within_rel(times[1], 100. / 80., 0.10);
    within_rel(times[2], 101. / 80., 0.10);
    // Without a grouping context slot 0 is read.
    let times = travel_times_by_tool(None, gcode);
    assert_eq!(times.len(), 3);
    within_rel(times[1], 100. / 200., 0.10);
    within_rel(times[2], 101. / 200., 0.10);
}

fn make_junction_config(flavor: GCodeFlavor, corner_velocity: f64, junction_deviation: f64) -> PrintConfig {
    let accel = vec![1000.; 2];
    let axis = vec![20000.; 2];
    let speed = vec![500.; 2];
    let corner = vec![corner_velocity; 2];
    PrintConfig {
        gcode_flavor: flavor,
        filament_diameter: vec![1.75],
        filament_map: vec![1],
        machine_max_acceleration_extruding: accel.clone(),
        machine_max_acceleration_travel: accel.clone(),
        machine_max_acceleration_retracting: accel,
        machine_max_acceleration_x: axis.clone(),
        machine_max_acceleration_y: axis.clone(),
        machine_max_acceleration_z: axis.clone(),
        machine_max_acceleration_e: axis,
        machine_max_speed_x: speed.clone(),
        machine_max_speed_y: speed.clone(),
        machine_max_speed_z: speed.clone(),
        machine_max_speed_e: speed,
        machine_max_jerk_x: corner.clone(),
        machine_max_jerk_y: corner.clone(),
        machine_max_jerk_z: corner,
        machine_max_jerk_e: vec![100.; 2],
        machine_max_junction_deviation: vec![junction_deviation; 2],
        machine_min_extruding_rate: vec![0.; 2],
        machine_min_travel_rate: vec![0.; 2],
        ..Default::default()
    }
}

const JUNCTION_X: f64 = 60.;
const JUNCTION_Y: f64 = 60.;

fn corner_gcode(turn_deg: f64, orientation_deg: f64, e_per_mm: f64) -> String {
    let len = 40.;
    let a_in = orientation_deg * PI / 180.;
    let a_out = (orientation_deg + turn_deg) * PI / 180.;
    let extrude = if e_per_mm > 0. { format!(" E{:.4}", len * e_per_mm) } else { String::new() };
    format!(
        "M83\nG1 Z0.2 F1200\nG1 X{:.4} Y{:.4} F6000\nG1 X{JUNCTION_X:.4} Y{JUNCTION_Y:.4}{extrude} F9000\n\
         G1 X{:.4} Y{:.4}{extrude} F9000\n",
        JUNCTION_X - len * a_in.cos(),
        JUNCTION_Y - len * a_in.sin(),
        JUNCTION_X + len * a_out.cos(),
        JUNCTION_Y + len * a_out.sin(),
    )
}

fn corner_speed(r: &ProcessorResult) -> f64 {
    r.moves
        .iter()
        .find(|m| {
            matches!(m.kind, MoveType::Travel | MoveType::Extrude)
                && (f64::from(m.position[0]) - JUNCTION_X).abs() < 1e-3
                && (f64::from(m.position[1]) - JUNCTION_Y).abs() < 1e-3
        })
        .map_or(-1., |m| m.actual_feedrate.into())
}

fn planned_corner_speed(
    flavor: GCodeFlavor,
    corner_velocity: f64,
    junction_deviation: f64,
    turn_deg: f64,
    orientation_deg: f64,
    e_per_mm: f64,
) -> f64 {
    let config = make_junction_config(flavor, corner_velocity, junction_deviation);
    corner_speed(&run(&config, &corner_gcode(turn_deg, orientation_deg, e_per_mm)))
}

use GCodeFlavor::{Klipper, MarlinFirmware, MarlinLegacy};

#[test]
fn klipper_extrusion_ratio_changes_use_its_own_corner_velocity() {
    for jerk_e in [0., 100.] {
        let config = PrintConfig { machine_max_jerk_e: vec![jerk_e; 2], ..make_junction_config(Klipper, 5., 0.) };
        let r = run(
            &config,
            "G90\nM83\nSET_VELOCITY_LIMIT ACCEL=1000 MINIMUM_CRUISE_RATIO=0\nG1 X20 Y60 F6000\nM400\n\
             G1 X60 Y60 E0.8 F6000\nG1 X100 Y60 E1.6 F6000\nM400\n",
        );
        within_abs(corner_speed(&r), 50., 0.01);
    }
}

#[test]
fn klipper_legacy_smoothing_stays_absolute_across_acceleration_changes() {
    for modern in [false, true] {
        let config = make_junction_config(Klipper, 5., 0.);
        let ratio = if modern { "MINIMUM_CRUISE_RATIO=0.75\n" } else { "ACCEL_TO_DECEL=250\n" };
        let gcode =
            format!("G90\nSET_VELOCITY_LIMIT ACCEL=1000 {ratio}G1 X40 F30000\nM400\nM204 S2000\nG1 X0\nM400\n");
        let expected = if modern { 0.5 + 0.25 * 2f64.sqrt() } else { 0.95 };
        within_abs(time(&run(&config, &gcode)), expected, 1e-5);
    }
}

#[test]
fn klipper_corners_use_junction_deviation_from_the_square_corner_velocity() {
    let scv = 5.;
    // A right angle is taken at exactly the square corner velocity.
    within_rel(planned_corner_speed(Klipper, scv, 0., 90., 0., 0.), scv, 0.02);
    // A shallow corner is taken far faster than the per-axis jerk model allows.
    within_rel(planned_corner_speed(Klipper, scv, 0., 6., 0., 0.), 86.87, 0.02);
    within_rel(planned_corner_speed(MarlinLegacy, scv, 0., 6., 0., 0.), 47.75, 0.02);
}

#[test]
fn junction_deviation_limits_a_corner_by_its_angle_alone() {
    let on_axis = planned_corner_speed(Klipper, 5., 0., 6., 0., 0.);
    let diagonal = planned_corner_speed(Klipper, 5., 0., 6., 45., 0.);
    assert!(on_axis > 0.);
    within_rel(diagonal, on_axis, 0.02);

    let on_axis = planned_corner_speed(MarlinLegacy, 5., 0., 6., 0., 0.);
    let diagonal = planned_corner_speed(MarlinLegacy, 5., 0., 6., 45., 0.);
    assert!(on_axis > 0.);
    assert!(diagonal / on_axis > 1.2);
}

#[test]
fn junction_deviation_is_only_used_where_the_firmware_plans_with_it() {
    let jerk = 5.;
    // Marlin 2 with M205 J disabled keeps the classic jerk planning.
    let classic = planned_corner_speed(MarlinLegacy, jerk, 0., 90., 0., 0.);
    assert!(classic > 0.);
    within_rel(planned_corner_speed(MarlinFirmware, jerk, 0., 90., 0., 0.), classic, 1e-4);
    // Marlin 2 with M205 J enabled switches to junction deviation.
    within_rel(planned_corner_speed(MarlinFirmware, jerk, 0.05, 90., 0., 0.), 10.99, 0.02);
    // Machines without junction deviation ignore the setting.
    within_rel(planned_corner_speed(MarlinLegacy, jerk, 0.05, 90., 0., 0.), classic, 1e-4);
}

#[test]
fn corner_speed_does_not_depend_on_the_extruded_amount() {
    let geometric = planned_corner_speed(Klipper, 5., 0., 6., 0., 0.);
    assert!(geometric > 0.);
    for e_per_mm in [0.029, 0.1] {
        within_rel(planned_corner_speed(Klipper, 5., 0., 6., 0., e_per_mm), geometric, 0.02);
    }
    // The same holds on Marlin 2.
    let marlin = planned_corner_speed(MarlinFirmware, 5., 0.05, 6., 0., 0.);
    assert!(marlin > 0.);
    within_rel(planned_corner_speed(MarlinFirmware, 5., 0.05, 6., 0., 0.029), marlin, 0.02);
}

const ARC_E_PER_MM: f64 = 0.03;

/// A clockwise half circle that starts heading +Y.
fn half_circle(x: f64, y: f64, radius: f64, feedrate: f64) -> String {
    format!(
        "G2 X{:.4} Y{y:.4} I{radius:.4} J0 E{:.4} F{feedrate:.4}\n",
        x + 2. * radius,
        PI * radius * ARC_E_PER_MM
    )
}

fn straight_up(x: f64, y: f64, length: f64, feedrate: f64) -> String {
    format!("G1 X{x:.4} Y{:.4} E{:.4} F{feedrate:.4}\n", y + length, length * ARC_E_PER_MM)
}

fn time_after_lead_in(x: f64, y: f64, heading_deg: f64, movement: &str, bbl: bool, jerk: f64) -> f64 {
    let len = 40.;
    let a = heading_deg * PI / 180.;
    let gcode = format!(
        "M83\nG1 Z0.2 F1200\nG1 X{:.4} Y{:.4} F9000\nG1 X{x:.4} Y{y:.4} E{:.4} F9000\n{movement}",
        x - len * a.cos(),
        y - len * a.sin(),
        len * ARC_E_PER_MM,
    );
    time(&run_processor(&make_junction_config(MarlinLegacy, jerk, 0.), &gcode, bbl))
}

#[test]
fn bambu_lab_arc_is_timed_as_one_smooth_move() {
    let (radius, jerk) = (50., 1.);
    let straight = time_after_lead_in(10., 60., 90., &straight_up(10., 60., PI * radius, 9000.), true, jerk);
    let arc = half_circle(10., 60., radius, 9000.);
    within_rel(time_after_lead_in(10., 60., 90., &arc, true, jerk), straight, 0.01);
    // Other printers keep planning the chords as the firmware's own arc segments.
    assert!(time_after_lead_in(10., 60., 90., &arc, false, jerk) > 1.5 * straight);
}

#[test]
fn bambu_lab_arc_is_limited_by_its_own_radius() {
    let (radius, jerk) = (5f64, 100.);
    let limit = (1000. * radius).sqrt() * 60.;
    let straight = time_after_lead_in(55., 60., 65., &straight_up(55., 60., PI * radius, limit), true, jerk);
    within_rel(time_after_lead_in(55., 60., 65., &half_circle(55., 60., radius, 9000.), true, jerk), straight, 0.01);
}

const KLIPPER_ACCEL: f64 = 1000.;
const KLIPPER_CRUISE_RATIO: f64 = 0.5;
const KLIPPER_PSEUDO_ACCEL: f64 = KLIPPER_ACCEL * (1. - KLIPPER_CRUISE_RATIO);

fn rest_to_rest_time(distance: f64, max_speed: f64, accel: f64, pseudo_accel: f64) -> f64 {
    let cruise_v2 = (max_speed * max_speed).min(distance * pseudo_accel);
    let cruise = cruise_v2.sqrt();
    2. * cruise / accel + (distance - cruise_v2 / accel) / cruise
}

fn klipper_config() -> PrintConfig {
    make_junction_config(Klipper, 5., 0.)
}

fn run_klipper(config: &PrintConfig, gcode: &str) -> ProcessorResult {
    run(config, &format!("SET_VELOCITY_LIMIT MINIMUM_CRUISE_RATIO={KLIPPER_CRUISE_RATIO:.6}\n{gcode}"))
}

fn klipper_time(config: &PrintConfig, gcode: &str) -> f64 {
    time(&run_klipper(config, gcode))
}

fn time_after_retract(r: &ProcessorResult) -> f64 {
    r.moves.iter().skip_while(|m| m.kind != MoveType::Retract).filter(|m| m.kind != MoveType::Retract).fold(
        0.,
        |t, m| t + f64::from(m.time[0]),
    )
}

#[test]
fn straight_line_split_into_short_segments_is_planned_as_one_move() {
    for segments in [1, 100, 1000] {
        let mut gcode = String::from("SET_VELOCITY_LIMIT ACCEL=10\n");
        for i in 1..=segments {
            gcode += &format!("G1 X{:.3} F3000\n", 100. * f64::from(i) / f64::from(segments));
        }
        let expected = rest_to_rest_time(100., 50., 10., 10. * (1. - KLIPPER_CRUISE_RATIO));
        within_rel(klipper_time(&klipper_config(), &gcode), expected, 1e-6);
    }
}

#[test]
fn where_the_look_ahead_flushes_does_not_change_the_estimate() {
    let zigzag_time = |run_moves: usize| {
        let mut gcode = format!("M83\nG91\n{}G1 E-1 F2400\n", "G1 X1 F6000\n".repeat(run_moves));
        let moves = ["G1 X2 F3000\n", "G1 Y2 F9000\n", "G1 X2 F1200\n", "G1 Y-2 F9000\n"];
        gcode.extend((0..24).map(|i| moves[i % 4]));
        time_after_retract(&run_klipper(&klipper_config(), &gcode))
    };
    let reference = zigzag_time(0);
    assert!(reference > 0.);
    for run_moves in [30, 80, 105, 130] {
        within_abs(zigzag_time(run_moves), reference, 1e-9);
    }
}

#[test]
fn short_move_into_a_corner_is_limited_by_the_centripetal_term() {
    let r = run_klipper(
        &make_junction_config(Klipper, 50., 0.),
        "G90\nG1 X59 Y60 F6000\nM400\nG1 X60 Y60 F9000\nG1 X60 Y100 F9000\n",
    );
    within_rel(corner_speed(&r), 500f64.sqrt(), 1e-6);
}

#[test]
fn corner_keeps_the_square_corner_velocity_when_the_acceleration_changes() {
    let r = run_klipper(
        &klipper_config(),
        "G90\nG1 X20 Y60 F6000\nM400\nG1 X60 Y60 F9000\nM204 S4000\nG1 X60 Y100 F9000\n",
    );
    within_rel(corner_speed(&r), 5., 1e-6);
}

#[test]
fn retraction_stops_the_toolhead_and_runs_at_the_extruder_limits() {
    for (e_accel, retract_accel) in [(20000., 20000.), (0., 3000.)] {
        let config = PrintConfig {
            machine_max_acceleration_e: vec![e_accel; 2],
            machine_max_acceleration_retracting: vec![3000.; 2],
            ..klipper_config()
        };
        let r = run_klipper(&config, "G90\nM83\nG1 X60 Y60 F9000\nG1 E-1 F2400\nG1 X100 Y60 F9000\n");
        within_abs(corner_speed(&r), 0., 1e-6);
        let expected = rest_to_rest_time(2f64.sqrt() * 60., 150., KLIPPER_ACCEL, KLIPPER_PSEUDO_ACCEL)
            + rest_to_rest_time(1., 40., retract_accel, retract_accel.min(KLIPPER_PSEUDO_ACCEL))
            + rest_to_rest_time(40., 150., KLIPPER_ACCEL, KLIPPER_PSEUDO_ACCEL);
        within_rel(time(&r), expected, 1e-6);
    }
}

#[test]
fn extruder_limits_apply_to_retractions_not_to_extrusion_along_a_path() {
    let config = PrintConfig {
        machine_max_speed_e: vec![10.; 2],
        machine_max_acceleration_e: vec![10.; 2],
        ..klipper_config()
    };
    let expected = rest_to_rest_time(40., 500., KLIPPER_ACCEL, KLIPPER_PSEUDO_ACCEL);
    within_rel(klipper_time(&config, "M83\nG1 X40 E20 F30000\n"), expected, 1e-6);
    within_rel(klipper_time(&config, "M83\nG1 E-1 F2400\n"), rest_to_rest_time(1., 10., 10., 10.), 1e-6);
}

#[test]
fn z_move_is_limited_by_the_z_axis_speed_and_acceleration() {
    let config = PrintConfig {
        machine_max_speed_z: vec![20.; 2],
        machine_max_acceleration_z: vec![100.; 2],
        ..klipper_config()
    };
    within_rel(klipper_time(&config, "G1 Z10 F1200\n"), rest_to_rest_time(10., 20., 100., 100.), 1e-6);
}

#[test]
fn m204_sets_the_acceleration_from_s_or_the_smaller_of_p_and_t() {
    for m204 in ["M204 S500", "M204 P500 T2000", "M204 P2000 T500"] {
        let expected = rest_to_rest_time(100., 500., 500., 500. * (1. - KLIPPER_CRUISE_RATIO));
        within_rel(klipper_time(&klipper_config(), &format!("{m204}\nG1 X100 F30000\n")), expected, 1e-6);
    }
}

#[test]
fn set_velocity_limit_applies_every_limit_and_ignores_the_comment() {
    let gcode = "SET_VELOCITY_LIMIT VELOCITY=80 ACCEL=500 MINIMUM_CRUISE_RATIO=0.2 ; ACCEL=9999\nG1 X20 F30000\n";
    let expected = rest_to_rest_time(20., 80., 500., 500. * (1. - 0.2));
    within_rel(klipper_time(&klipper_config(), gcode), expected, 1e-6);
}

#[test]
fn accel_to_decel_is_ignored_on_a_line_with_the_minimum_cruise_ratio() {
    let gcode = format!(
        "SET_VELOCITY_LIMIT MINIMUM_CRUISE_RATIO={KLIPPER_CRUISE_RATIO:.6} ACCEL_TO_DECEL=100\nG1 X40 F30000\n"
    );
    let expected = rest_to_rest_time(40., 500., KLIPPER_ACCEL, KLIPPER_PSEUDO_ACCEL);
    within_rel(klipper_time(&klipper_config(), &gcode), expected, 1e-6);
}

#[test]
fn m400_without_a_delay_waits_for_the_queue_to_drain() {
    let expected = 2. * rest_to_rest_time(40., 500., KLIPPER_ACCEL, KLIPPER_PSEUDO_ACCEL);
    within_rel(klipper_time(&klipper_config(), "G90\nG1 X40 F30000\nM400\nG1 X80\n"), expected, 1e-6);
}
