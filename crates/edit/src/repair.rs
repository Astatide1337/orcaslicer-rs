//! MeshRepair.cpp. Separate intact shells and repair the damaged triangle soup.
//! Reject shapes outside this path before replacing the original mesh.
mod groups;
mod hole;
mod local;
mod refine;
mod region;
mod shell;
pub(crate) use shell::crosses_itself;
#[cfg(test)]
mod tests;
mod weld;
use orca_mesh::{Face, IndexedTriangleSet as Mesh};
use std::collections::HashMap;

#[derive(Debug, Default, Clone, Copy)]
pub struct RepairStats {
    pub modified: bool,
    pub welded_vertices: usize,
    pub removed_triangles: usize,
    pub reversed_shells: usize,
    pub removed_shells: usize,
    pub filled_holes: usize,
    pub fixed_intersections: usize,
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

fn root(ids: &mut [usize], mut i: usize) -> usize {
    while i != ids[i] {
        ids[i] = ids[ids[i]];
        i = ids[i];
    }
    i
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
    let mut cancelled = vec![];
    for pair in groups.values() {
        if pair[0].len() != pair[1].len() {
            keep[pair[usize::from(pair[1].len() > pair[0].len())][0]] = true;
        } else {
            cancelled.push(pair[0][0].min(pair[1][0]));
        }
    }
    // Opposite windings cancel, except when that erases an entire
    // vertex-connected region. Keep its first occurrence of each face.
    if !cancelled.is_empty() {
        let mut parent: Vec<_> = (0..mesh.vertices().len()).collect();
        for &[a, b, c] in mesh.indices() {
            if a == b || a == c || b == c {
                continue;
            }
            for i in [b, c] {
                let x = root(&mut parent, a);
                let y = root(&mut parent, i);
                parent[x.max(y)] = x.min(y);
            }
        }
        let mut survives = vec![false; parent.len()];
        for (face, &kept) in mesh.indices().iter().zip(&keep) {
            if kept {
                survives[root(&mut parent, face[0])] = true;
            }
        }
        for i in cancelled {
            keep[i] = !survives[root(&mut parent, mesh.indices()[i][0])];
        }
    }
    mesh.indices().iter().enumerate().filter_map(|(i, &f)| keep[i].then_some(f)).collect()
}

fn orient(
    texture: bool,
    cuts: &[(usize, usize)],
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
    for (&(a, b), edges) in &uses {
        match edges[..] {
            [(i, k)] => border.push((i, k)),
            [(i, k), (j, l)] => {
                // A collinear flap still occupied this edge during the
                // orientation vote, so these faces were not twins yet.
                if cuts.contains(&(a, b)) || cuts.contains(&(b, a)) {
                    continue;
                }
                let same = faces[i][k] == faces[j][l];
                links[i].push((k, j, same));
                links[j].push((l, i, same));
            }
            _ => return Err("non-manifold edge repair unavailable"),
        }
    }
    // The order of the area sum can decide a tied orientation vote.
    // Visit edges in corner order and mark neighbors when enqueued.
    for row in &mut links {
        row.sort_unstable();
    }
    let mut stack = vec![];
    let mut flip = vec![None; faces.len()];
    let mut vote = 0.;
    for seed in 0..faces.len() {
        if flip[seed].is_some() {
            continue;
        }
        if seed != 0 && !texture {
            if !cuts.is_empty() {
                return orient(texture, &[], faces, verts, stats);
            }
            return Err("multiple shell repair unavailable");
        }
        flip[seed] = Some(false);
        stack.push(seed);
        while let Some(i) = stack.pop() {
            let want = flip[i].unwrap();
            let (n, _) = plane(faces[i], verts);
            let area = n.iter().map(|x| x * x).sum::<f64>().sqrt();
            vote += if want { -area } else { area };
            for &(_, j, same) in &links[i] {
                let next = want ^ same;
                match flip[j] {
                    Some(old) if old != next => return Err("conflicting shell orientation"),
                    Some(_) => (),
                    None => {
                        flip[j] = Some(next);
                        stack.push(j);
                    }
                }
            }
        }
    }
    border.sort_unstable();
    for (i, f) in faces.iter_mut().enumerate() {
        if flip[i] != Some(!texture && vote < 0.) {
            if texture {
                f.reverse();
            } else {
                f.swap(1, 2);
            }
            stats.reversed_shells = 1;
        }
    }
    for (id, k) in &mut border {
        if flip[*id] != Some(!texture && vote < 0.) {
            *k = if texture { [1, 0, 2][*k] } else { 2 - *k };
        }
    }
    Ok(border.into_iter().map(|(i, k)| (faces[i][k], faces[i][(k + 1) % 3])).collect())
}

/// TextureToColor/Repair.hpp accepts open surfaces. Keep the first
/// face's orientation and reverse each conflicting polygon in full.
pub fn orient_texture_mesh(mesh: &Mesh) -> Option<Mesh> {
    let mut faces = mesh.indices().to_vec();
    let points = mesh.vertices();
    if faces.is_empty() {
        return None;
    }
    let border = orient(true, &[], &mut faces, points, &mut RepairStats::default()).ok()?;
    if border.len() <= 5000 {
        let cycles = hole::cycles(&border).ok()?;
        if cycles.iter().all(|cycle| cycle.len() <= 500) {
            for cycle in cycles {
                if cycle.len() == 3 {
                    let (a, b) = cycle[0];
                    faces.push([cycle[1].1, b, a]);
                } else if let Ok(patch) = hole::fill(&cycle, &faces, points) {
                    faces.extend(patch);
                }
            }
        }
    }
    Mesh::new(points.to_vec(), faces).ok()
}

fn plane<T: Copy + Into<f64>>(f: Face, verts: &[[T; 3]]) -> ([f64; 3], [f64; 3]) {
    let [a, b, c] = f.map(|i| verts[i].map(Into::into));
    let n = std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        (b[j] - a[j]) * (c[k] - a[k]) - (b[k] - a[k]) * (c[j] - a[j])
    });
    (n, a)
}

// close_cracks: a collinear three-edge boundary is a T-junction.
// Split the long edge at the existing vertex and stitch both halves.
fn stitch(border: &[(usize, usize)], faces: &mut Vec<Face>, points: &[[f32; 3]]) -> bool {
    let ids = [border[0].0, border[1].0, border[2].0];
    if plane(ids, points).0 != [0.; 3] {
        return false;
    }
    let Some(k) = (0..3).find(|&k| {
        let [p, q, r] = [ids[k], ids[(k + 1) % 3], ids[(k + 2) % 3]].map(|i| points[i]);
        p != q && q != r && (0..3).all(|j| (p[j].min(r[j])..=p[j].max(r[j])).contains(&q[j]))
    }) else {
        return false;
    };
    let (a, m, b) = (ids[k], ids[(k + 1) % 3], ids[(k + 2) % 3]);
    let adjacent = |u, v| {
        faces
            .iter()
            .enumerate()
            .find_map(|(i, f)| (0..3).find(|&j| f[j] == u && f[(j + 1) % 3] == v).map(|j| (i, f[(j + 2) % 3])))
    };
    let (Some((i, x)), Some((j, y)), Some((long, c))) = (adjacent(a, m), adjacent(m, b), adjacent(b, a)) else {
        return false;
    };
    if c == m || x == b || y == a || faces.iter().any(|f| f.contains(&m) && f.contains(&c)) {
        return false;
    }
    // zip_boundary_cycle starts at the successor of the first border
    // halfedge. The replaced pair becomes the face's new halfedge.
    if k == 0 {
        faces[i] = [m, x, a];
        faces[j] = [b, y, m];
        faces[long] = [c, b, m];
        faces.push([m, a, c]);
    } else {
        faces[long] = [m, c, b];
        faces.push([a, c, m]);
    }
    true
}

type EdgeOrder = HashMap<(usize, usize), usize>;

fn close_part(
    faces: &mut Vec<Face>,
    points: &[[f32; 3]],
    stats: &mut RepairStats,
    order: Option<&EdgeOrder>,
    cuts: &[(usize, usize)],
) -> Result<(), &'static str> {
    let mut border = orient(false, cuts, faces, points, stats)?;
    if let Some(order) = order {
        // Splitting an edge leaves the other halfedge handles in place.
        border.sort_by_key(|&(a, b)| order.get(&(a.min(b), a.max(b))).copied().unwrap_or(usize::MAX));
    }
    for boundary in hole::cycles(&border)? {
        if boundary.len() == 3 && stitch(&boundary, faces, points) {
            stats.modified = true;
            continue;
        }
        if boundary.len() == 3 {
            let (a, b) = boundary[0];
            faces.push([boundary[1].1, b, a]);
        } else {
            faces.extend(hole::fill(&boundary, faces, points)?);
        }
        stats.filled_holes += 1;
    }
    Ok(())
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
    close_part(&mut faces, &points, &mut stats, None, &[])?;
    let dirty = stats.modified
        || merged != 0
        || stats.removed_triangles > 0
        || stats.reversed_shells > 0
        || stats.filled_holes > 0;
    if !dirty {
        points = mesh.vertices().to_vec();
        faces = mesh.indices().to_vec();
    }
    if dirty && !progress(60, 100) {
        return Err("repair cancelled");
    }
    let reverse = shell::inward(&mut faces, &mut stats, &mut points, shell::tolerance(mesh), &[], |_, _| {
        progress(if dirty { 60 } else { 10 }, 100)
    })?
    .ok_or("The mesh does not enclose any volume.")?;
    if !progress(90, 100) || !progress(95, 100) {
        return Err("repair cancelled");
    }
    stats.modified = dirty || stats.fixed_intersections > 0 || reverse;
    if !stats.modified {
        return Ok((mesh.clone(), stats));
    }
    if reverse {
        stats.reversed_shells += 1;
    }
    if stats.fixed_intersections > 0 {
        // collect_garbage moves the last live vertex into the first gap.
        let mut used = vec![false; points.len()];
        for &i in faces.iter().flatten() {
            used[i] = true;
        }
        let mut mapping: Vec<_> = (0..points.len()).collect();
        let mut end = points.len();
        for i in 0..points.len() {
            if used[i] {
                continue;
            }
            while end > i && !used[end - 1] {
                end -= 1;
            }
            if i >= end {
                break;
            }
            end -= 1;
            points[i] = points[end];
            mapping[end] = i;
        }
        points.truncate(end);
        for i in faces.iter_mut().flatten() {
            *i = mapping[*i];
        }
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

#[test]
fn two_holes_touching_at_one_vertex_use_separate_patches() {
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    let mut faces = cube.indices().to_vec();
    faces.remove(8);
    faces.remove(1);
    let mesh = Mesh::new(cube.vertices().to_vec(), faces).unwrap();
    let (fixed, stats) = repair_mesh(&mesh, |_, _| true).unwrap();
    assert_eq!(stats.filled_holes, 2);
    assert_eq!(fixed.triangle(10), [[0., 0., 0.], [0., 20., 0.], [20., 20., 0.]]);
    assert_eq!(fixed.triangle(11), [[0., 20., 20.], [0., 0., 0.], [0., 0., 20.]]);
}

#[test]
fn flat_shell_threshold_uses_the_whole_model_diagonal() {
    let mut cube = orca_mesh::its_make_cube(20., 20., 20.);
    let thin = Mesh::new(
        vec![[30., 0., 0.], [30., 1., 0.], [31., 0., 0.], [30., 0., 0.0005]],
        vec![[0, 1, 2], [0, 2, 3], [1, 3, 2], [3, 1, 0]],
    )
    .unwrap();
    cube.merge(&thin);
    let (fixed, stats) = repair_mesh(&cube, |_, _| true).unwrap();
    assert_eq!(stats.removed_shells, 1);
    assert_eq!(fixed.indices().len(), 12);
}

#[test]
fn two_sided_regions_keep_the_first_copy_unless_a_face_survives() {
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    let mut faces = cube.indices().to_vec();
    faces.extend(cube.indices().iter().map(|&[a, b, c]| [a, c, b]));
    let mut mesh = Mesh::new(cube.vertices().to_vec(), faces).unwrap();
    assert_eq!(clean(&mesh), cube.indices());
    let other =
        Mesh::new(cube.vertices().iter().map(|&[x, y, z]| [x + 40., y, z]).collect(), cube.indices().to_vec()).unwrap();
    mesh.merge(&other);
    let (fixed, stats) = repair_mesh(&mesh, |_, _| true).unwrap();
    assert_eq!(fixed.indices().len(), 24);
    assert_eq!(stats.removed_triangles, 12);

    // Adjacent cancelled groups all belong to the surviving triangle's region.
    let patch =
        Mesh::new(cube.vertices().to_vec(), vec![[0, 1, 2], [2, 1, 0], [2, 3, 4], [4, 3, 2], [4, 5, 6]]).unwrap();
    assert_eq!(clean(&patch), [[4, 5, 6]]);
}

#[test]
fn stitch_a_split_edge_without_adding_a_flat_cap() {
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    let mut points = cube.vertices().to_vec();
    points.push([20., 10., 0.]);
    let mut faces = cube.indices().to_vec();
    faces[0] = [0, 8, 2];
    faces.push([8, 1, 2]);
    let mesh = Mesh::new(points, faces).unwrap();
    let (fixed, stats) = repair_mesh(&mesh, |_, _| true).unwrap();
    assert!(stats.modified);
    assert_eq!(stats.filled_holes, 0);
    assert_eq!(fixed.indices().len(), 14);
    assert_eq!(fixed.triangle(5), [[20., 10., 0.], [20., 0., 20.], [20., 0., 0.]]);
    assert_eq!(fixed.triangle(13), [[20., 0., 20.], [20., 10., 0.], [20., 20., 0.]]);
}
