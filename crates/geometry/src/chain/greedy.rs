//! ShortestPath.cpp greedy builders and MutablePriorityQueue.hpp.
use super::*;
const NONE: usize = usize::MAX;

// Equal keys rise on insertion and the right child wins ties on removal.
struct Heap {
    ids: Vec<usize>,
    pos: Vec<usize>,
    key: Vec<f64>,
}
impl Heap {
    fn swap(&mut self, i: usize, j: usize) {
        self.pos.swap(self.ids[i], self.ids[j]);
        self.ids.swap(i, j)
    }
    fn up(&mut self, mut i: usize) {
        while i > 0 {
            let j = (i - 1) / 2;
            // Upstream continues past an ordered pair, swapping ties higher up.
            if self.key[self.ids[j]] >= self.key[self.ids[i]] {
                self.swap(i, j);
            }
            i = j
        }
    }
    fn remove(&mut self, e: usize) {
        let i = self.pos[e];
        if i == NONE {
            return;
        }
        self.ids.swap_remove(i);
        self.pos[e] = NONE;
        let n = self.ids.len();
        if i == n {
            return;
        }
        self.pos[self.ids[i]] = i;
        let mut j = i;
        while 2 * j + 1 < n {
            let mut k = 2 * j + 1;
            if k + 1 < n && self.key[self.ids[k]] >= self.key[self.ids[k + 1]] {
                k += 1
            }
            if self.key[self.ids[j]] < self.key[self.ids[k]] {
                break;
            }
            self.swap(j, k);
            j = k
        }
        self.up(i)
    }
    fn set(&mut self, e: usize, key: f64) {
        self.remove(e);
        self.key[e] = key;
        self.pos[e] = self.ids.len();
        self.ids.push(e);
        self.up(self.pos[e])
    }
    fn free_end(&mut self, edge: &[usize]) -> usize {
        loop {
            let e = self.ids[0];
            self.remove(e);
            if edge[e] == NONE {
                return e;
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Component {
    parent: usize,
    begin: usize,
    end: usize,
    cost: f64,
    flipped: f64,
}
impl Component {
    fn other(self, e: usize) -> usize {
        if self.parent == 0 {
            e ^ 1
        } else if self.begin == e {
            self.end
        } else {
            self.begin
        }
    }
}
struct Builder<'a> {
    p: &'a [Pos],
    tree: KDTreeIndirect<'a, 2>,
    first: usize,
    flips: bool,
    heap: Heap,
    candidate: Vec<usize>,
    edge: Vec<usize>,
    id: Vec<usize>,
    parts: Vec<Component>,
}
impl Builder<'_> {
    fn root(&self, e: usize) -> usize {
        let mut i = self.id[e].max(self.id[e ^ 1]);
        while self.parts[i].parent != i {
            i = self.parts[i].parent
        }
        i
    }
    fn locked(&self, e: usize) -> bool {
        let c = self.parts[self.root(e)];
        self.id[e] != 0 && (!self.flips || c.begin == self.first || c.end == self.first)
    }
    fn cost(&self, i: usize, j: usize) -> f64 {
        let d = squared(self.p[i], self.p[j]);
        if !self.flips {
            return d;
        }
        let mut value = d.sqrt();
        for e in [i, j] {
            if self.id[e] != 0 {
                let c = self.parts[self.root(e)];
                value += c.flipped - c.cost
            }
        }
        value
    }
    fn update(&mut self, i: usize, initial: bool) {
        if i == self.first || (self.id[i] != 0 && i ^ 1 == self.first) {
            self.heap.remove(i);
            return;
        }
        let root = self.root(i);
        let j = self.tree.closest::<1>(self.p[i], |j| {
            if i / 2 == j / 2 || j == self.first {
                return false;
            }
            if initial {
                return true;
            }
            if self.id[j] != 0 && (self.id[j ^ 1] != 0 || self.locked(j)) {
                return false;
            }
            root == 0 || root != self.root(j)
        })[0]
            .unwrap();
        self.candidate[i] = j;
        self.heap.set(i, self.cost(i, j))
    }
    fn flip(&mut self, id: usize) {
        let c = &mut self.parts[id];
        let mut e = c.begin;
        let mut prev = NONE;
        while e != NONE {
            let next = self.edge[e ^ 1];
            self.edge[e ^ 1] = prev;
            if prev != NONE {
                self.edge[prev] = e ^ 1
            }
            prev = e;
            e = next;
        }
        self.edge[prev] = NONE;
        std::mem::swap(&mut c.cost, &mut c.flipped);
        self.id.swap(c.begin, c.begin ^ 1);
        self.id.swap(c.end, c.end ^ 1);
        c.begin ^= 1;
        c.end ^= 1;
    }
    fn connect(&mut self, i: usize, j: usize, last: bool) {
        self.heap.remove(i);
        self.heap.remove(j);
        let (a, b) = (self.root(i), self.root(j));
        let (fi, fj) = (self.id[i] != 0, self.id[j] != 0);
        if fi {
            self.flip(a)
        }
        if fj {
            self.flip(b)
        }
        let id = match (a, b) {
            (0, 0) => {
                self.parts.push(Component::default());
                self.parts.len() - 1
            }
            (0, k) | (k, 0) => k,
            _ => a.min(b),
        };
        let (u, v) = (self.parts[a], self.parts[b]);
        for k in [a, b] {
            if k != 0 {
                self.parts[k].parent = id
            }
        }
        self.edge[i] = j;
        self.edge[j] = i;
        self.id[i] = id;
        self.id[j] = id;
        self.parts[id].parent = id;
        if !self.flips {
            return;
        }
        let begin = u.other(i);
        let end = v.other(j);
        self.parts[id] = Component {
            parent: id,
            begin,
            end,
            cost: u.cost + v.cost + dist(self.p[i], self.p[j]),
            flipped: u.flipped + v.flipped + dist(self.p[i ^ 1], self.p[j ^ 1]),
        };
        if begin != i ^ 1 {
            self.heap.remove(i ^ 1)
        }
        if end != j ^ 1 {
            self.heap.remove(j ^ 1)
        }
        self.id[i ^ 1] = id;
        self.id[j ^ 1] = id;
        for e in [begin, end] {
            if e != self.first {
                self.id[e] = 0
            }
        }
        if !last {
            self.update(begin ^ 1, false);
            self.update(end ^ 1, false);
            if fi {
                self.update(begin, false)
            }
            if fj {
                self.update(end, false)
            }
        }
    }
    fn walk(&self, mut e: usize, s: &[ChainSegment]) -> Option<Chain> {
        let mut order = Vec::with_capacity(s.len());
        while e != NONE {
            let (i, r) = step(e);
            if r && !s[i].can_reverse {
                return None;
            }
            order.push((i, r));
            e = self.edge[e ^ 1]
        }
        Some(order)
    }
    fn closest_point(&self, s: &[ChainSegment]) -> Chain {
        let mut used = vec![false; s.len()];
        let mut out = Vec::with_capacity(s.len());
        let mut e = if self.first == NONE { 0 } else { self.first };
        loop {
            out.push(step(e));
            used[e / 2] = true;
            if out.len() == s.len() {
                return out;
            }
            e = self.tree.closest::<1>(self.p[e ^ 1], |j| !used[j / 2] && (j % 2 == 0 || s[j / 2].can_reverse))[0]
                .unwrap();
        }
    }
}

pub(super) fn greedy(s: &[ChainSegment], p: &[Pos], start: Option<Point>, flips: bool, eps: f64) -> Chain {
    if s.is_empty() {
        return vec![];
    }
    if s.len() == 1 {
        // Version 2 compares the endpoints in the opposite order, even for fixed segments.
        let a = s[0];
        return vec![(
            0,
            start.is_some_and(|q| {
                let x = (a.first - q).norm_squared();
                let y = (a.last - q).norm_squared();
                if flips { x < y } else { a.can_reverse && y < x }
            }),
        )];
    }
    if !flips && s.len() <= 4 {
        return exact(s, p, start.map(xy), false);
    }
    let n = p.len();
    let tree = KDTreeIndirect::new(p);
    let first =
        start.map_or(NONE, |q| tree.closest::<1>(xy(q), |i| flips || i % 2 == 0 || s[i / 2].can_reverse)[0].unwrap());
    let mut b = Builder {
        p,
        tree,
        first,
        flips,
        heap: Heap { ids: Vec::with_capacity(n), pos: vec![NONE; n], key: vec![0.; n] },
        candidate: vec![NONE; n],
        edge: vec![NONE; n],
        id: vec![0; n],
        parts: vec![Component::default()],
    };
    if first != NONE {
        b.id[first] = 1;
        b.parts.push(Component { parent: 1, begin: first, end: first ^ 1, ..Default::default() })
    }
    for i in 0..n {
        b.update(i, true)
    }
    let mut remaining = s.len() - 1;
    let mut iterations = 0;
    while remaining > 0 {
        iterations += 1;
        if flips && iterations > 16 * s.len() {
            // The iteration cap can leave only a partial anchored chain.
            if first != NONE
                && let Some(path) = b.walk(first, s)
            {
                return path;
            }
            return b.closest_point(s);
        }
        let i = b.heap.ids[0];
        let j = b.candidate[i];
        let a = b.root(i);
        if b.locked(i)
            || b.locked(j)
            || (b.id[j] != 0 && b.id[j ^ 1] != 0)
            || (a != 0 && a == b.root(j))
            || (flips && (b.cost(i, j) - b.heap.key[i]).abs() > eps)
        {
            b.update(i, false);
            continue;
        }
        remaining -= 1;
        b.connect(i, j, remaining == 0);
    }
    let head = if first == NONE { b.heap.free_end(&b.edge) } else { first };
    b.walk(head, s)
        .or_else(|| {
            (first == NONE)
                .then(|| {
                    let tail = b.heap.free_end(&b.edge);
                    b.walk(tail, s)
                })
                .flatten()
        })
        .unwrap_or_else(|| b.closest_point(s))
}
