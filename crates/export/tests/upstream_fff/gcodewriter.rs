//! Full-slice cases from tests/fff_print/test_gcodewriter.cpp.
use super::{
    Axis, DynamicConfig, GCodeReader, Model, ModelVolumeType, add_cube, apply, arranged, cube,
    extrusion_processor::bridge, mesh_model, multifilament::multifilament_config, process_and_export, set_options,
    settings, slice,
};
use orca_mesh::{IndexedTriangleSet, its_make_cube};
use std::collections::{BTreeMap, BTreeSet};

const BASE: &[(&str, &str)] = &[
    ("gcode_flavor", "marlin2"),
    ("gcode_comments", "1"),
    ("machine_start_gcode", ""),
    ("layer_height", "0.2"),
    ("initial_layer_print_height", "0.2"),
    ("initial_layer_line_width", "0"),
    ("z_hop", "0"),
];

pub(super) fn two_nozzles(options: &[(&str, &str)]) -> DynamicConfig {
    multifilament_config(
        2,
        &[
            BASE,
            &[
                ("nozzle_diameter", "0.4,0.4"),
                ("printer_extruder_id", "1,2"),
                ("printer_extruder_variant", "Direct Drive Standard;Direct Drive Standard"),
                ("extruder_printable_height", "0,0"),
                ("single_extruder_multi_material", "0"),
                ("filament_map_mode", "Manual"),
                ("filament_map", "1,2"),
                ("nozzle_temperature", "210,210"),
                ("nozzle_temperature_range_low", "190,190"),
                ("nozzle_temperature_range_high", "240,240"),
                ("flush_multiplier", "1"),
                ("wipe_tower_x", "50"),
                ("wipe_tower_y", "50"),
            ],
            options,
        ]
        .concat(),
    )
}

fn two_objects() -> Model {
    let mut model = cube();
    let second = add_cube(&mut model, "second.stl", 0.);
    set_options(&mut second.config, &[("extruder", "2")]);
    model
}

fn arranged_gcode(model: Model, config: DynamicConfig, bambu: bool) -> String {
    let bed = orca_arrange::Bed::Box(orca_geometry::BoundingBox::new(
        orca_geometry::Point::default(),
        orca_geometry::Point::new_scale(orca_geometry::Scale::Standard, 500., 500.),
    ));
    let mut model = model;
    let params = orca_arrange::ArrangeParams {
        min_obj_distance: orca_geometry::Scale::Standard.scaled(config.min_object_distance()),
        ..Default::default()
    };
    orca_arrange::arrange_objects(&mut model, &bed, &params, |_| {}).unwrap();
    process_and_export(&mut apply(model, config, bambu)).gcode
}

fn contains_all(gcode: &str, commands: &[&str]) {
    for command in commands {
        assert!(gcode.contains(command), "missing {command}");
    }
}

const SINGLE_LIMITS: &[(&str, &str)] = &[
    ("emit_machine_limits_to_gcode", "1"),
    ("machine_max_acceleration_x", "500,600"),
    ("machine_max_acceleration_y", "700,800"),
    ("machine_max_acceleration_z", "100,200"),
    ("machine_max_acceleration_e", "5000,6000"),
    ("machine_max_acceleration_extruding", "1200,1300"),
    ("machine_max_acceleration_retracting", "1400,1500"),
    ("machine_max_acceleration_travel", "1600,1700"),
    ("machine_max_speed_x", "100,100"),
    ("machine_max_speed_y", "110,110"),
    ("machine_max_speed_z", "10,10"),
    ("machine_max_speed_e", "50,50"),
    ("machine_max_jerk_x", "8,8"),
    ("machine_max_jerk_y", "9,9"),
    ("machine_max_jerk_z", "0.4,0.4"),
    ("machine_max_jerk_e", "5,5"),
    ("machine_max_junction_deviation", "0.02,0.03"),
];

#[test]
fn machine_envelope_uses_maximum_limits_of_the_used_extruders() {
    let gcode = slice(&[BASE, SINGLE_LIMITS].concat(), false).gcode;
    contains_all(
        &gcode,
        &[
            "M201 X500 Y700 Z100 E5000",
            "M203 X100 Y110 Z10 E50",
            "M204 P1200 R1400 T1600",
            "M205 X8.00 Y9.00 Z0.40 E5.00",
            "M205 J0.020",
        ],
    );
    let legacy = &[
        ("gcode_flavor", "marlin"),
        ("machine_max_acceleration_y", "500,600"),
        ("machine_max_acceleration_z", "500,600"),
    ];
    let gcode = slice(&[BASE, SINGLE_LIMITS, legacy].concat(), false).gcode;
    contains_all(&gcode, &["M204 P1200 R1400 T1200", "M205 X8.00 Y9.00 Z0.40 E5.00"]);

    let config = two_nozzles(&[
        ("emit_machine_limits_to_gcode", "1"),
        ("print_sequence", "by object"),
        ("flush_volumes_matrix", "0,0,0,0"),
        ("machine_max_acceleration_x", "500,0,1000,0"),
        ("machine_max_acceleration_y", "700,0,1100,0"),
        ("machine_max_acceleration_z", "100,0,300,0"),
        ("machine_max_acceleration_e", "5000,0,8000,0"),
        ("machine_max_acceleration_extruding", "1200,0,2200,0"),
        ("machine_max_acceleration_retracting", "1400,0,2400,0"),
        ("machine_max_acceleration_travel", "1600,0,2600,0"),
        ("machine_max_speed_x", "100,0,200,0"),
        ("machine_max_speed_y", "110,0,210,0"),
        ("machine_max_speed_z", "10,0,30,0"),
        ("machine_max_speed_e", "50,0,80,0"),
        ("machine_max_jerk_x", "8,0,12,0"),
        ("machine_max_jerk_y", "9,0,13,0"),
        ("machine_max_jerk_z", "0.4,0,0.6,0"),
        ("machine_max_jerk_e", "5,0,10,0"),
        ("machine_max_junction_deviation", "0.02,0,0.05,0"),
    ]);
    let gcode = arranged_gcode(two_objects(), config, false);
    contains_all(
        &gcode,
        &[
            "M201 X1000 Y1100 Z300 E8000",
            "M203 X200 Y210 Z30 E80",
            "M204 P2200 R2400 T2600",
            "M205 X12.00 Y13.00 Z0.60 E10.00",
            "M205 J0.050",
        ],
    );
}

#[test]
fn extruder_limits_fall_back_to_maximum_then_clamp_per_extruder() {
    let config = two_nozzles(&[
        ("emit_machine_limits_to_gcode", "1"),
        ("print_sequence", "by object"),
        ("flush_volumes_matrix", "0,0,0,0"),
        ("machine_max_acceleration_x", "500,0,1000,0"),
        ("machine_max_acceleration_y", "500,0,1000,0"),
        ("machine_max_acceleration_z", "100,0,200,0"),
        ("machine_max_acceleration_e", "5000,0,5000,0"),
        ("machine_max_acceleration_extruding", "500,0,2000,0"),
        ("machine_max_acceleration_retracting", "600,0,2000,0"),
        ("machine_max_acceleration_travel", "700,0,2500,0"),
        ("machine_max_speed_x", "100,0,200,0"),
        ("machine_max_speed_y", "110,0,210,0"),
        ("machine_max_speed_z", "10,0,30,0"),
        ("machine_max_speed_e", "50,0,80,0"),
        ("machine_max_jerk_x", "5,0,15,0"),
        ("machine_max_jerk_y", "6,0,16,0"),
        ("machine_max_jerk_z", "0.4,0,0.8,0"),
        ("machine_max_jerk_e", "3,0,8,0"),
        ("machine_max_junction_deviation", "0.02,0,0.08,0"),
        ("default_acceleration", "1500,1500"),
        ("outer_wall_acceleration", "1500,1500"),
        ("inner_wall_acceleration", "1500,1500"),
        ("top_surface_acceleration", "1500,1500"),
        ("initial_layer_acceleration", "1500,1500"),
        ("travel_acceleration", "1500,1500"),
    ]);
    let gcode = arranged_gcode(two_objects(), config, false);
    contains_all(
        &gcode,
        &[
            "M201 X1000 Y1000 Z200 E5000",
            "M204 P2000 R2000 T2500",
            "M205 X15.00 Y16.00 Z0.80 E8.00",
            "M205 J0.080",
            "M204 P500",
            "M204 T700",
            "M204 P1500",
        ],
    );
}

const SCRIPT: &str = "T[next_filament_id]\nM620 O{toolchange_count + 1}\n";

fn change_config(options: &[(&str, &str)]) -> DynamicConfig {
    two_nozzles(
        &[
            &[
                ("emit_machine_limits_to_gcode", "0"),
                ("change_filament_gcode", SCRIPT),
                ("flush_volumes_matrix", "0,140,140,0"),
            ],
            options,
        ]
        .concat(),
    )
}

fn check_ordinals(gcode: &str) {
    let ordinals: Vec<i32> = gcode
        .lines()
        .filter_map(|l| l.strip_prefix("M620 O"))
        .map(|s| s.split_whitespace().next().unwrap().parse().unwrap())
        .collect();
    assert!(!ordinals.is_empty());
    assert!(ordinals[0] <= 3, "{ordinals:?}");
    assert!(ordinals.windows(2).all(|w| w[1] == w[0] + 1), "{ordinals:?}");
}

fn count_prefix(gcode: &str, prefix: &str) -> usize {
    gcode.lines().filter(|l| l.starts_with(prefix)).count()
}

#[test]
fn change_blocks_have_consecutive_ordinals_and_one_tool_command() {
    for script in [SCRIPT, "M620 O{toolchange_count + 1}\n"] {
        let config = change_config(&[("print_sequence", "by object"), ("change_filament_gcode", script)]);
        let gcode = arranged_gcode(two_objects(), config, true);
        check_ordinals(&gcode);
        if script == SCRIPT {
            assert_eq!(count_prefix(&gcode, "M1020"), 0);
            assert!(count_prefix(&gcode, "T1") >= 1);
        } else {
            assert!(count_prefix(&gcode, "M1020 S1 H") >= 1);
        }
    }
}

#[test]
fn changeless_tower_visits_do_not_consume_ordinals() {
    let mut model = mesh_model(its_make_cube(10., 10., 10.), [0.; 3]);
    let mut range = DynamicConfig::default();
    set_options(&mut range, &[("extruder", "2"), ("layer_height", "0.2")]);
    model.objects[0].layer_config_ranges.insert([6., 10.], range);
    // Bambu Type 1 ordering reads one complete flush block per physical nozzle.
    let config = change_config(&[
        ("enable_prime_tower", "1"),
        ("flush_volumes_matrix", "0,140,140,0,0,140,140,0"),
        ("flush_multiplier", "1,1"),
    ]);
    let gcode = arranged_gcode(model, config, true);
    assert!(gcode.contains("CP TOOLCHANGE START"));
    check_ordinals(&gcode);
    assert_eq!(count_prefix(&gcode, "M1020"), 0);
}

#[test]
fn toolchange_variant_placeholders_read_printer_extruder_variant() {
    let config = change_config(&[
        ("print_sequence", "by object"),
        ("printer_extruder_variant", "Direct Drive TPU High Flow;Direct Drive TPU High Flow"),
        (
            "change_filament_gcode",
            "; VARIANT old={old_extruder_variant} new={new_extruder_variant}\nT[next_filament_id]\n",
        ),
    ]);
    let gcode = arranged_gcode(two_objects(), config, true);
    contains_all(&gcode, &["; VARIANT old=Direct Drive TPU High Flow new=Direct Drive TPU High Flow"]);
}

#[test]
fn current_tool_placeholders_resolve_without_local_injection() {
    let config = change_config(&[
        ("print_sequence", "by object"),
        (
            "before_layer_change_gcode",
            "; GVAR fid={current_filament_id} eid={current_extruder_id} nid={current_nozzle_id}\n",
        ),
    ]);
    let gcode = arranged_gcode(two_objects(), config, true);
    contains_all(&gcode, &["; GVAR fid=0 eid=0 nid=0", "; GVAR fid=1 eid=1 nid=1"]);
}

#[test]
fn custom_gcode_motion_limits_are_restored_before_generated_moves() {
    let gcode = slice(
        &[
            BASE,
            &[
                ("gcode_flavor", "marlin"),
                ("layer_change_gcode", "M204 S5000\nm205 x5 y5\n"),
                ("default_acceleration", "6000"),
                ("initial_layer_acceleration", "6000"),
                ("outer_wall_acceleration", "6000"),
                ("inner_wall_acceleration", "0"),
                ("default_jerk", "8"),
                ("initial_layer_jerk", "8"),
                ("outer_wall_jerk", "8"),
                ("inner_wall_jerk", "0"),
            ],
        ]
        .concat(),
        false,
    )
    .gcode;
    let (_, generated) = gcode.split_once("m205 x5 y5").unwrap();
    contains_all(generated, &["M204 S6000 ; adjust acceleration", "M205 X8 Y8 ; adjust jerk"]);
}

#[test]
fn percent_accelerations_use_their_declared_base_option() {
    let config = settings(&[
        ("gcode_flavor", "marlin"),
        ("machine_max_acceleration_extruding", "20000,20000"),
        ("default_acceleration", "4000"),
        ("initial_layer_acceleration", "0"),
        ("outer_wall_acceleration", "3000"),
        ("bridge_acceleration", "50%"),
        ("sparse_infill_acceleration", "25%"),
        ("internal_solid_infill_acceleration", "60%"),
        ("sparse_infill_density", "20%"),
    ]);
    let model = arranged(mesh_model(bridge(), [0.; 3]), &config);
    let expected = [
        ("Bridge", "bridge_acceleration", 1500),
        ("Sparse infill", "sparse_infill_acceleration", 1000),
        ("Internal solid infill", "internal_solid_infill_acceleration", 2400),
    ];
    for (_, key, acceleration) in expected {
        assert_eq!(config.abs_value_at(key, 0).unwrap() as i32, acceleration);
    }
    let gcode = process_and_export(&mut apply(model, config, false)).gcode;
    let mut rates = BTreeMap::<String, BTreeSet<i32>>::new();
    let mut role = String::new();
    let mut acceleration = 0;
    GCodeReader::new(&Default::default()).parse_buffer(&gcode, |r, l| {
        if let Some(name) = l.raw.strip_prefix(";TYPE:") {
            role = name.into();
        } else if l.cmd() == "M204"
            && let Some(value) = l.has_value('S')
        {
            acceleration = value as i32;
        } else if l.extruding(r) && l.dist_xy(r) > 0. {
            rates.entry(role.clone()).or_default().insert(acceleration);
        }
    });
    for (role, _, acceleration) in expected {
        assert_eq!(rates.get(role), Some(&BTreeSet::from([acceleration])), "{role}");
    }
}

#[test]
fn initial_filament_start_accepts_short_script_list() {
    let mut model = cube();
    set_options(&mut model.objects[0].config, &[("extruder", "2")]);
    let mut config = multifilament_config(2, &[]);
    config.insert("filament_start_gcode", orca_config::option::Value::Strings(vec!["; filament start".into()]));
    assert!(!arranged_gcode(model, config, true).is_empty());
}

fn descents(gcode: &str) -> (usize, usize) {
    let (mut descending, mut after_descent) = (0, 0);
    let (mut printed, mut descended) = (false, false);
    GCodeReader::new(&Default::default()).parse_buffer(gcode, |r, l| {
        let dz = l.dist(r, Axis::Z);
        let xy = l.dist(r, Axis::X) != 0. || l.dist(r, Axis::Y) != 0.;
        if l.travel() && dz < -1e-4 && xy {
            descending += 1;
        }
        if !matches!(l.cmd(), "G0" | "G1" | "G2" | "G3") {
            return;
        }
        if l.has(Axis::E) || dz > 1e-4 {
            printed |= xy && l.extruding(r);
            descended = false;
        } else if xy {
            after_descent += usize::from(descended);
            descended = false;
        } else if dz < -1e-4 {
            descended = printed;
        }
    });
    (descending, after_descent)
}

#[test]
fn lifted_nozzle_descends_after_travel_back_from_tower() {
    for lift in ["Normal Lift", "Slope Lift", "Spiral Lift", "Auto Lift"] {
        for arc in ["disabled", "enabled"] {
            let config = multifilament_config(
                2,
                &[
                    ("filament_self_index", "1,2"),
                    ("filament_extruder_variant", "Direct Drive Standard;Direct Drive Standard"),
                    ("z_hop", "0.4"),
                    ("retract_lift_below", "0"),
                    ("enable_prime_tower", "1"),
                    ("wipe_tower_x", "50"),
                    ("wipe_tower_y", "50"),
                    ("skirt_loops", "0"),
                    ("brim_type", "no_brim"),
                    ("enable_arc_fitting", arc),
                    ("z_hop_types", lift),
                ],
            );
            let model = arranged(two_objects(), &config);
            let gcode = process_and_export(&mut apply(model, config, true)).gcode;
            assert_eq!(descents(&gcode).0, 0, "{lift}, {arc}");
        }
    }
}

#[test]
fn lifted_nozzle_stays_up_over_concave_part_detour() {
    for lift in ["Normal Lift", "Slope Lift", "Spiral Lift"] {
        let config = settings(&[
            ("z_hop", "0.4"),
            ("retract_lift_below", "0"),
            ("retract_when_changing_layer", "1"),
            ("reduce_crossing_wall", "1"),
            ("seam_position", "random"),
            ("enable_arc_fitting", "disabled"),
            ("skirt_loops", "0"),
            ("brim_type", "no_brim"),
            ("z_hop_types", lift),
        ]);
        let model = arranged(mesh_model(concave(), [0.; 3]), &config);
        let gcode = process_and_export(&mut apply(model, config, true)).gcode;
        assert_eq!(descents(&gcode), (0, 0), "{lift}");
    }
}

#[test]
fn lifted_nozzle_stays_up_over_exclusion_volume_detour() {
    for lift in ["Normal Lift", "Slope Lift", "Spiral Lift"] {
        let config = settings(&[
            ("bed_exclude_volumes", "0..10;45x10,55x10,55x90,45x90"),
            ("z_hop", "0.4"),
            ("retract_lift_below", "0"),
            ("seam_slope_type", "all"),
            ("seam_slope_conditional", "0"),
            ("wall_sequence", "outer wall/inner wall"),
            ("enable_arc_fitting", "disabled"),
            ("skirt_loops", "0"),
            ("brim_type", "no_brim"),
            ("z_hop_types", lift),
        ]);
        let mut model = Model::default();
        for x in [20., 70.] {
            let object = model.add_object();
            let mut mesh = its_make_cube(10., 10., 2.);
            mesh.translate([x, 45., 0.]);
            object.add_volume(mesh, ModelVolumeType::ModelPart);
            object.add_instance(Default::default());
        }
        let gcode = process_and_export(&mut apply(model, config, false)).gcode;
        assert_eq!(descents(&gcode).1, 0, "{lift}");
    }
}

fn concave() -> IndexedTriangleSet {
    IndexedTriangleSet::new(
        vec![
            [0., 10., 0.],
            [0., 10., 10.],
            [0., 20., 0.],
            [0., 20., 10.],
            [10., 10., 0.],
            [10., 10., 10.],
            [20., 20., 0.],
            [20., 0., 0.],
            [10., 0., 0.],
            [20., 20., 10.],
            [10., 0., 10.],
            [20., 0., 10.],
        ],
        vec![
            [0, 1, 2],
            [2, 1, 3],
            [4, 5, 1],
            [0, 4, 1],
            [0, 2, 4],
            [4, 2, 6],
            [4, 6, 7],
            [4, 7, 8],
            [2, 3, 6],
            [6, 3, 9],
            [3, 1, 5],
            [9, 3, 5],
            [10, 11, 5],
            [11, 9, 5],
            [5, 4, 10],
            [10, 4, 8],
            [10, 8, 7],
            [11, 10, 7],
            [11, 7, 6],
            [9, 11, 6],
        ],
    )
    .unwrap()
}

#[test]
fn shipped_dual_nozzle_filament_change_scripts_resolve() {
    let Some(home) = std::env::var_os("HOME") else { return };
    let profiles =
        std::path::PathBuf::from(home).join(".local/share/orcaslicer-rs/reference/resources/profiles/BBL/machine");
    for printer in ["H2C", "H2D", "H2D Pro", "X2D"] {
        let machine = format!("Bambu Lab {printer} 0.4 nozzle");
        let template = format!("{machine} template change_filament_gcode");
        let data = match std::fs::read(profiles.join(format!("{machine}.json"))) {
            Ok(data) => data,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("Skipped shipped {printer} profile. Run scripts/reference.sh fetch to install it.");
                continue;
            }
            Err(err) => panic!("{printer}: {err}"),
        };
        let mut context = orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
        let profile = DynamicConfig::default().load_json(&data, &mut context, false).unwrap();
        assert!(profile["include"].contains(&format!("{template:?}")));
        let mut script = DynamicConfig::default();
        script.load_json_file(&profiles.join(format!("{template}.json")), &mut context, false).unwrap();
        let config = change_config(&[
            ("print_sequence", "by object"),
            ("change_filament_gcode", script.string("change_filament_gcode").unwrap()),
            ("printer_extruder_variant", "Direct Drive Standard;Direct Drive TPU High Flow"),
            ("hotend_cooling_rate", "2.0,2.0"),
            ("hotend_heating_rate", "2.0,2.0"),
        ]);
        let gcode = arranged_gcode(two_objects(), config, true);
        assert!(gcode.contains("set_filament_type:PLA"), "{printer}");
    }
}
