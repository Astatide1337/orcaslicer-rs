//! tests/libslic3r/test_edge_grid.cpp
use orca_geometry::{BoundingBox, EdgeGrid, Point, Scale};

fn point(x: f64, y: f64) -> Point {
    Point::new_scale(Scale::Standard, x, y)
}

#[test]
fn propagates_signed_distances_across_the_interior_and_exterior() {
    let rectangle = vec![point(-10., -12.), point(10., -12.), point(10., 12.), point(-10., 12.)];
    let bounds = BoundingBox::from_points(&[point(-30., -32.), point(30., 32.)], false);
    let mut grid = EdgeGrid::with_bounds(&[rectangle], Scale::Standard.scale(1.) as _, false, bounds).unwrap();
    // Distances beyond the initialized edge band require backward propagation.
    grid.calculate_sdf();
    let check = |x, y, expected: f64| {
        let d = Scale::Standard.unscaled(1) * f64::from(grid.signed_distance_bilinear(point(x, y)).unwrap());
        assert!((d - expected).abs() <= 0.01, "({x}, {y}): {d} != {expected}");
    };
    check(0., 0., -10.);
    for sign in [-1., 1.] {
        check(sign * 5., 0., -5.);
        check(0., sign * 7., -5.);
        check(sign * 20., 0., 10.);
        check(0., sign * 22., 10.);
    }
}
