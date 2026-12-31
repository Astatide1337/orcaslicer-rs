//! TriangleMeshDeal.cpp: one step of libigl's Loop subdivision (igl/loop.cpp, adjacency_list.cpp and
//! triangle_triangle_adjacency.cpp), in single precision and in the order of the original.
use orca_geometry::Vec3f;
use orca_mesh::IndexedTriangleSet as Mesh;
use orca_model::{ModelVolume, TriangleSelector};

/// Neighbours of each vertex, in the order in which they go round it.
fn adjacency(vertices: usize, faces: &[[usize; 3]]) -> Vec<Vec<usize>> {
    let mut all = vec![vec![]; vertices];
    // The corners that follow each vertex in its triangles.
    let mut fans: Vec<Vec<[usize; 2]>> = vec![vec![]; vertices];
    for f in faces {
        for j in 0..3 {
            let (s, d) = (f[j], f[(j + 1) % 3]);
            all[s].push(d);
            all[d].push(s);
            fans[s].push([d, f[(j + 2) % 3]]);
        }
    }
    for (around, fan) in all.iter_mut().zip(&fans) {
        around.sort_unstable();
        around.dedup();
        if around.is_empty() || fan.is_empty() {
            continue;
        }
        let previous: Vec<_> = fan.iter().map(|&[a, _]| fan.iter().rposition(|e| e[1] == a)).collect();
        let next: Vec<_> = fan.iter().map(|&[_, b]| fan.iter().rposition(|e| e[0] == b)).collect();
        let mut c = 0;
        for _ in 0..=fan.len() {
            c = previous[c].unwrap_or(c);
        }
        let border = previous[c].is_none();
        for j in 0..fan.len().min(around.len()) {
            around[j] = fan[c][0];
            c = next[c].unwrap_or(c);
        }
        if border {
            *around.last_mut().expect("checked above") = fan[c][1];
        }
    }
    all
}

/// The face on the other side of each edge, and which of its edges that is.
fn neighbors(vertices: usize, faces: &[[usize; 3]]) -> Vec<[Option<(usize, usize)>; 3]> {
    let mut at = vec![vec![]; vertices];
    for (f, face) in faces.iter().enumerate() {
        for &v in face {
            at[v].push(f);
        }
    }
    (faces.iter().enumerate())
        .map(|(f, face)| {
            std::array::from_fn(|k| {
                let (from, to) = (face[k], face[(k + 1) % 3]);
                let other = at[from].iter().copied().find(|&g| g != f && faces[g].contains(&to))?;
                let edge = (0..3).find(|&e| faces[other][e] == to && faces[other][(e + 1) % 3] == from)?;
                Some((other, edge))
            })
        })
        .collect()
}

/// Splits every triangle in four and smooths the vertices.
pub fn loop_subdivide(mesh: &Mesh) -> Mesh {
    let old = mesh.vertices();
    let faces = mesh.indices();
    let n = old.len();
    let around = adjacency(n, faces);
    let across = neighbors(n, faces);
    let mut edge = vec![[usize::MAX; 3]; faces.len()];
    // The second face of an edge, which leaves the new vertex to the first one.
    let mut doubled = vec![[false; 3]; faces.len()];
    let mut border = vec![false; n];
    let mut count = 0;
    for (i, face) in faces.iter().enumerate() {
        for j in 0..3 {
            if edge[i][j] != usize::MAX {
                continue;
            }
            (edge[i][j], doubled[i][j]) = (count, false);
            if let Some((other, k)) = across[i][j] {
                (edge[other][k], doubled[other][k]) = (count, true);
            } else {
                border[face[j]] = true;
                border[face[(j + 1) % 3]] = true;
            }
            count += 1;
        }
    }
    // The rows of the sparse matrix: (source vertex, weight). Eigen adds them up by source.
    let mut rows: Vec<Vec<(usize, f32)>> = vec![vec![]; n + count];
    for (i, row) in rows.iter_mut().take(n).enumerate() {
        let list = &around[i];
        if border[i] {
            row.extend([(list[0], 0.125), (list[list.len() - 1], 0.125), (i, 0.75)]);
        } else {
            let dn = list.len() as f32;
            let beta = if list.len() == 3 { 3. / 16. } else { (3. / 8. / f64::from(dn)) as f32 };
            row.extend(list.iter().map(|&v| (v, beta)));
            row.push((i, (1. - f64::from(dn * beta)) as f32));
        }
    }
    for (i, face) in faces.iter().enumerate() {
        for j in 0..3 {
            if doubled[i][j] {
                continue;
            }
            let row = &mut rows[n + edge[i][j]];
            let [a, b, c] = [face[j], face[(j + 1) % 3], face[(j + 2) % 3]];
            match across[i][j] {
                None => row.extend([(a, 0.5), (b, 0.5)]),
                Some((other, k)) => {
                    row.extend([(a, 0.375), (b, 0.375), (c, 0.125), (faces[other][(k + 2) % 3], 0.125)]);
                }
            }
        }
    }
    let vertices = rows
        .into_iter()
        .map(|mut row| {
            row.sort_by_key(|&(v, _)| v);
            let mut sum = Vec3f::default();
            for same in row.chunk_by(|a, b| a.0 == b.0) {
                let weight: f32 = same.iter().map(|e| e.1).fold(0., |a, b| a + b);
                let p = old[same[0].0];
                sum = std::array::from_fn(|c| sum[c] + weight * p[c]);
            }
            sum
        })
        .collect();
    let indices = (faces.iter().zip(&edge))
        .flat_map(|(f, e)| {
            let [a, b, c] = e.map(|e| n + e);
            [[f[0], a, c], [f[1], b, a], [a, b, c], [b, f[2], c]]
        })
        .collect();
    Mesh::new(vertices, indices).expect("new indices are within the new vertices")
}

/// ObjectList::smooth_mesh for one volume. Painting is carried over when it is to be kept.
pub fn smooth_volume(volume: &mut ModelVolume, keep_paint: bool) {
    let mesh = std::sync::Arc::new(loop_subdivide(&volume.mesh));
    let old = std::mem::replace(&mut volume.mesh, mesh);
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
            TriangleSelector::remap_painting(&old, paint, &volume.mesh, Default::default(), None)
        } else {
            Default::default()
        };
    }
    volume.texture_displacement_facets = Default::default();
}
