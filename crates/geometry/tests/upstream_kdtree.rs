//! tests/libslic3r/test_kdtree.cpp
use orca_geometry::KDTreeIndirect;

/// Deterministic points in a box of the given half extent.
fn points(seed: u64, count: usize, half: f64) -> Vec<[f64; 3]> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((state >> 11) as f64 / (1u64 << 53) as f64 * 2. - 1.) * half
    };
    (0..count).map(|_| [next(), next(), next()]).collect()
}

#[test]
fn visiting_the_nearby_points_gives_what_collecting_them_gives() {
    let cloud = points(19937, 2000, 50.);
    let tree = KDTreeIndirect::new(&cloud);
    for radius in [0.5, 5., 25., 200.] {
        for center in points(1, 20, 50.) {
            let mut visited = vec![];
            tree.visit_nearby(center, radius, |i| visited.push(i));
            assert_eq!(visited, tree.nearby(center, radius));
        }
    }
}

#[test]
fn a_radius_search_returns_every_point_within_the_radius_and_no_other() {
    let cloud = points(2024, 500, 20.);
    let tree = KDTreeIndirect::new(&cloud);
    let (center, radius) = ([1., -2., 3.], 7.);
    let expected: Vec<usize> = (0..cloud.len())
        .filter(|&i| {
            (0..3).map(|d| (cloud[i][d] - center[d]) * (cloud[i][d] - center[d])).sum::<f64>() < radius * radius
        })
        .collect();
    let mut visited = vec![];
    tree.visit_nearby(center, radius, |i| visited.push(i));
    visited.sort_unstable();
    assert!(!expected.is_empty());
    assert_eq!(visited, expected);
}
