//! OrcaSlicer v2.5.5, tests/fff_print/test_skirt_brim.cpp.

use super::multifilament::{tool, tools_for_role};
use super::{
    DynamicConfig, Model, ModelVolumeType, Print, add_box, apply, arranged, cube, export, mesh_model, overhang_model,
    plate, process_and_export, set_options, settings, two_filaments,
};
use orca_gcode::{Axis, GCodeLine, GCodeReader};
use orca_geometry::{EPSILON, MultiPoint, Point, Scale, convex_hull};
use orca_mesh::{IndexedTriangleSet, its_make_cube};
use orca_model::BrimPoint;
use orca_slicer::print::PrintObject;
use orca_toolpath::{ExtrusionEntity, ExtrusionPath};
use std::collections::{BTreeMap, BTreeSet};

fn config(options: &[(&str, &str)]) -> DynamicConfig {
    let mut config = settings(options);
    // The upstream test runner leaves Model::getBedPolygon() empty when
    // arranging on the infinite bed. Keep the Rust bed edges clear of its parts.
    set_options(&mut config, &[("gcode_comments", "1"), ("printable_area", "-200x-200,200x-200,200x200,-200x200")]);
    config
}

fn slice(model: Model, config: DynamicConfig) -> String {
    process_and_export(&mut apply(arranged(model, &config), config, false)).gcode
}

fn flat_pair(gap: f64, instances: bool) -> Model {
    let mut model = Model::default();
    if instances {
        let object = add_box(&mut model, "object.stl", [80., 80., 0.], 20.);
        object.add_instance(Default::default()).transform.set_offset([100. + gap, 80., 0.]);
    } else {
        for x in [80., 100. + gap] {
            let mut mesh = its_make_cube(20., 20., 20.);
            mesh.translate([x as f32, 80., 0.]);
            let object = model.add_object();
            object.name = "object.stl".into();
            object.add_volume(mesh, ModelVolumeType::ModelPart);
            object.add_instance(Default::default());
            object.ensure_on_bed(false);
        }
    }
    model
}

fn scan(gcode: &str, visit: impl FnMut(&mut GCodeReader, &GCodeLine<'_>)) {
    GCodeReader::new(&Default::default()).parse_buffer(gcode, visit);
}

fn pos(reader: &GCodeReader, axis: Axis) -> f64 {
    reader.position[axis as usize].into()
}

fn next(reader: &GCodeReader, line: &GCodeLine<'_>, axis: Axis) -> f64 {
    line.new_value(reader, axis).into()
}

fn moving(reader: &GCodeReader, line: &GCodeLine<'_>) -> bool {
    f64::from(line.dist_xy(reader)) > EPSILON
}

fn passes(gcode: &str, role: &str) -> usize {
    let mut count = 0;
    let mut active = false;
    scan(gcode, |r, line| {
        if line.extruding(r) && (moving(r, line) || f64::from(line.dist(r, Axis::Z)).abs() > EPSILON) {
            let matches = line.comment().contains(role);
            count += usize::from(matches && !active);
            active = matches;
        }
    });
    count
}

fn sequence<'a>(gcode: &str, roles: &[&'a str]) -> Vec<&'a str> {
    let mut result = Vec::new();
    scan(gcode, |r, line| {
        if line.extruding(r)
            && let Some(&role) = roles.iter().find(|&&role| line.comment().contains(role))
            && result.last() != Some(&role)
        {
            result.push(role);
        }
    });
    result
}

fn layers(gcode: &str, role: &str) -> BTreeSet<u64> {
    let mut z = BTreeSet::new();
    scan(gcode, |r, line| {
        if line.extruding(r) && line.comment().contains(role) {
            z.insert(pos(r, Axis::Z).to_bits());
        }
    });
    z
}

fn brim_count(plate: &plate::Plate) -> usize {
    plate.skirts.iter().map(|group| group.brims.len()).sum()
}

fn brim_loop_count(plate: &plate::Plate) -> usize {
    plate
        .brims
        .values()
        .flatten()
        .map(|entity| match entity {
            ExtrusionEntity::Collection(collection) => collection.items_count(),
            _ => 1,
        })
        .sum()
}

fn brim_points(plate: &plate::Plate) -> impl Iterator<Item = Point> + '_ {
    plate
        .brims
        .values()
        .flatten()
        .flat_map(|entity| entity.paths())
        .flat_map(|path| &path.polyline.points)
        .map(|p| p.xy())
}

fn enters_hole(print: &Print, plate: &plate::Plate) -> bool {
    let object = &print.objects[0];
    let shift = object.instances[0].shift + origin(print);
    brim_points(plate).any(|point| {
        object.layers[0].lslices.iter().flat_map(|slice| &slice.holes).any(|hole| hole.contains(point - shift, false))
    })
}

fn origin(print: &Print) -> Point {
    let [x, y, _] = print.settings.origin;
    Point::new_scale(print.settings.scale, x, y)
}

const PER_OBJECT_SKIRT: &[(&str, &str)] = &[
    ("skirt_loops", "1"),
    ("skirt_height", "1"),
    ("skirt_distance", "3"),
    ("skirt_type", "perobject"),
    ("print_sequence", "by layer"),
    ("layer_height", "0.2"),
];

#[test]
fn skirt_emits_once_per_layer_it_spans() {
    for skirt in ["combined", "perobject"] {
        for order in ["by layer", "by object"] {
            for draft in ["disabled", "enabled"] {
                for height in ["0", "1", "3"] {
                    let config = config(&[
                        ("skirt_loops", "1"),
                        ("skirt_height", height),
                        ("skirt_distance", "3"),
                        ("skirt_type", skirt),
                        ("draft_shield", draft),
                        ("print_sequence", order),
                        ("layer_height", "0.2"),
                    ]);
                    let mut model = cube();
                    super::add_cube(&mut model, "object.stl", 0.);
                    let mut print = apply(arranged(model, &config), config, false);
                    let height: usize = height.parse().unwrap();
                    let draft = draft == "enabled";
                    if skirt == "perobject" && order == "by object" && (draft || height > 0) {
                        assert!(plate::process(&mut print, 0).and_then(|plate| export(&print, &plate, 0)).is_err());
                    } else {
                        let gcode = process_and_export(&mut print).gcode;
                        assert_eq!(
                            passes(&gcode, "skirt"),
                            if draft { 100 } else { height },
                            "{skirt}, {order}, {draft}, {height}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn per_object_skirts_group_when_close() {
    for (gap, expected) in [(5., 1), (60., 2)] {
        let gcode = process_and_export(&mut apply(flat_pair(gap, false), config(PER_OBJECT_SKIRT), false)).gcode;
        assert_eq!(passes(&gcode, "skirt"), expected, "{gap}");
    }
}

#[test]
fn per_object_skirt_is_generated_per_instance() {
    let config = config(&[
        ("skirt_type", "perobject"),
        ("skirt_height", "1"),
        ("skirt_distance", "2"),
        ("skirt_loops", "1"),
        ("brim_type", "no_brim"),
    ]);
    let mut print = apply(flat_pair(60., true), config, false);
    let plate = plate::process_valid(&mut print, 0).unwrap();
    assert_eq!(plate.skirts.len(), 2);
    assert_eq!(plate.skirts.iter().map(|group| group.skirt.len()).sum::<usize>(), 2);
    for group in plate.skirts {
        assert_eq!(group.instances.len(), 1);
        assert_eq!(group.instances[0].0, 0);
    }
}

#[test]
fn combine_brims_merges_touching_brims() {
    for (gap, combine, expected) in [(5., "1", 1), (5., "0", 2), (60., "1", 2)] {
        let mut config = config(PER_OBJECT_SKIRT);
        set_options(&mut config, &[("brim_type", "outer_only"), ("brim_width", "5"), ("combine_brims", combine)]);
        let plate = plate::process_valid(&mut apply(flat_pair(gap, false), config, false), 0).unwrap();
        assert_eq!(brim_count(&plate), expected, "{gap}, {combine}");
    }
}

fn outer_brim(combine: &str) -> DynamicConfig {
    config(&[("skirt_loops", "0"), ("brim_type", "outer_only"), ("brim_width", "5"), ("combine_brims", combine)])
}

#[test]
fn object_brims_are_generated_per_instance() {
    let plate = plate::process_valid(&mut apply(flat_pair(60., true), outer_brim("0"), false), 0).unwrap();
    assert_eq!(plate.skirts.len(), 1);
    assert_eq!(plate.skirts[0].brims.len(), 2);
    for brim in &plate.skirts[0].brims {
        assert_eq!(brim.instances.len(), 1);
        assert_eq!(brim.instances[0].0, 0);
    }
}

#[test]
fn brim_groups_object_parts_by_contact() {
    let mut model = mesh_model(its_make_cube(10., 10., 10.), [0.; 3]);
    for x in [8., 30., 40., 50.5] {
        let mut mesh = its_make_cube(10., 10., 10.);
        mesh.translate([x, 0., 0.]);
        model.objects[0].add_volume(mesh, ModelVolumeType::ModelPart);
    }
    let config =
        config(&[("skirt_loops", "0"), ("brim_type", "outer_only"), ("brim_width", "3"), ("layer_height", "0.2")]);
    let mut print = apply(model, config, false);
    plate::process_valid(&mut print, 0).unwrap();
    let groups: BTreeSet<BTreeSet<usize>> =
        print.objects[0].first_layer_groups.iter().map(|group| group.volumes.iter().copied().collect()).collect();
    assert_eq!(groups, BTreeSet::from([BTreeSet::from([0, 1]), BTreeSet::from([2, 3]), BTreeSet::from([4])]));
}

#[test]
fn uncombined_neighboring_brims_precede_their_objects() {
    let mut print = apply(flat_pair(0., false), outer_brim("0"), false);
    let plate = plate::process_valid(&mut print, 0).unwrap();
    assert_eq!(plate.skirts.len(), 1);
    assert_eq!(plate.skirts[0].brims.len(), 2);
    let gcode = export(&print, &plate, 0).unwrap().gcode;
    assert_eq!(sequence(&gcode, &["brim", "perimeter"]), ["brim", "perimeter", "brim", "perimeter"]);
}

#[test]
fn combine_brims_merges_neighboring_instances() {
    let mut print = apply(flat_pair(5., true), outer_brim("1"), false);
    let plate = plate::process_valid(&mut print, 0).unwrap();
    assert_eq!(plate.skirts.len(), 1);
    assert_eq!(plate.skirts[0].brims.len(), 1);
    assert_eq!(plate.skirts[0].brims[0].instances.len(), 2);
    let gcode = export(&print, &plate, 0).unwrap().gcode;
    assert_eq!(sequence(&gcode, &["brim", "perimeter"]), ["brim", "perimeter"]);
}

#[test]
fn by_layer_skirt_and_brim_precede_each_object() {
    let mut config = config(PER_OBJECT_SKIRT);
    set_options(&mut config, &[("brim_type", "outer_only"), ("brim_width", "5")]);
    let gcode = process_and_export(&mut apply(flat_pair(60., false), config, false)).gcode;
    assert_eq!(
        sequence(&gcode, &["skirt", "brim", "perimeter"]),
        ["skirt", "brim", "perimeter", "skirt", "brim", "perimeter"]
    );
}

#[test]
fn brim_ears_only_appear_below_maximum_corner_angle() {
    for (angle, ears) in [("91", true), ("90", false), ("89", false)] {
        let config = config(&[
            ("skirt_loops", "0"),
            ("brim_type", "brim_ears"),
            ("brim_width", "1"),
            ("brim_ears_max_angle", angle),
            ("initial_layer_line_width", "0.5"),
        ]);
        let plate = plate::process_valid(&mut apply(arranged(cube(), &config), config, false), 0).unwrap();
        assert_eq!(brim_loop_count(&plate) > 0, ears, "{angle}");
    }
}

#[test]
fn outer_only_automatic_ears_stay_out_of_holes() {
    for outer in ["0", "1"] {
        let config = config(&[
            ("skirt_loops", "0"),
            ("brim_type", "brim_ears"),
            ("brim_width", "2"),
            ("brim_ears_max_angle", "125"),
            ("brim_ears_detection_length", "0"),
            ("brim_ears_outer_only", outer),
            ("initial_layer_line_width", "0.5"),
        ]);
        let mut print = apply(arranged(mesh_model(concave_hole(), [0.; 3]), &config), config, false);
        let plate = plate::process_valid(&mut print, 0).unwrap();
        assert!(brim_loop_count(&plate) > 0);
        assert_ne!(enters_hole(&print, &plate), outer == "1");
    }
}

fn painted_point(print: &Print, point: Point, radius: f32) -> BrimPoint {
    let scale = print.settings.scale;
    let object = &print.objects[0];
    let [x, y, _] =
        object.trafo_centered(scale).inverse().transform_point([scale.unscaled(point.x), scale.unscaled(point.y), 0.]);
    let z = print.model.objects[0].raw_mesh_bounding_box().min[2] - 0.0001;
    BrimPoint { pos: [x as f32, y as f32, z as f32], head_front_radius: radius }
}

#[test]
fn painted_brim_radius_controls_sliced_size() {
    let config = config(&[
        ("skirt_loops", "0"),
        ("brim_type", "painted"),
        ("brim_width", "15"),
        ("brim_object_gap", "0.1"),
        ("brim_ears_outer_only", "1"),
        ("initial_layer_line_width", "0.5"),
    ]);
    let mut model = arranged(cube(), &config);
    let mut print = apply(model.clone(), config.clone(), false);
    plate::process_valid(&mut print, 0).unwrap();
    let radius = 10.;
    let slices = &print.objects[0].layers[0].lslices;
    assert!(!slices.is_empty());
    let center = slices[0].contour.points[0];
    model.objects[0].brim_points = vec![painted_point(&print, center, radius as f32)];
    print.apply(model, config).unwrap();
    let plate = plate::process_valid(&mut print, 0).unwrap();
    let center = center + print.objects[0].instances[0].shift + origin(&print);
    let scale = print.settings.scale;
    let max =
        brim_points(&plate).map(|point| (point - center).norm_squared().sqrt() * scale.factor()).fold(0., f64::max);
    assert!(max > 0.);
    assert!(max > radius - 0.5, "{max}");
    assert!(max < radius, "{max}");
}

#[test]
fn outer_only_painted_brim_ears_stay_out_of_holes() {
    let config = config(&[
        ("skirt_loops", "0"),
        ("brim_type", "painted"),
        ("brim_ears_outer_only", "1"),
        ("initial_layer_line_width", "0.5"),
    ]);
    let mut model = arranged(mesh_model(concave_hole(), [0.; 3]), &config);
    let mut print = apply(model.clone(), config.clone(), false);
    plate::process_valid(&mut print, 0).unwrap();
    let slices = &print.objects[0].layers[0].lslices;
    assert!(!slices.is_empty());
    assert!(!slices[0].holes.is_empty());
    let hole = &slices[0].holes[0].points;
    // The upstream test reverses the hole and takes its first concave corner.
    let concave = std::iter::once(0)
        .chain((1..hole.len()).rev())
        .find_map(|i| {
            let point = hole[i];
            let a = point - hole[(i + 1) % hole.len()];
            let b = hole[(i + hole.len() - 1) % hole.len()] - point;
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let cosine = (ax * bx + ay * by) / (ax.hypot(ay) * bx.hypot(by));
            (ax * by - ay * bx < 0. && cosine < 55_f64.to_radians().next_up().cos()).then_some(point)
        })
        .unwrap();
    model.objects[0].brim_points =
        [slices[0].contour.points[0], concave].map(|point| painted_point(&print, point, 3.)).into();
    print.apply(model, config).unwrap();
    let plate = plate::process_valid(&mut print, 0).unwrap();
    assert!(brim_loop_count(&plate) > 0);
    assert!(!enters_hole(&print, &plate));
}

#[test]
fn skirt_has_configured_loop_count() {
    let config = config(&[("skirt_height", "1"), ("skirt_distance", "1"), ("skirt_loops", "2")]);
    let plate = plate::process_valid(&mut apply(arranged(cube(), &config), config, false), 0).unwrap();
    // Each Rust skirt entry is an ExtrusionLoop, which is already a leaf entity.
    let lengths: Vec<_> = plate.skirts.iter().map(|group| group.skirt.len()).collect();
    assert_eq!(lengths.iter().sum::<usize>(), 2);
    assert_eq!(plate.skirts.iter().flat_map(|group| &group.skirt).count(), 2);
}

#[test]
fn brim_has_configured_loop_count() {
    for (width, count) in [("1", 6), ("0.5", 12)] {
        let config = config(&[("brim_type", "outer_only"), ("brim_width", "6"), ("initial_layer_line_width", width)]);
        let plate = plate::process_valid(&mut apply(arranged(cube(), &config), config, false), 0).unwrap();
        assert_eq!(brim_loop_count(&plate), count, "{width}");
    }
}

#[test]
fn skirt_height_is_honored() {
    for multiple in [false, true] {
        let mut model = cube();
        if multiple {
            super::add_cube(&mut model, "object.stl", 0.);
        }
        let gcode = slice(model, config(&[("skirt_loops", "1"), ("skirt_height", "5"), ("wall_loops", "0")]));
        assert_eq!(layers(&gcode, "skirt").len(), 5);
    }
}

fn first_feedrate(gcode: &str, feature: &str) -> f64 {
    let mut rate = 0.;
    let mut active = false;
    scan(gcode, |r, line| {
        let comment = line.comment();
        if comment.contains("TYPE:") || comment.contains("FEATURE:") {
            active = comment.contains(feature);
        }
        if active && line.extruding(r) && line.dist_xy(r) > 0. {
            rate = next(r, line, Axis::F);
            r.quit_parsing();
        }
    });
    rate
}

#[test]
fn brim_uses_first_layer_speed() {
    let gcode = slice(
        cube(),
        config(&[
            ("brim_type", "outer_only"),
            ("brim_width", "5"),
            ("initial_layer_speed", "10"),
            ("initial_layer_infill_speed", "20"),
            ("machine_start_gcode", ""),
            ("skirt_loops", "0"),
            ("slow_down_for_layer_cooling", "0"),
            ("z_hop", "0"),
        ]),
    );
    for (feature, expected) in [("Brim", 600.), ("Bottom surface", 1200.)] {
        let rate = first_feedrate(&gcode, feature);
        assert!(rate > 0., "{feature}");
        near(rate, expected, 1e-3);
    }
}

#[test]
fn skirt_and_brim_generation() {
    let mut base = config(&[
        ("initial_layer_print_height", "0.3"),
        ("slow_down_for_layer_cooling", "0"),
        ("top_shell_layers", "0"),
        ("bottom_shell_layers", "1"),
        ("machine_start_gcode", "T[initial_tool]\n"),
    ]);
    // PrintConfigDef::handle_legacy drops obsolete percentages for this setting.
    let mut legacy = super::SubstitutionContext::new(super::SubstitutionRule::Disable);
    base.set_deserialize("initial_layer_speed", "100%", &mut legacy).unwrap();
    assert_eq!(legacy.unrecognized_keys, ["initial_layer_speed"]);
    base.set_num_extruders(4).unwrap();
    let with = |options: &[(&str, &str)]| {
        let mut config = base.clone();
        set_options(&mut config, options);
        config
    };
    let gcode = slice(
        cube(),
        with(&[("wall_loops", "0"), ("skirt_loops", "0"), ("brim_type", "outer_only"), ("brim_width", "5")]),
    );
    assert!(!layers(&gcode, "brim").is_empty());

    let config = with(&[
        ("skirt_loops", "0"),
        ("initial_layer_line_width", "0.5"),
        ("brim_type", "outer_only"),
        ("brim_width", "1"),
    ]);
    let plate = plate::process_valid(&mut apply(arranged(cube(), &config), config, false), 0).unwrap();
    assert_eq!(brim_loop_count(&plate), 2);

    let overhang = || overhang_model(1., [0.; 3]);
    let gcode = slice(
        overhang(),
        with(&[
            ("layer_height", "0.4"),
            ("initial_layer_print_height", "0.4"),
            ("skirt_loops", "1"),
            ("skirt_distance", "0"),
            ("enable_support", "1"),
            ("brim_type", "outer_only"),
            ("brim_width", "5"),
        ]),
    );
    assert!(!layers(&gcode, "support").is_empty());
    assert!(!layers(&gcode, "brim").is_empty());

    let gcode = slice(
        overhang(),
        with(&[
            ("enable_support", "1"),
            ("skirt_loops", "1"),
            ("skirt_distance", "2"),
            ("brim_type", "no_brim"),
            ("z_hop", "0"),
        ]),
    );
    let mut skirt_length = 0.;
    let mut footprint = Vec::new();
    scan(&gcode, |r, line| {
        if line.extruding(r) && line.dist_xy(r) > 0. && (pos(r, Axis::Z) - 0.3).abs() <= 0.01 {
            if line.comment().contains("skirt") {
                skirt_length += f64::from(line.dist_xy(r));
            } else {
                footprint.push(Point::new_scale(Scale::Standard, next(r, line, Axis::X), next(r, line, Axis::Y)));
            }
        }
    });
    let hull = Scale::Standard.factor() * convex_hull(footprint).length();
    assert!(hull > 0.);
    assert!(skirt_length > hull, "{skirt_length} <= {hull}");

    let gcode = slice(cube(), with(&[("skirt_loops", "1"), ("min_skirt_length", "500")]));
    let mut skirt_length = 0.;
    scan(&gcode, |r, line| {
        if line.extruding(r) && line.comment().contains("skirt") {
            skirt_length += f64::from(line.dist_xy(r));
        }
    });
    assert!(skirt_length >= 500., "{skirt_length}");
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!((actual - expected).abs() <= tolerance, "{actual} != {expected} within {tolerance}");
}

fn concave_hole() -> IndexedTriangleSet {
    // TestMesh::cube_with_concave_hole in test_helpers.cpp.
    IndexedTriangleSet::new(
        vec![
            [-10., -10., -5.],
            [-10., -10., 5.],
            [-10., 10., -5.],
            [-10., 10., 5.],
            [10., -10., -5.],
            [10., -10., 5.],
            [-5., -5., -5.],
            [5., -5., -5.],
            [5., 5., -5.],
            [5., 10., -5.],
            [-5., 5., -5.],
            [3.061_617e-16, 5., -5.],
            [5., 0., -5.],
            [0., 0., -5.],
            [10., 5., -5.],
            [5., 10., 5.],
            [-5., -5., 5.],
            [5., 0., 5.],
            [5., -5., 5.],
            [-5., 5., 5.],
            [10., 5., 5.],
            [5., 5., 5.],
            [3.061_617e-16, 5., 5.],
            [0., 0., 5.],
        ],
        vec![
            [0, 1, 2],
            [2, 1, 3],
            [1, 0, 4],
            [5, 1, 4],
            [6, 7, 4],
            [8, 2, 9],
            [10, 2, 11],
            [11, 12, 13],
            [0, 2, 10],
            [0, 10, 6],
            [0, 6, 4],
            [11, 2, 8],
            [4, 7, 12],
            [4, 12, 8],
            [12, 11, 8],
            [14, 4, 8],
            [2, 3, 9],
            [9, 3, 15],
            [16, 1, 5],
            [17, 18, 5],
            [19, 3, 16],
            [20, 21, 5],
            [18, 16, 5],
            [3, 1, 16],
            [22, 3, 19],
            [21, 3, 22],
            [21, 17, 5],
            [21, 22, 17],
            [21, 15, 3],
            [23, 17, 22],
            [5, 4, 14],
            [20, 5, 14],
            [20, 14, 21],
            [21, 14, 8],
            [9, 15, 21],
            [8, 9, 21],
            [10, 19, 16],
            [6, 10, 16],
            [11, 22, 19],
            [10, 11, 19],
            [13, 23, 11],
            [11, 23, 22],
            [23, 13, 12],
            [17, 23, 12],
            [17, 12, 18],
            [18, 12, 7],
            [18, 7, 16],
            [16, 7, 6],
        ],
    )
    .unwrap()
}

fn belt(filaments: usize, options: &[(&str, &str)]) -> DynamicConfig {
    let options_common: Vec<_> = super::BELT_TEST.iter().copied().filter(|(key, _)| *key != "z_hop").collect();
    let mut config = if filaments == 2 { two_filaments(&options_common) } else { settings(&options_common) };
    set_options(&mut config, &[("top_shell_layers", "0"), ("bottom_shell_layers", "1"), ("gcode_comments", "1")]);
    set_options(&mut config, options);
    config
}

const BELT_OUTER: &[(&str, &str)] = &[("brim_type", "outer_only"), ("brim_width", "4"), ("brim_object_gap", "0")];

fn belt_outer(options: &[(&str, &str)]) -> DynamicConfig {
    let mut config = belt(1, BELT_OUTER);
    set_options(&mut config, options);
    config
}

fn first_role_z(gcode: &str, role: &str) -> f64 {
    let mut z = f64::MAX;
    scan(gcode, |r, line| {
        if line.extruding(r) && line.comment().contains(role) {
            z = pos(r, Axis::Z);
            r.quit_parsing();
        }
    });
    z
}

fn brim_at_first_contact(gcode: &str) {
    let brim = first_role_z(gcode, "brim");
    let wall = first_role_z(gcode, "perimeter");
    assert!(brim < f64::MAX);
    assert!(wall < f64::MAX);
    assert!(brim <= wall + EPSILON, "brim {brim}, perimeter {wall}");
}

fn bands(object: &PrintObject) -> usize {
    object.layers.iter().filter(|layer| !layer.belt_brim.is_empty()).count()
}

fn apron_bands(object: &PrintObject) -> usize {
    object.belt_prologue.iter().filter(|layer| !layer.belt_brim.is_empty()).count()
}

fn band_entities(object: &PrintObject) -> impl Iterator<Item = &ExtrusionEntity> {
    object.layers.iter().chain(&object.belt_prologue).flat_map(|layer| &layer.belt_brim)
}

fn role_layers(gcode: &str, role: &str) -> usize {
    let mut layers = BTreeSet::new();
    scan(gcode, |r, line| {
        if line.extruding(r) && moving(r, line) && line.comment().contains(role) {
            layers.insert((pos(r, Axis::Z) * 1000.).round() as i64);
        }
    });
    layers.len()
}

#[test]
fn belt_brim_is_laid_at_first_contact() {
    for support in ["0", "1"] {
        let gcode = slice(
            cube(),
            belt_outer(&[("leading_brim_length", "0"), ("extra_brim_width", "0"), ("enable_support", support)]),
        );
        brim_at_first_contact(&gcode);
    }
}

#[test]
fn belt_brim_on_object_layer_precedes_perimeters_once() {
    let config = belt_outer(&[]);
    let mut print = apply(arranged(cube(), &config), config, false);
    let gcode = process_and_export(&mut print).gcode;
    let seq = sequence(&gcode, &["brim", "perimeter"]);
    assert!(seq.len() >= 2);
    assert_eq!(seq[0], "brim");
    assert_eq!(seq[1], "perimeter");
    let object = &print.objects[0];
    let bands = bands(object);
    assert!(bands > 0);
    assert_eq!(role_layers(&gcode, "brim"), bands + apron_bands(object));
    assert!(passes(&gcode, "brim") <= bands);
}

#[test]
fn single_extruder_belt_brim_emits_every_band_once() {
    let config = belt_outer(&[]);
    let mut print = apply(arranged(cube(), &config), config, false);
    let gcode = process_and_export(&mut print).gcode;
    let object = &print.objects[0];
    let expected = bands(object) + apron_bands(object);
    assert!(expected > 0);
    assert_eq!(role_layers(&gcode, "brim"), expected);
    assert_eq!(tools_for_role(&gcode, "brim"), BTreeSet::from([0]));
}

#[test]
fn belt_brim_writes_each_generated_segment_once() {
    let config = belt_outer(&[("leading_brim_length", "6")]);
    let mut print = apply(arranged(cube(), &config), config, false);
    let gcode = process_and_export(&mut print).gcode;
    let expected: usize =
        band_entities(&print.objects[0]).flat_map(|e| e.paths()).map(|p| p.polyline.points.len() - 1).sum();
    assert!(expected > 100);
    let mut actual = 0;
    scan(&gcode, |r, line| {
        actual += usize::from(line.extruding(r) && moving(r, line) && line.comment().contains("brim"));
    });
    assert_eq!(actual, expected);
}

#[test]
fn multifilament_belt_brim_uses_wall_filament_without_doubling() {
    let baseline = passes(&slice(cube(), belt_outer(&[])), "brim");
    assert!(baseline > 0);
    let mut config = belt(2, BELT_OUTER);
    set_options(&mut config, &[("outer_wall_filament_id", "2"), ("inner_wall_filament_id", "2")]);
    let gcode = slice(cube(), config);
    assert_eq!(tools_for_role(&gcode, "brim"), BTreeSet::from([1]));
    assert_eq!(passes(&gcode, "brim"), baseline);
}

fn belt_cubes(count: usize) -> Model {
    let mut model = Model::default();
    for i in 0..count {
        let mut mesh = its_make_cube(20., 20., 20.);
        mesh.translate([0., 40. * i as f32, 0.]);
        let object = model.add_object();
        object.name = "object.stl".into();
        object.add_volume(mesh, ModelVolumeType::ModelPart);
        object.add_instance(Default::default());
        object.ensure_on_bed(false);
    }
    model
}

fn first_move_by_tool(gcode: &str, role: &str) -> BTreeMap<i32, usize> {
    let mut first = BTreeMap::new();
    let mut current = 0;
    let mut index = 0;
    scan(gcode, |r, line| {
        if let Some(next) = tool(line.cmd()) {
            current = next;
        } else if line.extruding(r) {
            index += 1;
            if line.comment().contains(role) {
                first.entry(current).or_insert(index);
            }
        }
    });
    first
}

#[test]
fn each_belt_brim_precedes_its_perimeters_on_its_filament() {
    let mut config = belt(2, BELT_OUTER);
    set_options(&mut config, &[("leading_brim_length", "6")]);
    let mut model = belt_cubes(2);
    for (object, filament) in model.objects.iter_mut().zip(["1", "2"]) {
        set_options(&mut object.config, &[("outer_wall_filament_id", filament), ("inner_wall_filament_id", filament)]);
    }
    let gcode = process_and_export(&mut apply(model, config, false)).gcode;
    assert_eq!(tools_for_role(&gcode, "brim"), BTreeSet::from([0, 1]));
    let brim = first_move_by_tool(&gcode, "brim");
    let walls = first_move_by_tool(&gcode, "perimeter");
    for tool in [0, 1] {
        assert!(brim.contains_key(&tool));
        assert!(walls.contains_key(&tool));
        assert!(brim[&tool] < walls[&tool]);
    }
}

fn extruder_pair() -> Model {
    let mut model = cube();
    super::add_cube(&mut model, "object.stl", 0.);
    for (object, filament) in model.objects.iter_mut().zip(["1", "2"]) {
        set_options(&mut object.config, &[("extruder", filament)]);
    }
    model
}

#[test]
fn belt_inner_only_leading_brim_accepts_prime_tower_and_spiral_vase() {
    let inner =
        [("brim_type", "inner_only"), ("brim_width", "0"), ("leading_brim_length", "6"), ("brim_object_gap", "0")];
    for width in ["0", "4"] {
        let mut config = belt(2, &inner);
        set_options(&mut config, &[("enable_prime_tower", "1"), ("brim_width", width)]);
        let mut print = apply(arranged(extruder_pair(), &config), config, false);
        assert_eq!(print.objects[0].has_belt_brim(&print.settings.config), width == "4");
        assert!(print.validate().error.is_none());
        if width == "4" {
            assert!(!process_and_export(&mut print).gcode.is_empty());
        }
    }
    let mut config = belt(1, &inner);
    set_options(&mut config, &[("spiral_mode", "1")]);
    let print = apply(arranged(cube(), &config), config, false);
    assert!(!print.objects[0].has_belt_brim(&print.settings.config));
    assert!(print.validate().error.is_none());

    let mut config = belt(2, BELT_OUTER);
    set_options(&mut config, &[("enable_belt_purge_tower", "1")]);
    let mut model = arranged(extruder_pair(), &config);
    set_options(&mut model.objects[1].config, &[("belt_purge_tower_object", "1")]);
    let mut print = apply(model, config, false);
    assert!(print.has_belt_purge_tower());
    assert!(print.validate().error.is_none());
    assert!(!process_and_export(&mut print).gcode.is_empty());
}

#[test]
fn belt_brim_spans_many_layers() {
    assert!(passes(&slice(cube(), belt_outer(&[("brim_width", "5")])), "brim") > 10);
}

#[test]
fn belt_brim_is_absent_with_zero_widths() {
    for kind in ["auto_brim", "outer_only", "no_brim"] {
        let gcode = slice(
            cube(),
            belt(
                1,
                &[("brim_type", kind), ("brim_width", "0"), ("leading_brim_length", "0"), ("extra_brim_width", "0")],
            ),
        );
        assert_eq!(passes(&gcode, "brim"), 0, "{kind}");
    }
}

#[test]
fn belt_apron_layers_receive_all_layer_change_placeholders() {
    let config = belt_outer(&[
        ("brim_width", "10"),
        ("leading_brim_length", "30"),
        (
            "layer_change_gcode",
            "G92 E0\n; LC [layer_num] [most_used_physical_extruder_id] [curr_y_acceleration_limit] [curr_accumulated_mass] [curr_layer_mass]\n",
        ),
    ]);
    let mut print = apply(arranged(cube(), &config), config, false);
    let plate = plate::process_valid(&mut print, 0).unwrap();
    let bands = apron_bands(&print.objects[0]);
    assert!(bands > 0);
    let gcode = export(&print, &plate, 0).unwrap().gcode;
    for layer in 0..bands {
        assert!(gcode.contains(&format!("\n; LC {layer} 0 ")), "apron layer {layer}");
    }
}

#[test]
fn leading_length_alone_produces_belt_brim() {
    let config = belt_outer(&[("brim_width", "0"), ("leading_brim_length", "5")]);
    assert!(passes(&slice(cube(), config), "brim") > 0);
}

#[test]
fn leading_brim_length_reaches_further_ahead() {
    let extent = |extra| {
        let config = belt_outer(&[("brim_width", "3"), ("leading_brim_length", extra)]);
        let gcode = slice(cube(), config);
        let mut z = f64::MAX;
        scan(&gcode, |r, line| {
            if line.extruding(r) && line.comment().contains("brim") {
                z = z.min(pos(r, Axis::Z));
            }
        });
        z
    };
    let without = extent("0");
    let with = extent("10");
    assert!(without < f64::MAX);
    assert!(with < f64::MAX);
    assert!(with < without);
}

#[test]
fn every_brim_type_slices_on_a_belt() {
    for kind in [
        "auto_brim",
        "brim_ears",
        "painted",
        "outer_only",
        "inner_only",
        "outer_and_inner",
        "leading_edge_only",
        "no_brim",
    ] {
        let gcode = slice(cube(), belt(1, &[("brim_type", kind), ("brim_width", "5")]));
        assert!(!gcode.is_empty(), "{kind}");
        if kind == "no_brim" {
            assert_eq!(passes(&gcode, "brim"), 0);
        } else if kind != "inner_only" {
            assert!(passes(&gcode, "brim") > 0, "{kind}");
        }
    }
}

fn leading_edge(kind: &str) -> DynamicConfig {
    belt_outer(&[("brim_type", kind), ("brim_width", "5"), ("leading_brim_length", "10"), ("extra_brim_width", "0")])
}

#[test]
fn leading_edge_brim_only_lies_at_first_contact() {
    let leading = slice(cube(), leading_edge("leading_edge_only"));
    let outer = slice(cube(), leading_edge("outer_only"));
    brim_at_first_contact(&leading);
    let leading = role_layers(&leading, "brim");
    let outer = role_layers(&outer, "brim");
    assert!(leading > 0);
    assert!(leading < outer, "{leading} vs {outer}");
}

#[test]
fn leading_edge_brim_ignores_overhang_ahead_of_part() {
    let count = |fin: f64| {
        let mut mesh = its_make_cube(20., 20., 20.);
        if fin > 0. {
            let mut edge = its_make_cube(20., fin + 1., 2.);
            edge.translate([0., -fin as f32, 18.]);
            mesh.merge(&edge);
        }
        role_layers(&slice(mesh_model(mesh, [0.; 3]), leading_edge("leading_edge_only")), "brim")
    };
    for length in [30., 40.] {
        let plain = count(0.);
        let with_fin = count(length);
        assert!(plain > 0);
        assert!(plain.abs_diff(with_fin) <= 1, "fin {length}: {plain} vs {with_fin}");
    }
}

#[test]
fn untilted_belt_gets_no_brim() {
    let gcode =
        slice(cube(), belt(1, &[("belt_slice_rotation", "none"), ("brim_type", "outer_only"), ("brim_width", "5")]));
    assert_eq!(passes(&gcode, "brim"), 0);
}

#[test]
fn belt_brim_does_not_resurrect_skirt() {
    let gcode = slice(cube(), belt(1, &[("brim_type", "outer_only"), ("brim_width", "5"), ("skirt_loops", "2")]));
    assert_eq!(passes(&gcode, "skirt"), 0);
}

fn within_relative(actual: f64, expected: f64, tolerance: f64) {
    near(actual, expected, actual.abs().max(expected.abs()) * tolerance);
}

#[test]
fn belt_brim_lines_have_equal_width() {
    let config = belt_outer(&[("brim_width", "5")]);
    let mut print = apply(arranged(cube(), &config), config, false);
    plate::process_valid(&mut print, 0).unwrap();
    let widths: Vec<f32> = band_entities(&print.objects[0])
        .filter_map(|e| if let ExtrusionEntity::Path(ExtrusionPath { width, .. }) = e { Some(*width) } else { None })
        .collect();
    assert!(widths.len() > 10);
    let lo = widths.iter().copied().fold(f32::MAX, f32::min);
    let hi = widths.iter().copied().fold(f32::MIN, f32::max);
    within_relative(hi.into(), lo.into(), f64::from(1e-4_f32));
}

#[test]
fn belt_apron_survives_another_object_at_same_z() {
    let count = |objects| {
        let config = belt_outer(&[("brim_width", "3"), ("leading_brim_length", "8")]);
        passes(&slice(belt_cubes(objects), config), "brim")
    };
    let one = count(1);
    let two = count(2);
    assert!(one > 0);
    assert!(two as f64 >= 1.8 * one as f64, "{one} vs {two}");
}

#[test]
fn belt_brim_coexists_with_support() {
    let config = belt_outer(&[("leading_brim_length", "6"), ("enable_support", "1")]);
    let gcode = slice(overhang_model(1., [0.; 3]), config);
    assert!(!gcode.is_empty());
    assert!(passes(&gcode, "brim") > 0);
}

fn tagged_values(gcode: &str, feature: &str, tag: &str) -> Vec<f64> {
    let mut active = false;
    let mut values = Vec::new();
    for line in gcode.lines() {
        if let Some(name) = line.strip_prefix(";TYPE:") {
            active = name == feature;
        } else if active && let Some(value) = line.strip_prefix(tag) {
            values.push(value.parse().unwrap());
        }
    }
    values
}

#[test]
fn belt_brim_lattice_keeps_clearance_above_belt() {
    let config = belt_outer(&[
        ("belt_slice_rotation_angle", "25"),
        ("layer_height", "0.3"),
        ("initial_layer_print_height", "0.3"),
        ("outer_wall_line_width", "0.42"),
    ]);
    let gcode = slice(cube(), config);
    let minimum = 0.5 * 0.3 + 0.5 * 0.42 * 25_f64.to_radians().tan();
    let heights = tagged_values(&gcode, "Brim", ";HEIGHT:");
    assert!(!heights.is_empty());
    assert!(heights.iter().map(|h| (h * 1000.).round() as i64).collect::<BTreeSet<_>>().len() > 1);
    for height in heights {
        assert!(height >= minimum - 1e-3, "{height} < {minimum}");
        assert!(height <= 0.3 + 1e-3, "{height}");
    }
}

fn belt_layer_lowest_y(gcode: &str, feature: &str) -> BTreeMap<i64, f64> {
    let mut lowest = BTreeMap::<i64, f64>::new();
    let mut active = false;
    scan(gcode, |r, line| {
        if let Some(name) = line.raw.strip_prefix(";TYPE:") {
            active = name == feature;
        } else if active && line.extruding(r) && moving(r, line) {
            let y = pos(r, Axis::Y).min(next(r, line, Axis::Y));
            let z = (next(r, line, Axis::Z) * 1000.).round() as i64;
            lowest.entry(z).and_modify(|old| *old = old.min(y)).or_insert(y);
        }
    });
    lowest
}

fn typical_clearance(walls: BTreeMap<i64, f64>) -> f64 {
    let mut votes = BTreeMap::<i64, usize>::new();
    for y in walls.into_values() {
        *votes.entry((y * 1000.).round() as i64).or_default() += 1;
    }
    // On a tie std::max_element takes the first (smallest Y) entry.
    let (&y, _) = votes.iter().rev().max_by_key(|&(_, count)| count).unwrap();
    0.001 * y as f64
}

#[test]
fn belt_brim_sits_as_high_as_outer_wall() {
    for layer_height in ["0.2", "0.32"] {
        for width in ["0", "0.6"] {
            for compensation in ["0", "0.05", "-0.05", "0.25"] {
                let config = belt_outer(&[
                    ("layer_height", layer_height),
                    ("initial_layer_print_height", layer_height),
                    ("outer_wall_line_width", "0.4"),
                    ("initial_layer_line_width", width),
                    ("xy_contour_compensation", compensation),
                    ("print_flow_ratio", "1"),
                    ("brim_flow_ratio", "1"),
                    ("filament_diameter", "1.75"),
                ]);
                let gcode = slice(cube(), config);
                let brim = belt_layer_lowest_y(&gcode, "Brim");
                let walls = belt_layer_lowest_y(&gcode, "Outer wall");
                assert!(!brim.is_empty(), "{layer_height}, {width}, {compensation}");
                assert!(!walls.is_empty());
                let wall_y = typical_clearance(walls);
                for y in brim.into_values() {
                    near(y, wall_y, 0.005);
                }

                let area = 0.25 * std::f64::consts::PI * 1.75 * 1.75;
                let pitch = layer_height.parse::<f64>().unwrap() * 2_f64.sqrt();
                let mut long = 0;
                let mut clearance = 0.;
                let mut in_brim = false;
                scan(&gcode, |r, line| {
                    if let Some(name) = line.raw.strip_prefix(";TYPE:") {
                        in_brim = name == "Brim";
                    } else if let Some(height) = line.raw.strip_prefix(";HEIGHT:") {
                        clearance = height.parse().unwrap();
                    } else if in_brim && line.extruding(r) && line.dist_xy(r) >= 1. {
                        long += 1;
                        within_relative(
                            f64::from(line.dist(r, Axis::E) / line.dist_xy(r)) * area,
                            pitch * clearance,
                            0.01,
                        );
                    }
                });
                assert!(long > 20);
            }
        }
    }
}

#[test]
fn belt_brim_follows_wall_at_belt_instead_of_modifier_width() {
    let config = belt_outer(&[("outer_wall_line_width", "0.6")]);
    let mut modifier = its_make_cube(22., 22., 11.);
    modifier.translate([-1., -1., 10.]);
    let mut model = cube();
    let volume = model.objects[0].add_volume(modifier, ModelVolumeType::ParameterModifier);
    set_options(&mut volume.config, &[("outer_wall_line_width", "0.4")]);
    let gcode = process_and_export(&mut apply(model, config, false)).gcode;
    let widths: BTreeSet<_> =
        tagged_values(&gcode, "Outer wall", ";WIDTH:").into_iter().map(|v| (v * 100.).round() as i64).collect();
    assert!(widths.contains(&40), "{widths:?}");
    assert!(widths.contains(&60), "{widths:?}");
    let brim = belt_layer_lowest_y(&gcode, "Brim");
    let walls = belt_layer_lowest_y(&gcode, "Outer wall");
    assert!(!brim.is_empty());
    let wall_y = typical_clearance(walls);
    near(wall_y, 0.1 + 0.3, 0.005);
    for y in brim.into_values() {
        near(y, wall_y, 0.005);
    }
}

#[test]
fn belt_brim_lines_print_with_first_layer_settings() {
    for height in ["0.2", "0.08"] {
        let config = belt_outer(&[
            ("layer_height", height),
            ("initial_layer_print_height", "0.2"),
            ("outer_wall_line_width", "0.45"),
            ("z_hop", "0"),
            ("travel_speed", "200"),
            ("initial_layer_travel_speed", "50"),
            ("initial_layer_speed", "15"),
            ("filament_max_volumetric_speed", "20"),
            ("slow_down_for_layer_cooling", "0"),
            ("close_fan_the_first_x_layers", "1"),
            ("full_fan_speed_layer", "0"),
            ("fan_min_speed", "100"),
            ("fan_max_speed", "100"),
            ("fan_cooling_layer_time", "1000"),
            ("reduce_fan_stop_start_freq", "0"),
        ]);
        let gcode = slice(cube(), config);
        let (mut brim_lines, mut fast_travels, mut brim_moves, mut brim_fast, mut brim_fan_on, mut fan_on_moves) =
            (0, 0, 0, 0, 0, 0);
        let (mut travelled, mut fan_on, mut in_brim) = (false, false, false);
        let mut travel_feedrate = 0.;
        scan(&gcode, |r, line| {
            if let Some(kind) = line.raw.strip_prefix(";TYPE:") {
                in_brim = kind == "Brim";
            } else if line.cmd() == "M107" {
                fan_on = false;
            } else if line.cmd() == "M106" {
                fan_on = line
                    .raw
                    .split_once('S')
                    .and_then(|(_, tail)| tail.split_whitespace().next())
                    .and_then(|speed| speed.parse::<f64>().ok())
                    .is_some_and(|speed| speed > 0.);
            } else if line.cmd() == "G1" && moving(r, line) {
                if !line.extruding(r) {
                    travel_feedrate = next(r, line, Axis::F);
                    travelled = true;
                    return;
                }
                fan_on_moves += usize::from(fan_on);
                if in_brim {
                    if travelled {
                        brim_lines += 1;
                        fast_travels += usize::from((travel_feedrate - 50. * 60.).abs() > 1.);
                    }
                    brim_moves += 1;
                    brim_fast += usize::from((next(r, line, Axis::F) - 15. * 60.).abs() > 1.);
                    brim_fan_on += usize::from(fan_on);
                }
                travelled = false;
            }
        });
        assert!(brim_lines > 20, "{height}: {brim_lines} lines, {brim_moves} moves");
        assert!(fan_on_moves > 0);
        assert_eq!(fast_travels, 0);
        assert_eq!(brim_fast, 0);
        assert_eq!(brim_fan_on, 0);
    }
}

#[test]
fn belt_brim_slices_when_every_object_is_a_flush_target() {
    let mut config = belt(2, BELT_OUTER);
    set_options(&mut config, &[("flush_into_objects", "1"), ("flush_into_infill", "1")]);
    let mut print = apply(arranged(extruder_pair(), &config), config, false);
    assert!(print.validate().error.is_none());
    let output = process_and_export(&mut print).gcode;
    assert!(output.contains(";TYPE:Brim"));
}
