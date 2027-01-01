//! BRepMesh_Delaun with its data structure and its collections, step by step.
//! The order in which the maps give out their items decides which triangles result.
//! Derived from Open CASCADE Technology 8.0.1, © OPEN CASCADE SAS, LGPL-2.1 with the Open CASCADE exception.
//!
//! `None` stands for the exceptions of the original, after which a face has no triangles.
use super::{EPS, Face, Point, cross, norm2, sub};
use orca_clipper2::cxx_sort::{make_heap_by, pop_heap_by};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI},
};

/// `Precision::Angular`
const ANGULAR: f64 = 1e-12;
const NIL: u32 = u32::MAX;

/// NCollection_DataMap: the newest item comes first in its bucket.
struct Chains<V> {
    heads: Vec<u32>,
    nodes: Vec<(usize, V, u32)>,
    len: usize,
}
impl<V: Copy> Chains<V> {
    fn new() -> Self {
        Self { heads: vec![], nodes: vec![], len: 0 }
    }
    fn find(&self, key: usize) -> Option<usize> {
        let mut i = *self.heads.get(key % self.heads.len().max(1))?;
        while i != NIL {
            if self.nodes[i as usize].0 == key {
                return Some(i as usize);
            }
            i = self.nodes[i as usize].2;
        }
        None
    }
    /// Makes room for one more item.
    fn grow(&mut self) {
        if self.len > self.heads.len() || self.heads.is_empty() {
            let size = [101, 1009, 2003, 5003, 10007, 20011, 37003, 57037, 65003, 100019, 209953, 472393, 995329]
                .into_iter()
                .find(|&n| n > self.len)
                .unwrap_or(self.len + 1);
            for head in std::mem::replace(&mut self.heads, vec![NIL; size]) {
                let mut i = head;
                while i != NIL {
                    let node = &mut self.nodes[i as usize];
                    let to = &mut self.heads[node.0 % size];
                    (i, node.2, *to) = (node.2, *to, i);
                }
            }
        }
    }
    fn add(&mut self, key: usize, value: V) {
        let to = key % self.heads.len();
        self.nodes.push((key, value, self.heads[to]));
        self.heads[to] = self.nodes.len() as u32 - 1;
        self.len += 1;
    }
    fn remove(&mut self, key: usize) {
        let Some(at) = self.find(key) else { return };
        let next = self.nodes[at].2;
        let bucket = key % self.heads.len();
        let mut i = self.heads[bucket];
        if i == at as u32 {
            self.heads[bucket] = next;
        } else {
            while self.nodes[i as usize].2 != at as u32 {
                i = self.nodes[i as usize].2;
            }
            self.nodes[i as usize].2 = next;
        }
        self.len -= 1;
    }
    /// Keeps the number of buckets.
    fn clear(&mut self) {
        self.heads.fill(NIL);
        self.nodes.clear();
        self.len = 0;
    }
    fn items(&self) -> Vec<(usize, V)> {
        let mut out = Vec::with_capacity(self.len);
        for &head in &self.heads {
            let mut i = head;
            while i != NIL {
                let (key, value, next) = self.nodes[i as usize];
                out.push((key, value));
                i = next;
            }
        }
        out
    }
}

/// IMeshData::MapOfIntegerInteger
type Loop = Chains<bool>;
impl Loop {
    /// Whether the key is new.
    fn bind(&mut self, key: usize, value: bool) -> bool {
        self.grow();
        if let Some(i) = self.find(key) {
            self.nodes[i].1 = value;
            return false;
        }
        self.add(key, value);
        true
    }
}

/// TColStd_PackedMapOfInteger: 32 numbers in one item, the lowest first.
struct Packed(Chains<u32>);
impl Packed {
    fn new() -> Self {
        Self(Chains::new())
    }
    fn add(&mut self, id: usize) {
        self.0.grow();
        match self.0.find(id / 32) {
            Some(i) => self.0.nodes[i].1 |= 1 << (id % 32),
            None => self.0.add(id / 32, 1 << (id % 32)),
        }
    }
    fn remove(&mut self, id: usize) {
        if let Some(i) = self.0.find(id / 32) {
            self.0.nodes[i].1 &= !(1 << (id % 32));
            if self.0.nodes[i].1 == 0 {
                self.0.remove(id / 32);
            }
        }
    }
    fn items(&self) -> Vec<usize> {
        let bits = |(key, bits): (usize, u32)| (0..32).filter(move |b| bits >> b & 1 == 1).map(move |b| key * 32 + b);
        self.0.items().into_iter().flat_map(bits).collect()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Free,
    Frontier,
    Fixed,
    Deleted,
}

#[derive(Clone, Copy)]
struct Link {
    a: usize,
    b: usize,
    kind: Kind,
    /// The triangles at it. There are no more than two, and 0 is none.
    at: [usize; 2],
}

struct Element {
    edges: [usize; 3],
    forward: [bool; 3],
    /// None for a deleted one
    circle: Option<(Point, f64)>,
}

/// Bnd_B2d, centre and half size
type Bounds = [f64; 4];
fn bounds(a: Point, b: Point) -> Bounds {
    let mut out = [a[0], a[1], 0., 0.];
    for k in 0..2 {
        let d = b[k] - a[k];
        if d > 0. {
            out[k] += d / 2.;
            out[k + 2] += d / 2.;
        } else if d < 0. {
            out[k] += d / 2.;
            out[k + 2] -= d / 2.;
        }
        out[k + 2] += EPS;
    }
    out
}
fn apart(a: &Bounds, b: &Bounds) -> bool {
    (0..2).any(|k| (b[k] - a[k]).abs() > b[k + 2] + a[k + 2])
}

/// Directed links that form an outline, counted from 1. A negative one is used from its end to its start.
#[derive(Default)]
struct Polygon(VecDeque<(i32, Bounds)>);
impl Polygon {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn link(&self, i: usize) -> i32 {
        self.0[i - 1].0
    }
    fn set(&mut self, i: usize, link: i32, b: Bounds) {
        self.0[i - 1] = (link, b);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Meeting {
    None,
    Cross(Point),
    EndPointTouch,
    PointOnSegment,
    Glued,
    Same,
}

/// gp_Vec2d::Angle
fn angle(a: Point, b: Point) -> Option<f64> {
    let (m, n) = (norm2(a).sqrt(), norm2(b).sqrt());
    if m <= f64::MIN_POSITIVE || n <= f64::MIN_POSITIVE {
        return None;
    }
    let d = m * n;
    let cos = (a[0] * b[0] + a[1] * b[1]) / d;
    let sin = cross(a, b) / d;
    Some(if cos > -FRAC_1_SQRT_2 && cos < FRAC_1_SQRT_2 {
        if sin > 0. { cos.acos() } else { -cos.acos() }
    } else if cos > 0. {
        sin.asin()
    } else if sin > 0. {
        PI - sin.asin()
    } else {
        -PI - sin.asin()
    })
}

/// BRepMesh_GeomTool::classifyPoint: 0 is outside, 1 on the segment, -1 at an end
fn classify(a: Point, b: Point, p: Point) -> i32 {
    let (u, v) = (sub(b, a), sub(p, a));
    let d = cross(u, v).abs();
    if d > EPS && d * d / norm2(u) > EPS * EPS || u[0] * v[0] < 0. || u[1] * v[1] < 0. || norm2(u) < norm2(v) {
        return 0;
    }
    let same = |q: Point| (0..2).all(|k| (p[k] - q[k]).abs() <= EPS);
    if same(a) || same(b) { -1 } else { 1 }
}

/// BRepMesh_GeomTool::IntSegSeg
fn meeting([a, b]: [Point; 2], [c, d]: [Point; 2], touch: bool, on_segment: bool) -> Meeting {
    let hash = [classify(a, b, c), classify(a, b, d), classify(c, d, a), classify(c, d, b)];
    let sum: i32 = hash.iter().sum();
    if hash[0] < 0 || hash[1] < 0 {
        // Two points are equal. With -1 another one is on the other segment.
        return match (sum, touch) {
            (-1, _) => Meeting::Glued,
            (_, true) => Meeting::EndPointTouch,
            _ => Meeting::None,
        };
    }
    if sum == 1 {
        return if on_segment { Meeting::PointOnSegment } else { Meeting::None };
    } else if sum == 2 {
        return Meeting::Glued;
    }
    let (u, v, w) = (sub(b, a), sub(d, c), sub(c, a));
    let (uv, wv) = (cross(u, v), cross(w, v));
    if uv.abs() < f64::MIN_POSITIVE {
        return match sum {
            _ if wv.abs() >= f64::MIN_POSITIVE => Meeting::None,
            _ if sum < -2 => Meeting::Same,
            -1 => Meeting::Glued,
            _ => Meeting::None,
        };
    }
    let t = wv / uv;
    if [t, cross(w, u) / uv].iter().any(|&t| !(EPS..=1. - EPS).contains(&t)) {
        return Meeting::None;
    }
    Meeting::Cross([a[0] + t * u[0], a[1] + t * u[1]])
}

/// BRepMesh_CircleTool::MakeCircle
fn circle([a, b, c]: [Point; 3]) -> Option<(Point, f64)> {
    let [x, y, z] = [sub(c, b), sub(a, c), sub(b, a)];
    if [x, y, z].into_iter().any(|e| norm2(e) < EPS * EPS) {
        return None;
    }
    let d = 2. * (a[0] * -x[1] + b[0] * -y[1] + c[0] * -z[1]);
    if d.abs() < f64::MIN_POSITIVE {
        return None;
    }
    let [u, v, w] = [a, b, c].map(norm2);
    let center = [(u * -x[1] + v * -y[1] + w * -z[1]) * (1. / d), (u * x[0] + v * y[0] + w * z[0]) * (1. / d)];
    let r = [a, b, c].into_iter().map(|p| norm2(sub(p, center))).fold(0., f64::max).sqrt() + 2. * f64::EPSILON;
    Some((center, r * r))
}

/// Finds the circles that contain a point: cells with the triangles whose circle may reach into them.
#[derive(Default)]
struct Cells {
    width: usize,
    low: Point,
    scale: Point,
    /// The last one is for circles that would fill many cells.
    cells: Vec<Vec<usize>>,
}
impl Cells {
    fn new(low: Point, high: Point, count: usize) -> Self {
        let width = ((count as f64).sqrt() as usize / 2).clamp(1, 256);
        let scale = sub(high, low).map(|x| width as f64 / x.max(EPS));
        Self { width, low, scale, cells: vec![vec![]; width * width + 1] }
    }
    fn cell(&self, p: Point) -> [usize; 2] {
        [0, 1].map(|k| (((p[k] - self.low[k]) * self.scale[k]) as usize).min(self.width - 1))
    }
    fn add(&mut self, id: usize, (center, r2): (Point, f64)) {
        let r = r2.sqrt() + EPS;
        let [a, b] = self.cell(center.map(|x| x - r));
        let [u, v] = self.cell(center.map(|x| x + r));
        if !r.is_finite() || (u - a + 1) * (v - b + 1) > 64 {
            self.cells[self.width * self.width].push(id);
            return;
        }
        for y in b..=v {
            for x in a..=u {
                self.cells[y * self.width + x].push(id);
            }
        }
    }
}

pub(crate) struct Delaun {
    pub(crate) points: Vec<Point>,
    kinds: Vec<Kind>,
    free_nodes: VecDeque<usize>,
    tolerance: Point,
    near: HashMap<[i64; 2], Vec<usize>>,
    /// The first and last place in `listed` of the links at a node. Removed ones still lead on to the next,
    /// as the original goes through the lists while it changes them.
    lists: Vec<[u32; 2]>,
    listed: Vec<(usize, u32)>,
    /// Counted from 1, as the triangles.
    links: Vec<Link>,
    index: HashMap<[usize; 2], usize>,
    free_links: VecDeque<usize>,
    live_links: Packed,
    elements: Vec<Element>,
    live: Packed,
    cells: Cells,
    /// The corners of the triangle around everything
    around: [usize; 3],
}

impl Delaun {
    /// Nodes closer than the tolerance are one.
    pub(crate) fn new(tolerance: Point) -> Self {
        Self {
            points: vec![],
            kinds: vec![],
            free_nodes: VecDeque::new(),
            tolerance,
            near: HashMap::new(),
            lists: vec![],
            listed: vec![],
            links: vec![Link { a: 0, b: 0, kind: Kind::Deleted, at: [0; 2] }],
            index: HashMap::new(),
            free_links: VecDeque::new(),
            live_links: Packed::new(),
            elements: vec![Element { edges: [0; 3], forward: [false; 3], circle: None }],
            live: Packed::new(),
            cells: Cells::default(),
            around: [usize::MAX; 3],
        }
    }

    fn near(&self, p: Point, by: f64) -> [i64; 2] {
        [0, 1].map(|k| ((p[k] + by * self.tolerance[k]) / (14. * self.tolerance[k])) as i64)
    }

    pub(crate) fn add_node(&mut self, p: Point, kind: Kind) -> usize {
        let [x, y] = self.tolerance.map(|t| t * t);
        let mut best = (f64::MAX, None);
        for &i in self.near.get(&self.near(p, 0.)).into_iter().flatten().rev() {
            let v = sub(p, self.points[i]);
            let d = norm2(v);
            if (if y < 1e-7 { d < x } else { v[0] * v[0] < x && v[1] * v[1] < y }) && d < best.0 {
                best = (d, Some(i));
            }
        }
        if let Some(i) = best.1 {
            return i;
        }
        let id = self.free_nodes.pop_front().unwrap_or(self.points.len());
        if id == self.points.len() {
            self.points.push(p);
            self.kinds.push(kind);
            self.lists.push([NIL; 2]);
        } else {
            self.points[id] = p;
            self.kinds[id] = kind;
        }
        let ([a, b], [c, d]) = (self.near(p, -1.), self.near(p, 1.));
        for x in a..=c {
            for y in b..=d {
                self.near.entry([x, y]).or_default().push(id);
            }
        }
        id
    }
    fn remove_node(&mut self, id: usize) {
        if self.kinds[id] != Kind::Free || self.lists[id][0] != NIL {
            return;
        }
        self.kinds[id] = Kind::Deleted;
        self.near.retain(|_, ids| {
            ids.retain(|&i| i != id);
            !ids.is_empty()
        });
        self.free_nodes.push_back(id);
    }

    fn list(&mut self, node: usize, link: usize) {
        self.listed.push((link, NIL));
        let at = self.listed.len() as u32 - 1;
        let [first, last] = &mut self.lists[node];
        if *first == NIL {
            *first = at;
        } else {
            self.listed[*last as usize].1 = at;
        }
        *last = at;
    }
    fn unlist(&mut self, node: usize, link: usize) {
        let (mut before, mut at) = (NIL, self.lists[node][0]);
        while at != NIL {
            let (id, next) = self.listed[at as usize];
            if id == link {
                match before {
                    NIL => self.lists[node][0] = next,
                    i => self.listed[i as usize].1 = next,
                }
                if next == NIL {
                    self.lists[node][1] = before;
                }
                return;
            }
            (before, at) = (at, next);
        }
    }
    /// The next link at a node. Starts with None.
    fn following(&self, node: usize, at: Option<u32>) -> Option<u32> {
        Some(at.map_or(self.lists[node][0], |i| self.listed[i as usize].1)).filter(|&i| i != NIL)
    }

    /// The number of the link, negative when it is there in the other direction.
    pub(crate) fn add_link(&mut self, a: usize, b: usize, kind: Kind) -> i32 {
        let key = [a.min(b), a.max(b)];
        if let Some(&i) = self.index.get(&key) {
            return if self.links[i].a == a { i as i32 } else { -(i as i32) };
        }
        let link = Link { a, b, kind, at: [0; 2] };
        let id = if let Some(i) = self.free_links.pop_front() {
            self.links[i] = link;
            i
        } else {
            self.links.push(link);
            self.links.len() - 1
        };
        self.index.insert(key, id);
        self.list(a, id);
        self.list(b, id);
        self.live_links.add(id);
        id as i32
    }
    pub(crate) fn link_count(&self) -> usize {
        self.links.len() - 1
    }
    pub(crate) fn fix_link(&mut self, id: usize) {
        self.links[id].kind = Kind::Fixed;
    }
    fn unused(&self, id: usize) -> bool {
        self.links[id].at[0] == 0
    }
    fn remove_link(&mut self, id: usize) {
        let Link { a, b, kind, at } = self.links[id];
        if kind != Kind::Free || at[0] != 0 {
            return;
        }
        self.unlist(a, id);
        self.unlist(b, id);
        self.links[id].kind = Kind::Deleted;
        self.index.remove(&[a.min(b), a.max(b)]);
        self.live_links.remove(id);
        self.free_links.push_back(id);
    }
    /// Without the triangles that are not there any more, the links left over by them
    fn remove_unused(&mut self, edges: &Loop) {
        for (id, _) in edges.items() {
            self.remove_link(id);
        }
    }

    fn add_triangle(&mut self, edges: [i32; 3], nodes: Face) -> Option<()> {
        let id = self.elements.len();
        let forward = edges.map(|e| e > 0);
        let edges = edges.map(|e| e.unsigned_abs() as usize);
        let circle = circle(nodes.map(|i| self.points[i]));
        for e in edges {
            let at = &mut self.links[e].at;
            if at[0] == 0 {
                at[0] = id;
            } else if at[1] == 0 {
                at[1] = id;
            } else {
                return None;
            }
        }
        self.elements.push(Element { edges, forward, circle });
        self.live.add(id);
        match circle {
            Some(circle) => self.cells.add(id, circle),
            None => self.remove_element(id),
        }
        Some(())
    }
    fn remove_element(&mut self, id: usize) {
        for e in self.elements[id].edges {
            let at = &mut self.links[e].at;
            if at[0] == id {
                *at = [at[1], 0];
            } else if at[1] == id {
                at[1] = 0;
            }
        }
        self.elements[id].circle = None;
        self.live.remove(id);
    }
    fn delete_triangle(&mut self, id: usize, edges: &mut Loop) {
        self.remove_element(id);
        let Element { edges: e, forward, .. } = self.elements[id];
        for i in 0..3 {
            if !edges.bind(e[i], forward[i]) {
                edges.remove(e[i]);
                self.remove_link(e[i]);
            }
        }
    }
    pub(crate) fn nodes(&self, id: usize) -> Face {
        let Element { edges, forward, .. } = &self.elements[id];
        let (e, f) = (self.links[edges[0]], self.links[edges[2]]);
        let [a, b] = if forward[0] { [e.a, e.b] } else { [e.b, e.a] };
        [a, b, if forward[2] { f.a } else { f.b }]
    }

    /// The triangles in the order of the original, with their numbers.
    pub(crate) fn faces(&self) -> Vec<(usize, Face)> {
        self.live.items().into_iter().map(|id| (id, self.nodes(id))).collect()
    }
    /// Whether the sides of a triangle lie on the outline.
    pub(crate) fn on_frontier(&self, id: usize) -> [bool; 3] {
        self.elements[id].edges.map(|e| self.links[e].kind == Kind::Frontier)
    }
    /// The triangles whose circle contains the point, the newest first
    pub(crate) fn select(&mut self, p: Point) -> Vec<usize> {
        let [x, y] = self.cells.cell(p);
        let mut hits = vec![];
        for at in [y * self.cells.width + x, self.cells.width * self.cells.width] {
            self.cells.cells[at].retain(|&id| {
                let Some((center, r2)) = self.elements[id].circle else { return false };
                if norm2(sub(p, center)) - r2 <= EPS * EPS {
                    hits.push(id);
                }
                true
            });
        }
        hits.sort_unstable_by(|a, b| b.cmp(a));
        hits
    }

    /// std::make_heap and sort_heap choose among equal projections, each library in its way.
    fn order(&self, ids: &mut [usize]) {
        let key = |i: usize| self.points[i][0] + self.points[i][1];
        let cmp = |&a: &usize, &b: &usize| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal);
        make_heap_by(ids, cmp);
        for n in (2..=ids.len()).rev() {
            pop_heap_by(&mut ids[..n], cmp);
        }
    }

    /// `perform`, and then `EraseFreeLinks`
    pub(crate) fn perform(&mut self) -> Option<()> {
        let n = self.points.len();
        if n > 2 {
            let mut low = [f64::INFINITY; 2];
            let mut high = [f64::NEG_INFINITY; 2];
            for p in &self.points {
                for k in 0..2 {
                    low[k] = low[k].min(p[k]);
                    high[k] = high[k].max(p[k]);
                }
            }
            let [x, y] = low.map(|x| x - EPS);
            let [u, v] = high.map(|x| x + EPS);
            self.cells = Cells::new([x, y], [u, v], n);
            let (dx, dy) = (u - x, v - y);
            let d = dx + dy;
            self.around = [[(x + u) / 2., v + dx.max(dy)], [x - d, y - dx.min(dy)], [u + d, y - dx.min(dy)]]
                .map(|p| self.add_node(p, Kind::Free));
            let mut edges = Loop::new();
            for k in 0..3 {
                let id = self.add_link(self.around[k], self.around[(k + 1) % 3], Kind::Free);
                edges.bind(id.unsigned_abs() as usize, true);
            }
            let mut ids: Vec<_> = (0..n).collect();
            self.order(&mut ids);
            self.create_triangles(ids[0], &mut edges)?;
            self.insert(&ids)?;
            self.remove_around();
        }
        for id in 1..self.links.len() {
            if self.unused(id) && self.links[id].kind != Kind::Deleted {
                self.links[id].kind = Kind::Free;
                self.remove_link(id);
            }
        }
        Some(())
    }
    /// `AddVertices`
    pub(crate) fn add_vertices(&mut self, mut ids: Vec<usize>) -> Option<()> {
        self.order(&mut ids);
        self.insert(&ids)
    }

    /// `RemoveAuxElements`
    fn remove_around(&mut self) {
        let mut edges = Loop::new();
        let mut elements = Packed::new();
        for node in self.around {
            let mut at = None;
            while let Some(i) = self.following(node, at) {
                for id in self.links[self.listed[i as usize].0].at {
                    if id != 0 {
                        elements.add(id);
                    }
                }
                at = Some(i);
            }
        }
        for id in elements.items() {
            self.delete_triangle(id, &mut edges);
        }
        self.remove_unused(&edges);
        for node in self.around {
            self.remove_node(node);
        }
    }

    /// Triangles between a node and an outline
    fn create_triangles(&mut self, node: usize, edges: &mut Loop) -> Option<()> {
        let mut turned = vec![];
        let mut external = vec![];
        for (id, forward) in edges.items() {
            let Link { a, b, .. } = self.links[id];
            let [a, b] = if forward { [a, b] } else { [b, a] };
            let [u, v, w] = [a, node, b].map(|k| self.points[k]);
            let dir = sub(w, u);
            let len = norm2(dir).sqrt();
            if len < EPS {
                continue;
            }
            let dir = dir.map(|x| x / len);
            let (first, last) = (sub(u, v), sub(v, w));
            let (d, e) = (cross(first, dir), cross(dir, last));
            if d.abs() < EPS || e.abs() < EPS {
                continue;
            }
            let id = if forward { id as i32 } else { -(id as i32) };
            let links = [self.add_link(node, a, Kind::Free), id, self.add_link(b, node, Kind::Free)];
            if d > 0. && e > 0. {
                self.add_triangle(links, [a, node, b])?;
            } else {
                turned.push(id);
                external.push(links[if norm2(first) > norm2(last) { 0 } else { 2 }].unsigned_abs() as usize);
            }
        }
        edges.clear();
        for id in external {
            if !self.unused(id) {
                self.delete_triangle(self.links[id].at[0], edges);
            }
        }
        self.remove_unused(edges);
        for id in turned {
            if self.links[id.unsigned_abs() as usize].kind != Kind::Deleted {
                self.mesh_left_of(id, None)?;
            }
        }
        Some(())
    }

    /// `createTrianglesOnNewVertices`
    fn insert(&mut self, ids: &[usize]) -> Option<()> {
        let tolerance = norm2(self.tolerance);
        for &node in ids {
            let mut hits = self.select(self.points[node]);
            let Some(mut j) = hits.iter().position(|&id| {
                self.contains(id, node, tolerance).is_some_and(|on| {
                    // A free node too close to the outline can be left out.
                    on == 0 || self.links[on].kind == Kind::Free || self.kinds[node] != Kind::Free
                })
            }) else {
                continue;
            };
            let mut edges = Loop::new();
            loop {
                let id = hits.remove(j);
                self.delete_triangle(id, &mut edges);
                let touches = |id: &usize| self.elements[*id].edges.iter().any(|&e| edges.find(e).is_some());
                let Some(next) = hits.iter().position(touches) else { break };
                j = next;
            }
            self.create_triangles(node, &mut edges)?;
        }
        self.insert_internal_edges()?;
        self.adjust_frontier()
    }

    /// `Contains`: None when outside, else the link that the node is on, or 0
    fn contains(&self, id: usize, node: usize, tolerance: f64) -> Option<usize> {
        let p = self.nodes(id).map(|i| self.points[i]);
        let at = self.points[node];
        let mut best = (f64::MAX, 0, 0., 0.);
        let mut inside = true;
        for k in 0..3 {
            let edge = sub(p[(k + 1) % 3], p[k]);
            let len = norm2(edge);
            if len <= EPS * EPS {
                return None;
            }
            let d = cross(edge, sub(at, p[k]));
            inside &= d >= 0.;
            if d * d / len < best.0 {
                best = (d * d / len, k, d, len);
            }
        }
        let (min, k, d, len) = best;
        let link = self.elements[id].edges[k];
        let bound = self.links[link].kind != Kind::Free;
        let on = if min > tolerance {
            bound && d < len / 5.
        } else if bound {
            return None;
        } else {
            true
        };
        inside.then_some(if on { link } else { 0 })
    }

    fn links_of(&self, kind: Kind) -> Vec<usize> {
        let mut out = Packed::new();
        for id in self.live_links.items() {
            if if kind == Kind::Free { self.links[id].at[1] == 0 } else { self.links[id].kind == kind } {
                out.add(id);
            }
        }
        out.items()
    }

    fn insert_internal_edges(&mut self) -> Option<()> {
        for id in self.links_of(Kind::Fixed) {
            let mut go = [true; 2];
            for t in self.links[id].at {
                if let Some(i) = self.elements[t].edges.iter().position(|&e| e == id) {
                    go[usize::from(!self.elements[t].forward[i])] = false;
                }
            }
            for (go, id) in go.into_iter().zip([id as i32, -(id as i32)]) {
                if go {
                    self.mesh_left_of(id, None)?;
                }
            }
        }
        Some(())
    }

    /// The triangle on one side of a link
    fn beside(&self, id: usize, forward: bool) -> Option<usize> {
        self.links[id].at.into_iter().find(|&t| {
            let t = &self.elements[t];
            (0..3).any(|i| t.edges[i] == id && t.forward[i] == forward)
        })
    }

    fn adjust_frontier(&mut self) -> Option<()> {
        let frontier = self.links_of(Kind::Frontier);
        let mut failed = vec![];
        let mut edges = Loop::new();
        let mut skipped = HashSet::new();
        for pass in 1..=2 {
            for &id in &frontier {
                if let Some(t) = self.beside(id, false) {
                    self.delete_triangle(t, &mut edges);
                }
            }
            self.remove_unused(&edges);
            for &id in &frontier {
                if self.unused(id) && !self.mesh_left_of(id as i32, Some(&mut skipped))? && pass == 2 {
                    failed.push(id);
                }
            }
        }
        self.cleanup();
        for id in failed {
            if self.unused(id) {
                self.mesh_left_of(id as i32, Some(&mut skipped))?;
            }
        }
        Some(())
    }

    /// `isBoundToFrontier`: whether triangles lead from the link around the node to the outline
    fn bound(&self, node: usize, link: usize) -> bool {
        let mut stack = vec![link];
        let mut visited = HashSet::new();
        while let Some(at) = stack.pop() {
            if self.unused(at) {
                return false;
            }
            for t in self.links[at].at {
                if t == 0 {
                    continue;
                }
                for id in self.elements[t].edges {
                    let l = &self.links[id];
                    if id == at || l.a != node && l.b != node {
                        continue;
                    }
                    if l.kind != Kind::Free {
                        return true;
                    }
                    if visited.insert(id) {
                        stack.push(id);
                    }
                }
            }
        }
        false
    }

    /// `cleanupMesh`: triangles with a free side go in rounds.
    fn cleanup(&mut self) {
        loop {
            let mut edges = Loop::new();
            let mut doomed = Packed::new();
            for id in self.links_of(Kind::Free) {
                let link = self.links[id];
                if link.kind == Kind::Frontier {
                    continue;
                }
                let t = link.at[0];
                if t == 0 {
                    edges.bind(id, true);
                    continue;
                }
                let e = self.elements[t].edges;
                let surrounded = (0..3).find(|&i| e[i] == id).is_none_or(|i| {
                    [1, 2].into_iter().all(|k| {
                        let at = self.links[e[(i + k) % 3]].at;
                        at[1] != 0
                            && at.iter().all(|&o| o == t || self.nodes(o).iter().all(|n| !self.around.contains(n)))
                    })
                });
                if !surrounded && !(self.bound(link.a, id) && self.bound(link.b, id)) {
                    doomed.add(t);
                }
            }
            let doomed = doomed.items();
            for &id in &doomed {
                self.delete_triangle(id, &mut edges);
            }
            self.remove_unused(&edges);
            if doomed.is_empty() {
                break;
            }
        }
    }

    /// Start and end of a directed link
    fn ends(&self, id: i32) -> [usize; 2] {
        let Link { a, b, .. } = self.links[id.unsigned_abs() as usize];
        if id > 0 { [a, b] } else { [b, a] }
    }
    fn kind(&self, id: i32) -> Kind {
        self.links[id.unsigned_abs() as usize].kind
    }

    /// `meshLeftPolygonOf`: collects the outline to the left of a link and fills it. False without one.
    fn mesh_left_of(&mut self, start: i32, mut skipped: Option<&mut HashSet<usize>>) -> Option<bool> {
        if skipped.as_ref().is_some_and(|s| s.contains(&(start.unsigned_abs() as usize))) {
            return Some(true);
        }
        let [first, mut pivot] = self.ends(start);
        let mut dir = sub(self.points[pivot], self.points[first]);
        if norm2(dir) < EPS * EPS {
            return Some(true);
        }
        let mut polygon = Polygon::default();
        polygon.0.push_back((start, bounds(self.points[first], self.points[pivot])));
        let mut dead = HashSet::new();
        // Links that were looked at, left out until a dead end
        let mut leprous = HashSet::from([start.unsigned_abs() as usize]);
        let mut skip = true;
        while pivot != first {
            let next =
                self.next_link(first, pivot, dir, &polygon, skipped.as_deref(), skip, &mut leprous, &mut dead)?;
            if let Some((id, b)) = next {
                let to = self.ends(id)[1];
                dir = sub(self.points[to], self.points[pivot]);
                pivot = to;
                polygon.0.push_back((id, b));
                skip = true;
            } else {
                if polygon.len() == 1 {
                    return Some(false);
                }
                let (id, _) = polygon.0.pop_back()?;
                dead.insert(id.unsigned_abs() as usize);
                leprous.remove(&(id.unsigned_abs() as usize));
                let [a, b] = self.ends(polygon.0.back()?.0);
                pivot = b;
                dir = sub(self.points[b], self.points[a]);
                skip = false;
            }
        }
        if polygon.len() < 3 {
            return Some(false);
        }
        self.clean_polygon(&polygon)?;
        self.mesh_polygon(polygon, skipped.as_deref_mut())?;
        Some(true)
    }

    /// `findNextPolygonLink`: the link at the pivot with the greatest angle that crosses nothing
    #[expect(clippy::too_many_arguments, reason = "the state of the walk in mesh_left_of")]
    fn next_link(
        &self,
        first: usize,
        pivot: usize,
        dir: Point,
        polygon: &Polygon,
        skipped: Option<&HashSet<usize>>,
        skip: bool,
        leprous: &mut HashSet<usize>,
        dead: &mut HashSet<usize>,
    ) -> Option<Option<(i32, Bounds)>> {
        let mut most = f64::MIN;
        let mut best = None;
        let mut at = None;
        while let Some(i) = self.following(pivot, at) {
            at = Some(i);
            let id = self.listed[i as usize].0;
            if dead.contains(&id) || skipped.is_some_and(|s| s.contains(&id)) {
                continue;
            }
            let known = leprous.contains(&id);
            if skip && known {
                continue;
            }
            let link = self.links[id];
            let other = if link.a == pivot { link.b } else { link.a };
            let to = sub(self.points[other], self.points[pivot]);
            if link.kind == Kind::Free && self.unused(id) || norm2(to) < EPS * EPS {
                dead.insert(id);
                continue;
            }
            if !known {
                leprous.insert(id);
            }
            let mut turn = angle(dir, to)?;
            let mut on_edge = true;
            if link.kind == Kind::Frontier && (turn.abs() - PI).abs() < ANGULAR {
                // Outlines on each other
                on_edge = false;
                turn = turn.abs();
            }
            if turn <= most {
                continue;
            }
            if let Some(b) = self.clear_of(&link, polygon, other != first, on_edge, true) {
                most = turn;
                best = Some((if link.a == pivot { id as i32 } else { -(id as i32) }, b));
            }
        }
        Some(best)
    }

    /// `checkIntersection`: the bounds of a link that does not cross the polygon
    fn clear_of(&self, link: &Link, polygon: &Polygon, touch: bool, on_edge: bool, skip_last: bool) -> Option<Bounds> {
        let p = [link.a, link.b].map(|i| self.points[i]);
        let b = bounds(p[0], p[1]);
        let n = polygon.len() - usize::from(skip_last);
        for (id, other) in polygon.0.iter().take(n) {
            if apart(&b, other) || link.kind == Kind::Frontier && self.kind(*id) == Kind::Frontier {
                continue;
            }
            let other = self.links[id.unsigned_abs() as usize];
            if meeting(p, [other.a, other.b].map(|i| self.points[i]), touch, on_edge) != Meeting::None {
                return None;
            }
        }
        Some(b)
    }

    /// `cleanupPolygon`: removes what is inside the outline
    fn clean_polygon(&mut self, polygon: &Polygon) -> Option<()> {
        let mut edges = Loop::new();
        let mut own = HashSet::new();
        let mut corners = vec![];
        for (i, &(id, _)) in polygon.0.iter().enumerate() {
            let link = id.unsigned_abs() as usize;
            own.insert(link);
            if let Some(t) = self.beside(link, id > 0) {
                self.delete_triangle(t, &mut edges);
            }
            if i % 2 == 0 {
                corners.extend(self.ends(id));
            }
        }
        let known: HashSet<_> = corners.iter().copied().collect();
        if corners.first() != corners.last() {
            corners.push(*corners.first()?);
        }
        let mut survived = own.clone();
        for i in 0..corners.len() - 1 {
            // Depth first, but a node's neighbours in their order
            let mut stack = vec![VecDeque::from([corners[i]])];
            while let Some(frame) = stack.last_mut() {
                let node = frame.pop_front()?;
                if frame.is_empty() {
                    stack.pop();
                }
                let more = self.kill_around(node, &corners, &known, polygon, &mut survived, &mut edges)?;
                if !more.is_empty() {
                    stack.push(more.into());
                }
            }
        }
        for (id, _) in edges.items() {
            if !own.contains(&id) {
                self.remove_link(id);
            }
        }
        Some(())
    }

    /// `killTrianglesAroundVertex`, returns the nodes to go on with
    fn kill_around(
        &mut self,
        node: usize,
        corners: &[usize],
        known: &HashSet<usize>,
        polygon: &Polygon,
        survived: &mut HashSet<usize>,
        edges: &mut Loop,
    ) -> Option<Vec<usize>> {
        let mut victims = vec![];
        let mut at = None;
        while let Some(i) = self.following(node, at) {
            at = Some(i);
            let id = self.listed[i as usize].0;
            if survived.contains(&id) {
                continue;
            }
            let link = self.links[id];
            if link.kind == Kind::Frontier {
                if self.clear_of(&link, polygon, false, true, false).is_some() {
                    survived.insert(id);
                    continue;
                }
            } else {
                let other = if link.a == node { link.b } else { link.a };
                if !known.contains(&other) {
                    if self.inside(other, corners)? {
                        victims.push(other);
                    } else {
                        self.kill_crossing(id, other, polygon, survived, edges);
                        continue;
                    }
                }
            }
            survived.insert(id);
            self.kill_at(id, edges);
        }
        Some(victims)
    }

    /// `isVertexInsidePolygon`
    fn inside(&self, node: usize, corners: &[usize]) -> Option<bool> {
        if corners.len() < 3 {
            return Some(false);
        }
        let to = |i: usize| sub(self.points[corners[i]], self.points[node]);
        let mut before = to(0);
        if norm2(before) < EPS * EPS {
            return Some(true);
        }
        let mut total = 0.;
        for i in 1..corners.len() {
            let now = to(i);
            if norm2(now) < EPS * EPS {
                return Some(true);
            }
            total += angle(now, before)?;
            before = now;
        }
        Some((total.abs() - 2. * PI).abs() <= ANGULAR)
    }

    /// `killTrianglesOnIntersectingLinks`
    fn kill_crossing(
        &mut self,
        id: usize,
        end: usize,
        polygon: &Polygon,
        survived: &mut HashSet<usize>,
        edges: &mut Loop,
    ) {
        // The original calls itself. The stack holds where each of the calls is.
        let mut stack = vec![];
        let mut next = Some((id, end));
        loop {
            if let Some((id, end)) = next.take()
                && survived.insert(id)
                && self.clear_of(&self.links[id], polygon, false, false, false).is_none()
            {
                self.kill_at(id, edges);
                stack.push((end, None));
            }
            let Some((node, at)) = stack.last_mut() else { return };
            *at = self.following(*node, *at);
            if let Some(i) = *at {
                let id = self.listed[i as usize].0;
                let link = self.links[id];
                next = Some((id, if link.a == *node { link.b } else { link.a }));
            } else {
                stack.pop();
            }
        }
    }

    /// `killLinkTriangles`
    fn kill_at(&mut self, id: usize, edges: &mut Loop) {
        for _ in 0..2 {
            let t = self.links[id].at[0];
            if t != 0 {
                self.delete_triangle(t, edges);
            }
        }
    }

    /// `processLoop`: fills what two links of the polygon enclose
    fn mesh_loop(&mut self, from: usize, to: usize, polygon: &Polygon) -> Option<()> {
        if to < from + 4 {
            return Some(());
        }
        self.mesh_polygon(Polygon(polygon.0.range(from..to - 1).copied().collect()), None)
    }

    fn new_link(&mut self, [a, b]: [usize; 2]) -> (i32, Bounds) {
        (self.add_link(a, b, Kind::Free), bounds(self.points[a], self.points[b]))
    }

    /// `polyArea`, twice of it
    fn area(&self, polygon: &Polygon, from: usize, to: usize) -> f64 {
        if from >= to || from > polygon.len() {
            return 0.;
        }
        let origin = self.points[self.ends(polygon.link(from))[0]];
        let mut area = 0.;
        for i in from + 1..=to {
            let [a, b] = self.ends(polygon.link(i)).map(|i| sub(self.points[i], origin));
            area += cross(a, b);
        }
        area
    }

    fn mesh_polygon(&mut self, mut polygon: Polygon, mut skipped: Option<&mut HashSet<usize>>) -> Option<()> {
        if self.mesh_elementary(&polygon)? {
            return Some(());
        }
        // Parts of the outline may cross or lie on each other.
        let mut n = polygon.len();
        let small = 0.001 * (self.area(&polygon, 1, n) / 2.).abs();
        let mut i = 1;
        while i < n {
            let mut current = polygon.link(i);
            if self.kind(current) != Kind::Frontier {
                i += 1;
                continue;
            }
            let mut a = self.ends(current);
            let mut again = false;
            let mut j = i + 1;
            while j <= n {
                let next = polygon.link(j);
                if self.kind(next) != Kind::Frontier {
                    j += 1;
                    continue;
                }
                let mut b = self.ends(next);
                let [p, q] = [a, b].map(|e| e.map(|i| self.points[i]));
                let stored = [current, next].map(|id| {
                    let l = self.links[id.unsigned_abs() as usize];
                    [l.a, l.b].map(|i| self.points[i])
                });
                let mut replace = true;
                let mut from_first = false;
                let mut to = j;
                match meeting(stored[0], stored[1], false, true) {
                    Meeting::None | Meeting::EndPointTouch => {
                        j += 1;
                        continue;
                    }
                    Meeting::Cross(x) => {
                        let area = self.area(&polygon, i + 1, j) / 2. + cross(sub(p[1], x), sub(q[0], x)) / 2.;
                        if area.abs() > small {
                            b[1] = a[0];
                            let (id, box_) = self.new_link(b);
                            polygon.set(j, id, box_);
                            return self.mesh_loop(i, j, &polygon);
                        }
                        let start = norm2(sub(x, q[0])) < norm2(sub(x, q[1]));
                        a[1] = b[usize::from(!start)];
                        if start {
                            to -= 1;
                        }
                        if let Some(s) = skipped.as_deref_mut() {
                            s.extend((i..=to).map(|k| polygon.link(k).unsigned_abs() as usize));
                        }
                    }
                    Meeting::PointOnSegment => {
                        let touching = (0..2).find(|&k| cross(sub(q[0], p[k]), sub(q[1], p[k])).abs() < EPS);
                        if let Some(k) = touching {
                            // Split the second link.
                            replace = false;
                            from_first = k == 0;
                            let (id, box_) = self.new_link([b[0], a[k]]);
                            polygon.set(j, id, box_);
                            let added = self.new_link([a[k], b[1]]);
                            polygon.0.insert(j, added);
                            self.mesh_loop(i + k, to, &polygon)?;
                        } else {
                            let added = self.new_link([b[1], a[1]]);
                            polygon.0.insert(i, added);
                            a[1] = b[1];
                            to += 1;
                            self.mesh_loop(i + 1, to, &polygon)?;
                        }
                    }
                    Meeting::Glued => {
                        if a[1] == b[0] {
                            a[1] = b[1];
                        }
                    }
                    Meeting::Same => {
                        self.mesh_loop(i, j, &polygon)?;
                        from_first = true;
                        replace = false;
                    }
                }
                if replace {
                    let (id, box_) = self.new_link(a);
                    polygon.set(i, id, box_);
                    // The original goes on with the link as it is stored.
                    current = id;
                }
                let from = if from_first { i } else { i + 1 };
                if from <= to {
                    polygon.0.drain(from - 1..to);
                }
                n = polygon.len();
                if from_first {
                    again = true;
                    break;
                }
                j = i + 1;
            }
            if !again {
                i += 1;
            }
        }
        let mut stack = VecDeque::new();
        loop {
            let cut = self.decompose(&mut polygon)?;
            if !cut.0.is_empty() {
                stack.push_back(cut);
            }
            if polygon.0.is_empty() {
                let Some(next) = stack.pop_front() else { return Some(()) };
                polygon = next;
            }
        }
    }

    /// Whether nothing is left to do
    fn mesh_elementary(&mut self, polygon: &Polygon) -> Option<bool> {
        if polygon.len() != 3 {
            return Some(polygon.len() < 3);
        }
        let edges = [1, 2, 3].map(|i| polygon.link(i));
        let [e, f] = [edges[0], edges[1]].map(|e| self.links[e.unsigned_abs() as usize]);
        let c = if f.a == e.a || f.a == e.b { f.b } else { f.a };
        self.add_triangle(edges, [e.a, e.b, c])?;
        Some(true)
    }

    /// `decomposeSimplePolygon`: cuts a triangle from the first link. Returns a second part, if there is one.
    fn decompose(&mut self, polygon: &mut Polygon) -> Option<Polygon> {
        let mut cut = Polygon::default();
        if self.mesh_elementary(polygon)? {
            polygon.0.clear();
            return Some(cut);
        }
        let first = polygon.link(1);
        let [x, y] = self.ends(first);
        let [p, q] = [x, y].map(|i| self.points[i]);
        let dir = sub(q, p);
        let len = norm2(dir).sqrt();
        if len < EPS {
            polygon.0.clear();
            return Some(cut);
        }
        let dir = dir.map(|x| x / len);
        let n = polygon.len();
        let mut best = None;
        let mut nearest = f64::MAX;
        let mut widest = 0.;
        for i in 3..=n {
            let pivot = self.ends(polygon.link(i))[0];
            if pivot == y {
                continue;
            }
            let at = self.points[pivot];
            let to = sub(at, q);
            let d = cross(dir, to);
            let turn = angle(dir, to)?.abs();
            if d.abs() < EPS || d < 0. || d >= nearest && (turn <= widest || turn > FRAC_PI_2) {
                continue;
            }
            let crosses = [(x, p), (y, q)].into_iter().any(|(node, from)| {
                let b = bounds(from, at);
                polygon.0.iter().enumerate().skip(1).any(|(k, (id, other))| {
                    if k + 1 == i || apart(&b, other) {
                        return false;
                    }
                    let l = self.links[id.unsigned_abs() as usize];
                    l.kind != Kind::Deleted
                        && [l.a, l.b] != [node, pivot]
                        && [l.b, l.a] != [node, pivot]
                        && meeting([from, at], [l.a, l.b].map(|i| self.points[i]), false, false) != Meeting::None
                })
            });
            if crosses {
                continue;
            }
            widest = turn;
            nearest = d;
            best = Some((i, pivot));
        }
        let Some((used, z)) = best else {
            polygon.0.clear();
            return Some(cut);
        };
        let (e, e_box) = self.new_link([y, z]);
        let (f, f_box) = self.new_link([z, x]);
        self.add_triangle([first, e, f], [x, y, z])?;
        if used == 3 {
            polygon.0.pop_front();
            polygon.set(1, -f, f_box);
        } else {
            if used < n {
                cut.0 = polygon.0.split_off(used - 1);
                cut.0.push_front((-f, f_box));
            } else {
                polygon.0.pop_back();
            }
            polygon.set(1, -e, e_box);
        }
        Some(cut)
    }
}
