//! OrcaSlicer v2.5.5, tests/fff_print/test_wipe_tower.cpp. The placement clamp
//! is tested in crates/plates/src/tower.rs.
//!
//! Not applicable: the two cases that keep a decimal point in a comma-decimal
//! locale. Rust formats numbers without regard to the locale.

use super::multifilament::{multifilament_config, size_flush_to_nozzles};
use super::{
    DynamicConfig, Export, GCodeReader, Model, ModelVolumeType, Print, Value, apply, arranged, export, plate,
    set_options,
};
use orca_config::enums::{ConfigEnum, GCodeFlavor};
use orca_export::check;
use orca_export::plate::Plate;
use orca_gcode::{Axis, GCodeLine};
use orca_mesh::{IndexedTriangleSet, its_make_cube};
use orca_wipetower::{flush_planner_queue_command, limit_depth, sparse, wait_command};

type Overrides<'a> = &'a [&'a [(&'a str, &'a str)]];

fn config(filaments: usize, options: &[(&str, &str)]) -> DynamicConfig {
    let mut config = multifilament_config(filaments, options);
    set_options(&mut config, &[("gcode_comments", "1")]);
    config
}

fn add_object(model: &mut Model, mesh: IndexedTriangleSet, options: &[(&str, &str)]) {
    let object = model.add_object();
    object.name = "object.stl".into();
    object.add_volume(mesh, ModelVolumeType::ModelPart);
    object.add_instance(Default::default());
    let mut context = orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Disable);
    for &(key, value) in options {
        object.config.set_deserialize(key, value, &mut context).unwrap();
    }
}

fn model_of(meshes: Vec<IndexedTriangleSet>, overrides: Overrides) -> Model {
    let mut model = Model::default();
    for (i, mesh) in meshes.into_iter().enumerate() {
        add_object(&mut model, mesh, overrides.get(i).copied().unwrap_or_default());
    }
    model
}

/// The upstream `init_print` with a second `apply`.
fn prepare(model: Model, config: DynamicConfig) -> Print {
    let mut model = model;
    model.objects.iter_mut().for_each(|o| o.ensure_on_bed(false));
    let mut print = apply(model.clone(), config.clone(), false);
    print.apply(model, config).unwrap();
    print
}

/// Cubes of the given sizes, arranged as `init_print` does.
fn arranged_cubes(sizes: &[[f64; 3]], overrides: Overrides, config: DynamicConfig) -> Print {
    let meshes = sizes.iter().map(|&[x, y, z]| its_make_cube(x, y, z)).collect();
    prepare(arranged(model_of(meshes, overrides), &config), config)
}

/// Cubes of the given size at the given place, not arranged.
fn placed(cubes: &[([f64; 3], [f32; 2])], overrides: Overrides, config: DynamicConfig) -> Print {
    let meshes = cubes
        .iter()
        .map(|&([x, y, z], [at_x, at_y])| {
            let mut mesh = its_make_cube(x, y, z);
            mesh.translate([at_x, at_y, 0.]);
            mesh
        })
        .collect();
    prepare(model_of(meshes, overrides), config)
}

fn processed(print: &mut Print) -> (Plate, Export) {
    let plate = plate::process_valid(print, 0).unwrap();
    let export = export(print, &plate, 0).unwrap();
    (plate, export)
}

fn gcode(mut print: Print) -> String {
    processed(&mut print).1.gcode
}

fn cube10(config: DynamicConfig) -> Print {
    arranged_cubes(&[[10.; 3]], &[], config)
}

fn flavors() -> impl Iterator<Item = GCodeFlavor> {
    (0..).map_while(GCodeFlavor::from_i32)
}

#[test]
fn klipper_flushes_the_planner_queue_with_m400() {
    assert_eq!(flush_planner_queue_command(GCodeFlavor::Klipper), "M400\n");
}

#[test]
fn other_flavors_flush_the_planner_queue_with_a_zero_dwell() {
    assert!(flavors().count() > 5);
    for flavor in flavors().filter(|&f| f != GCodeFlavor::Klipper) {
        assert_eq!(flush_planner_queue_command(flavor), "G4 S0\n", "{flavor:?}");
    }
}

#[test]
fn klipper_waits_with_a_millisecond_dwell() {
    assert_eq!(wait_command(GCodeFlavor::Klipper, 1.5), "G4 P1500\n");
}

#[test]
fn other_flavors_wait_with_a_seconds_dwell() {
    for flavor in flavors().filter(|&f| f != GCodeFlavor::Klipper) {
        assert_eq!(wait_command(flavor, 1.5), "G4 S1.500\n", "{flavor:?}");
    }
}

/// The G-code inside each pair of wipe tower tags.
fn tower_regions(gcode: &str) -> String {
    let mut regions = String::new();
    let mut rest = gcode;
    while let Some(start) = rest.find(" WIPE_TOWER_START") {
        let Some(length) = rest[start..].find(" WIPE_TOWER_END") else { break };
        regions.push_str(&rest[start..start + length]);
        rest = &rest[start + length + 1..];
    }
    regions
}

const MARK: (&str, &str) = ("change_filament_gcode", "; TOOLCHANGE_MARK\n");

/// Walls on filament 2 and everything else on filament 1.
fn toolchange_config(flavor: &str, more: &[(&str, &str)]) -> DynamicConfig {
    let mut options = vec![
        ("sparse_infill_filament_id", "1"),
        ("internal_solid_filament_id", "1"),
        ("top_surface_filament_id", "1"),
        ("bottom_surface_filament_id", "1"),
        ("outer_wall_filament_id", "2"),
        ("inner_wall_filament_id", "2"),
        ("enable_prime_tower", "1"),
        ("wipe_tower_x", "50"),
        ("wipe_tower_y", "50"),
        ("layer_height", "0.3"),
        ("gcode_flavor", flavor),
    ];
    options.extend_from_slice(more);
    config(2, &options)
}

/// On Klipper the tower syncs only before a temperature command and, with
/// `sync_before_change`, once per tool change at the end of the unload.
fn m400_only_where_needed(gcode: &str, sync_before_change: bool) -> bool {
    let mut synced = false;
    let mut previous = "";
    for line in gcode.lines() {
        if previous == "M400" && !line.starts_with("M104") && !line.starts_with("M109") {
            if !sync_before_change || synced {
                return false;
            }
            synced = true;
        }
        if line.contains("; TOOLCHANGE_MARK") {
            if sync_before_change && !synced {
                return false;
            }
            synced = false;
        }
        previous = line;
    }
    true
}

/// Cooldowns that close a tower region. 0 if any of them is synced.
fn unsynced_interface_cooldowns(tower: &str) -> usize {
    let next_region = "; WIPE_TOWER_START";
    let mut cooldowns = 0;
    for (at, _) in tower.match_indices("\nM104 ") {
        let Some(end) = tower[at + 1..].find('\n') else { continue };
        let after = &tower[at + 1 + end + 1..];
        if after != ";" && !after.starts_with(next_region) {
            continue;
        }
        if tower[..at].ends_with("M400") {
            return 0;
        }
        cooldowns += 1;
    }
    cooldowns
}

fn sliced_tower(config: DynamicConfig) -> String {
    let tower = tower_regions(&gcode(cube10(config)));
    assert!(!tower.is_empty());
    assert!(!tower.contains("\nG1 Y"));
    tower
}

#[test]
fn toolchange_planner_flush_follows_the_gcode_flavor() {
    for tower_type in ["type1", "type2"] {
        let tower = sliced_tower(toolchange_config("klipper", &[("wipe_tower_type", tower_type), MARK]));
        assert!(!tower.contains("G4 S0"), "{tower_type}");
        assert!(m400_only_where_needed(&tower, tower_type == "type2"), "{tower_type}");
    }
    let tower = sliced_tower(toolchange_config("marlin", &[]));
    assert!(tower.contains("G4 S0"));
    assert!(!tower.contains("M400"));

    let tower = sliced_tower(toolchange_config("klipper", &[("single_extruder_multi_material", "1"), MARK]));
    assert!(tower.contains("M400\nM104"));
    assert!(m400_only_where_needed(&tower, true));

    let tower = sliced_tower(toolchange_config(
        "klipper",
        &[("enable_tower_interface_features", "1"), ("nozzle_temperature_range_high", "250,250"), MARK],
    ));
    assert!(m400_only_where_needed(&tower, true));
    assert!(unsynced_interface_cooldowns(&tower) > 0);
}

#[test]
fn klipper_acceleration_and_accel_to_decel_are_set_on_one_line() {
    let config = toolchange_config(
        "klipper",
        &[
            ("wipe_tower_type", "type1"),
            ("accel_to_decel_enable", "1"),
            ("accel_to_decel_factor", "50%"),
            ("default_acceleration", "1000"),
            ("travel_acceleration", "2000"),
            ("machine_max_acceleration_extruding", "5000"),
        ],
    );
    let tower = tower_regions(&gcode(cube10(config)));
    assert!(tower.contains("SET_VELOCITY_LIMIT ACCEL="));
    assert!(tower.contains(" MINIMUM_CRUISE_RATIO=0.5\n"));
    assert!(!tower.contains("SET_VELOCITY_LIMIT ACCEL_TO_DECEL") && !tower.contains("M204"));
}

/// The settings of the upstream estimate cases.
fn estimate_config(wall: &str, filaments: usize, more: &[(&str, &str)]) -> DynamicConfig {
    let mut options = vec![
        ("outer_wall_filament_id", if filaments == 2 { "2" } else { "1" }),
        ("enable_prime_tower", "1"),
        ("wipe_tower_wall_type", wall),
        ("prime_tower_width", "50"),
        ("prime_volume", "100"),
        ("prime_tower_infill_gap", "100%"),
        ("prime_tower_brim_width", "3"),
        ("purge_in_prime_tower", "0"),
        ("single_extruder_multi_material", "0"),
        ("timelapse_type", "0"),
        ("layer_height", "0.2"),
        ("enable_wrapping_detection", "0"),
        ("raft_layers", "0"),
    ];
    options.extend_from_slice(more);
    config(filaments, &options)
}

const SECOND: Overrides<'static> = &[&[], &[("extruder", "2")]];

fn type1_tower_filament(prime: &str, filament_prime: &str) -> f64 {
    let config = estimate_config(
        "rectangle",
        2,
        &[
            ("wipe_tower_type", "type1"),
            ("prime_volume", prime),
            ("filament_prime_volume", filament_prime),
            ("wipe_tower_x", "120"),
            ("wipe_tower_y", "120"),
        ],
    );
    let gcode = gcode(arranged_cubes(&[[20.; 3]; 2], SECOND, config));
    let (mut extruded, mut in_tower) = (0., false);
    GCodeReader::new(&Default::default()).parse_buffer(&gcode, |reader, line| {
        let raw = line.raw.as_ref();
        if raw.starts_with(";TYPE:") || raw.starts_with("; FEATURE: ") {
            in_tower = raw.contains("Prime tower");
        } else if in_tower && line.extruding(reader) {
            extruded += f64::from(line.dist(reader, Axis::E));
        }
    });
    extruded
}

#[test]
fn type_1_tower_purges_the_prime_volume_of_each_filament() {
    let reference = type1_tower_filament("45", "45,45");
    assert!(reference > 0.);
    for prime in ["5", "60"] {
        let other = type1_tower_filament(prime, "45,45");
        assert!((other - reference).abs() <= 1e-6 * reference, "{prime}: {other} {reference}");
    }
    assert!(type1_tower_filament("45", "15,15") < reference);
}

#[test]
fn tower_is_sized_for_the_thinnest_layer_of_any_object() {
    let config = estimate_config("rectangle", 2, &[]);
    let print = arranged_cubes(&[[20.; 3]; 2], &[&[], &[("layer_height", "0.1")]], config);
    assert!(limit_depth(20.) < 10.);
    let depth = print.estimated_tower_footprint().depth as f32;
    assert!((depth - 20.).abs() <= 1e-4, "{depth}");
}

#[test]
fn validation_is_given_the_towers_effective_width() {
    let print = arranged_cubes(&[[20.; 3]], &[], estimate_config("rectangle", 2, &[]));
    let tower = print.estimated_tower_footprint();
    assert!((tower.width - 50.).abs() <= 1e-4);
    assert!(tower.depth < tower.width);
    let print = arranged_cubes(&[[20.; 3]], &[], estimate_config("rib", 2, &[]));
    let tower = print.estimated_tower_footprint();
    assert!((tower.width - tower.depth).abs() <= 1e-4);
    assert!(tower.width > 0.);
}

#[test]
fn generating_the_tower_keeps_its_reported_width_current() {
    let mut print = cube10(toolchange_config("marlin", &[]));
    assert!(print.estimated_tower_footprint().width > 0.);
    let plate = plate::process_valid(&mut print, 0).unwrap();
    let data = &plate.tower.as_ref().expect("a tower").data;
    assert!(data.width > 0.);
    assert!(data.width < 50.);
    assert!(data.width <= data.depth + 1e-4);
}

#[test]
fn single_filament_plate_reserves_a_tower_only_when_one_is_printed() {
    let single = |more: &[(&str, &str)]| arranged_cubes(&[[20.; 3]], &[], estimate_config("rib", 1, more));
    let print = single(&[]);
    assert!(!print.settings.has_wipe_tower());
    assert!(print.estimated_tower_footprint().depth.abs() <= 1e-6);

    let print = single(&[("raft_layers", "3")]);
    assert!(!print.settings.config.enable_prime_tower);
    assert!(!print.settings.has_wipe_tower());
    assert!(print.estimated_tower_footprint().depth.abs() <= 1e-6);

    let print = single(&[("timelapse_type", "1")]);
    assert!(print.settings.has_wipe_tower());
    assert!(print.estimated_tower_footprint().depth > 0.);
}

fn sparse_run_config(height: &str, max: &str, combine: bool) -> DynamicConfig {
    config(
        2,
        &[
            ("top_surface_filament_id", "2"),
            ("enable_prime_tower", "1"),
            ("wipe_tower_x", "50"),
            ("wipe_tower_y", "50"),
            ("prime_tower_width", "35"),
            ("min_layer_height", "0.08"),
            ("single_extruder_multi_material", "1"),
            ("timelapse_type", "0"),
            ("enable_wrapping_detection", "0"),
            ("raft_layers", "0"),
            ("layer_height", height),
            ("initial_layer_print_height", height),
            ("max_layer_height", max),
            ("wipe_tower_sparse_layers_combination", if combine { "1" } else { "0" }),
        ],
    )
}

struct SparseRun {
    planned: usize,
    sparse: usize,
    folded: usize,
    tallest: f32,
    height: f32,
    gcode: String,
}

fn sparse_run(config: DynamicConfig) -> SparseRun {
    let mut print = cube10(config);
    let (plate, export) = processed(&mut print);
    let mut run = SparseRun { planned: 0, sparse: 0, folded: 0, tallest: 0., height: 0., gcode: export.gcode };
    for layer in &plate.tower.expect("a tower").data.layers {
        if layer.is_empty() {
            continue;
        }
        run.planned += 1;
        run.sparse += usize::from(sparse(layer));
        if layer[0].combined_away {
            run.folded += 1;
        } else {
            run.tallest = run.tallest.max(layer[0].layer_height);
            run.height += layer[0].layer_height;
        }
    }
    run
}

#[test]
fn combining_sparse_layers_folds_a_run_into_whole_layers() {
    let plain = sparse_run(sparse_run_config("0.1", "0.32", false));
    let combined = sparse_run(sparse_run_config("0.1", "0.32", true));
    assert_eq!(plain.planned, combined.planned);
    assert!(plain.sparse > 10);
    assert_eq!(plain.folded, 0);
    assert!((plain.tallest - 0.1).abs() <= 1e-4);
    assert!(combined.folded > 0);
    assert!((combined.tallest - 0.3).abs() <= 1e-4);
    assert!(combined.folded <= plain.sparse);
    assert!(combined.folded >= plain.sparse / 2);
    assert!((combined.height - plain.height).abs() <= 1e-3, "{} {}", combined.height, plain.height);
}

#[test]
fn run_too_thin_to_reach_the_layer_height_is_left_alone() {
    let plain = sparse_run(sparse_run_config("0.2", "0.32", false));
    let combined = sparse_run(sparse_run_config("0.2", "0.32", true));
    assert!(plain.sparse > 10);
    assert_eq!(combined.folded, 0);
    assert_eq!(combined.planned, plain.planned);
    assert!((combined.tallest - 0.2).abs() <= 1e-4);
}

#[test]
fn merged_tower_layer_declares_its_own_height_to_the_processor() {
    let plain = sparse_run(sparse_run_config("0.2", "0.42", false));
    let combined = sparse_run(sparse_run_config("0.2", "0.42", true));
    assert!(combined.folded > 0);
    assert!((combined.tallest - 0.4).abs() <= 1e-4);
    // The printer is not a Bambu Lab one, so its processor reads ";HEIGHT:".
    let tags = |gcode: &str| gcode.matches(";HEIGHT:0.4\n").count();
    assert_eq!(tags(&combined.gcode) - tags(&plain.gcode), combined.folded);
}

/// Filament 2 for the lowest 2 mm of a 10 mm cube only, so the tower stops
/// well below the top of the object.
fn short_tower(ramming: bool, more: &[(&str, &str)]) -> (Plate, Export) {
    let flag = if ramming { "1" } else { "0" };
    let mut options = vec![
        ("enable_prime_tower", "1"),
        ("wipe_tower_x", "50"),
        ("wipe_tower_y", "50"),
        ("layer_height", "0.3"),
        ("gcode_flavor", "marlin"),
        ("single_extruder_multi_material", flag),
        ("enable_filament_ramming", flag),
        ("purge_in_prime_tower", "1"),
    ];
    options.extend_from_slice(more);
    let config = config(2, &options);
    let mut model = model_of(vec![its_make_cube(10., 10., 10.)], &[]);
    let mut range = orca_config::DynamicConfig::default();
    range.insert("extruder", Value::Int(2));
    range.insert("layer_height", Value::Float(0.3));
    model.objects[0].layer_config_ranges.insert([0f64.into(), 2f64.into()], range);
    let mut print = prepare(arranged(model, &config), config);
    processed(&mut print)
}

#[test]
fn final_unload_ramming_prints_when_the_tower_stops_before_the_last_layer() {
    let (plate, export) = short_tower(true, &[]);
    assert_eq!(plate.tools.layers.last().unwrap().wipe_tower_partitions, 0);
    let g = &export.gcode;
    let ramming: Vec<_> = g.match_indices("Ramming start").map(|(i, _)| i).collect();
    assert_eq!(ramming.len(), 2);
    let comment = g.rfind(";Z:").expect("a layer comment");
    assert!(comment < ramming[1]);
    let top: f32 = g[comment + 3..].lines().next().unwrap().parse().unwrap();
    let (mut lowest, mut at_top) = (f32::MAX, false);
    GCodeReader::new(&Default::default()).parse_buffer(g, |reader, line| {
        if line.raw.starts_with(";Z:") {
            (lowest, at_top) = (f32::MAX, false);
        } else {
            at_top = at_top || reader.position[2] >= top - 1e-4;
            if at_top {
                lowest = lowest.min(reader.position[2]);
            }
        }
    });
    assert!(at_top);
    assert!(lowest >= top - 1e-4, "{lowest} is below {top}");
}

fn assert_no_final_unload(run: (Plate, Export)) {
    let (plate, _) = run;
    assert_eq!(plate.tools.layers.last().unwrap().wipe_tower_partitions, 0);
    // Upstream keeps an empty result where the port keeps none; neither prints.
    let purge = plate.tower.expect("a tower").data.final_purge.map(|p| p.gcode).unwrap_or_default();
    assert!(purge.is_empty(), "{purge}");
}

#[test]
fn no_final_unload_when_the_tower_stops_short_and_nothing_rams() {
    assert_no_final_unload(short_tower(false, &[]));
}

#[test]
fn no_final_unload_for_a_short_tower_when_a_toolchangers_last_filament_rams() {
    assert_no_final_unload(short_tower(false, &[("filament_multitool_ramming", "1,1")]));
}

#[test]
fn tower_printed_without_a_tool_change_is_validated_against_the_bed() {
    let config = estimate_config(
        "rectangle",
        1,
        &[
            ("enable_wrapping_detection", "1"),
            ("wrapping_exclude_area", "180x180,190x180,190x190,180x190"),
            ("wipe_tower_x", "500"),
            ("wipe_tower_y", "500"),
            ("use_relative_e_distances", "0"),
        ],
    );
    let print = arranged_cubes(&[[20.; 3]], &[], config);
    assert_eq!(print.filaments(true).len(), 1);
    assert!(print.settings.has_wipe_tower());
    assert!(print.estimated_tower_footprint().depth > 0.);
    let error = print.validate().error.expect("an error").message;
    assert!(error.contains("printable area"), "{error}");
}

fn two_nozzles(config: &mut DynamicConfig) {
    config.set_num_extruders(2).unwrap();
    set_options(
        config,
        &[
            ("nozzle_diameter", "0.4,0.4"),
            ("printer_extruder_id", "1,2"),
            ("printer_extruder_variant", "Direct Drive Standard;Direct Drive Standard"),
            ("extruder_printable_height", "0,0"),
            ("filament_map_mode", "Manual"),
        ],
    );
}

fn validate_on_two_areas(left_max: u32, right_min: u32, filaments: usize) -> String {
    let mut config = estimate_config("rectangle", filaments, &[]);
    two_nozzles(&mut config);
    let areas = format!(
        "0x0,{left_max}x0,{left_max}x200,0x200#{right_min}x0,200x0,200x200,{right_min}x200"
    );
    set_options(
        &mut config,
        &[
            ("printable_area", "0x0,200x0,200x200,0x200"),
            ("filament_map", if filaments == 2 { "1,2" } else { "1" }),
            ("wipe_tower_x", "30"),
            ("wipe_tower_y", "150"),
            ("layer_change_gcode", "G92 E0\n"),
            ("extruder_printable_area", &areas),
        ],
    );
    size_flush_to_nozzles(&mut config, filaments, 2);
    let print = placed(&[([20.; 3], [20., 20.])], &[], config);
    assert_eq!(print.settings.has_wipe_tower(), filaments == 2);
    print.validate().error.map_or_else(String::new, |e| e.message)
}

#[test]
fn prime_tower_is_rejected_when_the_extruders_share_no_area() {
    assert_eq!(validate_on_two_areas(150, 10, 2), "");
    assert!(validate_on_two_areas(150, 120, 2).contains("partially outside"));
    let error = validate_on_two_areas(100, 100, 2);
    assert!(error.contains("share no common area"), "{error}");
    assert!(!error.contains("partially outside"));
    assert_eq!(validate_on_two_areas(100, 100, 1), "");
}

#[test]
fn only_a_cone_wall_gives_the_tower_a_stabilization_cone() {
    for wall in ["rectangle", "rib", "cone"] {
        let config = estimate_config(
            wall,
            2,
            &[
                ("wipe_tower_type", "type2"),
                ("wipe_tower_cone_angle", "30"),
                ("wipe_tower_x", "30"),
                ("wipe_tower_y", "80"),
                ("layer_height", "0.3"),
            ],
        );
        let plate_max_y = 62.;
        let mut print =
            placed(&[([20., 20., 120.], [150., 150.]), ([30., 32., 2.], [40., 30.])], &[], config);
        let (plate, _) = processed(&mut print);
        assert!(plate.tower.is_some());
        let [_, a, _, b] = orca_export::summary::tower_footprint(&print, &plate).expect("a footprint");
        let conflict = check::conflict(&print, &plate).is_some();
        if wall == "cone" {
            assert!(a.min(b) < plate_max_y, "{a} {b}");
            assert!(conflict);
        } else {
            assert!(a.min(b) > plate_max_y, "{wall}: {a} {b}");
            assert!(!conflict, "{wall}");
        }
    }
}

#[test]
fn without_sparse_layers_the_change_starts_at_the_tallest_printed_layer() {
    for tower_type in ["type1", "type2"] {
        for two in [false, true] {
            for custom_macro in [true, false] {
                let mut config = config(
                    2,
                    &[
                        ("top_surface_filament_id", "2"),
                        ("enable_prime_tower", "1"),
                        ("wipe_tower_type", tower_type),
                        ("wipe_tower_no_sparse_layers", "1"),
                        ("wipe_tower_x", "30"),
                        ("wipe_tower_y", "30"),
                        ("layer_height", "0.2"),
                        ("change_filament_gcode", if custom_macro { "; TOOLCHANGE_MARK\n" } else { "" }),
                        ("timelapse_type", "0"),
                        ("enable_wrapping_detection", "0"),
                        ("raft_layers", "0"),
                    ],
                );
                if two {
                    two_nozzles(&mut config);
                    set_options(
                        &mut config,
                        &[("single_extruder_multi_material", "0"), ("filament_map", "1,2")],
                    );
                    size_flush_to_nozzles(&mut config, 2, 2);
                }
                let cubes = [([10., 10., 10.], [120., 120.]), ([10., 10., 2.], [150., 120.])];
                let gcode = gcode(placed(&cubes, &[], config));
                let name = format!("{tower_type} {two} {custom_macro}");
                check_lifts(&gcode, !custom_macro && !two, &name);
            }
        }
    }
}

fn tool_command(raw: &str) -> bool {
    raw.len() > 1 && raw.starts_with('T') && raw.as_bytes()[1].is_ascii_digit()
}

fn moves_in_xy(line: &GCodeLine<'_>) -> bool {
    line.has(Axis::X) || line.has(Axis::Y)
}

fn check_lifts(gcode: &str, stays_down: bool, name: &str) {
    let (short, tall) = (2f32, 10f32);
    let mut changes = Vec::new();
    let mut tower = Vec::new();
    let (mut object_z, mut in_tower, mut lifts) = (0f32, false, 0);
    GCodeReader::new(&Default::default()).parse_buffer(gcode, |reader, line| {
        let raw = line.raw.as_ref();
        let z = reader.position[2];
        if raw.starts_with(";TYPE:") || raw.starts_with("; FEATURE: ") {
            in_tower = raw.contains("Prime tower");
        } else if line.extruding(reader) && moves_in_xy(line) {
            if !in_tower {
                object_z = object_z.max(z);
            } else if object_z > short + 1e-4 && z <= tall + 1e-4 {
                tower.push((z, object_z));
            }
        } else if raw.contains("; TOOLCHANGE_MARK") || tool_command(raw) {
            changes.push((z, object_z));
        }
        if raw.contains("Restore layer Z before toolchange") {
            lifts += 1;
        }
    });
    if stays_down {
        assert_eq!(lifts, 0, "{name}");
    } else {
        let above: Vec<_> = changes.iter().filter(|c| c.1 > short + 1e-4).collect();
        for &&(z, printed) in &above {
            assert!(z >= printed - 1e-4, "{name}: change at {z}, printed up to {printed}");
        }
        assert!(!above.is_empty(), "{name}");
    }
    assert!(!tower.is_empty(), "{name}");
    for (z, printed) in tower {
        assert!(z < printed - 1e-4, "{name}: tower at {z}, printed up to {printed}");
    }
}

/// Two cubes at 0.2 mm layers with precise Z height, which moves the last
/// layers of the shorter one off the grid.
fn precise_z_pair(
    mut config: DynamicConfig,
    tower_type: &str,
    short: f64,
    overrides: Overrides,
) -> (Print, Plate, String) {
    set_options(
        &mut config,
        &[("precise_z_height", "1"), ("wipe_tower_type", tower_type), ("wipe_tower_x", "130"), ("wipe_tower_y", "140")],
    );
    let mut print = arranged_cubes(&[[20.; 3], [20., 20., short]], overrides, config);
    assert!(print.settings.has_wipe_tower());
    let (plate, export) = processed(&mut print);
    assert!(!export.gcode.is_empty());
    (print, plate, export.gcode)
}

fn joined_layers(plate: &Plate) -> usize {
    plate.tools.layers.iter().filter(|l| l.joins_wipe_tower_layer_below()).count()
}

#[test]
fn layer_below_the_minimum_height_prints_its_changes_on_the_tower_layer_below() {
    for tower_type in ["type1", "type2"] {
        for short in [10.004, 10.15] {
            let config = estimate_config("rectangle", 2, &[("min_layer_height", "0.07")]);
            let (print, plate, out) = precise_z_pair(config, tower_type, short, &[]);
            let name = format!("{tower_type} {short}");
            assert!(joined_layers(&plate) > 0, "{name}");
            let mut tower_z = Vec::new();
            for layer in &plate.tools.layers {
                if layer.joins_wipe_tower_layer_below() {
                    assert!(layer.print_z - layer.wipe_tower_print_z < 0.07, "{name}");
                } else if layer.has_wipe_tower {
                    tower_z.push(layer.print_z as f32);
                }
            }
            assert!(plate.tower.as_ref().unwrap().data.depth < 30., "{name}");

            let (mut in_tower, mut zs) = (false, Vec::new());
            GCodeReader::new(&Default::default()).parse_buffer(&out, |reader, line| {
                let raw = line.raw.as_ref();
                if raw.starts_with(";TYPE:") || raw.starts_with("; FEATURE: ") {
                    in_tower = raw.contains("Prime tower");
                } else if in_tower && line.extruding(reader) && moves_in_xy(line) {
                    zs.push(reader.position[2]);
                }
            });
            assert!(!zs.is_empty(), "{name}");
            let off = zs.iter().filter(|&&z| tower_z.iter().all(|&t| (z - t).abs() >= 0.002)).count();
            assert_eq!(off, 0, "{name}");

            let [a, b, c, d] = orca_export::summary::tower_footprint(&print, &plate).expect("a footprint");
            let (xs, ys) = ((a.min(c) - 5.)..=(a.max(c) + 5.), (b.min(d) - 5.)..=(b.max(d) + 5.));
            let (mut descents, mut off_tower, mut layer_z) = (0, 0, 0f32);
            GCodeReader::new(&Default::default()).parse_buffer(&out, |reader, line| {
                let raw = line.raw.as_ref();
                if let Some(z) = raw.strip_prefix(";Z:") {
                    layer_z = z.parse().unwrap();
                } else if line.has(Axis::Z) && !moves_in_xy(line) && line.value(Axis::Z) < layer_z - 1e-3 {
                    descents += 1;
                    let [x, y] = [reader.position[0], reader.position[1]].map(f64::from);
                    off_tower += usize::from(!(xs.contains(&x) && ys.contains(&y)));
                }
            });
            assert!(descents > 0, "{name}");
            assert_eq!(off_tower, 0, "{name}");
        }
    }
}

#[test]
fn layers_at_the_minimum_layer_height_keep_their_own_tower_layers() {
    for tower_type in ["type1", "type2"] {
        let config = estimate_config(
            "rectangle",
            2,
            &[
                ("layer_height", "0.08"),
                ("min_layer_height", "0.08"),
                ("wipe_tower_type", tower_type),
                ("wipe_tower_x", "130"),
                ("wipe_tower_y", "140"),
            ],
        );
        let mut print = arranged_cubes(&[[20.; 3]], &[], config);
        assert!(print.settings.has_wipe_tower());
        let (plate, _) = processed(&mut print);
        assert_eq!(joined_layers(&plate), 0, "{tower_type}");
    }
}

#[test]
fn joined_layer_that_keeps_its_filament_leaves_finishing_to_the_one_that_changed() {
    for tower_type in ["type1", "type2"] {
        for filament in ["1", "2"] {
            let own = [
                "extruder",
                "outer_wall_filament_id",
                "inner_wall_filament_id",
                "sparse_infill_filament_id",
                "internal_solid_filament_id",
                "top_surface_filament_id",
                "bottom_surface_filament_id",
            ]
            .map(|key| (key, filament));
            let config = estimate_config("rectangle", 2, &[]);
            let (_, plate, _) = precise_z_pair(config, tower_type, 10.004, &[&[], &own]);
            let (mut keeps, mut last) = (0, None);
            for layer in &plate.tools.layers {
                if layer.joins_wipe_tower_layer_below()
                    && layer.extruders.len() == 1
                    && layer.extruders.first() == last.as_ref()
                {
                    keeps += 1;
                }
                if let Some(&e) = layer.extruders.last() {
                    last = Some(e);
                }
            }
            assert!(keeps > 0, "{tower_type} {filament}");
        }
    }
}

#[test]
fn smooth_timelapse_prints_each_tower_wall_once_when_a_layer_joins_it() {
    let config = estimate_config("rectangle", 1, &[("timelapse_type", "1")]);
    let (_, plate, _) = precise_z_pair(config, "type1", 10.004, &[]);
    assert!(joined_layers(&plate) > 0);
}

#[test]
fn travel_to_the_type_1_tower_keeps_the_axis_the_change_gcode_does_not_move() {
    let config = config(
        2,
        &[
            ("enable_prime_tower", "1"),
            ("wipe_tower_type", "type1"),
            ("wipe_tower_wall_type", "rectangle"),
            ("prime_tower_width", "40"),
            ("prime_tower_brim_width", "3"),
            ("prime_volume", "45"),
            ("prime_tower_skip_points", "1"),
            ("wipe_tower_x", "80"),
            ("wipe_tower_y", "60"),
            ("layer_height", "0.2"),
            ("change_filament_gcode", "G1 Y190 F18000\n"),
            ("enable_arc_fitting", "0"),
            ("timelapse_type", "0"),
            ("enable_wrapping_detection", "0"),
            ("raft_layers", "0"),
        ],
    );
    let cubes = [([10., 10., 1.], [87., 105.]), ([10., 10., 1.], [87., 125.])];
    let gcode = gcode(placed(&cubes, &[&[("extruder", "1")], &[("extruder", "2")]], config));

    let mut changes: Vec<([f64; 2], Vec<[f64; 2]>)> = Vec::new();
    let (mut position, mut in_route) = ([0.; 2], false);
    GCodeReader::new(&Default::default()).parse_buffer(&gcode, |_, line| {
        let raw = line.raw.as_ref();
        if raw == "G1 Y190 F18000" {
            position[1] = 190.;
            changes.push((position, vec![]));
            in_route = true;
        } else if raw.starts_with("; CP_TOOLCHANGE") {
            in_route = false;
        } else if raw.starts_with(";LAYER_CHANGE") || raw.starts_with(";TYPE:") {
            if in_route {
                changes.pop();
            }
            in_route = false;
        } else if matches!(line.cmd(), "G0" | "G1") && moves_in_xy(line) {
            for (i, axis) in [Axis::X, Axis::Y].into_iter().enumerate() {
                if line.has(axis) {
                    position[i] = line.value(axis).into();
                }
            }
            if in_route {
                changes.last_mut().unwrap().1.push(position);
            }
        }
    });
    assert!(changes.len() > 1);
    for (head, route) in changes {
        assert!(route.len() >= 2, "{head:?} {route:?}");
        let end = *route.last().unwrap();
        let mut on_side = route.len() - 1;
        while on_side > 0 && (route[on_side - 1][1] - end[1]).abs() < 1e-4 {
            on_side -= 1;
        }
        assert!(on_side >= 2, "{head:?} {route:?}");
        let to_side = [route[on_side][0] - head[0], route[on_side][1] - head[1]];
        let first = [route[0][0] - head[0], route[0][1] - head[1]];
        let off = (to_side[0] * first[1] - to_side[1] * first[0]).abs() / to_side[0].hypot(to_side[1]);
        assert!(off < 1., "{off}: {head:?} {route:?}");
    }
}

fn arrival_config(semm: bool, ramming: bool, firmware: bool) -> DynamicConfig {
    let flag = |b: bool| if b { "1" } else { "0" };
    toolchange_config(
        "marlin",
        &[
            ("wipe_tower_type", "type2"),
            ("single_extruder_multi_material", flag(semm)),
            ("enable_filament_ramming", flag(semm && ramming)),
            ("filament_multitool_ramming", if !semm && ramming { "1,1" } else { "0,0" }),
            ("tool_change_on_wipe_tower", "1"),
            ("use_firmware_retraction", flag(firmware)),
            MARK,
        ],
    )
}

/// For each filament change, the E-only moves from the arrival at the tower to
/// the change.
fn e_moves_from_arrival_to_change(gcode: &str) -> Vec<Vec<f32>> {
    let mut changes = Vec::new();
    let mut moves = Vec::new();
    let mut arrived = false;
    GCodeReader::new(&Default::default()).parse_buffer(gcode, |reader, line| {
        let raw = line.raw.as_ref();
        if raw.contains("Travel to a Wipe Tower") {
            arrived = true;
            moves.clear();
        } else if !arrived {
        } else if raw.starts_with("; TOOLCHANGE_MARK") {
            changes.push(std::mem::take(&mut moves));
            arrived = false;
        } else if raw.starts_with(";LAYER_CHANGE") {
            arrived = false;
        } else if line.cmd() == "G10" {
            moves.push(-1.);
        } else if line.cmd() == "G11" {
            moves.push(1.);
        } else if matches!(line.cmd(), "G0" | "G1") && line.has(Axis::E) && !moves_in_xy(line) {
            moves.push(line.dist(reader, Axis::E));
        }
    });
    changes
}

fn primes(moves: &[f32]) -> bool {
    moves.iter().any(|&e| e > 0.)
}

fn primes_first(moves: &[f32]) -> bool {
    moves.first().is_some_and(|&e| e > 0.)
}

/// The first line where a filament is primed past where it was retracted from,
/// retracted past `max`, or extruded while retracted.
fn first_unbalanced_retraction(gcode: &str, max: f32, per_tool: bool) -> String {
    let mut unbalanced = String::new();
    let mut retracted = [0f32; 10];
    let mut tool = 0;
    GCodeReader::new(&Default::default()).parse_buffer(gcode, |reader, line| {
        let raw = line.raw.as_ref();
        if per_tool && tool_command(raw) {
            tool = usize::from(raw.as_bytes()[1] - b'0');
            return;
        }
        let e = match line.cmd() {
            "G10" => -1.,
            "G11" => 1.,
            "G0" | "G1" if line.has(Axis::E) => line.dist(reader, Axis::E),
            _ => return,
        };
        let extrudes = e > 0. && moves_in_xy(line);
        if !extrudes {
            retracted[tool] -= e;
        }
        let r = retracted[tool];
        if unbalanced.is_empty() && (r < -1e-3 || r > max + 1e-3 || extrudes && r > 1e-3) {
            unbalanced = raw.to_owned();
        }
    });
    unbalanced
}

#[test]
fn type_2_change_without_ramming_leaves_the_filament_retracted_until_the_change() {
    for semm in [false, true] {
        for firmware in [false, true] {
            let gcode = gcode(cube10(arrival_config(semm, false, firmware)));
            let changes = e_moves_from_arrival_to_change(&gcode);
            assert!(changes.len() > 10);
            assert!(!changes.iter().any(|m| primes(m)), "{semm} {firmware}");
            let max = if firmware { 1. } else { 10. };
            assert_eq!(first_unbalanced_retraction(&gcode, max, !semm), "", "{semm} {firmware}");
        }
    }
}

#[test]
fn type_2_change_that_rams_primes_the_filament_on_arrival() {
    for semm in [false, true] {
        let changes = e_moves_from_arrival_to_change(&gcode(cube10(arrival_config(semm, true, false))));
        assert!(changes.len() > 10);
        assert!(changes.iter().all(|m| primes_first(m)), "{semm}");
    }
}

#[test]
fn without_sparse_layers_the_head_goes_down_retracted() {
    for ramming in [false, true] {
        let config = config(
            2,
            &[
                ("top_surface_filament_id", "2"),
                ("enable_prime_tower", "1"),
                ("wipe_tower_type", "type2"),
                ("wipe_tower_no_sparse_layers", "1"),
                ("wipe_tower_x", "30"),
                ("wipe_tower_y", "30"),
                ("layer_height", "0.2"),
                ("single_extruder_multi_material", "0"),
                ("filament_multitool_ramming", if ramming { "1,1" } else { "0,0" }),
                ("tool_change_on_wipe_tower", "1"),
                MARK,
                ("timelapse_type", "0"),
                ("enable_wrapping_detection", "0"),
                ("raft_layers", "0"),
            ],
        );
        let cubes = [([10., 10., 10.], [120., 120.]), ([10., 10., 2.], [150., 120.])];
        let gcode = gcode(placed(&cubes, &[], config));
        let changes = e_moves_from_arrival_to_change(&gcode);
        assert!(!changes.is_empty());
        if ramming {
            assert!(changes.iter().all(|m| primes_first(m)));
        } else {
            assert!(!changes.iter().any(|m| primes(m)));
        }

        let (short, tall) = (2f32, 10f32);
        let (mut layer_z, mut object_z) = (0f32, 0f32);
        let mut retracted = [0f32; 2];
        let (mut tool, mut in_tower, mut approaching) = (0, false, false);
        let (mut descents, mut primed_descents, mut off_layer) = (0, 0, 0);
        let mut tower = Vec::new();
        GCodeReader::new(&Default::default()).parse_buffer(&gcode, |reader, line| {
            let raw = line.raw.as_ref();
            if let Some(z) = raw.strip_prefix(";Z:") {
                layer_z = z.parse().unwrap();
            } else if raw.starts_with(";TYPE:") || raw.starts_with("; FEATURE: ") {
                in_tower = raw.contains("Prime tower");
            } else if raw.contains("Travel to a Wipe Tower") {
                approaching = true;
            } else if ["T0", "T1"].iter().any(|t| raw == *t || raw.starts_with(&format!("{t} "))) {
                tool = usize::from(raw.as_bytes()[1] - b'0');
            } else if raw.starts_with("; TOOLCHANGE_MARK") {
                approaching = false;
            }
            if !matches!(line.cmd(), "G0" | "G1") {
                return;
            }
            if approaching && line.dist(reader, Axis::Z) < -1e-4 {
                descents += 1;
                primed_descents += usize::from(retracted[tool] < 1e-4);
            }
            let e = line.dist(reader, Axis::E);
            if e > 0. && moves_in_xy(line) {
                let z = line.new_value(reader, Axis::Z);
                if !in_tower {
                    approaching = false;
                    object_z = object_z.max(z);
                    off_layer += usize::from((z - layer_z).abs() > 1e-4);
                } else if object_z > short + 1e-4 && z <= tall + 1e-4 {
                    tower.push((z, object_z));
                }
            } else {
                retracted[tool] -= e;
            }
        });
        assert!(descents > 0);
        assert_eq!(primed_descents, 0);
        assert_eq!(off_layer, 0);
        assert!(!tower.is_empty());
        for (z, printed) in tower {
            assert!(z < printed - 1e-4, "tower at {z}, printed up to {printed}");
        }
    }
}

#[test]
fn type_1_toolchange_without_change_gcode_travels_to_the_tower_before_extruding() {
    let config = config(
        2,
        &[
            ("enable_prime_tower", "1"),
            ("wipe_tower_type", "type1"),
            ("wipe_tower_wall_type", "rectangle"),
            ("prime_tower_width", "40"),
            ("prime_volume", "45"),
            ("wipe_tower_x", "120"),
            ("wipe_tower_y", "60"),
            ("layer_height", "0.2"),
            ("change_filament_gcode", ""),
            ("skirt_loops", "0"),
            ("enable_arc_fitting", "0"),
            ("timelapse_type", "0"),
            ("enable_wrapping_detection", "0"),
            ("raft_layers", "0"),
        ],
    );
    let cubes = [([10., 10., 2.], [20., 60.]), ([10., 10., 2.], [40., 60.])];
    let gcode = gcode(placed(&cubes, &[&[("extruder", "1")], &[("extruder", "2")]], config));
    let (mut tower, mut crossings, mut first) = (0, 0, String::new());
    GCodeReader::new(&Default::default()).parse_buffer(&gcode, |reader, line| {
        if !line.extruding(reader) || !moves_in_xy(line) {
            return;
        }
        let from = reader.position[0];
        let to = line.new_value(reader, Axis::X);
        tower += usize::from(to > 100.);
        if (from < 60.) != (to < 60.) {
            if crossings == 0 {
                first = line.raw.to_string();
            }
            crossings += 1;
        }
    });
    assert!(tower > 0);
    assert_eq!(crossings, 0, "{first}");
}

#[test]
fn type_1_switch_to_another_extruder_without_change_gcode_travels_back_to_the_tower() {
    let mut config = estimate_config("rectangle", 2, &[]);
    two_nozzles(&mut config);
    set_options(
        &mut config,
        &[
            ("wipe_tower_type", "type1"),
            ("change_filament_gcode", ""),
            ("filament_map", "1,2"),
            ("wipe_tower_x", "120"),
            ("wipe_tower_y", "120"),
        ],
    );
    size_flush_to_nozzles(&mut config, 2, 2);
    let cubes = [([20.; 3], [0., 0.]), ([20.; 3], [30., 0.])];
    let gcode = gcode(placed(&cubes, SECOND, config));
    let (mut changes, mut bad, mut after, mut first) = (0, 0, false, String::new());
    GCodeReader::new(&Default::default()).parse_buffer(&gcode, |reader, line| {
        let raw = line.raw.as_ref();
        if tool_command(raw) {
            changes += 1;
            after = true;
            return;
        }
        if !after || !moves_in_xy(line) {
            return;
        }
        after = false;
        if line.extruding(reader) {
            if bad == 0 {
                first = raw.to_owned();
            }
            bad += 1;
        }
    });
    assert!(changes > 0);
    assert_eq!(bad, 0, "{first}");
}
