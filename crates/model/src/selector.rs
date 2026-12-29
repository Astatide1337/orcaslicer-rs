//! Model.cpp FacetsAnnotation and TriangleSelector.cpp split-tree traversal.
mod brush;
mod remap;
pub use brush::*;
use orca_geometry::Vec3f;
use orca_mesh::{Face, IndexedTriangleSet};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FacetsAnnotation {
    trees: BTreeMap<usize, Vec<u8>>,
    // The split stream determines midpoint IDs, including for non-numeric import order.
    order: Vec<usize>,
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
        if text.is_empty() || self.trees.contains_key(&face) {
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
        self.order.push(face);
        self.trees.insert(face, codes);
        true
    }
    pub fn get_facets(&self, mesh: &IndexedTriangleSet, state: u8) -> IndexedTriangleSet {
        TriangleSelector::new(mesh, self).get_facets(state)
    }
}

#[derive(Clone, Debug)]
struct Triangle {
    side: u8,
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
        let vertices = mesh.vertices().to_vec();
        let triangles: Vec<_> =
            mesh.indices().iter().map(|&face| Triangle { face, side: 0, state: Some(0), children: 0..0 }).collect();
        let edges = HashMap::new();
        let mut out = Self { vertices, triangles, edges, original: mesh.indices().len() };
        let mut stack = vec![];
        for &face in &paint.order {
            let codes = &paint.trees[&face];
            if face >= mesh.indices().len() {
                continue;
            }
            let mut data = &codes[..];
            stack.push(face);
            while let Some(index) = stack.pop() {
                match read(&mut data).expect("validated split tree") {
                    Node::Leaf(state) => out.triangles[index].state = Some(if state <= 32 { state } else { 0 }),
                    Node::Split { count, side } => {
                        out.divide(index, count, side);
                        stack.extend(out.triangles[index].children.clone());
                    }
                }
            }
        }
        out
    }
    fn divide(&mut self, index: usize, count: usize, side: usize) {
        let Self { vertices, edges, triangles, .. } = self;
        let old = triangles[index].state.unwrap();
        let mut midpoint = |i: usize, j: usize| {
            *edges.entry((i.min(j), i.max(j))).or_insert_with(|| {
                let p = std::array::from_fn(|k| 0.5 * (vertices[i][k] + vertices[j][k]));
                vertices.push(p);
                vertices.len() - 1
            })
        };
        let begin = triangles.len();
        let tr = &mut triangles[index];
        tr.children = begin..begin + count + 1;
        tr.state = None;
        tr.side = side as u8;
        let mut p = tr.face;
        p.rotate_left(side);
        let [a, b, c] = p;
        // Allocate in ascending order, then visit the last child first.
        let mut push = |face| {
            triangles.push(Triangle { face, side: 0, state: Some(old), children: 0..0 });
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

impl TriangleSelector {
    /// Like set_facet on each nonzero entry, collapse any splits under
    /// those roots. Unpainted faces retain their complete subdivision trees.
    pub fn overlay_filaments(mut self, colors: &[u8]) -> Option<FacetsAnnotation> {
        if colors.len() != self.original || colors.iter().any(|&c| c > 32) {
            return None;
        }
        for (tr, &color) in self.triangles.iter_mut().zip(colors) {
            if color != 0 {
                tr.state = Some(color);
                tr.children = 0..0;
            }
        }
        Some(self.serialize())
    }

    pub fn serialize(&self) -> FacetsAnnotation {
        let mut out = FacetsAnnotation::default();
        let mut stack = Vec::new();
        for i in 0..self.original {
            if self.triangles[i].state == Some(0) {
                continue;
            }
            let mut codes = Vec::new();
            stack.push(i);
            while let Some(index) = stack.pop() {
                let tr = &self.triangles[index];
                if let Some(n) = tr.state {
                    out.used |= 1u64 << n;
                    match n {
                        0..=2 => codes.push(n * 4),
                        3..=17 => codes.extend([12, n - 3]),
                        _ => codes.extend([12, 15, n - 18]),
                    }
                } else {
                    codes.push((tr.children.len() - 1) as u8 + 4 * tr.side);
                    // Last child first, for compatibility with the 2.3.1 format.
                    stack.extend(tr.children.clone());
                }
            }
            out.order.push(i);
            out.trees.insert(i, codes);
        }
        out
    }

    fn map_states(&mut self, map: impl Fn(u8) -> u8) {
        for tr in &mut self.triangles {
            if let Some(s) = &mut tr.state {
                *s = map(*s);
            }
        }
    }
    pub fn shift_states_above(&mut self, threshold: u8, delta: i32) {
        self.map_states(|s| {
            if s == 0 || s < threshold {
                return s;
            }
            let n = i64::from(s) + i64::from(delta);
            if n < 0 {
                return s;
            }
            assert!(n <= 32);
            n as u8
        });
    }
    pub fn remap_triangle_state(&mut self, map: &[u8; 33]) {
        assert!(map.iter().all(|&x| x <= 32));
        self.map_states(|s| map[s as usize]);
    }
}
impl FacetsAnnotation {
    pub fn shift_states_above(&mut self, mesh: &IndexedTriangleSet, threshold: u8, delta: i32) {
        let mut sel = TriangleSelector::new(mesh, self);
        sel.shift_states_above(threshold, delta);
        *self = sel.serialize();
    }
    pub fn remap_states(&mut self, mesh: &IndexedTriangleSet, map: &[u8; 33]) {
        if !self.is_empty() {
            let mut sel = TriangleSelector::new(mesh, self);
            sel.remap_triangle_state(map);
            *self = sel.serialize();
        }
    }
    pub fn set_enforcer_block_type_limit(&mut self, mesh: &IndexedTriangleSet, max: u8, delete: u8, replace: u8) {
        assert!(max <= 32);
        let mut sel = TriangleSelector::new(mesh, self);
        sel.map_states(|s| {
            let n = if s == delete {
                replace
            } else if delete != 0 && s > delete {
                s - 1
            } else {
                s
            };
            if n > max { 0 } else { n }
        });
        *self = sel.serialize();
    }
}
impl crate::ModelVolume {
    pub fn is_mm_painted_everywhere(&self) -> bool {
        let paint = &self.mmu_segmentation_facets;
        paint.trees.len() == self.mesh.indices().len() && !paint.uses_state(0)
    }
    pub fn get_extruders_from_multi_material_painting(&self) -> Vec<usize> {
        let paint = &self.mmu_segmentation_facets;
        (1..=32).filter(|&s| !paint.is_empty() && paint.uses_state(s)).map(|s| usize::from(s - 1)).collect()
    }
    /// `ModelVolume::get_extruders`, from 1 up. Unlike the list above it leaves out filaments that only follow the
    /// end of the paint of a triangle.
    pub fn get_extruders(&self, of_object: &orca_config::DynamicConfig) -> Vec<i32> {
        let paint = &self.mmu_segmentation_facets;
        let mut extruders = vec![];
        if !paint.is_empty() {
            let selector = TriangleSelector::new(&self.mesh, paint);
            extruders.extend((1..=32).filter(|&s| paint.uses_state(s) && selector.has_facets(s)).map(i32::from));
        }
        extruders.extend(Some(self.extruder_id(of_object)).filter(|id| *id > 0));
        extruders
    }
}
