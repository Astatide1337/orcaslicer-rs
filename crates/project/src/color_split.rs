//! TextureToColor.cpp adaptive_split_by_vertex_clusters.
use orca_mesh::IndexedTriangleSet;
use std::collections::HashMap;

pub fn split(mesh: &IndexedTriangleSet, labels: &[usize]) -> Option<(IndexedTriangleSet, Vec<usize>)> {
    if labels.len() != mesh.vertices().len() || mesh.indices().len() >= 10_000 {
        return None;
    }
    let mut vertices = mesh.vertices().to_vec();
    let mut faces = vec![];
    let mut ids = vec![];
    let mut midpoints = HashMap::new();
    let mut emit = |f, c| {
        faces.push(f);
        ids.push(c);
    };
    for &v in mesh.indices() {
        let c = v.map(|i| labels[i]);
        if c[0] == c[1] && c[1] == c[2] {
            emit(v, c[0]);
            continue;
        }
        let mut midpoint = |a: usize, b: usize| {
            *midpoints.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let id = vertices.len();
                vertices.push([0, 1, 2].map(|i| (vertices[a][i] + vertices[b][i]) * 0.5));
                id
            })
        };
        if let Some(i) = (0..3).find(|i| c[(i + 1) % 3] == c[(i + 2) % 3]) {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            let p = midpoint(v[i], v[j]);
            let q = midpoint(v[k], v[i]);
            emit([v[i], p, q], c[i]);
            emit([p, v[j], q], c[j]);
            emit([v[j], v[k], q], c[j]);
        } else {
            let [a, b, d] = [0, 1, 2].map(|i| midpoint(v[i], v[(i + 1) % 3]));
            emit([v[0], a, d], c[0]);
            emit([a, v[1], b], c[1]);
            emit([b, v[2], d], c[2]);
            let lengths = [0, 1, 2].map(|i| {
                let [x, y, z] = [0, 1, 2].map(|j| vertices[v[(i + 2) % 3]][j] - vertices[v[(i + 1) % 3]][j]);
                x * x + (y * y + z * z)
            });
            let widest = (1..3).fold(0, |a, b| if lengths[b] > lengths[a] { b } else { a });
            let (u, w, t, l, r) = match widest {
                0 => (b, d, a, 1, 2),
                1 => (d, a, b, 0, 2),
                _ => (a, b, d, 1, 0),
            };
            let m = vertices.len();
            vertices.push([0, 1, 2].map(|i| (vertices[w][i] + vertices[t][i]) * 0.5));
            emit([u, w, m], c[l]);
            emit([m, t, u], c[r]);
        }
    }
    Some((IndexedTriangleSet::new(vertices, faces).ok()?, ids))
}
