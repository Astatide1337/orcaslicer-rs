//! Closed shell checks before deciding that a repair needs no remeshing.
use super::{Face, plane};
use robust::{Coord, Coord3D, orient2d, orient3d};

type Point = [f32; 3];

fn point<T: Copy + Into<f64>>([x, y, z]: [T; 3]) -> Coord3D<T> {
    Coord3D { x, y, z }
}

fn same_side(a: f64, b: f64) -> bool {
    (a > 0. && b > 0.) || (a < 0. && b < 0.)
}

fn edge_hits<T: Copy + Into<f64>>([p, q]: [[T; 3]; 2], tri: [[T; 3]; 3]) -> bool {
    let [a, b, c] = tri.map(point);
    let (u, v) = (point(p), point(q));
    let (s, t) = (orient3d(a, b, c, u), orient3d(a, b, c, v));
    if same_side(s, t) {
        return false;
    }
    if s == 0. && t == 0. {
        // In the triangle plane, look for a separating edge of either polygon.
        for i in 0..3 {
            let project = |r: [T; 3]| Coord { x: r[i], y: r[(i + 1) % 3] };
            let [a, b, c] = tri.map(project);
            let winding = orient2d(a, b, c);
            if winding == 0. {
                continue;
            }
            let (u, v) = (project(p), project(q));
            let side = [a, b, c].map(|r| orient2d(u, v, r));
            if same_side(side[0], side[1]) && same_side(side[0], side[2]) {
                return false;
            }
            return ![(a, b), (b, c), (c, a)]
                .iter()
                .any(|&(x, y)| same_side(-winding, orient2d(x, y, u)) && same_side(-winding, orient2d(x, y, v)));
        }
        return true;
    }
    let side = [orient3d(u, v, a, b), orient3d(u, v, b, c), orient3d(u, v, c, a)];
    !side.iter().any(|&d| d < 0.) || !side.iter().any(|&d| d > 0.)
}

pub(super) fn intersects<T: Copy + Into<f64>>(a: Face, b: Face, points: &[[T; 3]]) -> bool {
    let shared = a.map(|i| b.contains(&i));
    if shared.iter().filter(|&&s| s).count() == 2 {
        // Adjacent triangles overlap only when coplanar on the same side of the edge.
        let [x, y, z] = a.map(|i| point(points[i]));
        let Some(other) = b.into_iter().find(|i| !a.contains(i)) else { return true };
        if orient3d(x, y, z, point(points[other])) != 0. {
            return false;
        }
        let (n, _) = plane(a, points);
        let (m, _) = plane(b, points);
        return (0..3).map(|k| n[k] * m[k]).sum::<f64>() <= 0.;
    }
    // With one common vertex any additional intersection reaches an opposite edge.
    [(a, b), (b, a)].iter().any(|&(f, g)| {
        (0..3).any(|i| {
            let (p, q) = (f[i], f[(i + 1) % 3]);
            !g.contains(&p) && !g.contains(&q) && edge_hits([points[p], points[q]], g.map(|j| points[j]))
        })
    })
}

/// `does_self_intersect`
pub(crate) fn crosses_itself(mesh: &super::Mesh) -> bool {
    let points = mesh.vertices();
    let faces = mesh.indices();
    if faces.iter().any(|&f| plane(f, points).0 == [0.; 3]) {
        return true;
    }
    let mut boxes: Vec<_> = faces
        .iter()
        .map(|&f| {
            let bound = |pick: fn(f32, f32) -> f32| [0, 1, 2].map(|k| f.map(|i| points[i][k]).into_iter().reduce(pick));
            (bound(f32::min), bound(f32::max), f)
        })
        .collect();
    boxes.sort_unstable_by(|a, b| a.0[0].partial_cmp(&b.0[0]).unwrap_or(std::cmp::Ordering::Equal));
    boxes.iter().enumerate().any(|(i, &(lo, hi, f))| {
        let near = boxes[i + 1..].iter().take_while(|b| b.0[0] <= hi[0]);
        near.filter(|b| (1..3).all(|k| b.0[k] <= hi[k] && lo[k] <= b.1[k])).any(|b| intersects(f, b.2, points))
    })
}

// MeshRepair uses the diagonal of the entire input, including other shells.
pub(super) fn tolerance(mesh: &super::Mesh) -> f64 {
    let (lo, hi) = mesh.bounds();
    1e-4 * (0..3).map(|i| (f64::from(hi[i]) - f64::from(lo[i])).powi(2)).sum::<f64>().sqrt()
}

pub(super) fn inward(
    faces: &mut Vec<Face>,
    stats: &mut super::RepairStats,
    points: &mut Vec<Point>,
    tolerance: f64,
    patch_ids: &[usize],
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Option<bool>, &'static str> {
    let mut bounds = Vec::with_capacity(faces.len());
    let mut area = 0.;
    let mut volume = 0.;
    let mut involved = std::collections::BTreeSet::new();
    let mut pairs = 0;

    for (id, &f) in faces.iter().enumerate() {
        let (n, p) = plane(f, points);
        let twice_area = n.iter().map(|x| x * x).sum::<f64>().sqrt();
        if twice_area == 0. {
            // CGAL self_intersections emits (face, face) for a collinear
            // triangle and omits it from the box sweep.
            involved.insert(id);
            pairs += 1;
            continue;
        }
        area += twice_area / 2.;
        volume += (0..3).map(|i| n[i] * (p[i] - f64::from(points[0][i]))).sum::<f64>() / 6.;
        let mut min = points[f[0]];
        let mut max = min;
        for i in 0..3 {
            for j in f {
                min[i] = min[i].min(points[j][i]);
                max[i] = max[i].max(points[j][i]);
            }
        }
        bounds.push((min, max, id));
    }
    if faces.len() < 4 || volume.abs() <= 0.1 * tolerance * area {
        return Ok(None);
    }
    bounds.sort_unstable_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    if 20 * involved.len() > faces.len() {
        return Ok(Some(volume < 0.));
    }
    for (i, &(lo, hi, f)) in bounds.iter().enumerate() {
        if i % 64 == 0 && !progress(i, faces.len()) {
            return Err("repair cancelled");
        }
        let patch = patch_ids.get(f).copied().unwrap_or(0);
        for &(min, max, g) in &bounds[i + 1..] {
            if min[0] > hi[0] {
                break;
            }
            // The cap triangulation already proves that two triangles from
            // the same patch have disjoint interiors in their projection.
            if patch != 0 && patch_ids[g] == patch {
                continue;
            }
            if (1..3).all(|k| min[k] <= hi[k] && lo[k] <= max[k]) && intersects(faces[f], faces[g], points) {
                involved.extend([f, g]);
                pairs += 1;
                // remove_local_self_intersections only attempts a local
                // repair when at most five percent of faces participate.
                if 20 * involved.len() > faces.len() {
                    return Ok(Some(volume < 0.));
                }
            }
        }
    }
    if !involved.is_empty() && super::local::repair(faces, points, involved, volume, &mut progress)? {
        stats.fixed_intersections += pairs;
    }
    Ok(Some(volume < 0.))
}

#[test]
fn adjacent_faces_may_touch_but_not_overlap() {
    let points = [
        [0., 0., 0.],
        [4., 0., 0.],
        [0., 4., 0.],
        [1., 1., 0.],
        [1., -1., 0.],
        [1., 1., 1.],
        [1., 1., -1.],
        [-1., -1., 0.],
        [-2., 1., 0.],
    ];
    let hits = |face| intersects([0, 1, 2], face, &points);
    assert!(hits([1, 0, 3]));
    assert!(!hits([1, 0, 4]));
    assert!(!hits([1, 0, 5]));
    assert!(hits([0, 5, 6]));
    assert!(!hits([0, 7, 8]));
    assert!(hits([4, 5, 6]));
    assert!(hits([3, 7, 8]));
}

#[test]
fn collinear_faces_count_toward_the_local_repair_limit() {
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    let mut points = cube.vertices().to_vec();
    points[1] = [10., 10., 0.];
    let mesh = super::Mesh::new(points, cube.indices().to_vec()).unwrap();
    let (fixed, stats) = super::repair_mesh(&mesh, |_, _| true).unwrap();
    assert!(!stats.modified);
    assert_eq!(fixed.vertices(), mesh.vertices());
    assert_eq!(fixed.indices(), mesh.indices());
}
