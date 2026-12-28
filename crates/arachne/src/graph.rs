//! SkeletalTrapezoidation.cpp and SkeletalTrapezoidationGraph.cpp.
//! During construction the C++ lists grow at the front. Compact once, in
//! list order, after collapsing short edges. Subsequent insertions append.
use orca_geometry::{Line, Point, Polygon};
use orca_voronoi::{
    BvError, Diagram, EdgeId,
    slicer::{self, Segment},
};

#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub p: Point,
    pub radius: i64,
    pub incident: usize,
    pub count: i64,
    pub ratio: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub prev: Option<usize>,
    pub next: Option<usize>,
    pub twin: usize,
    pub rib: bool,
    pub central: bool,
    pub transition: bool,
}
#[derive(Default, Debug)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}
fn point([x, y]: [i64; 2]) -> Point {
    Point::new(x, y)
}
fn coords(p: Point) -> [i64; 2] {
    [p.x, p.y]
}
fn norm(p: Point) -> i64 {
    ((p.x * p.x + p.y * p.y) as f64).sqrt() as i64
}
fn fraction(p: Point, n: i64, d: i64) -> Point {
    Point::new(p.x * n / d, p.y * n / d)
}
fn point_bisector(a: Point, b: Point, left: Point, right: Point, step: i64, angle: f64) -> Vec<Point> {
    let mid = fraction(left + right, 1, 2);
    let axis = (right - left).rotate_90_degree_ccw();
    let len = norm(axis);
    if len == 0 {
        return vec![a, b];
    }
    let project = |p: Point| {
        let v = p - mid;
        (v.x * axis.x + v.y * axis.y) / len
    };
    let (start, end) = (project(a), project(b));
    let dir = if start > end { -1 } else { 1 };
    let bound = (0.5 / ((std::f64::consts::PI - angle) * 0.5).tan()) as f32;
    let mark = (len as f32 * bound) as i64;
    let mut marks = [-mark * dir, mark * dir].map(|x| (x * dir > start * dir).then_some(x));
    let mut result = vec![a];
    let mut count = (norm(b - a) + step / 2) / step;
    count += count % 2;
    for i in 1..count {
        let p = a + fraction(b - a, i, count);
        for m in &mut marks {
            if m.is_some_and(|x| x * dir < project(p) * dir) {
                result.push(mid + fraction(axis, m.take().unwrap(), len))
            }
        }
        result.push(p)
    }
    if let Some(x) = marks[1]
        && x * dir < end * dir
    {
        result.push(mid + fraction(axis, x, len))
    }
    result.push(b);
    result
}
struct Builder<'a> {
    d: &'a Diagram,
    segments: &'a [Segment],
    step: i64,
    angle: f64,
    vertices: Vec<Option<usize>>,
    twins: Vec<Option<usize>>,
    graph: Graph,
}
impl Builder<'_> {
    fn discretize(&self, id: EdgeId, a: Point, b: Point) -> Vec<Point> {
        let e = self.d.edge(id).unwrap();
        let [l, r] = [e, self.d.edge(e.twin().unwrap()).unwrap()].map(|h| self.d.cell(h.cell().unwrap()).unwrap());
        if e.is_secondary() {
            return vec![a, b];
        }
        match [l, r].map(|c| slicer::source_point(c, self.segments)) {
            [None, None] => vec![a, b],
            [Some(x), Some(y)] => point_bisector(a, b, point(x), point(y), self.step, self.angle),
            [Some(p), None] | [None, Some(p)] => {
                let seg = slicer::source_segment(if l.contains_segment() { l } else { r }, self.segments).unwrap();
                slicer::discretize_parabola(p, seg, coords(a), coords(b), self.step, self.angle as f32)
                    .into_iter()
                    .map(point)
                    .collect()
            }
        }
    }
    fn transfer(&mut self, id: EdgeId, mut prev: Option<usize>, source: Line) -> usize {
        let e = self.d.edge(id).unwrap();
        let twin = e.twin().unwrap();
        let [a, b] = [e.vertex0().unwrap(), self.d.edge_get_vertex1(id).unwrap().unwrap()];
        if let Some(mut other) = self.twins[twin.usize()] {
            let g = &mut self.graph;
            loop {
                let t = g.edges[other];
                let i = g.add_edge(t.to, t.from, prev, false);
                g.pair(i, other);
                if Some(t.from) == self.vertices[b.usize()] {
                    return i;
                }
                let Some(next) = t.prev.and_then(|p| g.edges[g.edges[p].twin].prev) else { return i };
                prev = Some(g.rib(i, source));
                other = next;
            }
        }
        let [start, end] = [a, b].map(|v| point(slicer::to_point(self.d.vertex(v).unwrap())));
        let samples = self.discretize(id, start, end);
        let g = &mut self.graph;
        let mut from = if let Some(p) = prev {
            g.edges[p].to
        } else {
            *self.vertices[a.usize()].get_or_insert_with(|| g.add_node(source.a))
        };
        for &p in &samples[1..samples.len() - 1] {
            let to = g.add_node(p);
            let i = g.add_edge(from, to, prev, false);
            prev = Some(g.rib(i, source));
            from = to;
        }
        let to = *self.vertices[b.usize()].get_or_insert_with(|| g.add_node(end));
        let i = g.add_edge(from, to, prev, false);
        self.twins[id.usize()] = Some(i);
        i
    }
}
impl Graph {
    pub fn construct(polys: &[Polygon], step: i64, angle: f64) -> Result<Self, BvError> {
        let mut segments = Vec::new();
        let mut next = Vec::new();
        let mut prev = Vec::new();
        for poly in polys {
            let n = poly.points.len();
            let base = segments.len();
            for (i, a) in poly.points.iter().enumerate() {
                let b = poly.points[(i + 1) % n];
                segments.push([a.x, a.y, b.x, b.y]);
                next.push(base + (i + 1) % n);
                prev.push(base + (i + n - 1) % n);
            }
        }
        let checked = slicer::construct_checked(&segments)?;
        if checked.issue.is_some() {
            return Ok(Self::default());
        }
        let d = &checked.diagram;
        let mut build = Builder {
            d,
            segments: &segments,
            step,
            angle,
            vertices: vec![None; d.num_vertices()],
            twins: vec![None; d.edges().len()],
            graph: Self::default(),
        };
        for cell in d.cells() {
            if cell.is_degenerate() {
                continue;
            }
            let (range, source) = if let Some(i) = slicer::source_point_index(cell, &next) {
                let [x, y, u, v] = segments[i];
                let [px, py, ..] = segments[prev[i]];
                let p = Point::new(x, y);
                (slicer::point_cell_range(d, cell, &segments, [px, py], [u, v]), Line::new(p, p))
            } else {
                let [x, y, u, v] = segments[cell.source_index().usize()];
                (slicer::segment_cell_range(d, cell, &segments), Line::new(Point::new(u, v), Point::new(x, y)))
            };
            let Some((mut id, last)) = range else { continue };
            let mut previous = None;
            loop {
                let i = build.transfer(id, previous, source);
                if previous.is_none() {
                    let a = build.graph.edges[i].from;
                    build.graph.nodes[a].radius = 0
                }
                if id == last {
                    let b = build.graph.edges[i].to;
                    build.graph.nodes[b].p = source.b;
                    build.graph.nodes[b].radius = 0;
                    break;
                }
                previous = Some(build.graph.rib(i, source));
                id = d.edge(id)?.next()?;
            }
        }
        build.graph.collapse();
        Ok(build.graph)
    }
    fn add_node(&mut self, p: Point) -> usize {
        self.nodes.push(Node { p, count: -1, ratio: 0., radius: -1, incident: usize::MAX });
        self.nodes.len() - 1
    }
    fn add_edge(&mut self, from: usize, to: usize, prev: Option<usize>, rib: bool) -> usize {
        let i = self.edges.len();
        self.edges.push(Edge { from, to, prev, next: None, twin: usize::MAX, rib, central: false, transition: false });
        if let Some(p) = prev {
            self.edges[p].next = Some(i)
        }
        if !rib {
            self.nodes[from].incident = i
        }
        i
    }
    fn pair(&mut self, i: usize, j: usize) {
        self.edges[i].twin = j;
        self.edges[j].twin = i
    }
    fn rib(&mut self, edge: usize, source: Line) -> usize {
        let a = self.edges[edge].to;
        let p = self.nodes[a].p;
        let q = source.closest(p, true).1;
        self.nodes[a].radius = norm(p - q);
        let b = self.add_node(q);
        self.nodes[b].radius = 0;
        let out = self.add_edge(a, b, Some(edge), true);
        let back = self.add_edge(b, a, None, true);
        self.pair(out, back);
        self.nodes[b].incident = back;
        back
    }
    fn collapse(&mut self) {
        let n = self.nodes.len();
        let mut seen = vec![false; n];
        for i in (0..self.edges.len()).rev() {
            let e = self.edges[i];
            if e.prev.is_some() {
                continue;
            }
            if std::mem::replace(&mut seen[e.from], true) {
                let node = self.nodes.len();
                self.nodes.push(Node { incident: i, ..self.nodes[e.from] });
                self.edges[i].from = node;
                self.edges[e.twin].to = node;
            }
        }
        let mut dead = vec![false; self.edges.len()];
        let mut removed = vec![false; self.nodes.len()];
        let close = |a: Point, b: Point| {
            let p = a - b;
            p.x.abs() <= 5 && p.y.abs() <= 5 && p.x * p.x + p.y * p.y <= 25
        };
        for i in (0..self.edges.len()).rev() {
            if dead[i] || self.edges[i].prev.is_some() {
                continue;
            }
            let m = self.edges[i].next.unwrap();
            let mut j = m;
            while let Some(k) = self.edges[j].next {
                j = k
            }
            let mid = self.edges[m];
            if m != j && close(self.nodes[mid.from].p, self.nodes[mid.to].p) {
                let mut k = Some(j);
                while let Some(h) = k {
                    if h == mid.twin {
                        break;
                    }
                    self.edges[h].from = mid.from;
                    let t = self.edges[h].twin;
                    self.edges[t].to = mid.from;
                    k = self.edges[t].next;
                }
                if self.nodes[mid.from].incident == m {
                    self.nodes[mid.from].incident = self.edges[mid.twin].next.unwrap_or(self.edges[i].twin)
                }
                removed[mid.to] = true;
                for h in [m, mid.twin] {
                    let e = self.edges[h];
                    self.edges[e.prev.unwrap()].next = e.next;
                    self.edges[e.next.unwrap()].prev = e.prev;
                    dead[h] = true;
                }
            }
            let (a, b) = (self.edges[i], self.edges[j]);
            if close(self.nodes[a.from].p, self.nodes[b.to].p) && close(self.nodes[a.to].p, self.nodes[b.from].p) {
                self.edges[a.twin].to = b.to;
                self.nodes[b.to].incident = b.twin;
                if self.nodes[b.from].incident == j {
                    self.nodes[b.from].incident = self.edges[b.twin].next.unwrap_or(self.edges[b.prev.unwrap()].twin)
                }
                removed[a.from] = true;
                self.pair(a.twin, b.twin);
                dead[i] = true;
                dead[j] = true;
            }
        }
        let mut node_ids = vec![0; self.nodes.len()];
        let mut edge_ids = vec![0; self.edges.len()];
        self.nodes = (0..n)
            .rev()
            .chain(n..self.nodes.len())
            .filter(|&i| !removed[i])
            .enumerate()
            .map(|(id, i)| {
                node_ids[i] = id;
                self.nodes[i]
            })
            .collect();
        self.edges = (0..self.edges.len())
            .rev()
            .filter(|&i| !dead[i])
            .enumerate()
            .map(|(id, i)| {
                edge_ids[i] = id;
                self.edges[i]
            })
            .collect();
        for v in &mut self.nodes {
            v.incident = edge_ids[v.incident]
        }
        for (i, e) in self.edges.iter_mut().enumerate() {
            e.from = node_ids[e.from];
            e.to = node_ids[e.to];
            e.twin = edge_ids[e.twin];
            e.prev = e.prev.map(|j| edge_ids[j]);
            e.next = e.next.map(|j| edge_ids[j]);
            if e.prev.is_none() {
                self.nodes[e.from].incident = i
            }
        }
    }
}
mod segments;
mod transitions;
