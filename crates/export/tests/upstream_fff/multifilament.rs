//! OrcaSlicer v2.5.5, tests/fff_print/test_multifilament.cpp.

use super::{
    DynamicConfig, GCodeReader, Model, Print, Value, add_cube, apply, arranged, cube, mesh_model, plate,
    process_and_export, set_options, settings,
};
use orca_mesh::its_make_cube;
use std::collections::BTreeSet;

pub(super) fn multifilament_config(n: usize, options: &[(&str, &str)]) -> DynamicConfig {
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

pub(super) fn tool(cmd: &str) -> Option<i32> {
    let number = cmd.strip_prefix('T')?;
    number.as_bytes().first().filter(|b| b.is_ascii_digit())?;
    number.parse().ok()
}

pub(super) fn tools_for_role(gcode: &str, role: &str) -> BTreeSet<i32> {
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

fn object_filaments(heights: &[f64], filaments: &[i32]) -> Model {
    let mut model = Model::default();
    for (i, (&height, &filament)) in heights.iter().zip(filaments).enumerate() {
        let object = super::add_box(&mut model, "object.stl", [40. * i as f64, 0., 0.], height);
        object.config.insert("extruder", Value::Int(filament));
    }
    model
}

fn temperature_commands(gcode: &str) -> impl Iterator<Item = (i32, Option<i32>)> {
    gcode.lines().filter_map(|line| {
        let mut tokens = line.split(';').next()?.split_whitespace();
        if !matches!(tokens.next()?, "M104" | "M109") {
            return None;
        }
        let mut temperature = None;
        let mut heater = None;
        for token in tokens {
            if let Some(value) = token.strip_prefix('S') {
                temperature = value.parse().ok();
            }
            if let Some(value) = token.strip_prefix('T') {
                heater = value.parse().ok();
            }
        }
        Some((temperature?, heater))
    })
}

pub(super) fn size_flush_to_nozzles(config: &mut DynamicConfig, filaments: usize, nozzles: usize) {
    let matrix = config.floats("flush_volumes_matrix").unwrap()[..filaments * filaments].repeat(nozzles);
    config.insert("flush_volumes_matrix", Value::Floats(matrix));
    for key in ["flush_multiplier", "flush_multiplier_fast"] {
        config.get_mut(key).unwrap().resize(nozzles, None).unwrap();
    }
}

fn imex_config(n: usize, wall: &str, fill: &str, options: &[(&str, &str)]) -> DynamicConfig {
    let mut config = multifilament_config(
        n,
        &[
            BARE,
            &feature_filaments(wall, fill),
            &[
                ("nozzle_diameter", "0.4,0.4,0.4,0.4,0.4,0.4,0.4"),
                ("printer_extruder_id", "1,2,3,4,5,6,7"),
                ("extruder_printable_height", "0,0,0,0,0,0,0"),
                ("physical_extruder_map", "0,0,0,0,1,2,3"),
                ("is_imex", "1"),
                ("imex_mode_names", "primary;copy"),
                ("imex_mode_active_tools", "0:P;0:P,1:C"),
                ("gcode_flavor", "klipper"),
            ],
            options,
        ]
        .concat(),
    );
    config.insert("printer_extruder_variant", Value::Strings(vec!["Direct Drive Standard".into(); 7]));
    size_flush_to_nozzles(&mut config, n, 7);
    config
}

fn imex_temperature_config(mode: &str, options: &[(&str, &str)]) -> DynamicConfig {
    imex_config(
        7,
        "1",
        "1",
        &[
            &[("imex_parallel_mode", mode), ("nozzle_temperature_initial_layer", "200"), ("nozzle_temperature", "240")],
            options,
        ]
        .concat(),
    )
}

#[test]
fn parallel_imex_transitions_both_heads_to_second_layer_temperature() {
    let result = gcode(cube(), imex_temperature_config("copy", &[]));
    assert!(result.contains("M104 S240 T0"));
    assert!(result.contains("M104 S240 T1"));
}

fn used_script(slots: &[usize]) -> String {
    slots.iter().map(|i| format!(";USED{i}:{{if is_extruder_used[{i}]}}1{{else}}0{{endif}}\n")).collect()
}

#[test]
fn primary_imex_marks_only_the_printing_filament() {
    let result = gcode(
        cube(),
        imex_config(7, "6", "6", &[("imex_parallel_mode", "primary"), ("machine_start_gcode", &used_script(&[0, 5]))]),
    );
    assert!(result.contains(";USED5:1"));
    assert!(result.contains(";USED0:0"));
}

#[test]
fn copy_imex_marks_the_secondary_filament() {
    let result = gcode(
        cube(),
        imex_config(7, "1", "1", &[("imex_parallel_mode", "copy"), ("machine_start_gcode", &used_script(&[0, 4, 5]))]),
    );
    for expected in [";USED0:1", ";USED4:1", ";USED5:0"] {
        assert!(result.contains(expected), "{expected}");
    }
}

#[test]
fn primary_imex_transitions_to_second_layer_temperature() {
    assert!(gcode(cube(), imex_temperature_config("primary", &[])).contains("M104 S240"));
}

#[test]
fn unknown_imex_mode_falls_back_to_primary() {
    let result = gcode(cube(), imex_temperature_config("copy-renamed", &[]));
    assert!(result.contains("M104 S240"));
    assert!(!result.contains("M104 S240 T"));
    assert!(result.lines().any(|line| tool(line.split_whitespace().next().unwrap_or_default()) == Some(0)));
}

#[test]
fn iqex_temperatures_cover_every_active_carriage() {
    let result = gcode(
        cube(),
        imex_temperature_config(
            "iq-copy",
            &[
                ("imex_mode_names", "primary;copy;iq-copy"),
                ("imex_mode_active_tools", "0:P;0:P,1:C;0:P,1:C,2:C,3:C"),
                ("machine_start_gcode", &used_script(&[0, 4, 5, 6])),
            ],
        ),
    );
    for slot in [0, 4, 5, 6] {
        assert!(result.contains(&format!(";USED{slot}:1")), "slot {slot}");
    }
    for head in 0..4 {
        assert!(result.contains(&format!("M104 S240 T{head}")), "head {head}");
    }
}

#[test]
fn imex_heater_commands_use_physical_heads() {
    let config = imex_config(
        7,
        "0",
        "0",
        &[
            ("imex_parallel_mode", "primary"),
            ("ooze_prevention", "1"),
            ("standby_temperature_delta", "-50"),
            ("single_extruder_multi_material", "0"),
            ("nozzle_temperature_initial_layer", "200,200,200,200,200,200,200"),
            ("nozzle_temperature", "240,240,240,240,240,240,240"),
        ],
    );
    let result = gcode(object_filaments(&[20., 20.], &[1, 5]), config);
    assert!(result.contains("\nT4"));
    assert!(temperature_commands(&result).filter_map(|(_, heater)| heater).all(|heater| heater <= 3));
}

#[test]
fn non_imex_heater_commands_keep_logical_filament_ids() {
    let mut config = map_config("1,2", "1,0");
    set_options(
        &mut config,
        &[
            ("gcode_flavor", "klipper"),
            ("emit_machine_limits_to_gcode", "0"),
            ("sparse_infill_filament_id", "0"),
            ("extruder_offset", "0x0,0x0"),
            ("ooze_prevention", "1"),
            ("standby_temperature_delta", "-50"),
            ("idle_temperature", "151,173"),
            ("nozzle_temperature_initial_layer", "215,215"),
            ("nozzle_temperature", "240,240"),
            ("preheat_time", "0"),
        ],
    );
    let result = gcode(object_filaments(&[20., 20.], &[1, 2]), config);
    for (temp, head) in [(151, 0), (173, 1)] {
        let addressed: BTreeSet<_> = temperature_commands(&result)
            .filter(|(temperature, _)| *temperature == temp)
            .filter_map(|(_, heater)| heater)
            .collect();
        assert_eq!(addressed, BTreeSet::from([head]), "idle temperature {temp}");
    }
}

#[test]
fn a_filament_unrouted_to_the_imex_primary_blocks_validation() {
    let print = prepared(object_filaments(&[20.], &[6]), imex_config(7, "6", "6", &[("imex_parallel_mode", "copy")]));
    let issue = print.validate().error.unwrap();
    assert!(issue.message.contains("T1"), "{issue:?}");
    assert!(issue.message.contains("T3"), "{issue:?}");
}

fn mixed_imex_config(blend: bool) -> DynamicConfig {
    imex_config(
        8,
        "8",
        "8",
        &[
            ("imex_parallel_mode", "copy"),
            ("filament_is_mixed", if blend { "0,0,0,0,0,0,0,1" } else { "0,0,0,0,0,0,0,0" }),
            ("filament_mixed_components", ";;;;;;;1,5"),
            ("filament_mixed_sublayer_ratios", ";;;;;;;"),
            ("filament_mixed_gradient", "0,0,0,0,0,0,0,0"),
            ("filament_mixed_gradient_range", ";;;;;;;"),
            ("filament_mixed_gradient_curve", ";;;;;;;"),
            ("filament_mixed_gradient_per_part", "0,0,0,0,0,0,0,0"),
        ],
    )
}

#[test]
fn a_mixed_filament_blocks_imex_parallel_validation() {
    let print = prepared(object_filaments(&[20.], &[8]), mixed_imex_config(true));
    let issue = print.validate().error.unwrap();
    assert!(issue.message.contains("Mixed filaments"), "{issue:?}");
}

#[test]
fn a_mixed_filament_error_takes_precedence_over_the_multi_color_rule() {
    use orca_slicer::print::validate::Target;

    let model = object_filaments(&[20., 20.], &[8, 1]);
    let ordinary = prepared(model.clone(), mixed_imex_config(false)).validate().error.unwrap();
    assert!(ordinary.message.contains("Multi-color"), "{ordinary:?}");
    let mixed = prepared(model, mixed_imex_config(true)).validate().error.unwrap();
    assert!(mixed.message.contains("not supported in IDEX/IQEX parallel modes"), "{mixed:?}");
    assert!(!mixed.message.contains("Multi-color"));
    assert_eq!(mixed.object, Some(Target::Print(0)));
}

#[test]
fn layer_slider_tool_change_counts_as_color_in_imex_parallel_mode() {
    use orca_model::custom_gcode::{Item, Type};

    let config = imex_config(7, "1", "1", &[("imex_parallel_mode", "copy")]);
    let mut print = prepared(cube(), config.clone());
    assert!(print.validate().error.is_none(), "{:?}", print.validate());
    let mut model = print.model.clone();
    model.plates_custom_gcodes.entry(0).or_default().gcodes.push(Item {
        kind: Type::ToolChange,
        print_z: 5.,
        extruder: 5,
        color: String::new(),
        extra: String::new(),
    });
    print.apply(model, config).unwrap();
    assert!(print.validate().error.is_some());
}

#[test]
fn a_filament_routed_to_the_imex_primary_validates() {
    let print = prepared(cube(), imex_config(7, "1", "1", &[("imex_parallel_mode", "copy")]));
    assert!(print.validate().error.is_none(), "{:?}", print.validate());
}

fn cooldowns(gcode: &str) -> Vec<(i32, f32)> {
    use orca_gcode::Axis;

    let mut cooldowns = Vec::new();
    let mut z = 0.;
    GCodeReader::new(&Default::default()).parse_buffer(gcode, |reader, line| {
        z = line.new_value(reader, Axis::Z);
        if line.raw.as_ref().contains(";cooldown") {
            for (temp, heater) in temperature_commands(line.raw.as_ref()) {
                if let (0, Some(head)) = (temp, heater) {
                    cooldowns.push((head, z));
                }
            }
        }
    });
    cooldowns
}

#[test]
fn shared_imex_heater_stays_on_until_all_its_filaments_finish() {
    let config = imex_config(
        7,
        "0",
        "0",
        &[("ooze_prevention", "1"), ("preheat_time", "0"), ("single_extruder_multi_material", "0")],
    );
    let mut model = object_filaments(&[10., 4., 10.], &[1, 2, 5]);
    set_options(&mut model.objects[0].config, &[("layer_height", "0.30")]);
    set_options(&mut model.objects[1].config, &[("layer_height", "0.15")]);
    assert!(!cooldowns(&gcode(model, config)).into_iter().any(|(head, z)| head == 0 && z < 9.));
}

fn cooldown_config(n: usize, temperatures: &str) -> DynamicConfig {
    multifilament_config(
        n,
        &[
            ("single_extruder_multi_material", "0"),
            ("ooze_prevention", "1"),
            ("standby_temperature_delta", "-40"),
            ("nozzle_temperature", temperatures),
        ],
    )
}

#[test]
fn unused_extruder_powers_off_once_after_its_final_layer() {
    let mut model = object_filaments(&[10., 4.], &[1, 2]);
    set_options(&mut model.objects[0].config, &[("layer_height", "0.20")]);
    set_options(&mut model.objects[1].config, &[("layer_height", "0.15")]);
    let off = cooldowns(&gcode(model, cooldown_config(2, "240,240")));
    assert_eq!(off.iter().filter(|(head, _)| *head == 1).count(), 1, "{off:?}");
    assert!(!off.iter().any(|(head, _)| *head == 0), "{off:?}");
}

#[test]
fn remaining_extruders_stay_on_in_a_non_imex_three_tool_print() {
    let model = object_filaments(&[4., 10., 10.], &[1, 2, 3]);
    let off = cooldowns(&gcode(model, cooldown_config(3, "240,240,240")));
    assert!(!off.iter().any(|&(head, z)| (head == 1 || head == 2) && z < 9.), "{off:?}");
}

fn variant_config(volume: &str, filament: &str, variants: &str, options: &[(&str, &str)]) -> DynamicConfig {
    multifilament_config(
        2,
        &[
            BARE,
            &feature_filaments(filament, filament),
            &[
                ("extruder_variant_list", variants),
                ("filament_extruder_variant", "Direct Drive Standard;Direct Drive High Flow;Direct Drive Standard"),
                ("filament_self_index", "1,1,2"),
                ("nozzle_volume_type", volume),
                ("enable_prime_tower", "0"),
            ],
            options,
        ]
        .concat(),
    )
}

#[test]
fn each_filament_uses_its_own_variant_temperature() {
    for (variants, volume, first_temperature) in [
        ("Direct Drive Standard", "Standard", 211),
        ("Direct Drive High Flow", "High Flow", 239),
        ("Direct Drive Standard,Direct Drive High Flow", "High Flow", 239),
    ] {
        for (filament, expected) in [("1", first_temperature), ("2", 223)] {
            let config = variant_config(
                volume,
                filament,
                variants,
                &[
                    ("nozzle_temperature", "211,239,223"),
                    ("nozzle_temperature_initial_layer", "211,239,223"),
                    ("machine_start_gcode", "; start temperature {nozzle_temperature_initial_layer[initial_extruder]}"),
                ],
            );
            let result = gcode(cube(), config);
            let temperatures: BTreeSet<_> =
                temperature_commands(&result).map(|(temp, _)| temp).filter(|&temp| temp > 0).collect();
            assert_eq!(temperatures, BTreeSet::from([expected]), "{variants}, filament {filament}");
            assert!(result.contains(&format!("; start temperature {expected}\n")));
            assert!(result.contains(&format!("; nozzle_temperature = {first_temperature},223\n")));
        }
    }
}

fn constant_pa(value: &str) -> String {
    format!("{value},1,1000\n{value},500,1000\n{value},1,100000\n{value},500,100000")
}

fn pa_values(gcode: &str) -> BTreeSet<&str> {
    gcode.lines().filter_map(pa_value).collect()
}

fn pa_value(line: &str) -> Option<&str> {
    let value = line.strip_prefix("SET_PRESSURE_ADVANCE ADVANCE=")?;
    Some(value.split(" ;").next().unwrap())
}

#[test]
fn each_filament_uses_its_own_variant_pressure_advance() {
    for (volume, filament, fixed, predicted) in [
        ("Standard", "1", "0.021", "0.012"),
        ("High Flow", "1", "0.037", "0.034"),
        ("High Flow", "2", "0.043", "0.056"),
    ] {
        for adaptive in [false, true] {
            let mut config = variant_config(
                volume,
                filament,
                "Direct Drive Standard,Direct Drive High Flow",
                &[
                    ("gcode_flavor", "klipper"),
                    ("enable_pressure_advance", "1,1,1"),
                    ("pressure_advance", "0.021,0.037,0.043"),
                    ("adaptive_pressure_advance", if adaptive { "1,1,1" } else { "0,0,0" }),
                    ("machine_start_gcode", "; start pressure advance {pressure_advance[initial_extruder]}"),
                ],
            );
            config.insert(
                "adaptive_pressure_advance_model",
                Value::Strings(["0.012", "0.034", "0.056"].map(constant_pa).to_vec()),
            );
            let result = gcode(cube(), config);
            assert_eq!(
                pa_values(&result),
                if adaptive { BTreeSet::from([fixed, predicted]) } else { BTreeSet::from([fixed]) }
            );
            assert!(result.contains(&format!("; start pressure advance {fixed}\n")));
        }
    }
}

fn two_extruder_pa_config(map: &str, adaptive: &str, wall: &str, fill: &str) -> DynamicConfig {
    let mut config = multifilament_config(
        2,
        &[
            BARE,
            &feature_filaments(wall, fill),
            &[
                ("gcode_flavor", "klipper"),
                ("single_extruder_multi_material", "0"),
                ("nozzle_diameter", "0.4,0.4"),
                ("extruder_printable_height", "0,0"),
                ("printer_extruder_id", "1,2"),
                ("printer_extruder_variant", "Direct Drive Standard;Direct Drive High Flow"),
                ("extruder_variant_list", "Direct Drive Standard;Direct Drive High Flow"),
                ("filament_map", map),
                ("filament_map_mode", "Manual"),
                ("nozzle_volume_type", "Standard,High Flow"),
                ("extruder_type", "Direct Drive,Direct Drive"),
                (
                    "filament_extruder_variant",
                    "Direct Drive Standard;Direct Drive High Flow;Direct Drive Standard;Direct Drive High Flow",
                ),
                ("filament_self_index", "1,1,2,2"),
                ("enable_pressure_advance", "1,1,1,1"),
                ("pressure_advance", "0.021,0.037,0.043,0.049"),
                ("adaptive_pressure_advance", adaptive),
                ("enable_prime_tower", "0"),
                ("machine_start_gcode", "; start pressure advance {pressure_advance[initial_extruder]}"),
            ],
        ]
        .concat(),
    );
    config.insert(
        "adaptive_pressure_advance_model",
        Value::Strings(["0.012", "0.034", "0.056", "0.078"].map(constant_pa).to_vec()),
    );
    size_flush_to_nozzles(&mut config, 2, 2);
    config
}

#[test]
fn each_filament_uses_variant_pressure_advance_on_two_extruders() {
    for (filament, map, fixed, predicted) in [
        ("1", "1,2", "0.021", "0.012"),
        ("1", "2,1", "0.037", "0.034"),
        ("2", "2,1", "0.043", "0.056"),
        ("2", "1,2", "0.049", "0.078"),
    ] {
        for adaptive in [false, true] {
            let config = two_extruder_pa_config(map, if adaptive { "1,1,1,1" } else { "0,0,0,0" }, filament, filament);
            let result = gcode(cube(), config);
            assert_eq!(
                pa_values(&result),
                if adaptive { BTreeSet::from([fixed, predicted]) } else { BTreeSet::from([fixed]) }
            );
            assert!(result.contains(&format!("; start pressure advance {fixed}\n")));
        }
    }
}

#[test]
fn hotend_placeholders_use_physical_indices_only_for_non_bambu_printers() {
    for (bambu, start, changes) in [
        (
            true,
            "; hotend start filament 0: -1 -1 -1",
            &["; hotend change filament 0: -1 -1", "; hotend change filament 1: -1 -1"][..],
        ),
        (
            false,
            "; hotend start filament 0: 1 1 1",
            &[
                "; hotend change filament -1: -1 1",
                "; hotend change filament 0: 1 0",
                "; hotend change filament 1: 0 1",
            ][..],
        ),
    ] {
        let mut config = two_extruder_pa_config("2,1", "0,0,0,0", "1", "2");
        set_options(
            &mut config,
            &[
                (
                    "machine_start_gcode",
                    "; hotend start filament [initial_no_support_extruder]: [initial_no_support_hotend] [current_hotend] {first_non_support_hotend[0]}",
                ),
                (
                    "change_filament_gcode",
                    "; hotend change filament [current_filament_id]: [current_hotend] [next_hotend]",
                ),
                ("gcode_comments", "1"),
            ],
        );
        let mut print = apply(arranged(cube(), &config), config, bambu);
        let result = process_and_export(&mut print).gcode;
        assert_eq!(result.lines().filter(|line| line.starts_with("; hotend start ")).collect::<Vec<_>>(), [start]);
        assert_eq!(
            result.lines().filter(|line| line.starts_with("; hotend change ")).collect::<BTreeSet<_>>(),
            changes.iter().copied().collect()
        );
    }
}

#[test]
fn adaptive_pressure_advance_leaves_the_other_extruder_alone() {
    for (adaptive, predicted) in [("1,0,0,0", "0.012"), ("0,0,0,1", "0.078")] {
        let result = gcode(cube(), two_extruder_pa_config("1,2", adaptive, "1", "2"));
        assert_eq!(pa_values(&result), BTreeSet::from(["0.021", "0.049", predicted]));
    }
}

#[test]
fn non_adaptive_layers_do_not_change_the_next_extruders_predictions() {
    let sequence = |adaptive| {
        let mut config = two_extruder_pa_config("1,2", adaptive, "1", "1");
        set_options(
            &mut config,
            &[
                ("print_sequence", "by object"),
                ("filament_max_volumetric_speed", "100"),
                ("slow_down_for_layer_cooling", "0"),
                ("travel_speed", "120,40"),
                ("retraction_speed", "30,40"),
                ("deretraction_speed", "30,40"),
                ("initial_layer_speed", "30,40"),
                ("initial_layer_infill_speed", "60,40"),
            ],
        );
        config.insert(
            "adaptive_pressure_advance_model",
            Value::Strings(vec![
                constant_pa("0.021"),
                constant_pa("0.034"),
                constant_pa("0.056"),
                "0.01,1,1000\n0.09,40,1000\n0.01,1,100000\n0.09,40,100000".into(),
            ]),
        );
        let mut model = cube();
        set_options(&mut add_cube(&mut model, "object.stl", 0.).config, &feature_filaments("2", "2"));
        let result = gcode(model, config);
        let mut current = 0;
        let mut values = Vec::new();
        for line in result.lines() {
            if let Some(id) = tool(line.split_whitespace().next().unwrap_or_default()) {
                current = id;
            } else if current == 1
                && let Some(value) = pa_value(line)
                && values.last().is_none_or(|last| last != value)
            {
                values.push(value.to_owned());
            }
        }
        values
    };
    let expected = sequence("1,0,0,1");
    assert!(expected.len() > 2, "{expected:?}");
    assert_eq!(sequence("0,0,0,1"), expected);
}

#[test]
fn adaptive_pressure_advance_on_unused_variants_leaves_gcode_unchanged() {
    let masked = |adaptive| {
        let result = gcode(cube(), two_extruder_pa_config("1,2", adaptive, "1", "2"));
        body(&result)
            .lines()
            .map(|line| {
                let Some((before, after)) = line.split_once(" id:") else { return line.to_owned() };
                let digits = after.bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 { line.to_owned() } else { format!("{before}{}", &after[digits..]) }
            })
            .collect::<Vec<_>>()
    };
    let expected = masked("0,0,0,0");
    assert!(expected.iter().any(|line| pa_value(line).is_some()));
    for adaptive in ["0,1,0,0", "0,0,1,0"] {
        let actual = masked(adaptive);
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(&expected) {
            assert_eq!(actual, expected, "adaptive {adaptive}");
        }
    }
}

#[test]
fn cooling_and_temperature_range_use_the_filament_variant() {
    let speeds = |gcode: &str, command: &str| {
        gcode
            .lines()
            .filter_map(|line| line.strip_prefix(command)?.split([' ', ';']).next()?.parse::<f64>().ok())
            .filter(|&speed| speed > 0.)
            .map(|speed| (speed * 100. / 255.).round() as i32)
            .collect::<BTreeSet<_>>()
    };
    for (volume, filament, min, max, aux, high) in
        [("Standard", "1", 15, 25, 10, 240), ("High Flow", "1", 35, 45, 20, 260), ("High Flow", "2", 55, 65, 40, 280)]
    {
        for fast in [false, true] {
            let times = if fast { "1000,1000" } else { "0,0" };
            let config = variant_config(
                volume,
                filament,
                "Direct Drive Standard,Direct Drive High Flow",
                &[
                    ("fan_min_speed", "15,35,55"),
                    ("fan_max_speed", "25,45,65"),
                    ("additional_cooling_fan_speed", "10,20,40"),
                    ("nozzle_temperature_range_high", "240,260,280"),
                    ("auxiliary_fan", "1"),
                    ("reduce_fan_stop_start_freq", "1,1"),
                    ("slow_down_layer_time", times),
                    ("fan_cooling_layer_time", times),
                    ("slow_down_for_layer_cooling", "0,0"),
                    ("enable_overhang_bridge_fan", "0,0"),
                    ("machine_start_gcode", "; start range high {nozzle_temperature_range_high[initial_extruder]}"),
                ],
            );
            let result = gcode(cube(), config);
            assert_eq!(speeds(&result, "M106 S"), BTreeSet::from([if fast { max } else { min }]));
            assert_eq!(speeds(&result, "M106 P2 S"), BTreeSet::from([aux]));
            assert!(result.contains(&format!("; start range high {high}\n")));
        }
    }
}

#[test]
fn painted_filaments_slice_with_a_short_display_palette() {
    let config = multifilament_config(2, &[("filament_colour", "#FF0000"), ("enable_prime_tower", "0")]);
    let mut model = mesh_model(its_make_cube(10., 10., 10.), [0.; 3]);
    for facet in [4, 5] {
        assert!(model.objects[0].volumes[0].mmu_segmentation_facets.set_triangle_from_string(facet, "8"));
    }
    let mut print = prepared(model, config);
    let object = &mut print.objects[0];
    object.slice(&print.settings).unwrap();
    assert!(!object.layers.is_empty());
    let mut second_filament_present = false;
    for layer in &*object.layers {
        assert_eq!(layer.regions.len(), 2);
        second_filament_present |= layer
            .regions
            .iter()
            .zip(&object.regions.all)
            .any(|(layer, region)| region.config.outer_wall_filament_id == 2 && !layer.slices.surfaces.is_empty());
    }
    assert!(second_filament_present);
}

#[test]
fn prime_tower_tracks_object_filament_switches_within_one_apply() {
    let config = multifilament_config(
        2,
        &[("enable_prime_tower", "1"), ("independent_support_layer_height", "1"), ("gcode_comments", "1")],
    );
    let mut model = arranged(object_filaments(&[20., 20.], &[1, 1]), &config);
    let mut print = apply(model.clone(), config.clone(), false);
    assert!(!print.settings.config.enable_prime_tower);
    for (filament, tower) in [(2, true), (1, false)] {
        model.objects[1].config.insert("extruder", Value::Int(filament));
        print.apply(model.clone(), config.clone()).unwrap();
        assert_eq!(print.settings.config.enable_prime_tower, tower);
        assert_eq!(print.settings.config.independent_support_layer_height, !tower);
        let before = print.settings.full_config.clone();
        print.apply(model.clone(), config.clone()).unwrap();
        assert_eq!(print.settings.full_config.diff(&before), Vec::<String>::new());
    }
}

fn type2_temperature_config(priming: bool, wait: bool, options: &[(&str, &str)]) -> DynamicConfig {
    let mut config = multifilament_config(
        2,
        &[
            &[
                ("nozzle_diameter", "0.4,0.4"),
                ("printer_extruder_id", "1,2"),
                ("printer_extruder_variant", "Direct Drive Standard,Direct Drive Standard"),
                ("extruder_printable_height", "0,0"),
                ("single_extruder_multi_material", "0"),
                ("single_extruder_multi_material_priming", if priming { "1" } else { "0" }),
                ("enable_prime_tower", "1"),
                ("prime_tower_width", "35"),
                ("wipe_tower_x", "50"),
                ("wipe_tower_y", "50"),
                ("wipe_tower_type", "type2"),
                ("preheat_time", "0"),
                ("wait_for_temp_on_wipe_tower", if wait { "1" } else { "0" }),
            ],
            options,
        ]
        .concat(),
    );
    size_flush_to_nozzles(&mut config, 2, 2);
    config
}

const TOWER_WAIT: &str = "_WAIT_FOR_TEMP_ON_WIPE_TOWER";

#[test]
fn toolchange_temperature_wait_moves_to_the_tower_when_enabled() {
    use orca_gcode::{Axis, GCodeLine};

    for wait in [false, true] {
        let config =
            type2_temperature_config(false, wait, &[("ooze_prevention", "1"), ("standby_temperature_delta", "-40")]);
        let result = gcode(object_filaments(&[20., 20.], &[1, 2]), config);
        let mut checked = 0;
        for block in result.split("; CP TOOLCHANGE START").skip(1) {
            let lines: Vec<_> =
                block.split_once("; CP TOOLCHANGE END").unwrap().0.lines().map(GCodeLine::parse).collect();
            let Some((at, head)) =
                lines.iter().enumerate().find_map(|(i, line)| tool(line.cmd()).map(|head| (i, head)))
            else {
                continue;
            };
            checked += 1;
            let is_m104 = |line: &GCodeLine<'_>| line.cmd() == "M104" && line.has_value('T') == Some(head as f32);
            let is_extrusion = |line: &GCodeLine<'_>| {
                line.cmd() == "G1"
                    && (line.has(Axis::X) || line.has(Axis::Y))
                    && line.has(Axis::E)
                    && line.value(Axis::E) >= 0.
            };
            let tail = &lines[at + 1..];
            let tagged = tail.iter().position(|line| line.cmd() == "M109" && line.comment().contains(TOWER_WAIT));
            let untagged = tail.iter().position(|line| line.cmd() == "M109" && !line.comment().contains(TOWER_WAIT));
            let first_extrusion = tail.iter().position(is_extrusion);
            if wait {
                let tagged = tagged.expect("wait at tower");
                assert!(untagged.is_none());
                assert!(lines[..at].iter().any(is_m104));
                assert!(!tail.iter().any(is_m104));
                assert!(tagged < first_extrusion.unwrap());
                let stop =
                    tail[..tagged].iter().rfind(|line| line.cmd() == "G1" && line.has(Axis::X)).unwrap().value(Axis::X);
                let xs: Vec<_> = tail[tagged..]
                    .iter()
                    .filter(|line| is_extrusion(line) && line.has(Axis::X))
                    .map(|line| line.value(Axis::X))
                    .collect();
                assert!(!xs.is_empty());
                assert!(xs.iter().all(|&x| stop < x - 0.5) || xs.iter().all(|&x| stop > x + 0.5), "park X {stop}");
            } else {
                let untagged = untagged.expect("wait after tool selection");
                assert!(tagged.is_none());
                assert!(!lines[..at].iter().any(is_m104));
                assert!(first_extrusion.is_none_or(|first| untagged < first));
            }
        }
        assert!(checked > 0);
        if !wait {
            assert!(!result.contains(TOWER_WAIT));
        }
    }
}

#[test]
fn wipe_tower_priming_preheats_to_first_layer_temperature() {
    let config = type2_temperature_config(
        true,
        true,
        &[("nozzle_temperature_initial_layer", "215,215"), ("nozzle_temperature", "240,240")],
    );
    let result = gcode(object_filaments(&[20., 20.], &[1, 2]), config);
    let (_, priming) = result.split_once("; CP PRIMING START").unwrap();
    let (priming, _) = priming.split_once("; CP PRIMING END").unwrap();
    let mut last = None;
    let mut checked = 0;
    for line in priming.lines() {
        let temp = temperature_commands(line).next().map(|(temp, _)| temp);
        if line.contains(TOWER_WAIT) {
            assert_eq!(temp, Some(215));
            assert_eq!(last, Some(215));
            checked += 1;
        }
        if temp.is_some() {
            last = temp;
        }
    }
    assert!(checked > 0);
}

#[test]
fn moving_the_tower_regenerates_its_temperature_wait_park() {
    use orca_gcode::{Axis, GCodeLine};

    let mut config = multifilament_config(
        2,
        &[
            ("single_extruder_multi_material", "0"),
            ("enable_prime_tower", "1"),
            ("prime_tower_width", "35"),
            ("wipe_tower_wall_type", "rectangle"),
            ("prime_tower_brim_width", "0"),
            ("printable_area", "0x0,200x0,200x200,0x200"),
            ("wipe_tower_x", "0"),
            ("wipe_tower_y", "50"),
            ("ooze_prevention", "1"),
            ("standby_temperature_delta", "-40"),
            ("wait_for_temp_on_wipe_tower", "1"),
            ("gcode_comments", "1"),
        ],
    );
    let model = arranged(object_filaments(&[20., 20.], &[1, 2]), &config);
    let mut print = apply(model.clone(), config.clone(), false);
    let positions = |text: &str| {
        let mut park = None;
        let mut positions = Vec::new();
        for line in text.lines().map(GCodeLine::parse) {
            if line.cmd() == "G1" && line.has(Axis::X) {
                park = Some(line.value(Axis::X));
            }
            if line.comment().contains(TOWER_WAIT) {
                positions.push(park.unwrap());
            }
        }
        assert!(!positions.is_empty());
        for x in &positions {
            assert!((-0.05..=200.05).contains(x), "park X {x}");
        }
        positions
    };
    let at_edge = positions(&process_and_export(&mut print).gcode);
    set_options(&mut config, &[("wipe_tower_x", "164")]);
    print.apply(model, config).unwrap();
    let moved = positions(&process_and_export(&mut print).gcode);
    assert_ne!(at_edge, moved);
}

#[test]
fn nozzle_change_ramming_is_symmetric_for_identical_filaments() {
    let mut config = map_config("1,2", "0");
    set_options(
        &mut config,
        &[
            ("filament_change_length", "10"),
            ("filament_change_length_nc", "10"),
            ("sparse_infill_filament_id", "0"),
            ("extruder_offset", "0x0,0x0"),
            ("enable_prime_tower", "1"),
            ("prime_tower_width", "35"),
            ("wipe_tower_x", "50"),
            ("wipe_tower_y", "50"),
            ("layer_height", "0.3"),
            ("wipe_tower_type", "type1"),
            ("gcode_comments", "1"),
        ],
    );
    let mut model = Model::default();
    for (x, id) in [(80., 1), (110., 2)] {
        super::add_box(&mut model, "object.stl", [x, 80., 0.], 20.).config.insert("extruder", Value::Int(id));
    }
    let result = process_and_export(&mut apply(model, config, false)).gcode;
    assert!(result.contains("; WIPE_TOWER_START"));
    let mut lengths = std::collections::BTreeMap::<_, Vec<f64>>::new();
    for block in result.split("NOZZLE_CHANGE_START ").skip(1) {
        let (tag, rest) = block.split_once('\n').unwrap();
        let (moves, _) = rest.split_once("NOZZLE_CHANGE_END").unwrap();
        let length = moves
            .lines()
            .map(orca_gcode::GCodeLine::parse)
            .filter(|line| line.cmd() == "G1")
            .map(|line| line.precise_value(orca_gcode::Axis::E))
            .filter(|&e| e > 0.)
            .sum();
        lengths.entry(tag).or_default().push(length);
    }
    assert_eq!(lengths.len(), 2);
    let medians: Vec<_> = lengths
        .values_mut()
        .map(|values| {
            values.sort_by(f64::total_cmp);
            values[values.len() / 2]
        })
        .collect();
    assert!(medians.iter().all(|&median| median > 0.));
    assert!((medians[0] - medians[1]).abs() <= 0.01 * medians[0].abs().max(medians[1].abs()), "{medians:?}");
}

#[test]
fn each_filaments_walls_keep_their_own_volumetric_speed_limit() {
    use orca_gcode::Axis;

    let mut config = multifilament_config(
        2,
        &[
            BARE,
            &[
                ("filament_max_volumetric_speed", "20,2"),
                ("filament_self_index", "1,2"),
                ("filament_extruder_variant", "Direct Drive Standard"),
                ("layer_height", "0.2"),
                ("wall_loops", "2"),
                ("outer_wall_line_width", "0.42"),
                ("inner_wall_line_width", "0.42"),
                ("inner_wall_speed", "200"),
                ("outer_wall_speed", "200"),
                ("enable_overhang_speed", "0"),
                ("slow_down_for_layer_cooling", "0"),
                ("slow_down_layers", "0"),
                ("machine_start_gcode", "; filament 2 cap {filament_max_volumetric_speed[1]}"),
            ],
        ]
        .concat(),
    );
    config.ensure_filament_variant_columns(2);
    let mut print = prepared(object_filaments(&[4., 4.], &[1, 2]), config);
    let result = process_and_export(&mut print).gcode;
    let mut peaks = [0_f64; 2];
    let mut filament = 0;
    let mut wall = false;
    GCodeReader::new(&print.settings.config).parse_buffer(&result, |reader, line| {
        if let Some(id @ 0..=1) = tool(line.cmd()) {
            filament = id as usize;
            wall = false;
            return;
        }
        let comment = line.comment();
        if comment.contains("LAYER_CHANGE") || comment.contains("CHANGE_LAYER") {
            wall = false;
        }
        if comment.contains("FEATURE:") || comment.contains("TYPE:") {
            wall = comment.contains("Outer wall") || comment.contains("Inner wall");
        }
        let xy = line.dist_xy(reader) as f64;
        let e = line.dist(reader, Axis::E) as f64;
        if wall && line.cmd() == "G1" && e > 0. && xy >= 1. {
            let diameter = print.settings.config.filament_diameter[filament];
            let area = std::f64::consts::PI * diameter.powi(2) / 4.;
            peaks[filament] = peaks[filament].max(e * area / xy * line.new_value(reader, Axis::F) as f64 / 60.);
        }
    });
    assert!((peaks[1] - 2.).abs() <= 0.01 * peaks[1].abs().max(2.), "{peaks:?}");
    assert!(peaks[0] > 10., "{peaks:?}");
    let (_, cap) = result.split_once("; filament 2 cap ").unwrap();
    let cap: f64 = cap.lines().next().unwrap().parse().unwrap();
    assert!((cap - 2.).abs() <= 0.01 * cap.abs().max(2.));
}

#[test]
fn disabled_tower_wait_keeps_the_upstream_temperature_trace() {
    use orca_gcode::processor::GCodeProcessor;

    let config = type2_temperature_config(
        true,
        false,
        &[
            ("ooze_prevention", "1"),
            ("standby_temperature_delta", "-40"),
            ("preheat_time", "30"),
            ("preheat_steps", "1"),
            ("nozzle_temperature_initial_layer", "215,215"),
            ("nozzle_temperature", "240,240"),
        ],
    );
    let mut print = prepared(object_filaments(&[5., 5.], &[1, 2]), config);
    let result = process_and_export(&mut print).gcode;
    assert!(!result.contains(TOWER_WAIT));
    let lines: Vec<_> = result.lines().map(str::trim).collect();
    let mut processor = GCodeProcessor::with_printer(print.settings.config.clone(), false);
    processor.process_buffer(&result);
    let mut elapsed = vec![0.; lines.len() + 1];
    let mut next = 0;
    let mut time = 0.;
    for mv in processor.finalize().moves {
        let id = (mv.gcode_id as usize).min(lines.len());
        while next <= id {
            elapsed[next] = time;
            next += 1;
        }
        time += f64::from(mv.time[0]);
    }
    elapsed[next..].fill(time);

    let selected = |line: &str| tool(line.split_whitespace().next().unwrap_or_default());
    let markers = ["; CP TOOLCHANGE START", "; CP TOOLCHANGE END", "; CP PRIMING START", "; CP PRIMING END"];
    let mut active = None;
    let mut in_block = false;
    let mut actual = Vec::new();
    for (i, &line) in lines.iter().enumerate() {
        if let Some(marker) = markers.iter().find(|&&marker| line.contains(marker)) {
            in_block = marker.ends_with("START");
            actual.push((marker.to_string(), None));
        } else if let Some(head) = selected(line) {
            active = Some(head);
            actual.push((line.to_owned(), None));
        } else if line.starts_with("M104") || line.starts_with("M109") {
            let lead = temperature_commands(line).next().and_then(|(_, head)| {
                if in_block || !line.starts_with("M104") || active.is_none() || head.is_none() || head == active {
                    return None;
                }
                let tn = lines[i + 1..].iter().position(|line| selected(line).is_some())? + i + 1;
                Some(((elapsed[tn + 1] - elapsed[i + 1]) * 10.).round() / 10.)
            });
            actual.push((line.to_owned(), lead));
        }
    }
    assert!(actual.len() > 1);
    let golden = include_str!("fixtures/wipe_tower_temperature_trace_main.txt");
    let expected: Vec<_> = golden.lines().filter(|line| !line.is_empty() && !line.starts_with('#')).collect();
    let time_field = |line: &str| {
        let (prefix, tail) = line.split_once("time: ")?;
        let digits = tail.bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
        let seconds = tail[..digits].parse::<f64>().ok()?;
        Some((format!("{prefix}time: <n>{}", &tail[digits..]), seconds))
    };
    for (i, ((actual, lead), expected)) in actual.iter().zip(&expected).enumerate() {
        let (expected, expected_lead) = expected
            .split_once("\tlead ")
            .map_or((*expected, None), |(cmd, secs)| (cmd, Some(secs.trim_end_matches('s').parse::<f64>().unwrap())));
        match (time_field(actual), time_field(expected)) {
            (Some((actual_text, seconds)), Some((expected_text, _))) => {
                assert_eq!(actual_text, expected_text, "entry {i}");
                if let Some(lead) = lead {
                    assert!((seconds - lead).abs() <= 0.55, "entry {i}, time {seconds}, lead {lead}");
                }
            }
            _ => assert_eq!(actual, expected, "entry {i}"),
        }
        match (*lead, expected_lead) {
            (Some(actual), Some(expected)) => {
                assert!((actual - expected).abs() <= 1.5, "entry {i}, lead {actual} vs {expected}")
            }
            pair => assert_eq!(pair.0, pair.1, "entry {i}"),
        }
    }
    assert_eq!(actual.len(), expected.len());
}
