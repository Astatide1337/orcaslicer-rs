//! OrcaSlicer tests/fff_print/test_gcodewriter.cpp, pinned at 3c88cf76.
use orca_config::{
    enums::{BeltRotationAxis, GCodeFlavor::*},
    static_config::PrintConfig,
};
use orca_gcode::{Axis::*, GCodeLine, GCodeReader, GCodeWriter, LiftType};
use std::f64::consts::{PI, TAU};

fn writer(config: PrintConfig) -> GCodeWriter {
    let mut w = GCodeWriter::new(config, vec![0]);
    w.init_extruder(0);
    w
}

fn precision(high: bool, relative: bool) -> GCodeWriter {
    writer(PrintConfig {
        gcode_flavor: Klipper,
        high_precision_gcode: high,
        use_relative_e_distances: relative,
        single_extruder_multi_material: false,
        filament_diameter: vec![1.75],
        filament_flow_ratio: vec![1.],
        filament_map: vec![1],
        ..Default::default()
    })
}

fn near(actual: f64, expected: f64, epsilon: f64) {
    assert!((actual - expected).abs() <= epsilon, "{actual} versus {expected} (±{epsilon})");
}

fn moves(gcode: &str) -> Vec<GCodeLine<'_>> {
    gcode.lines().map(GCodeLine::parse).filter(|line| matches!(line.cmd(), "G1" | "G3")).collect()
}

#[test]
fn belt_machine_coordinates_retain_30_degrees() {
    let mut w = writer(PrintConfig::default());
    let config = PrintConfig {
        belt_printer: true,
        belt_slice_rotation: BeltRotationAxis::X,
        belt_slice_rotation_angle: 30.,
        ..Default::default()
    };
    w.kinematics.install_belt(&config, false);
    w.kinematics.remap = [0, 2, 1];
    let angle = PI / 6.;
    let (s, c) = angle.sin_cos();
    let [x, y, z] = w.kinematics.to_machine([4., 10. * c - 3. * s, 10. * s + 3. * c]);
    near(x, 4., 1e-9);
    near(y, 3. / angle.sin(), 1e-9);
    near(z, 10. + 3. / angle.tan(), 1e-9);
}

#[test]
fn set_speed_is_fixed_point() {
    let mut w = writer(PrintConfig::default());
    for (speed, expected) in
        [(99999.123, "G1 F99999.123\n"), (1., "G1 F1\n"), (203.200022, "G1 F203.2\n"), (203.200522, "G1 F203.201\n")]
    {
        let mut out = String::new();
        w.set_speed(&mut out, speed, "", "");
        assert_eq!(out, expected);
    }
}

#[test]
fn high_precision_keeps_short_circular_moves_at_requested_flow() {
    for relative in [false, true] {
        let mut w = precision(true, relative);
        let height = 0.02_f32;
        let area = PI * (1.75_f64 / 2.).powi(2);
        let flow = orca_toolpath::Flow::new(0.22, height, 0.2).unwrap().mm3_per_mm().unwrap();
        let [cx, cy] = [66.035532, 54.9999352];
        let radius = 4.89;
        let mut previous = [cx + radius, cy];
        let mut out = w.preamble();
        out += &w.travel_to_xyz([previous[0], previous[1], height.into()], "", false);
        w.set_speed(&mut out, 60. * 60., "", "");
        let mut expected_e = 0.;
        for i in 1..=180 {
            let (s, c) = (TAU * f64::from(i) / 180.).sin_cos();
            let p = [cx + radius * c, cy + radius * s];
            let e = flow / area * (p[0] - previous[0]).hypot(p[1] - previous[1]);
            w.extrude_to_xy(&mut out, p, Some(e), "");
            expected_e += e;
            previous = p;
        }
        let mut reader = GCodeReader::new(w.config());
        let mut maximum_error: f64 = 0.;
        let mut exported_e = 0.;
        let mut count = 0;
        for raw in out.lines() {
            reader.parse_line(raw, |r, line| {
                if line.extruding(r) && line.dist_xy(r) > 0. {
                    let e = f64::from(line.dist(r, E));
                    let actual = area * e / f64::from(line.dist_xy(r)) * f64::from(line.new_value(r, F)) / 60.;
                    maximum_error = maximum_error.max((actual / (flow * 60.) - 1.).abs());
                    exported_e += e;
                    count += 1;
                }
            });
        }
        assert_eq!(count, 180);
        assert!(maximum_error < 0.004, "{maximum_error}");
        near(exported_e, expected_e, expected_e * 0.001);
    }
}

#[test]
fn selected_precision_controls_linear_and_arc_moves() {
    assert!(!PrintConfig::default().high_precision_gcode);
    for high in [false, true] {
        for relative in [false, true] {
            let mut w = precision(high, relative);
            w.position_clear = true;
            let mut out = w.travel_to_xyz([10.123456, 20.123456, 0.234567], "", false);
            w.set_speed(&mut out, 1234.56789, "", "");
            w.extrude_to_xy(&mut out, [10.654321, 20.654321], Some(0.00123456), "");
            w.extrude_arc_to_xy(&mut out, [10.987654, 20.987654], [0.123456, 0.654321], Some(0.00123456), true, "");
            w.extrude_to_xyz(&mut out, [11., 21., 0.23454], Some(0.00123456), "");
            let m = moves(&out);
            assert_eq!(m.len(), 5);
            let arc_e = match (relative, high) {
                (true, true) => 0.001234,
                (true, false) => 0.00123,
                (false, true) => 0.002469,
                (false, false) => 0.00247,
            };
            assert_eq!(m[3].cmd(), "G3");
            for (index, axis, standard, precise) in [
                (0, X, 10.123, 10.1235),
                (0, Y, 20.123, 20.1235),
                (0, Z, 0.235, 0.2346),
                (1, F, 1234.568, 1234.568),
                (2, X, 10.654, 10.6543),
                (2, E, 0.00123, 0.001235),
                (3, X, 10.988, 10.9877),
                (3, I, 0.123, 0.1235),
                (3, J, 0.654, 0.6543),
                (3, E, arc_e, arc_e),
            ] {
                near(m[index].precise_value(axis), if high { precise } else { standard }, 1e-9);
            }
            assert_eq!(m[4].has(Z), high);
            if high {
                near(m[4].precise_value(Z), 0.2345, 1e-9);
            }
        }
    }
}

#[test]
fn high_precision_carries_relative_extrusion_rounding() {
    for high in [false, true] {
        let mut w = precision(high, true);
        let mut out = String::new();
        for i in 1..=100 {
            w.extrude_to_xy(&mut out, [0.1 * f64::from(i), 0.], Some(0.0003061), "");
        }
        let e: Vec<_> = moves(&out).iter().map(|line| line.precise_value(E)).filter(|&e| e > 0.).collect();
        assert_eq!(e.len(), 100);
        if high {
            near(e.iter().sum(), 100. * 0.0003061, 0.5e-6 + 1e-12);
        } else {
            for value in e {
                near(value, 0.00031, 1e-12);
            }
        }
    }
}

#[test]
fn forced_standard_precision_keeps_high_precision_z_travel_and_e_carry() {
    for relative in [false, true] {
        let mut w = precision(true, relative);
        w.position_clear = true;
        assert!(w.high_precision());
        let mut out = w.travel_to_xyz([10.123456, 20.123456, 0.234567], "", false);
        w.extrude_to_xy(&mut out, [10.654321, 20.654321], Some(0.00123456), "");
        w.force_standard_precision = true;
        assert!(!w.high_precision());
        out += &w.travel_to_xy([10.7654321, 20.7654321], "");
        w.extrude_arc_to_xy(&mut out, [10.987654, 20.987654], [0.123456, 0.654321], Some(0.00123456), true, "");
        out += &w.travel_to_z(0.345678, "", false);
        w.force_standard_precision = false;
        assert!(w.high_precision());
        w.extrude_to_xy(&mut out, [11.123456, 21.123456], Some(0.00123456), "");
        let m = moves(&out);
        assert_eq!(m.len(), 6);
        assert_eq!(m[3].cmd(), "G3");
        for (index, axis, expected) in [
            (1, X, 10.6543),
            (1, E, 0.001235),
            (2, X, 10.765),
            (2, Y, 20.765),
            (3, X, 10.988),
            (3, I, 0.123),
            (3, J, 0.654),
            (3, E, if relative { 0.00123 } else { 0.00247 }),
            (4, Z, 0.3457),
            (5, X, 11.1235),
            (5, E, if relative { 0.001234 } else { 0.003704 }),
        ] {
            near(m[index].precise_value(axis), expected, 1e-9);
        }
    }
}

fn lift_writer(hop: f64) -> GCodeWriter {
    writer(PrintConfig {
        travel_speed: vec![100.],
        travel_speed_z: vec![100.],
        z_hop: vec![hop],
        retract_lift_above: vec![0.],
        retract_lift_below: vec![0.],
        ..Default::default()
    })
}

#[test]
fn z_hop_lifts_only_when_requested() {
    for hop in [0., 1.] {
        let mut w = lift_writer(hop);
        w.travel_to_z(10., "", false);
        let out = w.eager_lift(LiftType::Normal);
        if hop > 0. {
            assert!(out.contains("Z11"), "{out}");
        } else {
            assert!(out.is_empty());
        }
    }
}

#[test]
fn restart_extra_is_primed_only_after_retraction() {
    for shared in [false, true] {
        let setup = |length, toolchange| {
            writer(PrintConfig {
                single_extruder_multi_material: shared,
                use_relative_e_distances: true,
                retraction_length: vec![length],
                retract_restart_extra: vec![2.],
                retract_before_wipe: vec![0.],
                retract_length_toolchange: vec![toolchange],
                retract_restart_extra_toolchange: vec![0.5],
                ..Default::default()
            })
        };
        let mut w = setup(0., 0.);
        assert!(w.retract(false, 0., false).is_empty());
        assert!(w.unretract(0.).is_empty());

        let mut w = setup(0.8, 0.);
        assert!(!w.retract(true, 0.8, false).is_empty());
        assert!(w.retract(false, 0., false).is_empty());
        let out = w.unretract(0.);
        near(moves(&out)[0].precise_value(E), 0.8 + 2., 1e-6);

        let mut w = setup(0., 0.);
        assert!(w.retract(false, 0., true).is_empty());
        assert!(w.unretract(0.).is_empty());

        let mut w = setup(0., 1.);
        assert!(!w.retract(false, 0., true).is_empty());
        assert!(w.retract(false, 0., false).is_empty());
        let out = w.unretract(0.);
        near(moves(&out)[0].precise_value(E), 1. + 0.5, 1e-6);
    }
}

#[test]
fn negative_pressure_advance_emits_nothing() {
    for (flavor, pa) in [(Klipper, -1.), (RepRapFirmware, -0.001), (MarlinFirmware, -100.)] {
        let w = writer(PrintConfig { gcode_flavor: flavor, ..Default::default() });
        assert!(w.set_pressure_advance(pa, -1).is_empty());
    }
}

#[test]
fn pressure_advance_routes_tool_qualifiers_by_firmware() {
    for (flavor, tool, pa, expected, absent) in [
        (Klipper, -1, 0.05, "SET_PRESSURE_ADVANCE ADVANCE=0.05 ; Override", "EXTRUDER="),
        (Klipper, 0, 0.04, "EXTRUDER=extruder ;", "EXTRUDER=extruder0"),
        (Klipper, 3, 0.06, "EXTRUDER=extruder3", ""),
        (RepRapFirmware, -1, 0.07, "M572 D0 S0.07", ""),
        (RepRapFirmware, 0, 0.08, "M572 D0 S0.08", ""),
        (RepRapFirmware, 2, 0.09, "M572 D2 S0.09", ""),
        (MarlinFirmware, -1, 0.10, "M900 K0.1; Override", " T"),
        (MarlinFirmware, 0, 0.11, "M900 K0.11 T0", ""),
        (MarlinFirmware, 1, 0.12, "M900 K0.12 T1", ""),
        (MarlinLegacy, -1, 0.05, "M900 K0.05", " T"),
        (MarlinLegacy, 2, 0.06, "M900 K0.06", " T2"),
    ] {
        let w = writer(PrintConfig { gcode_flavor: flavor, ..Default::default() });
        let out = w.set_pressure_advance(pa, tool);
        assert!(out.contains(expected), "{out}");
        assert!(absent.is_empty() || !out.contains(absent), "{out}");
    }
}

#[test]
fn bambu_pressure_advance_ignores_tool_index() {
    let mut w = writer(PrintConfig { gcode_flavor: MarlinFirmware, ..Default::default() });
    w.bbl = true;
    for tool in [-1, 2] {
        let out = w.set_pressure_advance(0.05, tool);
        assert!(out.contains("M900 K0.05 L1000 M10"), "{out}");
        assert!(!out.contains(" T2") && !out.contains("EXTRUDER="), "{out}");
    }
}

#[test]
fn temperature_routes_commands_by_firmware() {
    for (flavor, expected, absent) in [
        (MarlinFirmware, "M104 S210", &[" T", "M109"][..]),
        (RepRapFirmware, "G10 S210", &["M104"][..]),
        (Mach3, "M104 P210", &["S210"][..]),
        (Machinekit, "M104 P210", &[][..]),
    ] {
        let out = GCodeWriter::temperature(210, flavor, false, -1, "");
        assert!(out.contains(expected), "{out}");
        assert!(absent.iter().all(|token| !out.contains(token)), "{out}");
    }
}

#[test]
fn temperature_wait_routes_commands_by_firmware() {
    for (flavor, expected, absent) in [
        (MarlinFirmware, &["M109 S210"][..], "M104"),
        (Teacup, &["M104 S210", "M116"][..], "M109"),
        (RepRapFirmware, &["G10 S210", "M116"][..], ""),
    ] {
        let out = GCodeWriter::temperature(210, flavor, true, -1, "");
        assert!(expected.iter().all(|token| out.contains(token)), "{out}");
        assert!(absent.is_empty() || !out.contains(absent), "{out}");
    }
    for flavor in [MakerWare, Sailfish] {
        assert!(GCodeWriter::temperature(210, flavor, true, -1, "").is_empty());
    }
}

#[test]
fn temperature_qualifies_imex_secondary_carriages_by_firmware() {
    for (flavor, tool, expected) in
        [(MarlinFirmware, 2, "M104 S220 T2"), (RepRapFirmware, 2, "G10 S220 P2"), (Klipper, 1, "M104 S220 T1")]
    {
        let out = GCodeWriter::temperature(220, flavor, false, tool, "");
        assert!(out.contains(expected), "{out}");
        if flavor == RepRapFirmware {
            assert!(!out.contains(" T2"));
        }
    }
}

#[test]
fn temperature_omits_tool_qualifier_only_for_single_extruder() {
    for ids in [vec![0], vec![0, 1]] {
        let multiple = ids.len() > 1;
        let w = GCodeWriter::new(
            PrintConfig { gcode_flavor: MarlinFirmware, single_extruder_multi_material: false, ..Default::default() },
            ids,
        );
        let out = w.set_temperature(210, false, 2);
        assert!(out.contains(if multiple { "M104 S210 T2" } else { "M104 S210" }), "{out}");
        if !multiple {
            assert!(!out.contains(" T"));
        }
    }
}

#[test]
fn belt_first_travel_skips_lift_at_unknown_position() {
    let mut w = lift_writer(0.4);
    let config = PrintConfig {
        belt_printer: true,
        belt_slice_rotation: BeltRotationAxis::X,
        belt_slice_rotation_angle: 45.,
        belt_frame_tilt_angle: 45.,
        belt_frame_tilt_decouple: false,
        ..Default::default()
    };
    w.kinematics.install_belt(&config, false);
    assert!(!w.position_clear);
    w.lazy_lift(LiftType::Normal, false);
    let out = w.travel_to_xyz([10., -99., 100.], "", false);
    let max_y = moves(&out).iter().filter(|l| l.has(Y)).map(|l| l.precise_value(Y)).fold(f64::MIN, f64::max);
    assert!(max_y > 0. && max_y < 10., "{out}");
}

#[test]
fn remapped_first_travel_skips_lift_at_unknown_position() {
    for (remapped, known, count) in [(true, false, 1), (true, true, 2), (false, false, 3)] {
        let mut w = lift_writer(0.4);
        if remapped {
            w.kinematics.remap = [6, 1, 2];
            w.kinematics.build_volume_max = [250.; 3];
        }
        assert_eq!(w.kinematics.must_emit_all_axes(), remapped);
        if known {
            w.travel_to_xyz([20., 20., 5.], "", false);
        }
        assert_eq!(w.position_clear, known);
        w.lazy_lift(LiftType::Normal, false);
        let xy = if known { 30. } else { 10. };
        let out = w.travel_to_xyz([xy, xy, 5.], "", false);
        let m = moves(&out);
        assert_eq!(m.len(), count, "{out}");
        if remapped && !known {
            assert!(m[0].precise_value(X) < 249., "{out}");
        }
    }
}

#[test]
fn remapped_eager_lift_at_unknown_position_records_no_lift() {
    for remapped in [false, true] {
        let mut w = lift_writer(0.4);
        if remapped {
            w.kinematics.remap = [6, 1, 2];
            w.kinematics.build_volume_max = [250.; 3];
        }
        assert!(!w.position_clear);
        assert_eq!(w.eager_lift(LiftType::Normal).is_empty(), remapped);
        assert_eq!(w.unlift().is_empty(), remapped);
    }
}

#[test]
fn arc_support_requires_unchanged_xy_and_no_belt_shear() {
    let mut w = writer(PrintConfig::default());
    for (remap, supported) in
        [([0, 1, 2], true), ([0, 1, 5], true), ([0, 1, 8], true), ([1, 0, 2], false), ([0, 2, 1], false)]
    {
        w.kinematics.remap = remap;
        assert_eq!(w.kinematics.must_emit_all_axes(), remap != [0, 1, 2]);
        assert_eq!(w.kinematics.supports_arc_moves(), supported);
    }
    w.kinematics.remap = [0, 1, 2];
    w.kinematics.install_belt(
        &PrintConfig {
            belt_printer: true,
            belt_slice_rotation: BeltRotationAxis::X,
            belt_slice_rotation_angle: 45.,
            ..Default::default()
        },
        false,
    );
    assert!(!w.kinematics.supports_arc_moves());
}

#[test]
fn unrepresentable_arc_emits_linear_motion_and_accounts_for_e_once() {
    for remapped in [false, true] {
        for e in [None, Some(1.5)] {
            let mut w = lift_writer(0.4);
            if remapped {
                w.kinematics.remap = [1, 0, 2];
            }
            let initial = w.tools.used_filament(0);
            let mut out = String::new();
            w.extrude_arc_to_xy(&mut out, [10., 0.], [5., 0.], e, true, "");
            let commands: Vec<_> = out.lines().filter_map(|l| l.split_whitespace().next()).collect();
            if remapped {
                assert!(!commands.is_empty());
                assert!(commands.iter().all(|&c| c == "G1"), "{out}");
            } else {
                assert_eq!(commands, ["G3"]);
            }
            if let Some(e) = e {
                near(w.tools.used_filament(0) - initial, e, 1e-6);
            }
        }
    }
}

#[test]
fn extruder_reads_the_injected_config_column() {
    let mut w = GCodeWriter::new(
        PrintConfig {
            retraction_length: vec![0.8, 0.5, 1.2],
            z_hop: vec![0.4, 0.6, 0.9],
            retraction_speed: vec![30., 40., 50.],
            filament_flow_ratio: vec![0.98, 1., 1.02],
            filament_diameter: vec![1.75, 1.75],
            ..Default::default()
        },
        vec![0, 1],
    );
    w.toolchange(1, 1);
    assert_eq!(w.filament(), Some(1));
    let area = 1.75 * 1.75 * 0.25 * PI;
    for (inject, index, length, lift, speed, flow) in
        [(None, 1, 0.5, 0.6, 40, 1.), (Some(2), 2, 1.2, 0.9, 50, 1.02), (Some(-1), 1, 0.5, 0.6, 40, 1.)]
    {
        if let Some(column) = inject {
            w.tools.set_config_index(1, column);
        }
        assert_eq!(w.tools.config_index(1), index);
        near(w.tools.retraction_length(1), length, 1e-9);
        near(w.tools.retract_lift(1), lift, 1e-9);
        assert_eq!(w.tools.retract_speed(1), speed);
        near(w.tools.e_per_mm3(1), flow / area, flow / area * 1e-9);
        near(w.tools.filament_diameter(1), 1.75, 1e-9);
    }
}

#[test]
fn toolchange_emission_and_prefix_follow_printer_kind() {
    let mut w = GCodeWriter::new(PrintConfig { filament_diameter: vec![1.75; 2], ..Default::default() }, vec![0, 1]);
    assert_eq!(w.toolchange_prefix(), "T");
    let out = w.toolchange(1, 0);
    assert!(out.starts_with("T1") && !out.contains("M1020"), "{out}");

    w.bbl = true;
    assert_eq!(w.toolchange_prefix(), "T");
    for (tool, nozzle, expected) in [(1, 0, "M1020 S1 H0"), (0, 1, "M1020 S0 H1"), (1, -1, "M1020 S1 H-1")] {
        let out = w.toolchange(tool, nozzle);
        assert!(out.contains(expected) && !out.starts_with("T1"), "{out}");
    }

    w.tools.config.manual_filament_change = true;
    assert!(w.toolchange_prefix().starts_with(';'));
    let expected = format!("{}1", w.toolchange_prefix());
    let out = w.toolchange(1, 0);
    assert!(out.contains(&expected) && !out.contains("M1020"), "{out}");
}

#[test]
fn klipper_accel_to_decel_and_cruise_ratio_agree() {
    for (enabled, factor, expected) in [
        (true, 25., "SET_VELOCITY_LIMIT ACCEL=2000 ACCEL_TO_DECEL=500 MINIMUM_CRUISE_RATIO=0.75"),
        (true, 100., "SET_VELOCITY_LIMIT ACCEL=2000 ACCEL_TO_DECEL=2000 MINIMUM_CRUISE_RATIO=0\n"),
        (false, 25., "SET_VELOCITY_LIMIT ACCEL=2000"),
    ] {
        let mut w = writer(PrintConfig {
            gcode_flavor: Klipper,
            accel_to_decel_enable: enabled,
            accel_to_decel_factor: factor,
            // Upstream sets the options directly before applying any machine limits.
            machine_max_acceleration_extruding: vec![],
            ..Default::default()
        });
        w.full_gcode_comment = false;
        let out = w.set_acceleration(2000, false);
        assert!(out.starts_with(expected), "{out}");
        if !enabled {
            assert!(!out.contains("ACCEL_TO_DECEL") && !out.contains("MINIMUM_CRUISE_RATIO"), "{out}");
        }
        if enabled && factor == 25. {
            let out = w.set_accel_and_jerk(3000, 0.).unwrap();
            assert!(
                out.starts_with("SET_VELOCITY_LIMIT ACCEL=3000 ACCEL_TO_DECEL=750 MINIMUM_CRUISE_RATIO=0.75"),
                "{out}"
            );
        }
    }
}

#[test]
fn acceleration_and_velocity_limits_use_general_notation() {
    enum Command {
        Print,
        Travel,
        Combined(f64),
    }
    for (flavor, command, a, comments, expected, absent) in [
        (
            Klipper,
            Command::Combined(25. / 3.),
            2000000,
            false,
            &["SET_VELOCITY_LIMIT ACCEL=2000000 ", "ACCEL_TO_DECEL=1e+06 ", "SQUARE_CORNER_VELOCITY=8.33333\n"][..],
            "",
        ),
        (
            Klipper,
            Command::Combined(0.),
            12345,
            false,
            &["ACCEL=12345 ", "ACCEL_TO_DECEL=6172.5 ", "MINIMUM_CRUISE_RATIO=0.5\n"][..],
            "SQUARE_CORNER_VELOCITY",
        ),
        (
            Klipper,
            Command::Combined(0.25),
            0,
            true,
            &["SQUARE_CORNER_VELOCITY=0.25 ", "; adjust VELOCITY_LIMIT"][..],
            "ACCEL",
        ),
        (
            Klipper,
            Command::Print,
            3001,
            true,
            &["ACCEL=3001 ", "ACCEL_TO_DECEL=1500.5 ", "; adjust ACCEL_TO_DECEL", "; adjust acceleration"][..],
            "",
        ),
        (MarlinFirmware, Command::Print, 2500, false, &["M204 P2500\n"][..], ""),
        (MarlinFirmware, Command::Travel, 7000, false, &["M204 T7000\n"][..], ""),
        (RepRapFirmware, Command::Travel, 7000, true, &["M204 T7000 ", "; adjust acceleration"][..], ""),
        (MarlinLegacy, Command::Print, 2500, false, &["M204 S2500\n"][..], ""),
        (Repetier, Command::Print, 2500, false, &["M201 X2500 Y2500\n"][..], ""),
        (Repetier, Command::Travel, 7000, false, &["M202 X7000 Y7000\n"][..], ""),
    ] {
        let mut w = GCodeWriter::new(
            PrintConfig {
                gcode_flavor: flavor,
                accel_to_decel_enable: true,
                accel_to_decel_factor: 50.,
                machine_max_acceleration_extruding: vec![0.; 2],
                machine_max_acceleration_travel: vec![0.; 2],
                machine_max_acceleration_x: vec![0.; 2],
                machine_max_acceleration_y: vec![0.; 2],
                machine_max_jerk_x: vec![0.; 2],
                machine_max_jerk_y: vec![0.; 2],
                ..Default::default()
            },
            vec![],
        );
        w.full_gcode_comment = comments;
        let out = match command {
            Command::Print => w.set_acceleration(a, false),
            Command::Travel => w.set_acceleration(a, true),
            Command::Combined(jerk) => w.set_accel_and_jerk(a, jerk).unwrap(),
        };
        assert!(expected.iter().all(|token| out.contains(token)), "{out}");
        assert!(absent.is_empty() || !out.contains(absent), "{out}");
    }
}

#[test]
fn belt_prepare_stage_moves_keep_their_real_z() {
    use orca_gcode::processor::{GCodeProcessor, MoveType};

    let mut p = GCodeProcessor::with_printer(PrintConfig::default(), false);
    p.process_buffer(concat!(
        "; belt_slice_rotation_angle = 45\n",
        "G90\nG21\nM83\n;TYPE:Custom\n",
        "G1 E-1.5 F2100\nG1 X45 Y0.3 Z50 F12000\nG1 E1.5 F1800\n",
        ";TYPE:Outer wall\nG1 X46 Y0.3 Z50 E0.05\n",
    ));
    near(p.result.belt_tilt.into(), 45., 1e-4);
    let first = p.result.moves.iter().position(|m| m.kind == MoveType::Extrude).unwrap();
    assert!(first > 0);
    for m in &p.result.moves[first - 1..=first] {
        near(m.position[2].into(), 50., 1e-3);
    }
}

#[test]
fn lifted_travel_descends_at_its_destination() {
    for remap in [false, true] {
        for force_z in [false, true] {
            let mut w = lift_writer(0.4);
            if remap {
                w.kinematics.remap = [6, 1, 2];
                w.kinematics.build_volume_max = [250.; 3];
            }
            let mut out = w.travel_to_xyz([20., 20., 5.], "", false);
            out += &w.lazy_lift(LiftType::Normal, false);
            out += &w.travel_to_xyz([30., 30., 5.], "", false);
            near(w.position[2], 5.4, 1e-4);

            let z = if force_z { 5. } else { 4.9 };
            out += &w.travel_to_xyz([40., 40., z], "", force_z);
            let mut reader = GCodeReader::new(w.config());
            for raw in out.lines() {
                reader.parse_line(raw, |r, l| {
                    assert!(!l.travel() || f64::from(l.dist(r, Z)) >= -1e-4 || l.dist_xy(r) == 0., "{out}");
                });
            }
            near(w.position[2], z, 1e-4);
            w.lazy_lift(LiftType::Normal, false);
            w.travel_to_xyz([50., 50., z], "", false);
            assert_eq!(moves(&w.travel_to_xyz([50., 50., z], "", true)).len(), 1);
        }
    }
}
