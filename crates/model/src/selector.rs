//! Model.cpp FacetsAnnotation and TriangleSelector.cpp split-tree traversal.
use orca_geometry::Vec3f;
use orca_mesh::{Face, IndexedTriangleSet};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default)]
pub struct FacetsAnnotation {
    trees: BTreeMap<usize, Vec<u8>>,
    used: u64,
}
#[derive(Clone, Copy)]
enum Node {
    Split { count: usize, side: usize },
    Leaf(u8),
}
fn read(data: &mut &[u8]) -> Option<Node> {
    let (&code, tail) = data.split_first()?;
    *data = tail;
    let count = (code & 3) as usize;
    let side = code >> 2;
    if count != 0 {
        return (count == 3 || side < 3)
            .then_some(Node::Split { count, side: if count == 3 { 0 } else { side as usize } });
    }
    if side < 3 {
        return Some(Node::Leaf(side));
    }
    let (&n, tail) = data.split_first()?;
    *data = tail;
    if n < 15 {
        return Some(Node::Leaf(3 + n));
    }
    let (&n, tail) = data.split_first()?;
    *data = tail;
    Some(Node::Leaf(18 + n))
}
impl FacetsAnnotation {
    pub fn is_empty(&self) -> bool {
        self.trees.is_empty()
    }
    pub fn uses_state(&self, state: u8) -> bool {
        state < 64 && self.used & (1 << state) != 0
    }
    pub fn get_triangle_as_string(&self, face: usize) -> String {
        self.trees.get(&face).map_or_else(String::new, |codes| {
            codes.iter().rev().map(|&n| b"0123456789ABCDEF"[n as usize] as char).collect()
        })
    }
    /// Invalid trees leave both the bitstream and the used-state mask untouched.
    pub fn set_triangle_from_string(&mut self, face: usize, text: &str) -> bool {
        if text.is_empty() || self.trees.last_key_value().is_some_and(|(&last, _)| last >= face) {
            return false;
        }
        let codes: Vec<_> = text
            .bytes()
            .rev()
            .map(|b| match b {
                b'0'..=b'9' => b - b'0',
                b'A'..=b'F' => b - b'A' + 10,
                _ => 0,
            })
            .collect();
        let mut data = &codes[..];
        let mut states = 0;
        while !data.is_empty() {
            let mut pending = 1;
            while pending > 0 {
                match read(&mut data) {
                    Some(Node::Split { count, .. }) => pending += count,
                    Some(Node::Leaf(s)) => {
                        states |= 1u64 << s;
                        pending -= 1;
                    }
                    None => return false,
                }
            }
        }
        self.used |= states;
        self.trees.insert(face, codes);
        true
    }
    pub fn get_facets(&self, mesh: &IndexedTriangleSet, state: u8) -> IndexedTriangleSet {
        TriangleSelector::new(mesh, self).get_facets(state)
    }
}

#[derive(Clone, Debug)]
struct Triangle {
    face: Face,
    state: Option<u8>,
    children: std::ops::Range<usize>,
}
#[derive(Clone, Debug)]
pub struct TriangleSelector {
    vertices: Vec<Vec3f>,
    triangles: Vec<Triangle>,
    edges: HashMap<(usize, usize), usize>,
    original: usize,
}
impl TriangleSelector {
    pub fn new(mesh: &IndexedTriangleSet, paint: &FacetsAnnotation) -> Self {
        let mut vertices = mesh.vertices().to_vec();
        let mut triangles: Vec<_> =
            mesh.indices().iter().map(|&face| Triangle { face, state: Some(0), children: 0..0 }).collect();
        let mut edges = HashMap::new();
        let mut midpoint = |i: usize, j: usize| {
            *edges.entry((i.min(j), i.max(j))).or_insert_with(|| {
                let p = std::array::from_fn(|k| 0.5 * (vertices[i][k] + vertices[j][k]));
                vertices.push(p);
                vertices.len() - 1
            })
        };
        let mut stack = vec![];
        for (&face, codes) in &paint.trees {
            if face >= mesh.indices().len() {
                continue;
            }
            let mut data = &codes[..];
            stack.push(face);
            while let Some(index) = stack.pop() {
                match read(&mut data).expect("validated split tree") {
                    Node::Leaf(state) => triangles[index].state = Some(if state <= 32 { state } else { 0 }),
                    Node::Split { count, side } => {
                        let begin = triangles.len();
                        let tr = &mut triangles[index];
                        tr.children = begin..begin + count + 1;
                        tr.state = None;
                        let mut p = tr.face;
                        p.rotate_left(side);
                        let [a, b, c] = p;
                        // Allocate in ascending order, then visit the last child first.
                        let mut push = |face| {
                            stack.push(triangles.len());
                            triangles.push(Triangle { face, state: Some(0), children: 0..0 });
                        };
                        match count {
                            1 => {
                                let m = midpoint(b, c);
                                push([a, b, m]);
                                push([m, c, a]);
                            }
                            2 => {
                                let x = midpoint(a, b);
                                let y = midpoint(a, c);
                                push([a, x, y]);
                                push([x, b, y]);
                                push([b, c, y]);
                            }
                            _ => {
                                let x = midpoint(a, b);
                                let y = midpoint(b, c);
                                let z = midpoint(c, a);
                                push([a, x, z]);
                                push([x, b, y]);
                                push([y, c, z]);
                                push([x, y, z]);
                            }
                        }
                    }
                }
            }
        }
        Self { vertices, triangles, edges, original: mesh.indices().len() }
    }
    pub fn has_facets(&self, state: u8) -> bool {
        self.triangles.iter().any(|t| t.state == Some(state))
    }
    pub fn num_facets(&self, state: u8) -> usize {
        self.triangles.iter().filter(|t| t.state == Some(state)).count()
    }
    pub fn get_facets(&self, state: u8) -> IndexedTriangleSet {
        let mut vertices = vec![];
        let mut map = vec![None; self.vertices.len()];
        let faces = self
            .triangles
            .iter()
            .filter(|t| t.state == Some(state))
            .map(|t| {
                t.face.map(|i| {
                    *map[i].get_or_insert_with(|| {
                        vertices.push(self.vertices[i]);
                        vertices.len() - 1
                    })
                })
            })
            .collect();
        IndexedTriangleSet::new(vertices, faces).expect("selected mesh indices")
    }

    pub fn facets_per_type(&self) -> Vec<IndexedTriangleSet> {
        (0..=32).map(|state| self.get_facets(state)).collect()
    }

    /// Strict selection retains the entire referenced vertex table and splits
    /// the selected side of every T-junction. Return the source face per triangle.
    pub fn get_facets_strict(&self, state: u8) -> (IndexedTriangleSet, Vec<usize>) {
        let mut used = vec![false; self.vertices.len()];
        for tr in &self.triangles {
            for i in tr.face {
                used[i] = true;
            }
        }
        let mut vertices = vec![];
        let mut map = vec![0; used.len()];
        for (i, active) in used.into_iter().enumerate() {
            if active {
                map[i] = vertices.len();
                vertices.push(self.vertices[i]);
            }
        }
        let mut faces = vec![];
        let mut sources = vec![];
        let mut stack = vec![];
        for root in 0..self.original {
            stack.push(root);
            while let Some(index) = stack.pop() {
                let tr = &self.triangles[index];
                if tr.state == Some(state) {
                    self.split_joints(tr.face, &mut faces);
                } else {
                    stack.extend(tr.children.clone().rev());
                }
            }
            sources.resize(faces.len(), root);
        }
        for face in &mut faces {
            *face = face.map(|i| map[i]);
        }
        (IndexedTriangleSet::new(vertices, faces).expect("strict mesh indices"), sources)
    }
    fn split_joints(&self, p: Face, out: &mut Vec<Face>) {
        let mut work = vec![p];
        while let Some(mut p) = work.pop() {
            let mut mid: [Option<usize>; 3] = std::array::from_fn(|i| {
                let (a, b) = (p[i], p[(i + 1) % 3]);
                self.edges.get(&(a.min(b), a.max(b))).copied()
            });
            let count = mid.iter().flatten().count();
            if count == 0 {
                out.push(p);
                continue;
            }
            if count < 3 {
                let side = (mid.iter().position(|m| m.is_some() == (count == 1)).unwrap() + 2) % 3;
                p.rotate_left(side);
                mid.rotate_left(side);
            }
            let [a, b, c] = p;
            match mid {
                [None, Some(m), None] => work.extend([[m, c, a], [a, b, m]]),
                [Some(x), None, Some(y)] => work.extend([[b, c, y], [x, b, y], [a, x, y]]),
                [Some(x), Some(y), Some(z)] => work.extend([[x, y, z], [y, c, z], [x, b, y], [a, x, z]]),
                _ => unreachable!(),
            }
        }
    }
}
