use orca_geometry::{ExPolygon, Join, Point, Polygon, Scale, offset_ex, union_ex};
use orca_mesh::{
    IndexedTriangleSet,
    slicer::{MeshSlicingParams, slice_mesh},
};
use proptest::{collection::vec, prelude::*};

/// Polygons that touch and cross themselves and each other, on a coarse grid so that edges and corners coincide.
fn polygons() -> impl Strategy<Value = Vec<Polygon>> {
    prop_oneof![Just(1_000_000i64), Just(37), Just(1)].prop_flat_map(|step| {
        let point = (-9i64..10, -9i64..10).prop_map(move |(x, y)| Point::new(x * step, y * step));
        vec(vec(point, 3..12).prop_map(|points| Polygon { points }), 1..5)
    })
}
fn area(items: &[ExPolygon]) -> f64 {
    items.iter().map(ExPolygon::area).sum()
}
/// Clipper rounds crossings to whole units, so every edge can move its area by about its length.
fn slack(items: &[&[Polygon]]) -> f64 {
    let points = || items.iter().flat_map(|i| i.iter()).flat_map(|p| &p.points);
    let size = points().map(|p| p.x.abs().max(p.y.abs())).max().unwrap_or(0) as f64;
    let n = points().count() as f64;
    n * n * (2. * size + 2.)
}
// Areas of unions and intersections need not add up: Clipper, the original one too, loses holes that touch the outline in
// corners. `oracle/clip` compares such cases with the original instead.
proptest! {
    #[test]
    fn united_areas_stay_as_they_are(a in polygons()) {
        let once = union_ex(&a);
        let twice = union_ex(&once);
        prop_assert!(area(&twice) + slack(&[&a]) >= area(&once));
        for e in &once {
            // Rounding can turn an area of a few units over.
            prop_assert!(e.area() >= -slack(&[&a]));
            prop_assert!(e.holes.iter().all(|h| h.area() <= slack(&[&a])));
        }
    }

    #[test]
    fn offsets_grow_and_shrink(a in polygons(), delta in 1f32..3e6) {
        let own = union_ex(&a);
        // Clipper leaves out edges that are shorter than 0.005 of the distance.
        let size = own.iter().flat_map(|e| e.contours()).flat_map(|c| &c.points).map(|p| p.x.abs().max(p.y.abs())).max().unwrap_or(0) as f64;
        let points: usize = own.iter().flat_map(|e| e.contours()).map(|c| c.points.len()).sum();
        let slack = slack(&[&a]) + points as f64 * 0.01 * f64::from(delta) * size;
        prop_assert!(area(&offset_ex(&own, delta, Join::SQUARE)) + slack >= area(&own));
        prop_assert!(area(&offset_ex(&own, -delta, Join::SQUARE)) <= area(&own) + slack);
    }

    /// The layers of a box are as large as the box.
    #[test]
    fn layers_fill_a_box(size in [0.5f32..200., 0.5f32..200., 0.5f32..50.], at in [-100f32..100., -100f32..100.], cuts in vec(0.01f32..0.99, 1..12)) {
        let [x, y, z] = size;
        let corner = |i: usize| [at[0] + if matches!(i % 4, 1 | 2) { x } else { 0. }, at[1] + if i % 4 > 1 { y } else { 0. }, if i > 3 { z } else { 0. }];
        let faces = [[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7], [0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7]];
        let mesh = IndexedTriangleSet::new((0..8).map(corner).collect(), faces.to_vec()).unwrap();
        let volume = x * y * z;
        prop_assert!((mesh.volume() - volume).abs() <= volume * 1e-3 + 0.05);
        let mut zs: Vec<f32> = cuts.iter().map(|c| c * z).collect();
        zs.sort_by(f32::total_cmp);
        let layers = slice_mesh(&mesh, &zs, MeshSlicingParams::default());
        prop_assert_eq!(layers.len(), zs.len());
        let unit = Scale::default().unscaled(1);
        for layer in &layers {
            prop_assert_eq!(layer.len(), 1);
            let found = layer[0].area() * unit * unit;
            prop_assert!((found - f64::from(x) * f64::from(y)).abs() < 0.01, "{} {}", found, x * y);
        }
    }
}
