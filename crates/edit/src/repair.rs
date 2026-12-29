//! MeshRepair.cpp. A single convex shell needs no intersection remeshing.
//! Reject shapes outside this path before replacing the original mesh.
use orca_mesh::{Face, IndexedTriangleSet as Mesh};
use std::collections::HashMap;

#[derive(Debug, Default, Clone, Copy)]
pub struct RepairStats {
    pub modified: bool,
    pub removed_triangles: usize,
    pub reversed_shells: usize,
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

pub fn repair_mesh(
    mesh: &Mesh,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<(Mesh, RepairStats), &'static str> {
    let mut stats = RepairStats::default();
    if mesh.indices().is_empty() {
        return Ok((mesh.clone(), stats));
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
        if border.len() != 3 {
            return Err("only triangular holes can be repaired");
        }
        let (a, b) = border[0];
        let c = border.iter().find(|e| e.1 == a).ok_or("broken boundary")?.0;
        if !border.contains(&(b, c)) {
            return Err("broken boundary");
        }
        faces.push([c, b, a]);
        stats.filled_holes = 1;
    }
    if !dirty {
        points = mesh.vertices().to_vec();
        faces = mesh.indices().to_vec();
    }
    let mut inward = None;
    for (i, &f) in faces.iter().enumerate() {
        if i % 64 == 0 && !progress(i, faces.len()) {
            return Err("repair cancelled");
        }
        let (n, a) = plane(f, &points);
        let mut sign = None;
        for &p in &points {
            let d = (0..3).map(|k| n[k] * (p[k] as f64 - a[k])).sum::<f64>();
            if d == 0. {
                continue;
            }
            if sign.is_some_and(|s| s != (d > 0.)) {
                return Err("non-convex shell repair unavailable");
            }
            sign = Some(d > 0.);
        }
        let side = sign.ok_or("The mesh does not enclose any volume.")?;
        if inward.is_some_and(|v| v != side) {
            return Err("inconsistent shell winding");
        }
        inward = Some(side);
    }
    if !progress(faces.len(), faces.len()) {
        return Err("repair cancelled");
    }
    let reverse = inward == Some(true);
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
