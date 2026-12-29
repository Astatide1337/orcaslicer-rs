//! OrcaSlicer tests/fff_print/test_extrusion_processor.cpp, pinned at 3c88cf76.
use super::{DynamicConfig, GCodeReader, apply, arranged, mesh_model, process_and_export, set_options, settings};
use orca_gcode::Axis::{F, X, Y, Z};
use orca_mesh::IndexedTriangleSet;

const LAYER: f64 = 0.2;
const WIDTH: f64 = 0.42;
const WALL_SPEED: f64 = 200.;
const SLOW_SPEED: f64 = 100.;
const SLOPE_X_MIN: f64 = 5.0859995;
const SLOPE_X_MAX: f64 = 34.914257;
const SLOPE_Z_MAX: f64 = 15.878796;

fn caged_options(config: &mut DynamicConfig, generator: &str) {
    set_options(
        config,
        &[
            ("nozzle_diameter", "0.4"),
            ("initial_layer_print_height", "0.2"),
            ("layer_height", "0.2"),
            ("line_width", "0.42"),
            ("outer_wall_line_width", "0.42"),
            ("inner_wall_line_width", "0.45"),
            ("wall_loops", "2"),
            ("wall_generator", generator),
            ("wall_sequence", "inner wall/outer wall"),
            ("sparse_infill_density", "15%"),
            ("detect_overhang_wall", "1"),
            ("enable_overhang_speed", "1"),
            ("slowdown_for_curled_perimeters", "0"),
            ("zaa_enabled", "0"),
            ("outer_wall_speed", "200"),
            ("inner_wall_speed", "300"),
            ("overhang_1_4_speed", "0"),
            ("overhang_2_4_speed", "50"),
            ("overhang_3_4_speed", "30"),
            ("overhang_4_4_speed", "10"),
            ("bridge_speed", "50"),
            ("filament_max_volumetric_speed", "22"),
            ("slow_down_for_layer_cooling", "0"),
            ("slow_down_layers", "0"),
        ],
    );
}

fn caged_config(generator: &str) -> DynamicConfig {
    let mut config = settings(&[]);
    caged_options(&mut config, generator);
    config
}

fn cage_gcode(generator: &str, overrides: &[(&str, &str)]) -> String {
    let mut config = caged_config(generator);
    set_options(&mut config, overrides);
    process_and_export(&mut apply(mesh_model(cage(), [0.; 3]), config, false)).gcode
}

fn feed_rates(gcode: &str, keep: impl Fn([f64; 2], [f64; 2], f64, f64) -> bool) -> Vec<f64> {
    let mut rates = vec![];
    let mut outer = false;
    GCodeReader::new(&Default::default()).parse_buffer(gcode, |r, l| {
        let comment = l.comment();
        if comment.contains("FEATURE:") || comment.contains("TYPE:") {
            outer = comment.contains("Outer wall") || comment.contains("External perimeter");
        }
        let start = [r.position[X as usize].into(), r.position[Y as usize].into()];
        let end = [l.new_value(r, X).into(), l.new_value(r, Y).into()];
        let z = l.new_value(r, Z).into();
        let length = f64::from(l.dist_xy(r));
        if outer && l.extruding(r) && length > 1. && keep(start, end, z, length) {
            rates.push(f64::from(l.new_value(r, F)));
        }
    });
    rates
}

fn slope_rates(gcode: &str) -> Vec<f64> {
    let plane = SLOPE_Z_MAX + 0.5 * LAYER + 0.5 * WIDTH;
    feed_rates(gcode, |a, b, z, length| {
        z > 5.711731 + LAYER
            && z < SLOPE_Z_MAX
            && length > 0.5 * (SLOPE_X_MAX - SLOPE_X_MIN)
            && (a[1] + z - plane).abs() < 0.5 * WIDTH
            && (b[1] + z - plane).abs() < 0.5 * WIDTH
    })
}

fn check_slope(gcode: &str) {
    let fastest = slope_rates(gcode).into_iter().reduce(f64::max).expect("caged slope must have matching moves");
    assert!(fastest < SLOW_SPEED * 60., "{fastest}");
}

#[test]
fn caged_overhangs_slow_along_their_span() {
    for generator in ["classic", "arachne"] {
        check_slope(&cage_gcode(generator, &[]));
    }
}

#[test]
fn supported_vertical_walls_keep_normal_speed() {
    let back = 20. - 0.5 * WIDTH;
    for generator in ["classic", "arachne"] {
        let rates = feed_rates(&cage_gcode(generator, &[]), |a, b, z, _| {
            z > 1.5 * LAYER && (a[1] - back).abs() < 0.5 * WIDTH && (b[1] - back).abs() < 0.5 * WIDTH
        });
        let slowest = rates.into_iter().reduce(f64::min).expect("supported wall must have matching moves");
        assert!(slowest >= SLOW_SPEED * 60., "{generator}: {slowest}");
    }
}

#[test]
fn cage_shoulders_keep_normal_speed() {
    let layer = (SLOPE_Z_MAX / LAYER).ceil() * LAYER;
    for generator in ["classic", "arachne"] {
        let rates = feed_rates(&cage_gcode(generator, &[]), |a, b, z, _| {
            (z - layer).abs() < 0.5 * LAYER
                && (a[1] - 0.5 * WIDTH).abs() < 0.5 * WIDTH
                && (b[1] - 0.5 * WIDTH).abs() < 0.5 * WIDTH
                && (a[0].max(b[0]) <= SLOPE_X_MIN || a[0].min(b[0]) >= SLOPE_X_MAX)
        });
        let slowest = rates.into_iter().reduce(f64::min).expect("cage shoulder must have matching moves");
        assert!((slowest / 60. - WALL_SPEED).abs() <= WALL_SPEED * 0.01, "{generator}: {slowest}");
    }
}

#[test]
fn caged_overhangs_slow_by_object_and_through_pressure_equalizer() {
    for option in [("print_sequence", "by object"), ("max_volumetric_extrusion_rate_slope", "10")] {
        check_slope(&cage_gcode("classic", &[option]));
    }
}

#[test]
fn bridge_infill_keeps_bridge_speed_with_curl_slowdown() {
    let config = settings(&[
        ("initial_layer_print_height", "0.2"),
        ("layer_height", "0.2"),
        ("enable_overhang_speed", "1"),
        ("slowdown_for_curled_perimeters", "1"),
        ("overhang_1_4_speed", "0"),
        ("overhang_2_4_speed", "50"),
        ("overhang_3_4_speed", "30"),
        ("overhang_4_4_speed", "10"),
        ("bridge_speed", "45"),
        ("filament_max_volumetric_speed", "1000"),
        ("slow_down_for_layer_cooling", "0"),
        ("slow_down_layers", "0"),
    ]);
    let model = arranged(mesh_model(bridge(), [0.; 3]), &config);
    let gcode = process_and_export(&mut apply(model, config, false)).gcode;
    let mut bridge = false;
    let mut moves = vec![];
    GCodeReader::new(&Default::default()).parse_buffer(&gcode, |r, l| {
        let c = l.comment();
        if c.contains("FEATURE:") || c.contains("TYPE:") {
            bridge = c.contains("Bridge") && !c.contains("Internal Bridge");
        }
        let start = f64::from(r.position[X as usize]);
        let end = f64::from(l.new_value(r, X));
        if bridge && l.extruding(r) && (f64::from(l.new_value(r, Z)) - 5.2).abs() < 0.01 && (end - start).abs() > 1. {
            moves.push((start, end, f64::from(l.new_value(r, F)) / 60.));
        }
    });
    let min = moves.iter().map(|(a, b, _)| a.min(*b)).reduce(f64::min).expect("bridge moves");
    let max = moves.iter().map(|(a, b, _)| a.max(*b)).reduce(f64::max).unwrap();
    let margin = 0.25 * (max - min);
    let center: Vec<_> = moves
        .into_iter()
        .filter(|(a, b, _)| {
            let mid = 0.5 * (a + b);
            mid > min + margin && mid < max - margin
        })
        .collect();
    assert!(!center.is_empty(), "bridge center moves");
    for (_, _, speed) in center {
        assert!((speed - 45.).abs() <= 0.5, "{speed}");
    }
}

fn wedge_rates(gcode: &str, layer: f64, front: bool) -> Vec<f64> {
    let on_face = |y| if front { y < 3. } else { y > 11. };
    feed_rates(gcode, |a, b, z, _| (z - layer).abs() < 0.5 * LAYER && on_face(a[1]) && on_face(b[1]))
}

fn check_wedge_back(gcode: &str, layer: f64) {
    let rates = wedge_rates(gcode, layer, false);
    assert!(!rates.is_empty(), "layer {layer}");
    for rate in rates {
        assert!((rate / 60. - WALL_SPEED).abs() <= WALL_SPEED * 0.01, "layer {layer}: {rate}");
    }
}

fn check_wedge_slope(actual: &str, expected: &str, layer: f64) {
    let expected = wedge_rates(expected, layer, true);
    assert!(!expected.is_empty(), "layer {layer}");
    assert!(expected.iter().copied().reduce(f64::max).unwrap() < SLOW_SPEED * 60., "{expected:?}");
    let actual = wedge_rates(actual, layer, true);
    assert_eq!(actual.len(), expected.len(), "layer {layer}");
    for (rate, expected) in actual.into_iter().zip(expected) {
        assert!((rate - expected).abs() <= 1., "layer {layer}: {rate} versus {expected}");
    }
}

#[test]
fn height_range_toggle_keeps_overhang_measurements_on_the_layer_below() {
    let run = |object_speed, range_speed| {
        let mut model = mesh_model(wedge(), [0.; 3]);
        let mut config = caged_config("classic");
        set_options(&mut config, &[("enable_overhang_speed", object_speed), ("enable_overhang_bridge_fan", "0")]);
        let mut range = DynamicConfig::default();
        set_options(&mut range, &[("layer_height", "0.2"), ("enable_overhang_speed", range_speed)]);
        model.objects[0].layer_config_ranges.insert([0.4, 0.8], range);
        process_and_export(&mut apply(model, config, false)).gcode
    };
    let always = run("1", "1");
    for (base, modifier) in [("1", "0"), ("0", "1")] {
        let toggled = run(base, modifier);
        for z in [0.4 + LAYER, 0.8 + LAYER] {
            check_wedge_back(&toggled, z);
        }
        for z in (2..=10).map(|i| f64::from(i) * LAYER) {
            let slice_z = z - 0.5 * LAYER;
            let in_range = slice_z > 0.4 && slice_z < 0.8;
            if in_range != (base == "1") {
                check_wedge_slope(&toggled, &always, z);
            }
        }
    }
}

fn cage() -> IndexedTriangleSet {
    IndexedTriangleSet::new(
        vec![
            [5.0859987, 10.167065, 5.711731],
            [34.914257, 10.167065, 5.711731],
            [34.914257, 0., 15.878796],
            [5.0859995, 0., 15.878796],
            [0., 0., 0.],
            [0., 0., 20.],
            [0., 20., 20.],
            [0., 20., 0.],
            [40., 20., 20.],
            [40., 20., 0.],
            [40., 0., 20.],
            [40., 0., 0.],
            [34.914257, 0., 0.],
            [5.0859995, 0., 0.],
            [34.914257, 10.167065, 0.],
            [5.0859995, 10.167065, 0.],
        ],
        vec![
            [0, 1, 2],
            [0, 2, 3],
            [4, 5, 6],
            [4, 6, 7],
            [7, 6, 8],
            [7, 8, 9],
            [9, 8, 10],
            [9, 10, 11],
            [12, 11, 10],
            [5, 4, 13],
            [5, 13, 3],
            [2, 12, 10],
            [5, 3, 2],
            [10, 5, 2],
            [9, 11, 12],
            [9, 12, 14],
            [13, 4, 7],
            [9, 14, 15],
            [15, 13, 7],
            [7, 9, 15],
            [8, 6, 5],
            [8, 5, 10],
            [14, 1, 0],
            [14, 0, 15],
            [2, 1, 14],
            [2, 14, 12],
            [15, 0, 3],
            [15, 3, 13],
        ],
    )
    .unwrap()
}

pub(super) fn bridge() -> IndexedTriangleSet {
    IndexedTriangleSet::new(
        vec![
            [75., 84.5, 8.],
            [125., 84.5, 8.],
            [75., 94.5, 8.],
            [120., 84.5, 5.],
            [125., 94.5, 8.],
            [75., 84.5, 0.],
            [80., 84.5, 5.],
            [125., 84.5, 0.],
            [125., 94.5, 0.],
            [80., 94.5, 5.],
            [75., 94.5, 0.],
            [120., 94.5, 5.],
            [120., 84.5, 0.],
            [80., 94.5, 0.],
            [80., 84.5, 0.],
            [120., 94.5, 0.],
        ],
        vec![
            [0, 1, 2],
            [1, 0, 3],
            [2, 1, 4],
            [2, 5, 0],
            [0, 6, 3],
            [1, 3, 7],
            [1, 8, 4],
            [4, 9, 2],
            [10, 5, 2],
            [5, 6, 0],
            [6, 11, 3],
            [3, 12, 7],
            [7, 8, 1],
            [4, 8, 11],
            [4, 11, 9],
            [9, 10, 2],
            [10, 13, 5],
            [14, 6, 5],
            [9, 11, 6],
            [11, 12, 3],
            [12, 8, 7],
            [11, 8, 15],
            [13, 10, 9],
            [5, 13, 14],
            [14, 13, 6],
            [6, 13, 9],
            [15, 12, 11],
            [15, 8, 12],
        ],
    )
    .unwrap()
}

fn wedge() -> IndexedTriangleSet {
    IndexedTriangleSet::new(
        vec![
            [0., 2., 0.],
            [20., 2., 0.],
            [20., 12., 0.],
            [0., 12., 0.],
            [0., 0., 2.],
            [20., 0., 2.],
            [20., 12., 2.],
            [0., 12., 2.],
        ],
        vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    )
    .unwrap()
}

fn has_curled_lines(object: &orca_slicer::print::PrintObject) -> bool {
    object.layers.iter().any(|layer| !layer.curled_lines.is_empty())
}

#[test]
fn curled_edges_require_both_overhang_speed_and_curl_slowdown() {
    for (overhang, slowdown, expected) in [("1", "1", true), ("1", "0", false), ("0", "1", false)] {
        let mut config = caged_config("classic");
        set_options(&mut config, &[("enable_overhang_speed", overhang), ("slowdown_for_curled_perimeters", slowdown)]);
        let mut print = apply(mesh_model(cage(), [0.; 3]), config, false);
        super::plate::process_valid(&mut print, 0).unwrap();
        assert_eq!(has_curled_lines(&print.objects[0]), expected, "{overhang}, {slowdown}");
    }
}

#[test]
fn curled_edges_are_estimated_when_flags_are_set_on_different_objects() {
    let config = caged_config("classic");
    let mut model = mesh_model(cage(), [0.; 3]);
    let second = model.add_object();
    second.add_volume(cage(), super::ModelVolumeType::ModelPart);
    second.add_instance(Default::default());
    for (object, (overhang, slowdown)) in model.objects.iter_mut().zip([("1", "0"), ("0", "1")]) {
        set_options(
            &mut object.config,
            &[("enable_overhang_speed", overhang), ("slowdown_for_curled_perimeters", slowdown)],
        );
    }
    let mut print = apply(arranged(model, &config), config, false);
    super::plate::process_valid(&mut print, 0).unwrap();
    assert_eq!(print.objects.len(), 2);
    assert!(print.objects.iter().all(has_curled_lines));
}

#[test]
fn curled_edges_disappear_when_overhang_speed_is_turned_off() {
    let mut config = caged_config("classic");
    set_options(&mut config, &[("slowdown_for_curled_perimeters", "1")]);
    let model = arranged(mesh_model(cage(), [0.; 3]), &config);
    let mut print = apply(model.clone(), config.clone(), false);
    super::plate::process_valid(&mut print, 0).unwrap();
    assert!(has_curled_lines(&print.objects[0]));
    let layers = |print: &super::Print| print.objects[0].layers.iter().map(|l| l.print_z).collect::<Vec<_>>();
    let before = layers(&print);
    // The Rust apply path rebuilds layers, so compare their heights in place of pointer identity.
    set_options(&mut config, &[("enable_overhang_speed", "0")]);
    print.apply(model, config).unwrap();
    super::plate::process_valid(&mut print, 0).unwrap();
    assert_eq!(layers(&print), before);
    assert!(!has_curled_lines(&print.objects[0]));
}

#[test]
fn nozzle_with_overhang_speed_uses_the_layer_below_after_toolchange() {
    let run = |overhang| {
        let mut config = super::gcodewriter::two_nozzles(&[]);
        caged_options(&mut config, "classic");
        set_options(
            &mut config,
            &[
                ("nozzle_diameter", "0.4,0.4"),
                ("filament_self_index", "1,2"),
                ("enable_prime_tower", "0"),
                ("print_extruder_id", "1,2"),
                ("print_extruder_variant", "Direct Drive Standard;Direct Drive Standard"),
                ("enable_overhang_speed", overhang),
                ("enable_overhang_bridge_fan", "0"),
                ("outer_wall_filament_id", "2"),
                ("inner_wall_filament_id", "2"),
                ("sparse_infill_filament_id", "1"),
                ("internal_solid_filament_id", "1"),
                ("top_surface_filament_id", "1"),
                ("bottom_surface_filament_id", "1"),
                ("skirt_loops", "0"),
                ("brim_type", "no_brim"),
            ],
        );
        config.insert("flush_volumes_matrix", super::Value::Floats(vec![0., 280., 280., 0., 0., 280., 280., 0.]));
        set_options(&mut config, &[("flush_multiplier", "1,1"), ("flush_multiplier_fast", "1,1")]);
        process_and_export(&mut apply(mesh_model(wedge(), [0.; 3]), config, false)).gcode
    };
    let mixed = run("0,1");
    let always = run("1,1");
    let mut tool = -1;
    let mut first_nozzle_layers = 0;
    for line in mixed.lines() {
        if let Some(next) = super::multifilament::tool(line.split_ascii_whitespace().next().unwrap_or("")) {
            tool = next;
        } else if let Some(z) = line.strip_prefix(";Z:")
            && tool == 0
            && z.parse::<f64>().unwrap() > 1.5 * LAYER
        {
            first_nozzle_layers += 1;
        }
    }
    assert!(first_nozzle_layers > 0);
    for z in (2..=10).map(|i| f64::from(i) * LAYER) {
        check_wedge_back(&always, z);
        check_wedge_slope(&mixed, &always, z);
    }
}
