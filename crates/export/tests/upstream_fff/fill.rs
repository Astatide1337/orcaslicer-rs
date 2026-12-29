//! OrcaSlicer v2.5.5, tests/fff_print/test_fill.cpp.
//! "Adjusted solid distance" and the disabled macOS-sensitive section of
//! "Pattern path length" are compiled out upstream.

use super::{
    Axis, DynamicConfig, GCodeReader, Model, ModelVolumeType, Print, apply, arranged, export, mesh_model, plate,
    set_options, settings,
};
use orca_config::{
    enums::{AdaptiveInfillGradient, AdaptiveInfillMode, InfillPattern, IroningType},
    static_config::PrintRegionConfig,
};
use orca_fill::{
    AdaptiveInfillField, AdaptiveTpms, Equation, FieldSlice, Fill, FillExtrusion, FillParams, PlaneBounds, PlanePath,
    SurfaceFillOrder, SweepLayer, WallPattern, join_close_ends, multiline_fill,
};
use orca_geometry::{
    EndType, ExPolygon, Join, MultiPoint, Point, Polygon, Polyline, SPARSE_INFILL_RESOLUTION, Safety, Scale,
    ScaledLines, SurfaceType, diff, diff_ex_clipped, diff_pl, intersection, intersection_pl, offset, offset_ex,
    offset_lines, union,
};
use orca_mesh::IndexedTriangleSet;
use orca_slicer::print::{InfillData, Layer, LayerRegion};
use orca_toolpath::{ExtrusionEntity as Entity, ExtrusionRole as Role, Flow, FlowRole};
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

fn slice(size: f64, options: &[(&str, &str)]) -> Print {
    let mut model = mesh_model(orca_mesh::its_make_cube(size, size, size), [0.; 3]);
    model.objects[0].name = "object.stl".into();
    let config = settings(options);
    let mut print = apply(arranged(model, &config), config, false);
    plate::process_valid(&mut print, 0).unwrap();
    print
}

fn angles(print: &Print, role: impl Fn(Role) -> bool) -> Vec<i32> {
    print.objects[0]
        .layers
        .iter()
        .map(|layer| {
            let mut weights = BTreeMap::<i32, f64>::new();
            for region in &layer.regions {
                for entity in &region.fills.flatten(false).entities {
                    for path in entity.paths().iter().filter(|p| role(p.role)) {
                        for pair in path.polyline.points.windows(2) {
                            let dx = (pair[1].x - pair[0].x) as f64;
                            let dy = (pair[1].y - pair[0].y) as f64;
                            let length = dx.hypot(dy);
                            if length > 0. {
                                let degrees = (dy.atan2(dx).to_degrees().round() as i32).rem_euclid(180);
                                *weights.entry(degrees).or_default() += length;
                            }
                        }
                    }
                }
            }
            weights.into_iter().rev().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(-1, |(angle, _)| angle)
        })
        .collect()
}

fn solid(role: Role) -> bool {
    role.is_solid_infill() && role != Role::Ironing
}

const SOLID: &[(&str, &str)] =
    &[("sparse_infill_density", "100%"), ("internal_solid_infill_pattern", "monotonic"), ("layer_height", "0.2")];

fn solid_slice(size: f64, options: &[(&str, &str)]) -> Print {
    slice(size, &[SOLID, options].concat())
}

#[test]
fn infill_rotation_template_is_unaffected_by_a_raft() {
    for template in ["+45", "0,25,50,75,100,125,150"] {
        let at = |rafts| {
            angles(&solid_slice(20., &[("solid_infill_rotate_template", template), ("raft_layers", rafts)]), solid)
        };
        for raft in ["1", "3"] {
            let without = at("0");
            let with = at(raft);
            assert_eq!(without.len(), 100);
            assert_eq!(with.len(), without.len());
            assert!(!without.contains(&-1));
            assert_eq!(with, without, "{template}, {raft}");
        }
    }
}

#[test]
fn sparse_infill_rotation_template_turns_each_layer() {
    let print = slice(
        10.,
        &[
            ("sparse_infill_rotate_template", "0,25,50,75,100,125,150"),
            ("sparse_infill_density", "40%"),
            ("sparse_infill_pattern", "rectilinear"),
            ("top_shell_layers", "0"),
            ("bottom_shell_layers", "0"),
            ("layer_height", "0.2"),
        ],
    );
    let actual = angles(&print, |role| role == Role::InternalInfill);
    assert_eq!(actual.len(), 50);
    assert!(!actual.contains(&-1));
    assert!(actual.iter().copied().eq([0, 25, 50, 75, 100, 125, 150].into_iter().cycle().take(actual.len())));
}

#[test]
fn infill_rotation_template_holds_each_angle_for_n_layers() {
    let actual = angles(&solid_slice(10., &[("solid_infill_rotate_template", "+45#2")]), solid);
    assert_eq!(actual.len(), 50);
    assert!(!actual.contains(&-1));
    let runs: Vec<_> = actual.chunk_by(|a, b| a == b).map(<[i32]>::len).collect();
    assert!(runs.len() > 3);
    assert!(runs[1..runs.len() - 1].iter().all(|&run| run == 2));
}

#[test]
fn z_antialiasing_keeps_the_rotation_step() {
    let actual = angles(
        &solid_slice(10., &[("solid_infill_rotate_template", "+45"), ("zaa_enabled", "1"), ("zaa_min_z", "0.05")]),
        solid,
    );
    assert!(actual.len() > 10);
    assert!(!actual.contains(&-1));
    let mut steps = 0;
    for pair in actual.windows(2) {
        let delta = (pair[1] - pair[0]).rem_euclid(180);
        assert_eq!(delta % 45, 0, "{pair:?}");
        assert!(delta <= 45, "{pair:?}");
        steps += usize::from(delta == 45);
    }
    assert!(steps > 0);
}

#[test]
fn ironing_follows_the_solid_infill_rotation_template() {
    let print = solid_slice(
        10.,
        &[
            ("solid_infill_rotate_template", "+45"),
            ("top_surface_pattern", "monotonic"),
            ("ironing_type", "solid"),
            ("ironing_angle", "0"),
            ("ironing_angle_fixed", "0"),
        ],
    );
    let ironing = angles(&print, |role| role == Role::Ironing);
    let solid = angles(&print, solid);
    assert_eq!(ironing.len(), solid.len());
    let mut compared = 0;
    for (i, (&iron, &fill)) in ironing.iter().zip(&solid).enumerate() {
        if iron != -1 && fill != -1 {
            assert_eq!(iron, fill, "layer {i}");
            compared += 1;
        }
    }
    assert!(compared > ironing.len() / 2);
}

fn ironing_config(kind: IroningType, filament: i32, top: i32, bottom: i32) -> PrintRegionConfig {
    PrintRegionConfig {
        ironing_type: kind,
        top_surface_filament_id: filament,
        top_shell_layers: top,
        bottom_shell_layers: bottom,
        outer_wall_filament_id: 1,
        wall_loops: 2,
        ..Default::default()
    }
}

#[test]
fn ironing_all_solid_uses_the_top_surface_filament() {
    let config = ironing_config(IroningType::AllSolid, 2, 3, 1);
    for topmost in [false, true] {
        assert_eq!(Layer::choose_ironing_extruder(&config, false, topmost), Some(2));
    }
}

#[test]
fn ironing_top_surfaces_with_top_shells_uses_the_top_surface_filament() {
    let config = ironing_config(IroningType::TopSurfaces, 3, 2, 1);
    assert_eq!(Layer::choose_ironing_extruder(&config, false, false), Some(3));
}

#[test]
fn ironing_without_top_shells_requires_spiral_mode_and_two_bottom_shells() {
    let one = ironing_config(IroningType::TopSurfaces, 1, 0, 1);
    let two = ironing_config(IroningType::TopSurfaces, 1, 0, 2);
    assert_eq!(Layer::choose_ironing_extruder(&two, true, false), Some(1));
    assert_eq!(Layer::choose_ironing_extruder(&one, true, false), None);
    assert_eq!(Layer::choose_ironing_extruder(&two, false, false), None);
}

#[test]
fn topmost_ironing_only_applies_to_the_topmost_layer() {
    let config = ironing_config(IroningType::TopmostOnly, 4, 3, 1);
    assert_eq!(Layer::choose_ironing_extruder(&config, false, true), Some(4));
    assert_eq!(Layer::choose_ironing_extruder(&config, false, false), None);
}

#[test]
fn ironing_off_never_irons() {
    let config = ironing_config(IroningType::NoIroning, 1, 3, 1);
    for spiral in [false, true] {
        assert_eq!(Layer::choose_ironing_extruder(&config, spiral, true), None);
    }
}

#[test]
fn ironing_spacing_below_the_minimum_uses_the_minimum() {
    for pattern in ["rectilinear", "concentric"] {
        for via_filament in [false, true] {
            let at = |spacing| {
                let mut options = vec![("ironing_type", "top"), ("ironing_pattern", pattern), ("layer_height", "0.2")];
                if via_filament {
                    options.extend([("ironing_spacing", "0.1"), ("filament_ironing_spacing", spacing)]);
                } else {
                    options.push(("ironing_spacing", spacing));
                }
                let print = slice(20., &options);
                let scale = print.settings.scale;
                let mut count = 0;
                let mut length = 0.;
                for region in print.objects[0].layers.iter().flat_map(|layer| &layer.regions) {
                    for entity in &region.fills.flatten(false).entities {
                        if entity.role() == Role::Ironing {
                            count += 1;
                            length += scale.factor() * entity.length().unwrap();
                        }
                    }
                }
                (count, length)
            };
            for spacing in ["0", "0.001"] {
                let clamped = at(spacing);
                let minimum = at("0.05");
                assert!(minimum.0 > 0);
                assert_eq!(clamped.0, minimum.0);
                assert!((clamped.1 - minimum.1).abs() <= 1e-9 * clamped.1.abs().max(minimum.1.abs()));
            }
        }
    }
}

fn point(x: f64, y: f64) -> Point {
    Point::new_scale(Scale::Standard, x, y)
}

#[test]
fn concentric_fill_at_zero_spacing_returns_no_paths() {
    let mut fill = Fill { spacing: 0., overlap: 0., loop_clipping: 0, scale: Scale::Standard };
    let square = ExPolygon {
        contour: Polygon::new(vec![point(0., 0.), point(10., 0.), point(10., 10.), point(0., 10.)]),
        holes: vec![],
    };
    let params = FillParams {
        density: 1.,
        anchor_length: 0.,
        anchor_length_max: 0.,
        dont_sort: false,
        multiline: 1,
        order: SurfaceFillOrder::Default,
        dont_adjust: false,
        smooth_factor: 0.,
        resolution: 0.,
    };
    assert!(fill.concentric(&square, params).is_empty());
}

#[test]
fn solid_infill_direction_offsets_every_layer_without_a_template() {
    let at = |direction| angles(&solid_slice(10., &[("solid_infill_direction", direction)]), solid);
    let zero = at("0");
    let thirty = at("30");
    assert_eq!(zero.len(), thirty.len());
    assert!(!zero.contains(&-1));
    for (i, (&a, &b)) in zero.iter().zip(&thirty).enumerate() {
        assert_eq!((b - a).rem_euclid(180), 30, "layer {i}");
    }
}

fn line(a: (f64, f64), b: (f64, f64)) -> Polyline {
    Polyline::new(vec![point(a.0, a.1), point(b.0, b.1)])
}

fn join(lines: &mut Vec<Polyline>, reverse: bool) {
    join_close_ends(lines, Scale::Standard.scale(1.5), reverse, Scale::Standard);
}

#[test]
fn adjacent_infill_line_ends_join_into_one_path() {
    let mut paths = vec![line((0., 0.), (10., 0.)), line((0., 1.), (10., 1.)), line((0., 20.), (10., 20.))];
    join(&mut paths, true);
    assert_eq!(paths.len(), 2);
    let path = paths.iter().find(|p| p.points.len() == 4).unwrap();
    assert!((Scale::Standard.factor() * path.length() - 21.).abs() <= 1e-6);
    assert_ne!(path.points.first(), path.points.last());
}

#[test]
fn joined_infill_prints_each_line_once() {
    let mut paths = vec![line((0., 0.), (10., 0.)), line((0., 1.), (10., 1.)), line((10., -1.), (0., -1.))];
    join(&mut paths, true);
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].points.len(), 6);
    assert!((Scale::Standard.factor() * paths[0].length() - 32.).abs() <= 1e-6);
}

#[test]
fn infill_line_ends_do_not_join_across_another_line() {
    let mut paths = vec![line((0., 0.), (10., 0.)), line((0., 1.), (10., 1.)), line((-5., 0.5), (5., 0.5))];
    join(&mut paths, true);
    assert_eq!(paths.len(), 2);
    let path = paths.iter().find(|p| p.points.len() == 4).unwrap();
    assert_eq!(path.points.first().unwrap().x, 0);
    assert_eq!(path.points.last().unwrap().x, 0);
}

#[test]
fn infill_lines_that_cannot_reverse_join_only_end_to_start() {
    let (a, b, c, d) = (point(0., 0.), point(10., 0.), point(10., 1.), point(0., 1.));
    let mut paths = vec![Polyline::new(vec![a, b]), Polyline::new(vec![d, c])];
    join(&mut paths, false);
    assert_eq!(paths.len(), 2);
    let mut paths = vec![Polyline::new(vec![c, d]), Polyline::new(vec![a, b])];
    join(&mut paths, false);
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].points.len(), 4);
    let position = |p| paths[0].points.iter().position(|&q| q == p).unwrap();
    assert!(position(a) < position(b));
    assert!(position(c) < position(d));
}

struct SparseShape {
    points: usize,
    turns: usize,
    paths: usize,
    length: f64,
    sequence: u64,
}

fn sparse_shape(print: &Print) -> SparseShape {
    let mut shape = SparseShape { points: 0, turns: 0, paths: 0, length: 0., sequence: 14695981039346656037 };
    for region in print.objects[0].layers.iter().flat_map(|layer| &layer.regions) {
        for entity in &region.fills.flatten(false).entities {
            for path in entity.paths().iter().filter(|p| p.role == Role::InternalInfill) {
                let points = &path.polyline.points;
                shape.paths += 1;
                shape.points += points.len();
                for point in points {
                    for coordinate in [point.x, point.y, point.z] {
                        shape.sequence = (shape.sequence ^ coordinate as u64).wrapping_mul(1099511628211);
                    }
                }
                for pair in points.windows(2) {
                    shape.length += ((pair[1].x - pair[0].x) as f64).hypot((pair[1].y - pair[0].y) as f64);
                }
                for p in points.windows(3) {
                    let (x, y) = ((p[1].x - p[0].x) as f64, (p[1].y - p[0].y) as f64);
                    let (u, v) = ((p[2].x - p[1].x) as f64, (p[2].y - p[1].y) as f64);
                    let (incoming, outgoing) = (x.hypot(y), u.hypot(v));
                    if incoming > 0.
                        && outgoing > 0.
                        && (x / incoming) * (u / outgoing) + (y / incoming) * (v / outgoing) < 0.9
                    {
                        shape.turns += 1;
                    }
                }
            }
        }
    }
    shape
}

fn sparse(pattern: &str, density: &str, options: &[(&str, &str)]) -> SparseShape {
    sparse_shape(&slice(
        20.,
        &[
            &[("sparse_infill_pattern", pattern), ("sparse_infill_density", density), ("layer_height", "0.2")][..],
            options,
        ]
        .concat(),
    ))
}

#[test]
fn lightning_infill_is_repeatable_in_one_process() {
    let first = sparse("lightning", "50%", &[]);
    let second = sparse("lightning", "50%", &[]);
    assert!(first.paths > 0);
    assert_eq!(second.paths, first.paths);
    assert_eq!(second.points, first.points);
    assert_eq!(second.turns, first.turns);
    assert_eq!(second.length, first.length);
    assert_eq!(second.sequence, first.sequence);
}

fn rounded_infill(pattern: &str, density: &str, options: &[(&str, &str)]) {
    let at = |factor| sparse(pattern, density, &[options, &[("sparse_infill_smooth_factor", factor)]].concat());
    let sharp = at("0%");
    let smooth = at("100%");
    assert!(sharp.points > 0, "{pattern}");
    assert!(smooth.points > sharp.points, "{pattern}");
    assert!(smooth.turns < sharp.turns, "{pattern}");
    assert!(smooth.length < sharp.length, "{pattern}");
}

#[test]
fn lightning_smooth_factor_rounds_branch_turns() {
    rounded_infill("lightning", "15%", &[]);
}

#[test]
fn concentric_smooth_factor_rounds_loops() {
    rounded_infill("concentric", "20%", &[]);
}

#[test]
fn cross_hatch_smooth_factor_rounds_transition_layers() {
    rounded_infill("crosshatch", "20%", &[]);
}

#[test]
fn trapezoidal_grid_only_rounds_with_more_than_one_line() {
    rounded_infill("grid", "20%", &[("fill_multiline", "2")]);
    let at = |factor| sparse("grid", "20%", &[("fill_multiline", "1"), ("sparse_infill_smooth_factor", factor)]);
    let sharp = at("0%");
    let smooth = at("100%");
    assert!(sharp.points > 0);
    assert_eq!(smooth.points, sharp.points);
    assert_eq!(smooth.length, sharp.length);
}

#[test]
fn three_dimensional_honeycomb_smooth_factor_rounds_waves() {
    rounded_infill("3dhoneycomb", "20%", &[]);
}

#[test]
fn adaptive_tpms_options_leave_inapplicable_infill_unchanged() {
    for (pattern, adaptive) in [
        ("tpmsd", "disabled"),
        ("tpmsfk", "disabled"),
        ("gyroid", "disabled"),
        ("grid", "lobes"),
        ("grid", "stepped_shells"),
        ("grid", "smooth_blend"),
        ("grid", "distance_warp"),
        ("grid", "normal_z"),
    ] {
        let expected = sparse(pattern, "20%", &[]);
        assert!(expected.paths > 0);
        let tuned = sparse(
            pattern,
            "20%",
            &[
                ("adaptive_infill_mode", adaptive),
                ("adaptive_infill_interior_density", "40%"),
                ("adaptive_infill_gradient", "exponential"),
            ],
        );
        assert_eq!(tuned.sequence, expected.sequence, "{pattern} {adaptive}");
    }
}

#[test]
fn adaptive_gyroid_ignores_z_buckling_optimization() {
    let at = |optimized| sparse("gyroid", "10%", &[("gyroid_optimized", optimized), ("adaptive_infill_mode", "lobes")]);
    let expected = at("0");
    assert!(expected.paths > 0);
    assert_eq!(at("1").sequence, expected.sequence);
}

fn polygon(points: &[(f64, f64)]) -> ExPolygon {
    ExPolygon { contour: Polygon::new(points.iter().map(|&(x, y)| point(x, y)).collect()), holes: vec![] }
}

fn rectangle(x: f64, y: f64, w: f64, h: f64) -> ExPolygon {
    polygon(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])
}

fn direct_params(density: f32, smooth_factor: f64) -> FillParams {
    FillParams {
        density,
        smooth_factor,
        anchor_length: 0.,
        anchor_length_max: 0.,
        dont_sort: false,
        multiline: 1,
        order: SurfaceFillOrder::Default,
        dont_adjust: true,
        resolution: 0.,
    }
}

const SPACING: f64 = 0.45;

fn spiral(shape: &ExPolygon) -> Vec<Polyline> {
    Fill { spacing: SPACING, overlap: 0.5 * SPACING, loop_clipping: 0, scale: Scale::Standard }
        .spiral_inset(shape, direct_params(1., 0.))
}

#[test]
fn spiral_inset_drops_loops_shorter_than_end_clipping() {
    let paths = spiral(&rectangle(0., 0., 0.05, 0.05));
    assert!(paths.iter().all(|p| p.points.len() >= 2));
    let paths = spiral(&rectangle(0., 0., 5., 5.));
    assert_eq!(paths.len(), 1);
    assert!(paths[0].points.len() >= 2);
}

#[test]
fn spiral_inset_keeps_islands_on_separate_paths() {
    let lobes = [rectangle(0., 0., 6., 6.), rectangle(6., 2.9, 4., 0.2), rectangle(10., 0., 6., 6.)];
    let shape = orca_geometry::union_ex(&lobes[..]).remove(0);
    let paths = spiral(&shape);
    assert!(paths.len() >= 2);
    let within = orca_geometry::offset_ex(&shape, Scale::Standard.scaled_epsilon() as f32, orca_geometry::Join::MITER);
    assert_eq!(within.len(), 1);
    for path in paths {
        assert!(path.points.len() >= 2);
        assert!(within[0].contains_polyline(&path));
    }
}

#[test]
fn spiral_inset_stays_connected_across_sharp_corners() {
    let shape = polygon(&[(0., 0.), (30., 0.), (15., 4.)]);
    let paths = spiral(&shape);
    assert_eq!(paths.len(), 1);
    let within = orca_geometry::offset_ex(&shape, Scale::Standard.scaled_epsilon() as f32, orca_geometry::Join::MITER);
    assert_eq!(within.len(), 1);
    for path in paths {
        assert!(within[0].contains_polyline(&path));
    }
}

#[test]
fn spiral_inset_starts_on_a_convex_corner() {
    let shape = polygon(&[(0., 0.), (0., 10.), (-16., 18.), (-16., -2.), (-8., -16.), (18., -16.), (10., 0.)]);
    let paths = spiral(&shape);
    assert!(!paths.is_empty());
    for path in paths {
        for pair in path.points.windows(2) {
            let (x, y) = ((pair[1].x - pair[0].x) as f64, (pair[1].y - pair[0].y) as f64);
            let angle = (y.atan2(x).to_degrees() + 180.) % 180.;
            if (angle - 45.).abs() <= 25. {
                assert!(x.hypot(y) <= Scale::Standard.scaled(1.5 * SPACING) as f64, "{angle}");
            }
        }
    }
}

#[test]
fn honeycomb_smooth_factor_rounds_cell_corners() {
    let fill = Fill { spacing: SPACING, overlap: 0., loop_clipping: 0, scale: Scale::Standard };
    let shape = rectangle(0., 0., 50., 50.);
    let at = |factor| fill.honeycomb(&shape, direct_params(0.1, factor), 0., 0, shape.extents().center());
    let sharp = at(0.);
    let smooth = at(1.);
    let point_count = |paths: &[Polyline]| paths.iter().map(|p| p.points.len()).sum::<usize>();
    let sharpest_turn_cosine = |paths: &[Polyline]| {
        paths.iter().flat_map(|p| p.points.windows(3)).fold(1_f64, |sharpest, p| {
            let (x, y) = ((p[1].x - p[0].x) as f64, (p[1].y - p[0].y) as f64);
            let (u, v) = ((p[2].x - p[1].x) as f64, (p[2].y - p[1].y) as f64);
            let (incoming, outgoing) = (x.hypot(y), u.hypot(v));
            sharpest.min((x / incoming) * (u / outgoing) + (y / incoming) * (v / outgoing))
        })
    };
    assert!(!sharp.is_empty());
    assert_eq!(smooth.len(), sharp.len());
    assert!(point_count(&smooth) > point_count(&sharp));
    assert!(sharpest_turn_cosine(&sharp) < 0.6);
    assert!(sharpest_turn_cosine(&smooth) > 0.9);
}

#[test]
fn smoothed_concentric_infill_stays_inside_the_fill_region() {
    let thin = polygon(&[(0., 0.), (20., 0.), (20., 1.2), (1.2, 1.2), (1.2, 20.), (0., 20.)]);
    let mut holed = rectangle(0., 0., 50., 50.);
    holed.holes.push(polygon(&[(30., 20.), (30., 30.), (20., 30.), (20., 20.)]).contour);
    for (thin, shape) in [(true, thin), (false, holed)] {
        let at = |factor| {
            Fill { spacing: SPACING, overlap: 0., loop_clipping: 0, scale: Scale::Standard }
                .concentric(&shape, direct_params(0.1, factor))
        };
        let sharp = at(0.);
        let smooth = at(1.);
        assert!(!sharp.is_empty());
        let bounds =
            orca_geometry::offset_ex(&shape, Scale::Standard.scaled_epsilon() as f32, orca_geometry::Join::MITER);
        assert!(orca_geometry::diff_pl(&sharp, &bounds).is_empty());
        assert!(orca_geometry::diff_pl(&smooth, &bounds).is_empty());
        if !thin {
            let point_count = |paths: &[Polyline]| paths.iter().map(|p| p.points.len()).sum::<usize>();
            assert!(point_count(&smooth) > point_count(&sharp));
        }
    }
}

const SCALE: Scale = Scale::Standard;

fn sweep(pattern: InfillPattern, shape: &ExPolygon, angle: f32, layer: usize, z: f64) -> SweepLayer {
    SweepLayer {
        pattern,
        angle,
        layer,
        z,
        bounds: shape.extents(),
        lattice_angles: [0.; 2],
        overhang_angle: 0.,
        link_max_length: 0,
        horizontal_move: 0.,
        symmetry_axis: None,
    }
}

fn connected_params(density: f32) -> FillParams {
    FillParams { anchor_length: 1000., anchor_length_max: 1000., ..direct_params(density, 0.) }
}

fn direct_fill(spacing: f64) -> Fill {
    Fill { spacing, overlap: 0., loop_clipping: 0, scale: SCALE }
}

fn rectilinear_paths(shape: &ExPolygon, angle: f32, spacing: f64, params: FillParams) -> Vec<Polyline> {
    direct_fill(spacing).rectilinear(shape, params, sweep(InfillPattern::Rectilinear, shape, angle, 0, 0.))
}

fn assert_one_path_with_reference_length_difference(paths: &[Polyline]) {
    assert_eq!(paths.len(), 1);
    // Upstream checks the difference from 400 mm, with an open tolerance boundary.
    assert!((paths[0].length() - SCALE.scale(400.)).abs() > SCALE.scaled_epsilon());
}

#[test]
fn pattern_path_length_square() {
    let mut shape = rectangle(0., 0., 100., 100.);
    for _ in 0..4 {
        let paths = rectilinear_paths(&shape, -FRAC_PI_2 as f32, 5., connected_params(0.1));
        assert_one_path_with_reference_length_difference(&paths);
        shape.contour.points.rotate_left(1);
    }
}

#[test]
fn pattern_path_length_diamond_with_endpoints_on_grid() {
    let shape = polygon(&[(0., 0.), (100., 0.), (150., 50.), (100., 100.), (0., 100.), (-50., 50.)]);
    assert_eq!(rectilinear_paths(&shape, -FRAC_PI_2 as f32, 5., connected_params(0.1)).len(), 1);
}

#[test]
fn pattern_path_length_square_with_hole() {
    let mut shape = rectangle(0., 0., 100., 100.);
    let mut hole = rectangle(25., 25., 50., 50.).contour;
    hole.points.reverse();
    shape.holes.push(hole);
    let bounds = offset(&shape, (10. * SCALE.scaled_epsilon()) as f32, Join::MITER);
    for angle in [-FRAC_PI_2, -FRAC_PI_4, -PI, FRAC_PI_2, PI] {
        for spacing in [25., 5., 7.5, 8.5] {
            let paths = rectilinear_paths(&shape, angle as f32, 5., connected_params(5. / spacing));
            assert!((1..=3).contains(&paths.len()), "{angle} {spacing}: {}", paths.len());
            assert!(diff_pl(&paths, &bounds).is_empty(), "{angle} {spacing}");
        }
    }
}

#[test]
fn pattern_path_length_missing_infill_segments_regression() {
    let shape = ExPolygon {
        contour: Polygon::new(vec![
            Point::new(25771516, 14142125),
            Point::new(14142138, 25771515),
            Point::new(2512749, 14142131),
            Point::new(14142125, 2512749),
        ]),
        holes: vec![],
    };
    let params = FillParams { dont_adjust: false, ..connected_params(1.) };
    let paths = direct_fill(0.654498).rectilinear(
        &shape,
        params,
        sweep(InfillPattern::Rectilinear, &shape, FRAC_PI_4 as f32, 66, 20.15),
    );
    assert_one_path_with_reference_length_difference(&paths);
}

#[test]
fn pattern_path_length_rotated_square() {
    let mut shape = rectangle(0., 0., 50., 50.);
    let layer = sweep(InfillPattern::Rectilinear, &shape, 0., 0, 0.);
    let flow = Flow::new(0.69, 0.50, 0.4).unwrap();
    let mut fill = direct_fill(f64::from(flow.spacing));
    let params = FillParams { dont_adjust: false, ..connected_params(1.) };
    for angle in [0., 45.] {
        shape.rotate(angle, Point::new(0, 0));
        assert_eq!(fill.rectilinear(&shape, params, layer).len(), 1);
    }
}

fn beads(paths: &[Polyline], radius: f32) -> Vec<Polygon> {
    offset_lines(paths, radius, Join::SQUARE, EndType::Butt, 0.)
}

fn assert_solid_surface_filled(shape: &ExPolygon, width: f32, angle: f32, density: f32) {
    let flow = Flow::new(width, width, 0.4).unwrap();
    let mut fill = direct_fill(f64::from(flow.spacing));
    let params = FillParams { dont_adjust: false, ..connected_params(density) };
    let paths = fill.rectilinear(shape, params, sweep(InfillPattern::Rectilinear, shape, angle, 0, 0.));
    let covered = beads(&paths, SCALE.scale(fill.spacing / 2. + orca_geometry::EPSILON) as f32);
    let target = orca_geometry::offset_ex(shape, -0.2 * SCALE.scale(f64::from(width)) as f32, Join::MITER);
    let uncovered = diff_ex_clipped(&target, &covered, Safety::Offset, SCALE);
    assert!(uncovered.iter().all(|gap| gap.area() < SCALE.scale(f64::from(width)).powi(2)));
}

#[test]
fn pattern_path_length_solid_surface_with_curved_notches() {
    let shape = ExPolygon {
        contour: Polygon::new(
            [
                (59515297, 5422499),
                (59531249, 5578697),
                (59695801, 6123186),
                (59965713, 6630228),
                (60328214, 7070685),
                (60773285, 7434379),
                (61274561, 7702115),
                (61819378, 7866770),
                (62390306, 7924789),
                (62958700, 7866744),
                (63503012, 7702244),
                (64007365, 7434357),
                (64449960, 7070398),
                (64809327, 6634999),
                (65082143, 6123325),
                (65245005, 5584454),
                (65266967, 5422499),
                (66267307, 5422499),
                (66269190, 8310081),
                (66275379, 17810072),
                (66277259, 20697500),
                (65267237, 20697500),
                (65245004, 20533538),
                (65082082, 19994444),
                (64811462, 19488579),
                (64450624, 19048208),
                (64012101, 18686514),
                (63503122, 18415781),
                (62959151, 18251378),
                (62453416, 18198442),
                (62390147, 18197355),
                (62200087, 18200576),
                (61813519, 18252990),
                (61274433, 18415918),
                (60768598, 18686517),
                (60327567, 19047892),
                (59963609, 19493297),
                (59695865, 19994587),
                (59531222, 20539379),
                (59515153, 20697500),
                (58502480, 20697500),
                (58502480, 5422499),
            ]
            .map(|(x, y)| Point::new(x, y))
            .to_vec(),
        ),
        holes: vec![],
    };
    for angle in [0., FRAC_PI_2 as f32] {
        assert_solid_surface_filled(&shape, 0.55, angle, 1.);
    }
}

#[test]
fn pattern_path_length_solid_surface_at_ninety_nine_percent_density() {
    assert_solid_surface_filled(&rectangle(0., 0., 98., 10.), 0.5, 45., 0.99);
}

#[test]
fn multiline_infill_keeps_its_lines_parallel_around_a_corner() {
    let turn = 0.75 * PI;
    let shape = polygon(&[(0., 0.), (10., 0.), (10. + 10. * turn.cos(), 10. * turn.sin())]);
    let mut paths = vec![Polyline::new(shape.contour.points)];
    multiline_fill(&mut paths, 2, 0.4, SCALE);
    assert_eq!(paths.len(), 1);
    let miter = point(10. + 0.2 * (0.5 * turn).tan(), -0.2);
    let nearest = paths[0].points.iter().map(|&p| p.distance_to(miter)).fold(f64::INFINITY, f64::min);
    assert!(nearest < SCALE.scale(0.001));
    assert!(paths[0].points.len() < 100);
}

fn ellipse(cx: f64, cy: f64, rx: f64, ry: f64, count: usize, clockwise: bool) -> Polygon {
    Polygon::new(
        (0..count)
            .map(|i| {
                let angle = if clockwise { -TAU } else { TAU } * i as f64 / count as f64;
                point(cx + rx * angle.cos(), cy + ry * angle.sin())
            })
            .collect(),
    )
}

fn spiral_arachne(shape: &ExPolygon, order: SurfaceFillOrder) -> Vec<orca_geometry::ThickPolyline> {
    let mut fill = Fill { overlap: SPACING / 2., ..direct_fill(SPACING) };
    let params = FillParams { order, dont_adjust: false, ..connected_params(1.) };
    fill.concentric_arachne(
        std::slice::from_ref(shape),
        WallPattern::SpiralInset,
        params,
        Flow::new(SPACING as f32, 0.2, 0.4).unwrap(),
        [0.4, 0.2],
    )
    .unwrap()
}

fn uncovered_area(shape: &ExPolygon, covered: &[Polygon]) -> (f64, f64) {
    diff_ex_clipped(std::slice::from_ref(shape), &union(covered), Safety::None, SCALE)
        .iter()
        .map(|gap| gap.area() * SCALE.factor().powi(2))
        .fold((0., 0.), |(total, biggest), area| (total + area, f64::max(biggest, area)))
}

#[test]
fn spiral_inset_closes_gaps_with_variable_width_walls() {
    let mut shape = rectangle(0., 0., 24., 24.);
    shape.holes.push(ellipse(12., 12., 7.3, 7.3, 64, true));
    let mut fill = Fill { overlap: SPACING / 2., ..direct_fill(SPACING) };
    let fixed = fill.spiral_inset(&shape, FillParams { dont_adjust: false, ..connected_params(1.) });
    assert!(!fixed.is_empty());
    let fixed_gaps = uncovered_area(&shape, &beads(&fixed, SCALE.scale(0.5 * fill.spacing) as f32));
    let variable = spiral_arachne(&shape, SurfaceFillOrder::Default);
    assert!(!variable.is_empty());
    let covered: Vec<_> =
        variable
            .iter()
            .flat_map(|path| {
                path.path.points.windows(2).zip(path.width.chunks_exact(2)).flat_map(|(pair, width)| {
                    beads(&[Polyline::new(pair.to_vec())], (0.5 * width[0].max(width[1])) as f32)
                })
            })
            .collect();
    let variable_gaps = uncovered_area(&shape, &covered);
    assert!(variable_gaps.1 < 0.5 * fixed_gaps.1, "{variable_gaps:?} {fixed_gaps:?}");
    assert!(variable_gaps.0 < fixed_gaps.0, "{variable_gaps:?} {fixed_gaps:?}");
    let walls_across = (2. * (12. - 7.3) / SPACING) as usize;
    let spirals = variable.iter().filter(|path| path.path.length() > SCALE.scale(10. * SPACING)).count();
    assert!(2 * spirals < walls_across);
}

#[test]
fn smoothing_multiline_lightning_keeps_outlines_connected() {
    let shape_for = |factor| {
        [20., 20.001, 20.002, 20.003]
            .into_iter()
            .map(|size| {
                sparse_shape(&slice(
                    size,
                    &[
                        ("sparse_infill_pattern", "lightning"),
                        ("sparse_infill_density", "50%"),
                        ("fill_multiline", "2"),
                        ("sparse_infill_smooth_factor", factor),
                        ("layer_height", "0.2"),
                    ],
                ))
            })
            .fold((0, 0, 0), |(paths, points, turns), shape| {
                (paths + shape.paths, points + shape.points, turns + shape.turns)
            })
    };
    let sharp = shape_for("0%");
    let smooth = shape_for("100%");
    assert!(sharp.0 > 0);
    assert!(smooth.0 <= sharp.0 + sharp.0 / 10, "{sharp:?} {smooth:?}");
    assert!(smooth.1 > sharp.1);
    assert!(smooth.2 < sharp.2);
}

#[test]
fn solid_infill_preserves_flow_when_coordinate_rounding_does_not_change_spacing() {
    for pattern in [InfillPattern::Rectilinear, InfillPattern::Monotonic] {
        for adjust in [false, true] {
            let flow = Flow::new(0.4, 0.4, 0.4).unwrap();
            let shape = rectangle(0., 0., 20., if adjust { 0.37 } else { 0.3 });
            let mut fill = Fill { overlap: 0.05, ..direct_fill(f64::from(flow.spacing)) };
            let params = FillParams { dont_adjust: false, ..connected_params(1.) };
            let paths = fill.rectilinear(&shape, params, sweep(pattern, &shape, 0., 0, 0.));
            let extruded = fill
                .extrusion(
                    paths,
                    FillExtrusion {
                        flow,
                        role: Role::SolidInfill,
                        using_internal_flow: false,
                        can_reverse: true,
                        no_sort: false,
                        keep_fill_order: false,
                        flow_calibration: false,
                    },
                )
                .unwrap()
                .unwrap();
            if adjust {
                assert!(fill.spacing > f64::from(flow.spacing));
            } else {
                assert!((fill.spacing - f64::from(flow.spacing)).abs() <= 1e-10);
            }
            let fitted = flow.with_spacing(fill.spacing as f32).unwrap();
            let flat = extruded.flatten(false);
            let paths: Vec<_> = flat.entities.iter().flat_map(|entity| entity.paths()).collect();
            assert!(!paths.is_empty());
            assert!(paths.iter().all(|path| (path.width - fitted.width).abs() <= 1e-6));
        }
    }
}

fn distances<'a>(from: &'a [Polyline], to: &[Polyline], step: f64) -> impl Iterator<Item = f64> + 'a {
    let lines: Vec<_> = to.iter().flat_map(MultiPoint::lines).collect();
    let tree = ScaledLines::new(lines.iter().copied());
    from.iter()
        .flat_map(move |path| path.equally_spaced_points(SCALE.scale(step)))
        .map(move |p| tree.closest(p).map_or(f64::INFINITY, |i| lines[i].distance_to(p) * SCALE.factor()))
}

fn farthest(from: &[Polyline], to: &[Polyline], inner: &[Polygon]) -> f64 {
    distances(&intersection_pl(from, inner), to, 0.2).fold(0., f64::max)
}

fn assert_no_crossings(paths: &[Polyline]) {
    let lines: Vec<_> = paths.iter().flat_map(MultiPoint::lines).collect();
    for (i, a) in lines.iter().enumerate() {
        for b in &lines[i + 1..] {
            if let Some(crossing) = a.intersection(*b) {
                assert!(
                    ([a.a, a.b].contains(&crossing) && [b.a, b.b].contains(&crossing)),
                    "{a:?} crosses {b:?} at {crossing:?}"
                );
            }
        }
    }
}

#[test]
fn multiline_infill_matches_a_larger_object_with_the_same_center() {
    let center = |x, y| rectangle(100. - x, 60. - y, 2. * x, 2. * y);
    for pattern in [InfillPattern::Grid, InfillPattern::Triangles, InfillPattern::Stars, InfillPattern::Cubic] {
        for multiline in [2, 3] {
            for (x, y, density) in [(20., 20., 0.15), (60., 4., 0.35)] {
                let object = center(x, y);
                let larger = center(x + 10., y + 10.);
                let inner = offset(&object, -SCALE.scale(1.) as f32, Join::MITER);
                for layer in 0..3 {
                    let fill = |region: &ExPolygon| {
                        let params = FillParams { multiline, resolution: 0.0125, ..connected_params(density) };
                        direct_fill(SPACING).rectilinear(
                            region,
                            params,
                            sweep(pattern, region, (PI / 7.) as f32, layer, 0.2 * (layer + 1) as f64),
                        )
                    };
                    let walls = fill(&object);
                    assert!(!walls.is_empty());
                    assert_no_crossings(&walls);
                    let reference = fill(&larger);
                    for (from, to) in [(&reference, &walls), (&walls, &reference)] {
                        let distance = farthest(from, to, &inner);
                        assert!(distance < 0.01, "{pattern:?} {multiline} {x} {y} {layer}: {distance}");
                    }
                }
            }
        }
    }
}

#[test]
fn multiline_cubic_follows_cubic_lines_without_crossing_itself() {
    let shape = rectangle(0., 0., 40., 40.);
    let inner = offset(&shape, -SCALE.scale(3.) as f32, Join::MITER);
    for multiline in [2, 3] {
        let density = 0.3;
        let wall = f64::from(multiline) * SPACING;
        let period = 2_f64.sqrt() * wall / density;
        for layer in 0..30 {
            let z = period * (layer as f64 + 0.5) / 30.;
            let sweep = sweep(InfillPattern::Cubic, &shape, (PI / 7.) as f32, layer, z);
            let fill = |multiline, density| {
                direct_fill(SPACING).rectilinear(
                    &shape,
                    FillParams { multiline, ..direct_params(density as f32, 0.) },
                    sweep,
                )
            };
            let walls = fill(multiline, density);
            assert!(!walls.is_empty());
            assert_no_crossings(&walls);
            assert!(walls.iter().all(|p| p.points.first() != p.points.last()));
            let lines = fill(1, density / f64::from(multiline));
            assert!(!lines.is_empty());
            assert!(farthest(&lines, &walls, &inner) < 0.5 * wall);
            assert!(farthest(&walls, &lines, &inner) < 1.5 * wall);
        }
    }
}

#[test]
fn gyroid_matches_a_larger_object_with_the_same_center() {
    let circle = |r| ExPolygon { contour: ellipse(100., 60., r, r, 120, false), holes: vec![] };
    let object = circle(20.);
    let larger = circle(30.);
    let inner = offset(&object, -SCALE.scale(1.) as f32, Join::MITER);
    for optimized in [false, true] {
        for multiline in [1, 2] {
            for density in [0.05, 0.2] {
                let params = FillParams { multiline, resolution: 0.0125, ..connected_params(density) };
                let wave_distance = SPACING * f64::from(multiline) / (f64::from(density) * 2.44);
                for step in 0..=8 {
                    let z = wave_distance * PI * f64::from(step) / 8.;
                    let fill = |region| {
                        let angle = (PI / 7.) as f32;
                        let origin = Point::new(0, 0);
                        if optimized {
                            direct_fill(SPACING).gyroid_optimized(region, params, angle, z, origin, 0.)
                        } else {
                            direct_fill(SPACING).gyroid(region, params, angle, z, origin)
                        }
                    };
                    let paths = fill(&object);
                    assert!(!paths.is_empty());
                    let reference = fill(&larger);
                    let tolerance = if optimized { SPARSE_INFILL_RESOLUTION + 0.01 } else { 0.01 };
                    for (from, to) in [(&reference, &paths), (&paths, &reference)] {
                        let distance = farthest(from, to, &inner);
                        assert!(distance < tolerance, "{optimized} {multiline} {density} {z}: {distance}");
                    }
                }
            }
        }
    }
}

fn layer_paths(layer: &Layer, role: Role) -> Vec<Polyline> {
    layer
        .regions
        .iter()
        .flat_map(|r| r.fills.flatten(false).entities)
        .filter(|e| e.role() == role)
        .flat_map(|e| e.paths().iter().map(|path| path.polyline.to_polyline()).collect::<Vec<_>>())
        .collect()
}

fn process_fill_model(model: Model, config: DynamicConfig, arrange: bool) -> Print {
    let model = if arrange { arranged(model, &config) } else { model };
    let mut print = apply(model, config, false);
    plate::process_valid(&mut print, 0).unwrap();
    print
}

fn box_mesh(size: [f64; 3], offset: [f32; 3]) -> IndexedTriangleSet {
    let mut mesh = orca_mesh::its_make_cube(size[0], size[1], size[2]);
    mesh.translate(offset);
    mesh
}

const NO_SHELLS: &[(&str, &str)] = &[("top_shell_layers", "0"), ("bottom_shell_layers", "0")];
const PART_OPTIONS: &[(&str, &str)] = &[
    ("layer_height", "0.2"),
    ("initial_layer_print_height", "0.2"),
    ("elefant_foot_compensation", "0"),
    ("top_shell_thickness", "0"),
    ("bottom_shell_thickness", "0"),
];

fn parts_model(parts: &[IndexedTriangleSet]) -> Model {
    let mut model = mesh_model(parts[0].clone(), [0.; 3]);
    let object = &mut model.objects[0];
    for part in &parts[1..] {
        object.add_volume(part.clone(), ModelVolumeType::ModelPart);
    }
    model
}

fn two_bodies(height: f64, options: &[(&str, &str)]) -> Print {
    let mut mesh = box_mesh([20., 20., height], [0.; 3]);
    mesh.merge(&box_mesh([20., 20., height], [33., 7., 0.]));
    process_fill_model(parts_model(&[mesh]), settings(&[options, PART_OPTIONS].concat()), false)
}

fn count_unmatched(a: &[Polyline], b: &[Polyline], counts: &mut (usize, usize)) {
    for (from, to) in [(a, b), (b, a)] {
        for distance in distances(from, to, 0.2) {
            counts.0 += 1;
            counts.1 += usize::from(distance > 0.05);
        }
    }
}

fn unmatched_ratio((sampled, unmatched): (usize, usize)) -> f64 {
    assert!(sampled > 0);
    unmatched as f64 / sampled as f64
}

fn unmatched_between_bodies(print: &Print, role: Role) -> f64 {
    let mut counts = (0, 0);
    for layer in &print.objects[0].layers {
        assert_eq!(layer.lslices.len(), 2);
        let paths = layer_paths(layer, role);
        let bodies = std::array::from_fn::<_, 2, _>(|body| {
            let clip = offset(&layer.lslices[body], -SCALE.scale(3.) as f32, Join::MITER);
            let mut lines = intersection_pl(&paths, &clip);
            for line in &mut lines {
                line.translate(-layer.lslices_bboxes[body].center());
            }
            lines
        });
        count_unmatched(&bodies[0], &bodies[1], &mut counts);
    }
    unmatched_ratio(counts)
}

#[test]
fn separated_infill_centers_sparse_infill_on_each_body() {
    for pattern in ["line", "zigzag", "crosszag", "honeycomb", "3dhoneycomb", "crosshatch", "tpmsd", "tpmsfk", "gyroid"]
    {
        for separated in ["0", "1"] {
            let options = [
                ("sparse_infill_pattern", pattern),
                ("sparse_infill_density", "20%"),
                ("symmetric_infill_y_axis", "1"),
                ("separated_infills", separated),
            ];
            let print = two_bodies(2., &[NO_SHELLS, &options].concat());
            let unmatched = unmatched_between_bodies(&print, Role::InternalInfill);
            assert!(
                if separated == "1" { unmatched < 0.02 } else { unmatched > 0.5 },
                "{pattern} {separated}: {unmatched}"
            );
        }
    }
}

#[test]
fn separated_infill_centers_monotonic_and_rectilinear_bridges_on_each_body() {
    for top_pattern in ["monotonicline", "rectilinear"] {
        for separated in ["0", "1"] {
            let print = two_bodies(
                4.,
                &[
                    ("sparse_infill_pattern", "rectilinear"),
                    ("sparse_infill_density", "15%"),
                    ("top_surface_pattern", top_pattern),
                    ("top_shell_layers", "4"),
                    ("bottom_shell_layers", "0"),
                    ("separated_infills", separated),
                ],
            );
            let unmatched = unmatched_between_bodies(&print, Role::InternalBridgeInfill);
            assert!(
                if separated == "1" { unmatched < 0.02 } else { unmatched > 0.5 },
                "{top_pattern} {separated}: {unmatched}"
            );
        }
    }
}

fn unmatched_between_prints(a: &Print, b: &Print, clip: &[Polygon]) -> f64 {
    let [a, b] = [&a.objects[0], &b.objects[0]];
    assert_eq!(a.layers.len(), b.layers.len());
    let mut counts = (0, 0);
    for (first, second) in a.layers.iter().zip(&b.layers) {
        let paths = |layer, shift| {
            let mut paths = layer_paths(layer, Role::InternalInfill);
            for path in &mut paths {
                path.translate(shift);
            }
            intersection_pl(&paths, clip)
        };
        count_unmatched(&paths(first, a.instances[0].shift), &paths(second, b.instances[0].shift), &mut counts);
    }
    unmatched_ratio(counts)
}

fn frame_and_pillar_unmatched(pattern: &str, density: &str, separated: &str) -> (f64, f64) {
    let bar = |x, y, w, h| box_mesh([w, h, 6.], [x, y, 0.]);
    let frame = [bar(0., 0., 60., 14.), bar(0., 46., 60., 14.), bar(0., 0., 14., 60.), bar(46., 0., 14., 60.)];
    let pillar = [bar(18., 20., 16., 16.)];
    let config = settings(
        &[
            PART_OPTIONS,
            NO_SHELLS,
            &[
                ("sparse_infill_pattern", pattern),
                ("sparse_infill_density", density),
                ("symmetric_infill_y_axis", "1"),
                ("separated_infills", separated),
            ],
        ]
        .concat(),
    );
    let both = process_fill_model(parts_model(&[&frame[..], &pillar].concat()), config.clone(), false);
    let frame = process_fill_model(parts_model(&frame), config.clone(), false);
    let pillar = process_fill_model(parts_model(&pillar), config, false);
    let mut frame_clip = rectangle(3., 3., 54., 54.);
    let mut hole = rectangle(11., 11., 38., 38.).contour;
    hole.points.reverse();
    frame_clip.holes.push(hole);
    (
        unmatched_between_prints(&both, &pillar, &[rectangle(21., 23., 10., 10.).contour]),
        unmatched_between_prints(&both, &frame, &offset(&frame_clip, 0., Join::MITER)),
    )
}

#[test]
fn separated_infill_fills_each_body_like_the_body_sliced_alone() {
    for pattern in ["hilbertcurve", "zigzag", "crosszag", "gyroid"] {
        let (pillar, frame) = frame_and_pillar_unmatched(pattern, "20%", "1");
        assert!(pillar < 0.02, "{pattern}: {pillar}");
        assert!(frame < 0.02, "{pattern}: {frame}");
    }
}

#[test]
fn adaptive_infill_fills_each_body_like_the_body_sliced_alone() {
    for pattern in ["adaptivecubic", "supportcubic"] {
        for separated in ["0", "1"] {
            let (pillar, frame) = frame_and_pillar_unmatched(pattern, "40%", separated);
            assert!(pillar < 0.02, "{pattern} {separated}: {pillar}");
            assert!(frame < 0.02, "{pattern} {separated}: {frame}");
        }
    }
}

#[test]
fn adaptive_modifier_infill_leaves_the_density_of_other_regions_unchanged() {
    for pattern in ["adaptivecubic", "supportcubic"] {
        let config = |density| {
            settings(
                &[PART_OPTIONS, NO_SHELLS, &[("sparse_infill_pattern", pattern), ("sparse_infill_density", density)]]
                    .concat(),
            )
        };
        let mut bodies = box_mesh([30., 30., 6.], [0.; 3]);
        bodies.merge(&box_mesh([30., 30., 6.], [40., 0., 0.]));
        let model = parts_model(&[bodies]);
        let mut modified = model.clone();
        let modifier = modified.objects[0]
            .add_volume(box_mesh([20., 40., 10.], [55., -5., -2.]), ModelVolumeType::ParameterModifier);
        modifier.config = config("60%");
        let print = process_fill_model(modified, config("15%"), false);
        let sparse = process_fill_model(model.clone(), config("15%"), false);
        let dense = process_fill_model(model, config("60%"), false);
        let outer = [rectangle(3., 3., 24., 24.).contour, rectangle(43., 3., 9., 24.).contour];
        let inner = [rectangle(58., 3., 9., 24.).contour];
        assert!(unmatched_between_prints(&print, &sparse, &outer) < 0.02, "{pattern}");
        assert!(unmatched_between_prints(&print, &dense, &inner) < 0.02, "{pattern}");
    }
}

fn sparse_infill_length(print: &Print, z: [f64; 2], clip: &[Polygon]) -> f64 {
    let paths: Vec<_> = print.objects[0]
        .layers
        .iter()
        .filter(|layer| (z[0]..=z[1]).contains(&layer.print_z))
        .flat_map(|layer| layer_paths(layer, Role::InternalInfill))
        .collect();
    intersection_pl(&paths, clip).iter().map(|p| p.length()).sum::<f64>() * SCALE.factor()
}

fn centered_square(half: f64) -> [Polygon; 1] {
    [rectangle(-half, -half, 2. * half, 2. * half).contour]
}

fn slice_tpms(mesh: IndexedTriangleSet, pattern: &str, mode: &str, gradient: &str) -> Print {
    process_fill_model(
        mesh_model(mesh, [0.; 3]),
        settings(&[
            ("sparse_infill_pattern", pattern),
            ("sparse_infill_density", "25%"),
            ("adaptive_infill_mode", mode),
            ("adaptive_infill_interior_density", "5%"),
            ("adaptive_infill_gradient", gradient),
            ("layer_height", "0.4"),
            ("initial_layer_print_height", "0.4"),
        ]),
        true,
    )
}

#[test]
fn adaptive_tpms_thins_from_the_surface_to_the_interior_density() {
    for (pattern, mode, max_core) in [
        ("tpmsd", "lobes", 0.5),
        ("tpmsfk", "lobes", 0.5),
        ("gyroid", "lobes", 0.5),
        ("gyroid", "stepped_shells", 0.6),
        ("tpmsfk", "smooth_blend", 0.6),
        ("tpmsd", "distance_warp", 0.5),
    ] {
        let at = |mode| slice_tpms(box_mesh([60.; 3], [0.; 3]), pattern, mode, "linear");
        let uniform = at("disabled");
        let adaptive = at(mode);
        let core = centered_square(10.);
        let shell = diff(&centered_square(28.)[..], &centered_square(24.)[..]);
        let length = |print, clip| sparse_infill_length(print, [25., 35.], clip);
        let core_uniform = length(&uniform, &core[..]);
        let shell_uniform = length(&uniform, &shell);
        assert!(core_uniform > 0.);
        assert!(shell_uniform > 0.);
        assert!(length(&adaptive, &core) < max_core * core_uniform, "{pattern} {mode}");
        assert!(length(&adaptive, &shell) > 0.75 * shell_uniform, "{pattern} {mode}");
    }
}

#[test]
fn adaptive_tpms_of_a_tall_object_is_sparsest_at_its_middle_height() {
    let print = slice_tpms(box_mesh([30., 30., 90.], [0.; 3]), "tpmsd", "lobes", "linear");
    let core = centered_square(5.);
    let middle = sparse_infill_length(&print, [40., 50.], &core);
    let low = sparse_infill_length(&print, [10., 20.], &core);
    assert!(low > 0.);
    assert!(middle < 0.7 * low, "{middle} {low}");
}

#[test]
fn adaptive_tpms_2d_infill_does_not_change_along_its_axis() {
    for mode in ["normal_x", "normal_z"] {
        let along_x = mode == "normal_x";
        let size = if along_x { [90., 30., 30.] } else { [30., 30., 90.] };
        let at = |mode| slice_tpms(box_mesh(size, [0.; 3]), "gyroid", mode, "linear");
        let uniform = at("disabled");
        let adaptive = at(mode);
        let core = |print: &Print, end| {
            if along_x {
                let x = if end { -40. } else { -5. };
                sparse_infill_length(print, [10., 20.], &[rectangle(x, -5., 10., 10.).contour])
            } else {
                let z = if end { 10. } else { 40. };
                sparse_infill_length(print, [z, z + 10.], &centered_square(5.))
            }
        };
        let end = core(&adaptive, true);
        let middle = core(&adaptive, false);
        assert!(end > 0.);
        assert!(middle > 0.8 * end, "{mode}");
        assert!(middle < 1.25 * end, "{mode}");
        assert!(middle < 0.7 * core(&uniform, false), "{mode}");
    }
}

#[test]
fn adaptive_tpms_shells_and_blend_keep_the_whole_deep_core_sparse() {
    for mode in ["stepped_shells", "smooth_blend"] {
        let at = |mode| slice_tpms(box_mesh([30., 30., 90.], [0.; 3]), "tpmsd", mode, "linear");
        let uniform = at("disabled");
        let adaptive = at(mode);
        let core = centered_square(5.);
        let uniform_low = sparse_infill_length(&uniform, [15., 25.], &core);
        let low = sparse_infill_length(&adaptive, [15., 25.], &core);
        let middle = sparse_infill_length(&adaptive, [40., 50.], &core);
        assert!(middle > 0.);
        assert!(low < 0.7 * uniform_low, "{mode} {low} {uniform_low}");
        assert!(low < 1.25 * middle, "{mode} {low} {middle}");
    }
}

#[test]
fn adaptive_tpms_is_sparse_at_the_center_of_both_united_spheres() {
    let sphere = |x| {
        let mut mesh = orca_mesh::its_make_sphere(20., TAU / 90.);
        mesh.translate([x, 0., 20.]);
        mesh
    };
    let mut spheres = sphere(-16.);
    spheres.merge(&sphere(16.));
    let at = |mode| slice_tpms(spheres.clone(), "gyroid", mode, "linear");
    let uniform = at("disabled");
    let adaptive = at("lobes");
    for x in [-16., 16.] {
        let core = [rectangle(x - 5., -5., 10., 10.).contour];
        let core_uniform = sparse_infill_length(&uniform, [18., 22.], &core);
        assert!(core_uniform > 0.);
        assert!(sparse_infill_length(&adaptive, [18., 22.], &core) < 0.45 * core_uniform, "{x}");
    }
}

#[test]
fn adaptive_tpms_gradients_order_deep_density() {
    let length_for = |gradient| {
        let print = slice_tpms(box_mesh([40.; 3], [0.; 3]), "tpmsd", "lobes", gradient);
        sparse_infill_length(&print, [0., 40.], &centered_square(20.))
    };
    let [quadratic, linear, exponential] = ["quadratic", "linear", "exponential"].map(length_for);
    assert!(quadratic > linear, "{quadratic} {linear}");
    assert!(linear > exponential, "{linear} {exponential}");
}

#[test]
fn adaptive_tpms_matches_a_larger_region_of_the_same_object() {
    let box_regions = [rectangle(60., 20., 80., 80.)];
    let slices: Vec<_> = (0..200)
        .map(|i| FieldSlice { bottom: 0.2 * f64::from(i), top: 0.2 * f64::from(i + 1), regions: &box_regions })
        .collect();
    let field = AdaptiveInfillField::new(&slices, box_regions[0].extents(), AdaptiveInfillMode::Lobes, SCALE);
    let circle = |r| ExPolygon { contour: ellipse(100., 60., r, r, 120, false), holes: vec![] };
    let object = circle(20.);
    let larger = circle(30.);
    let inner = offset(&object, -SCALE.scale(1.) as f32, Join::MITER);
    for equation in [Equation::Gyroid, Equation::SchwarzD, Equation::FischerKoch] {
        for z in [5.1, 12.3, 15.325, 20.1, 27.9, 34.7] {
            let fill = |region| {
                direct_fill(SPACING).adaptive_tpms(
                    region,
                    connected_params(0.2),
                    AdaptiveTpms {
                        field: &field,
                        equation,
                        origin: Point::new(0, 0),
                        angle: (PI / 7.) as f32,
                        z,
                        height: 0.2,
                        interior: 0.05,
                        gradient: AdaptiveInfillGradient::Linear,
                    },
                )
            };
            let paths = fill(&object);
            assert!(!paths.is_empty());
            let reference = fill(&larger);
            for (from, to) in [(&reference, &paths), (&paths, &reference)] {
                let distance = farthest(from, to, &inner);
                assert!(distance < SPARSE_INFILL_RESOLUTION + 0.01, "{z}: {distance}");
            }
        }
    }
}

fn assert_anchors_match_printed_infill(print: &Print, layer: usize, tolerance: f64) {
    let object = &print.objects[0];
    let layer = &object.layers[layer];
    let data = InfillData { fields: object.prepare_adaptive_infill_fields(&print.settings), ..Default::default() };
    let printed = layer_paths(layer, Role::InternalInfill);
    assert!(!printed.is_empty());
    let anchors = layer.generate_sparse_infill_polylines_for_anchoring(object, &print.settings, &data).unwrap();
    let inner = offset(&layer.lslices[..], -SCALE.scale(3.) as f32, Join::MITER);
    let anchors = intersection_pl(&anchors, &inner);
    assert!(!anchors.is_empty());
    let distance = distances(&anchors, &printed, 0.25).fold(0., f64::max);
    assert!(distance <= tolerance, "{distance} > {tolerance}");
}

#[test]
fn sparse_plane_path_anchors_match_printed_infill() {
    for pattern in ["hilbertcurve", "octagramspiral", "archimedeanchords"] {
        for smoothing in ["0%", "100%"] {
            for lines in ["1", "2"] {
                for rotated in [false, true] {
                    for separated in [false, true] {
                        let mut mesh = box_mesh([30., 24., 1.], [0.; 3]);
                        if separated {
                            mesh.merge(&box_mesh([30., 24., 1.], [50., 0., 0.]));
                        }
                        let mut model = mesh_model(mesh, [0.; 3]);
                        let config = settings(
                            &[
                                NO_SHELLS,
                                &[
                                    ("sparse_infill_pattern", pattern),
                                    ("sparse_infill_density", "15%"),
                                    ("sparse_infill_smooth_factor", smoothing),
                                    ("fill_multiline", lines),
                                    ("infill_direction", "45"),
                                    ("sparse_infill_rotate_template", if rotated { "0,25,50" } else { "" }),
                                    ("align_infill_direction_to_model", if rotated { "1" } else { "0" }),
                                    ("separated_infills", if separated { "1" } else { "0" }),
                                    ("top_shell_thickness", "0"),
                                    ("bottom_shell_thickness", "0"),
                                    ("layer_height", "0.2"),
                                    ("initial_layer_print_height", "0.2"),
                                    ("resolution", "0.012"),
                                ],
                            ]
                            .concat(),
                        );
                        if rotated {
                            model.objects[0].instances[0].transform.set_rotation([0., 0., 23_f64.to_radians()]);
                        }
                        let print = process_fill_model(model, config, false);
                        assert_anchors_match_printed_infill(&print, 4, 0.012);
                    }
                }
            }
        }
    }
}

#[test]
fn adaptive_tpms_anchors_match_printed_infill() {
    for pattern in ["tpmsd", "tpmsfk", "gyroid"] {
        let print = slice(
            30.,
            &[
                ("sparse_infill_pattern", pattern),
                ("sparse_infill_density", "25%"),
                ("adaptive_infill_mode", "lobes"),
                ("adaptive_infill_interior_density", "5%"),
                ("layer_height", "0.2"),
                ("initial_layer_print_height", "0.2"),
                ("resolution", "0.012"),
            ],
        );
        assert_anchors_match_printed_infill(&print, 40, 0.012);
    }
}

#[test]
fn multiline_adaptive_cubic_keeps_lines_apart_without_closing_around_cells() {
    let mut sphere = orca_mesh::TriangleMesh::new(orca_mesh::its_make_sphere(50., PI / 243.));
    sphere.scale([0.3; 3]);
    for pattern in ["adaptivecubic", "supportcubic"] {
        for multiline in ["2", "3"] {
            let print = process_fill_model(
                mesh_model(sphere.its().clone(), [0.; 3]),
                settings(&[
                    ("sparse_infill_pattern", pattern),
                    ("sparse_infill_density", "40%"),
                    ("fill_multiline", multiline),
                    ("infill_anchor", "0"),
                    ("infill_anchor_max", "0"),
                    ("layer_height", "0.3"),
                ]),
                true,
            );
            let object = &print.objects[0];
            let (mut paths, mut loops) = (0, 0);
            for layer in &object.layers {
                let printed = layer_paths(layer, Role::InternalInfill);
                if printed.is_empty() {
                    continue;
                }
                paths += printed.len();
                loops += printed.iter().filter(|p| p.points.first() == p.points.last()).count();
                assert_no_crossings(&printed);

                let mut owner: Vec<_> = (0..printed.len()).collect();
                for (i, a) in printed.iter().enumerate() {
                    for (j, b) in printed.iter().enumerate().skip(i + 1) {
                        let ends = |p: &Polyline| [p.points[0], *p.points.last().unwrap()];
                        if ends(a).iter().any(|a| ends(b).iter().any(|b| a.distance_to(*b) < SCALE.scaled_epsilon())) {
                            let old = owner[i];
                            let new = owner[j];
                            for o in &mut owner {
                                if *o == old {
                                    *o = new;
                                }
                            }
                        }
                    }
                }
                let mut lines = vec![];
                let mut line_owner = vec![];
                for (path, &id) in printed.iter().zip(&owner) {
                    for line in path.lines() {
                        lines.push(line);
                        line_owner.push(id);
                    }
                }
                let tree = ScaledLines::new(lines.iter().copied());
                let mut sparse = vec![];
                let mut spacing = 0.;
                for (i, region) in layer.regions.iter().enumerate() {
                    spacing = SCALE
                        .scale(f64::from(object.flow(&print.settings, layer, i, FlowRole::Infill).unwrap().spacing));
                    for surface in &region.fill_surfaces.surfaces {
                        if surface.surface_type == SurfaceType::Internal {
                            sparse.extend(offset_ex(&surface.expolygon, -SCALE.scale(1.) as f32, Join::MITER));
                        }
                    }
                }
                let mut closest = spacing;
                for (path, &id) in printed.iter().zip(&owner) {
                    for p in path.equally_spaced_points(SCALE.scale(0.1)) {
                        if sparse.iter().any(|region| region.contains(p, false)) {
                            for k in tree.all_in_radius_squared(p, spacing.powi(2)) {
                                if line_owner[k] != id {
                                    closest = closest.min(lines[k].distance_to(p));
                                }
                            }
                        }
                    }
                }
                assert!(closest > 0.45 * spacing, "{pattern} {multiline} z={}: {}", layer.print_z, closest / spacing);
            }
            assert!(paths > 0);
            assert!(loops < paths / 4, "{pattern} {multiline}: {loops} of {paths}");
        }
    }
}

#[test]
fn sparse_infill_of_a_modifier_uses_the_modifiers_flow_ratio() {
    for other_flow_ratios in ["0", "1"] {
        let config = settings(
            &[
                PART_OPTIONS,
                NO_SHELLS,
                &[
                    ("set_other_flow_ratios", other_flow_ratios),
                    ("sparse_infill_flow_ratio", "1"),
                    ("sparse_infill_pattern", "rectilinear"),
                    ("sparse_infill_density", "20%"),
                    ("use_relative_e_distances", "1"),
                    ("enable_arc_fitting", "disabled"),
                    ("layer_change_gcode", "G92 E0\n"),
                    ("gcode_comments", "1"),
                ],
            ]
            .concat(),
        );
        let mut model = parts_model(&[box_mesh([30., 30., 4.], [0.; 3])]);
        let modifier =
            model.objects[0].add_volume(box_mesh([20., 40., 10.], [15., -5., -2.]), ModelVolumeType::ParameterModifier);
        set_options(&mut modifier.config, &[("sparse_infill_flow_ratio", "1.5")]);
        let mut print = apply(model, config, false);
        let plate = plate::process_valid(&mut print, 0).unwrap();
        let gcode = export(&print, &plate, 0).unwrap().gcode;
        let mut length = [0.; 2];
        let mut extruded = [0.; 2];
        let mut sparse = false;
        GCodeReader::new(&print.settings.config).parse_buffer(&gcode, |reader, line| {
            if let Some(role) = line.comment().strip_prefix("TYPE:") {
                sparse = role == "Sparse infill";
            }
            let xy = line.dist_xy(reader);
            if !sparse || !line.extruding(reader) || xy <= 0. || reader.position[Axis::Z as usize] < 0.3 {
                return;
            }
            let x = reader.position[Axis::X as usize];
            let new_x = line.new_value(reader, Axis::X);
            let (min, max) = (x.min(new_x), x.max(new_x));
            if max >= 13. && min <= 17. {
                return;
            }
            let side = usize::from(min > 17.);
            length[side] += f64::from(xy);
            extruded[side] += f64::from(line.dist(reader, Axis::E));
        });
        assert!(length.iter().all(|&v| v > 0.), "{length:?}");
        let actual = (extruded[1] / length[1]) / (extruded[0] / length[0]);
        let expected: f64 = if other_flow_ratios == "1" { 1.5 } else { 1. };
        assert!((actual - expected).abs() <= 0.01 * actual.abs().max(expected), "{actual} != {expected}");
    }
}

fn gap_fill_print(mesh: &str, pattern_key: &str, pattern: &str, target: &str, more: &[(&str, &str)]) -> Print {
    let (mesh, _) = orca_mesh::obj::parse_obj(mesh, |_| Ok(None)).unwrap();
    let config = settings(
        &[
            &[
                (pattern_key, pattern),
                ("gap_fill_target", target),
                ("filter_out_gap_fill", "0"),
                ("layer_height", "0.2"),
                ("initial_layer_print_height", "0.2"),
            ][..],
            more,
        ]
        .concat(),
    );
    process_fill_model(mesh_model(mesh.its().clone(), [0.; 3]), config, true)
}

fn ordered_fills(layer: &Layer) -> impl Iterator<Item = &[Entity]> {
    layer.regions.iter().flat_map(|region| &region.fills.entities).filter_map(|entity| {
        if let Entity::Collection(fill) = entity {
            return fill.no_sort.then_some(fill.entities.as_slice());
        }
        None
    })
}

fn top_surface_fills(print: &Print) -> impl Iterator<Item = &[Entity]> {
    ordered_fills(print.objects[0].layers.last().unwrap())
        .filter(|entities| entities.iter().any(|e| e.role() == Role::TopSolidInfill))
}

fn travel_between(extrusions: &[&Entity]) -> f64 {
    extrusions
        .windows(2)
        .map(|pair| pair[0].endpoints().unwrap().1.distance_to(pair[1].endpoints().unwrap().0))
        .sum::<f64>()
        * SCALE.factor()
}

#[test]
fn monotonic_line_top_surfaces_print_gap_fill_next_to_their_lines() {
    let at = |target| {
        gap_fill_print(
            include_str!("fixtures/A.obj"),
            "top_surface_pattern",
            "monotonicline",
            target,
            &[("top_shell_layers", "3")],
        )
    };
    let (with, without) = (at("topbottom"), at("nowhere"));
    let (with, without): (Vec<_>, Vec<_>) = (top_surface_fills(&with).collect(), top_surface_fills(&without).collect());
    assert_eq!(with.len(), without.len());
    let mut gap_fills = 0;
    let mut gap_fills_before_a_line = 0;
    for (with, without) in with.into_iter().zip(without) {
        let (mut lines, gaps): (Vec<_>, Vec<_>) = with.iter().partition(|e| e.role() != Role::GapFill);
        gap_fills += gaps.len();
        if let Some(last) = with.iter().rposition(|e| e.role() != Role::GapFill) {
            gap_fills_before_a_line += with[..last].iter().filter(|e| e.role() == Role::GapFill).count();
        }
        assert_eq!(lines.len(), without.len());
        for (a, b) in lines.iter().zip(without) {
            assert_eq!(a.endpoints(), b.endpoints());
        }
        if !gaps.is_empty() {
            lines.extend(gaps);
            assert!(travel_between(&with.iter().collect::<Vec<_>>()) < travel_between(&lines));
        }
    }
    assert!(gap_fills > 0);
    assert!(gap_fills_before_a_line > 0);
}

#[test]
fn ordered_gap_fill_prints_after_the_extrusions_it_touches() {
    for (key, pattern, target) in [
        ("internal_solid_infill_pattern", "spiralinset", "everywhere"),
        ("top_surface_pattern", "concentric", "topbottom"),
        ("top_surface_pattern", "monotonic", "topbottom"),
        ("top_surface_pattern", "monotonicline", "topbottom"),
    ] {
        for (name, mesh) in
            [("V", include_str!("fixtures/V.obj")), ("cube_with_hole", include_str!("fixtures/cube_with_hole.obj"))]
        {
            let print = gap_fill_print(mesh, key, pattern, target, &[]);
            let (mut gaps, mut before) = (0, 0);
            for fill in print.objects[0].layers.iter().flat_map(ordered_fills) {
                for (i, entity) in fill.iter().enumerate().filter(|(_, e)| e.role() == Role::GapFill) {
                    gaps += 1;
                    let gap = entity.covered(false, SCALE.scale(0.05) as f32, SCALE).unwrap();
                    before += usize::from(fill[i + 1..].iter().any(|e| {
                        e.role() != Role::GapFill
                            && !intersection(&gap, &e.covered(false, 0., SCALE).unwrap()).is_empty()
                    }));
                }
            }
            assert!(gaps > 0, "{pattern} {name}");
            assert_eq!(before, 0, "{pattern} {name}");
        }
    }
}

#[test]
fn spiral_inset_prints_open_walls_at_the_center_end_of_the_spiral() {
    let shape = ExPolygon { contour: ellipse(0., 0., 10., 5., 90, false), holes: vec![] };
    for order in [SurfaceFillOrder::Default, SurfaceFillOrder::Inward] {
        let walls = spiral_arachne(&shape, order);
        assert!(walls.len() > 1);
        let spiral =
            walls.iter().map(|path| path.path.length()).enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
        assert_eq!(spiral, if order == SurfaceFillOrder::Inward { 0 } else { walls.len() - 1 });
    }

    // Supply the same ellipse and bead dimensions to both layer-fill roles.
    let config = settings(&[
        ("top_surface_pattern", "spiralinset"),
        ("internal_solid_infill_pattern", "spiralinset"),
        ("top_surface_line_width", "0.45"),
        ("internal_solid_infill_line_width", "0.45"),
        ("detect_narrow_internal_solid_infill", "0"),
        ("gap_fill_target", "nowhere"),
    ]);
    let print = apply(mesh_model(orca_mesh::its_make_cube(20., 10., 1.), [0.; 3]), config, false);
    let extrude = |surface_type, role| {
        let mut region = LayerRegion::default();
        region.fill_surfaces.surfaces.push(orca_geometry::Surface {
            surface_type,
            expolygon: shape.clone(),
            ..Default::default()
        });
        let layer = Layer { id: 1, height: 0.2, regions: vec![region], ..Default::default() };
        let fills = layer.make_fills(&print.objects[0], &print.settings, &InfillData::default()).unwrap();
        let flat = fills[0].flatten(false);
        let paths: Vec<_> = flat.entities.iter().flat_map(|e| e.paths()).collect();
        assert!(!paths.is_empty());
        assert!(paths.iter().all(|p| p.role == role));
        paths.into_iter().map(|p| (p.polyline.points.clone(), p.width)).collect::<Vec<_>>()
    };
    assert_eq!(extrude(SurfaceType::Top, Role::TopSolidInfill), extrude(SurfaceType::InternalSolid, Role::SolidInfill));
}

#[test]
fn infill_lines_do_not_end_where_the_pattern_rings_start() {
    use InfillPattern::*;
    let regions = [rectangle(0., 0., 60., 60.)];
    let slices: Vec<_> = (0..300)
        .map(|i| FieldSlice { bottom: 0.2 * f64::from(i), top: 0.2 * f64::from(i + 1), regions: &regions })
        .collect();
    let field = AdaptiveInfillField::new(&slices, regions[0].extents(), AdaptiveInfillMode::DistanceWarp, SCALE);
    for (pattern, adaptive, optimized, first_multiline) in [
        (Gyroid, true, false, 1),
        (TpmsD, true, false, 1),
        (TpmsFk, true, false, 1),
        (TpmsFk, false, false, 1),
        (Gyroid, false, true, 1),
        (Gyroid, false, false, 2),
        (TpmsD, false, false, 2),
        (Honeycomb, false, false, 2),
        (QuarterCubic, false, false, 2),
        (LateralLattice, false, false, 2),
        (LateralHoneycomb, false, false, 2),
        (Rectilinear, false, false, 2),
        (AlignedRectilinear, false, false, 2),
        (Grid, false, false, 2),
        (Triangles, false, false, 2),
        (Stars, false, false, 2),
        (Cubic, false, false, 2),
        (CrossHatch, false, false, 2),
        (HilbertCurve, false, false, 2),
    ] {
        for multiline in first_multiline..=3 {
            if multiline == 3 && matches!(pattern, CrossHatch | HilbertCurve) {
                continue;
            }
            for density in [0.1, 0.3] {
                for with_hole in [false, true] {
                    let mut region = regions[0].clone();
                    if with_hole {
                        let mut hole = Polygon::circle_segments(SCALE.scale(10.), 60);
                        hole.translate(point(30., 30.));
                        hole.points.reverse();
                        region.holes.push(hole);
                    }
                    let walls: Vec<_> = offset_ex(&region, -SCALE.scale(0.5 * SPACING) as f32, Join::MITER)
                        .iter()
                        .flat_map(|region| region.contours().flat_map(MultiPoint::lines))
                        .collect();
                    let tree = ScaledLines::new(walls.iter().copied());
                    let on_wall = |p| walls[tree.closest(p).unwrap()].distance_to(p) < SCALE.scale(0.01);
                    for z in [5.1_f64, 12.3, 20.1, 25.3, 28.7, 34.7, 40.1, 47.9, 54.9] {
                        let layer = (z / 0.2).round() as usize;
                        let angle = FRAC_PI_4 as f32;
                        let origin = Point::new(0, 0);
                        let params = FillParams { multiline, resolution: 0.0125, ..connected_params(density) };
                        let mut fill = direct_fill(SPACING);
                        let paths = match pattern {
                            Gyroid | TpmsD | TpmsFk if adaptive => fill.adaptive_tpms(
                                &region,
                                params,
                                AdaptiveTpms {
                                    field: &field,
                                    equation: match pattern {
                                        Gyroid => Equation::Gyroid,
                                        TpmsD => Equation::SchwarzD,
                                        _ => Equation::FischerKoch,
                                    },
                                    origin,
                                    angle,
                                    z,
                                    height: 0.2,
                                    interior: 0.05,
                                    gradient: AdaptiveInfillGradient::Linear,
                                },
                            ),
                            Gyroid if optimized => fill.gyroid_optimized(&region, params, angle, z, origin, 0.2),
                            Gyroid => fill.gyroid(&region, params, angle, z, origin),
                            TpmsD => fill.tpms_d(&region, params, angle, z, origin),
                            TpmsFk => fill.tpms_fk(&region, params, angle, z, origin),
                            Honeycomb => fill.honeycomb(&region, params, angle, layer, origin),
                            CrossHatch => fill.cross_hatch(&region, params, angle, z, origin),
                            HilbertCurve => fill.plane_path_centered(
                                &region,
                                params,
                                PlanePath::HilbertCurve,
                                angle,
                                PlaneBounds::Surface,
                                false,
                            ),
                            _ => fill.rectilinear(
                                &region,
                                params,
                                SweepLayer { overhang_angle: 60., ..sweep(pattern, &region, angle, layer, z) },
                            ),
                        };
                        let case = (pattern, adaptive, optimized, multiline, density, with_hole, z);
                        assert!(!paths.is_empty(), "{case:?}");
                        for path in paths {
                            let [start, end] = [path.points[0], *path.points.last().unwrap()];
                            if start == end {
                                assert!(path.points.len() > 3, "{case:?}");
                                if !on_wall(start) {
                                    assert!(
                                        !path
                                            .lines()
                                            .any(|l| l.length() > SCALE.scale(0.1) && on_wall(l.a) && on_wall(l.b)),
                                        "{case:?}"
                                    );
                                }
                            } else {
                                assert!(on_wall(start), "{case:?}: {start:?}");
                                assert!(on_wall(end), "{case:?}: {end:?}");
                            }
                        }
                    }
                }
            }
        }
    }
}
