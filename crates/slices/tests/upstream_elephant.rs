//! Scenarios from the pinned tests/libslic3r/test_elephant_foot_compensation.cpp.
//! `upstream_elephant.txt` holds its fixture outlines: name, contour, holes.

use orca_geometry::{ExPolygon, Point, Polygon, Scale, union_ex};
use orca_slices::elephant_foot_compensation;
use orca_toolpath::Flow;

fn polygon(points: &[(i64, i64)]) -> Polygon {
    Polygon::new(points.iter().map(|&(x, y)| Point::new(x, y)).collect())
}
fn expolygon(points: &[(i64, i64)]) -> ExPolygon {
    ExPolygon { contour: polygon(points), holes: vec![] }
}
fn fixture(name: &str) -> ExPolygon {
    let rings = include_str!("upstream_elephant.txt")
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(';'))
        .unwrap();
    let mut rings = rings.split(';').map(|ring| {
        let point = |p: &str| {
            let (x, y) = p.split_once(',').unwrap();
            (x.parse().unwrap(), y.parse().unwrap())
        };
        polygon(&ring.split(' ').map(point).collect::<Vec<_>>())
    });
    ExPolygon { contour: rings.next().unwrap(), holes: rings.collect() }
}
fn compensate(input: &ExPolygon, width: f32, amount: f32) -> ExPolygon {
    let flow = Flow::new(width, 0.2, 0.4).unwrap();
    elephant_foot_compensation(input, &flow, f64::from(amount), Scale::Standard)
}
fn assert_smaller(input: &ExPolygon, width: f32, amount: f32) {
    let out = compensate(input, width, amount);
    let area = out.area();
    assert!(area > 0. && area < input.area(), "{width} {amount}: {area} of {}", input.area());
    assert!(out.contour.is_counter_clockwise() && out.holes.iter().all(|h| !h.is_counter_clockwise()));
}

#[test]
fn contour_with_hole_keeps_its_parts() {
    assert_smaller(&fixture("contour_with_hole"), 0.419999987, 0.2);
}

#[test]
fn tiny_contour_is_not_compensated() {
    let tiny = expolygon(&[
        (133382606, 94912473),
        (134232493, 95001115),
        (133783926, 95159440),
        (133441897, 95180666),
        (133408242, 95191984),
        (133339012, 95166830),
        (132991642, 95011087),
        (133206549, 94908304),
    ]);
    assert_eq!(compensate(&tiny, 0.419999987, 0.2), tiny);
}

#[test]
fn large_box_and_thin_ring_shrink() {
    let large = expolygon(&[(50000000, 50000000), (0, 50000000), (0, 0), (50000000, 0)]);
    assert_smaller(&large, 0.419999987, 0.21);
    assert_smaller(&fixture("thin_ring"), 0.419999987, 0.25);
}

#[test]
fn rectangle_with_a_narrow_part_shrinks() {
    let w = Scale::Standard.scaled(10.);
    let h = Scale::Standard.scaled(0.8);
    let epsilon = Scale::Standard.scaled_epsilon() as i64;
    let rectangle = expolygon(&[(0, 0), (0, w), (w, w), (w, 0)]);
    let narrow = expolygon(&[(w - epsilon, w / 2), (w - epsilon, w / 2 + h), (2 * w, w / 2 + h), (2 * w, w / 2)]);
    let joined = union_ex(&vec![rectangle, narrow]).swap_remove(0);
    assert_smaller(&joined, 0.45, 0.25);
    assert_smaller(&joined, 0.35, 0.17);
}

#[test]
fn box_with_a_hole_close_to_the_wall_shrinks() {
    assert_smaller(&fixture("box_with_hole_close_to_wall"), 0.419999987, 0.25);
}

#[test]
fn spirograph_wheel_shrinks() {
    let gear = fixture("spirograph_gear_1mm");
    assert_smaller(&gear, 0.45, 0.25);
    assert_smaller(&gear, 0.35, 0.17);
    assert_smaller(&gear, 0.45, 0.6);
}

#[test]
fn vase_with_fins_shrinks() {
    assert_smaller(&fixture("vase_with_fins"), 0.419999987, 0.41);
}
