//! TextureBakeRegularize.cpp. Edge collapses must preserve the link of both
//! endpoints and stay within the original face normal cone across all rounds.
use super::*;

fn raw([a, b, c]: [Point; 3]) -> Point {
    normal(sub(b, a), sub(c, a))
}
fn len2([a, b]: Edge, p: &[Point]) -> f64 {
    let d = sub(p[a], p[b]);
    dot(d, d)
}
fn aspect(f: Face, p: &[Point]) -> f64 {
    let n = raw(f.map(|i| p[i]));
    let area = dot(n, n);
    let longest = edges(f).map(|e| len2(e, p)).into_iter().fold(0., f64::max);
    if area > 0. { longest * longest / area } else { f64::INFINITY }
}
struct Surface {
    p: Vec<Point>,
    faces: Vec<Face>,
    original: Vec<Point>,
    frozen: Vec<bool>,
    deleted: Vec<bool>,
    incident: Vec<Vec<usize>>,
}
impl Surface {
    fn collapse(&mut self, [u, v]: Edge, length: f64) -> bool {
        if u == v || self.frozen[u] || self.frozen[v] {
            return false;
        }
        let wings: Vec<_> = self.incident[u].iter().copied().filter(|&t| self.faces[t].contains(&v)).collect();
        let &[w0, w1] = wings.as_slice() else { return false };
        let third = |i: usize| self.faces[i].into_iter().find(|&x| x != u && x != v);
        let (Some(a), Some(b)) = (third(w0), third(w1)) else { return false };
        if a == b {
            return false;
        }
        let adj: HashSet<_> = self.incident[v].iter().flat_map(|&t| self.faces[t]).collect();
        if self.incident[u].iter().flat_map(|&t| self.faces[t]).any(|i| ![u, v, a, b].contains(&i) && adj.contains(&i))
        {
            return false;
        }
        let thin = [w0, w1].map(|i| aspect(self.faces[i], &self.p) > 64.);
        let cap = (length * if thin.contains(&true) { 8. } else { 3. }).powi(2);
        let cos = if thin == [true, true] { 0.906307787037 } else { 0.965925826289 };
        let mid = add(self.p[u], self.p[v]).map(|x| x * 0.5);
        for &i in self.incident[u].iter().chain(&self.incident[v]) {
            if i == w0 || i == w1 {
                continue;
            }
            let p = self.faces[i].map(|x| if x == u || x == v { mid } else { self.p[x] });
            if edges([0, 1, 2]).iter().any(|&e| len2(e, &p) > cap) || dot(unit(raw(p), [0.; 3]), self.original[i]) < cos
            {
                return false;
            }
        }
        self.p[u] = mid;
        for i in wings {
            self.deleted[i] = true;
            for x in self.faces[i] {
                self.incident[x].retain(|&t| t != i)
            }
        }
        for t in std::mem::take(&mut self.incident[v]) {
            self.faces[t] = self.faces[t].map(|i| if i == v { u } else { i });
            self.incident[u].push(t);
        }
        true
    }
}
impl Subdivision {
    pub fn regularize(&mut self, length: f64, preserve: bool) -> usize {
        let mut map = HashMap::new();
        let mut p = vec![];
        let faces: Vec<Face> = self
            .positions
            .chunks_exact(3)
            .map(|f| {
                std::array::from_fn(|j| {
                    let point = f[j].map(f64::from);
                    *map.entry(key(point)).or_insert_with(|| {
                        p.push(point);
                        p.len() - 1
                    })
                })
            })
            .collect();
        drop(map);
        let original: Vec<_> = faces.iter().map(|f| unit(raw(f.map(|i| p[i])), [0.; 3])).collect();
        let mut frozen = vec![false; p.len()];
        let mut incident = vec![vec![]; p.len()];
        let mut seen = HashMap::new();
        for (i, &f) in faces.iter().enumerate() {
            for x in f {
                incident[x].push(i);
                if preserve && self.excluded.get(i * 3).is_some_and(|&w| w > 0.99) {
                    frozen[x] = true;
                }
            }
            for [a, b] in edges(f) {
                let other = *seen.entry([a.min(b), a.max(b)]).or_insert(i);
                if i != other
                    && aspect(f, &p) <= 64.
                    && aspect(faces[other], &p) <= 64.
                    && dot(original[i], original[other]) < 0.866025403784
                {
                    frozen[a] = true;
                    frozen[b] = true;
                }
            }
        }
        drop(seen);
        let mut s = Surface { p, deleted: vec![false; faces.len()], faces, original, frozen, incident };
        let mut count = 0;
        for _ in 0..8 {
            let prev = count;
            let mut candidates: Vec<_> = s
                .faces
                .iter()
                .enumerate()
                .filter_map(|(i, &f)| {
                    if s.deleted[i] || edges(f).iter().any(|&e| len2(e, &s.p) <= 0.) {
                        return None;
                    }
                    let a = aspect(f, &s.p);
                    (a >= 25.).then_some((a, i))
                })
                .collect();
            candidates.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            for (_, i) in candidates {
                if s.deleted[i] {
                    continue;
                }
                let mut choices = edges(s.faces[i]);
                choices.sort_by(|&a, &b| len2(a, &s.p).total_cmp(&len2(b, &s.p)));
                if choices.into_iter().any(|e| s.collapse(e, length)) {
                    count += 1
                }
            }
            if prev == count {
                break;
            }
        }
        let mut kept = 0;
        for (i, f) in s.faces.into_iter().enumerate() {
            if s.deleted[i] {
                continue;
            }
            self.parent[kept] = self.parent[i];
            for (k, x) in f.into_iter().enumerate() {
                self.positions[3 * kept + k] = s.p[x].map(|v| v as f32);
                if !self.excluded.is_empty() {
                    self.excluded[3 * kept + k] = self.excluded[3 * i]
                }
            }
            kept += 1;
        }
        self.positions.truncate(3 * kept);
        self.normals.truncate(3 * kept);
        self.excluded.truncate(3 * kept);
        self.parent.truncate(kept);
        let mut normals: HashMap<Key, Point> = HashMap::new();
        for f in self.positions.chunks_exact(3) {
            let points = [0, 1, 2].map(|i| f[i].map(f64::from));
            let n = raw(points);
            for x in points {
                let avg = normals.entry(key(x)).or_default();
                *avg = add(*avg, n)
            }
        }
        for (p, n) in self.positions.iter().zip(&mut self.normals) {
            *n = unit(normals[&key(p.map(f64::from))], Z).map(|x| x as f32)
        }
        count
    }
}
