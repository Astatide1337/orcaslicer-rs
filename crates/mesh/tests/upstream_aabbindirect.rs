//! tests/libslic3r/test_aabbindirect.cpp
use orca_geometry::AabbTreeTriangles;

fn near(value: f64, expected: f64) {
    assert!((value - expected).abs() <= 1e-5 * expected.abs().max(1.), "{value} != {expected}");
}

#[test]
fn a_tree_over_a_box_answers_ray_and_closest_queries() {
    let cube = orca_mesh::its_make_cube(1., 1., 1.);
    let tree = AabbTreeTriangles::new_f32(cube.vertices(), cube.indices(), 0.).unwrap();
    let up = [0., 0., 1.];

    near(tree.first_hit([0.5, 0.5, -5.], up, 1e-6).unwrap().t.into(), 5.);

    let mut distances: Vec<f32> = tree.all_hits([0.3, 0.5, -5.], up, 1e-6).iter().map(|h| h.t).collect();
    distances.sort_by(f32::total_cmp);
    assert_eq!(distances.len(), 2);
    near(distances[0].into(), 5.);
    near(distances[1].into(), 6.);

    for (z, distance, surface) in [(-5., 5., 0.), (5., 4., 1.)] {
        let (_, squared, closest) = tree.closest([0.3, 0.5, z], f64::INFINITY).unwrap();
        near(squared, distance * distance);
        near(closest[0], 0.3);
        near(closest[1], 0.5);
        near(closest[2], surface);
    }
}
