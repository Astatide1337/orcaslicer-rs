//! OrcaSlicer v2.5.5, tests/fff_print/test_fill.cpp.
//! "Adjusted solid distance" and the disabled macOS-sensitive section of
//! "Pattern path length" are compiled out upstream.

use super::{Print, apply, arranged, mesh_model, plate, settings};
use orca_config::{enums::IroningType, static_config::PrintRegionConfig};
use orca_fill::{Fill, FillParams, SurfaceFillOrder, join_close_ends};
use orca_geometry::{ExPolygon, MultiPoint, Point, Polygon, Polyline, Scale};
use orca_slicer::print::Layer;
use orca_toolpath::ExtrusionRole as Role;
use std::collections::BTreeMap;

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
