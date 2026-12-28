//! NearestPoints and open-chain local search from ShortestPath.cpp.
use super::*;
use std::collections::VecDeque;

pub(super) struct Grid<'a> {
    p: &'a [Pos],
    origin: Pos,
    size: [i32; 2],
    cell: f64,
    bins: Vec<Vec<usize>>,
}
impl<'a> Grid<'a> {
    pub fn new(p: &'a [Pos]) -> Self {
        let mut origin = p[0];
        let mut max = origin;
        for q in p {
            for d in 0..2 {
                origin[d] = origin[d].min(q[d]);
                max[d] = max[d].max(q[d])
            }
        }
        let w = max[0] - origin[0];
        let h = max[1] - origin[1];
        let n = p.len() as f64;
        let mut cell = (2. * w * h / n).sqrt().max(w.max(h) / n);
        if cell <= 0. {
            cell = 1.
        }
        let size = [(w / cell) as i32 + 1, (h / cell) as i32 + 1];
        let mut grid = Self { p, origin, size, cell, bins: vec![vec![]; (size[0] * size[1]) as usize] };
        for (i, &q) in p.iter().enumerate() {
            let [x, y] = grid.index(q);
            grid.bins[(y * size[0] + x) as usize].push(i)
        }
        grid
    }
    fn index(&self, q: Pos) -> [i32; 2] {
        [0, 1].map(|d| (((q[d] - self.origin[d]) / self.cell) as i32).clamp(0, self.size[d] - 1))
    }
    pub fn query(&self, q: Pos, k: usize, filter: impl Fn(usize) -> bool) -> Vec<usize> {
        let [cx, cy] = self.index(q);
        let [w, h] = self.size;
        let mut best = Vec::with_capacity(k + 1);
        for r in 0..=w.max(h) {
            let mut visit = |x: i32, y: i32| {
                if x < 0 || x >= w || y < 0 || y >= h {
                    return;
                }
                for &i in &self.bins[(y * w + x) as usize] {
                    if filter(i) {
                        let candidate = (squared(self.p[i], q), i);
                        if best.len() == k && candidate >= best[k - 1] {
                            continue;
                        }
                        let j = best.partition_point(|a| *a <= candidate);
                        best.insert(j, candidate);
                        best.truncate(k);
                    }
                }
            };
            // Clip the perimeter to the grid, preserving the radius stopping rule.
            for x in (cx - r).max(0)..=(cx + r).min(w - 1) {
                visit(x, cy - r);
                if r > 0 {
                    visit(x, cy + r)
                }
            }
            for y in (cy - r + 1).max(0)..=(cy + r - 1).min(h - 1) {
                visit(cx - r, y);
                visit(cx + r, y)
            }
            let radius = r as f64 * self.cell;
            if best.len() == k && best[k - 1].0 <= radius * radius {
                break;
            }
        }
        best.into_iter().map(|v| v.1).collect()
    }
}
fn nearest_next(grid: &Grid, s: &[ChainSegment], mut at: Pos) -> Chain {
    let mut used = vec![false; s.len()];
    (0..s.len())
        .map(|_| {
            let e = grid.query(at, 1, |j| !used[j / 2] && (j % 2 == 0 || s[j / 2].can_reverse))[0];
            used[e / 2] = true;
            at = grid.p[e ^ 1];
            step(e)
        })
        .collect()
}
fn travel(order: &Chain, p: &[Pos], mut at: Pos) -> f64 {
    order
        .iter()
        .map(|&(i, r)| {
            let e = i * 2 + r as usize;
            let d = dist(p[e], at);
            at = p[e ^ 1];
            d
        })
        .sum()
}
pub(super) fn refine(out: &mut Chain, s: &[ChainSegment], p: &[Pos], start: Option<Pos>, eps: f64) {
    let grid = Grid::new(p);
    let neighbors: Vec<_> = (0..p.len()).map(|e| grid.query(p[e], 32, |j| j / 2 != e / 2)).collect();
    let initial = start.map(|q| grid.query(q, 32, |_| true)).unwrap_or_default();
    let improve = |out: &mut Chain| {
        let n = s.len();
        let mut search = Search {
            s,
            p,
            start,
            eps,
            order: out.iter().map(|&(i, r)| 2 * i + r as usize).collect(),
            pos: vec![0; n],
            fixed: vec![0; n + 1],
            queue: VecDeque::new(),
            queued: vec![false; n],
        };
        search.refresh(0, n - 1);
        let mut moves = 0;
        loop {
            let before = moves;
            search.enqueue(0..n);
            while let Some(i) = search.queue.pop_front() {
                search.queued[i] = false;
                if search.improve_at(search.pos[i], &neighbors, &initial) {
                    moves += 1;
                    search.enqueue([search.pos[i]]);
                    if moves >= 50 * n {
                        break;
                    }
                }
            }
            if moves == before || moves >= 50 * n {
                break;
            }
        }
        *out = search.order.into_iter().map(step).collect();
    };
    improve(out);
    if let Some(q) = start {
        let mut alt = nearest_next(&grid, s, q);
        if travel(&alt, p, q) < travel(out, p, q) - eps {
            improve(&mut alt);
            *out = alt
        }
    }
}
struct Search<'a> {
    s: &'a [ChainSegment],
    p: &'a [Pos],
    start: Option<Pos>,
    eps: f64,
    // Store the oriented entry endpoint. The exit is its opposite.
    order: Vec<usize>,
    pos: Vec<usize>,
    fixed: Vec<usize>,
    queue: VecDeque<usize>,
    queued: Vec<bool>,
}
fn link(a: Option<Pos>, b: Option<Pos>) -> f64 {
    a.zip(b).map_or(0., |(x, y)| dist(x, y))
}
impl Search<'_> {
    fn refresh(&mut self, lo: usize, hi: usize) {
        for k in lo..=hi {
            let i = self.order[k] / 2;
            self.pos[i] = k;
            self.fixed[k + 1] = self.fixed[k] + usize::from(!self.s[i].can_reverse)
        }
    }
    fn enqueue(&mut self, indices: impl IntoIterator<Item = usize>) {
        for k in indices {
            if let Some(&e) = self.order.get(k) {
                let i = e / 2;
                if !self.queued[i] {
                    self.queued[i] = true;
                    self.queue.push_back(i)
                }
            }
        }
    }
    fn before(&self, k: usize) -> Option<Pos> {
        if k == 0 { self.start } else { Some(self.p[self.order[k - 1] ^ 1]) }
    }
    fn after(&self, k: usize) -> Option<Pos> {
        self.order.get(k).map(|&e| self.p[e])
    }
    fn reverse(&mut self, i: usize, j: usize) {
        let run = &mut self.order[i..=j];
        run.reverse();
        for e in run {
            *e ^= 1
        }
    }
    fn two_opt(&mut self, i: usize, j: usize) -> bool {
        if self.fixed[j + 1] != self.fixed[i] {
            return false;
        }
        let (a, b) = (self.before(i), self.after(j + 1));
        let (x, y) = (self.after(i), self.before(j + 1));
        if link(a, y) + link(x, b) > link(a, x) + link(y, b) - self.eps {
            return false;
        }
        self.reverse(i, j);
        self.refresh(i, j);
        self.enqueue([i.wrapping_sub(1), i, j, j + 1]);
        true
    }
    fn removal(&self, i: usize, j: usize) -> f64 {
        let (a, b) = (self.before(i), self.after(j + 1));
        link(a, self.after(i)) + link(self.before(j + 1), b) - link(a, b)
    }
    // gap is the insertion index before removing the run.
    fn relocate(&mut self, i: usize, j: usize, gap: usize) -> bool {
        if (i..=j + 1).contains(&gap) {
            return false;
        }
        let (a, b) = (self.before(gap), self.after(gap));
        let (x, y) = (self.after(i), self.before(j + 1));
        let base = link(a, b);
        let kept = link(a, x) + link(y, b) - base;
        let flipped = if self.fixed[j + 1] == self.fixed[i] { link(a, y) + link(x, b) - base } else { f64::MAX };
        if kept.min(flipped) > self.removal(i, j) - self.eps {
            return false;
        }
        let len = j + 1 - i;
        let forward = gap > j;
        let first = if forward {
            self.order[i..gap].rotate_left(len);
            gap - len
        } else {
            self.order[gap..=j].rotate_right(len);
            gap
        };
        if flipped < kept {
            self.reverse(first, first + len - 1)
        }
        self.refresh(i.min(first), j.max(first + len - 1));
        let boundary = if forward { i } else { j + 1 };
        self.enqueue([first.wrapping_sub(1), first, first + len - 1, first + len, boundary.wrapping_sub(1), boundary]);
        true
    }
    fn improve_at(&mut self, p: usize, near: &[Vec<usize>], initial: &[usize]) -> bool {
        let n = self.order.len();
        for cut in p..=(p + 1).min(n - 1) {
            let Some(a) = self.before(cut) else { continue };
            let b = self.after(cut).unwrap();
            let old = dist(a, b);
            let left = if cut == 0 { initial } else { &near[self.order[cut - 1] ^ 1] };
            for &q in left {
                if dist(a, self.p[q]) >= old {
                    break;
                }
                let m = self.pos[q / 2];
                if self.order[m] != q && m >= cut && self.two_opt(cut, m) {
                    return true;
                }
            }
            if cut > 0 {
                for &q in &near[self.order[cut]] {
                    if dist(b, self.p[q]) >= old {
                        break;
                    }
                    let m = self.pos[q / 2];
                    if self.order[m] == q && m < cut && self.two_opt(m, cut - 1) {
                        return true;
                    }
                }
            }
        }
        if p == 0 {
            for &q in initial {
                let m = self.pos[q / 2];
                if m == 0 {
                    continue;
                }
                if self.order[m] != q {
                    for i in 1..=m {
                        if self.relocate(i, m, 0) {
                            return true;
                        }
                    }
                } else {
                    for j in m..n {
                        if self.relocate(m, j, 0) {
                            return true;
                        }
                    }
                }
            }
        }
        for j in p..(p + 3).min(n) {
            if self.relocate(p, j, 0) {
                return true;
            }
            let gain = self.removal(p, j);
            for e in [self.order[p], self.order[j] ^ 1] {
                for &q in &near[e] {
                    if dist(self.p[e], self.p[q]) >= gain {
                        break;
                    }
                    let m = self.pos[q / 2];
                    let gap = if self.order[m] != q { m + 1 } else { m };
                    if !(p..=j).contains(&m) && self.relocate(p, j, gap) {
                        return true;
                    }
                }
            }
        }
        false
    }
}
