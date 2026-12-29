//! OrcaSlicer v2.5.5, tests/fff_print/test_multifilament.cpp.

use super::{
    DynamicConfig, GCodeReader, Model, Print, Value, add_cube, apply, arranged, cube, mesh_model, plate,
    process_and_export, set_options, settings,
};
use orca_mesh::its_make_cube;
use std::collections::BTreeSet;

fn multifilament_config(n: usize, options: &[(&str, &str)]) -> DynamicConfig {
    let mut config = settings(&[("nozzle_diameter", "0.4")]);
    config.insert("filament_diameter", Value::Floats(vec![1.75; n]));
    config.set_num_filaments(n);
    for key in [
        "filament_type",
        "filament_vendor",
        "filament_start_gcode",
        "filament_change_length",
        "filament_change_length_nc",
        "filament_ramming_travel_time",
        "filament_ramming_travel_time_nc",
        "filament_ramming_volumetric_speed",
        "filament_ramming_volumetric_speed_nc",
        "nozzle_temperature",
        "nozzle_temperature_initial_layer",
    ] {
        config.get_mut(key).unwrap().resize(n, None).unwrap();
    }
    let palette = ["#FF0000", "#00FF00", "#0000FF", "#FFFF00"];
    config.insert("filament_colour", Value::Strings(palette.into_iter().cycle().take(n).map(str::to_owned).collect()));
    config.insert(
        "flush_volumes_matrix",
        Value::Floats((0..n * n).map(|i| if i / n == i % n { 0. } else { 280. }).collect()),
    );
    set_options(&mut config, options);
    config
}

fn prepared(model: Model, mut config: DynamicConfig) -> Print {
    set_options(&mut config, &[("gcode_comments", "1")]);
    apply(arranged(model, &config), config, false)
}

fn gcode(model: Model, config: DynamicConfig) -> String {
    process_and_export(&mut prepared(model, config)).gcode
}

fn tool(cmd: &str) -> Option<i32> {
    let number = cmd.strip_prefix('T')?;
    number.as_bytes().first().filter(|b| b.is_ascii_digit())?;
    number.parse().ok()
}

fn tools_for_role(gcode: &str, role: &str) -> BTreeSet<i32> {
    let mut current = 0;
    let mut tools = BTreeSet::new();
    GCodeReader::new(&Default::default()).parse_buffer(gcode, |reader, line| {
        if let Some(next) = tool(line.cmd()) {
            current = next;
        } else if line.extruding(reader) && line.comment().contains(role) {
            tools.insert(current);
        }
    });
    tools
}

fn tools_for_feature(gcode: &str, feature: &str) -> BTreeSet<i32> {
    let (mut current, mut in_feature) = (0, false);
    let mut tools = BTreeSet::new();
    GCodeReader::new(&Default::default()).parse_buffer(gcode, |reader, line| {
        if let Some(next) = tool(line.cmd()) {
            current = next;
        } else if let Some(name) = line.comment().strip_prefix("TYPE:").filter(|_| line.cmd().is_empty()) {
            in_feature = name == feature;
        } else if in_feature && line.extruding(reader) && line.dist_xy(reader) > 0. {
            tools.insert(current);
        }
    });
    tools
}

fn idle_tool_changes(gcode: &str) -> usize {
    let (mut in_layers, mut changed, mut extruded) = (false, false, false);
    let mut idle = 0;
    GCodeReader::new(&Default::default()).parse_buffer(gcode, |reader, line| {
        let change = tool(line.cmd()).is_some();
        if change || line.comment() == "LAYER_CHANGE" {
            idle += usize::from(changed && !extruded);
            in_layers |= !change;
            changed = change && in_layers;
            extruded = false;
        } else if line.extruding(reader) && line.dist_xy(reader) > 0. {
            extruded = true;
        }
    });
    idle + usize::from(changed && !extruded)
}

const BARE: &[(&str, &str)] = &[("skirt_loops", "0"), ("brim_type", "no_brim")];

fn feature_filaments<'a>(wall: &'a str, fill: &'a str) -> [(&'static str, &'a str); 6] {
    [
        ("sparse_infill_filament_id", fill),
        ("internal_solid_filament_id", fill),
        ("top_surface_filament_id", fill),
        ("bottom_surface_filament_id", fill),
        ("outer_wall_filament_id", wall),
        ("inner_wall_filament_id", wall),
    ]
}

#[test]
fn each_feature_prints_with_its_assigned_filament() {
    for fill in ["1", "2"] {
        for wall in ["1", "2"] {
            let options = [
                &feature_filaments(wall, fill)[..],
                &[("skirt_loops", "1"), ("brim_type", "outer_only"), ("brim_width", "5")],
            ]
            .concat();
            let result = gcode(cube(), multifilament_config(2, &options));
            let wall = BTreeSet::from([wall.parse::<i32>().unwrap() - 1]);
            let fill = BTreeSet::from([fill.parse::<i32>().unwrap() - 1]);
            assert_eq!(tools_for_role(&result, "perimeter"), wall);
            assert_eq!(tools_for_role(&result, "infill"), fill);
            assert_eq!(tools_for_role(&result, "brim"), wall);
            assert_eq!(tools_for_role(&result, "skirt"), wall);
        }
    }
}

#[test]
fn each_feature_prints_with_its_assigned_filament_with_three_filaments() {
    let result = gcode(cube(), multifilament_config(3, &[&feature_filaments("3", "2")[..], BARE].concat()));
    assert_eq!(tools_for_role(&result, "perimeter"), BTreeSet::from([2]));
    assert_eq!(tools_for_role(&result, "infill"), BTreeSet::from([1]));
}

#[test]
fn per_object_wall_filament_override_is_honored() {
    let mut model = cube();
    let second = add_cube(&mut model, "object.stl", 0.);
    set_options(&mut second.config, &[("outer_wall_filament_id", "2"), ("inner_wall_filament_id", "2")]);
    let result = gcode(model, multifilament_config(2, &[BARE, &[("print_sequence", "by object")]].concat()));
    assert_eq!(tools_for_role(&result, "perimeter"), BTreeSet::from([0, 1]));
    assert_eq!(tools_for_role(&result, "infill"), BTreeSet::from([0]));
}

#[test]
fn features_left_at_default_print_with_the_object_filament() {
    let features = [
        ("sparse_infill_filament_id", "Sparse infill"),
        ("internal_solid_filament_id", "Internal solid infill"),
        ("top_surface_filament_id", "Top surface"),
        ("bottom_surface_filament_id", "Bottom surface"),
    ];
    for (selected, _) in features {
        let result = gcode(cube(), multifilament_config(2, &[BARE, &[(selected, "2")]].concat()));
        for (key, feature) in features {
            assert_eq!(
                tools_for_feature(&result, feature),
                BTreeSet::from([i32::from(key == selected)]),
                "{selected} {feature}"
            );
        }
    }
}

fn thin_wall(y: f64, walls: &str, options: &[(&str, &str)]) -> String {
    let model = mesh_model(its_make_cube(20., y, 5.), [0.; 3]);
    let config =
        multifilament_config(2, &[BARE, &[("wall_generator", "classic"), ("wall_loops", walls)], options].concat());
    gcode(model, config)
}

#[test]
fn gap_fill_does_not_schedule_sparse_infill_filament() {
    let result =
        thin_wall(1.9, "2", &[&feature_filaments("1", "1")[..], &[("sparse_infill_filament_id", "2")]].concat());
    assert_eq!(tools_for_feature(&result, "Gap infill"), BTreeSet::from([0]));
    assert!(tools_for_feature(&result, "Sparse infill").is_empty());
    assert_eq!(idle_tool_changes(&result), 0);
}

#[test]
fn gap_fill_between_walls_uses_the_inner_wall_filament() {
    let result = thin_wall(1.9, "2", &[("outer_wall_filament_id", "2")]);
    assert_eq!(tools_for_feature(&result, "Gap infill"), BTreeSet::from([0]));
    assert_eq!(tools_for_feature(&result, "Outer wall"), BTreeSet::from([1]));
    assert_eq!(idle_tool_changes(&result), 0);
}

#[test]
fn single_wall_gap_fill_does_not_use_the_inner_wall_filament() {
    let result = thin_wall(1.1, "1", &[("inner_wall_filament_id", "2")]);
    assert_eq!(tools_for_feature(&result, "Gap infill"), BTreeSet::from([0]));
    assert_eq!(idle_tool_changes(&result), 0);
}

#[test]
fn layer_without_inner_walls_does_not_switch_to_the_inner_wall_filament() {
    let mut mesh = its_make_cube(20., 20., 2.);
    let mut fin = its_make_cube(20., 0.5, 5.);
    fin.translate([0., 9.75, 2.]);
    mesh.merge(&fin);
    let options = [
        BARE,
        &feature_filaments("1", "1"),
        &[("wall_generator", "arachne"), ("wall_loops", "2"), ("inner_wall_filament_id", "2")],
    ]
    .concat();
    let result = gcode(mesh_model(mesh, [0.; 3]), multifilament_config(2, &options));
    assert_eq!(tools_for_feature(&result, "Inner wall"), BTreeSet::from([1]));
    assert_eq!(idle_tool_changes(&result), 0);
}

fn map_config(map: &str, physical: &str) -> DynamicConfig {
    let mut config = multifilament_config(
        2,
        &[
            ("gcode_flavor", "marlin2"),
            ("emit_machine_limits_to_gcode", "1"),
            ("single_extruder_multi_material", "0"),
            ("nozzle_diameter", "0.4,0.4"),
            ("extruder_printable_height", "0,0"),
            ("printer_extruder_id", "1,2"),
            ("printer_extruder_variant", "Direct Drive Standard,Direct Drive Standard"),
            ("filament_map_mode", "Manual"),
            ("filament_map", map),
            ("physical_extruder_map", physical),
            ("sparse_infill_filament_id", "2"),
            ("enable_prime_tower", "0"),
            ("skirt_loops", "0"),
            ("brim_type", "no_brim"),
            ("extruder_offset", "0x0,10x5"),
        ],
    );
    config.insert("flush_volumes_matrix", Value::Floats(vec![0., 280., 280., 0., 0., 280., 280., 0.]));
    for key in ["flush_multiplier", "flush_multiplier_fast"] {
        config.get_mut(key).unwrap().resize(2, None).unwrap();
    }
    for key in [
        "machine_max_acceleration_x",
        "machine_max_acceleration_y",
        "machine_max_acceleration_z",
        "machine_max_acceleration_e",
        "machine_max_acceleration_extruding",
        "machine_max_acceleration_retracting",
        "machine_max_acceleration_travel",
        "machine_max_speed_x",
        "machine_max_speed_y",
        "machine_max_speed_z",
        "machine_max_speed_e",
        "machine_max_jerk_x",
        "machine_max_jerk_y",
        "machine_max_jerk_z",
        "machine_max_jerk_e",
        "machine_max_junction_deviation",
    ] {
        config.insert(key, Value::Floats(vec![500., 0., 1000., 0.]));
    }
    config
}

fn body(gcode: &str) -> String {
    let mut in_config = false;
    gcode
        .lines()
        .filter(|line| {
            if line.starts_with("; CONFIG_BLOCK_START") {
                in_config = true;
            }
            let keep = !in_config && !line.starts_with("; generated by");
            if line.starts_with("; CONFIG_BLOCK_END") {
                in_config = false;
            }
            keep
        })
        .flat_map(|line| [line, "\n"])
        .collect()
}

#[test]
fn out_of_range_filament_maps_use_the_first_nozzle() {
    let first = body(&gcode(cube(), map_config("1,1", "0")));
    let second = body(&gcode(cube(), map_config("1,2", "0")));
    assert!(first.contains("M201 "));
    assert_ne!(first, second);
    for bad in ["0", "3", "-1", "100"] {
        let actual = body(&gcode(cube(), map_config(&format!("1,{bad}"), "0")));
        assert!(actual == first, "{bad}");
        assert!(actual != second, "{bad}");
    }
}

#[test]
fn in_range_filament_maps_are_preserved() {
    let mut print = prepared(cube(), map_config("1,2", "0"));
    plate::process_valid(&mut print, 0).unwrap();
    assert_eq!(print.settings.config.filament_map, [1, 2]);
}

#[test]
fn long_filament_maps_are_truncated_to_the_filament_count() {
    let mut config = map_config("1,2,1,1", "0");
    set_options(&mut config, &[("filament_volume_map", "0,0,0,0"), ("filament_nozzle_map", "0,1,0,0")]);
    let mut print = prepared(cube(), config.clone());
    plate::process_valid(&mut print, 0).unwrap();
    assert_eq!(print.settings.config.filament_map, [1, 2]);
    assert_eq!(print.settings.config.filament_volume_map.len(), 2);
    assert_eq!(print.settings.config.filament_nozzle_map.len(), 2);
    assert!(body(&gcode(cube(), config)) == body(&gcode(cube(), map_config("1,2", "0"))));
}

#[test]
fn out_of_range_physical_extruder_maps_still_export() {
    for map in ["0,-1", "0,2", "0,100", "-1,0"] {
        let output = gcode(cube(), map_config("1,2", map));
        assert!(output.contains("; CONFIG_BLOCK_END"), "{map}");
        assert!(output.contains("; EXECUTABLE_BLOCK_END"), "{map}");
    }
}

const TEMPERATURE: &[(&str, &str)] = &[
    ("nozzle_temperature", "240,240"),
    ("nozzle_temperature_initial_layer", "240,240"),
    ("machine_start_gcode", ""),
    ("enable_prime_tower", "0"),
];

#[test]
fn single_extruder_multimaterial_emits_m104_after_t0() {
    let output = gcode(cube(), multifilament_config(2, TEMPERATURE));
    let mut commands = output.lines().map(orca_gcode::GCodeLine::parse).filter(|line| !line.cmd().is_empty());
    assert!(commands.any(|line| line.cmd() == "T0"));
    let next = commands.next().unwrap();
    assert_eq!(next.cmd(), "M104");
    assert_eq!(next.has_value('S').map(|s| s as i32), Some(240));
}

#[test]
fn single_filament_does_not_set_temperature_after_start_gcode() {
    let output = gcode(
        cube(),
        multifilament_config(1, &[("machine_start_gcode", "; START_GCODE_END\n"), ("enable_prime_tower", "0")]),
    );
    let start = output.find("; START_GCODE_END").unwrap();
    let end = output[start..].find(";LAYER_CHANGE").unwrap();
    let between = &output[start..start + end];
    for unexpected in ["M104", "M109", "T0"] {
        assert!(!between.contains(unexpected));
    }
}

#[test]
fn custom_m104_wins_on_a_t0_only_print() {
    let output =
        gcode(cube(), multifilament_config(2, &[TEMPERATURE, &[("filament_start_gcode", "M104 S255\n")]].concat()));
    let mut lines = output.lines().map(orca_gcode::GCodeLine::parse);
    assert!(lines.any(|line| line.cmd() == "T0"));
    let temps: Vec<_> = lines
        .take_while(|line| line.comment() != "LAYER_CHANGE")
        .filter(|line| matches!(line.cmd(), "M104" | "M109"))
        .filter_map(|line| line.has_value('S').map(|s| s as i32))
        .collect();
    assert!(temps.len() >= 2);
    assert_eq!(temps.first(), Some(&240));
    assert_eq!(temps.last(), Some(&255));
}

#[test]
fn overhanging_inner_walls_use_the_inner_wall_filament() {
    for wall_generator in ["classic", "arachne"] {
        let mut mesh = its_make_cube(4., 4., 5.);
        mesh.translate([8., 8., 0.]);
        let mut slab = its_make_cube(20., 20., 2.);
        slab.translate([0., 0., 5.]);
        mesh.merge(&slab);
        let options = [
            BARE,
            &feature_filaments("1", "1"),
            &[
                ("wall_generator", wall_generator),
                ("wall_loops", "2"),
                ("inner_wall_filament_id", "2"),
                ("detect_overhang_wall", "1"),
                ("extra_perimeters_on_overhangs", "0"),
                ("enable_support", "0"),
            ],
        ]
        .concat();
        let output = gcode(mesh_model(mesh, [0.; 3]), multifilament_config(2, &options));
        assert_eq!(tools_for_feature(&output, "Outer wall"), BTreeSet::from([0]), "{wall_generator}");
        assert_eq!(tools_for_feature(&output, "Inner wall"), BTreeSet::from([1]), "{wall_generator}");
        assert_eq!(tools_for_feature(&output, "Overhang wall"), BTreeSet::from([0, 1]), "{wall_generator}");
    }
}

#[test]
fn top_and_bottom_surfaces_with_gap_fill_use_their_filaments() {
    let cylinder = orca_mesh::its_make_cylinder(10., 10., 2_f64.to_radians());
    let config = multifilament_config(
        4,
        &[
            BARE,
            &[
                ("wall_generator", "arachne"),
                ("gap_fill_target", "topbottom"),
                ("outer_wall_filament_id", "1"),
                ("inner_wall_filament_id", "1"),
                ("sparse_infill_filament_id", "1"),
                ("internal_solid_filament_id", "2"),
                ("top_surface_filament_id", "3"),
                ("bottom_surface_filament_id", "4"),
            ],
        ]
        .concat(),
    );
    let output = gcode(mesh_model(cylinder, [0.; 3]), config);
    assert!(!tools_for_feature(&output, "Gap infill").is_empty());
    assert_eq!(tools_for_feature(&output, "Top surface"), BTreeSet::from([2]));
    assert_eq!(tools_for_feature(&output, "Bottom surface"), BTreeSet::from([3]));
    assert_eq!(idle_tool_changes(&output), 0);
}

const TYPE1: &[(&str, &str)] = &[
    ("enable_prime_tower", "1"),
    ("wipe_tower_type", "type1"),
    ("prime_tower_width", "35"),
    ("wipe_tower_x", "120"),
    ("wipe_tower_y", "120"),
    ("printable_area", "0x0,200x0,200x200,0x200"),
];

fn toolchange_fixture(tower: bool, options: &[(&str, &str)]) -> (Model, DynamicConfig) {
    let mut model = cube();
    add_cube(&mut model, "object.stl", 0.);
    let path = if tower {
        for (i, object) in model.objects.iter_mut().enumerate() {
            object.config.insert("extruder", Value::Int(i as i32 + 1));
        }
        TYPE1
    } else {
        set_options(&mut model.objects[1].config, &[("outer_wall_filament_id", "2"), ("inner_wall_filament_id", "2")]);
        &[("print_sequence", "by object")]
    };
    (model, multifilament_config(2, &[BARE, path, options].concat()))
}

#[test]
fn toolchange_gcode_is_bracketed_against_fan_mover_splitting() {
    for tower in [false, true] {
        let (model, config) = toolchange_fixture(
            tower,
            &[
                ("change_filament_gcode", "; fan full\nM106 P1 S255\nM400 S3\nG1 X77 F5000\nG1 X91 F3000\n"),
                ("fan_speedup_time", "0.5"),
                ("fan_kickstart", "0.1"),
            ],
        );
        let output = gcode(model, config);
        let (commands, _) = output.split_once("; CONFIG_BLOCK_START").unwrap();
        let total = commands.matches("G1 X77 F5000").count();
        assert!(total > 0, "tower={tower}");
        assert_eq!(commands.matches("M400 S3\nG1 X77 F5000").count(), total, "tower={tower}");
        assert!(commands.matches(";_FAN_MOVER_SKIP_START").count() <= 1, "tower={tower}");
    }
}

#[test]
fn filament_scripts_receive_placeholders_on_every_toolchange_path() {
    for tower in [false, true] {
        let (model, mut config) = toolchange_fixture(tower, &[]);
        let start = "; filament start [filament_extruder_id] [layer_num] [layer_z] [max_layer_z]";
        let end = "; filament end [filament_extruder_id] [layer_num] [layer_z] [max_layer_z]";
        config.insert("filament_start_gcode", Value::Strings(vec![start.into(); 2]));
        config.insert("filament_end_gcode", Value::Strings(vec![end.into(); 2]));
        let output = gcode(model, config);
        assert!(output.contains("\n; filament start 1 "), "tower={tower}");
        if tower {
            assert!(output.matches("\n; filament end 1 ").count() > 1);
        } else {
            assert!(output.contains("\n; filament end 0 "));
        }
    }
}

#[test]
fn printable_copy_count_controls_the_sequential_prime_tower() {
    let mut config = multifilament_config(
        2,
        &[
            ("print_sequence", "by object"),
            ("enable_prime_tower", "1"),
            ("outer_wall_filament_id", "2"),
            ("timelapse_type", "0"),
            ("enable_wrapping_detection", "0"),
        ],
    );
    let mut model = mesh_model(its_make_cube(10., 10., 10.), [0.; 3]);
    model.objects[0].add_instance(Default::default());
    let mut model = arranged(model, &config);
    let mut print = apply(model.clone(), config.clone(), false);
    let copies = |print: &Print| print.objects.iter().map(|o| o.instances.len()).sum::<usize>();
    assert_eq!(print.objects.len(), 1);
    assert_eq!(copies(&print), 2);
    assert_eq!(print.filaments(true).len(), 2);
    assert!(!print.settings.has_wipe_tower());

    model.objects[0].instances[1].printable = false;
    print.apply(model.clone(), config.clone()).unwrap();
    assert_eq!(copies(&print), 1);
    assert!(print.settings.has_wipe_tower());

    model.objects[0].instances[1].printable = true;
    set_options(&mut config, &[("print_sequence", "by layer")]);
    print.apply(model, config).unwrap();
    assert_eq!(copies(&print), 2);
    assert!(print.settings.has_wipe_tower());
}

#[test]
fn objects_above_a_raft_are_resliced_when_a_filament_switch_enables_the_tower() {
    let config = multifilament_config(
        2,
        &[
            TYPE1,
            &[
                ("independent_support_layer_height", "1"),
                ("raft_layers", "2"),
                ("raft_contact_distance", "0.1"),
                ("layer_height", "0.2"),
                ("initial_layer_print_height", "0.2"),
            ],
        ]
        .concat(),
    );
    let mut model = cube();
    add_cube(&mut model, "object.stl", 0.);
    let mut model = arranged(model, &config);
    let mut print = apply(model.clone(), config.clone(), false);
    plate::process_valid(&mut print, 0).unwrap();
    model.objects[1].config.insert("extruder", Value::Int(2));
    print.apply(model.clone(), config.clone()).unwrap();
    assert!(print.settings.config.enable_prime_tower);
    plate::process_valid(&mut print, 0).unwrap();
    let mut fresh = apply(model, config, false);
    plate::process_valid(&mut fresh, 0).unwrap();
    let first_z = |p: &Print| p.objects[0].layers[0].print_z;
    assert!((first_z(&print) - first_z(&fresh)).abs() <= orca_geometry::EPSILON);
}

fn paint_second_filament(model: &mut Model, all: bool) {
    let volume = &mut model.objects[0].volumes[0];
    let facets = volume.mesh.indices().len();
    for facet in 0..if all { facets } else { facets / 2 } {
        // A leaf in material state 2.
        assert!(volume.mmu_segmentation_facets.set_triangle_from_string(facet, "8"));
    }
}

#[test]
fn spiral_vase_can_print_a_model_painted_all_over_with_another_filament() {
    for all in [true, false] {
        for band in ["", "mmu_segmented_region_max_width", "mmu_segmented_region_interlocking_depth"] {
            for beam in [false, true] {
                let mut config = multifilament_config(
                    2,
                    &[BARE, &[("spiral_mode", "1"), ("enable_prime_tower", "0"), ("layer_change_gcode", "G92 E0")]]
                        .concat(),
                );
                config.insert("interlocking_beam", Value::Bool(beam));
                if !band.is_empty() {
                    set_options(&mut config, &[(band, "1")]);
                }
                let mut model = cube();
                paint_second_filament(&mut model, all);
                assert_eq!(model.objects[0].volumes[0].is_mm_painted_everywhere(), all);
                let mut print = prepared(model, config);
                let error = print.validate().error;
                if !all || (!band.is_empty() && !beam) {
                    assert!(error.unwrap().message.contains("more than one material"), "{all} {band} {beam}");
                } else {
                    assert!(error.is_none(), "{error:?}");
                    let output = process_and_export(&mut print).gcode;
                    assert_eq!(tools_for_role(&output, "perimeter"), BTreeSet::from([1]));
                    assert_eq!(tools_for_role(&output, "infill"), BTreeSet::from([1]));
                }
            }
        }
    }
}

#[test]
fn shrinkage_follows_the_filament_painted_over_the_whole_model() {
    use orca_geometry::Extents;
    for all in [true, false] {
        for band in [false, true] {
            let mut config = multifilament_config(
                2,
                &[
                    ("filament_shrink", "100%,90%"),
                    ("enable_prime_tower", "0"),
                    ("xy_contour_compensation", "0"),
                    ("layer_change_gcode", "G92 E0"),
                ],
            );
            if band {
                set_options(&mut config, &[("mmu_segmented_region_max_width", "1")]);
            }
            let mut model = cube();
            paint_second_filament(&mut model, all);
            let mut print = prepared(model, config);
            let validation = print.validate();
            assert!(validation.error.is_none());
            let applied = all && !band;
            let warning =
                validation.warnings.iter().any(|issue| issue.message.contains("Filament shrinkage will not be used"));
            assert_eq!(warning, !applied, "{all} {band}");
            plate::process_valid(&mut print, 0).unwrap();
            let layers = &print.objects[0].layers;
            let width = layers[layers.len() / 2].lslices.extents().size().x;
            let expected = if applied { 20. * 100. / 90. } else { 20. };
            assert!((print.settings.scale.unscaled(width) - expected).abs() <= 0.01, "{all} {band}");
        }
    }
}

#[test]
fn multi_extruder_slice_survives_a_short_max_layer_height_array() {
    let config = multifilament_config(
        2,
        &[
            ("nozzle_diameter", "0.4,0.4"),
            ("printer_extruder_id", "1,2"),
            ("printer_extruder_variant", "Direct Drive Standard,Direct Drive Standard"),
            ("extruder_printable_height", "0,0"),
            ("max_layer_height", "0.3"),
        ],
    );
    let mut print = prepared(cube(), config);
    plate::process_valid(&mut print, 0).unwrap();
    assert!(!print.objects[0].layers.is_empty());
}
