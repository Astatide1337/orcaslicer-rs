//! TextureBakeDecimate.cpp. Preserve edge encounter order and face slots.
//! The heap compares cost alone, including when several collapses cost zero.
use super::*;
use std::{cmp::Ordering, collections::BinaryHeap};

#[derive(Default, Clone, Copy)]
struct Quad([f64; 10]);
impl Quad {
    fn plane(&mut self, [a, b, c]: Point, d: f64) {
        let mut k = 0;
        let p = [a, b, c, d];
        for i in 0..4 {
            for j in i..4 {
                self.0[k] += p[i] * p[j];
                k += 1
            }
        }
    }
    fn eval(self, [x, y, z]: Point) -> f64 {
        let q = self.0;
        q[0] * x * x
            + 2. * q[1] * x * y
            + 2. * q[2] * x * z
            + 2. * q[3] * x
            + q[4] * y * y
            + 2. * q[5] * y * z
            + 2. * q[6] * y
            + q[7] * z * z
            + 2. * q[8] * z
            + q[9]
    }
    fn plus(self, b: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + b.0[i]))
    }
    fn solve(self) -> Option<Point> {
        let [a, b, c, x, d, e, y, f, z, _] = self.0;
        let [x, y, z] = [-x, -y, -z];
        let det = a * (d * f - e * e) - b * (b * f - e * c) + c * (b * e - d * c);
        let m = [a, b, c, d, e, f].map(f64::abs).into_iter().fold(0., f64::max);
        if det.abs() < (m * m * m * 1e-10).max(1e-30) {
            return None;
        }
        let inv = 1. / det;
        Some([
            inv * (x * (d * f - e * e) - b * (y * f - e * z) + c * (y * e - d * z)),
            inv * (a * (y * f - e * z) - x * (b * f - e * c) + c * (b * z - y * c)),
            inv * (a * (d * z - y * e) - b * (b * z - y * c) + x * (b * e - d * c)),
        ])
    }
}
struct Entry {
    cost: f64,
    edge: Edge,
    version: Edge,
}
impl PartialEq for Entry {
    fn eq(&self, b: &Self) -> bool {
        self.cost == b.cost
    }
}
impl Eq for Entry {}
impl Ord for Entry {
    fn cmp(&self, b: &Self) -> Ordering {
        b.cost.total_cmp(&self.cost)
    }
}
impl PartialOrd for Entry {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}
struct Graph {
    p: Vec<Point>,
    q: Vec<Quad>,
    inc: Vec<Vec<usize>>,
    faces: Vec<Face>,
    dead: Vec<bool>,
    versions: Vec<usize>,
    locked: Vec<bool>,
}
fn raw([a, b, c]: [Point; 3]) -> Point {
    normal(sub(b, a), sub(c, a))
}
impl Graph {
    fn target(&self, [a, b]: Edge) -> Point {
        let x = self.q[a];
        let y = self.q[b];
        if let Some(p) = x.plus(y).solve() {
            return p;
        }
        let pa = self.p[a];
        let pb = self.p[b];
        let mid = add(pa, pb).map(|v| v * 0.5);
        let [ea, eb, em] = [pa, pb, mid].map(|p| x.eval(p) + y.eval(p));
        let min = ea.min(eb).min(em);
        if em <= min + (min * 0.01 + 1e-12) {
            mid
        } else if ea <= eb {
            pa
        } else {
            pb
        }
    }
    fn push(&self, heap: &mut BinaryHeap<Entry>, edge: Edge) {
        let [a, b] = edge;
        if self.locked[a] || self.locked[b] {
            return;
        }
        let p = self.target(edge);
        let d = sub(self.p[b], self.p[a]);
        heap.push(Entry {
            cost: self.q[a].eval(p) + self.q[b].eval(p) + dot(d, d) * 1e-8,
            edge,
            version: edge.map(|i| self.versions[i]),
        });
    }
    fn valid(&self, e: &Entry) -> bool {
        e.version == e.edge.map(|i| self.versions[i])
    }
    fn allowed(&self, [a, b]: Edge, p: Point) -> bool {
        if a == b || self.inc[a].len() + self.inc[b].len() > 68 {
            return false;
        }
        let mut neighbors = HashSet::new();
        let mut apex = HashSet::new();
        let mut shared = 0;
        for [x, y] in [[a, b], [b, a]] {
            for &i in &self.inc[x] {
                let f = self.faces[i];
                if x == a {
                    neighbors.extend(f)
                }
                if f.contains(&y) {
                    if x == a {
                        shared += 1;
                        apex.extend(f)
                    }
                    continue;
                }
                if x == b && f.into_iter().any(|z| neighbors.contains(&z) && !apex.contains(&z)) {
                    return false;
                }
                let old = raw(f.map(|i| self.p[i]));
                let new = raw(f.map(|i| if i == x { p } else { self.p[i] }));
                let d = dot(old, new);
                if d < 0. || d * d < 0.2 * 0.2 * dot(old, old) * dot(new, new) {
                    return false;
                }
            }
        }
        shared == 2
    }
    fn collapse(&mut self, [a, b]: Edge, p: Point, heap: &mut BinaryHeap<Entry>) -> usize {
        self.p[a] = p;
        self.q[a] = self.q[a].plus(self.q[b]);
        self.versions[a] += 1;
        self.versions[b] += 1;
        let mut removed = 0;
        for i in std::mem::take(&mut self.inc[b]).into_iter().rev() {
            if self.dead[i] {
                continue;
            }
            let old = self.faces[i];
            let [x, y, z] = old.map(|v| if v == b { a } else { v });
            if x == y || y == z || x == z {
                self.dead[i] = true;
                removed += 1;
                for v in old {
                    self.inc[v].retain(|&j| j != i)
                }
            } else {
                self.faces[i] = [x, y, z];
                self.inc[a].push(i);
            }
        }
        let mut seen = HashSet::new();
        for &i in self.inc[a].iter().rev() {
            for v in self.faces[i] {
                if v != a && seen.insert(v) {
                    self.push(heap, [a, v])
                }
            }
        }
        removed
    }
}
impl Subdivision {
    /// When colors are supplied, crease penalties also protect their boundaries.
    pub fn decimate(
        &mut self,
        target: usize,
        harvest: bool,
        tolerance: f64,
        locked: &[bool],
        colors: &[usize],
        mut progress: impl FnMut(usize) -> bool,
    ) -> Result<(), &'static str> {
        let mut live = self.parent.len();
        let over = !locked.is_empty() && live > target && locked.iter().filter(|&&x| x).count() >= target;
        if !harvest && (live <= target || over) {
            return Ok(());
        }
        let mut map = HashMap::new();
        let mut p = vec![];
        let faces: Vec<Face> = self
            .positions
            .chunks_exact(3)
            .map(|f| {
                std::array::from_fn(|i| {
                    let v = f[i].map(f64::from);
                    *map.entry(v.map(|x| (x * 1e6 + 0.5).floor() as i64)).or_insert_with(|| {
                        p.push(v);
                        p.len() - 1
                    })
                })
            })
            .collect();
        drop(map);
        let n = p.len();
        let mut g = Graph {
            p,
            q: vec![Quad::default(); n],
            inc: vec![vec![]; n],
            faces,
            dead: vec![false; live],
            versions: vec![0; n],
            locked: vec![false; n],
        };
        let mut normals = vec![];
        let mut edges_by_id: HashMap<Edge, usize> = HashMap::new();
        let mut records: Vec<(Edge, usize, Option<usize>, usize)> = vec![];
        for (i, &f) in g.faces.iter().enumerate() {
            let norm = unit(raw(f.map(|j| g.p[j])), [0.; 3]);
            normals.push(norm);
            let d = -dot(norm, g.p[f[0]]);
            for j in f {
                g.inc[j].push(i);
                g.q[j].plane(norm, d);
                g.locked[j] |= locked.get(i) == Some(&true)
            }
            for e in edges(f) {
                let [x, y] = e;
                let k = [x.min(y), x.max(y)];
                if let Some(&id) = edges_by_id.get(&k) {
                    records[id].2 = Some(i);
                    records[id].3 += 1
                } else {
                    edges_by_id.insert(k, records.len());
                    records.push((e, i, None, 1))
                }
            }
        }
        drop(edges_by_id);
        for &(e, i, j, count) in &records {
            let Some(j) = j else { continue };
            if count != 2 || (colors.get(i) == colors.get(j) && dot(normals[i], normals[j]) >= 0.5) {
                continue;
            }
            let [a, b] = e;
            let (a, b) = (a.min(b), a.max(b));
            let dir = unit(sub(g.p[b], g.p[a]), [0.; 3]);
            for k in [i, j] {
                let pn = normal(normals[k], dir);
                if dot(pn, pn).sqrt() < 1e-10 {
                    continue;
                }
                let pn = unit(pn, Z);
                let d = -dot(pn, g.p[a]);
                for v in [a, b] {
                    g.q[v].plane(pn.map(|x| x * 100.), d * 100.)
                }
            }
        }
        let mut heap = BinaryHeap::new();
        for (e, ..) in records {
            g.push(&mut heap, e)
        }
        let mut pops = 0;
        while let Some(e) = heap.pop() {
            if live <= target && !harvest {
                break;
            }
            if pops % 16384 == 0 && !progress(live) {
                return Err("Decimation cancelled");
            }
            pops += 1;
            if (over || live <= target) && e.cost > tolerance * tolerance {
                break;
            }
            if !g.valid(&e) {
                continue;
            }
            let p = g.target(e.edge).map(|x| x as f32 as f64);
            if !g.allowed(e.edge, p) {
                continue;
            }
            live -= g.collapse(e.edge, p, &mut heap);
            if heap.len() >= (1 << 16).max(live * 3) {
                heap.retain(|e| g.valid(e))
            }
        }
        self.excluded.clear();
        self.positions.clear();
        self.normals.clear();
        let mut kept = 0;
        for (i, f) in g.faces.into_iter().enumerate() {
            if g.dead[i] {
                continue;
            }
            self.parent[kept] = self.parent[i];
            kept += 1;
            let [a, b, c] = f.map(|j| g.p[j].map(|x| x as f32));
            self.positions.extend([a, b, c]);
            use super::super::texture::{cross, sq, sub as diff};
            let normal = cross(diff(b, a), diff(c, a));
            let len = sq(normal).sqrt();
            self.normals.extend([if len > 0. { normal.map(|x| x / len) } else { normal }; 3]);
        }
        self.parent.truncate(kept);
        Ok(())
    }
}
