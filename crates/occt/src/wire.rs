//! BRepLib_MakeWire, MakeFace and BRepMesh_ModelHealer for wires of straight
//! edges: which edges belong to a wire, its direction and its edges in order.
use super::*;
use std::collections::HashMap;

/// A line between two vertices. A wire can have it backwards.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Edge {
    pub ends: [usize; 2],
    pub line: [Point; 2],
    pub back: bool,
}
impl Edge {
    fn start(&self) -> usize {
        self.ends[self.back as usize]
    }
    fn end(&self) -> usize {
        self.ends[!self.back as usize]
    }
    /// From its start to its end
    fn way(&self) -> [Point; 2] {
        let [a, b] = self.line;
        if self.back { [b, a] } else { [a, b] }
    }
    fn turned(self) -> Self {
        Self { back: !self.back, ..self }
    }
}

/// gp_Vec2d::Angle without its sign
fn angle(a: Point, b: Point) -> f64 {
    let d = norm2(a).sqrt() * norm2(b).sqrt();
    let (cos, sin) = ((a[0] * b[0] + a[1] * b[1]) / d, cross(a, b) / d);
    if cos.abs() < std::f64::consts::FRAC_1_SQRT_2 {
        cos.acos()
    } else if cos > 0. {
        sin.asin().abs()
    } else {
        std::f64::consts::PI - sin.asin().abs()
    }
}

/// A line on a plane
#[derive(Clone, Copy)]
pub(crate) struct Line {
    pub from: Point,
    pub dir: Point,
    pub length: f64,
}
impl Line {
    fn at(&self, t: f64) -> Point {
        [0, 1].map(|k| self.from[k] + t * self.dir[k])
    }
    pub fn ends(&self) -> [Point; 2] {
        [self.from, self.at(self.length)]
    }
}

/// How far apart points of one vertex can be
const SAME: f64 = 1e-7;

/// Lines as the wires of a face. The first wire decides the plane.
#[derive(Default)]
pub struct Outlines {
    pub vertices: Vec<Point>,
    pub(crate) wires: Vec<Wire>,
}

pub(crate) struct Wire {
    pub edges: Vec<Edge>,
    /// Whether MakeWire saw that it is closed: it loses track of the two
    /// ends at an edge that reaches another vertex of the wire.
    closed: bool,
}

impl Outlines {
    /// Lines that do not touch the lines before them are left out.
    pub fn add(&mut self, lines: &[[Point; 2]]) {
        let cell = |p: Point, by: f64| p.map(|x| ((x + by) * 1e6).floor() as i64);
        let mut cells = HashMap::<[i64; 2], Vec<usize>>::new();
        let mut reach = HashMap::<usize, f64>::new();
        let mut edges: Vec<Edge> = vec![];
        let mut ends: Option<[usize; 2]> = None;
        let mut closed = false;
        for &line in lines {
            let find = |vertices: &[Point], cells: &HashMap<_, Vec<usize>>, reach: &HashMap<usize, f64>, p: Point| {
                let ([a, b], [c, d]) = (cell(p, -3e-7), cell(p, 3e-7));
                let near = (a..=c).flat_map(|x| (b..=d).map(move |y| [x, y])).filter_map(|c| cells.get(&c)).flatten();
                let is = |&&v: &&usize| norm2(sub(p, vertices[v])).sqrt() < *reach.get(&v).unwrap_or(&SAME);
                near.filter(is).min().copied()
            };
            let found = line.map(|p| find(&self.vertices, &cells, &reach, p));
            if !edges.is_empty() && found == [None; 2] {
                continue;
            }
            let ids = line.map(|p| {
                if let Some(v) = find(&self.vertices, &cells, &reach, p) {
                    let w = self.vertices[v];
                    let l = norm2(sub(p, w)).sqrt();
                    let at = *reach.get(&v).unwrap_or(&SAME);
                    let wide = 0.5 * (at + SAME + l);
                    if wide > at && wide > SAME {
                        let part = (wide - SAME) / l;
                        self.vertices[v] = [0, 1].map(|k| part * w[k] + (1. - part) * p[k]);
                        reach.insert(v, wide);
                    }
                    return v;
                }
                self.vertices.push(p);
                let v = self.vertices.len() - 1;
                cells.entry(cell(p, 0.)).or_default().push(v);
                v
            });
            let mut back = [false; 2];
            let mut lost = ends.is_none();
            for k in 0..2 {
                if let (Some(v), Some([first, last]), false) = (found[k], ends, lost) {
                    if v != first && v != last {
                        lost = true;
                    } else if first != last {
                        back[((v == first) == (k == 0)) as usize] = true;
                    }
                }
            }
            edges.push(Edge { ends: ids, line, back: back[1] && !back[0] });
            ends = match ends {
                _ if edges.len() == 1 || closed => Some(ids),
                Some([first, last]) if !lost => {
                    let touch = if found[1].is_some() { ids[1] } else { ids[0] };
                    let other = if ids[0] == touch { ids[1] } else { ids[0] };
                    Some(if first == touch { [other, last] } else { [first, other] })
                }
                _ => None,
            };
            closed = ends.is_some_and(|[a, b]| a == b);
        }
        self.wires.push(Wire { edges, closed });
    }
}

impl Wire {
    /// The wire through points, back to the first
    pub(crate) fn ring(points: &[Point], first: usize) -> Self {
        let n = points.len();
        let edge = |i: usize| {
            let j = (i + 1) % n;
            Edge { ends: [first + i, first + j], line: [points[i], points[j]], back: false }
        };
        Self { edges: (0..n).map(edge).collect(), closed: true }
    }

    /// Whether every vertex has an even number of edges
    fn whole(&self) -> bool {
        let mut odd = HashMap::new();
        self.edges.iter().flat_map(|e| e.ends).for_each(|v| *odd.entry(v).or_insert(false) ^= true);
        !odd.into_values().any(|x| x)
    }

    pub(crate) fn area(&self) -> f64 {
        self.edges.iter().map(|e| e.way()).map(|[a, b]| cross(a, b)).sum()
    }

    /// How BRepBuilderAPI_MakeFace turns the first wire to run to the left: by
    /// the plane (first) or by the wire (second). Nothing turns an open one.
    /// `uv` puts a line on the plane, or for -1 on its back.
    pub(crate) fn facing(&self, uv: impl Fn(f64, [Point; 2]) -> Line) -> (bool, bool) {
        if !self.whole() {
            return (false, false);
        }
        let path = self.walk(|l| uv(1., l));
        // BRepTopAdaptor_FClass2d for a point far outside
        let inside = |u: f64| {
            let way = |e: &Edge| Edge { line: uv(u, e.line).ends(), ..*e }.way();
            let ends: Vec<_> = path.iter().map(|e| way(e)[1]).collect();
            let flat = (0..2).any(|k| ends.iter().all(|p| p[k] == 0.));
            if flat || path.len() < self.edges.len().max(3) {
                return self.far_side(|l| uv(u, l).ends());
            }
            // The rounding decides when there is no area.
            let mut area = 0.;
            let mut last = ends[ends.len() - 2];
            for p in std::iter::once(way(&path[0])[0]).chain(ends[..ends.len() - 1].iter().copied()) {
                area += (p[0] - last[0]) * (p[1] + last[1]) * 0.5;
                last = p;
            }
            area >= 0.
        };
        let flipped = self.closed && inside(1.);
        (flipped, inside(if flipped { -1. } else { 1. }))
    }

    /// The edges that BRepTools_WireExplorer visits. At a vertex
    /// with a choice it takes the sharpest turn.
    fn walk(&self, uv: impl Fn([Point; 2]) -> Line) -> Vec<Edge> {
        let mut out = HashMap::<usize, Vec<Edge>>::new();
        for &e in &self.edges {
            out.entry(e.start()).or_default().push(e);
        }
        // From one end of an edge to the next point on it
        let way = |e: &Edge, end: bool| {
            let line = uv(e.line);
            let forward = end == e.back;
            let from = line.at(if forward { 0. } else { line.length });
            let step = line.length / 1000.;
            let mut t = if forward { 0. } else { line.length };
            loop {
                t += if forward { step } else { -step };
                if !(0. ..=line.length).contains(&t) {
                    return sub(line.at(t.clamp(0., line.length)), from);
                }
                let way = sub(line.at(t), from);
                if way.iter().any(|d| d.abs() >= 2. * SAME) {
                    return way;
                }
            }
        };
        let mut edge = self.edges[0];
        out.entry(edge.start()).and_modify(|l| _ = l.remove(0));
        let mut path = vec![edge];
        loop {
            let Some(list) = out.get_mut(&edge.end()) else { return path };
            let back = way(&edge, true);
            // The last one of equals
            let angles = list.iter().map(|e| angle(way(e, false), back)).enumerate();
            let Some((next, _)) = angles.reduce(|a, b| if b.1 <= a.1 { b } else { a }) else { return path };
            edge = list.remove(next);
            path.push(edge);
        }
    }

    /// BRepClass_FaceClassifier for a point far outside: whether the first
    /// edge on the way to the wire has it on the left, or nothing is there.
    fn far_side(&self, uv: impl Fn([Point; 2]) -> [Point; 2]) -> bool {
        let edges: Vec<_> = self.edges.iter().map(|e| (e.back, uv(e.line))).collect();
        let reach = |k: usize, by: fn(f64, f64) -> f64| edges.iter().flat_map(|(_, l)| l).map(|p| p[k]).fold(0., by);
        let from = [0, 1].map(|k| 2. * reach(k, f64::min) - reach(k, f64::max));
        let mut left = None;
        for &(_, [a, b]) in &edges {
            for (probe, t) in [0.123, 0.3341, 0.5452].into_iter().enumerate() {
                let ray = sub([0, 1].map(|k| t * a[k] + (1. - t) * b[k]), from);
                let length = norm2(ray).sqrt();
                let edge = sub(b, a);
                let along = (cross(edge, ray) / (norm2(edge).sqrt() * length)).abs() < 0.001;
                let on = |p: Point| (cross(sub(p, from), ray) / length).abs() <= 1e-9;
                if along && probe < 2 || on(a) || on(b) {
                    continue;
                }
                let mut first = (f64::MAX, false);
                for &(back, [a, b]) in &edges {
                    let edge = sub(b, a);
                    let turn = cross(ray, edge);
                    let place = cross(sub(a, from), ray) / turn;
                    let way = cross(sub(a, from), edge) / turn;
                    // The last one of equals
                    if (0. ..=1.).contains(&place) && way <= first.0 {
                        let end = place.min(1. - place) * norm2(edge).sqrt() < SAME;
                        first = (way, end);
                        left = Some((turn > 0.) != back);
                    }
                }
                // An end says little: try another way.
                if first.0 < f64::MAX && !first.1 {
                    return left == Some(true);
                }
            }
        }
        left.unwrap_or(true)
    }

    pub(crate) fn reverse(&mut self) {
        self.edges.reverse();
        self.edges.iter_mut().for_each(|e| *e = e.turned());
    }

    /// ShapeAnalysis_WireOrder
    pub(crate) fn sort(&mut self, vertices: &[Point]) {
        let edges = &self.edges;
        if edges.windows(2).all(|e| e[0].end() == e[1].start()) {
            return;
        }
        let far = |a: usize, b: usize| norm2(sub(vertices[a], vertices[b]));
        const SMALL: f64 = SAME * SAME;
        let mut rest: Vec<_> = edges[1..].to_vec();
        let mut chain = std::collections::VecDeque::from([edges[0]]);
        let mut loops = vec![];
        while !rest.is_empty() {
            let (head, tail) = (chain[0].start(), chain[chain.len() - 1].end());
            // 0: after the chain, 1: before it, 2 and 3: the same backwards
            let mut best = (f64::MAX, 3, 0);
            for (i, e) in rest.iter().enumerate() {
                let (after, before) =
                    ([far(tail, e.start()), far(tail, e.end())], [far(head, e.end()), far(head, e.start())]);
                let after = if after[0] <= after[1] { (after[0], 0) } else { (after[1], 2) };
                let before = if before[0] <= before[1] { (before[0], 1) } else { (before[1], 3) };
                let near = (after.0 - before.0).abs() < SMALL;
                let (d, kind) =
                    if if near { after.1 < before.1 } else { after.0 <= before.0 } { after } else { before };
                if (best.0 > SMALL || kind < best.1) && (d < best.0 || (d == best.0 || d < SMALL) && kind < best.1) {
                    best = (d, kind, i);
                }
            }
            let (d, kind, i) = best;
            let edge = rest.remove(i);
            if d <= f64::MIN_POSITIVE || d < far(head, tail) {
                match kind {
                    0 => chain.push_back(edge),
                    1 => chain.push_front(edge),
                    2 => chain.push_back(edge.turned()),
                    _ => chain.push_front(edge.turned()),
                }
            } else {
                loops.push(std::mem::replace(&mut chain, [edge].into()));
            }
        }
        loops.push(chain);
        let mut main: Vec<_> = loops.remove(0).into();
        while !loops.is_empty() {
            // Distance, loop, its first edge, place in the main loop, same direction
            let mut best = (f64::MAX, 0, 0, 0, true);
            for (l, other) in loops.iter().enumerate() {
                let mut nearest = (f64::MAX, 0, 0, 0, true);
                for c in 0..other.len() {
                    let (first, last) = (other[c].start(), other[(c + other.len() - 1) % other.len()].end());
                    let mut place = (f64::MAX, 0, true);
                    for m in 0..main.len() {
                        if place.0 == 0. {
                            break;
                        }
                        let (from, to) = (main[m].end(), main[(m + 1) % main.len()].start());
                        let direct = far(first, from) + far(last, to);
                        let reverse = far(first, to) + far(last, from);
                        let same = direct < SMALL || direct < 2. * reverse;
                        let d = if same { direct } else { reverse };
                        if d < place.0 && place.0 - d > SMALL {
                            place = (d, m, same || direct <= reverse);
                        }
                    }
                    if place.0 < nearest.0 && nearest.0 - place.0 > SMALL {
                        nearest = (place.0, l, c, place.1, place.2);
                    }
                }
                if nearest.0 < best.0 && best.0 - nearest.0 > SMALL {
                    best = nearest;
                }
            }
            let (_, l, c, m, same) = best;
            let mut other: Vec<_> = loops.remove(l).into();
            other.rotate_left(c);
            main.splice(m + 1..m + 1, other.into_iter().map(|e| if same { e } else { e.turned() }));
        }
        self.edges = main;
    }

    /// `fixFaceBoundaries`: an edge takes the nearest ends of its neighbours.
    /// False for a wire with a gap.
    pub(crate) fn heal(&self, uv: &mut [[Point; 2]], vertices: &[Point]) -> bool {
        let n = uv.len();
        let joined = |a: usize, b: usize| {
            let (a, b) = (self.edges[a].ends, self.edges[b].ends);
            a.iter().any(|&a| b.iter().any(|&b| a == b || norm2(sub(vertices[a], vertices[b])) < 4. * SAME * SAME))
        };
        let nearer = |p: Point, [a, b]: [Point; 2]| {
            let (d, e) = (norm2(sub(p, a)), norm2(sub(p, b)));
            if d < e { (d, 0) } else { (e, 1) }
        };
        // The end of the first edge that is nearest to an end of the second
        let nearest = |a: [Point; 2], b: [Point; 2]| {
            let [(d, i), (e, j)] = a.map(|p| nearer(p, b));
            if d - e < f64::MIN_POSITIVE { (d, 0, i) } else { (e, 1, j) }
        };
        let mut whole = true;
        for c in 0..n {
            let (prev, next) = ((c + n - 1) % n, (c + 1) % n);
            if !joined(c, next) || !joined(prev, c) {
                whole = false;
                continue;
            }
            if prev == c {
                uv[c][0] = uv[c][1];
                continue;
            }
            let (d, p, at) = nearest(uv[prev], uv[c]);
            if prev == next {
                uv[next][1 - p] = uv[c][1 - at];
                uv[prev][p] = uv[c][at];
                continue;
            }
            let (e, q, to) = nearest(uv[next], uv[c]);
            let (first, second) = ((at, prev, p), (to, next, q));
            let ((k, a, i), (mut l, b, mut j)) =
                if d - e > f64::MIN_POSITIVE { (second, first) } else { (first, second) };
            if l == k {
                l = 1 - k;
                j = nearer(uv[c][l], uv[b]).1;
            }
            uv[c][k] = uv[a][i];
            uv[c][l] = uv[b][j];
        }
        whole
    }
}
