//! Support-base boundary arches. The input paths are vertical, ordered
//! from left to right and oriented from bottom to top.
use super::*;
use collision::{interval, xy};
impl Ring {
    fn next(&self, i: usize, d: usize) -> usize {
        let n = self.pts.len();
        (i + n + if d == 0 { n - 1 } else { 1 }) % n
    }
    fn along(&self, i: usize, j: usize, d: usize) -> f64 {
        if d == 1 { self.distance(self.param[i], self.param[j]) } else { self.distance(self.param[j], self.param[i]) }
    }
    fn band(&self, range: [Coord; 2], start: f64, end: f64, min: f64, eps: f64, out: &mut Vec<Polyline>) {
        let n = self.pts.len();
        let mut i = (self.param.partition_point(|&t| t <= start) - 1) % n;
        let j = self.param.partition_point(|&t| t < end) % n;
        let mut a =
            self.pts[i].lerp(self.pts[(i + 1) % n], (start - self.param[i]) / (self.param[i + 1] - self.param[i]));
        let last = self.pts[j].lerp(
            self.pts[(j + n - 1) % n],
            (end - self.param[j]) / (self.param[if j == 0 { n } else { j - 1 }] - self.param[j]),
        );
        let side = |p: Point| {
            if p.x < range[0] {
                0
            } else if p.x > range[1] {
                1
            } else {
                2
            }
        };
        let mut pts = vec![];
        let mut stop = 0;
        if side(a) == 2 {
            pts.push(a)
        }
        let mut finish = |pts: &mut Vec<Point>, stop| {
            pts.truncate(stop);
            if !pts.is_empty() {
                if let Some(prev) = out.last_mut()
                    && (*prev.points.last().unwrap() - pts[0]).norm_squared() < eps
                {
                    prev.points.extend_from_slice(&pts[1..]);
                    pts.clear()
                } else {
                    let p = Polyline::new(std::mem::take(pts));
                    if p.length() > min {
                        out.push(p)
                    }
                }
            }
        };
        while i != j {
            i = (i + 1) % n;
            let b = if i == j { last } else { self.pts[i] };
            let (u, v) = (side(a), side(b));
            let cross = |x| Point::new(x, a.y + ((x - a.x) as f64 * (b.y - a.y) as f64 / (b.x - a.x) as f64) as Coord);
            if u != v {
                if u != 2 {
                    let hit = cross(range[u]);
                    if stop > 0 && (u == 0) == (hit.y < pts[stop].y) {
                        pts.remove(stop);
                    } else {
                        if stop > 0 {
                            finish(&mut pts, stop)
                        }
                        pts.push(hit)
                    }
                    stop = 0
                }
                if v != 2 {
                    stop = pts.len();
                    pts.push(cross(range[v]))
                }
            }
            if v == 2 || (stop > 0 && (u == 2 || u == v)) {
                pts.push(b)
            }
            a = b;
        }
        finish(&mut pts, stop)
    }
}
impl Graph {
    fn mark_support(&mut self, lines: &[Polyline]) {
        let radius = 0.5 * (self.width + self.eps);
        for e in 0..self.nodes.len() {
            let node = self.nodes[e];
            let r = &self.rings[node.ring];
            let p = &lines[e / 2].points;
            let line = Line::new(p[0], p[1]);
            for d in [1, 0] {
                let other = node.adj[d];
                let mut i = node.index;
                let mut inside = true;
                let available = self.nodes[e].free[d];
                while available > self.eps && i != self.nodes[other].index {
                    let j = r.next(i, d);
                    if line.distance_to_squared(r.pts[j]) >= radius * radius {
                        let len = interval(xy(r.pts[i]), xy(r.pts[j]), xy(p[0]), xy(p[1]), radius, self.eps)
                            .map_or(0., |v| v.1);
                        if r.along(node.index, i, d) + len < available {
                            inside = false;
                            break;
                        }
                    }
                    if r.along(node.index, j, d) >= available {
                        break;
                    }
                    i = j
                }
                if inside {
                    if available > self.eps && !self.nodes[e].trimmed[d] {
                        self.nodes[other].trim(1 - d, 0.)
                    }
                    self.nodes[e].trim(d, 0.)
                }
            }
        }
    }
    fn extend_support(&mut self, lines: &mut [Polyline], step: f64) {
        for e in 0..self.nodes.len() {
            let node = self.nodes[e];
            let r = &self.rings[node.ring];
            let pt = self.point(e);
            for d in 0..2 {
                let other = node.adj[d];
                if self.point(other).x == pt.x {
                    continue;
                }
                let mut i = node.index;
                loop {
                    let j = r.next(i, d);
                    if j == self.nodes[other].index || (r.pts[j].x - pt.x).abs() > (step * 0.33) as Coord {
                        break;
                    }
                    i = j
                }
                let dy = (r.pts[i].y - pt.y) * if e % 2 == 0 { -1 } else { 1 };
                let len = r.along(node.index, i, d);
                if dy <= (step * 0.5) as Coord || len >= node.free[d] {
                    continue;
                }
                let line = &mut lines[e / 2];
                if e % 2 == 0 {
                    line.reverse()
                }
                r.walk(&mut line.points, node.index, i, d, f64::MAX);
                if e % 2 == 0 {
                    line.reverse()
                }
                self.nodes[e].index = i;
                if node.trimmed[d] {
                    self.nodes[e].free[d] -= len
                } else {
                    let l = r.along(i, self.nodes[other].index, d);
                    self.nodes[e].free[d] = l;
                    self.nodes[other].free[1 - d] = l;
                }
                self.nodes[e].trim(1 - d, 0.);
                self.nodes[node.adj[1 - d]].trimmed[d] = true;
                break;
            }
        }
    }
    fn support_cost(&self, e: usize, d: usize) -> f64 {
        let node = self.nodes[e];
        if node.free[d] <= self.eps {
            return 0.;
        }
        let mut pts = vec![self.point(e)];
        self.rings[node.ring].walk(
            &mut pts,
            node.index,
            self.nodes[node.adj[d]].index,
            d,
            if node.trimmed[d] { node.free[d] } else { f64::MAX },
        );
        let line = Line::new(pts[0], *pts.last().unwrap());
        pts.into_iter().map(|p| line.distance_to(p)).fold(0., f64::max)
    }
    fn can_take(&self, e: usize, d: usize) -> bool {
        !self.nodes[e].consumed && self.nodes[e].free[d] > self.eps
    }
    fn support(&mut self, mut lines: Vec<Polyline>, step: f64) -> Vec<Polyline> {
        let mut out = vec![];
        let half = self.width * 0.5;
        let trim = 0.3 * half;
        let n = self.nodes.len();
        self.mark_support(&lines);
        for r in &self.rings {
            if r.ends.is_empty() && r.length() > trim + 0.5 * step {
                let mut line = Polyline::new(r.pts.clone());
                line.points.push(r.pts[0]);
                line.clip_end(trim);
                if line.points.len() > 1 {
                    out.push(line)
                }
            }
        }
        for e in 0..n {
            let a = self.nodes[e];
            let b = self.nodes[a.adj[1]];
            if a.trimmed[1] && b.trimmed[0] {
                let r = &self.rings[a.ring];
                let x = self.point(e).x as f64;
                let band = if e % 2 == 0 { [x + half, x + (step - half)] } else { [x - (step - half), x - half] };
                r.band(
                    band.map(|v| v as Coord),
                    (a.param + a.free[1]).rem_euclid(r.length()),
                    (b.param - b.free[0]).rem_euclid(r.length()),
                    0.5 * step,
                    self.eps,
                    &mut out,
                )
            }
        }
        self.extend_support(&mut lines, step);
        let mut parent: Vec<_> = (0..lines.len()).collect();
        let mut open = vec![true; n];
        let mut take = |g: &mut Graph, parent: &mut [usize], e: usize, d: usize| {
            let a = g.nodes[e];
            let other = a.adj[d];
            if a.consumed {
                return;
            }
            let i = root(parent, e / 2);
            if a.trimmed[d] || g.nodes[other].consumed || i == root(parent, other / 2) {
                if !a.trimmed[d] {
                    let len = if e == other { g.rings[a.ring].length() } else { g.length(e, d) };
                    g.nodes[e].trim(d, (len - trim - g.eps).max(0.));
                    g.nodes[other].trim(1 - d, 0.);
                }
                g.limited(&mut lines[i], e, d, 1e10)
            } else {
                g.merge(&mut lines, parent, &mut open, if d == 1 { e } else { other }, 1)
            }
        };
        let low = 1.3 * step;
        for e in 0..n {
            let a = self.nodes[e];
            let [prev, next] = [0, 1].map(|d| {
                let j = a.adj[d];
                self.can_take(e, d) && self.point(j).x == self.point(e).x && !self.nodes[j].consumed && j != e ^ 1
            });
            let prefer = if a.trimmed[0] == a.trimmed[1] { a.free[0] > a.free[1] } else { !a.trimmed[0] };
            if prev || next {
                let d = usize::from(!prev || next && !prefer);
                if !a.trimmed[d] || a.free[d] > low {
                    take(self, &mut parent, e, d)
                }
            }
        }
        let cost: Vec<_> = (0..n).map(|e| [self.support_cost(e, 0), self.support_cost(e, 1)]).collect();
        let mut selected = vec![];
        for (e, &[a, b]) in cost.iter().enumerate() {
            let max = a.max(b);
            let min = a.min(b);
            if self.nodes[e].consumed || max < low || min > step * 2. || (max - min) / max < 0.25 {
                continue;
            }
            for (d, &score) in cost[e].iter().enumerate() {
                if score > low {
                    selected.push((e, d))
                }
            }
        }
        let cmp = |a: &(usize, usize), b: &(usize, usize)| cost[b.0][b.1].partial_cmp(&cost[a.0][a.1]).unwrap();
        sort_by(&mut selected, cmp);
        for (e, d) in selected.drain(..) {
            take(self, &mut parent, e, d)
        }
        for e in 0..n {
            let d = 1 - e % 2;
            if root(&parent, e / 2) != root(&parent, self.nodes[e].adj[d] / 2) {
                take(self, &mut parent, e, d)
            }
        }
        for e in 0..n {
            for d in 0..2 {
                if self.nodes[e].adj[d] == e ^ 1 && self.can_take(e, d) {
                    take(self, &mut parent, e, d)
                }
            }
        }
        for e in 0..n {
            for d in 0..2 {
                if self.can_take(e, d) {
                    selected.push((e, d))
                }
            }
        }
        sort_by(&mut selected, cmp);
        for (e, d) in selected {
            if self.can_take(e, d)
                && (root(&parent, e / 2) != root(&parent, self.nodes[e].adj[d] / 2) || cost[e][d] > step * 2.)
            {
                take(self, &mut parent, e, d)
            }
        }
        for (e, c) in cost.iter().enumerate() {
            for (d, &value) in c.iter().enumerate() {
                let a = self.nodes[e];
                let j = a.adj[d];
                if a.free[d] > self.eps && value > step * if j == e ^ 1 { 0.5 } else { 3. } {
                    let mut line = Polyline::new(vec![self.point(e)]);
                    if !a.trimmed[d] {
                        self.nodes[e].trim(d, a.free[d] - half);
                        self.nodes[j].trim(1 - d, 0.)
                    }
                    if self.nodes[e].free[d] > self.eps {
                        self.rings[a.ring].walk(
                            &mut line.points,
                            a.index,
                            self.nodes[j].index,
                            d,
                            self.nodes[e].free[d],
                        );
                        self.nodes[e].trim(d, 0.);
                        line.clip_start(half);
                        out.push(line)
                    }
                }
            }
        }
        out.extend(lines.into_iter().filter(|p| !p.points.is_empty()));
        out
    }
}
impl Fill {
    pub(crate) fn connect_support(&self, lines: Vec<Polyline>, rings: &[Polygon], params: FillParams) -> Vec<Polyline> {
        Graph::new(&lines, rings, rings.extents(), self, params)
            .support(lines, self.scale.scale(self.spacing) / params.density as f64)
    }
}
