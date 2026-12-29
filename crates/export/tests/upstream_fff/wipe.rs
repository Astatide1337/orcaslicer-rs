//! OrcaSlicer v2.5.5, tests/fff_print/test_wipe.cpp.

use super::{DynamicConfig, Print, apply, arranged, export, mesh_model, plate, set_options, settings};
use orca_calibration::{Mode, Params};
use orca_config::static_config::{PrintConfig, StaticConfig};
use orca_gcode::{Axis, GCodeLine, GCodeReader};
use orca_geometry::EPSILON;
use orca_mesh::its_make_cube;
use orca_toolpath::{ExtrusionEntity, ExtrusionRole};

const GENERATORS: [&str; 2] = ["classic", "arachne"];
const START: &str = "WIPE_START";
const END: &str = "WIPE_END";

fn flag(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

fn config(generator: &str, inward: bool, options: &[(&str, &str)]) -> DynamicConfig {
    let mut config = settings(&[
        ("nozzle_diameter", "0.4"),
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("line_width", "0.45"),
        ("outer_wall_line_width", "0"),
        ("wall_loops", "2"),
        ("wall_generator", generator),
        ("wall_sequence", "inner wall/outer wall"),
        ("top_shell_layers", "0"),
        ("bottom_shell_layers", "0"),
        ("sparse_infill_density", "0%"),
        ("seam_position", "aligned"),
        ("seam_gap", "10%"),
        ("wipe", "1"),
        ("wipe_distance", "2"),
        ("retraction_length", "0.8"),
        ("retract_when_changing_layer", "1"),
        ("wipe_inward", flag(inward)),
        ("wipe_inward_distance", "50%"),
        ("wipe_on_loops", "0"),
        ("alternate_extra_wall", "0"),
        ("gcode_comments", "1"),
        ("machine_start_gcode", ""),
        ("machine_end_gcode", ""),
    ]);
    set_options(&mut config, options);
    config
}

fn reader(config: &DynamicConfig) -> GCodeReader {
    let mut typed = PrintConfig::default();
    typed.apply(config).unwrap();
    GCodeReader::new(&typed)
}

fn print(config: &DynamicConfig, size: f64, height: f64, object_override: Option<bool>) -> Print {
    let mut model = mesh_model(its_make_cube(size, size, height), [0.; 3]);
    model.objects[0].name = "object.stl".into();
    if let Some(inward) = object_override {
        set_options(&mut model.objects[0].config, &[("wipe_inward", flag(inward))]);
    }
    apply(arranged(model, config), config.clone(), false)
}

fn slice(config: &DynamicConfig, size: f64, height: f64) -> String {
    super::process_and_export(&mut print(config, size, height, None)).gcode
}

type Xy = [f64; 2];

fn position(reader: &GCodeReader, axis: Axis) -> f64 {
    f64::from(reader.position[axis as usize])
}

fn current_xy(reader: &GCodeReader) -> Xy {
    [position(reader, Axis::X), position(reader, Axis::Y)]
}

fn next_xy(reader: &GCodeReader, line: &GCodeLine<'_>) -> Xy {
    [f64::from(line.new_value(reader, Axis::X)), f64::from(line.new_value(reader, Axis::Y))]
}

fn difference(a: Xy, b: Xy) -> Xy {
    [a[0] - b[0], a[1] - b[1]]
}

fn norm([x, y]: Xy) -> f64 {
    x.hypot(y)
}

fn unit(v: Xy) -> Xy {
    let length = norm(v);
    v.map(|component| component / length)
}

fn dot(a: Xy, b: Xy) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!((actual - expected).abs() <= tolerance, "{actual} != {expected} within {tolerance}");
}

fn number(value: &str) -> f64 {
    value.trim_end_matches('%').parse().unwrap()
}

struct Trajectory {
    start: Xy,
    z: f64,
    destinations: Vec<Xy>,
}

impl Trajectory {
    fn length(&self) -> f64 {
        std::iter::once(&self.start)
            .chain(&self.destinations)
            .zip(&self.destinations)
            .map(|(&from, &to)| norm(difference(to, from)))
            .sum()
    }
}

fn trajectories(gcode: &str) -> Vec<Trajectory> {
    let mut result: Vec<Trajectory> = Vec::new();
    let mut in_wipe = false;
    GCodeReader::new(&Default::default()).parse_buffer(gcode, |reader, line| {
        if line.comment().contains(START) {
            in_wipe = true;
            result.push(Trajectory { start: current_xy(reader), z: position(reader, Axis::Z), destinations: vec![] });
        } else if line.comment().contains(END) {
            in_wipe = false;
        } else if in_wipe && f64::from(line.dist_xy(reader)) > EPSILON {
            result.last_mut().unwrap().destinations.push(next_xy(reader, line));
        }
    });
    result
}

fn destinations(gcode: &str) -> Vec<Xy> {
    trajectories(gcode).into_iter().flat_map(|t| t.destinations).collect()
}

fn paths(config: &DynamicConfig) -> Vec<Xy> {
    destinations(&slice(config, 10., 1.))
}

fn differ(a: &[Xy], b: &[Xy]) -> bool {
    a.len() != b.len() || a.iter().zip(b).any(|(&a, &b)| norm(difference(a, b)) > 0.01)
}

#[test]
fn wipe_retraction_preserves_fractional_speed() {
    for speed in ["25.25", "25.5", "25.75"] {
        for relative in ["0", "1"] {
            let config = config(
                "classic",
                false,
                &[
                    ("gcode_flavor", "marlin2"),
                    ("use_relative_e_distances", relative),
                    ("retraction_speed", speed),
                    ("retract_before_wipe", "0%"),
                    ("retract_after_wipe", "0%"),
                    ("role_based_wipe_speed", "0"),
                    ("wipe_speed", "100"),
                ],
            );
            let output = slice(&config, 10., 1.);
            let mut before = 0.;
            let mut during = 0.;
            let mut in_wipe = false;
            let mut complete = false;
            reader(&config).parse_buffer(&output, |reader, line| {
                if line.comment().contains(START) {
                    in_wipe = true;
                } else if in_wipe && line.comment().contains(END) {
                    complete = true;
                    reader.quit_parsing();
                } else if line.retracting(reader) {
                    *if in_wipe { &mut during } else { &mut before } -= f64::from(line.dist(reader, Axis::E));
                } else if line.extruding(reader) {
                    before = 0.;
                }
            });
            assert!(complete, "{speed}, relative E {relative}");
            let expected = number(speed) * 2. / 100.;
            near(during, expected, 0.00005);
            near(before, 0.8 - expected, 0.00005);
        }
    }
}

#[derive(Default)]
struct Transition {
    before: f64,
    during: f64,
    after: f64,
    length: f64,
    lift: f64,
    seen: bool,
    z: f64,
}

#[test]
fn inward_wipe_preserves_retraction_splits_and_minimum_travel() {
    for generator in GENERATORS {
        for relative in ["0", "1"] {
            for crossing in ["0", "1"] {
                for minimum in ["5", "1", "0"] {
                    for loops in ["0", "1"] {
                        for (before, after) in
                            [("0%", "50%"), ("25%", "25%"), ("100%", "0%"), ("0%", "100%"), ("0%", "0%")]
                        {
                            check_splits(generator, relative, crossing, minimum, loops, [before, after]);
                        }
                    }
                }
            }
        }
    }
}

fn check_splits(
    generator: &str,
    relative: &str,
    crossing: &str,
    minimum: &str,
    loops: &str,
    [before, after]: [&str; 2],
) {
    let mut config = config(
        generator,
        true,
        &[
            ("wipe_on_loops", loops),
            ("wall_loops", "3"),
            ("wall_sequence", "inner-outer-inner wall"),
            ("gcode_flavor", "marlin2"),
            ("use_relative_e_distances", relative),
            ("reduce_crossing_wall", crossing),
            ("retraction_minimum_travel", minimum),
            ("retract_when_changing_layer", "0"),
            ("use_firmware_retraction", "0"),
            ("retract_before_wipe", before),
            ("retract_after_wipe", after),
            ("retraction_speed", "25.5"),
            ("role_based_wipe_speed", "0"),
            ("wipe_speed", "100"),
            ("z_hop", "0.4"),
            ("retract_lift_above", "0"),
            ("retract_lift_below", "0"),
            ("z_hop_types", "Normal Lift"),
            ("retract_lift_enforce", "All Surfaces"),
        ],
    );
    let mut regular = Vec::new();
    for inward in [false, true] {
        set_options(&mut config, &[("wipe_inward", flag(inward))]);
        let output = slice(&config, 10., 1.);
        let mut role = String::new();
        let mut outer = None;
        let mut in_wipe = false;
        let (mut transitions, mut same_layer, mut outer_wipes) = (0, 0, 0);
        reader(&config).parse_buffer(&output, |reader, line| {
            let comment = line.comment().trim_start();
            if let Some(name) = comment.strip_prefix("TYPE:") {
                role.clear();
                role.push_str(name);
            }
            if comment.starts_with(START) {
                in_wipe = true;
                if let Some(transition) = &mut outer {
                    let transition: &mut Transition = transition;
                    transition.seen = true;
                    outer_wipes += 1;
                }
            } else if comment.starts_with(END) {
                in_wipe = false;
            }
            let xy = f64::from(line.dist_xy(reader));
            if line.extruding(reader) && xy > EPSILON {
                if role == "Outer wall" {
                    outer = Some(Transition { z: line.new_value(reader, Axis::Z).into(), ..Default::default() });
                } else if let Some(t) = outer.take() {
                    assert_eq!(role, "Inner wall");
                    let retract = if inward {
                        regular[transitions]
                    } else {
                        regular.push(t.seen);
                        t.seen
                    };
                    assert_eq!(
                        t.seen, retract,
                        "{generator}, {relative}, {crossing}, {minimum}, {loops}, {before}, {after}"
                    );
                    if retract {
                        assert!(t.length > EPSILON);
                    } else {
                        near(t.length, 0., EPSILON);
                    }
                    transitions += 1;
                    let rise = (position(reader, Axis::Z) - t.z).max(0.);
                    same_layer += usize::from(rise < EPSILON);
                    let expected_after = if retract { 0.8 * number(after) / 100. } else { 0. };
                    let requested_before = if retract { 0.8 * number(before) / 100. } else { 0. };
                    let expected_during = if retract {
                        (0.8 - requested_before - expected_after).min(25.5 * t.length / 100.)
                    } else {
                        0.
                    };
                    let expected_before = if retract { 0.8 - expected_during - expected_after } else { 0. };
                    near(t.before, expected_before, 0.0001);
                    near(t.during, expected_during, 0.0001);
                    near(t.after, expected_after, 0.0001);
                    near(t.lift - rise, if retract { 0.4 } else { 0. }, 0.001);
                }
            } else if let Some(t) = &mut outer {
                if line.retracting(reader) {
                    *if in_wipe {
                        &mut t.during
                    } else if t.seen {
                        &mut t.after
                    } else {
                        &mut t.before
                    } -= f64::from(line.dist(reader, Axis::E));
                }
                if in_wipe {
                    t.length += xy;
                }
                t.lift += f64::from(line.dist(reader, Axis::Z)).max(0.);
            }
        });
        assert_eq!(transitions, 5);
        assert!(same_layer >= 4, "{same_layer}");
        assert_eq!(outer_wipes, regular.iter().filter(|&&wipe| wipe).count());
        if minimum == "0" {
            assert_eq!(outer_wipes, transitions);
        } else {
            assert!(outer_wipes < transitions);
        }
    }
}

// Line 316 exercises C++ step completion flags, including psGCodeExport.
// Rust export has no retained completion state.

#[test]
fn retraction_and_pressure_calibration_suppress_inward_wipe() {
    // Auto PA lines use C++ printer calibration state. Rust’s PressureLine
    // is the manual calibration and replaces the model’s extrusion stream.
    // Flow rate is built as a project without a dedicated export mode.
    for mode in [None, Some(Mode::PressureTower), Some(Mode::Retraction)] {
        for generator in GENERATORS {
            for per_object in [false, true] {
                let paths = |inward| {
                    let config = config(generator, inward && !per_object, &[]);
                    let mut print = print(&config, 10., 1., per_object.then_some(inward));
                    let plate = plate::process_valid(&mut print, 0).unwrap();
                    let params = Params { start: 0.2, end: 0.4, step: 0.1, ..Default::default() };
                    let output =
                        orca_export::run::export_calibrated(&print, &plate, 0, mode.map(|mode| (mode, &params)))
                            .unwrap();
                    destinations(&output.gcode)
                };
                let regular = paths(false);
                let inward = paths(true);
                assert!(!regular.is_empty());
                assert!(!inward.is_empty());
                assert_eq!(differ(&regular, &inward), mode.is_none(), "{mode:?}, {generator}, per object {per_object}");
            }
        }
    }
}

#[test]
fn inactive_inward_wipe_preserves_trajectory() {
    for generator in GENERATORS {
        for disabled in [false, true] {
            let wipe = flag(!disabled);
            let regular = paths(&config(generator, false, &[("wipe", wipe)]));
            let inward = paths(&config(
                generator,
                true,
                &[("wipe", wipe), ("wipe_inward_distance", if disabled { "50%" } else { "0" })],
            ));
            if !disabled {
                assert!(!regular.is_empty());
            }
            assert!(!differ(&regular, &inward));
        }
    }
}

#[test]
fn inward_wipe_changes_trajectory_with_automatic_wall_width() {
    for generator in GENERATORS {
        let regular = paths(&config(generator, false, &[]));
        let inward = paths(&config(generator, true, &[]));
        assert!(!regular.is_empty());
        assert!(!inward.is_empty());
        assert!(differ(&regular, &inward));
    }
}

const SANDWICH: [(&str, &str); 2] = [("wall_loops", "3"), ("wall_sequence", "inner-outer-inner wall")];

fn mark_overhangs(entity: &mut ExtrusionEntity, mixed: &mut usize, width: &mut f64) {
    match entity {
        ExtrusionEntity::Collection(collection) => {
            for child in &mut collection.entities {
                mark_overhangs(child, mixed, width);
            }
        }
        ExtrusionEntity::Loop(loop_) if loop_.paths.iter().any(|p| p.role == ExtrusionRole::ExternalPerimeter) => {
            let mut has_overhang = false;
            let mut has_external = false;
            loop_.paths = loop_
                .paths
                .iter()
                .flat_map(|source| {
                    source
                        .polyline
                        .points
                        .windows(2)
                        .map(|points| {
                            let mut path = source.clone();
                            path.polyline.points = points.to_vec();
                            let overhang = points.iter().any(|point| point.xy().y > 0);
                            path.role = if overhang {
                                ExtrusionRole::OverhangPerimeter
                            } else {
                                ExtrusionRole::ExternalPerimeter
                            };
                            if overhang {
                                path.width *= 2.;
                                has_overhang = true;
                            } else {
                                *width = width.max(f64::from(path.width));
                                has_external = true;
                            }
                            path
                        })
                        .collect::<Vec<_>>()
                })
                .collect();
            assert!(has_overhang);
            assert!(has_external);
            *mixed += 1;
        }
        _ => {}
    }
}

#[test]
fn inward_wipe_recognizes_external_wall_starting_on_overhang() {
    for generator in GENERATORS {
        for inward in [false, true] {
            let mut config = config(generator, inward, &[("seam_gap", "0%"), ("seam_position", "back")]);
            set_options(&mut config, &SANDWICH);
            let mut print = print(&config, 10., 1., None);
            let plate = plate::process_valid(&mut print, 0).unwrap();
            let mut mixed = 0;
            let mut width = 0.;
            for object in &mut print.objects {
                for layer in &mut object.layers {
                    for region in &mut layer.regions {
                        for entity in &mut region.perimeters.entities {
                            mark_overhangs(entity, &mut mixed, &mut width);
                        }
                    }
                }
            }
            assert!(mixed > 0);
            let mut found = false;
            for t in trajectories(&export(&print, &plate, 0).unwrap().gcode) {
                if let Some(&next) = t.destinations.first() {
                    let delta = difference(next, t.start);
                    if t.start[0] > 4. && t.start[1] > 4. && delta[0] < -0.05 && delta[1] < -0.05 {
                        found = true;
                        assert!(norm(delta) < 0.5 * width * 2_f64.sqrt() + 0.01);
                    }
                }
            }
            assert_eq!(found, inward, "{generator}");
        }
    }
}

#[test]
fn inward_wipe_keeps_offset_with_zero_seam_gap() {
    for generator in GENERATORS {
        let regular = paths(&config(generator, false, &[("seam_gap", "0%")]));
        let inward = paths(&config(generator, true, &[("seam_gap", "0%")]));
        assert!(!regular.is_empty());
        assert!(!inward.is_empty());
        assert!(differ(&regular, &inward));
    }
}

#[test]
fn inward_wipe_is_retained_across_back_seam_layers() {
    for generator in GENERATORS {
        let mut config = config(
            generator,
            true,
            &[("seam_gap", "0%"), ("seam_position", "back"), ("retraction_minimum_travel", "0")],
        );
        set_options(&mut config, &SANDWICH);
        let traces = trajectories(&slice(&config, 27., 1.));
        assert!(!traces.is_empty());
        let mut layers = std::collections::BTreeMap::new();
        for t in traces {
            let found = layers.entry(t.z.to_bits()).or_insert(false);
            if let Some(&next) = t.destinations.first() {
                let delta = difference(next, t.start);
                *found |= t.start[0] > 13. && t.start[1] > 13. && delta[0] < -0.05 && delta[1] < -0.05;
            }
        }
        assert_eq!(layers.len(), 5);
        for (z, found) in layers {
            assert!(found, "{generator}, layer {}", f64::from_bits(z));
        }
    }
}

#[test]
fn inward_wipe_leaves_sandwich_corner_toward_material() {
    for generator in GENERATORS {
        for height in ["0.1", "0.2"] {
            for gap in ["0%", "10%"] {
                for loops in ["0", "1"] {
                    let mut config = config(
                        generator,
                        true,
                        &[
                            ("seam_gap", gap),
                            ("wipe_on_loops", loops),
                            ("seam_position", "back"),
                            ("layer_height", height),
                            ("initial_layer_print_height", height),
                            ("initial_layer_line_width", "0.5"),
                            ("outer_wall_line_width", "0.42"),
                            ("inner_wall_line_width", "0.45"),
                            ("elefant_foot_compensation", "0"),
                            ("retraction_minimum_travel", "0"),
                        ],
                    );
                    set_options(&mut config, &SANDWICH);
                    let mut outer_wipes = 0;
                    for t in trajectories(&slice(&config, 27., 0.6)) {
                        if t.start[0] <= 13. || t.start[1] <= 13. {
                            continue;
                        }
                        outer_wipes += 1;
                        let delta = difference(t.destinations[0], t.start);
                        let offset = 0.42 * 0.5;
                        assert!(delta[0] < -0.2 * offset);
                        assert!(delta[1] < -0.2 * offset);
                        assert!(norm(delta) > 0.5 * offset);
                    }
                    assert_eq!(outer_wipes, (0.6 / number(height)).round() as usize);
                }
            }
        }
    }
}

#[test]
fn literal_inward_wipe_distance_is_clamped_to_wall_width() {
    for generator in GENERATORS {
        let regular = paths(&config(generator, false, &[]));
        let full = paths(&config(generator, true, &[("wipe_inward_distance", "100%")]));
        let oversized = paths(&config(generator, true, &[("wipe_inward_distance", "2")]));
        assert!(!full.is_empty());
        assert!(differ(&regular, &full));
        assert_eq!(oversized.len(), full.len());
        for (&a, &b) in oversized.iter().zip(&full) {
            near(norm(difference(a, b)), 0., 0.01);
        }
    }
}

#[test]
fn sandwich_wall_order_limits_inward_wipe_to_half_width() {
    for generator in GENERATORS {
        for loops in ["0", "1"] {
            for (width, distance, limited) in [
                ("0", "25%", false),
                ("0", "50%", true),
                ("0", "50.1%", true),
                ("0", "100%", true),
                ("0.4", "0.15", false),
                ("0.4", "0.21", true),
                ("0.6", "0.21", false),
                ("0.6", "0.4", true),
            ] {
                let mut config = config(
                    generator,
                    false,
                    &[("wipe_on_loops", loops), ("outer_wall_line_width", width), ("retraction_minimum_travel", "0")],
                );
                set_options(&mut config, &SANDWICH);
                let regular = paths(&config);
                set_options(&mut config, &[("wipe_inward", "1")]);
                let half = paths(&config);
                set_options(&mut config, &[("wipe_inward_distance", distance)]);
                let requested = paths(&config);
                assert!(!regular.is_empty());
                assert!(!half.is_empty());
                assert!(!requested.is_empty());
                assert!(differ(&regular, &half));
                assert_eq!(
                    differ(&half, &requested),
                    !limited,
                    "{generator}, loops {loops}, width {width}, distance {distance}"
                );
            }
        }
    }
}

#[test]
fn inward_wipe_requires_an_adjacent_wall() {
    for generator in GENERATORS {
        for sequence in ["inner wall/outer wall", "outer wall/inner wall", "inner-outer-inner wall"] {
            let options = [("wall_loops", "1"), ("wall_sequence", sequence)];
            let regular = paths(&config(generator, false, &options));
            let inward = paths(&config(generator, true, &options));
            assert!(!regular.is_empty());
            assert!(!differ(&regular, &inward));
        }
    }
}

#[test]
fn inward_wipe_uses_alternate_extra_wall_with_one_configured_wall() {
    for generator in GENERATORS {
        let options = [("wall_loops", "1"), ("alternate_extra_wall", "1"), ("sparse_infill_density", "15%")];
        let regular = paths(&config(generator, false, &options));
        let inward = paths(&config(generator, true, &options));
        assert!(!regular.is_empty());
        assert!(!inward.is_empty());
        assert!(differ(&regular, &inward));
    }
}

#[test]
fn outer_wall_first_limits_inward_wipe_to_half_width() {
    for generator in GENERATORS {
        let get = |inward, distance| {
            paths(&config(
                generator,
                inward,
                &[
                    ("wall_sequence", "outer wall/inner wall"),
                    ("retraction_minimum_travel", "0"),
                    ("wipe_inward_distance", distance),
                ],
            ))
        };
        let regular = get(false, "50%");
        let half = get(true, "50%");
        assert!(!regular.is_empty());
        assert!(!half.is_empty());
        assert!(differ(&regular, &half));
        assert!(!differ(&half, &get(true, "100%")));
    }
}

fn loop_moves(config: &DynamicConfig, output: &str, mut visit: impl FnMut(f64, &[Xy], Xy)) {
    let mut outer = false;
    let mut points = Vec::new();
    let mut after_extrusion = false;
    reader(config).parse_buffer(output, |r, line| {
        let comment = line.comment().trim_start();
        if let Some(role) = comment.strip_prefix("TYPE:") {
            outer = role == "Outer wall";
            points.clear();
            after_extrusion = false;
        }
        if comment.starts_with(START) {
            after_extrusion = false;
        }
        if !outer || f64::from(line.dist_xy(r)) <= EPSILON {
            return;
        }
        if line.extruding(r) {
            if points.is_empty() {
                points.push(current_xy(r));
            }
            points.push(next_xy(r, line));
            after_extrusion = true;
        } else if after_extrusion {
            after_extrusion = false;
            visit(line.new_value(r, Axis::Z).into(), &points, next_xy(r, line));
        }
    });
}

#[test]
fn wipe_on_loops_preserves_corner_move_with_inward_wipe_disabled() {
    for generator in GENERATORS {
        for nozzle in ["0.4", "0.8"] {
            for comments in ["0", "1"] {
                let config = config(
                    generator,
                    false,
                    &[
                        ("seam_gap", "0"),
                        ("wipe_on_loops", "1"),
                        ("nozzle_diameter", nozzle),
                        ("seam_position", "nearest"),
                        ("gcode_comments", comments),
                    ],
                );
                let mut moves = 0;
                loop_moves(&config, &slice(&config, 10., 1.), |_, points, end| {
                    moves += 1;
                    assert!(points.len() >= 4);
                    let seam = points[0];
                    near(norm(difference(*points.last().unwrap(), seam)), 0., 0.003);
                    let outgoing = unit(difference(points[1], seam));
                    let into_corner = unit(difference(points[points.len() - 2], seam));
                    near(dot(outgoing, into_corner), 0., 0.01);
                    let movement = difference(end, seam);
                    let distance = 0.2 * number(nozzle);
                    near(dot(movement, outgoing), distance * 3_f64.sqrt() / 2., 0.003);
                    near(dot(movement, into_corner), distance / 2., 0.003);
                });
                assert_eq!(moves, 5);
            }
        }
    }
}

#[test]
fn inward_wipe_remains_valid_after_wipe_on_loops() {
    for generator in GENERATORS {
        for comments in ["0", "1"] {
            let mut config = config(generator, false, &[("wipe_on_loops", "1"), ("gcode_comments", comments)]);
            let loop_move = slice(&config, 10., 1.);
            set_options(&mut config, &[("wipe_inward", "1")]);
            let combined = slice(&config, 10., 1.);
            set_options(&mut config, &[("wipe_on_loops", "0")]);
            let inward_only = slice(&config, 10., 1.);

            for output in [&loop_move, &combined] {
                let mut by_layer = std::collections::BTreeMap::<u64, Vec<Xy>>::new();
                loop_moves(&config, output, |z, _, end| by_layer.entry(z.to_bits()).or_default().push(end));
                let traces = trajectories(output);
                assert_eq!(by_layer.len(), 5);
                for layer in 1..=5 {
                    let z = f64::from(layer) * 0.2;
                    let (_, moves) =
                        by_layer.iter().find(|&(&key, _)| (f64::from_bits(key) - z).abs() < 0.001).unwrap();
                    assert_eq!(moves.len(), 1);
                    let wipe = traces
                        .iter()
                        .find(|t| (t.z - z).abs() < 0.001 && norm(difference(t.start, moves[0])) < 0.001)
                        .unwrap();
                    near(wipe.length(), 2., 0.003);
                }
            }

            let combined_trajectories = trajectories(&combined);
            let inward_trajectories = trajectories(&inward_only);
            assert!(!combined_trajectories.is_empty());
            assert_eq!(combined_trajectories.len(), inward_trajectories.len());
            assert!(differ(&destinations(&combined), &destinations(&loop_move)));
            let mut start_changed = false;
            for (a, b) in combined_trajectories.iter().zip(&inward_trajectories) {
                start_changed |= norm(difference(a.start, b.start)) > 0.01;
                near(a.length(), b.length(), 0.01);
            }
            assert!(start_changed);
        }
    }
}
