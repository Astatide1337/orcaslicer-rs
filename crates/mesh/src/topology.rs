//! TriangleMesh.cpp and MeshSplitImpl.hpp
use crate::{IndexedTriangleSet, Neighbors};
impl IndexedTriangleSet {
    fn remap(&mut self, map: &[usize]) {
        for i in self.indices.iter_mut().flatten() {
            *i = map[*i]
        }
    }
    pub fn merge_vertices(&mut self) -> usize {
        let n = self.vertices.len();
        let mut ids: Vec<_> = (0..n).collect();
        ids.sort_unstable_by(|&a, &b| self.vertices[a].partial_cmp(&self.vertices[b]).unwrap().then(a.cmp(&b)));
        let mut map = vec![0; n];
        for group in ids.chunk_by(|&i, &j| self.vertices[i] == self.vertices[j]) {
            for &i in group {
                map[i] = group[0]
            }
        }
        let mut k = 0;
        for i in 0..n {
            if map[i] == i {
                self.vertices[k] = self.vertices[i];
                map[i] = k;
                k += 1
            } else {
                map[i] = map[map[i]]
            }
        }
        self.vertices.truncate(k);
        self.remap(&map);
        n - k
    }
    pub fn remove_degenerate_faces(&mut self) -> usize {
        let n = self.indices.len();
        let mut k = 0;
        for i in 0..n {
            let [a, b, c] = self.indices[i];
            if a != b && b != c && a != c {
                self.indices[k] = self.indices[i];
                self.properties[k] = self.properties[i];
                k += 1
            }
        }
        self.indices.truncate(k);
        self.properties.truncate(k);
        n - k
    }
    pub fn compactify_vertices(&mut self) -> usize {
        let n = self.vertices.len();
        let mut map = vec![0; n];
        for &i in self.indices.iter().flatten() {
            map[i] = 1
        }
        let mut k = 0;
        for (i, j) in map.iter_mut().enumerate() {
            if *j != 0 {
                self.vertices[k] = self.vertices[i];
                *j = k;
                k += 1
            }
        }
        self.vertices.truncate(k);
        self.remap(&map);
        n - k
    }
    /// Use the sequential reference order. Adjacent workers can write the same
    /// slots on non-manifold meshes in the upstream parallel implementation.
    pub fn face_neighbors(&self) -> Vec<Neighbors> {
        let mut incident = vec![vec![]; self.vertices.len()];
        for (i, f) in self.indices.iter().enumerate() {
            for &j in f {
                incident[j].push(i)
            }
        }
        let mut neighbors = vec![[None; 3]; self.indices.len()];
        for (i, f) in self.indices.iter().enumerate() {
            for e in 0..3 {
                if neighbors[i][e].is_some() {
                    continue;
                }
                let (a, b) = (f[e], f[(e + 1) % 3]);
                for &j in &incident[a] {
                    if j <= i {
                        continue;
                    }
                    let g = self.indices[j];
                    let Some(k) = g.iter().position(|&v| v == b) else {
                        continue;
                    };
                    if g[(k + 1) % 3] == a && neighbors[j][k].is_none() {
                        neighbors[i][e] = Some(j);
                        neighbors[j][k] = Some(i);
                        break;
                    }
                }
            }
        }
        neighbors
    }
    pub(crate) fn patches(&self, neighbors: &[Neighbors]) -> Vec<Vec<usize>> {
        let mut seen = vec![false; self.indices.len()];
        let mut parts = vec![];
        for seed in 0..seen.len() {
            if seen[seed] {
                continue;
            }
            seen[seed] = true;
            let mut stack = vec![seed];
            let mut part = vec![seed];
            while let Some(i) = stack.pop() {
                for &j in neighbors[i].iter().flatten() {
                    if !seen[j] {
                        seen[j] = true;
                        part.push(j);
                        stack.push(j)
                    }
                }
            }
            parts.push(part)
        }
        parts
    }
    /// Whether [`Self::split`] gives more than one part.
    pub fn is_splittable(&self) -> bool {
        self.patches(&self.face_neighbors()).len() > 1
    }
    pub fn split(&self) -> Vec<Self> {
        let mut map = vec![(usize::MAX, 0); self.vertices.len()];
        self.patches(&self.face_neighbors())
            .into_iter()
            .enumerate()
            .map(|(id, part)| {
                let mut out = Self::default();
                for i in part {
                    let f = self.indices[i].map(|j| {
                        if map[j].0 != id {
                            map[j] = (id, out.vertices.len());
                            out.vertices.push(self.vertices[j])
                        }
                        map[j].1
                    });
                    out.indices.push(f);
                    out.properties.push(self.properties[i]);
                }
                out
            })
            .collect()
    }
}
