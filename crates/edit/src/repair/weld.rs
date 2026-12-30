//! MeshRepair.cpp weld_border_vertices. Only join open edges, and only
//! within a quarter of the shortest incident edge at both endpoints.
use super::{Mesh, compact};
use orca_geometry::KDTreeIndirect;
use orca_mesh::Neighbors;

fn root(ids: &mut [usize], mut i: usize) -> usize {
    while i != ids[i] {
        ids[i] = ids[ids[i]];
        i = ids[i];
    }
    i
}

pub(super) fn close(mesh: &Mesh, neighbors: &[Neighbors]) -> Option<(Mesh, usize)> {
    // clean_soup orders vertices by first use before choosing union roots.
    let mut faces = mesh.indices().to_vec();
    let points = compact(mesh, &mut faces);
    let coords: Vec<_> = points.iter().map(|p| p.map(f64::from)).collect();
    let dist = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt();
    let (lo, hi) = mesh.bounds();
    let tolerance = 1e-4 * dist(lo.map(f64::from), hi.map(f64::from));
    let mut radius = vec![tolerance; points.len()];
    let mut border = vec![false; points.len()];
    for (f, n) in faces.iter().zip(neighbors) {
        for i in 0..3 {
            let (a, b) = (f[i], f[(i + 1) % 3]);
            let r = 0.25 * dist(coords[a], coords[b]);
            for id in [a, b] {
                radius[id] = radius[id].min(r);
                border[id] |= n[i].is_none();
            }
        }
    }
    let ids: Vec<_> = (0..points.len()).filter(|&i| border[i]).collect();
    let tree = KDTreeIndirect::with_indices(&coords, ids.clone());
    let mut parent: Vec<_> = (0..points.len()).collect();
    let mut changed = false;
    for i in ids {
        let p = coords[i];
        let r = radius[i];
        for j in tree.in_box(p.map(|x| x - r), p.map(|x| x + r)) {
            if j < i && (0..3).map(|k| (p[k] - coords[j][k]).powi(2)).sum::<f64>() <= r.min(radius[j]).powi(2) {
                let a = root(&mut parent, i);
                let b = root(&mut parent, j);
                parent[a.max(b)] = a.min(b);
                changed = true;
            }
        }
    }
    if !changed {
        return None;
    }
    for i in faces.iter_mut().flatten() {
        *i = root(&mut parent, *i);
    }
    let welded = parent.iter().enumerate().filter(|(i, j)| *i != **j).count();
    Mesh::new(points, faces).ok().map(|mesh| (mesh, welded))
}

#[test]
fn close_crack_uses_first_encountered_vertex_and_respects_distance() {
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    for (gap, closes) in [(0.001, true), (0.01, false)] {
        let mut points = cube.vertices().to_vec();
        let mut faces = cube.indices().to_vec();
        faces[0][0] = points.len();
        points.push([20. - gap, 20., 0.]);
        let mesh = Mesh::new(points, faces).unwrap();
        let candidate = close(&mesh, &mesh.face_neighbors());
        assert_eq!(candidate.is_some(), closes);
        if closes {
            let (fixed, stats) = super::repair_mesh(&mesh, |_, _| true).unwrap();
            assert!(stats.modified);
            assert_eq!(fixed.vertices().len(), 8);
            assert!(fixed.vertices().contains(&[20. - gap, 20., 0.]));
            assert!(fixed.face_neighbors().iter().flatten().all(Option::is_some));
        }
    }
}
