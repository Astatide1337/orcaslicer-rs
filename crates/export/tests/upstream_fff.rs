//! Scenarios from OrcaSlicer v2.5.5, tests/fff_print/test_print.cpp.

use orca_arrange::{ArrangeParams, Bed, arrange_objects};
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, option::Value};
use orca_export::{Export, export, output_filename, plate};
use orca_gcode::processor::time_dhms;
use orca_gcode::{Axis, GCodeReader};
use orca_geometry::{Point, Scale};
use orca_mesh::its_make_cube;
use orca_model::{Model, ModelObject, ModelVolumeType, PrintVolumeState};
use orca_slicer::print::{Print, Result, validate::Kind};

fn set_options(config: &mut DynamicConfig, options: &[(&str, &str)]) {
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    for &(key, value) in options {
        config.set_deserialize(key, value, &mut context).unwrap();
    }
    assert!(context.unrecognized_keys.is_empty(), "{context:?}");
}

fn settings(options: &[(&str, &str)]) -> DynamicConfig {
    let mut config = DynamicConfig::full_print_config();
    set_options(&mut config, options);
    config
}

fn add_cube<'a>(model: &'a mut Model, name: &str, x: f64) -> &'a mut ModelObject {
    add_box(model, name, [x, 0., 0.], 20.)
}

fn add_box<'a>(model: &'a mut Model, name: &str, offset: [f64; 3], height: f64) -> &'a mut ModelObject {
    let object = model.add_object();
    object.name = name.into();
    object.add_volume(its_make_cube(20., 20., height), ModelVolumeType::ModelPart);
    object.add_instance(Default::default()).transform.set_offset(offset);
    object.ensure_on_bed(false);
    object
}

fn cube() -> Model {
    let mut model = Model::default();
    add_cube(&mut model, "object.stl", 0.);
    model
}

fn apply(model: Model, config: DynamicConfig, bambu: bool) -> Print {
    let mut print = Print::default();
    print.settings.is_bbl_printer = bambu;
    print.apply(model, config).unwrap();
    print
}

// C++ init_print arranges on an infinite bed centered on the origin.
fn arranged(mut model: Model, config: &DynamicConfig) -> Model {
    let params =
        ArrangeParams { min_obj_distance: Scale::Standard.scaled(config.min_object_distance()), ..Default::default() };
    arrange_objects(&mut model, &Bed::Infinite(Point::default()), &params, |_| {}).unwrap();
    model
}

fn slice(options: &[(&str, &str)], bambu: bool) -> Export {
    slice_model(cube(), options, bambu).unwrap()
}

fn slice_model(model: Model, options: &[(&str, &str)], bambu: bool) -> Result<Export> {
    let mut config = settings(options);
    config.insert("gcode_comments", Value::Bool(true));
    let mut print = apply(arranged(model, &config), config, bambu);
    // The upstream helper calls validate() and discards diagnostics before process().
    // The full default config uses relative E without G92 E0 in its layer template.
    let plate = plate::process_valid(&mut print, 0)?;
    export(&print, &plate, 0)
}

#[test]
fn timelapse_is_emitted_once_per_layer() {
    for (structure, bambu) in [
        ("undefine", false),
        ("corexy", false),
        ("i3", false),
        ("hbot", false),
        ("delta", false),
        ("corexy", true),
        ("i3", true),
    ] {
        let gcode = slice(
            &[
                ("initial_layer_print_height", "0.2"),
                ("layer_change_gcode", ";TEST_LAYER_CHANGE"),
                ("layer_height", "0.2"),
                ("printer_structure", structure),
                ("spiral_mode", "0"),
                ("time_lapse_gcode", "TIMELAPSE_TAKE_FRAME"),
            ],
            bambu,
        )
        .gcode;
        let layers = gcode.matches("\n;TEST_LAYER_CHANGE\n").count();
        assert!(layers > 0, "{structure}, Bambu={bambu}");
        assert_eq!(gcode.matches("\nTIMELAPSE_TAKE_FRAME\n").count(), layers, "{structure}, Bambu={bambu}");
    }
}

#[test]
fn increasing_top_shell_layers_preserves_solid_bottom() {
    let mut config = settings(&[
        ("top_shell_layers", "2"),
        ("bottom_shell_layers", "1"),
        ("layer_height", "0.25"),
        ("initial_layer_print_height", "0.25"),
    ]);
    let model = arranged(cube(), &config);
    let mut print = apply(model.clone(), config.clone(), false);
    let assert_solid = |print: &Print, layers: &[usize]| {
        for &index in layers {
            let layer = &print.objects[0].layers[index];
            let mut surfaces = layer.regions.iter().flat_map(|region| &region.fill_surfaces.surfaces).peekable();
            assert!(surfaces.peek().is_some(), "layer {index}");
            assert!(surfaces.all(|surface| surface.surface_type.is_solid()), "layer {index}");
        }
    };
    plate::process_valid(&mut print, 0).unwrap();
    assert_solid(&print, &[0, 79, 78]);
    config.insert("top_shell_layers", Value::Int(3));
    print.apply(model, config).unwrap();
    plate::process_valid(&mut print, 0).unwrap();
    assert_solid(&print, &[0, 79, 78, 77]);
}

const COLLIDING_VOLUME: &str = "0..256;-100x-100,300x-100,300x300,-100x300";

fn exclusion_config(mode: &str, volumes: [&str; 2], map: Vec<i32>) -> DynamicConfig {
    let mut config = settings(&[("layer_change_gcode", "G92 E0\n")]);
    config.set_num_extruders(2).unwrap();
    set_options(
        &mut config,
        &[
            ("nozzle_diameter", "0.4,0.4"),
            ("extruder_offset", "0x0,20x0"),
            ("extruder_printable_height", "256,256"),
            ("bed_exclude_volume_mode", mode),
            ("filament_map_mode", "Manual"),
        ],
    );
    config.insert("extruder_bed_exclude_volumes", Value::Strings(volumes.map(str::to_owned).into()));
    config.insert("filament_map", Value::Ints(map));
    config
}

#[test]
fn individual_exclusion_volumes_follow_the_physical_extruder() {
    for (volumes, mapped, rejected) in
        [([COLLIDING_VOLUME, ""], 1, true), ([COLLIDING_VOLUME, ""], 2, false), (["", COLLIDING_VOLUME], 1, false)]
    {
        let print = apply(cube(), exclusion_config("per_extruder", volumes, vec![mapped]), false);
        let validation = print.validate();
        if rejected {
            assert!(validation.error.unwrap().message.contains("extruder 1"));
        } else {
            assert!(validation.error.is_none(), "{validation:?}");
        }
    }
}

#[test]
fn shared_exclusions_respect_object_height() {
    for (interval, mapped, rejected) in [("0..30", 2, true), ("30..50", 1, false)] {
        let mut config = exclusion_config("shared", ["", ""], vec![mapped]);
        config.insert("bed_exclude_volumes", Value::String(format!("{interval};-100x-100,300x-100,300x300,-100x300")));
        let validation = apply(cube(), config, false).validate();
        if rejected {
            assert!(validation.error.unwrap().message.contains("extruder 2"));
        } else {
            assert!(validation.error.is_none(), "{validation:?}");
        }
    }
}

#[test]
fn legacy_exclusions_still_validate_object_placement() {
    let mut config = exclusion_config("shared", ["", ""], vec![1]);
    config.insert("bed_exclude_area", Value::Points(vec![[-100., -100.], [300., -100.], [300., 300.], [-100., 300.]]));
    let error = apply(cube(), config, false).validate().error.unwrap();
    assert!(!error.message.is_empty());
}

#[test]
fn exclusion_validation_checks_each_nozzle_used_by_a_multimaterial_object() {
    let mut model = cube();
    let object = &mut model.objects[0];
    object.volumes[0].config.insert("extruder", Value::Int(1));
    let second = object.add_volume(its_make_cube(20., 20., 20.), ModelVolumeType::ModelPart);
    second.config.insert("extruder", Value::Int(2));
    let config = exclusion_config("per_extruder", ["", COLLIDING_VOLUME], vec![1, 2]);
    let error = apply(model, config, false).validate().error.unwrap();
    assert!(error.message.contains("extruder 2"), "{error:?}");
}

#[test]
fn unfinished_numeric_filename_statistics_fail() {
    let print = apply(cube(), settings(&[("filename_format", "{int(total_weight*10) / 10.0}")]), false);
    assert!(output_filename(&print).is_err());
}

#[test]
fn filename_uses_first_printable_object_name() {
    for (names, outside, format, expected) in [
        (&["WidgetPart"][..], false, "{first_object_name}", "WidgetPart.gcode"),
        (&["FirstPart", "SecondPart"][..], false, "{first_object_name}", "FirstPart.gcode"),
        (&["OtherPlatePart", "OnPlatePart"][..], true, "{first_object_name}", "OnPlatePart.gcode"),
        (&[""][..], false, "part_{first_object_name}", "part_.gcode"),
    ] {
        let mut model = Model::default();
        for name in names {
            add_cube(&mut model, name, 0.);
        }
        if outside {
            model.objects[0].instances[0].print_volume_state = PrintVolumeState::FullyOutside;
        }
        let print = apply(model, settings(&[("filename_format", format)]), false);
        assert_eq!(output_filename(&print).unwrap(), expected);
    }
}

fn validate(options: &[(&str, &str)], bambu: bool, count: usize) -> orca_slicer::print::validate::Validation {
    let mut model = Model::default();
    for _ in 0..count {
        add_cube(&mut model, "", 0.);
    }
    let mut config = settings(options);
    config.insert("layer_change_gcode", Value::String("G92 E0\n".into()));
    apply(model, config, bambu).validate()
}

const ACCELERATION: [(&str, &str); 2] =
    [("machine_max_acceleration_extruding", "100"), ("default_acceleration", "100000")];

#[test]
fn independent_validation_warnings_stack() {
    let validation = validate(
        &[ACCELERATION[0], ACCELERATION[1], ("precise_outer_wall", "1"), ("wall_sequence", "outer wall/inner wall")],
        false,
        1,
    );
    assert!(validation.error.is_none(), "{validation:?}");
    assert!(validation.warnings.len() >= 2, "{validation:?}");
    assert_eq!(validation.warnings.iter().filter(|warning| warning.opt_key == "precise_outer_wall").count(), 1);
    assert!(validation.warnings.iter().all(|warning| warning.is_warning));
}

#[test]
fn motion_ability_warnings_coalesce() {
    let acceleration = validate(&ACCELERATION, false, 1);
    let combined = validate(
        &[
            ACCELERATION[0],
            ACCELERATION[1],
            ("machine_max_junction_deviation", "0"),
            ("machine_max_jerk_x", "1"),
            ("machine_max_jerk_y", "1"),
            ("default_jerk", "9999"),
        ],
        false,
        1,
    );
    assert!(acceleration.error.is_none(), "{acceleration:?}");
    assert!(combined.error.is_none(), "{combined:?}");
    assert!(!acceleration.warnings.is_empty());
    assert_eq!(acceleration.warnings.len(), combined.warnings.len());
}

#[test]
fn clumping_without_prime_tower_warns() {
    let validation = validate(&[("enable_prime_tower", "0"), ("enable_wrapping_detection", "1")], false, 1);
    assert!(validation.error.is_none(), "{validation:?}");
    assert_eq!(validation.warnings.iter().filter(|warning| warning.opt_key == "enable_prime_tower").count(), 1);
}

#[test]
fn layered_clearance_collisions_share_one_warning() {
    let validation = validate(&[], false, 3);
    assert!(validation.error.is_none(), "{validation:?}");
    let collisions: Vec<_> = validation.warnings.iter().filter(|warning| warning.kind == Kind::Layered).collect();
    assert_eq!(collisions.len(), 1, "{validation:?}");
    assert!(collisions[0].message.contains('\n'));
}

#[test]
fn validation_checks_flow_ratio_only_on_used_filaments() {
    let used = validate(&[("filament_flow_ratio", "0")], false, 1).error.unwrap();
    assert!(!used.message.is_empty());
    assert!(!used.is_warning);
    assert_eq!(used.opt_key, "filament_flow_ratio");
    let mut config = two_filaments(&[("filament_self_index", "1,2"), ("filament_flow_ratio", "1,0")]);
    set_options(&mut config, &[("layer_change_gcode", "G92 E0\n")]);
    let unused = apply(cube(), config, false).validate();
    assert!(unused.error.is_none(), "{unused:?}");
}

#[test]
fn only_bambu_rejects_zero_bed_temperature() {
    for bambu in [false, true] {
        let validation = validate(
            &[
                ("support_multi_bed_types", "1"),
                ("curr_bed_type", "Textured PEI Plate"),
                ("textured_plate_temp", "0"),
                ("textured_plate_temp_initial_layer", "0"),
            ],
            bambu,
            1,
        );
        assert_eq!(validation.warnings.iter().filter(|warning| warning.kind == Kind::Bed).count(), usize::from(!bambu));
        if bambu {
            assert_eq!(validation.error.unwrap().kind, Kind::Bed);
        } else {
            assert!(validation.error.is_none(), "{validation:?}");
        }
    }
}

#[test]
fn only_locked_zag_checks_skin_and_skeleton_widths() {
    for (pattern, rejected) in [("crosshatch", false), ("lockedzag", true)] {
        let validation = validate(
            &[
                ("nozzle_diameter", "0.2"),
                ("layer_height", "0.2"),
                ("initial_layer_print_height", "0.2"),
                ("skin_infill_line_width", "100%"),
                ("skeleton_infill_line_width", "100%"),
                ("thick_bridges", "1"),
                ("thick_internal_bridges", "1"),
                ("sparse_infill_pattern", pattern),
            ],
            false,
            1,
        );
        assert_eq!(validation.error.map(|e| e.opt_key), rejected.then_some("skin_infill_line_width"), "{pattern}");
    }
}

#[test]
fn thin_bridge_width_can_equal_layer_height() {
    for (width, rejected) in [("100%", false), ("0.15", true)] {
        let validation = validate(
            &[
                ("nozzle_diameter", "0.2"),
                ("layer_height", "0.2"),
                ("initial_layer_print_height", "0.2"),
                ("thick_bridges", "0"),
                ("bridge_line_width", width),
            ],
            false,
            1,
        );
        assert_eq!(validation.error.map(|e| e.opt_key), rejected.then_some("bridge_line_width"), "{width}");
    }
}

#[test]
fn default_slice_emits_perimeter_infill_and_skirt() {
    let gcode = slice(&[("layer_height", "0.2"), ("initial_layer_print_height", "0.2"), ("z_hop", "0")], false).gcode;
    let roles = ["perimeter", "infill", "skirt"];
    let mut seen = [false; 3];
    let mut max_z = 0.0_f32;
    let mut reader = GCodeReader::new(&Default::default());
    reader.parse_buffer(&gcode, |reader, line| {
        if matches!(line.cmd(), "G0" | "G1" | "G2" | "G3" | "G92") {
            max_z = max_z.max(line.new_value(reader, Axis::Z));
        }
        if line.extruding(reader) && (line.dist_xy(reader) > 1e-4 || line.dist(reader, Axis::Z).abs() > 1e-4) {
            for (role, seen) in roles.into_iter().zip(&mut seen) {
                *seen |= line.comment().contains(role);
            }
        }
    });
    assert_eq!(seen, [true; 3], "roles {roles:?}");
    assert!((max_z - 20.).abs() <= 1e-4, "{max_z}");
}

#[test]
fn gcode_lists_resolved_extrusion_widths() {
    let gcode = slice(&[("initial_layer_line_width", "0")], false).gcode;
    for key in [
        "external perimeters extrusion width",
        "perimeters extrusion width",
        "infill extrusion width",
        "solid infill extrusion width",
        "top infill extrusion width",
        "layer_height",
        "sparse_infill_density",
    ] {
        assert!(gcode.contains(&format!("; {key}")), "{key}");
    }
    assert!(!gcode.contains("; support material extrusion width"));
    assert!(!gcode.contains("; first layer extrusion width"));

    let support = slice(&[("initial_layer_line_width", "0"), ("enable_support", "1"), ("raft_layers", "3")], false);
    assert!(support.gcode.contains("; support material extrusion width"));
    assert!(slice(&[("initial_layer_line_width", "0.5")], false).gcode.contains("; first layer extrusion width"));
}

#[test]
fn only_bambu_includes_bed_temperature_formula() {
    for bambu in [false, true] {
        assert_eq!(slice(&[], bambu).gcode.contains("; bed_temperature_formula"), bambu);
    }
}

#[test]
fn skip_config_block_preserves_header_and_executable_blocks() {
    let gcode = slice(&[("gcode_skip_config_block", "1"), ("gcode_comments", "1")], false).gcode;
    for absent in ["; CONFIG_BLOCK_START", "; CONFIG_BLOCK_END", "; layer_height =", "; fill_density ="] {
        assert!(!gcode.contains(absent), "{absent}");
    }
    for present in ["; HEADER_BLOCK_START", "; EXECUTABLE_BLOCK_START"] {
        assert!(gcode.contains(present), "{present}");
    }
}

#[test]
fn print_time_comment_stays_near_end() {
    let gcode = slice(&[], false).gcode;
    let config = gcode.find("; CONFIG_BLOCK_END").unwrap();
    let filament = gcode.find("; filament used [mm]").unwrap();
    let time = gcode.find("estimated printing time").unwrap();
    assert!(config < filament && filament < time);
    let line_start = gcode[..time].rfind('\n').unwrap() + 1;
    assert!(gcode[line_start..].matches('\n').count() <= 5);
}

#[test]
fn first_layer_time_comment_reports_the_first_layer() {
    let result = slice(&[("machine_start_gcode", "G1 X50 Y50 Z0.2 F60")], false);
    let first_layer = time_dhms(result.result.initial_layer_time);
    let start = time_dhms(result.result.prepare[0]);
    assert_ne!(first_layer, start);
    assert!(
        result.gcode.contains(&format!("; estimated first layer printing time (normal mode) = {first_layer}")),
        "expected {first_layer}"
    );
}

#[test]
fn custom_gcode_substitutes_start_end_and_sequential_placeholders() {
    let start = slice(&[("machine_start_gcode", "; Extruder [current_extruder]")], false);
    assert!(start.gcode.contains("; Extruder 0"));

    let end = slice(
        &[
            (
                "machine_end_gcode",
                r"; Layer_num [layer_num]
; Layer_z [layer_z]",
            ),
            ("layer_height", "0.1"),
            ("initial_layer_print_height", "0.1"),
        ],
        false,
    );
    assert!(end.gcode.contains("; Layer_num 199"));
    assert!(end.gcode.contains("; Layer_z 20"));

    let mut model = cube();
    add_cube(&mut model, "object.stl", 0.);
    let between = slice_model(
        model.clone(),
        &[("print_sequence", "by object"), ("printing_by_object_gcode", "; between-object-gcode")],
        false,
    )
    .unwrap();
    assert!(between.gcode.contains("; between-object-gcode"));

    let per_layer = slice_model(
        model,
        &[
            ("print_sequence", "by object"),
            ("layer_change_gcode", ";Layer:[layer_num] ([layer_z] mm) max [max_layer_z]"),
            ("layer_height", "0.1"),
            ("initial_layer_print_height", "0.1"),
        ],
        false,
    )
    .unwrap();
    assert!(per_layer.gcode.contains(";Layer:199 "));
    assert!(per_layer.gcode.contains(";Layer:399 "));
    assert!(per_layer.gcode.contains(";Layer:200 (0.1 mm) max 20\n"));
}

#[test]
fn layer_change_has_both_names_for_previous_layer_mass() {
    let gcode = slice(
        &[
            ("filament_density", "1.24"),
            (
                "layer_change_gcode",
                concat!(
                    ";Mass:[layer_num] {if previous_layer_mass > 0}printed{else}none{endif} ",
                    "{if previous_layer_mass == curr_layer_mass}same{else}different{endif}"
                ),
            ),
        ],
        false,
    )
    .gcode;
    assert!(gcode.contains(";Mass:0 none same\n"));
    assert!(gcode.contains(";Mass:1 printed same\n"));
}

#[test]
fn start_gcode_has_both_names_for_wipe_tower_wait_position() {
    let gcode = slice(
        &[(
            "machine_start_gcode",
            concat!(
                "; Wait {if wipe_tower_wait_pos_valid}set{else}unset{endif} ",
                "{if wipe_tower_center_pos_valid}set{else}unset{endif} ",
                "[wipe_tower_wait_pos_x],[wipe_tower_wait_pos_y] [wipe_tower_center_pos_x],[wipe_tower_center_pos_y]"
            ),
        )],
        false,
    )
    .gcode;
    assert!(gcode.contains("; Wait unset unset 0,0 0,0\n"));
}

#[test]
fn timelapse_gcode_has_snapshot_placeholders() {
    for structure in ["i3", "corexy"] {
        let gcode = slice(
            &[
                ("printer_structure", structure),
                ("printable_area", "0x0,200x0,200x200,0x200"),
                ("bed_exclude_area", "0x0"),
                ("extruder_clearance_radius", "40"),
                ("timelapse_type", "0"),
                (
                    "time_lapse_gcode",
                    concat!(
                        "; Timelapse {if has_timelapse_safe_pos}safe{else}none{endif} [timelapse_pos_x] ",
                        "[clear_to_x0] [curr_physical_extruder_id]"
                    ),
                ),
            ],
            false,
        )
        .gcode;
        assert!(gcode.contains("\n; Timelapse safe "), "{structure}");
    }
}

#[test]
fn bambu_first_filament_start_has_layer_placeholders() {
    let gcode = slice(&[("filament_start_gcode", r#""; Start [layer_num] [layer_z] [max_layer_z]""#)], true).gcode;
    assert!(gcode.contains("\n; Start -1 "));
}

#[test]
fn custom_gcode_statistics_match_the_final_print_statistics() {
    use orca_gcode::processor::short_time;
    use std::fmt::Write;

    let number_keys =
        ["total_weight", "used_filament", "total_cost", "total_wipe_tower_cost", "total_wipe_tower_filament"];
    let time_keys = ["print_time", "normal_print_time", "silent_print_time"];
    let mut template = String::new();
    for key in number_keys.into_iter().chain(time_keys) {
        writeln!(template, "; stat {key}={{{key}}}").unwrap();
    }
    for key in ["file_start_gcode", "machine_start_gcode", "machine_end_gcode"] {
        for bambu in [false, true] {
            let output = slice(
                &[(key, &template), ("filament_density", "1.25"), ("filament_cost", "20"), ("time_cost", "2")],
                bambu,
            );
            let value = |key: &str| {
                let prefix = format!("; stat {key}=");
                output
                    .gcode
                    .lines()
                    .find_map(|line| line.strip_prefix(&prefix))
                    .unwrap_or_else(|| panic!("missing {prefix} in the exported G-code"))
            };
            let statistics = output.result.filament.usage;
            let mut weight = 0.;
            let mut filament = 0.;
            let mut cost = 2. * statistics.time / 3600.;
            for (i, volume) in statistics.total {
                let grams = volume * f64::from(statistics.densities[i]) * 0.001;
                let radius = 0.5 * f64::from(statistics.diameters[i]);
                weight += grams;
                filament += volume / (std::f64::consts::PI * radius * radius) / 1000.;
                cost += grams * f64::from(statistics.costs[i]) * 0.001;
            }
            assert!(weight > 0.);
            for (key, expected) in
                number_keys.into_iter().zip([weight, filament, cost, output.usage.tower_cost, output.usage.tower])
            {
                let actual = value(key);
                assert!(!actual.contains('@'), "{key}: {actual}");
                assert!(
                    (actual.parse::<f64>().unwrap() - expected).abs() <= 0.006,
                    "{key}: {actual}, expected {expected}"
                );
            }
            let normal = short_time(output.result.times[0] as f32);
            // The default profile has no silent time estimator. Upstream short_time("N/A") is "0s".
            for (key, expected) in time_keys.into_iter().zip([normal.as_str(), normal.as_str(), "0s"]) {
                assert_eq!(value(key), expected, "{key}");
            }
        }
    }
}

#[test]
fn custom_gcode_cannot_calculate_with_final_statistics() {
    for key in [
        "total_weight",
        "used_filament",
        "total_cost",
        "print_time",
        "normal_print_time",
        "silent_print_time",
        "total_wipe_tower_cost",
        "total_wipe_tower_filament",
        "print_time_total_sec",
        "print_time_day",
        "print_time_hour",
        "print_time_minute",
        "print_time_sec",
        "used_filament_length",
    ] {
        let result = slice_model(cube(), &[("file_start_gcode", &format!("; {{{key} + 1}}\n"))], false);
        let error = result.err().unwrap_or_else(|| panic!("{key} was accepted"));
        assert!(error.to_string().contains("known only after the G-code is generated"), "{key}: {error}");
    }
}

#[test]
fn sequential_printing_follows_model_order() {
    let mut model = cube();
    add_box(&mut model, "object.stl", [0.; 3], 10.);
    let output = slice_model(
        model,
        &[
            ("print_sequence", "by object"),
            ("layer_height", "0.2"),
            ("initial_layer_print_height", "0.2"),
            ("z_hop", "0"),
        ],
        false,
    )
    .unwrap();
    let mut reader = GCodeReader::new(&Default::default());
    let mut first_peak = 0.;
    let mut peak = 0.0_f32;
    reader.parse_buffer(&output.gcode, |reader, line| {
        if first_peak != 0. || !line.extruding(reader) {
            return;
        }
        let z = reader.position[Axis::Z as usize];
        if peak > 1. && z < 1. {
            first_peak = peak;
        } else {
            peak = peak.max(z);
        }
    });
    assert!((first_peak - 20.).abs() <= 0.3, "{first_peak}");
}

#[test]
fn sequential_printing_publishes_nozzle_groups() {
    let config = settings(&[("print_sequence", "by object")]);
    let mut model = Model::default();
    add_box(&mut model, "object.stl", [80., 80., 0.], 20.);
    add_box(&mut model, "object.stl", [160., 80., 0.], 20.);
    let mut print = apply(model, config, false);
    plate::process_valid(&mut print, 0).unwrap();
    assert!(print.settings.nozzle_groups.is_some());

    let mut model = cube();
    add_cube(&mut model, "object.stl", 0.);
    let result = slice_model(
        model,
        &[
            ("print_sequence", "by object"),
            ("machine_start_gcode", "{if nozzle_diameter_at_nozzle_id[0] > 0}; SEQ-ND-OK\n{endif}"),
        ],
        false,
    )
    .unwrap();
    assert!(result.gcode.contains("; SEQ-ND-OK"));
}

#[test]
fn export_errors_include_the_object_name() {
    let config = settings(&[]);
    let mut model = arranged(cube(), &config);
    let mut print = apply(model.clone(), config.clone(), false);
    let object = &mut model.objects[0];
    object.name = "floating cube".into();
    let transform = &mut object.instances[0].transform;
    let [x, y, z] = transform.offset();
    transform.set_offset([x, y, z + 2.]);
    print.apply(model, config).unwrap();
    let result = plate::process_valid(&mut print, 0).and_then(|plate| export(&print, &plate, 0));
    let error = result.err().expect("floating object exported");
    assert!(matches!(error, orca_slicer::print::Error::Objects(_)));
    let message = error.to_string();
    assert!(message.starts_with("floating cube: "), "{message}");
    assert!(message.contains("empty first layer"), "{message}");
}

#[test]
fn build_height_counts_z_shrinkage_once() {
    for (height, expected) in [
        (92., None),
        (97., Some("because of material shrinkage compensation")),
        (101., Some("exceeds the maximum build volume height.")),
    ] {
        let config = settings(&[
            ("printable_height", "100"),
            ("filament_shrinkage_compensation_z", "95%"),
            ("layer_height", "0.2"),
            ("initial_layer_print_height", "0.2"),
            ("layer_change_gcode", "G92 E0\n"),
        ]);
        let mut model = Model::default();
        add_box(&mut model, "object.stl", [0.; 3], height);
        let validation = apply(arranged(model, &config), config, false).validate();
        if let Some(expected) = expected {
            let error = validation.error.unwrap();
            assert!(error.message.contains(expected), "{height}: {error:?}");
        } else {
            assert!(validation.error.is_none(), "{height}: {validation:?}");
        }
    }
}

#[test]
fn build_height_counts_raft_height() {
    for (height, fits) in [(98.8, true), (99.8, false)] {
        let config = settings(&[
            ("printable_height", "100"),
            ("raft_layers", "3"),
            ("layer_height", "0.2"),
            ("initial_layer_print_height", "0.2"),
            ("layer_change_gcode", "G92 E0\n"),
        ]);
        let mut model = Model::default();
        add_box(&mut model, "object.stl", [0.; 3], height);
        let print = apply(arranged(model, &config), config, false);
        assert!((print.objects[0].slicing.object_print_z_min - 0.9).abs() <= orca_geometry::EPSILON);
        let validation = print.validate();
        if fits {
            assert!(validation.error.is_none(), "{height}: {validation:?}");
        } else {
            let error = validation.error.unwrap();
            assert!(error.message.contains("maximum build volume height"), "{height}: {error:?}");
        }
    }
}

fn middle_layer_size(print: &Print) -> [f64; 2] {
    let layers = &print.objects[0].layers;
    let points: Vec<_> =
        layers[layers.len() / 2].lslices.iter().flat_map(|p| p.contour.points.iter().copied()).collect();
    let size = orca_geometry::BoundingBox::from_points(&points, false).size();
    [size.x, size.y].map(|v| print.settings.scale.unscaled(v))
}

#[test]
fn filament_shrinkage_scales_the_sliced_dimensions() {
    for (xy, z) in [(100., 100.), (90., 100.), (100., 95.)] {
        let config = settings(&[
            ("filament_shrink", &format!("{xy}%")),
            ("filament_shrinkage_compensation_z", &format!("{z}%")),
            ("layer_height", "0.2"),
            ("initial_layer_print_height", "0.2"),
            ("precise_z_height", "0"),
            ("raft_layers", "0"),
            ("xy_contour_compensation", "0"),
        ]);
        let mut print = apply(arranged(cube(), &config), config, false);
        plate::process_valid(&mut print, 0).unwrap();
        for size in middle_layer_size(&print) {
            assert!((size - 20. * 100. / xy).abs() <= 0.01, "{xy}%: {size}");
        }
        let top = print.objects[0].layers.last().unwrap().print_z;
        assert!((top - 20. * 100. / z).abs() <= 0.2, "{z}%: {top}");
    }
}

#[test]
fn reapplying_the_model_preserves_filament_shrinkage() {
    let config = settings(&[("filament_shrink", "90%"), ("xy_contour_compensation", "0")]);
    let model = arranged(cube(), &config);
    let mut print = apply(model.clone(), config.clone(), false);
    plate::process_valid(&mut print, 0).unwrap();
    assert!((middle_layer_size(&print)[0] - 20. * 100. / 90.).abs() <= 0.01);
    print.apply(model, config).unwrap();
    plate::process_valid(&mut print, 0).unwrap();
    assert!((middle_layer_size(&print)[0] - 20. * 100. / 90.).abs() <= 0.01);
}

fn height_range_cube(end: f64, density: Option<f64>) -> Model {
    let mut model = Model::default();
    let object = add_box(&mut model, "", [90., 90., 0.], 20.);
    let mut range = DynamicConfig::default();
    range.insert("layer_height", Value::Float(0.1));
    if let Some(density) = density {
        range.insert("sparse_infill_density", Value::Percent(density));
    }
    object.layer_config_ranges.insert([10., end], range);
    model
}

fn height_range_settings(z: f64) -> DynamicConfig {
    settings(&[
        ("filament_shrinkage_compensation_z", &format!("{z}%")),
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("precise_z_height", "0"),
        ("sparse_infill_density", "15%"),
    ])
}

fn assert_thin_dense_range(print: &Print, z: f64) {
    let object = &print.objects[0];
    let mut first_dense_z = -1.;
    let mut mismatches = 0;
    for layer in &object.layers {
        let thin = layer.height < 0.15;
        let dense = layer.regions.iter().zip(&object.regions.all).any(|(layer_region, region)| {
            !layer_region.slices.surfaces.is_empty() && region.config.sparse_infill_density > 40.
        });
        mismatches += usize::from(thin != dense);
        if dense && first_dense_z < 0. {
            first_dense_z = layer.slice_z;
        }
    }
    assert_eq!(mismatches, 0, "{z}%");
    assert!((first_dense_z - 10. * 100. / z).abs() <= 0.2, "{z}%: {first_dense_z}");
}

fn two_filaments(options: &[(&str, &str)]) -> DynamicConfig {
    let mut config = settings(&[("nozzle_diameter", "0.4"), ("filament_diameter", "1.75,1.75")]);
    config.set_num_filaments(2);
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
        config.get_mut(key).unwrap().resize(2, None).unwrap();
    }
    set_options(&mut config, &[("filament_colour", "#FF0000;#00FF00"), ("flush_volumes_matrix", "0,280,280,0")]);
    set_options(&mut config, options);
    config
}

fn tower_config() -> DynamicConfig {
    two_filaments(&[
        ("enable_prime_tower", "1"),
        ("printable_area", "0x0,200x0,200x200,0x200"),
        ("wipe_tower_x", "160"),
        ("wipe_tower_y", "160"),
        ("prime_tower_width", "20"),
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("skirt_loops", "0"),
        ("brim_type", "no_brim"),
        ("layer_change_gcode", "G92 E0\n"),
    ])
}

fn fine_lower_half_model() -> Model {
    let mut model = Model::default();
    let first = add_box(&mut model, "", [20., 20., 0.], 20.);
    let mut range = DynamicConfig::default();
    range.insert("layer_height", Value::Float(0.1));
    first.layer_config_ranges.insert([0., 10.], range);
    model
}

const MULTIFILAMENT_SUPPORT: [(&str, &str); 5] = [
    ("enable_support", "1"),
    ("support_type", "normal(auto)"),
    ("support_threshold_angle", "30"),
    ("support_filament", "1"),
    ("support_interface_filament", "2"),
];

#[test]
fn prime_tower_allows_different_layers_when_no_support_changes_filaments() {
    let mut model = fine_lower_half_model();
    add_box(&mut model, "", [60., 20., 0.], 20.);
    let mut config = tower_config();
    set_options(&mut config, &MULTIFILAMENT_SUPPORT);
    let mut print = apply(model, config, false);
    let validation = print.validate();
    assert!(validation.error.is_none(), "{validation:?}");
    assert!(plate::process_valid(&mut print, 0).unwrap().tower.is_none());
}

#[test]
fn prime_tower_rejects_different_layers_when_support_changes_filaments() {
    let mut model = fine_lower_half_model();
    let (mut mesh, _) = orca_mesh::obj::parse_obj(include_str!("fixtures/overhang.obj"), |_| Ok(None)).unwrap();
    mesh.scale([2.; 3]);
    let object = model.add_object();
    object.add_volume(mesh.its().clone(), ModelVolumeType::ModelPart);
    object.add_instance(Default::default()).transform.set_offset([60., 20., 0.]);
    object.ensure_on_bed(false);
    let mut config = tower_config();
    set_options(&mut config, &MULTIFILAMENT_SUPPORT);
    let mut print = apply(model, config, false);
    let validation = print.validate();
    assert!(validation.error.is_none(), "{validation:?}");
    let error = plate::process_valid(&mut print, 0).err().expect("incompatible layers accepted");
    assert!(error.to_string().contains("prime tower"), "{error}");
}

#[test]
fn prime_tower_rejects_different_layers_before_slicing_parts_with_two_filaments() {
    let mut model = fine_lower_half_model();
    let second = add_box(&mut model, "", [60., 20., 0.], 20.);
    second.config.insert("extruder", Value::Int(2));
    let validation = apply(model, tower_config(), false).validate();
    let error = validation.error.expect("incompatible layers accepted");
    assert!(error.message.contains("prime tower"), "{error:?}");
}

#[test]
fn height_range_keeps_its_layer_height_to_the_compensated_top() {
    for z in [95., 105.] {
        let mut print = apply(height_range_cube(100., None), height_range_settings(z), false);
        plate::process_valid(&mut print, 0).unwrap();
        let layers = &print.objects[0].layers;
        assert!((layers.last().unwrap().print_z - 20. * 100. / z).abs() <= 0.1);
        assert_eq!(layers.iter().filter(|layer| layer.slice_z > 11. * 100. / z && layer.height > 0.15).count(), 0);
    }
}

#[test]
fn height_range_settings_apply_where_the_range_prints() {
    for z in [100., 95., 105.] {
        let mut print = apply(height_range_cube(15., Some(50.)), height_range_settings(z), false);
        plate::process_valid(&mut print, 0).unwrap();
        assert_thin_dense_range(&print, z);
    }
}

#[test]
fn height_range_follows_a_z_shrinkage_and_modifier_change() {
    let mut model = height_range_cube(15., Some(50.));
    let mut print = apply(model.clone(), height_range_settings(100.), false);
    plate::process_valid(&mut print, 0).unwrap();

    let modifier = model.objects[0].add_volume(its_make_cube(5., 5., 5.), ModelVolumeType::ParameterModifier);
    modifier.config.insert("wall_loops", Value::Int(3));
    print.apply(model, height_range_settings(95.)).unwrap();
    plate::process_valid(&mut print, 0).unwrap();
    assert_thin_dense_range(&print, 95.);
}
