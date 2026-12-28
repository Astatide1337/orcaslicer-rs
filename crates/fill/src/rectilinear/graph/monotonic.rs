//! Runs are grouped across columns until their overlap splits or merges.
use super::*;
mod ants;
#[derive(Default)]
struct Region {
    runs: Vec<[Id; 2]>,
    left: Vec<usize>,
    right: Vec<usize>,
    cost: [f32; 2],
}
impl Region {
    fn start(&self, dir: usize) -> Id {
        self.runs[0][dir]
    }
    fn end(&self, dir: usize) -> Id {
        self.runs.last().unwrap()[dir ^ (self.runs.len() & 1)]
    }
}
impl Graph {
    fn vertical(&self, id: Id, up: bool) -> Option<(usize, Link)> {
        self[id]
            .links
            .into_iter()
            .enumerate()
            .find_map(|(side, l)| l.filter(|l| l.to.0 == id.0 && (l.to.1 > id.1) == up).map(|l| (side, l)))
    }
    fn pinch(&mut self) {
        for x in 1..self.cols.len() {
            let col = &self.cols[x];
            let mut extra = vec![];
            for (i, w) in col.windows(2).enumerate() {
                if w[0].inner && !w[0].hit.low && w[1].inner && w[1].hit.low {
                    let up = self.vertical((x, i), true).map(|v| v.1.to.1);
                    let down = self.vertical((x, i + 1), false).map(|v| v.1.to.1);
                    if down.map(|k| k + 1) != up || down.is_none() {
                        extra.push(i)
                    }
                }
            }
            if extra.is_empty() {
                continue;
            }
            let mut map = vec![];
            let mut nodes = vec![];
            let mut extras = extra.into_iter().peekable();
            for (i, &node) in col.iter().enumerate() {
                map.push(nodes.len());
                nodes.push(node);
                if extras.next_if_eq(&i).is_some() {
                    let y = (node.pt.y + col[i + 1].pt.y) / 2;
                    for low in [false, true] {
                        nodes.push(Node {
                            pt: Point::new(node.pt.x, y),
                            hit: Hit { low, ..node.hit },
                            inner: false,
                            links: [None; 2],
                            ..node
                        })
                    }
                }
            }
            self.cols[x] = nodes;
            for col in self.cols.iter_mut().skip(x - 1).take(3) {
                for link in col.iter_mut().flat_map(|v| v.links.iter_mut().flatten()) {
                    if link.to.0 == x {
                        link.to.1 = map[link.to.1]
                    }
                }
            }
        }
    }
    fn outside(&self, (x, i): Id) -> Point {
        self.cols[x][if self.cols[x][i].hit.low { i - 1 } else { i + 1 }].pt
    }
    fn adjacent(&self, a: Id, b: Id) -> bool {
        self[a].links[1].is_some_and(|l| l.to == b && l.quality == Quality::Valid && a.0 + 1 == b.0)
    }
    fn regions(&self, scale: Scale) -> Vec<Region> {
        let mut runs = vec![];
        let mut ids = vec![];
        for (x, col) in self.cols.iter().enumerate() {
            let mut column = vec![usize::MAX; col.len()];
            let mut i = 0;
            while i < col.len() {
                if !col[i].inner {
                    i += 1;
                    continue;
                }
                let start = i;
                loop {
                    while col[i + 1].inner {
                        i += 1
                    }
                    if let Some((_, link)) = self.vertical((x, i), true)
                        && link.quality == Quality::Valid
                    {
                        i = link.to.1
                    } else {
                        break;
                    }
                }
                column[start..=i].fill(runs.len());
                runs.push([(x, start), (x, i)]);
                i += 1
            }
            ids.push(column)
        }
        let overlaps: Vec<_> = runs
            .iter()
            .map(|&[(x, a), (_, b)]| {
                [0, 1].map(|side| {
                    let mut range = self.cols[x][a..=b]
                        .iter()
                        .filter(|v| v.inner)
                        .filter_map(|v| v.links[side])
                        .filter(|l| l.to.0 != x)
                        .map(|l| ids[l.to.0][l.to.1]);
                    range.next().map(|lo| [lo, range.next_back().unwrap_or(lo)])
                })
            })
            .collect();
        let mut regions = vec![];
        let mut owner = vec![usize::MAX; runs.len()];
        for seed in 0..runs.len() {
            if owner[seed] != usize::MAX {
                continue;
            }
            let mut r = Region::default();
            let mut current = seed;
            loop {
                r.runs.push(runs[current]);
                owner[current] = regions.len();
                if let Some([a, b]) = overlaps[current][1]
                    && a == b
                    && overlaps[a][0] == Some([current, current])
                {
                    current = a
                } else {
                    break;
                }
            }
            for dir in 0..2 {
                let mut total = 0f32;
                for (i, pair) in r.runs.windows(2).enumerate() {
                    let side = dir ^ ((i + 1) & 1);
                    let (a, b) = (pair[0][side], pair[1][side]);
                    if self.adjacent(a, b) {
                        total += 0.5 * self.length(a, b, self[a].hit.low) as f32
                    } else {
                        let a = self.outside(a);
                        let b = self.outside(b);
                        let dx = a.x as f32 - b.x as f32;
                        let dy = a.y as f32 - b.y as f32;
                        total += (dx * dx + dy * dy).sqrt()
                    }
                }
                r.cost[dir] = total * scale.factor() as f32;
            }
            let min = r.cost[0].min(r.cost[1]);
            r.cost = r.cost.map(|v| v - min);
            regions.push(r)
        }
        for (i, [left, right]) in overlaps.into_iter().enumerate() {
            let r = owner[i];
            for (side, range) in [left, right].into_iter().enumerate() {
                if let Some([a, b]) = range {
                    for &other in &owner[a..=b] {
                        if other == r {
                            continue;
                        }
                        let (from, to) = if side == 0 { (other, r) } else { (r, other) };
                        regions[from].right.push(to);
                        regions[to].left.push(from)
                    }
                }
            }
        }
        for r in &mut regions {
            for neighbors in [&mut r.left, &mut r.right] {
                neighbors.sort_unstable();
                neighbors.dedup()
            }
        }
        regions
    }
    pub(super) fn monotonic(&mut self, scale: Scale) -> Vec<Polyline> {
        self.pinch();
        let regions = self.regions(scale);
        if regions.is_empty() {
            return vec![];
        }
        let order = ants::order(self, &regions, scale);
        let mut out: Vec<Polyline> = vec![];
        let mut points = vec![];
        let eps = scale.scaled_epsilon();
        let close = |a: Point, b: Point| ((a.x - b.x).abs() as f64) < eps && ((a.y - b.y).abs() as f64) < eps;
        let mut finish = |points: &mut Vec<Point>, prev: Id| {
            *points.last_mut().unwrap() = self.outside(prev);
            points.dedup();
            if points.len() > 2 || points.len() == 2 && !close(points[0], points[1]) {
                if let Some(last) = out.last_mut()
                    && let Some(pt) = last.points.last_mut()
                    && close(*pt, points[0])
                {
                    *pt = orca_geometry::Line::new(*pt, points[0]).midpoint();
                    last.points.extend_from_slice(&points[1..]);
                } else {
                    out.push(Polyline::new(std::mem::take(points)))
                }
            }
            points.clear()
        };
        let mut prev = None;
        for code in order {
            for (i, run) in regions[code / 2].runs.iter().enumerate() {
                let dir = (code ^ i) & 1;
                let mut a = run[dir];
                let b = run[1 - dir];
                if let Some(p) = prev {
                    if self.adjacent(p, a) {
                        self.arc(p, a, self[p].hit.low, |q| points.push(q))
                    } else {
                        finish(&mut points, p)
                    }
                }
                if points.is_empty() {
                    points.push(self.outside(a))
                }
                loop {
                    let (x, mut j) = a;
                    let up = dir == 0;
                    while self.cols[x][if up { j + 1 } else { j - 1 }].inner {
                        if up { j += 1 } else { j -= 1 }
                    }
                    let end = (x, j);
                    points.push(self[end].pt);
                    if end == b {
                        break;
                    }
                    let (side, link) = self.vertical(end, up).unwrap();
                    self.arc(end, link.to, (side == 0) == up, |q| points.push(q));
                    a = link.to
                }
                prev = Some(b)
            }
        }
        finish(&mut points, prev.unwrap());
        out
    }
}
