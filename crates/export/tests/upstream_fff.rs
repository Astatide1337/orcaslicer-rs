//! Scenarios from OrcaSlicer v2.5.5, tests/fff_print/test_print.cpp.
//! Line 1120: Rust callers own completed exports. The C++ retained-file,
//! finished flag and explicit export-step invalidation checks do not apply.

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
fn finished_filename_has_the_statistics_that_the_gcode_has() {
    let comment = "; NAME {print_time}_{silent_print_time}_{used_filament}_{total_cost}_{total_weight}";
    let format = "{print_time}_{silent_print_time}_{digits(used_filament,1,2)}_{digits(total_cost,1,2)}_\
                  {digits(total_weight,1,2)}.gcode";
    let options = [
        ("machine_end_gcode", comment),
        ("filename_format", format),
        ("filament_cost", "20"),
        ("filament_density", "1.24"),
        ("time_cost", "10"),
    ];
    let mut config = settings(&options);
    config.insert("gcode_comments", Value::Bool(true));
    let mut print = apply(arranged(cube(), &config), config, false);
    let export = process_and_export(&mut print);
    let written = export.gcode.lines().find_map(|l| l.strip_prefix("; NAME ")).unwrap();
    let name = orca_export::finished_output_filename(&print, &export, "").unwrap();
    assert_eq!(name, format!("{written}.gcode"));
}

#[test]
fn finished_filename_statistics_are_numbers() {
    let format = "{int(total_weight*10) > 0}_{initial_tool}_{initial_extruder}_{initial_no_support_extruder}_\
                  {total_toolchanges}_{total_wipe_tower_filament == 0}_{first_object_name}_{input_filename_base}.gcode";
    // A zero-density filament (the bare config default) has zero mass.
    for density in ["0", "1.24"] {
        let mut config = settings(&[("filename_format", format), ("filament_density", density)]);
        config.insert("gcode_comments", Value::Bool(true));
        let mut print = apply(arranged(cube(), &config), config, false);
        let export = process_and_export(&mut print);
        // The original formatter rejects a bare equality in this template.
        // Check that diagnostic too, then exercise the same predicates as conditions.
        let err = orca_export::finished_output_filename(&print, &export, "Saved").unwrap_err();
        assert!(err.to_string().contains("Expecting tag alternative"));
        print.settings.config.filename_format = "{if int(total_weight*10) > 0}true{else}false{endif}_{initial_tool}_{initial_extruder}_{initial_no_support_extruder}_\
                  {total_toolchanges}_{if total_wipe_tower_filament == 0}true{else}false{endif}_{first_object_name}_{input_filename_base}.gcode".into();
        let name = orca_export::finished_output_filename(&print, &export, "Saved").unwrap();
        if density == "0" {
            assert_eq!(name, "false_0_0_0_0_true_object.stl_Saved.gcode");
        } else {
            assert_eq!(name, "true_0_0_0_0_true_object.stl_Saved.gcode");
        }
    }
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
fn saved_project_basename_does_not_replace_first_object_name() {
    let mut model = Model::default();
    add_cube(&mut model, "WidgetPart", 0.);
    let print = apply(model, settings(&[("filename_format", "{first_object_name}")]), false);
    assert_eq!(orca_export::output_filename_with_base(&print, "SavedProject").unwrap(), "WidgetPart.gcode");
}

#[test]
fn renamed_plate_reaches_gcode_when_exported_again() {
    let config = settings(&[("machine_start_gcode", "; Plate {plate_name}")]);
    let mut print = apply(arranged(cube(), &config), config, false);
    print.settings.plate_name = "First".into();
    let plate = plate::process_valid(&mut print, 0).unwrap();
    let first = export(&print, &plate, 0).unwrap();
    assert!(first.gcode.contains("; Plate First"));

    print.settings.plate_name = "Second".into();
    assert!(first.gcode.contains("; Plate First"));
    let regenerated = export(&print, &plate, 0).unwrap();
    assert!(regenerated.gcode.contains("; Plate Second"));
    assert!(!regenerated.gcode.contains("; Plate First"));
}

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

#[test]
fn objects_share_slices_only_when_height_ranges_match() {
    let config =
        settings(&[("layer_height", "0.2"), ("initial_layer_print_height", "0.2"), ("sparse_infill_density", "20%")]);
    let range = Some((10., 40.));
    for (a, b, shared) in [
        (range, None, false),
        (None, range, false),
        (range, Some((10., 30.)), false),
        (range, Some((12., 40.)), false),
        (range, range, true),
    ] {
        let mut model = arranged(cube(), &config);
        model.objects[0].config.insert("extruder", Value::Int(1));
        let mut copy = model.objects[0].clone();
        copy.id = orca_model::ObjectId::allocate(1);
        let mut offset = copy.instances[0].transform.offset();
        offset[0] += 40.;
        copy.instances[0].transform.set_offset(offset);
        model.objects.push(copy);
        for (object, range) in model.objects.iter_mut().zip([a, b]) {
            if let Some((start, density)) = range {
                let mut config = DynamicConfig::default();
                config.insert("layer_height", Value::Float(0.2));
                config.insert("sparse_infill_density", Value::Percent(density));
                object.layer_config_ranges.insert([start, 20.], config);
            }
        }
        let id = model.objects[1].id;
        let mut print = apply(model, config.clone(), false);
        plate::process_valid(&mut print, 0).unwrap();
        assert_eq!(print.objects.len(), 2);
        assert_eq!(print.objects[1].model.id, id);
        assert_eq!(print.objects[0].shared, None);
        assert_eq!(print.objects[1].shared, shared.then_some(0));
        for (object_index, range) in [a, b].into_iter().enumerate() {
            let object = &print.objects[object_index];
            let geometry = &print.objects[object.shared.unwrap_or(object_index)];
            for z in [11., 15.] {
                let layer = geometry.layers.iter().find(|layer| (layer.print_z - z).abs() <= 0.1).unwrap();
                let densities: Vec<_> = layer
                    .regions
                    .iter()
                    .zip(&geometry.regions.all)
                    .filter(|(layer_region, _)| !layer_region.slices.surfaces.is_empty())
                    .map(|(_, region)| region.config.sparse_infill_density)
                    .collect();
                let expected = range.filter(|&(start, _)| start < z && z <= 20.).map_or(20., |(_, d)| d);
                assert_eq!(densities, [expected], "object {object_index}, z={z}");
            }
        }
    }
}

#[test]
fn ordinary_printers_keep_the_classic_purge_tower() {
    let config = two_filaments(&[
        ("belt_printer", "0"),
        ("enable_prime_tower", "1"),
        ("enable_belt_purge_tower", "1"),
        ("timelapse_type", "1"),
    ]);
    let print = apply(cube(), config, false);
    assert!(print.settings.has_wipe_tower());
    assert!(!print.has_belt_purge_tower());
}

#[test]
fn belt_purge_planning_requires_a_managed_tower() {
    let config = two_filaments(&[("belt_printer", "1"), ("enable_belt_purge_tower", "1")]);
    let mut model = cube();
    let mut print = apply(model.clone(), config.clone(), false);
    assert!(!print.has_belt_purge_tower());
    model.objects[0].config.insert("belt_purge_tower_object", Value::Bool(true));
    print.apply(model, config).unwrap();
    assert!(print.has_belt_purge_tower());
    assert!(!print.settings.has_wipe_tower());
}

#[test]
fn belt_purge_warns_without_a_managed_tower() {
    let config =
        two_filaments(&[("belt_printer", "1"), ("enable_belt_purge_tower", "1"), ("layer_change_gcode", "G92 E0\n")]);
    let mut model = cube();
    add_cube(&mut model, "", 60.).config.insert("extruder", Value::Int(2));
    let mut print = apply(model.clone(), config.clone(), false);
    assert!(print.object_filaments().len() > 1);
    let count =
        |print: &Print| print.validate().warnings.iter().filter(|w| w.opt_key == "enable_belt_purge_tower").count();
    assert_eq!(count(&print), 1);
    model.objects[0].config.insert("belt_purge_tower_object", Value::Bool(true));
    print.apply(model, config).unwrap();
    assert_eq!(count(&print), 0);
}

#[test]
fn belt_purge_rejects_multiple_managed_towers() {
    let config = two_filaments(&[("belt_printer", "1"), ("enable_belt_purge_tower", "1")]);
    let mut model = cube();
    add_cube(&mut model, "", 60.);
    for object in &mut model.objects {
        object.config.insert("belt_purge_tower_object", Value::Bool(true));
    }
    let validation = apply(model, config, false).validate();
    assert!(validation.error.is_some_and(|error| !error.message.is_empty()));
}

const BELT_TEST: &[(&str, &str)] = &[
    ("belt_printer", "1"),
    ("belt_slice_rotation", "x"),
    ("belt_slice_rotation_angle", "45"),
    ("gcode_remap_x", "rev_x"),
    ("gcode_remap_y", "pos_z"),
    ("gcode_remap_z", "pos_y"),
    ("layer_height", "0.2"),
    ("initial_layer_print_height", "0.2"),
    ("skirt_loops", "0"),
    ("z_hop", "0"),
    ("machine_start_gcode", "T[initial_tool]\n"),
    ("layer_change_gcode", "G92 E0\n"),
];

fn mesh_model(mesh: orca_mesh::IndexedTriangleSet, at: [f64; 3]) -> Model {
    let mut model = Model::default();
    let object = model.add_object();
    object.add_volume(mesh, ModelVolumeType::ModelPart);
    object.add_instance(Default::default()).transform.set_offset(at);
    object.ensure_on_bed(false);
    model
}

#[test]
fn belt_printers_refuse_objects_above_gantry_clearance() {
    let config = settings(&[
        ("belt_printer", "1"),
        ("belt_slice_rotation", "x"),
        ("belt_slice_rotation_angle", "45"),
        ("gcode_remap_x", "rev_x"),
        ("gcode_remap_y", "pos_z"),
        ("gcode_remap_z", "pos_y"),
        ("printable_height", "50"),
        ("skirt_loops", "0"),
        ("layer_change_gcode", "G92 E0\n"),
    ]);
    for (size, fits) in [(20., true), (60., false)] {
        let model = arranged(mesh_model(its_make_cube(size, size, size), [0.; 3]), &config);
        let error = apply(model, config.clone(), false).validate().error;
        if fits {
            assert!(error.is_none(), "{error:?}");
        } else {
            assert!(error.unwrap().message.contains("height"));
        }
    }
}

#[test]
fn filament_shrinkage_uses_only_filaments_that_print() {
    for (filament, width) in [("1", 20. * 100. / 90.), ("2", 20.)] {
        let config = two_filaments(&[
            ("filament_shrink", "90%,100%"),
            ("outer_wall_filament_id", filament),
            ("inner_wall_filament_id", filament),
            ("xy_contour_compensation", "0"),
            ("layer_change_gcode", "G92 E0\n"),
        ]);
        let mut print = apply(arranged(cube(), &config), config, false);
        plate::process_valid(&mut print, 0).unwrap();
        let measured = middle_layer_size(&print)[0];
        assert!((measured - width).abs() <= 0.01, "filament {filament}: {measured}");
        let validation = print.validate();
        assert!(validation.error.is_none(), "{validation:?}");
        let mismatch = validation.warnings.iter().any(|w| w.message.contains("Filament shrinkage will not be used"));
        assert_eq!(mismatch, filament == "2");
    }
}

#[test]
fn shrinkage_uses_filaments_from_height_ranges_and_modifiers() {
    for setup in ["range wall", "modifier infill", "modifier inherits"] {
        let inherits = setup == "modifier inherits";
        let config = two_filaments(&[
            ("filament_shrink", if inherits { "100%,90%" } else { "90%,100%" }),
            ("xy_contour_compensation", "0"),
            ("layer_change_gcode", "G92 E0\n"),
        ]);
        let mut model = mesh_model(its_make_cube(20., 20., 20.), [90., 90., 0.]);
        let object = &mut model.objects[0];
        if setup == "range wall" {
            let mut range = DynamicConfig::default();
            range.insert("outer_wall_filament_id", Value::Int(2));
            range.insert("layer_height", Value::Float(0.2));
            object.layer_config_ranges.insert([5., 10.], range);
        } else {
            if inherits {
                object.config.insert("extruder", Value::Int(2));
            }
            let modifier = object.add_volume(its_make_cube(10., 10., 10.), ModelVolumeType::ParameterModifier);
            if inherits {
                modifier.config.insert("sparse_infill_density", Value::Percent(30.));
            } else {
                modifier.config.insert("sparse_infill_filament_id", Value::Int(2));
            }
        }
        let mut print = apply(model, config, false);
        plate::process_valid(&mut print, 0).unwrap();
        let width = if inherits { 20. * 100. / 90. } else { 20. };
        let measured = middle_layer_size(&print)[0];
        assert!((measured - width).abs() <= 0.01, "{setup}: {measured}");
        let validation = print.validate();
        assert!(validation.error.is_none(), "{validation:?}");
        let mismatch = validation.warnings.iter().any(|w| w.message.contains("Filament shrinkage will not be used"));
        assert_eq!(mismatch, !inherits, "{setup}");
    }
}

#[test]
fn belt_height_validation_uses_compensated_height() {
    for (z, height, expected) in [
        ("105", 101., ""),
        ("105", 106., "exceeds the maximum build volume height."),
        ("95", 92., ""),
        ("95", 97., "because of material shrinkage compensation"),
    ] {
        let mut config = settings(BELT_TEST);
        set_options(&mut config, &[("printable_height", "100"), ("filament_shrinkage_compensation_z", z)]);
        let model = arranged(mesh_model(its_make_cube(20., 20., height), [0.; 3]), &config);
        let error = apply(model, config, false).validate().error;
        if expected.is_empty() {
            assert!(error.is_none(), "{z}%, {height}: {error:?}");
        } else {
            let error = error.unwrap();
            assert!(error.message.contains(expected), "{z}%, {height}: {error:?}");
        }
    }
}

#[test]
fn belt_infinite_axis_opens_the_edge_the_belt_runs_past() {
    for (belt, infinite, axis, angle, expected) in [
        ("1", "1", "x", "45", Some((1, true))),
        ("1", "1", "x", "-45", Some((1, false))),
        ("1", "1", "y", "45", Some((0, false))),
        ("1", "1", "y", "-45", Some((0, true))),
        ("1", "0", "x", "45", None),
        ("0", "1", "x", "45", None),
        ("1", "1", "z", "45", Some((1, true))),
        ("1", "1", "x", "0", Some((1, true))),
        ("1", "1", "y", "0", Some((0, true))),
        ("1", "1", "none", "45", Some((1, true))),
    ] {
        let config = settings(&[
            ("belt_printer", belt),
            ("belt_printer_infinite_y", infinite),
            ("belt_slice_rotation", axis),
            ("belt_slice_rotation_angle", angle),
        ]);
        assert_eq!(
            apply(cube(), config, false).settings.belt().infinite_axis_edge(),
            expected,
            "belt {belt}, infinite {infinite}, axis {axis}, angle {angle}"
        );
    }
}

#[test]
fn belt_gcode_bed_check_opens_only_the_exit_edge() {
    for (axis, angle, remap_x, infinite, start, outside) in [
        ("x", "45", "pos_x", "1", 10., false),
        ("x", "45", "pos_x", "0", 10., true),
        ("x", "45", "pos_x", "1", -20., true),
        ("x", "-45", "pos_x", "1", -60., false),
        ("x", "-45", "pos_x", "1", 10., true),
        ("y", "45", "pos_x", "1", -60., false),
        ("y", "45", "pos_x", "1", 10., true),
        ("y", "45", "rev_x", "1", -60., false),
        ("y", "45", "rev_x", "1", 10., true),
    ] {
        let mut config = settings(BELT_TEST);
        set_options(
            &mut config,
            &[
                ("printable_area", "0x0,100x0,100x100,0x100"),
                ("belt_printer_infinite_y", infinite),
                ("belt_slice_rotation", axis),
                ("belt_slice_rotation_angle", angle),
                ("gcode_remap_x", remap_x),
                ("gcode_remap_y", "pos_y"),
                ("gcode_remap_z", "pos_z"),
            ],
        );
        let (w, d, x, y) = if axis == "y" { (150., 20., start, 40.) } else { (20., 150., 40., start) };
        let mut mesh = its_make_cube(w, d, 2.);
        mesh.translate([x, y, 0.]);
        let mut print = apply(mesh_model(mesh, [0.; 3]), config, false);
        let plate = plate::process_valid(&mut print, 0).unwrap();
        let output = export(&print, &plate, 0).unwrap();
        let check = orca_export::check::bed(&print, &output);
        assert_eq!(
            check.error_code & (1 << 2) != 0,
            outside,
            "{axis} {angle}, {remap_x}, infinite {infinite}, start {start}"
        );
    }
}

fn overhang_model(scale: f32, at: [f64; 3]) -> Model {
    let (mut mesh, _) = orca_mesh::obj::parse_obj(include_str!("fixtures/overhang.obj"), |_| Ok(None)).unwrap();
    mesh.scale([scale; 3]);
    mesh_model(mesh.its().clone(), at)
}

fn process_and_export(print: &mut Print) -> Export {
    let plate = plate::process_valid(print, 0).unwrap();
    export(print, &plate, 0).unwrap()
}

fn gcode_body(gcode: &str) -> String {
    gcode
        .lines()
        .map(|line| line.split(';').next().unwrap().trim_end_matches(' '))
        .filter(|line| !line.is_empty())
        .flat_map(|line| [line, "\n"])
        .collect()
}

#[test]
fn belt_scarf_seams_do_not_start_below_the_layer() {
    let mut config = settings(BELT_TEST);
    set_options(
        &mut config,
        &[
            ("top_shell_layers", "0"),
            ("bottom_shell_layers", "1"),
            ("wall_loops", "2"),
            ("seam_position", "back"),
            ("seam_slope_type", "external"),
            ("seam_slope_inner_walls", "1"),
            ("seam_slope_start_height", "0"),
        ],
    );
    let mut print = apply(arranged(cube(), &config), config, false);
    let gcode = process_and_export(&mut print).gcode;
    assert!(!gcode.is_empty());
    let mut last = f64::MIN;
    let mut worst: f64 = 0.;
    GCodeReader::new(&print.settings.config).parse_buffer(&gcode, |_, line| {
        if line.cmd() == "G1" && line.has(Axis::Z) {
            let z = line.precise_value(Axis::Z);
            worst = worst.max(last - z);
            last = z;
        }
    });
    assert!(worst < 0.2, "{worst}");
}

#[test]
fn belt_fan_stays_off_within_the_band_above_the_belt() {
    for (fan_off_layers, band_y) in [(1, 0.35), (3, 0.45)] {
        let mut config = settings(BELT_TEST);
        set_options(
            &mut config,
            &[
                ("outer_wall_line_width", "0.42"),
                ("close_fan_the_first_x_layers", &fan_off_layers.to_string()),
                ("full_fan_speed_layer", "0"),
                ("fan_min_speed", "100"),
                ("fan_max_speed", "100"),
                ("slow_down_layer_time", "1000"),
                ("fan_cooling_layer_time", "1001"),
                ("reduce_fan_stop_start_freq", "0"),
            ],
        );
        let mut print = apply(arranged(cube(), &config), config, false);
        let gcode = process_and_export(&mut print).gcode;
        assert!(!gcode.is_empty());
        assert!(!gcode.contains(";_BELT_BAND"));
        let (mut in_band, mut in_band_fan_on, mut clear, mut clear_fan_off) = (0, 0, 0, 0);
        let (mut layer, mut fan_on, mut y) = (-1, false, 0_f64);
        GCodeReader::new(&print.settings.config).parse_buffer(&gcode, |_, line| {
            if line.raw.starts_with(";LAYER_CHANGE") {
                layer += 1;
            } else if line.raw.starts_with("M107") {
                fan_on = false;
            } else if line.raw.starts_with("M106") {
                fan_on = line.has_value('S').is_some_and(|s| s > 0.);
            } else if line.cmd() == "G1" && line.has(Axis::Y) {
                let next = line.precise_value(Axis::Y);
                if line.has(Axis::E) && line.precise_value(Axis::E) > 0. && layer >= fan_off_layers {
                    if y.max(next) < band_y {
                        in_band += 1;
                        in_band_fan_on += usize::from(fan_on);
                    } else if y.min(next) > 5. {
                        clear += 1;
                        clear_fan_off += usize::from(!fan_on);
                    }
                }
                y = next;
            }
        });
        assert!(in_band > 20, "{fan_off_layers}: {in_band}");
        assert_eq!(in_band_fan_on, 0, "{fan_off_layers}");
        assert!(clear > 20, "{fan_off_layers}: {clear}");
        assert_eq!(clear_fan_off, 0, "{fan_off_layers}");
    }
}

#[test]
fn belt_band_cuts_preserve_small_area_flow_compensation() {
    let plastic = |slow_down: &str| {
        let mut config = settings(BELT_TEST);
        set_options(
            &mut config,
            &[
                ("brim_type", "no_brim"),
                ("bottom_shell_layers", "4"),
                ("internal_solid_infill_pattern", "monotonic"),
                ("small_area_infill_flow_compensation", "1"),
                ("slow_down_layers", slow_down),
                ("gcode_comments", "1"),
            ],
        );
        let mut print = apply(arranged(cube(), &config), config, false);
        let gcode = process_and_export(&mut print).gcode;
        let mut solid = false;
        let mut amount = None;
        GCodeReader::new(&print.settings.config).parse_buffer(&gcode, |reader, line| {
            if let Some(role) = line.raw.strip_prefix(";TYPE:") {
                solid = role == "Internal solid infill";
            } else if solid && line.extruding(reader) && f64::from(line.dist_xy(reader)) > orca_geometry::EPSILON {
                *amount.get_or_insert(0.) += f64::from(line.dist(reader, Axis::E));
            }
        });
        amount.unwrap()
    };
    let uncut = plastic("0");
    let cut = plastic("200");
    assert!((cut - uncut).abs() <= cut.abs().max(uncut.abs()) * 1e-4, "{uncut} -> {cut}");
}

const ORGANIC_SUPPORT: &[(&str, &str)] =
    &[("enable_support", "1"), ("support_type", "tree(auto)"), ("support_style", "organic")];

#[test]
fn organic_tree_supports_can_reach_the_belt() {
    let mut config = settings(BELT_TEST);
    set_options(&mut config, ORGANIC_SUPPORT);
    let mut print = apply(arranged(overhang_model(1., [0.; 3]), &config), config, false);
    assert!(!process_and_export(&mut print).gcode.is_empty());
}

#[test]
fn belt_only_options_leave_flat_bed_gcode_unchanged() {
    let mut config = settings(&[
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("z_hop", "0"),
        ("brim_type", "outer_only"),
        ("brim_width", "4"),
        ("sparse_infill_pattern", "adaptivecubic"),
        ("machine_start_gcode", "T[initial_tool]\n"),
        ("layer_change_gcode", "G92 E0\n"),
    ]);
    set_options(&mut config, ORGANIC_SUPPORT);
    let get_body = |config: DynamicConfig| {
        let mut print = apply(arranged(overhang_model(1., [0.; 3]), &config), config, false);
        gcode_body(&process_and_export(&mut print).gcode)
    };
    let reference = get_body(config.clone());
    assert!(!reference.is_empty());
    set_options(
        &mut config,
        &[
            ("belt_printer", "0"),
            ("belt_printer_infinite_y", "0"),
            ("belt_slice_rotation", "y"),
            ("belt_slice_rotation_angle", "30"),
            ("gcode_remap_x", "rev_x"),
            ("gcode_remap_y", "pos_z"),
            ("gcode_remap_z", "pos_y"),
            ("belt_frame_tilt_decouple", "1"),
            ("belt_frame_tilt_angle", "30"),
            ("belt_support_floor_offset", "-5"),
            ("enable_belt_purge_tower", "1"),
            ("belt_purge_tower_width", "10"),
            ("leading_brim_length", "10"),
            ("extra_brim_width", "5"),
        ],
    );
    assert!(get_body(config) == reference);
}

#[test]
fn switching_away_from_a_belt_tilt_matches_a_fresh_slice() {
    let belt = {
        let mut config = settings(BELT_TEST);
        set_options(&mut config, ORGANIC_SUPPORT);
        set_options(&mut config, &[("sparse_infill_pattern", "adaptivecubic")]);
        config
    };
    let mut flat = settings(&[
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("skirt_loops", "0"),
        ("z_hop", "0"),
        ("sparse_infill_pattern", "adaptivecubic"),
        ("machine_start_gcode", "T[initial_tool]\n"),
        ("layer_change_gcode", "G92 E0\n"),
    ]);
    set_options(&mut flat, ORGANIC_SUPPORT);
    let mut untilted = belt.clone();
    set_options(&mut untilted, &[("belt_slice_rotation", "none")]);
    let model = arranged(overhang_model(1., [0.; 3]), &belt);
    for target in [flat, untilted] {
        let mut resliced = apply(model.clone(), belt.clone(), false);
        assert!(!process_and_export(&mut resliced).gcode.is_empty());
        resliced.apply(model.clone(), target.clone()).unwrap();
        let mut fresh = apply(model.clone(), target, false);
        assert!(
            gcode_body(&process_and_export(&mut resliced).gcode) == gcode_body(&process_and_export(&mut fresh).gcode)
        );
    }
}

#[test]
fn belt_slicing_height_counts_z_shrinkage_once() {
    let heights = |mesh, xy: f64, z: f64, angle: f64| {
        let mut config = settings(BELT_TEST);
        set_options(
            &mut config,
            &[
                ("filament_shrink", &xy.to_string()),
                ("filament_shrinkage_compensation_z", &z.to_string()),
                ("belt_slice_rotation_angle", &angle.to_string()),
            ],
        );
        let mut print = apply(arranged(mesh_model(mesh, [0.; 3]), &config), config, false);
        plate::process_valid(&mut print, 0).unwrap();
        let object = &print.objects[0];
        (object.slicing.object_print_z_max, object.layers.last().unwrap().print_z - object.layers[0].print_z)
    };
    for (xy, z, angle) in [(100., 95., 45.), (100., 105., 45.), (90., 95., 45.), (100., 105., 0.)] {
        let (max, span) = heights(its_make_cube(20., 20., 20.), xy, z, angle);
        let (expected_max, expected_span) =
            heights(its_make_cube(20. * 100. / xy, 20. * 100. / xy, 20. * 100. / z), 100., 100., angle);
        assert!((max - expected_max).abs() <= orca_geometry::EPSILON, "{xy}, {z}, {angle}: {max} vs {expected_max}");
        assert!((span - expected_span).abs() <= 0.2 * 100. / z, "{xy}, {z}, {angle}: {span} vs {expected_span}");
    }
}

#[test]
fn belt_gcode_is_independent_of_the_plate_grid_position() {
    for (axis, x, y, z) in [("x", "rev_x", "pos_z", "pos_y"), ("y", "pos_z", "pos_y", "pos_x")] {
        let mut config = settings(BELT_TEST);
        set_options(
            &mut config,
            &[
                ("belt_slice_rotation", axis),
                ("belt_slice_rotation_angle", "30"),
                ("gcode_remap_x", x),
                ("gcode_remap_y", y),
                ("gcode_remap_z", z),
                ("enable_support", "1"),
                ("brim_type", "outer_only"),
                ("brim_width", "4"),
            ],
        );
        let moves = |origin: [f64; 3]| {
            let model = overhang_model(0.5, [80. + origin[0], 60. + origin[1], origin[2]]);
            let mut print = Print::default();
            print.settings.origin = origin;
            print.apply(model, config.clone()).unwrap();
            let gcode = process_and_export(&mut print).gcode;
            let mut moves = Vec::new();
            let axes = [Axis::X, Axis::Y, Axis::Z];
            GCodeReader::new(&print.settings.config).parse_buffer(&gcode, |reader, line| {
                if line.cmd() == "G1" && axes.into_iter().any(|axis| line.has(axis)) {
                    moves.push(axes.map(|a| f64::from(line.new_value(reader, a))));
                }
            });
            moves
        };
        let reference = moves([0.; 3]);
        let moved = moves([240., -240., 0.]);
        assert!(!reference.is_empty());
        assert_eq!(moved.len(), reference.len(), "{axis}");
        let deviation = reference
            .iter()
            .zip(&moved)
            .map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt())
            .fold(0., f64::max);
        assert!(deviation < 0.01, "{axis}: {deviation}");
    }
}

#[test]
fn moving_a_belt_plate_matches_a_fresh_slice() {
    let mut before = settings(BELT_TEST);
    set_options(&mut before, &[("printable_area", "0x0,200x0,200x200,0x200")]);
    let mut after = before.clone();
    set_options(&mut after, &[("printable_area", "0x0,210x0,210x210,0x210")]);
    let model = overhang_model(0.5, [80., 60. - 240., 0.]);
    let slice_after_move = |sliced_before| {
        let mut print = Print::default();
        if sliced_before {
            print.settings.origin = [0., -240., 0.];
            print.apply(model.clone(), before.clone()).unwrap();
            assert!(!process_and_export(&mut print).gcode.is_empty());
        }
        print.settings.origin = [0., -252., 0.];
        print.apply(model.clone(), after.clone()).unwrap();
        gcode_body(&process_and_export(&mut print).gcode)
    };
    assert!(slice_after_move(true) == slice_after_move(false));
}

#[test]
fn belt_exports_count_only_layers_that_print() {
    for sequence in ["by layer", "by object"] {
        let mut config = settings(BELT_TEST);
        set_options(&mut config, &[("brim_type", "outer_only"), ("brim_width", "4"), ("print_sequence", sequence)]);
        let mut model = Model::default();
        add_box(&mut model, "", [50., 40., 0.], 20.);
        add_box(&mut model, "", [50., 100., 0.], 20.);
        let mut print = apply(model, config, false);
        let gcode = process_and_export(&mut print).gcode;
        assert!(!gcode.is_empty());
        let (mut layers, mut empty, mut total_header, mut total_count) = (0, 0, 0, 0);
        let mut extruded = true;
        GCodeReader::new(&print.settings.config).parse_buffer(&gcode, |reader, line| {
            if line.raw.starts_with(";LAYER_CHANGE") {
                empty += usize::from(!extruded);
                layers += 1;
                extruded = false;
            } else if let Some(value) = line.raw.strip_prefix("; total layer number: ") {
                total_header = value.parse().unwrap();
            } else if let Some(value) = line.raw.strip_prefix("; total layers count = ") {
                total_count = value.parse().unwrap();
            } else if !extruded && line.extruding(reader) && f64::from(line.dist_xy(reader)) > orca_geometry::EPSILON {
                extruded = true;
            }
        });
        empty += usize::from(!extruded);
        assert!(layers > 150, "{sequence}: {layers}");
        assert_eq!(empty, 0, "{sequence}");
        assert_eq!(total_header, layers, "{sequence}");
        assert_eq!(total_count, layers, "{sequence}");
    }
}

#[test]
fn no_sparse_layers_allows_a_tall_object_when_the_tower_keeps_up() {
    let mut model = Model::default();
    add_box(&mut model, "", [20., 20., 0.], 40.);
    add_box(&mut model, "", [60., 20., 0.], 40.).config.insert("extruder", Value::Int(2));
    let mut config = tower_config();
    set_options(
        &mut config,
        &[
            ("wipe_tower_no_sparse_layers", "1"),
            ("extruder_clearance_height_to_lid", "20"),
            ("extruder_clearance_height_to_rod", "20"),
        ],
    );
    let mut print = apply(model, config, false);
    let validation = print.validate();
    assert!(validation.error.is_none(), "{validation:?}");
    let plate = plate::process_valid(&mut print, 0).unwrap();
    assert!(!plate.tower.unwrap().data.layers.is_empty());
}

#[test]
fn no_sparse_layers_rejects_a_tall_object_when_the_tower_falls_behind() {
    let mut model = Model::default();
    let object = add_box(&mut model, "", [20., 20., 0.], 40.);
    let mut range = DynamicConfig::default();
    range.insert("extruder", Value::Int(2));
    range.insert("layer_height", Value::Float(0.2));
    object.layer_config_ranges.insert([30., 40.], range);
    let mut config = tower_config();
    set_options(
        &mut config,
        &[
            ("wipe_tower_no_sparse_layers", "1"),
            ("extruder_clearance_height_to_lid", "20"),
            ("extruder_clearance_height_to_rod", "20"),
        ],
    );
    let mut print = apply(model, config, false);
    let validation = print.validate();
    assert!(validation.error.is_none(), "{validation:?}");
    let error = plate::process_valid(&mut print, 0).err().expect("toolhead collision above the prime tower");
    assert!(error.to_string().contains("No sparse layers"), "{error}");
}

#[test]
fn no_sparse_layers_rejects_a_tall_object_within_toolhead_radius_during_validation() {
    let mut model = mesh_model(its_make_cube(10., 10., 10.), [140., 140., 0.]);
    add_box(&mut model, "", [20., 20., 0.], 10.).config.insert("extruder", Value::Int(2));
    let mut config = tower_config();
    set_options(&mut config, &[("wipe_tower_no_sparse_layers", "1")]);
    let error = apply(model, config, false).validate().error.unwrap();
    assert!(error.message.contains("No sparse layers"), "{error:?}");
}

#[test]
fn layer_height_limits_follow_the_objects_filament() {
    let config = settings(&[
        ("nozzle_diameter", "0.4,0.4"),
        ("min_layer_height", "0.08,0.08"),
        ("max_layer_height", "0.32,0.28"),
        ("layer_height", "0.2"),
        ("enable_support", "0"),
        ("raft_layers", "0"),
    ]);
    let print = apply(cube(), config, false);
    for (filament, expected) in [(0, 0.32), (1, 0.28)] {
        let slicing = orca_slicer::slicing::SlicingParameters::from_config(
            &print.settings.config,
            &print.settings.default_object_config,
            20.,
            &[filament],
            [1.; 3],
        );
        assert!((slicing.max_layer_height - expected).abs() <= orca_geometry::EPSILON, "{filament}");
    }
}

#[test]
fn objects_with_unequal_center_offsets_do_not_share_slices() {
    let config = settings(&[("layer_height", "0.2"), ("initial_layer_print_height", "0.2")]);
    let mesh = orca_mesh::IndexedTriangleSet::new(
        vec![[0., 0., 0.], [30., 0., 0.], [0., 10., 0.], [0., 0., 10.], [30., 0., 10.], [0., 10., 10.]],
        vec![[0, 2, 1], [3, 4, 5], [0, 1, 4], [0, 4, 3], [1, 2, 5], [1, 5, 4], [2, 0, 3], [2, 3, 5]],
    )
    .unwrap();
    let mut model = arranged(mesh_model(mesh, [0.; 3]), &config);
    let a = &mut model.objects[0];
    a.config.insert("extruder", Value::Int(1));
    let origin = a.instances[0].transform.offset();
    let id_a = a.id;
    let mut b = a.clone();
    b.id = orca_model::ObjectId::allocate(1);
    let id_b = b.id;
    b.instances[0].transform = orca_geometry::rotation_z(std::f64::consts::PI / 3.);
    b.instances[0].transform.set_offset([origin[0] + 60., origin[1], origin[2]]);
    b.add_instance(Default::default()).transform.set_offset([origin[0] + 120., origin[1], origin[2]]);
    model.objects.push(b);

    let mut print = apply(model, config, false);
    plate::process_valid(&mut print, 0).unwrap();
    let a = print.objects.iter().find(|object| object.model.id == id_a).unwrap();
    let straight = print.objects.iter().find(|object| object.model.id == id_b && object.trafo == a.trafo).unwrap();
    assert_ne!(a.center_offset, straight.center_offset);
    assert_eq!(a.shared, None);
    assert_eq!(straight.shared, None);
}

#[test]
fn repeated_export_of_one_or_three_instances_gives_the_same_gcode() {
    for count in [1, 3] {
        for (fixture, options) in [
            (include_str!("fixtures/ipadstand.obj"), &[("sparse_infill_pattern", "gyroid")][..]),
            (
                include_str!("fixtures/overhang.obj"),
                &[("enable_support", "1"), ("support_interface_pattern", "concentric")][..],
            ),
        ] {
            let (mesh, _) = orca_mesh::obj::parse_obj(fixture, |_| Ok(None)).unwrap();
            let mut model = mesh_model(mesh.its().clone(), [0.; 3]);
            let transform = model.objects[0].instances[0].transform;
            for _ in 1..count {
                model.objects[0].add_instance(transform);
            }
            let config = settings(options);
            let mut print = apply(arranged(model, &config), config, false);
            let plate = plate::process_valid(&mut print, 0)
                .unwrap_or_else(|error| panic!("{options:?}, {count} instances: {error}"));
            let export_without_timestamp = || {
                let mut code = export(&print, &plate, 0).unwrap().gcode;
                let start = code.find("; generated by ").unwrap();
                let end = start + code[start..].find('\n').unwrap();
                code.replace_range(start..end, "");
                code
            };
            let first = export_without_timestamp();
            let second = export_without_timestamp();
            let diff =
                first.bytes().zip(second.bytes()).position(|(a, b)| a != b).unwrap_or(first.len().min(second.len()));
            assert_eq!(diff, first.len(), "{count} instances");
            assert_eq!(first.len(), second.len(), "{count} instances");
        }
    }
}

#[test]
fn by_layer_as_object_list_keeps_rotated_copies_in_list_order() {
    let config = settings(&[
        ("print_sequence", "by layer"),
        ("print_order", "as_obj_list"),
        ("skirt_loops", "0"),
        ("layer_change_gcode", "G92 E0\n"),
    ]);
    let mut model = mesh_model(its_make_cube(5., 5., 2.), [0.; 3]);
    let object = &mut model.objects[0];
    for _ in 1..200 {
        object.add_instance(Default::default());
    }
    for (k, instance) in object.instances.iter_mut().enumerate() {
        if k % 2 != 0 {
            instance.transform = orca_geometry::rotation_z(std::f64::consts::FRAC_PI_2);
        }
        instance.transform.set_offset([10. + 12. * (k % 15) as f64, 10. + 12. * (k / 15) as f64, 0.]);
    }
    let mut print = apply(model, config, false);
    let validation = print.validate();
    assert!(validation.error.is_none(), "{validation:?}");
    // Rust keys the export sort directly by position in the model's instance list.
    let plate = plate::process_valid(&mut print, 0).unwrap();
    assert_eq!(plate.instances.len(), print.model.objects[0].instances.len());
    for (k, (obj, copy)) in plate.instances.into_iter().enumerate() {
        assert_eq!(print.objects[obj].instances[copy].instance, k);
    }
}

#[test]
fn organic_tree_supports_keep_their_distance_from_the_part() {
    let mut mesh = its_make_cube(20., 20., 20.);
    mesh.translate([20., 20., 0.]);
    let mut ceiling = its_make_cube(60., 60., 4.);
    ceiling.translate([0., 0., 16.]);
    mesh.merge(&ceiling);
    let mut config = settings(&[
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("skirt_loops", "0"),
        ("support_threshold_angle", "30"),
    ]);
    set_options(&mut config, ORGANIC_SUPPORT);
    let mut print = apply(mesh_model(mesh, [100., 100., 0.]), config, false);
    plate::process_valid(&mut print, 0).unwrap();
    let object = &print.objects[0];
    assert!(!object.support_layers.is_empty());
    let fills = object.support_layers.iter().filter(|layer| !layer.fills.entities.is_empty());
    assert!(fills.clone().count() > 20);
    let scale = print.settings.scale;
    let (mut checked, mut unmatched, mut points, mut too_close) = (0, 0, 0, 0);
    for layer in fills {
        let min_z = scale.scaled(layer.print_z - orca_geometry::EPSILON);
        let Some(part) = object.layers.iter().find(|l| scale.scaled(l.print_z) >= min_z) else {
            unmatched += 1;
            continue;
        };
        checked += 1;
        let grown = orca_geometry::offset_ex(&part.lslices, scale.scale(0.2) as f32, orca_geometry::Join::MITER);
        let contains = |point| grown.iter().any(|polygon| polygon.contains(point, false));
        for entity in layer.fills.flatten(false).entities {
            for path in entity.paths() {
                for (i, point) in path.polyline.points.iter().enumerate() {
                    points += 1;
                    too_close += usize::from(contains(point.xy()));
                    if let Some(next) = path.polyline.points.get(i + 1) {
                        let sum = point.xy() + next.xy();
                        too_close += usize::from(contains(Point::new(sum.x / 2, sum.y / 2)));
                    }
                }
            }
        }
    }
    assert!(checked > 20, "{checked}");
    assert_eq!(unmatched, 0);
    assert!(points > 0);
    assert_eq!(too_close, 0);
}

#[test]
fn different_nozzle_layer_limits_can_share_a_prime_tower() {
    let mut config = settings(&[("filament_diameter", "1.75,1.75,1.75")]);
    config.set_num_extruders(3).unwrap();
    set_options(
        &mut config,
        &[
            ("nozzle_diameter", "0.4,0.4,0.4"),
            ("min_layer_height", "0.08,0.08,0.08"),
            ("max_layer_height", "0.32,0.28,0.28"),
            ("layer_height", "0.2"),
            ("enable_prime_tower", "1"),
            ("wipe_tower_x", "150"),
            ("wipe_tower_y", "20"),
            ("layer_change_gcode", "G92 E0\n"),
            ("filament_colour", "#FF0000;#00FF00;#0000FF"),
        ],
    );
    let flush_block = "0,280,280,280,0,280,280,280,0";
    set_options(&mut config, &[("flush_volumes_matrix", &[flush_block; 3].join(","))]);
    for key in ["flush_multiplier", "flush_multiplier_fast"] {
        config.get_mut(key).unwrap().resize(3, None).unwrap();
    }
    let mut model = cube();
    model.objects[0].config.insert("extruder", Value::Int(1));
    add_cube(&mut model, "object.stl", 0.).config.insert("extruder", Value::Int(3));
    let print = apply(arranged(model, &config), config, false);
    let validation = print.validate();
    assert!(validation.error.is_none(), "{validation:?}");
}

#[test]
fn belt_walls_use_first_layer_settings_only_where_they_rest_on_the_belt() {
    for seam in ["back", "random"] {
        for slow in [0, 4] {
            let mut config = settings(BELT_TEST);
            set_options(
                &mut config,
                &[
                    ("brim_type", "no_brim"),
                    ("wall_generator", "classic"),
                    ("outer_wall_line_width", "0.42"),
                    ("seam_position", seam),
                    ("detect_overhang_wall", "0"),
                    ("enable_overhang_speed", "0"),
                    ("initial_layer_speed", "10"),
                    ("outer_wall_speed", "40"),
                    ("slow_down_layers", &slow.to_string()),
                    ("filament_max_volumetric_speed", "20"),
                    ("slow_down_for_layer_cooling", "0"),
                    ("set_other_flow_ratios", "1"),
                    ("first_layer_flow_ratio", "0.8"),
                    ("gcode_comments", "1"),
                ],
            );
            let mut print = apply(arranged(cube(), &config), config, false);
            let gcode = process_and_export(&mut print).gcode;
            let ramp_step_2 = 10. + (40. - 10.) * 2. / 4.;
            let (mut in_band_e, mut clear_e) = (Vec::new(), Vec::new());
            let (mut band, mut band_fast, mut step_2, mut step_2_off, mut clear, mut clear_slow) = (0, 0, 0, 0, 0, 0);
            let mut outer = false;
            GCodeReader::new(&print.settings.config).parse_buffer(&gcode, |reader, line| {
                if let Some(role) = line.raw.strip_prefix(";TYPE:") {
                    outer = role == "Outer wall";
                    return;
                }
                let distance = f64::from(line.dist_xy(reader));
                if !outer || !line.extruding(reader) || distance <= orca_geometry::EPSILON {
                    return;
                }
                let y = f64::from(reader.position[Axis::Y as usize]);
                let next_y = f64::from(line.new_value(reader, Axis::Y));
                let speed = f64::from(line.new_value(reader, Axis::F));
                let (lo, hi) = (y.min(next_y), y.max(next_y));
                let e_per_mm = f64::from(line.dist(reader, Axis::E)) / distance;
                if hi < 0.35 {
                    band += 1;
                    band_fast += usize::from((speed - 10. * 60.).abs() > 1.);
                    if distance >= 0.5 {
                        in_band_e.push(e_per_mm);
                    }
                } else if slow == 4 && lo > 0.61 - 1e-3 && hi < 0.81 + 1e-3 {
                    step_2 += 1;
                    step_2_off += usize::from((speed - ramp_step_2 * 60.).abs() > 1.);
                } else if lo > 1.5 {
                    clear += 1;
                    clear_slow += usize::from((speed - 40. * 60.).abs() > 1.);
                    if distance >= 0.5 {
                        clear_e.push(e_per_mm);
                    }
                }
            });
            assert!(band > 20, "{seam}, {slow}: {band}");
            assert!(clear > 20, "{seam}, {slow}: {clear}");
            assert_eq!(band_fast, 0, "{seam}, {slow}");
            assert_eq!(clear_slow, 0, "{seam}, {slow}");
            if slow == 4 {
                assert!(step_2 > 10, "{seam}: {step_2}");
                assert_eq!(step_2_off, 0, "{seam}");
            }
            let median = |mut flows: Vec<f64>| {
                let mid = flows.len() / 2;
                *flows.select_nth_unstable_by(mid, f64::total_cmp).1
            };
            let ratio = median(in_band_e) / median(clear_e);
            assert!((ratio - 0.8).abs() <= ratio.abs().max(0.8) * 0.02, "{seam}, {slow}: {ratio}");
        }
    }
}

#[test]
fn supports_under_a_leading_overhang_reach_the_belt() {
    for (support_type, style) in [
        ("normal(auto)", "default"),
        ("tree(auto)", "default"),
        ("tree(auto)", "organic"),
        ("tree(auto)", "tree_hybrid"),
    ] {
        let mut config = settings(BELT_TEST);
        set_options(
            &mut config,
            &[
                ("enable_support", "1"),
                ("support_type", support_type),
                ("support_style", style),
                ("support_threshold_angle", "30"),
            ],
        );
        let mut mesh = its_make_cube(20., 20., 20.);
        let mut fin = its_make_cube(20., 20., 2.);
        fin.transform(
            orca_geometry::Transformation { matrix: [[1., 0., 0., 0.], [0., 1., 0., -20.], [0., -1., 1., 38.]] },
            false,
        );
        mesh.merge(&fin);
        let (lo, hi) = mesh
            .vertices()
            .iter()
            .map(|v| f64::from(v[1] + v[2]))
            .fold((f64::MAX, f64::MIN), |(lo, hi), value| (lo.min(value), hi.max(value)));
        let span = (hi - lo) / 2_f64.sqrt();
        let mut print = apply(mesh_model(mesh, [100., 100., 0.]), config, false);
        plate::process_valid(&mut print, 0).unwrap();
        let object = &print.objects[0];
        assert!(!object.layers.is_empty());
        let layers = object.layers.iter().filter(|layer| !layer.lslices.is_empty());
        assert!(layers.clone().count() as f64 * 0.2 > span - 0.6, "{support_type}, {style}");
        let floor =
            orca_supports::BeltFloor::new(&object.slicing, print.settings.config.belt_support_floor_offset).unwrap();
        let lowest = object
            .support_layers
            .iter()
            .filter(|layer| !layer.fills.entities.is_empty())
            .min_by(|a, b| a.print_z.total_cmp(&b.print_z))
            .unwrap();
        let under = lowest
            .fills
            .flatten(false)
            .entities
            .iter()
            .flat_map(|entity| entity.paths())
            .flat_map(|path| &path.polyline.points)
            .map(|p| floor.floor_z(p.xy()))
            .fold(f64::MAX, f64::min);
        let first_object_z = layers.clone().next().unwrap().print_z;
        assert!(lowest.print_z < first_object_z - 5., "{support_type}, {style}: {}", lowest.print_z);
        let delta = lowest.print_z - under;
        assert!(delta < 4. * 0.2 + orca_geometry::EPSILON, "{support_type}, {style}: {delta}");
        assert!(delta > -0.2 - orca_geometry::EPSILON, "{support_type}, {style}: {delta}");
    }
}

#[test]
fn changing_support_on_a_belt_purge_print_matches_a_fresh_slice() {
    let mut enabled = two_filaments(BELT_TEST);
    set_options(&mut enabled, &[("enable_belt_purge_tower", "1")]);
    set_options(&mut enabled, ORGANIC_SUPPORT);
    let mut disabled = enabled.clone();
    set_options(&mut disabled, &[("enable_support", "0")]);
    let model = |config: &DynamicConfig| {
        let mut model = overhang_model(1., [0.; 3]);
        model.objects[0].config.insert("extruder", Value::Int(1));
        let tower = add_cube(&mut model, "object.stl", 0.);
        tower.config.insert("extruder", Value::Int(2));
        let mut model = arranged(model, config);
        model.objects[1].config.insert("belt_purge_tower_object", Value::Bool(true));
        model
    };
    let mut fresh = apply(model(&enabled), enabled.clone(), false);
    assert!(fresh.has_belt_purge_tower());
    let reference = gcode_body(&process_and_export(&mut fresh).gcode);
    assert!(!reference.is_empty());
    let disabled_model = model(&disabled);
    let mut updated = apply(disabled_model.clone(), disabled, false);
    assert!(updated.has_belt_purge_tower());
    assert!(!process_and_export(&mut updated).gcode.is_empty());
    updated.apply(disabled_model, enabled).unwrap();
    assert!(gcode_body(&process_and_export(&mut updated).gcode) == reference);
}

#[test]
fn changing_walls_regenerates_support_paths_like_a_fresh_slice() {
    let mut mesh = its_make_cube(10., 24., 5.);
    for (size, at) in [([10., 24., 5.], [18., 0., 0.]), ([36., 18., 2.], [0., 0., 5.]), ([28., 2., 2.], [0., 22., 5.])]
    {
        let mut part = its_make_cube(size[0], size[1], size[2]);
        part.translate(at);
        mesh.merge(&part);
    }
    mesh.translate([80., 80., 0.]);
    let model = mesh_model(mesh, [0.; 3]);
    let support_paths = |print: &mut Print| {
        plate::process_valid(print, 0).unwrap();
        print.objects[0]
            .support_layers
            .iter()
            .map(|layer| {
                let contours: Vec<Vec<Point>> = layer
                    .fills
                    .flatten(false)
                    .entities
                    .iter()
                    .flat_map(|e| e.paths())
                    .map(|path| path.polyline.points.iter().map(|p| p.xy()).collect())
                    .collect();
                (layer.print_z, contours)
            })
            .collect::<Vec<_>>()
    };
    for (support, key, before, after) in [
        (&[("support_type", "tree(auto)"), ("max_bridge_length", "10")][..], "wall_loops", "2", "4"),
        (&[("support_type", "tree(auto)"), ("max_bridge_length", "10")][..], "bridge_line_width", "100%", "70%"),
        (
            &[("support_type", "tree(auto)"), ("support_style", "tree_hybrid"), ("max_bridge_length", "10")][..],
            "bridge_line_width",
            "100%",
            "70%",
        ),
        (&[("support_type", "normal(auto)"), ("bridge_no_support", "1")][..], "wall_loops", "2", "4"),
        (&[("support_type", "normal(auto)"), ("thick_bridges", "1")][..], "detect_overhang_wall", "1", "0"),
    ] {
        let mut config = settings(&[
            ("enable_support", "1"),
            ("layer_height", "0.2"),
            ("initial_layer_print_height", "0.2"),
            ("gcode_comments", "1"),
            (key, before),
        ]);
        set_options(&mut config, support);
        let mut updated = apply(model.clone(), config.clone(), false);
        let first = support_paths(&mut updated);
        set_options(&mut config, &[(key, after)]);
        updated.apply(model.clone(), config.clone()).unwrap();
        let again = support_paths(&mut updated);
        let expected = support_paths(&mut apply(model.clone(), config, false));
        assert!(expected != first, "{support:?}, {key}: {before} -> {after}");
        assert!(again == expected, "{support:?}, {key}: {before} -> {after}");
    }
}

#[test]
fn organic_support_blockers_follow_the_object_layers_above_a_raft() {
    use orca_supports::tree::{TreeModelVolumes, TreeSettings};

    let mut config = settings(&[
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("skirt_loops", "0"),
        ("raft_layers", "3"),
    ]);
    set_options(&mut config, ORGANIC_SUPPORT);
    let mut model = arranged(cube(), &config);
    let object = &mut model.objects[0];
    let [x, y, _] = object.volumes[0].transform.offset();
    let blocker = object.add_volume(its_make_cube(6., 6., 4.), ModelVolumeType::SupportBlocker);
    blocker.transform.set_offset([x + 20., y, 10.]);
    let at = blocker.transform.offset();

    let mut print = apply(model, config, false);
    plate::process_valid(&mut print, 0).unwrap();
    let object = &print.objects[0];
    let scale = print.settings.scale;
    let tree = TreeSettings::new(&print.settings.config, &object.config, &object.slicing, scale.scaled(1.), 0.5);
    let raft = tree.raft.len();
    assert!(raft >= 3);
    let blockers = orca_supports::Annotations::from_object(object, scale).blockers;
    let first = blockers.iter().position(|layer| !layer.is_empty()).unwrap();
    let last = blockers.iter().rposition(|layer| !layer.is_empty()).unwrap();
    assert!(last - first > raft);
    let [x, y, _] = object.trafo_sliced(scale).transform_point(at);
    let center = Point::new_scale(scale, x, y);
    let mut volumes = TreeModelVolumes::new(&tree, &object.layers, &blockers, &[]);
    let collision = volumes.collision(0, false);
    let collides = |layer: usize| collision[layer].iter().any(|polygon| polygon.contains(center, false));
    assert!(collides(raft + first));
    assert!(collides(raft + last));
    assert!(!collides(first));
    assert!(!collides(first + raft - 1));
    assert!(collides(last + 1));
    assert!(collides(last + raft));
}

#[path = "upstream_fff/perimeters.rs"]
mod perimeters;

#[path = "upstream_fff/fill.rs"]
mod fill;
#[path = "upstream_fff/gcodeprocessor.rs"]
mod gcodeprocessor;
#[path = "upstream_fff/multifilament.rs"]
mod multifilament;
#[path = "upstream_fff/skirt_brim.rs"]
mod skirt_brim;
#[path = "upstream_fff/tool_ordering.rs"]
mod tool_ordering;
#[path = "upstream_fff/wipe.rs"]
mod wipe;
#[path = "upstream_fff/wipe_tower.rs"]
mod wipe_tower;

#[path = "upstream_fff/extrusion_processor.rs"]
mod extrusion_processor;
#[path = "upstream_fff/gcodewriter.rs"]
mod gcodewriter;
