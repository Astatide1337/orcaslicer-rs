//! MMU_Graph. Borders are directed and carry a material. Interior edges
//! can be followed once in each direction, by different faces.
use super::*;
use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

type Pos = [f64; 2];
fn unit([x, y]: Pos, [u, v]: Pos) -> Pos {
    let (x, y) = (x - u, y - v);
    let l = (x * x + y * y).sqrt();
    if l == 0. {
        return [0., 0.];
    }
    [x / l, y / l]
}
fn angle(a: Pos, b: Pos, c: Pos) -> f64 {
    let [x, y] = unit(a, b);
    let [u, v] = unit(c, b);
    let theta = (x * u + y * v).clamp(-1., 1.).acos();
    if u * y - v * x < 0. { TAU - theta } else { theta }
}
#[derive(Clone, Copy)]
struct Arc {
    to: usize,
    color: Option<usize>,
    used: bool,
}
struct Graph {
    points: Vec<Pos>,
    edges: Vec<Vec<Arc>>,
    border: usize,
}
impl Graph {
    fn add(&mut self, a: usize, b: usize) {
        if a == b || self.edges[a].iter().any(|e| e.to == b) || self.edges[b].iter().any(|e| e.to == a) {
            return;
        }
        self.edges[a].push(Arc { to: b, color: None, used: false });
        self.edges[b].push(Arc { to: a, color: None, used: false });
    }
    fn remove(&mut self, a: usize, b: usize) {
        self.edges[a].retain(|e| e.to != b);
        self.edges[b].retain(|e| e.to != a);
    }
    fn prune(&mut self) {
        let mut q: VecDeque<_> = (self.border..self.edges.len()).filter(|&i| self.edges[i].len() == 1).collect();
        while let Some(i) = q.pop_front() {
            if let Some(e) = self.edges[i].first() {
                let j = e.to;
                self.remove(i, j);
                if j >= self.border && self.edges[j].len() == 1 {
                    q.push_back(j)
                }
            }
        }
    }
    fn chain_length(&self, mut a: usize, mut b: usize) -> f64 {
        let mut total = 0.;
        for _ in 0..self.points.len() {
            let [x, y] = self.points[a];
            let [u, v] = self.points[b];
            total += ((x - u).powi(2) + (y - v).powi(2)).sqrt();
            if self.edges[b].len() != 2 {
                break;
            }
            let Some(next) = self.edges[b].iter().find(|e| e.color.is_none() && e.to != a) else { break };
            if (angle(self.points[a], self.points[b], self.points[next.to]) - PI).abs() >= PI / 12. {
                break;
            }
            (a, b) = (b, next.to);
        }
        total
    }
    fn faces(&mut self, states: usize) -> Vec<Vec<ExPolygon>> {
        let mut out = vec![vec![]; states];
        for start in 0..self.border {
            let first = self.edges[start][0];
            if first.used {
                continue;
            }
            let color = first.color.unwrap();
            let mut path = vec![];
            let (mut a, mut j) = (start, 0);
            loop {
                self.edges[a][j].used = true;
                path.push((a, j));
                let b = self.edges[a][j].to;
                let next = self.edges[b]
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| {
                        !e.used && self.points[e.to] != self.points[a] && e.color.is_none_or(|c| c == color)
                    })
                    .map(|(idx, e)| (idx, angle(self.points[a], self.points[b], self.points[e.to])))
                    .min_by(|x, y| x.1.total_cmp(&y.1));
                let Some((idx, _)) = next else { break };
                (a, j) = (b, idx);
            }
            let mut poly = Polygon::new(
                path.iter()
                    .map(|&(i, _)| {
                        let [x, y] = self.points[i];
                        Point::rounded(x, y)
                    })
                    .collect(),
            );
            let mut retry = false;
            while path.len() >= 2 {
                if poly.is_valid() && poly.is_counter_clockwise() && (!retry || !self_intersects(&poly)) {
                    out[color].push(ExPolygon { contour: poly, holes: vec![] });
                    break;
                }
                if retry {
                    poly.points.pop();
                }
                retry = true;
                let (i, j) = path.pop().unwrap();
                self.edges[i][j].used = false;
            }
        }
        out
    }
}
fn self_intersects(poly: &Polygon) -> bool {
    let lines: Vec<_> = poly.lines().collect();
    lines
        .iter()
        .enumerate()
        .any(|(i, l)| (i + 2..lines.len() - usize::from(i == 0)).any(|j| l.intersection(lines[j]).is_some()))
}

pub(super) fn partition(rings: &[Vec<Colored>], states: usize, scale: Scale) -> Vec<Vec<ExPolygon>> {
    let lines: Vec<_> = rings.iter().flatten().copied().collect();
    let segments: Vec<_> = lines.iter().map(|c| [c.line.a.x, c.line.a.y, c.line.b.x, c.line.b.y]).collect();
    let Ok(checked) = orca_voronoi::slicer::construct_checked(&segments) else { return vec![vec![]; states] };
    let vd = checked.diagram;
    let eps = scale.scaled_epsilon();
    let pts: Vec<_> = lines.iter().map(|c| c.line.a).collect();
    let border = pts.len();
    let mut bounds = BoundingBox::from_points(&pts, false);
    bounds.offset(eps);
    let mut points: Vec<_> = pts.iter().map(|p| [p.x as f64, p.y as f64]).collect();
    let mut contour = ClosestPointInRadiusLookup::new((3. * eps) as Coord);
    let mut nodes = ClosestPointInRadiusLookup::new(eps as Coord);
    for (i, &p) in pts.iter().enumerate() {
        contour.insert(i, p)
    }
    let ids: Vec<_> = vd
        .vertices()
        .iter()
        .map(|v| {
            let p = Point::new(v.x() as Coord, v.y() as Coord);
            if !bounds.contains(p) {
                return None;
            }
            if let Some((i, _)) = contour.find(p) {
                return Some(i);
            }
            if nodes.find(p).is_some_and(|(_, d)| d < (eps / 10.).powi(2)) {
                for (i, _) in nodes.find_all(p) {
                    if (points[i][0] - v.x()).powi(2) + (points[i][1] - v.y()).powi(2) <= EPSILON.powi(2) {
                        return Some(i);
                    }
                }
            }
            nodes.insert(points.len(), Point::rounded(v.x(), v.y()));
            points.push([v.x(), v.y()]);
            Some(points.len() - 1)
        })
        .collect();
    let mut graph = Graph { edges: vec![vec![]; points.len()], points, border };
    let mut prev = vec![];
    let mut ring_idx = vec![];
    let mut force = vec![];
    for (r, ring) in rings.iter().enumerate() {
        let base = prev.len();
        force.push(ring.iter().all(|c| c.color == ring[0].color));
        for (i, c) in ring.iter().enumerate() {
            prev.push(base + (i + ring.len() - 1) % ring.len());
            ring_idx.push(r);
            graph.edges[base + i].push(Arc { to: base + (i + 1) % ring.len(), color: Some(c.color), used: false });
        }
    }
    let mut clip = bounds;
    clip.offset(scale.scale(10.) - eps);
    let extent = clip.size();
    let dim = extent.x.max(extent.y) as f64;
    let trunc = |[x, y]: Pos| Point::new(x as Coord, y as Coord);
    let inside = |i: usize, p: Point| {
        let a = lines[prev[i]].line;
        let b = lines[i].line;
        let normal = |v: Point| {
            let len = v.norm_squared().sqrt();
            if len == 0. {
                return [0., 0.];
            }
            [-v.y as f64 / len, v.x as f64 / len]
        };
        let [x, y] = normal(a.vector());
        let [u, v] = normal(b.vector());
        let q = p - b.a;
        (x + u) * q.x as f64 + (y + v) * q.y as f64 > 0.
    };
    let mut interior = vec![];
    for e in vd.edges() {
        let twin = vd.edge(e.twin().unwrap()).unwrap();
        let [c, d] = [e, twin].map(|h| vd.cell(h.cell().unwrap()).unwrap());
        let [i, j] = [c, d].map(|s| s.source_index().usize());
        if i > j {
            continue;
        }
        let [va, vb] = [e, twin].map(|h| h.vertex0().map(|v| v.usize()));
        let [a, b] = [va, vb].map(|v| v.and_then(|v| ids[v]));
        let pos = |v: usize| {
            let p = &vd.vertices()[v];
            [p.x(), p.y()]
        };
        let endpoint = |i: usize, p: Point| {
            let l = lines[i].line;
            if (p - l.a).norm_squared() < (p - l.b).norm_squared() { i } else { graph.edges[i][0].to }
        };
        let intersect = |i: usize, l: Line| {
            let mut edge = lines[i].line;
            edge.extend(15. * eps);
            edge.intersection(l).map(|p| endpoint(i, p))
        };
        let (Some(va), Some(vb)) = (va, vb) else {
            let (Some(id), Some(vertex)) = (a.or(b), va.or(vb)) else { continue };
            let dir = if c.contains_segment() || d.contains_segment() {
                let v = lines[if c.contains_segment() { i } else { j }].line.vector();
                Point::new(v.y, -v.x)
            } else {
                let [p, q] = [c, d].map(|cell| {
                    let [x, y] = orca_voronoi::slicer::source_point(cell, &segments).unwrap();
                    Point::new(x, y)
                });
                if va.is_none() { p - q } else { q - p }.rotate_90_degree_ccw()
            };
            let [x, y] = pos(vertex);
            let k = dim / dir.x.abs().max(dir.y.abs()) as f64;
            let mut ray = Line::new(trunc([x, y]), trunc([x + k * dir.x as f64, y + k * dir.y as f64]));
            if va.is_none() {
                std::mem::swap(&mut ray.a, &mut ray.b)
            }
            if let Some(to) = intersect(i, ray) {
                graph.add(id, to)
            }
            continue;
        };
        if a == b || a.is_some_and(|x| x < border) && b.is_some_and(|x| x < border) {
            continue;
        }
        let (mut p, mut q) = (pos(va), pos(vb));
        if clip.contains(trunc(p)) != clip.contains(trunc(q)) {
            let [x, y] = unit(q, p);
            let l = extent.norm_squared().sqrt();
            if clip.contains(trunc(p)) { q = [p[0] + x * l, p[1] + y * l] } else { p = [q[0] - x * l, q[1] - y * l] }
        }
        let edge = Line::new(trunc(p), trunc(q));
        let (Some(a), Some(b)) = (a, b) else {
            if let Some(id) = a.or(b).filter(|&x| x >= border)
                && let Some(to) = intersect(j, edge).or_else(|| intersect(i, edge))
            {
                graph.add(id, to)
            }
            continue;
        };
        if a < border || b < border {
            let r = ring_idx[i];
            let (near, far) = if a < border { (edge.a, edge.b) } else { (edge.b, edge.a) };
            let k = endpoint(i, near);
            if (force[r] || lines[prev[k]].color != lines[k].color) && inside(k, far) {
                graph.add(a, b);
                force[r] = false;
            }
        } else if let Some(k) = intersect(i, edge) {
            if lines[prev[k]].color != lines[k].color {
                for v in [a, b] {
                    if inside(k, trunc(graph.points[v])) {
                        graph.add(v, k)
                    }
                }
            }
        } else {
            interior.push((a, b))
        }
    }
    for (a, b) in interior {
        graph.add(a, b)
    }
    graph.prune();
    // get_segments starts at the first change and visits the wraparound last.
    // For a single-color ring it returns just the segment starting at zero.
    let mut base = 0;
    for ring in rings {
        let mut changes = (1..ring.len()).filter(|&i| ring[i].color != ring[i - 1].color).peekable();
        let wrap = changes.peek().is_none() || ring[0].color != ring.last().unwrap().color;
        for local in changes.chain(wrap.then_some(0)) {
            let i = base + local;
            if graph.edges[i].len() < 3 {
                continue;
            }
            let mut lengths: Vec<_> = graph.edges[i][1..].iter().map(|e| (e.to, graph.chain_length(i, e.to))).collect();
            lengths.sort_by(|a, b| b.1.total_cmp(&a.1));
            for &(j, _) in &lengths[1..] {
                graph.remove(i, j)
            }
        }
        base += ring.len();
    }
    graph.prune();
    let mut faces = graph.faces(states);
    if rings.len() <= 64 {
        for f in &mut faces {
            if f.len() > 1 {
                *f = union_ex(f)
            }
        }
    }
    faces
}
