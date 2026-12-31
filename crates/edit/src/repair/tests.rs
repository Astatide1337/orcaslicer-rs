//! tests/libslic3r/test_mesh_repair.cpp
use super::*;

fn cube(size: f64, offset: [f32; 3]) -> Mesh {
    let mut m = orca_mesh::its_make_cube(size, size, size);
    m.translate(offset);
    m
}

fn soup(mesh: &Mesh) -> Mesh {
    let points = mesh.indices().iter().flatten().map(|&i| mesh.vertices()[i]).collect();
    let faces = (0..mesh.indices().len()).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect();
    Mesh::new(points, faces).unwrap()
}

fn solid(mesh: &Mesh, volume: f64) -> (Mesh, RepairStats) {
    let (fixed, stats) = repair_mesh(mesh, |_, _| true).unwrap();
    assert!(fixed.face_neighbors().iter().flatten().all(Option::is_some));
    assert!((f64::from(fixed.volume()) - volume).abs() <= volume * 1e-4);
    for (i, &face) in fixed.indices().iter().enumerate() {
        for &other in &fixed.indices()[..i] {
            assert!(!shell::intersects(face, other, fixed.vertices()), "{face:?} {other:?}");
        }
    }
    (fixed, stats)
}

#[test]
fn triangle_soup_and_cracks() {
    let m = soup(&cube(20., [0.; 3]));
    let (fixed, stats) = solid(&m, 8000.);
    assert!(stats.modified);
    assert_eq!(fixed.vertices().len(), 8);
    let mut points = m.vertices().to_vec();
    for p in &mut points[..6] {
        p[0] += 1e-5;
        p[1] -= 1e-5;
        p[2] += 1e-5;
    }
    assert!(solid(&Mesh::new(points, m.indices().to_vec()).unwrap(), 8000.).1.welded_vertices > 0);
}

#[test]
fn flipped_faces_inside_out_and_holes() {
    let mut m = cube(20., [0.; 3]);
    let mut faces = m.indices().to_vec();
    for i in [1, 5] {
        faces[i].swap(1, 2);
    }
    solid(&Mesh::new(m.vertices().to_vec(), faces).unwrap(), 8000.);
    let open = Mesh::new(m.vertices().to_vec(), m.indices()[3..].to_vec()).unwrap();
    assert!(solid(&open, 8000.).1.filled_holes > 0);
    m.flip_triangles();
    solid(&m, 8000.);
}

#[test]
fn top_edge_t_junction() {
    let points = [
        [0, 0, 0],
        [20, 0, 0],
        [20, 20, 0],
        [0, 20, 0],
        [0, 0, 20],
        [20, 0, 20],
        [20, 20, 20],
        [0, 20, 20],
        [10, 0, 20],
    ];
    let faces = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 8, 7],
        [8, 6, 7],
        [8, 5, 6],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    solid(&Mesh::new(points.map(|p| p.map(|x| x as f32)).to_vec(), faces).unwrap(), 8000.);
}

#[test]
fn crossing_shells_and_nonzero_winding() {
    let mut m = cube(20., [0.; 3]);
    let mut other = cube(20., [10.; 3]);
    other.flip_triangles();
    m.merge(&other);
    let (fixed, stats) = repair_mesh(&m, |_, _| true).unwrap();
    assert_eq!(stats.reversed_shells, 1);
    assert!(fixed.face_neighbors().iter().flatten().all(Option::is_some));
    assert!((fixed.volume() - 16000.).abs() < 1.6);
    assert_eq!(fixed.split().len(), 2);
    for cavity in [false, true] {
        let mut outer = cube(20., [0.; 3]);
        let mut inner = cube(10., [5.; 3]);
        if cavity {
            inner.flip_triangles();
        }
        outer.merge(&inner);
        let (fixed, stats) = solid(&outer, if cavity { 7000. } else { 8000. });
        assert_eq!(stats.modified, !cavity);
        assert_eq!(fixed.indices().len(), if cavity { 24 } else { 12 });
    }
}

#[test]
fn touching_walls_and_two_sided_soup() {
    let mut left = cube(10., [0.; 3]);
    let mut right =
        Mesh::new(left.vertices().iter().map(|&[x, y, z]| [20. - x, y, z]).collect(), left.indices().to_vec()).unwrap();
    right.flip_triangles();
    left.merge(&right);
    assert_eq!(solid(&soup(&left), 2000.).0.split().len(), 1);
    let mut front = cube(20., [0.; 3]);
    let mut back = front.clone();
    back.flip_triangles();
    front.merge(&back);
    solid(&soup(&front), 8000.);
}

#[test]
fn annular_caps() {
    let n = 64;
    let angle = std::f64::consts::TAU / n as f64;
    let mut points = vec![];
    for r in [10., 7.] {
        for i in 0..n {
            let a = angle * i as f64;
            for z in [0., 20.] {
                points.push([(r * a.cos()) as f32, (r * a.sin()) as f32, z]);
            }
        }
    }
    let mut faces = vec![];
    for i in 0..n {
        let a = 2 * i;
        let b = 2 * ((i + 1) % n);
        faces.extend([
            [a, b, b + 1],
            [a, b + 1, a + 1],
            [2 * n + a, 2 * n + b + 1, 2 * n + b],
            [2 * n + a, 2 * n + a + 1, 2 * n + b + 1],
        ]);
    }
    solid(&Mesh::new(points, faces).unwrap(), 20. * 0.5 * n as f64 * (100. - 49.) * angle.sin());
}

fn perforated_tube(rims: &[(usize, f64, f64)]) -> Mesh {
    let mut points = vec![];
    let mut faces = vec![];
    for (j, &(segments, radius, x)) in rims.iter().enumerate() {
        let offset = points.len();
        for i in 0..segments {
            let angle = std::f64::consts::TAU * i as f64 / segments as f64;
            for z in [0., 5.] {
                points.push([(x + radius * angle.cos()) as f32, (radius * angle.sin()) as f32, z]);
            }
            let a = offset + 2 * i;
            let b = offset + 2 * ((i + 1) % segments);
            for mut face in [[a, b, b + 1], [a, b + 1, a + 1]] {
                if j != 0 {
                    face.reverse();
                }
                faces.push(face);
            }
        }
    }
    Mesh::new(points, faces).unwrap()
}

#[test]
fn both_holes_stay_open_in_each_cap() {
    let mesh = perforated_tube(&[(32, 10., 0.), (12, 2., -5.), (13, 2., 5.)]);
    let area = |n: f64, r: f64| 0.5 * n * r * r * (std::f64::consts::TAU / n).sin();
    let (fixed, stats) = solid(&mesh, 5. * (area(32., 10.) - area(12., 2.) - area(13., 2.)));
    assert_eq!(fixed.indices().len(), 232);
    assert_eq!(fixed.split().len(), 1);
    assert_eq!(stats.filled_holes, 6);
    assert_eq!(stats.reversed_shells, 0);
}

#[test]
fn annular_cap_triangulation_reports_progress_and_cancels() {
    let mesh = perforated_tube(&[(96, 10., 0.), (96, 7., 0.)]);
    let mut progress = Vec::new();
    let result = repair_mesh(&mesh, |step, total| {
        assert_eq!(total, 100);
        progress.push(step);
        step < 35
    });
    assert_eq!(result.unwrap_err(), "repair cancelled");
    assert!(progress.contains(&30));
    assert!(progress.windows(2).all(|steps| steps[0] <= steps[1]));
    assert!((35..60).contains(progress.last().unwrap()));
}

#[test]
fn stray_triangle_and_flat_sheet() {
    let mut m = cube(20., [0.; 3]);
    m.merge(&Mesh::new(vec![[30., 0., 0.], [40., 0., 0.], [30., 10., 0.]], vec![[0, 1, 2]]).unwrap());
    assert_eq!(solid(&m, 8000.).1.removed_shells, 1);
    let sheet = Mesh::new(vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.], [0., 10., 0.]], vec![[0, 1, 2], [0, 2, 3]])
        .unwrap();
    assert!(!repair_mesh(&sheet, |_, _| true).unwrap_err().is_empty());
    assert_eq!(sheet.indices().len(), 2);
}

#[test]
fn sphere_unchanged_and_progress_cancellable() {
    let sphere = orca_mesh::its_make_sphere(10., std::f64::consts::TAU / 36.);
    let (fixed, stats) = repair_mesh(&sphere, |_, _| true).unwrap();
    assert!(!stats.modified);
    assert_eq!(fixed.vertices(), sphere.vertices());
    assert_eq!(fixed.indices(), sphere.indices());
    let m = soup(&cube(20., [0.; 3]));
    let mut reported = vec![];
    repair_mesh(&m, |i, n| {
        reported.push(100 * i / n);
        true
    })
    .unwrap();
    reported.dedup();
    assert_eq!(reported, [10, 25, 60, 90, 95]);
    let original = m.clone();
    assert_eq!(repair_mesh(&m, |_, _| false).unwrap_err(), "repair cancelled");
    assert_eq!(original.indices(), m.indices());
    assert_eq!(original.vertices(), m.vertices());
}
