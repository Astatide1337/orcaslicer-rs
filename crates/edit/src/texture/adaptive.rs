//! TextureDisplacement.cpp adaptive longest-edge bisection.
use super::*;
use std::collections::BinaryHeap;

pub const REFINE_PAINTED: u8 = 1;
pub const REFINE_BORDER: u8 = 2;
pub struct Refinement<'a> {
    pub target: f32,
    pub border: f32,
    pub minimum: f32,
    pub max_triangles: usize,
    pub height: Option<&'a dyn Fn(V, V) -> f32>,
    pub chord_tolerance: f32,
    pub color: Option<&'a dyn Fn(V, V) -> i32>,
    pub color_edge: f32,
    pub split_multi_crossings: bool,
}
type Face = [usize; 3];
type TerminalEdge = (usize, usize, Option<(usize, usize)>);
type Key = (usize, usize);
fn key(f: Face, i: usize) -> Key {
    let (a, b) = (f[i], f[(i + 1) % 3]);
    (a.min(b), a.max(b))
}
fn unit(v: V, fallback: V) -> V {
    let n = sq(v).sqrt();
    if n > 1e-12 { v.map(|x| x / n) } else { fallback }
}
fn blend([a, b, c]: [V; 3], [x, y, z]: V) -> V {
    add(add(mul(a, x), mul(b, y)), mul(c, z))
}
struct Surface<'a> {
    points: Vec<V>,
    normals: Vec<V>,
    triangles: Vec<Face>,
    source: Vec<usize>,
    adjacent: HashMap<Key, Vec<usize>>,
    region: &'a [u8],
    settings: &'a Refinement<'a>,
    step: Option<(f32, f32)>,
}
impl Surface<'_> {
    fn longest(&self, i: usize) -> (usize, f32) {
        let f = self.triangles[i];
        let length = |e: usize| sq(sub(self.points[f[e]], self.points[f[(e + 1) % 3]]));
        let mut best = 0;
        let mut value = length(0);
        for e in 1..3 {
            let d = length(e);
            if d > value || (d == value && key(f, e) < key(f, best)) {
                best = e;
                value = d;
            }
        }
        (best, value)
    }
    fn detail(&self, p: [V; 3], ns: [V; 3], longest: f32, sample: &dyn Fn(V, V) -> f32) -> f32 {
        let h: [f32; 3] = std::array::from_fn(|i| sample(p[i], ns[i]));
        let spacing = self.settings.minimum.max(0.05);
        if let Some((iso, dev)) = self.step {
            for i in 0..3 {
                let j = (i + 1) % 3;
                let d = sub(p[j], p[i]);
                let count = ((sq(d).sqrt() / spacing).ceil() as usize).clamp(2, 32);
                let mut previous = h[i];
                for k in 1..=count {
                    let t = k as f32 / count as f32;
                    let v = if k == count {
                        h[j]
                    } else {
                        sample(add(p[i], mul(d, t)), unit(add(ns[i], mul(sub(ns[j], ns[i]), t)), ns[i]))
                    };
                    if (v > iso) != (previous > iso) && (v - previous).abs() > dev {
                        return 0.;
                    }
                    previous = v;
                }
            }
        }
        let count = ((longest.sqrt() / spacing).ceil() as usize).clamp(2, 8);
        let mut error = 0_f32;
        for i in 0..=count {
            for j in 0..=count - i {
                let k = count - i - j;
                if [i, j, k].contains(&count) {
                    continue;
                }
                let w = [i, j, k].map(|v| v as f32 / count as f32);
                let actual = sample(blend(p, w), unit(blend(ns, w), ns[0]));
                error = error.max((actual - dot(w, h)).abs());
            }
        }
        error
    }
    fn priority(&self, i: usize) -> f32 {
        let flags = self.region[self.source[i]];
        let r = self.settings;
        let (_, ll) = self.longest(i);
        if flags == 0 || ll <= r.minimum.max(0.).powi(2) {
            return 0.;
        }
        let mut score = 0_f32;
        if flags & REFINE_BORDER != 0 && r.border > 0. {
            score = ll / (r.border * r.border);
        }
        if flags & REFINE_PAINTED != 0 {
            if r.target > 0. {
                score = score.max(ll / (r.target * r.target));
            }
            let f = self.triangles[i];
            let p = f.map(|v| self.points[v]);
            let ns = f.map(|v| self.normals[v]);
            if let Some(height) = r.height
                && r.chord_tolerance > 0.
            {
                score = score.max(self.detail(p, ns, ll, height) / r.chord_tolerance);
            }
            if let Some(color) = r.color
                && r.color_edge > 0.
            {
                let first = color(p[0], ns[0]);
                let weights = [[0.5, 0.5, 0.], [0., 0.5, 0.5], [0.5, 0., 0.5], [1. / 3.; 3]];
                if (1..3).any(|k| color(p[k], ns[k]) != first)
                    || weights.into_iter().any(|w| color(blend(p, w), unit(blend(ns, w), ns[0])) != first)
                {
                    score = score.max(ll / (r.color_edge * r.color_edge));
                }
            }
        }
        score
    }
    fn enqueue(&self, i: usize, heap: &mut BinaryHeap<(u32, usize)>) {
        let p = self.priority(i);
        if p > 1. {
            let [a, b, c] = self.triangles[i].map(|j| self.points[j]);
            let area = 0.5 * sq(cross(sub(b, a), sub(c, a))).sqrt();
            heap.push(((p * area).to_bits(), i));
        }
    }
    fn attach(&mut self, i: usize) {
        for j in 0..3 {
            self.adjacent.entry(key(self.triangles[i], j)).or_default().push(i);
        }
    }
    fn split(&mut self, i: usize, e: usize, mid: usize) -> usize {
        let f = self.triangles[i];
        for j in 0..3 {
            let k = key(f, j);
            let neighbors = self.adjacent.get_mut(&k).unwrap();
            neighbors.retain(|&x| x != i);
            if neighbors.is_empty() {
                self.adjacent.remove(&k);
            }
        }
        let [a, b, c] = std::array::from_fn(|j| f[(e + j) % 3]);
        let next = self.triangles.len();
        self.triangles[i] = [a, mid, c];
        self.triangles.push([mid, b, c]);
        self.source.push(self.source[i]);
        self.attach(i);
        self.attach(next);
        next
    }
    fn terminal(&self, mut i: usize) -> Option<TerminalEdge> {
        for _ in 0..=self.triangles.len() {
            let e = self.longest(i).0;
            let k = key(self.triangles[i], e);
            match self.adjacent[&k].as_slice() {
                [_] => return Some((i, e, None)),
                &[a, b] if a != b => {
                    let other = if i == a { b } else { a };
                    let j = self.longest(other).0;
                    if key(self.triangles[other], j) == k {
                        return Some((i, e, Some((other, j))));
                    }
                    i = other;
                }
                _ => return None,
            }
        }
        None
    }
}

/// Return each refined facet's original triangle alongside the mesh.
/// The sampler callbacks are pure functions of position and normal.
pub fn subdivide_adaptive(
    mesh: &Mesh,
    region: &[u8],
    settings: &Refinement<'_>,
    mut progress: impl FnMut(usize) -> bool,
) -> Result<(Mesh, Vec<usize>), &'static str> {
    let start = mesh.indices().len();
    let source: Vec<_> = (0..start).collect();
    if region.len() != start || start + 2 > settings.max_triangles || region.iter().all(|f| *f == 0) {
        return Ok((mesh.clone(), source));
    }
    let mut normals = vec![[0.; 3]; mesh.vertices().len()];
    for (i, f) in mesh.indices().iter().enumerate() {
        let [a, b, c] = mesh.triangle(i);
        let n = cross(sub(b, a), sub(c, a));
        for &v in f {
            normals[v] = add(normals[v], n);
        }
    }
    for n in &mut normals {
        *n = unit(*n, [0., 0., 1.]);
    }
    let mut s = Surface {
        points: mesh.vertices().to_vec(),
        normals,
        triangles: mesh.indices().to_vec(),
        source,
        adjacent: HashMap::new(),
        settings,
        region,
        step: None,
    };
    if settings.split_multi_crossings
        && settings.chord_tolerance > 0.
        && let Some(sample) = settings.height
    {
        let mut lo = f32::MAX;
        let mut hi = -lo;
        for (f, &flags) in mesh.indices().iter().zip(region) {
            if flags == 0 {
                continue;
            }
            for &i in f {
                let h = sample(s.points[i], s.normals[i]);
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        if lo < hi {
            s.step = Some((0.5 * (lo + hi), 0.4 * (hi - lo)));
        }
    }
    let mut heap = BinaryHeap::new();
    for i in 0..start {
        s.attach(i);
        s.enqueue(i, &mut heap);
    }
    let budget = settings.max_triangles - start;
    let mut poll = start;
    while s.triangles.len() + 2 <= settings.max_triangles {
        let Some((_, i)) = heap.pop() else { break };
        if s.triangles.len() >= poll {
            if !progress((s.triangles.len() - start) * 100 / budget) {
                break;
            }
            poll = s.triangles.len() + (budget / 100).max(1024);
        }
        if s.priority(i) <= 1. {
            continue;
        }
        let Some((first, e, other)) = s.terminal(i) else { continue };
        let (a, b) = key(s.triangles[first], e);
        let m = s.points.len();
        s.points.push(mul(add(s.points[a], s.points[b]), 0.5));
        s.normals.push(unit(add(s.normals[a], s.normals[b]), s.normals[a]));
        for (t, j) in std::iter::once((first, e)).chain(other) {
            let new = s.split(t, j, m);
            s.enqueue(t, &mut heap);
            s.enqueue(new, &mut heap);
        }
        if first != i {
            s.enqueue(i, &mut heap);
        }
    }
    Ok((Mesh::new(s.points, s.triangles).map_err(|_| "invalid adaptive subdivision")?, s.source))
}
