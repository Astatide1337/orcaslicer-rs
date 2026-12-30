//! MeshRepair.cpp. Clean and orient a single shell, then check for intersections.
//! Reject shapes outside this path before replacing the original mesh.
mod groups;
mod shell;
mod weld;
use orca_mesh::{Face, IndexedTriangleSet as Mesh};
use std::collections::HashMap;

#[derive(Debug, Default, Clone, Copy)]
pub struct RepairStats {
    pub modified: bool,
    pub removed_triangles: usize,
    pub reversed_shells: usize,
    pub removed_shells: usize,
    pub filled_holes: usize,
}

fn compact(mesh: &Mesh, faces: &mut [Face]) -> Vec<[f32; 3]> {
    let mut map = vec![None; mesh.vertices().len()];
    let mut points = vec![];
    for i in faces.iter_mut().flatten() {
        *i = *map[*i].get_or_insert_with(|| {
            points.push(mesh.vertices()[*i]);
            points.len() - 1
        });
    }
    points
}

fn clean(mesh: &Mesh) -> Vec<Face> {
    let mut groups = HashMap::<Face, [Vec<usize>; 2]>::new();
    for (i, &f) in mesh.indices().iter().enumerate() {
        let mut key = f;
        key.sort_unstable();
        if key[0] == key[1] || key[1] == key[2] {
            continue;
        }
        let j = f.iter().position(|&v| v == key[0]).unwrap();
        let odd = f[(j + 1) % 3] > f[(j + 2) % 3];
        groups.entry(key).or_default()[odd as usize].push(i);
    }
    let mut keep = vec![false; mesh.indices().len()];
    for pair in groups.values() {
        if pair[0].len() != pair[1].len() {
            keep[pair[usize::from(pair[1].len() > pair[0].len())][0]] = true;
        }
    }
    mesh.indices().iter().enumerate().filter_map(|(i, &f)| keep[i].then_some(f)).collect()
}

fn orient(
    faces: &mut [Face],
    verts: &[[f32; 3]],
    stats: &mut RepairStats,
) -> Result<Vec<(usize, usize)>, &'static str> {
    let mut uses = HashMap::<(usize, usize), Vec<(usize, usize)>>::new();
    for (i, f) in faces.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (f[k], f[(k + 1) % 3]);
            uses.entry((a.min(b), a.max(b))).or_default().push((i, k));
        }
    }
    let mut links = vec![vec![]; faces.len()];
    let mut border = vec![];
    for edges in uses.values() {
        match edges[..] {
            [(i, k)] => border.push((i, k)),
            [(i, k), (j, l)] => {
                let same = faces[i][k] == faces[j][l];
                links[i].push((j, same));
                links[j].push((i, same));
            }
            _ => return Err("non-manifold edge repair unavailable"),
        }
    }
    let mut stack = vec![(0, false)];
    let mut flip = vec![None; faces.len()];
    let mut vote = 0.;
    while let Some((i, want)) = stack.pop() {
        if let Some(old) = flip[i] {
            if old != want {
                return Err("conflicting shell orientation");
            }
            continue;
        }
        flip[i] = Some(want);
        let (n, _) = plane(faces[i], verts);
        let area = n.iter().map(|x| x * x).sum::<f64>().sqrt();
        vote += if want { -area } else { area };
        stack.extend(links[i].iter().map(|&(j, same)| (j, want ^ same)));
    }
    if flip.contains(&None) {
        return Err("multiple shell repair unavailable");
    }
    border.sort_unstable();
    for (i, f) in faces.iter_mut().enumerate() {
        if flip[i] != Some(vote < 0.) {
            f.swap(1, 2);
            stats.reversed_shells = 1;
            for (id, k) in &mut border {
                if *id == i {
                    *k = 2 - *k;
                }
            }
        }
    }
    Ok(border.into_iter().map(|(i, k)| (faces[i][k], faces[i][(k + 1) % 3])).collect())
}

fn plane(f: Face, verts: &[[f32; 3]]) -> ([f64; 3], [f64; 3]) {
    let [a, b, c] = f.map(|i| verts[i].map(f64::from));
    let n = std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        (b[j] - a[j]) * (c[k] - a[k]) - (b[k] - a[k]) * (c[j] - a[j])
    });
    (n, a)
}

// CGAL projects onto the plane of the hole, with the first nonzero
// normal component positive. For cocircular points the Delaunay tie
// excludes the lexicographically last projected point from the diagonal.
fn rectangular_patch(ids: [usize; 4], points: &[[f32; 3]]) -> Result<[Face; 2], &'static str> {
    let [a, b, c, d] = ids;
    let vertices = ids.map(|i| points[i].map(f64::from));
    let [p, q, r, s] = vertices;
    let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let edge = |t: [f64; 3]| std::array::from_fn(|i| t[i] - p[i]);
    if (0..3).any(|i| p[i] + r[i] != q[i] + s[i]) || dot(edge(q), edge(s)) != 0. {
        return Err("non-rectangular four-sided hole");
    }
    let (mut n, _) = plane([a, b, c], points);
    let first = n.iter().find(|&&x| x != 0.).ok_or("degenerate boundary")?;
    if *first < 0. {
        n = n.map(|x| -x);
    }
    let [x, y, z] = n;
    let u = if z.abs() >= y.abs() { [z, 0., -x] } else { [y, -x, 0.] };
    let [i, j, k] = u;
    let v = [y * k - z * j, z * i - x * k, x * j - y * i];
    let projected = vertices.map(|t| [dot(t, u), dot(t, v)]);
    let last = (0..4).max_by(|&a, &b| projected[a].partial_cmp(&projected[b]).unwrap()).unwrap();
    Ok(if last % 2 == 1 { [[a, d, c], [b, a, c]] } else { [[d, c, b], [b, a, d]] })
}

pub fn repair_mesh(
    mesh: &Mesh,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<(Mesh, RepairStats), &'static str> {
    let mut stats = RepairStats::default();
    if mesh.indices().is_empty() {
        return Ok((mesh.clone(), stats));
    }
    if let Some(result) = groups::closed(mesh, &mut progress)? {
        return Ok(result);
    }
    let mut soup = mesh.clone();
    let merged = soup.merge_vertices();
    let mut faces = clean(&soup);
    stats.removed_triangles = mesh.indices().len() - faces.len();
    if faces.len() < 3 {
        return Err("The mesh does not enclose any volume.");
    }
    // MeshRepair compacts in first-use order before orienting the soup.
    let mut points = compact(&soup, &mut faces);
    let border = orient(&mut faces, &points, &mut stats)?;
    let dirty = merged != 0 || stats.removed_triangles > 0 || stats.reversed_shells > 0 || !border.is_empty();
    if !border.is_empty() {
        let (a, b) = border[0];
        let next = |i| border.iter().find(|e| e.0 == i).map(|e| e.1).ok_or("broken boundary");
        let c = next(b)?;
        let d = next(c)?;
        match border.len() {
            3 if d == a => faces.push([c, b, a]),
            4 if next(d)? == a => faces.extend(rectangular_patch([a, b, c, d], &points)?),
            _ => return Err("unsupported hole boundary"),
        }
        stats.filled_holes = 1;
    }
    if !dirty {
        points = mesh.vertices().to_vec();
        faces = mesh.indices().to_vec();
    }
    let reverse = shell::inward(&faces, &points, &mut progress)?;
    if !progress(faces.len(), faces.len()) {
        return Err("repair cancelled");
    }
    stats.modified = dirty || reverse;
    if !stats.modified {
        return Ok((mesh.clone(), stats));
    }
    if reverse {
        stats.reversed_shells += 1;
    }
    // Surface_mesh emits source(h), target(h), target(next(h)).
    for f in &mut faces {
        if reverse { f.swap(1, 2) } else { f.rotate_right(1) }
    }
    Ok((Mesh::new(points, faces).map_err(|_| "invalid repaired mesh")?, stats))
}

/// ModelVolume::repair. A repaired triangle mesh
/// has no initial shift, even when the original file was off center.
pub fn repair_volume(
    volume: &mut orca_model::ModelVolume,
    keep_paint: bool,
    progress: impl FnMut(usize, usize) -> bool,
) -> Result<RepairStats, &'static str> {
    let (mesh, stats) = repair_mesh(&volume.mesh, progress)?;
    if stats.modified {
        let old = std::mem::replace(&mut volume.mesh, mesh.into());
        volume.id = orca_model::ObjectId::allocate(14);
        volume.loaded_stats = None;
        let part = volume.is_model_part();
        for paint in [
            &mut volume.supported_facets,
            &mut volume.seam_facets,
            &mut volume.mmu_segmentation_facets,
            &mut volume.fuzzy_skin_facets,
        ] {
            *paint = if part && keep_paint {
                orca_model::TriangleSelector::remap_painting(&old, paint, &volume.mesh, Default::default(), None)
            } else {
                Default::default()
            };
        }
        volume.texture_displacement_facets = Default::default();
    }
    Ok(stats)
}

#[test]
fn repair_remaps_paint_on_the_centered_mesh() {
    use crate::{ObjectEdit, edit_object};
    use orca_model::{Model, ModelVolumeType};
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    let open = Mesh::new(cube.vertices().to_vec(), cube.indices()[..11].to_vec()).unwrap();
    let mut model = Model::default();
    let v = model.add_object().add_volume(open, ModelVolumeType::ModelPart);
    v.source.mesh_offset = [100., 50., 40.];
    assert!(v.supported_facets.set_triangle_from_string(0, "4"));
    assert!(v.seam_facets.set_triangle_from_string(1, "8"));
    assert!(v.mmu_segmentation_facets.set_triangle_from_string(2, "4"));
    assert!(v.fuzzy_skin_facets.set_triangle_from_string(3, "4"));
    let result = edit_object(&model, 0, ObjectEdit::Repair { volume: 0, keep_paint: true }, |_, _| true).unwrap();
    let cleared = edit_object(&model, 0, ObjectEdit::Repair { volume: 0, keep_paint: false }, |_, _| true).unwrap();
    assert!(cleared[0].volumes[0].supported_facets.is_empty());
    let repaired = &result[0].volumes[0];
    assert_eq!(repaired.mesh.indices().len(), 12);
    assert_eq!(model.objects[0].volumes[0].mesh.indices().len(), 11);
    assert_eq!(repaired.supported_facets.get_triangle_as_string(0), "4");
    assert_eq!(repaired.seam_facets.get_triangle_as_string(1), "8");
    assert_eq!(repaired.mmu_segmentation_facets.get_triangle_as_string(2), "4");
    assert_eq!(repaired.fuzzy_skin_facets.get_triangle_as_string(3), "4");
}

#[test]
fn missing_side_uses_reference_diagonal_and_face_order() {
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    let open = Mesh::new(cube.vertices().to_vec(), cube.indices()[..10].to_vec()).unwrap();
    let (fixed, stats) = repair_mesh(&open, |_, _| true).unwrap();
    assert_eq!(stats.filled_holes, 1);
    assert_eq!(fixed.indices().len(), 12);
    assert_eq!(fixed.triangle(10), [[20., 20., 20.], [0., 20., 0.], [0., 20., 20.]]);
    assert_eq!(fixed.triangle(11), [[20., 20., 20.], [20., 20., 0.], [0., 20., 0.]]);
}
