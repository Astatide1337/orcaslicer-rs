//! FillBase.cpp. Each infill endpoint has two arcs along the boundary.
// Side 0 goes to the previous endpoint and side 1 to the next.
use super::*;
use orca_clipper2::libstdcxx_sort::sort_by;
mod collision;
mod support;

#[derive(Clone, Copy, Default)]
struct Node {
    ring: usize,
    index: usize,
    param: f64,
    adj: [usize; 2],
    free: [f64; 2],
    trimmed: [bool; 2],
    consumed: bool,
}
impl Node {
    fn consume(&mut self, d: usize) {
        self.free[d] = 0.;
        self.trimmed[d] = true;
        self.consumed = true
    }
    fn trim(&mut self, d: usize, l: f64) {
        if l < self.free[d] {
            self.free[d] = l;
            self.trimmed[d] = true
        }
    }
}
struct Ring {
    pts: Vec<Point>,
    param: Vec<f64>,
    ends: Vec<usize>,
}
impl Ring {
    fn length(&self) -> f64 {
        *self.param.last().unwrap()
    }
    fn distance(&self, a: f64, b: f64) -> f64 {
        let d = b - a;
        if d < 0. { d + self.length() } else { d }
    }
    fn walk(&self, out: &mut Vec<Point>, from: usize, to: usize, side: usize, limit: f64) {
        let n = self.pts.len();
        let mut i = from;
        let mut last = 0.;
        loop {
            let j = if side == 1 { (i + 1) % n } else { (i + n - 1) % n };
            let (a, b) = if side == 1 { (from, j) } else { (j, from) };
            let dist = self.distance(self.param[a], self.param[b]);
            if dist >= limit {
                out.push(self.pts[i].lerp(self.pts[j], (limit - last) / (dist - last)));
                break;
            }
            out.push(self.pts[j]);
            if j == to {
                break;
            }
            last = dist;
            i = j;
        }
    }
}

struct Graph {
    nodes: Vec<Node>,
    rings: Vec<Ring>,
    width: f64,
    eps: f64,
    anchor: f64,
    join: f64,
    multi: i32,
}
fn root(parent: &[usize], mut i: usize) -> usize {
    while parent[i] != i {
        i = parent[i]
    }
    i
}
impl Graph {
    fn new(
        lines: &[Polyline],
        region: &(impl PathSource + ?Sized),
        bounds: BoundingBox,
        fill: &Fill,
        params: FillParams,
    ) -> Self {
        let s = fill.scale;
        let width = s.scale(fill.spacing);
        let eps = s.scaled_epsilon();
        let anchor = s.scale(params.anchor_length as f64);
        let max = s.scale(params.anchor_length_max as f64);
        let join = if anchor > eps { max.max(2. * (anchor + 0.5 * width)) } else { max };
        let mut nodes = vec![Node { ring: usize::MAX, ..Default::default() }; lines.len() * 2];
        let paths: Vec<_> = region.paths().map(|p| p.to_vec()).collect();
        let mut bbox = bounds;
        bbox.offset(eps);
        let grid = EdgeGrid::with_bounds(&paths, s.scaled(10.), false, bbox).unwrap();
        let mut hits = vec![];
        for (e, &p) in lines.iter().flat_map(|l| [&l.points[0], l.points.last().unwrap()]).enumerate() {
            if let Some(h) = grid.closest_point_signed_distance(p, eps as Coord) {
                hits.push((h.contour, h.segment, h.t, e, p))
            }
        }
        sort_by(&mut hits, |a, b| (a.0, a.1, a.2).partial_cmp(&(b.0, b.1, b.2)).unwrap());
        let mut hits = hits.into_iter().peekable();
        let mut rings = vec![];
        for (c, path) in paths.iter().enumerate() {
            let mut pts = vec![];
            let mut ends = vec![];
            for (i, &p) in path.iter().enumerate() {
                if pts.last() != Some(&p) {
                    pts.push(p)
                }
                while hits.peek().is_some_and(|h| h.0 == c && h.1 == i) {
                    let (_, _, _, e, q) = hits.next().unwrap();
                    let index = if i + 1 == path.len() && q == pts[0] {
                        0
                    } else {
                        if pts.last() != Some(&q) {
                            pts.push(q)
                        }
                        pts.len() - 1
                    };
                    nodes[e] = Node { ring: c, index, ..Default::default() };
                    ends.push(e);
                }
            }
            let mut param = vec![0.];
            for i in 0..pts.len() {
                param.push(param[i] + pts[i].distance_to(pts[(i + 1) % pts.len()]))
            }
            let r = Ring { pts, param, ends };
            let n = r.ends.len();
            for (i, &e) in r.ends.iter().enumerate() {
                let prev = r.ends[(i + n - 1) % n];
                let next = r.ends[(i + 1) % n];
                let t = r.param[nodes[e].index];
                nodes[e].param = t;
                nodes[e].adj = [prev, next];
                nodes[e].free = if n == 1 {
                    [r.length(); 2]
                } else {
                    [r.distance(r.param[nodes[prev].index], t), r.distance(t, r.param[nodes[next].index])]
                };
            }
            rings.push(r);
        }
        let mut graph = Self { nodes, rings, width, eps, anchor, join, multi: params.multiline };
        graph.mark(lines, bounds, s);
        graph
    }
    fn point(&self, e: usize) -> Point {
        let n = self.nodes[e];
        self.rings[n.ring].pts[n.index]
    }
    fn length(&self, e: usize, d: usize) -> f64 {
        let a = self.nodes[e];
        let b = self.nodes[a.adj[d]];
        let ring = &self.rings[a.ring];
        if d == 1 { ring.distance(a.param, b.param) } else { ring.distance(b.param, a.param) }
    }
    fn options(&self, e: usize, used: &[bool]) -> [(f64, usize); 2] {
        let a = self.nodes[e];
        let [l, r] = [0, 1].map(|d| {
            let b = a.adj[d];
            if b == e || used[b] || a.trimmed[d] || self.nodes[b].trimmed[1 - d] { f64::MAX } else { self.length(e, d) }
        });
        // Both choices are previous on an exact tie.
        [l.min(r), l.max(r)].map(|v| (v, usize::from(v != l)))
    }
    fn skip(&self, l: f64) -> bool {
        self.multi > 1 && l < self.width * self.multi as f64
    }
    fn count(&self, order: &[(usize, f64)]) -> usize {
        let mut used: Vec<_> = self.nodes.iter().map(|n| n.consumed).collect();
        let mut parent: Vec<_> = (0..used.len() / 2).collect();
        let mut joins = 0;
        for &(a, l) in order {
            let b = self.nodes[a].adj[1];
            if used[a] || used[b] || self.skip(l) {
                continue;
            }
            let (i, j) = (root(&parent, a / 2), root(&parent, b / 2));
            if i == j {
                continue;
            }
            if l < self.join {
                parent[j] = i;
                joins += 1
            } else if self.anchor <= self.eps {
                continue;
            }
            used[a] = true;
            used[b] = true;
        }
        for (e, a) in self.nodes.iter().enumerate() {
            if used[e] || a.ring == usize::MAX {
                continue;
            }
            let options = self.options(e, &used);
            used[e] = self.anchor > self.eps;
            for (l, d) in options {
                if l > self.join {
                    break;
                }
                let b = a.adj[d];
                let (i, j) = (root(&parent, e / 2), root(&parent, b / 2));
                if i != j {
                    parent[j] = i;
                    used[e] = true;
                    used[b] = true;
                    joins += 1;
                    break;
                }
            }
        }
        joins
    }
    fn order(&self) -> Vec<(usize, f64)> {
        let mut order = vec![];
        for (e, n) in self.nodes.iter().enumerate() {
            let b = n.adj[1];
            if n.ring != usize::MAX
                && b != e
                && !n.consumed
                && !self.nodes[b].consumed
                && !n.trimmed[1]
                && !self.nodes[b].trimmed[0]
            {
                order.push((e, self.length(e, 1)))
            }
        }
        sort_by(&mut order, |a, b| a.1.partial_cmp(&b.1).unwrap());
        let mut best = self.count(&order);
        for backwards in [false, true] {
            let mut along = order.clone();
            sort_by(&mut along, |a, b| {
                let key = |(i, l): (usize, f64)| {
                    let n = self.nodes[i];
                    ((l / (0.5 * self.width)).round() as i64, n.ring, if backwards { -n.param } else { n.param })
                };
                key(*a).partial_cmp(&key(*b)).unwrap()
            });
            let n = self.count(&along);
            if n > best {
                best = n;
                order = along
            }
        }
        order
    }
    fn limited(&mut self, path: &mut Polyline, e: usize, d: usize, max: f64) {
        let node = self.nodes[e];
        if node.consumed || node.free[d] <= self.eps {
            return;
        }
        let ring = &self.rings[node.ring];
        let front = path.points[0] == ring.pts[node.index];
        let other = node.adj[d];
        let len = if other == e { ring.length() } else { self.length(e, d) };
        let take = max.min(len - 0.5 * self.width).max(0.).min(node.free[d]);
        self.nodes[e].consume(d);
        if e == other {
            self.nodes[e].consume(1 - d)
        }
        if take > self.eps {
            if other != e {
                self.nodes[other].trim(1 - d, len - take)
            }
            let mut part = vec![];
            ring.walk(&mut part, node.index, self.nodes[other].index, d, take);
            if front {
                part.reverse();
                part.append(&mut path.points);
                path.points = part
            } else {
                path.points.extend(part)
            }
        }
    }
    fn merge(&mut self, lines: &mut [Polyline], parent: &mut [usize], open: &mut [bool], e: usize, d: usize) {
        let a = self.nodes[e];
        let other = a.adj[d];
        let b = self.nodes[other];
        let (i, j) = (root(parent, e / 2), root(parent, other / 2));
        let mut first = std::mem::take(&mut lines[i]);
        let mut second = std::mem::take(&mut lines[j]);
        if first.points[0] == self.point(e) {
            first.reverse()
        }
        if *second.points.last().unwrap() == self.point(other) {
            second.reverse()
        }
        self.rings[a.ring].walk(&mut first.points, a.index, b.index, d, f64::MAX);
        first.points.extend_from_slice(&second.points[1..]);
        lines[i.min(j)] = first;
        parent[i.max(j)] = i.min(j);
        self.nodes[e].consume(d);
        self.nodes[other].consume(1 - d);
        open[e] = false;
        open[other] = false;
    }
    fn distance_to_open(&self, e: usize, d: usize, parent: &[usize], open: &[bool]) -> f64 {
        let mut at = e;
        let mut sum = 0.;
        for _ in 0..64 {
            let next = self.nodes[at].adj[d];
            if next == e {
                break;
            }
            sum += self.length(at, d);
            if open[next] && root(parent, e / 2) != root(parent, next / 2) {
                return sum;
            }
            at = next;
        }
        f64::MAX
    }
    fn connect(mut self, mut lines: Vec<Polyline>, dont_sort: bool) -> Vec<Polyline> {
        let mut parent: Vec<_> = (0..lines.len()).collect();
        let mut open = vec![true; self.nodes.len()];
        if !dont_sort {
            for (e, l) in self.order() {
                let b = self.nodes[e].adj[1];
                if self.nodes[e].consumed || self.nodes[b].consumed || self.skip(l) {
                    continue;
                }
                let (i, j) = (root(&parent, e / 2), root(&parent, b / 2));
                if i == j {
                    continue;
                }
                if l < self.join {
                    self.merge(&mut lines, &mut parent, &mut open, e, 1)
                } else if self.anchor > self.eps {
                    self.limited(&mut lines[i], e, 1, self.anchor);
                    self.limited(&mut lines[j], b, 0, self.anchor);
                }
            }
        }
        let mut used: Vec<_> = self.nodes.iter().map(|n| n.consumed).collect();
        for e in 0..self.nodes.len() {
            let a = self.nodes[e];
            if a.consumed || a.ring == usize::MAX {
                continue;
            }
            let i = root(&parent, e / 2);
            for (l, d) in self.options(e, &used) {
                if l > self.join {
                    break;
                }
                let b = a.adj[d];
                if root(&parent, b / 2) == i {
                    continue;
                }
                self.merge(&mut lines, &mut parent, &mut open, e, d);
                used[e] = true;
                used[b] = true;
                break;
            }
            if used[e] || self.anchor <= self.eps {
                continue;
            }
            let [prev, next] = [0, 1].map(|d| self.distance_to_open(e, d, &parent, &open));
            let [left, right] = a.free;
            let d = if prev < next && left > self.eps {
                0
            } else if next < prev && right > self.eps {
                1
            } else {
                usize::from(left <= right)
            };
            let mut limit = self.anchor;
            let other = a.adj[d];
            if self.multi > 1 && other != e {
                let end = self.point(e);
                let pts = &lines[i].points;
                let mut dir = Point::new(0, 0);
                let span = self.width * self.multi as f64;
                for j in 1..pts.len() {
                    if dir.norm_squared() >= (2. * span) * (2. * span) {
                        break;
                    }
                    dir = end - pts[if pts[0] == end { j } else { pts.len() - 1 - j }];
                }
                let v = self.point(other) - end;
                let norm = dir.norm_squared().sqrt();
                let across = if norm > 0. {
                    (dir.x as f64 / norm * v.y as f64 - dir.y as f64 / norm * v.x as f64).abs()
                } else {
                    0.
                };
                if across > self.eps && across < span {
                    limit = limit.min(self.length(e, d) - 0.5 * self.width * (1. + v.norm_squared().sqrt() / across))
                }
            }
            self.limited(&mut lines[i], e, d, limit.max(0.));
            used[e] = self.nodes[e].consumed;
        }
        lines.retain(|l| !l.points.is_empty());
        lines
    }
}
impl Fill {
    pub(super) fn finish_sweeps(
        &self,
        lines: Vec<Polyline>,
        region: &[ExPolygon],
        bounds: BoundingBox,
        params: FillParams,
    ) -> Vec<Polyline> {
        if lines.is_empty() {
            return lines;
        }
        if params.anchor_length_max < 0.05 {
            if lines.len() > 1 { chain_polylines(lines, None, self.scale) } else { lines }
        } else {
            Graph::new(&lines, region, bounds, self, params).connect(lines, params.dont_sort)
        }
    }
    pub fn connect_infill(&self, lines: Vec<Polyline>, region: &ExPolygon, params: FillParams) -> Vec<Polyline> {
        if lines.is_empty() {
            return lines;
        }
        Graph::new(&lines, region, region.extents(), self, params).connect(lines, params.dont_sort)
    }
    pub(super) fn chain_or_connect(
        &self,
        lines: Vec<Polyline>,
        region: &ExPolygon,
        params: FillParams,
    ) -> Vec<Polyline> {
        if params.anchor_length_max < 0.05 {
            if lines.len() > 1 { chain_polylines(lines, None, self.scale) } else { lines }
        } else {
            self.connect_infill(lines, region, params)
        }
    }
}
