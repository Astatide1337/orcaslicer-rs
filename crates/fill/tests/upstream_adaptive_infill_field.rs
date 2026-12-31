//! tests/libslic3r/test_adaptive_infill_field.cpp. The stepped shells case is in adaptive_tpms.rs.
use orca_config::enums::AdaptiveInfillMode as Mode;
use orca_fill::{AdaptiveInfillField as Field, FieldSlice};
use orca_geometry::{BoundingBox, ExPolygon, Point, Polygon, Scale, union_ex};
use std::f64::consts::PI;

const S: Scale = Scale::Standard;
// The grid cells are 0.5 mm, so a radial coordinate over 10 mm is accurate to about a twentieth.
const TOLERANCE: f64 = 0.075;

fn point(x: f64, y: f64) -> Point {
    Point::new_scale(S, x, y)
}

fn rectangle(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
    ExPolygon { contour: Polygon::new(vec![point(x0, y0), point(x1, y0), point(x1, y1), point(x0, y1)]), holes: vec![] }
}

fn extents(regions: &[ExPolygon]) -> BoundingBox {
    let points: Vec<_> = regions.iter().flat_map(|e| e.contour.points.iter().copied()).collect();
    BoundingBox::from_points(&points, false)
}

/// The regions stacked in 0.2 mm layers from z = 0 to height.
fn field(regions: &[ExPolygon], height: f64, mode: Mode) -> Field {
    let slices: Vec<_> = (0..)
        .map(f64::from)
        .take_while(|i| 0.2 * (i + 1.) < height + 1e-4)
        .map(|i| FieldSlice { bottom: 0.2 * i, top: 0.2 * (i + 1.), regions })
        .collect();
    Field::new(&slices, extents(regions), mode, S)
}

fn cube(height: f64, mode: Mode) -> Field {
    field(&[rectangle(0., 0., 20., 20.)], height, mode)
}

fn radials(field: &Field, p: [f64; 3]) -> Vec<([f64; 3], f64, f32)> {
    let mut out = vec![];
    field.radials(p, |center, t, weight| out.push((center, t, weight)));
    out
}

fn radial(field: &Field, p: [f64; 3]) -> f64 {
    radials(field, p)[0].1
}

fn center(field: &Field, p: [f64; 3]) -> [f64; 3] {
    radials(field, p)[0].0
}

#[track_caller]
fn near(value: f64, expected: f64, tolerance: f64) {
    assert!((value - expected).abs() <= tolerance, "{value} != {expected} +- {tolerance}");
}

#[test]
fn zero_at_the_center_of_a_cube_and_one_at_its_faces() {
    let field = cube(20., Mode::Lobes);
    for v in center(&field, [10.; 3]) {
        near(v, 10., 0.5);
    }
    near(radial(&field, [10.; 3]), 0., TOLERANCE);
    for face in [[0., 10., 10.], [20., 10., 10.], [10., 0., 10.], [10., 10., 0.], [10., 10., 20.]] {
        near(radial(&field, face), 1., TOLERANCE);
    }
}

#[test]
fn grows_linearly_from_the_center_of_a_cube_to_its_faces() {
    let field = cube(20., Mode::Lobes);
    for d in (1..10).map(f64::from) {
        near(radial(&field, [10. - d, 10., 10.]), d / 10., TOLERANCE);
        near(radial(&field, [10., 10., 10. + d]), d / 10., TOLERANCE);
    }
}

#[test]
fn a_tall_box_is_centered_at_its_middle_height() {
    let field = cube(60., Mode::Lobes);
    near(center(&field, [10., 10., 45.])[2], 30., 0.5);
    for p in [[10., 10., 15.], [10., 10., 45.], [15., 10., 30.]] {
        near(radial(&field, p), 0.5, TOLERANCE);
    }
}

#[test]
fn grades_every_body_towards_its_own_center() {
    let squares = [rectangle(0., 0., 20., 20.), rectangle(30., 0., 50., 20.)];
    let field = field(&squares, 20., Mode::Lobes);
    near(center(&field, [5., 10., 10.])[0], 10., 0.5);
    near(center(&field, [45., 10., 10.])[0], 40., 0.5);
    near(radial(&field, [40., 10., 10.]), 0., TOLERANCE);
    near(radial(&field, [30., 10., 10.]), 1., TOLERANCE);
}

#[test]
fn beyond_one_outside_of_the_object() {
    let field = cube(20., Mode::Lobes);
    assert!(radial(&field, [-5., 10., 10.]) > 1.);
    assert!(radial(&field, [10., 10., 30.]) > 1.);
}

/// 100 layers through the union of spheres of 10 mm radius centered at z = 10.
fn spheres(centers: &[[f64; 3]]) -> Field {
    let layers: Vec<_> = (0..100)
        .map(|i| {
            let z = 0.2 * f64::from(i) + 0.1;
            let r = (100. - (z - 10.) * (z - 10.)).max(0.).sqrt();
            let circles: Vec<_> = centers
                .iter()
                .map(|c| {
                    let at = |k: i32| {
                        let a = f64::from(k) * 2. * PI / 90.;
                        point(c[0] + r * a.cos(), c[1] + r * a.sin())
                    };
                    Polygon::new((0..90).map(at).collect())
                })
                .collect();
            union_ex(&circles)
        })
        .collect();
    let slices: Vec<_> = layers
        .iter()
        .enumerate()
        .map(|(i, l)| FieldSlice { bottom: 0.2 * i as f64, top: 0.2 * (i + 1) as f64, regions: l })
        .collect();
    Field::new(&slices, extents(&layers[50]), Mode::Lobes, S)
}

#[test]
fn grades_every_lobe_of_a_body_towards_its_own_center() {
    // Their centers are 16 mm apart: the neck between them is 6 mm deep.
    let centers = [[10., 10., 10.], [26., 10., 10.]];
    let field = spheres(&centers);
    for c in centers {
        near(center(&field, c)[0], c[0], 0.5);
        near(radial(&field, c), 0., TOLERANCE);
        near(radial(&field, [c[0], c[1], c[2] + 9.5]), 1., 2. * TOLERANCE);
    }
    // The side between the lobes is half way to the surface, where both patterns morph into each other.
    let between = radials(&field, [18., 10., 10.]);
    assert_eq!(between.len(), 2);
    for (_, t, weight) in between {
        near(t, 0.5, 2. * TOLERANCE);
        near(f64::from(weight), 0.5, 0.05);
    }
}

#[test]
fn blends_the_lobes_meeting_at_a_junction_continuously() {
    let centers = [[10., 10., 10.], [26., 10., 10.], [18., 10. + 8. * 3f64.sqrt(), 10.]];
    let field = spheres(&centers);
    let junction: [f64; 3] = std::array::from_fn(|i| centers.iter().map(|c| c[i]).sum::<f64>() / 3.);
    let (mut max_count, mut max_jump, mut max_error) = (0, 0f32, 0f32);
    for row in 0..=100 {
        let mut previous = [0f32; 3];
        for step in 0..=200 {
            let p = [junction[0] + 0.01 * f64::from(step) - 1., junction[1] + 0.02 * f64::from(row) - 1., junction[2]];
            let found = radials(&field, p);
            max_count = max_count.max(found.len());
            let mut weights = [0f32; 3];
            for (center, _, weight) in found {
                let distance = |c: &[f64; 3]| (0..3).map(|i| (c[i] - center[i]).powi(2)).sum::<f64>();
                let nearest = (0..3).min_by(|&a, &b| distance(&centers[a]).total_cmp(&distance(&centers[b]))).unwrap();
                weights[nearest] += weight;
            }
            max_error = max_error.max((weights.iter().sum::<f32>() - 1.).abs());
            if step > 0 {
                for k in 0..3 {
                    max_jump = max_jump.max((weights[k] - previous[k]).abs());
                }
            }
            previous = weights;
        }
    }
    assert_eq!(max_count, 3);
    assert!(max_error < 1e-5, "{max_error}");
    assert!(max_jump < 0.05, "{max_jump}");
}

#[test]
fn empty_when_the_object_is_thinner_than_the_grid_cells() {
    // A 0.3 mm square bar between the nodes of a grid sized by a 200 mm bounding box.
    let bar = [rectangle(0.1, 0.1, 0.4, 0.4)];
    let slices: Vec<_> =
        (0..1000).map(f64::from).map(|i| FieldSlice { bottom: 0.2 * i, top: 0.2 * (i + 1.), regions: &bar }).collect();
    let bounds = BoundingBox::from_points(&[point(0., 0.), point(200., 200.)], false);
    assert!(Field::new(&slices, bounds, Mode::Lobes, S).is_empty());
}

#[test]
fn depth_follows_the_distance_to_the_surface_relative_to_the_deepest_point() {
    // From 10 to 50 mm high the axis is as deep as the center.
    let field = cube(60., Mode::SmoothBlend);
    for z in [15., 30., 45.] {
        near(field.depth([10., 10., z]), 1., TOLERANCE);
    }
    near(field.depth([5., 10., 30.]), 0.5, TOLERANCE);
    near(field.depth([10., 10., 55.]), 0.5, TOLERANCE);
    near(field.depth([0., 10., 30.]), 0., TOLERANCE);
}

#[test]
fn distance_warp_follows_the_distance_to_the_surface() {
    // In a cube the depth falls linearly along every ray from the center, so Distance warp matches Lobes.
    let in_cube = cube(20., Mode::DistanceWarp);
    near(radial(&in_cube, [10.; 3]), 0., TOLERANCE);
    near(radial(&in_cube, [15., 10., 10.]), 0.5, TOLERANCE);
    near(radial(&in_cube, [10., 10., 20.]), 1., TOLERANCE);
    // In a tall box Lobes grades the axis towards the ends, Distance warp keeps it deep.
    let lobes = cube(60., Mode::Lobes);
    let warp = cube(60., Mode::DistanceWarp);
    for z in [15., 45.] {
        near(radial(&lobes, [10., 10., z]), 0.5, TOLERANCE);
        assert!(radial(&warp, [10., 10., z]) < 0.25);
    }
    near(radial(&warp, [0., 10., 30.]), 1., TOLERANCE);
}

#[test]
fn a_2d_field_grades_every_section_normal_to_the_axis_on_its_own() {
    let normal_z = cube(60., Mode::NormalZ);
    for z in [5., 30., 55.] {
        near(radial(&normal_z, [10., 10., z]), 0., TOLERANCE);
        near(radial(&normal_z, [15., 10., z]), 0.5, TOLERANCE);
        near(radial(&normal_z, [10., 0., z]), 1., TOLERANCE);
    }
    // Normal to X the sections are 20 x 60 mm.
    let normal_x = cube(60., Mode::NormalX);
    for x in [3., 10., 17.] {
        near(radial(&normal_x, [x, 15., 30.]), 0.5, TOLERANCE);
        near(radial(&normal_x, [x, 10., 45.]), 0.5, TOLERANCE);
    }
}
