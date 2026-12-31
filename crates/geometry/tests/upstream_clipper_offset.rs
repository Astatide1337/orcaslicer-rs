//! Scenarios from the pinned tests/libslic3r/test_clipper_offset.cpp.

use orca_geometry::*;

const S: i64 = 1_000_000;
const MITERS: [f64; 3] = [2.0, 1.5, 1.2];

fn poly(points: &[(i64, i64)]) -> Polygon {
    Polygon::new(points.iter().map(|&(x, y)| Point::new(x * S, y * S)).collect())
}
fn square_box(holes: Vec<Polygon>) -> ExPolygon {
    ExPolygon { contour: poly(&[(0, 0), (20, 0), (20, 20), (0, 20)]), holes }
}
fn check(areas: &[f64], square_millimetres: f64) {
    let expected = square_millimetres * (S as f64) * (S as f64);
    assert_eq!(areas.len(), 1);
    assert!((areas[0] - expected).abs() <= 1e-5 * expected, "{} != {expected}", areas[0]);
}
fn areas(polygons: Vec<Polygon>) -> Vec<f64> {
    polygons.iter().map(Polygon::area).collect()
}
fn areas_ex(expolygons: Vec<ExPolygon>) -> Vec<f64> {
    expolygons.iter().map(ExPolygon::area).collect()
}

#[test]
fn box_offsets() {
    let square = square_box(vec![]);
    let delta = S as f32;
    for miter in MITERS {
        let join = Join::new(JoinType::Miter, miter);
        check(&areas(offset(&square, delta, join)), 22. * 22.);
        check(&areas(offset(&square, -delta, join)), 18. * 18.);
        check(&areas(variable_offset(&square, &[vec![delta; 4]], miter)), 22. * 22.);
        check(&areas(variable_offset(&square, &[vec![-delta; 4]], miter)), 18. * 18.);
    }
}

#[test]
fn box_with_hole_offsets() {
    let square = square_box(vec![poly(&[(5, 5), (5, 15), (15, 15), (15, 5)])]);
    let delta = S as f32;
    for miter in MITERS {
        let join = Join::new(JoinType::Miter, miter);
        check(&areas_ex(offset_ex(&square, delta, join)), 22. * 22. - 8. * 8.);
        check(&areas_ex(offset_ex(&square, -delta, join)), 18. * 18. - 12. * 12.);
        let deltas = |d: f32| [vec![d; 4], vec![d; 4]];
        check(&areas_ex(variable_offset_ex(&square, &deltas(delta), miter)), 22. * 22. - 8. * 8.);
        check(&areas_ex(variable_offset_ex(&square, &deltas(-delta), miter)), 18. * 18. - 12. * 12.);
    }
}

#[test]
fn right_triangle_offsets() {
    let triangle = ExPolygon { contour: poly(&[(0, 0), (20, 0), (0, 20)]), holes: vec![] };
    let bisector = std::f64::consts::PI / 8.;
    let tapered = (1. / bisector.sin() - 1.).powi(2) * bisector.tan();
    let side = 20. + 1. + 1. / bisector.tan();
    let expected = 0.5 * side * side - 2. * tapered;
    check(&areas(offset(&triangle, S as f32, Join::new(JoinType::Miter, 2.))), expected);
    check(&areas(variable_offset(&triangle, &[vec![S as f32; 3]], 2.)), expected);
}
