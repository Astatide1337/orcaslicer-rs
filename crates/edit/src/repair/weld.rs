//! MeshRepair.cpp weld_border_vertices. Only join open edges, and only
//! within a quarter of the shortest incident edge at both endpoints.
use super::{Mesh, compact, root};
use orca_geometry::KDTreeIndirect;

fn boundary(mesh: &Mesh) -> (Vec<usize>, bool) {
    let mut edges = std::collections::HashMap::new();
    for face in mesh.indices() {
        for k in 0..3 {
            let (a, b) = (face[k], face[(k + 1) % 3]);
            *edges.entry((a.min(b), a.max(b))).or_insert(0usize) += 1;
        }
    }
    let total = edges.len();
    let mut ids = vec![];
    for ((a, b), uses) in edges {
        if uses == 1 {
            ids.extend([a, b]);
        }
    }
    // Count endpoints before deduplicating: two per open edge.
    let mostly_open = ids.len() >= total;
    ids.sort_unstable();
    ids.dedup();
    (ids, mostly_open)
}

pub(super) fn close(mesh: &Mesh, tolerance: f64) -> Option<(Mesh, usize)> {
    let mut radius = tolerance;
    let mut current = None;
    let mut count = 0;
    let (mut ids, mut mostly_open) = boundary(mesh);
    while radius > 0. && radius <= 100. * tolerance && !ids.is_empty() {
        let input = current.as_ref().unwrap_or(mesh);
        if let Some((candidate, welded)) = pass(input, radius, &ids) {
            count += welded;
            (ids, mostly_open) = boundary(&candidate);
            current = Some(candidate);
        }
        if !mostly_open {
            break;
        }
        radius *= 10.;
    }
    current.map(|m| (m, count))
}

fn pass(mesh: &Mesh, tolerance: f64, ids: &[usize]) -> Option<(Mesh, usize)> {
    // The caller compacts vertices in first-use order before each pass.
    let points = mesh.vertices();
    let coords: Vec<_> = points.iter().map(|p| p.map(f64::from)).collect();
    let dist = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt();
    let mut radius = vec![tolerance; points.len()];
    let mut faces = mesh.indices().to_vec();
    for f in &faces {
        for i in 0..3 {
            let (a, b) = (f[i], f[(i + 1) % 3]);
            let r = 0.25 * dist(coords[a], coords[b]);
            for id in [a, b] {
                radius[id] = radius[id].min(r);
            }
        }
    }
    let tree = KDTreeIndirect::with_indices(&coords, ids.to_vec());
    let mut parent: Vec<_> = (0..points.len()).collect();
    let mut changed = false;
    for &i in ids {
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
    let joined = Mesh::new(points.to_vec(), faces).ok()?;
    let mut faces = super::clean(&joined);
    let points = compact(&joined, &mut faces);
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
        let mut faces = mesh.indices().to_vec();
        let ordered = Mesh::new(compact(&mesh, &mut faces), faces).unwrap();
        let candidate = close(&ordered, super::shell::tolerance(&mesh));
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

#[test]
fn widely_separated_panels_use_the_larger_border_passes() {
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    for gap in [0.01, 0.1] {
        let mut points = Vec::new();
        let mut faces = vec![];
        for (n, panel) in cube.indices().chunks_exact(2).enumerate() {
            let mut local = [None; 8];
            for face in panel {
                faces.push(face.map(|i| {
                    *local[i].get_or_insert_with(|| {
                        let mut p = cube.vertices()[i];
                        p[n / 2] += if n % 2 == 0 { gap } else { -gap };
                        points.push(p);
                        points.len() - 1
                    })
                }));
            }
        }
        let mesh = Mesh::new(points, faces).unwrap();
        let (fixed, stats) = super::repair_mesh(&mesh, |_, _| true).unwrap();
        assert_eq!(stats.welded_vertices, 16);
        assert_eq!(fixed.vertices().len(), 8);
        assert!(fixed.face_neighbors().iter().flatten().all(Option::is_some));
    }
}
