//! BRepMesh_Delaun, BRepMesh_CircleTool and BRepMesh_DataStructureOfDelaun.
//! Derived from Open CASCADE Technology 8.0.1, © 1993-1999 Matra Datavision, © 1999-2014 OPEN CASCADE SAS.
//! LGPL-2.1 with the Open CASCADE exception, see the files in this crate.
mod range;
mod refine;
pub use range::*;
use std::collections::{BTreeMap, HashMap, VecDeque};
pub type Point = [f64; 2];
pub type Face = [usize; 3];
const EPS: f64 = 1e-7 * 0.01;
fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn norm2(a: Point) -> f64 {
    a[0] * a[0] + a[1] * a[1]
}
fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
struct Circle {
    center: Point,
    r2: f64,
}
impl Circle {
    fn new([a, b, c]: [Point; 3]) -> Option<Self> {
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
        Some(Self { center, r2: r * r })
    }
    fn hits(&self, p: Point) -> bool {
        norm2(sub(p, self.center)) - self.r2 <= EPS * EPS
    }
}
// std::make_heap and sort_heap choose the right child on equal projections.
fn order(points: &[Point]) -> Vec<usize> {
    let mut ids: Vec<_> = (0..points.len()).collect();
    let less = |a: usize, b: usize| points[a][0] + points[a][1] < points[b][0] + points[b][1];
    let adjust = |ids: &mut [usize], top: usize, v: usize| {
        let mut i = top;
        while 2 * i + 1 < ids.len() {
            let mut child = 2 * i + 1;
            if child + 1 < ids.len() && !less(ids[child + 1], ids[child]) {
                child += 1
            }
            ids[i] = ids[child];
            i = child;
        }
        while i > top && less(ids[(i - 1) / 2], v) {
            ids[i] = ids[(i - 1) / 2];
            i = (i - 1) / 2
        }
        ids[i] = v;
    };
    for i in (0..ids.len() / 2).rev() {
        let v = ids[i];
        adjust(&mut ids, i, v)
    }
    for i in (1..ids.len()).rev() {
        let v = ids[i];
        ids[i] = ids[0];
        adjust(&mut ids[..i], 0, v)
    }
    ids
}
struct Triangle {
    nodes: Face,
    links: Face,
    circle: Circle,
}
// CircleTool::Select visits live circles in reverse creation order. Index
// their bounding squares so dense grids do not scan every triangle at each
// insertion. Large circles share one overflow bucket to bound memory.
struct CircleGrid {
    low: Point,
    scale: Point,
    cells: Vec<std::collections::BTreeSet<usize>>,
}
impl CircleGrid {
    const WIDTH: usize = 64;
    const LARGE: usize = Self::WIDTH * Self::WIDTH;
    fn new(low: Point, high: Point) -> Self {
        let scale = sub(high, low).map(|x| Self::WIDTH as f64 / x.max(EPS));
        Self { low, scale, cells: vec![Default::default(); Self::LARGE + 1] }
    }
    fn cell(&self, p: Point) -> [usize; 2] {
        [0, 1].map(|k| (((p[k] - self.low[k]) * self.scale[k]) as usize).min(Self::WIDTH - 1))
    }
    fn update(&mut self, id: usize, c: &Circle, add: bool) {
        let r = c.r2.sqrt() + EPS;
        let [a, b] = self.cell(c.center.map(|x| x - r));
        let [u, v] = self.cell(c.center.map(|x| x + r));
        let mut apply = |k: usize| {
            if add {
                self.cells[k].insert(id);
            } else {
                self.cells[k].remove(&id);
            }
        };
        if !r.is_finite() || (u - a + 1) * (v - b + 1) > 64 {
            apply(Self::LARGE);
        } else {
            for y in b..=v {
                for x in a..=u {
                    apply(y * Self::WIDTH + x);
                }
            }
        }
    }
    fn select(&self, p: Point, triangles: &BTreeMap<usize, Triangle>) -> Vec<usize> {
        let [x, y] = self.cell(p);
        let mut hits: Vec<_> = self.cells[y * Self::WIDTH + x]
            .iter()
            .chain(&self.cells[Self::LARGE])
            .copied()
            .filter(|id| triangles[id].circle.hits(p))
            .collect();
        hits.sort_unstable_by(|a, b| b.cmp(a));
        hits
    }
}
// IMeshData::MapOfInteger stores live element IDs in blocks of 32.
// Each bucket is a stack of blocks. IDs inside a block iterate low bit first.
#[derive(Default)]
struct Domain {
    live: HashMap<usize, u8>,
    buckets: usize,
}
impl Domain {
    fn add(&mut self, id: usize) {
        if self.live.len() > self.buckets || self.buckets == 0 {
            self.buckets = [101, 1009, 2003, 5003, 10007, 20011, 37003, 57037, 65003, 100019, 209953]
                .into_iter()
                .find(|&n| n >= self.live.len())
                .unwrap_or(472393);
        }
        *self.live.entry(id / 32).or_default() += 1;
    }
    fn remove(&mut self, id: usize) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.live.entry(id / 32) {
            *e.get_mut() -= 1;
            if *e.get() == 0 {
                e.remove();
            }
        }
    }
    fn order(&self, items: &mut [(usize, Face)]) {
        if self.buckets > 0 && items.last().is_some_and(|t| t.0 / 32 >= self.buckets) {
            items.sort_unstable_by_key(|&(id, _)| (id / 32 % self.buckets, std::cmp::Reverse(id / 32), id % 32));
        }
    }
}
struct Mesh {
    domain: Domain,
    grid: Option<CircleGrid>,
    points: Vec<Point>,
    links: HashMap<[usize; 2], usize>,
    free: VecDeque<usize>,
    last: usize,
    triangles: BTreeMap<usize, Triangle>,
    count: usize,
    n: usize,
}
fn key(a: usize, b: usize) -> [usize; 2] {
    [a.min(b), a.max(b)]
}
impl Mesh {
    fn link(&mut self, a: usize, b: usize) -> usize {
        *self.links.entry(key(a, b)).or_insert_with(|| {
            self.free.pop_front().unwrap_or_else(|| {
                self.last += 1;
                self.last
            })
        })
    }
    fn create(&mut self, i: usize, mut edges: Vec<(usize, usize, usize)>) {
        edges.reverse();
        edges.sort_by_key(|e| e.0 % 101);
        for (id, a, b) in edges {
            let [u, v, w] = [a, i, b].map(|k| self.points[k]);
            let dir = sub(w, u);
            let len = norm2(dir).sqrt();
            if len < EPS {
                continue;
            }
            let dir = dir.map(|x| x / len);
            if cross(sub(u, v), dir) < EPS || cross(dir, sub(v, w)) < EPS {
                continue;
            }
            let links = [self.link(i, a), id, self.link(b, i)];
            self.count += 1;
            if let Some(circle) = Circle::new([u, v, w]) {
                if let Some(grid) = &mut self.grid {
                    grid.update(self.count, &circle, true);
                }
                self.domain.add(self.count);
                self.triangles.insert(self.count, Triangle { nodes: [i, a, b], links, circle });
            }
        }
    }
    fn insert(&mut self, i: usize) {
        let p = self.points[i];
        let mut hits: Vec<_> = match &self.grid {
            Some(grid) => grid.select(p, &self.triangles),
            None => self.triangles.iter().rev().filter(|(_, t)| t.circle.hits(p)).map(|(&k, _)| k).collect(),
        };
        let Some(mut j) = hits.iter().position(|id| {
            let a = self.triangles[id].nodes.map(|k| self.points[k]);
            // Contains exempts boundary vertices, but skips a free point
            // whose nearest edge is a frontier closer than 1/5 its length.
            let mut min = f64::MAX;
            let mut near = false;
            for k in 0..3 {
                let edge = sub(a[(k + 1) % 3], a[k]);
                let d = cross(edge, sub(p, a[k]));
                if d < 0. {
                    return false;
                }
                if i >= self.n {
                    let len = norm2(edge);
                    if len <= EPS * EPS {
                        return false;
                    }
                    let sq = d * d / len;
                    if sq < min {
                        min = sq;
                        near = self.triangles[id].links[k] <= self.n && d < len / 5.;
                    }
                }
            }
            !near
        }) else {
            return;
        };
        let mut edges = vec![];
        loop {
            let removed = hits.remove(j);
            let Some(t) = self.triangles.remove(&removed) else {
                return;
            };
            self.domain.remove(removed);
            if let Some(grid) = &mut self.grid {
                grid.update(removed, &t.circle, false);
            }
            for k in 0..3 {
                let (link, a, b) = (t.links[k], t.nodes[k], t.nodes[(k + 1) % 3]);
                if let Some(pos) = edges.iter().position(|&(id, _, _)| id == link) {
                    edges.remove(pos);
                    if link > self.n {
                        self.free.push_back(link);
                        self.links.remove(&key(a, b));
                    }
                } else {
                    edges.push((link, a, b))
                }
            }
            let Some(next) =
                hits.iter().position(|id| self.triangles[id].links.iter().any(|l| edges.iter().any(|e| e.0 == *l)))
            else {
                break;
            };
            j = next;
        }
        self.create(i, edges)
    }
}
/// One counter-clockwise wire. Return the OCCT element numbers as well as the triangle nodes.
pub fn triangulate(points: &[Point]) -> Option<Vec<(usize, Face)>> {
    if points.len() > 4096 {
        return None;
    }
    triangulate_wire(points, &(0..points.len()).collect::<Vec<_>>())
}
/// Vertex registration follows the underlying edges, which may be reversed
/// relative to traversal of the outer wire.
pub fn triangulate_wire(points: &[Point], wire: &[usize]) -> Option<Vec<(usize, Face)>> {
    with_interior(points, wire, &[], &[], None, &[points.len()])
}
// OCCT keeps triangles to the left of a frontier. A bounded region
// therefore needs a positive outer wire and only negative direct children.
// Each component contributes v-2 triangles and each hole contributes v+2.
fn cap_regions(points: &[Point], wire: &[usize], next: &[usize], lengths: &[usize]) -> Option<(usize, Vec<bool>)> {
    let mut offset = 0;
    let mut loops = Vec::with_capacity(lengths.len());
    for &len in lengths {
        let part = &wire[offset..offset + len];
        let origin = points[part[0]];
        let area = part.windows(2).map(|w| cross(sub(points[w[0]], origin), sub(points[w[1]], origin))).sum::<f64>();
        loops.push((part, area));
        offset += len;
    }
    let mut counts: Vec<_> = loops.iter().map(|(part, _)| part.len() - 2).collect();
    let mut parents = vec![None; loops.len()];
    for (child, &(part, area)) in loops.iter().enumerate() {
        let [x, y] = points[part[0]];
        let parent = loops
            .iter()
            .enumerate()
            .filter(|&(_, &(ring, size))| {
                size.abs() > area.abs()
                    && ring
                        .iter()
                        .filter(|&&i| {
                            let ([a, b], [c, d]) = (points[i], points[next[i]]);
                            (b > y) != (d > y) && x < a + (y - b) * (c - a) / (d - b)
                        })
                        .count()
                        % 2
                        == 1
            })
            .min_by(|(_, a), (_, b)| a.1.abs().total_cmp(&b.1.abs()));
        if let Some((i, _)) = parent {
            parents[child] = Some(i);
            if area > 0. {
                counts[i] = 0;
            } else if counts[i] != 0 {
                counts[i] += part.len() + 2;
            }
        }
    }
    let mut active = vec![false; points.len()];
    let mut count = 0;
    for (i, &(part, area)) in loops.iter().enumerate() {
        let outer = if area > 0. { Some(i) } else { parents[i] };
        if outer.is_some_and(|j| loops[j].1 > 0. && counts[j] > 0) {
            if area > 0. {
                count += counts[i];
            }
            for &v in part {
                active[v] = true;
            }
        }
    }
    (count > 0).then_some((count, active))
}

// BRepMesh_Delaun::cleanupMesh deletes exposed triangles in rounds.
// A free edge with two neighbouring triangles is protected. Otherwise
// both endpoints must be linked to the frontier through their own fan.
fn cleanup_nested(faces: &mut Vec<(usize, Face)>, next: &[usize]) {
    let mut attached = HashMap::new();
    loop {
        attached.clear();
        for &(_, f) in faces.iter() {
            for i in 0..3 {
                attached.insert((f[i], f[(i + 1) % 3]), f[(i + 2) % 3]);
            }
        }
        let bound = |a, mut b, reverse| {
            for _ in 0..next.len() {
                let edge = if reverse { (b, a) } else { (a, b) };
                let Some(&c) = attached.get(&edge) else { return false };
                if next[a] == c || next[c] == a {
                    return true;
                }
                b = c;
            }
            false
        };
        let old = faces.len();
        faces.retain(|&(_, f)| {
            (0..3).all(|i| {
                let (a, b, c) = (f[i], f[(i + 1) % 3], f[(i + 2) % 3]);
                next[a] == b
                    || attached.contains_key(&(b, a))
                    || (attached.contains_key(&(c, b)) && attached.contains_key(&(a, c)))
                    || (bound(a, b, false) && bound(b, a, true))
            })
        });
        if faces.len() == old {
            break;
        }
    }
}

fn with_interior(
    points: &[Point],
    wire: &[usize],
    interior: &[Point],
    reversed_runs: &[usize],
    control: Option<refine::Control<'_>>,
    lengths: &[usize],
) -> Option<Vec<(usize, Face)>> {
    let n = points.len();
    if n != wire.len() || wire.iter().any(|&i| i >= n) {
        return None;
    }
    if !(3..=4096).contains(&n) || points.iter().flatten().any(|x| !x.is_finite() || x.abs() > 1e12) {
        return None;
    }
    let mut next = vec![usize::MAX; n];
    let mut offset = 0usize;

    for &len in lengths {
        let end = offset.checked_add(len)?;
        let part = wire.get(offset..end)?;
        if len < 3 {
            return None;
        }
        for (i, &node) in part.iter().enumerate() {
            if next[node] != usize::MAX {
                return None;
            }
            next[node] = part[(i + 1) % len];
        }
        offset = end;
    }
    if offset != n {
        return None;
    }

    let (mut expected, active) =
        if lengths.len() == 1 { (n - 2, Vec::new()) } else { cap_regions(points, wire, &next, lengths)? };
    let mut m = Mesh {
        domain: Domain::default(),
        grid: None,
        points: points.to_vec(),
        links: HashMap::new(),
        free: VecDeque::new(),
        last: 0,
        triangles: BTreeMap::new(),
        count: 0,
        n,
    };
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for (i, p) in points.iter().enumerate() {
        for k in 0..2 {
            low[k] = low[k].min(p[k]);
            high[k] = high[k].max(p[k]);
        }
        // A reversed pcurve registers links in increasing parameter order.
        let mut j = i;
        let mut start = 0;
        for &len in reversed_runs {
            let end = usize::checked_add(start, len)?;
            if i < end {
                j = start + (end - 1 - i);
                break;
            }
            start = end;
        }
        m.link(*wire.get(j)?, next[wire[j]]);
    }
    let [x, y] = low.map(|x| x - EPS);
    let [u, v] = high.map(|x| x + EPS);
    let (dx, dy) = (u - x, v - y);
    let d = dx + dy;
    m.points.extend([[(x + u) / 2., v + dx.max(dy)], [x - d, y - dx.min(dy)], [u + d, y - dx.min(dy)]]);
    let mut edges = vec![];
    for k in 0..3 {
        let (a, b) = (n + k, n + (k + 1) % 3);
        edges.push((m.link(a, b), a, b))
    }
    let ids = order(points);
    m.create(ids[0], edges);
    for i in ids {
        m.insert(i);
        if m.triangles.len() > 4 * n + 10 {
            return None;
        }
    }
    let mut result: Vec<_> =
        m.triangles.iter().filter(|(_, t)| t.nodes.iter().all(|&i| i < n)).map(|(&id, t)| (id, t.nodes)).collect();
    // frontierAdjust removes triangles on the right of a directed link.
    // cleanupMesh propagates removal over the exposed non-frontier edges.
    let mut attached = HashMap::new();
    let mut outside = Vec::new();
    for &(id, f) in &result {
        for i in 0..3 {
            let (a, b) = (f[i], f[(i + 1) % 3]);
            if next[b] == a {
                outside.push(id);
            }
            attached.insert((a, b), id);
        }
    }
    // BRepMesh_Delaun::frontierAdjust removes triangles crossing missing
    // frontiers before cleanupMesh propagates exterior removal. Otherwise
    // an unmeshed concavity lets cleanup reach the inside of a thin stroke.
    let missing: Vec<_> = (0..n).filter(|&a| !attached.contains_key(&(a, next[a]))).collect();
    if !missing.is_empty() {
        let side = |a: usize, b: usize, c: usize| cross(sub(points[b], points[a]), sub(points[c], points[a]));
        let crosses = |a: usize, b: usize| {
            missing.iter().any(|&i| {
                let j = next[i];
                side(i, j, a) * side(i, j, b) < 0. && side(a, b, i) * side(a, b, j) < 0.
            })
        };
        result.retain(|&(_, f)| {
            if !(0..3).any(|i| crosses(f[i], f[(i + 1) % 3])) {
                return true;
            }
            for i in 0..3 {
                attached.remove(&(f[i], f[(i + 1) % 3]));
            }
            false
        });
        m.links.retain(|&[a, b], _| a >= n || b >= n || !crosses(a, b));
    }
    // A second positive wire inside the first one exposes free edges
    // between the two loops. Unlike an exterior flood, cleanupMesh can
    // leave entire chains of triangles connected to the outer boundary.
    let nested = lengths.len() == 2 && !active[wire[0]] && active[wire[lengths[0]]];
    if nested {
        result.retain(|(_, f)| !(0..3).any(|i| next[f[(i + 1) % 3]] == f[i]));
        cleanup_nested(&mut result, &next);
        // The inner cap still requires its full Euler count. Surviving
        // faces incident to the outer wire are additional to that cap.
        expected += result.iter().filter(|(_, f)| f.iter().any(|&i| !active[i])).count();
    } else if !outside.is_empty() {
        let mut domain: BTreeMap<_, _> = result.into_iter().collect();
        while let Some(id) = outside.pop() {
            if let Some(f) = domain.remove(&id) {
                for i in 0..3 {
                    let (a, b) = (f[i], f[(i + 1) % 3]);
                    attached.remove(&(a, b));
                    if next[b] != a
                        && next[a] != b
                        && let Some(&other) = attached.get(&(b, a))
                    {
                        outside.push(other)
                    }
                }
            }
        }
        result = domain.into_iter().collect();
    }
    if !missing.is_empty() {
        // Clipping a crossing link can strand an exterior triangle with
        // three free edges. It is no longer reachable by the flood above.
        // Only classify isolated faces, whose edges cannot cross a wire.
        result.retain(|&(_, f)| {
            if (0..3).any(|i| {
                let (a, b) = (f[i], f[(i + 1) % 3]);
                next[a] == b || attached.contains_key(&(b, a))
            }) {
                return true;
            }
            let [x, y] = [0, 1].map(|i| (points[f[0]][i] + points[f[1]][i] + points[f[2]][i]) / 3.);
            (0..n)
                .filter(|&i| {
                    let ([a, b], [c, d]) = (points[i], points[next[i]]);
                    (b > y) != (d > y) && x < a + (y - b) * (c - a) / (d - b)
                })
                .count()
                % 2
                == 1
        });
    }
    if result.len() < expected {
        frontier_adjust(points, wire, &next, &active, expected, &mut result, &m)?;
    }
    if result.len() != expected {
        return None;
    }
    if interior.is_empty() {
        m.domain.order(&mut result);
        return Some(result);
    }
    // Rebuild adjacency from the retained domain before AddVertices. The
    // auxiliary nodes are no longer reachable, so reuse their indices.
    // frontierAdjust deletes triangles in frontier link order. A link
    // seen twice enters the FIFO immediately. cleanupMesh then frees the
    // remaining hanging links in NCollection map bucket order.
    let mut exterior: Vec<_> = m
        .triangles
        .values()
        .filter_map(|t| {
            if t.nodes.iter().all(|&i| i < n) {
                return None;
            }
            t.links.into_iter().filter(|&link| link <= n).min().map(|link| (link, t.links))
        })
        .collect();
    exterior.sort_unstable_by_key(|e| e.0);
    let mut seen = std::collections::HashSet::new();
    let mut queue = HashMap::new();
    for (_, links) in exterior {
        for link in links {
            if !seen.insert(link) {
                queue.insert(link, queue.len());
            }
        }
    }
    m.triangles.clear();
    m.domain.live.clear();
    m.points.truncate(n);
    m.points.extend_from_slice(interior);
    let mut used = std::collections::HashSet::new();
    for (id, nodes) in result {
        let links = [0, 1, 2].map(|k| m.link(nodes[k], nodes[(k + 1) % 3]));
        used.extend(links);
        let circle = Circle::new(nodes.map(|k| points[k]))?;
        m.domain.add(id);
        m.triangles.insert(id, Triangle { nodes, links, circle });
        m.count = m.count.max(id);
    }
    let mut free = Vec::new();
    m.links.retain(|_, id| {
        if used.contains(id) {
            true
        } else {
            free.push(*id);
            false
        }
    });
    free.sort_unstable_by_key(|id| (queue.get(id).copied().unwrap_or(queue.len() + *id % 101), *id));
    m.free.extend(free);
    let mut grid = CircleGrid::new(low, high);
    for (&id, t) in &m.triangles {
        grid.update(id, &t.circle, true);
    }
    m.grid = Some(grid);
    for i in order(interior) {
        // For a single biquadratic span the splitter has just one
        // interior knot in each direction. filterParameters appends
        // both first and last, so all four entries reuse one node ID.
        for _ in 0..if control.is_some() { 4 } else { 1 } {
            m.insert(n + i);
        }
        if m.triangles.len() > 4 * m.points.len() + 10 {
            return None;
        }
    }
    if let Some(control) = control {
        control.perform(&mut m)?;
    }
    let mut result: Vec<_> = m.triangles.into_iter().map(|(id, t)| (id, t.nodes)).collect();
    m.domain.order(&mut result);
    Some(result)
}

// DefaultRangeSplitter computes a physical distance along three isocurves,
// even for a plane. The rounding in these additions decides cocircular ties.
/// Parameter change per unit of sampled length along a planar axis.
pub fn planar_delta(origin: f64, direction: f64, first: f64, last: f64) -> f64 {
    axis_delta([origin, 0.], [direction, 0.], first, last)
}
pub fn planar_span(origin: f64, direction: f64, first: f64, last: f64) -> f64 {
    (last - first) / planar_delta(origin, direction, first, last)
}

fn axis_delta(origin: Point, dir: Point, first: f64, last: f64) -> f64 {
    let d = (last - first) * 0.05;
    let eval = |x: f64| [origin[0] + x * dir[0], origin[1] + x * dir[1]];
    let mut p = eval(first);
    let mut length = 0.;
    let mut x = first + d;
    for _ in 0..20 {
        let q = eval(x);
        let distance = norm2(sub(p, q)).sqrt();
        length += distance + distance + distance;
        p = q;
        x += d;
    }
    (last - first) / (length / 3.)
}

// BRepMesh_FaceChecker rejects significant crossings, but
// ignores tangencies under five degrees and contacts at a segment end.
fn wires_cross(points: &[Point], lengths: &[usize]) -> bool {
    fn on_segment(a: Point, b: Point, p: Point) -> bool {
        let u = sub(b, a);
        let v = sub(p, a);
        let d = cross(u, v).abs();
        (d <= EPS || d * d / norm2(u) <= EPS * EPS) && u[0] * v[0] >= 0. && u[1] * v[1] >= 0. && norm2(v) <= norm2(u)
    }
    let mut segments = Vec::with_capacity(points.len());
    let mut first = 0;
    for &size in lengths {
        let ring = &points[first..first + size];
        for (index, (&a, &b)) in ring.iter().zip(ring.iter().cycle().skip(1)).enumerate() {
            segments.push((a[0].min(b[0]), a[0].max(b[0]), first, first + index, a, b));
        }
        first += size;
    }
    segments.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (i, &(_, right, start, i1, a, b)) in segments.iter().enumerate() {
        for &(left, _, other, i2, c, d) in &segments[i + 1..] {
            if left > right {
                break;
            }
            if a[1].max(b[1]) < c[1].min(d[1]) || c[1].max(d[1]) < a[1].min(b[1]) {
                continue;
            }
            let (u, v, w) = (sub(b, a), sub(d, c), sub(c, a));
            let det = cross(u, v);
            if det.abs() < f64::MIN_POSITIVE {
                continue;
            }
            let interior = EPS..=1. - EPS;
            if interior.contains(&(cross(w, v) / det))
                && interior.contains(&(cross(w, u) / det))
                && !on_segment(a, b, c)
                && !on_segment(a, b, d)
                && !on_segment(c, d, a)
                && !on_segment(c, d, b)
                && det.atan2(u[0] * v[0] + u[1] * v[1]).abs() >= 5f64.to_radians()
            {
                if start == other {
                    // FaceChecker tests the area swept between the earlier
                    // and later edge, with twice the SVG face deflection.
                    let t = cross(w, v) / det;
                    let hit = [a[0] + u[0] * t, a[1] + u[1] * t];
                    let mut prev = [0.; 2];
                    let mut sum = 0.;
                    for &point in &points[i1.min(i2) + 1..=i1.max(i2)] {
                        let next = sub(point, hit);
                        if norm2(next) >= f64::MIN_POSITIVE {
                            sum += cross(prev, next);
                            prev = next;
                        }
                    }
                    let tolerance = 2. * 0.005;
                    if (sum / 2.).abs() < std::f64::consts::PI * tolerance * tolerance {
                        continue;
                    }
                }
                return true;
            }
        }
    }
    false
}

/// The two parameter axes on a straight prism wall are distance along the
/// generating edge and minus the height. TopExp visits walls before caps.
pub fn prism(points: &[Point], height: f64) -> Option<Vec<Face>> {
    prism_wires(points, &[points.len()], height)
}
/// The first wire determines the projection plane. Subsequent wires are
/// traversed as inner loops on that plane, before the two end caps.
pub fn prism_wires(points: &[Point], lengths: &[usize], height: f64) -> Option<Vec<Face>> {
    mesh_prism(points, lengths, height, None)
}

/// Text and SVG sketches supply a plane, so its origin is the origin of
/// the projected cap instead of the inferred outer-wire centroid.
pub fn sketch_prism(points: &[Point], lengths: &[usize], height: f64, reversed: &[bool]) -> Option<Vec<Face>> {
    if reversed.len() != lengths.len() {
        return None;
    }
    mesh_prism(points, lengths, height, Some(reversed))
}

fn mesh_prism(points: &[Point], lengths: &[usize], height: f64, sketch: Option<&[bool]>) -> Option<Vec<Face>> {
    let outer = *lengths.first()?;
    if lengths.iter().any(|&n| n < 3) || lengths.iter().try_fold(0usize, |s, &n| s.checked_add(n))? != points.len() {
        return None;
    }

    let n = points.len();
    if !(3..=4096).contains(&n) || !height.is_finite() || height <= 0. {
        return None;
    }
    // The V domain runs from minus the extrusion depth to zero.
    // DefaultRangeSplitter samples it even on a straight wall.
    let height = height / axis_delta([0.; 2], [1., 0.], -height, 0.);
    let mut center = [0.; 2];
    let mut weight = 0.;
    let mut area = 0.;
    let mut faces = Vec::with_capacity(4 * n);
    let mut first = 0;
    for (w, &count) in lengths.iter().enumerate() {
        for i in first..first + count {
            let p = points[i];
            let j = first + (i + 1 - first) % count;
            let q = points[j];
            if i < outer {
                area += cross(p, q);
            }

            let d = norm2(sub(q, p)).sqrt();
            if d < EPS {
                return None;
            }
            let ids = [2 * i, 2 * i + 1, 2 * j + 1, 2 * j];
            let tangent = sub(q, p).map(|x| x / d);
            // BRepLib_FindSurface samples both ends of every line, weighting
            // each point by the distance to its neighbour on that curve.
            let end = [p[0] + d * tangent[0], p[1] + d * tangent[1]];
            let length = norm2(sub(end, p)).sqrt();
            if i < outer {
                for v in [p, end] {
                    center[0] += v[0] * length;
                    center[1] += v[1] * length;
                    weight += length;
                }
            }
            let width = if let Some(reversed) = sketch {
                let backwards = reversed[w];
                let norm = norm2(tangent).sqrt();
                let axis = tangent.map(|a| if backwards { -a / norm } else { a / norm });
                d / axis_delta(if backwards { q } else { p }, axis, 0., d)
            } else {
                d / axis_delta(p, tangent, 0., d)
            };
            for (_, f) in triangulate(&[[0., height], [0., 0.], [width, 0.], [width, height]])? {
                faces.push(f.map(|k| ids[k]))
            }
        }
        first += count;
    }
    if area.abs() < EPS * EPS {
        // A supplied plane still permits wall faces without a planar cap.
        return sketch.map(|_| faces);
    }
    let u = if area < 0. { -1. } else { 1. };
    let [x, y] = if sketch.is_some() { [0., 0.] } else { center.map(|c| c / weight) };
    let mut uv: Vec<_> = points.iter().map(|p| [(p[0] - x) * u, p[1] - y]).collect();
    // ModelHealer::fixFaceBoundaries visits the first edge first. Its
    // start is replaced by the previous pcurve's end. Later joins take
    // the following edge's start. ProjLib_Plane normalizes the projected
    // gp_Dir again when constructing gp_Dir2d.
    first = 0;
    for &count in lengths {
        let last = first + count - 1;
        let closing = sub(points[first], points[last]);
        let len = norm2(closing).sqrt();
        let projected = [closing[0] / len * u, closing[1] / len];
        let norm = norm2(projected).sqrt();
        uv[first] = [0, 1].map(|i| uv[last][i] + len * (projected[i] / norm));
        first += count;
    }
    // A failed cap is skipped by FaceDiscret. The wall faces are
    // independent and remain in the exported mesh.
    if wires_cross(&uv, lengths) {
        if area > 0. {
            for f in &mut faces {
                f.swap(1, 2);
            }
        }
        return Some(faces);
    }
    let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for p in &uv {
        for k in 0..2 {
            bounds[k][0] = bounds[k][0].min(p[k]);
            bounds[k][1] = bounds[k][1].max(p[k]);
        }
    }
    let [[lo, hi], [bottom, top]] = bounds;
    let dx = axis_delta([x, y], [u, 0.], lo, hi);
    let dy = axis_delta([x, y], [0., 1.], bottom, top);
    let scaled: Vec<_> = uv.iter().map(|p| [(p[0] - lo) / dx, (p[1] - bottom) / dy]).collect();
    // The cap and each wall use separate VertexTools. The cap may
    // coalesce short joins from a stroke offset while the walls retain
    // both endpoints. Use the first registered 3D point on the cap.
    let tol = [hi - lo, top - bottom].map(|span| (1e-7 * span).max(1.1e-7));
    let close = |a: usize, b: usize| (0..2).all(|i| (uv[a][i] - uv[b][i]).abs() <= tol[i]);
    let mut ids = Vec::new();
    let mut sizes = Vec::new();
    first = 0;
    for &count in lengths {
        let begin = ids.len();
        for i in first..first + count {
            if ids.len() == begin || !close(i, *ids.last()?) {
                ids.push(i);
            }
        }
        if ids.len() > begin + 1 && close(ids[begin], *ids.last()?) {
            ids.pop();
        }
        sizes.push(ids.len() - begin);
        first += count;
    }

    let mut wire: Vec<_> = (0..ids.len()).collect();
    if let Some(reversed) = sketch {
        let mut base = 0;
        for (i, &size) in sizes.iter().enumerate() {
            if reversed[i] && size >= 3 {
                if i == 0 {
                    // The first original edge now ends at the last vertex.
                    wire[base..base + size].rotate_right(2);
                } else {
                    // Register the endpoints of the first reversed edge
                    // in parameter order before walking the other edges.
                    ids[base + 1..base + size].rotate_right(1);
                    wire.swap(base, base + 1);
                }
            }
            base += size;
        }
    }
    let cap_points: Vec<_> = ids.iter().map(|&i| scaled[i]).collect();
    let caps = with_interior(&cap_points, &wire, &[], &[], None, &sizes)?;
    for z in 0..2 {
        for &(_, [a, b, c]) in &caps {
            let mut f = [a, b, c].map(|i| 2 * ids[i] + z);
            if z == 1 {
                f.swap(1, 2)
            }
            faces.push(f);
        }
    }
    if area > 0. {
        for f in &mut faces {
            f.swap(1, 2)
        }
    }
    Some(faces)
}

fn polygon_pivot(points: &[Point], p: &[usize]) -> Option<usize> {
    let [x, y] = [p[0], p[1]];
    let dir = sub(points[y], points[x]);
    let len = norm2(dir).sqrt();
    if len < EPS {
        return None;
    }
    let dir = dir.map(|x| x / len);
    let mut pivot = None;
    let mut min_dist = f64::INFINITY;
    let mut angle = 0.;
    for (k, &z) in p.iter().enumerate().skip(2) {
        let v = sub(points[z], points[y]);
        let dist = cross(dir, v);
        let theta = dist.atan2(dir[0] * v[0] + dir[1] * v[1]).abs();
        if dist < EPS || (dist >= min_dist && (theta <= angle || theta > std::f64::consts::FRAC_PI_2)) {
            continue;
        }
        if [x, y].iter().any(|&a| {
            (1..p.len()).any(|j| {
                let (b, c) = (p[j], p[(j + 1) % p.len()]);
                if [b, c].iter().any(|&i| i == a || i == z) {
                    return false;
                }
                let side = |a: usize, b: usize, c: usize| cross(sub(points[b], points[a]), sub(points[c], points[a]));
                side(a, z, b) * side(a, z, c) < 0. && side(b, c, a) * side(b, c, z) < 0.
            })
        }) {
            continue;
        }
        min_dist = dist;
        angle = theta;
        pivot = Some(k)
    }
    pivot
}

// Before cleanup, a free edge can still cross another frontier. Walk
// the live links after the first removal of right-hand triangles, as
// meshLeftPolygonOf does. Ignore auxiliary vertices outside the wire.
fn frontier_links(mesh: &Mesh, next: &[usize]) -> Vec<Vec<usize>> {
    let n = next.len();
    let mut links = vec![Vec::new(); n];
    let mut link = |a: usize, b: usize| {
        if a < n && b < n {
            links[a].push(b);
            links[b].push(a);
        }
    };
    for (i, &j) in next.iter().enumerate() {
        link(i, j);
    }
    for t in mesh.triangles.values() {
        let f = t.nodes;
        if (0..3).any(|i| f[(i + 1) % 3] < n && next[f[(i + 1) % 3]] == f[i]) {
            continue;
        }
        for i in 0..3 {
            link(f[i], f[(i + 1) % 3]);
        }
    }
    links
}

fn first_walk(pts: &[Point], links: &[Vec<usize>], start: usize, end: usize) -> Option<Vec<usize>> {
    let n = pts.len();
    let mut path = vec![start, end];
    let mut seen = std::collections::HashSet::from([key(start, end)]);
    while path.len() <= n {
        let b = *path.last()?;
        let dir = sub(pts[b], pts[path[path.len() - 2]]);
        let mut best = None;
        for &c in &links[b] {
            if !seen.insert(key(b, c)) || path[1..].contains(&c) {
                continue;
            }
            let v = sub(pts[c], pts[b]);
            let angle = cross(dir, v).atan2(dir[0] * v[0] + dir[1] * v[1]);
            if best.is_some_and(|(a, _)| angle <= a) {
                continue;
            }
            let side = |a: usize, b: usize, c: usize| cross(sub(pts[b], pts[a]), sub(pts[c], pts[a]));
            if path.windows(2).any(|w| {
                let (x, y) = (w[0], w[1]);
                side(x, y, b) * side(x, y, c) < 0. && side(b, c, x) * side(b, c, y) < 0.
            }) {
                continue;
            }
            best = Some((angle, c));
        }
        let (_, c) = best?;
        if c == start {
            return Some(path);
        }
        path.push(c);
    }
    None
}

// ProcessConstraints runs before RemoveAuxElements. A thin region can
// contain links between real nodes whose only neighbours are auxiliary
// triangles. Keep both directions available for the polygon walk.
fn frontier_adjust(
    points: &[Point],
    wire: &[usize],
    next_node: &[usize],
    active: &[bool],
    expected: usize,
    out: &mut Vec<(usize, Face)>,
    mesh: &Mesh,
) -> Option<()> {
    let mut id = mesh.count;
    let n = points.len();
    let mut gaps = std::collections::BTreeSet::new();
    for i in 0..n {
        if active.is_empty() || active[wire[i]] {
            gaps.insert((wire[i], next_node[wire[i]]));
        }
    }
    for &(_, face) in out.iter() {
        for j in 0..3 {
            let (a, b) = (face[j], face[(j + 1) % 3]);
            if !gaps.remove(&(a, b)) {
                gaps.insert((b, a));
            }
        }
    }
    let boundary: std::collections::HashSet<_> = gaps.iter().map(|&(a, _)| a).collect();
    let used: std::collections::HashSet<_> =
        out.iter().flat_map(|(_, f)| (0..3).map(|j| key(f[j], f[(j + 1) % 3]))).collect();
    for (&[a, b], &link) in &mesh.links {
        if link > n && boundary.contains(&a) && boundary.contains(&b) && !used.contains(&[a, b]) {
            gaps.insert((a, b));
            gaps.insert((b, a));
        }
    }
    // frontierAdjust visits unattached frontier links first. Links still
    // incident to a triangle on their left only need the cleanup pass.
    let mut attached = std::collections::HashSet::new();
    for t in mesh.triangles.values() {
        let f = t.nodes;
        for j in 0..3 {
            attached.insert((f[j], f[(j + 1) % 3]));
        }
    }
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by_key(|&i| attached.contains(&(wire[i], next_node[wire[i]])));
    let initial = std::cell::OnceCell::new();
    for i in order {
        let (a, b) = (wire[i], next_node[wire[i]]);
        if !gaps.remove(&(a, b)) {
            continue;
        }
        let mut poly = vec![a, b];
        let mut prev = a;
        let mut cur = b;
        while cur != a {
            let u = sub(points[prev], points[cur]);
            let mut best = None;
            for &(_, next) in gaps.range((cur, 0)..=(cur, usize::MAX)) {
                if next == prev {
                    continue;
                }
                let v = sub(points[next], points[cur]);
                let angle = cross(v, u).atan2(v[0] * u[0] + v[1] * u[1]).rem_euclid(std::f64::consts::TAU);
                if best.is_none_or(|(old, _)| angle < old) {
                    best = Some((angle, next));
                }
            }
            let (_, next) = best?;
            gaps.remove(&(cur, next));
            prev = cur;
            cur = next;
            if cur != a {
                poly.push(cur)
            }
            if poly.len() > n {
                return None;
            }
        }
        // Two opposing missing frontier links can expose one quadrilateral
        // after clipping. The first walk may have meshed past its far edge.
        // Keep the surviving triangle and account for discarded element IDs.
        if let &[a, b, c, d] = poly.as_slice()
            && next_node[c] == d
            && !attached.contains(&(c, d))
            && let Some(walk) = first_walk(points, initial.get_or_init(|| frontier_links(mesh, next_node)), a, b)
            && walk.len() >= 3
            && !walk.contains(&c)
            && let Some(k) = polygon_pivot(points, &walk)
        {
            if walk[k] == d {
                out.push((id + 1, [a, b, d]));
                poly = vec![c, d, b];
            } else {
                poly.rotate_left(2);
            }
            id += walk.len() - 2;
        }
        let mut stack = vec![poly];
        while let Some(p) = stack.pop() {
            if p.len() < 3 {
                continue;
            }
            let [x, y] = [p[0], p[1]];
            let k = polygon_pivot(points, &p)?;
            id += 1;
            out.push((id, [x, y, p[k]]));
            if out.len() > expected {
                return None;
            }
            if k + 1 < p.len() {
                let mut right = vec![x];
                right.extend_from_slice(&p[k..]);
                stack.push(right)
            }
            if k > 2 {
                let mut left = vec![p[k]];
                left.extend_from_slice(&p[1..k]);
                stack.push(left)
            }
        }
    }
    // RemoveAuxElements discards unused free links. Both directions must
    // remain unused and no frontier link may be left without a triangle.
    gaps.iter().all(|&(a, b)| next_node[a] != b && gaps.contains(&(b, a))).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_wire() {
        assert_eq!(
            triangulate(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]),
            Some(vec![(15, [2, 0, 1]), (16, [2, 3, 0])])
        );
        assert_eq!(
            triangulate(&[[0., 0.], [2., 0.], [2., 1.], [0., 1.]]),
            Some(vec![(14, [2, 0, 1]), (15, [2, 3, 0])])
        );
    }
    #[test]
    fn crossing_links_are_retriangulated_in_frontier_order() {
        // Reduced from a stroked SVG polyline. The first walk crosses
        // the opposite frontier, so the second walk replaces its tail.
        let wire = [[101., 48.], [0., 48.], [0., 44.], [97., 44.], [48., 25.], [101., 0.]];
        assert_eq!(triangulate(&wire), Some(vec![(19, [3, 4, 5]), (25, [0, 3, 5]), (27, [0, 1, 3]), (29, [2, 3, 1])]));
    }
    #[test]
    fn two_patches_can_leave_an_unused_exterior_link() {
        let wire = [[171., 76.], [0., 76.], [0., 57.], [152., 57.], [170., 35.], [171., 0.]];
        assert_eq!(triangulate(&wire), Some(vec![(20, [3, 1, 2]), (26, [0, 3, 4]), (30, [0, 1, 3]), (31, [5, 0, 4])]));
    }
    #[test]
    fn a_detached_exterior_triangle_does_not_block_the_wire() {
        let wire = [[103., 2.], [60., 2.], [-39., 4.], [54., -3.], [39., -1.], [67., 0.], [30., 0.]];
        assert_eq!(
            triangulate(&wire),
            Some(vec![(18, [3, 6, 2]), (20, [3, 4, 6]), (35, [1, 2, 6]), (36, [4, 5, 6]), (37, [6, 0, 1])])
        );
    }
    #[test]
    fn auxiliary_links_split_thin_regions() {
        // oracle/occt/compare.py 9110, cases 497 and 500.
        assert_eq!(
            triangulate(&[
                [3.5597572346155477, 42.34259530779758],
                [2.4473176505079817, 70.0519325170927],
                [1.1538471367722327, 59.23744022043981],
                [0.4370431778250077, 16.23410133503881],
                [0.7167998112548639, -33.7673114473687],
                [1.8292393953624306, -61.476648656663826],
                [3.12270990909818, -50.662156360010925],
                [3.8395138680454046, -7.658817474609917]
            ]),
            Some(vec![
                (11, [4, 5, 6]),
                (32, [2, 3, 0]),
                (37, [1, 2, 0]),
                (38, [3, 4, 7]),
                (39, [6, 7, 4]),
                (40, [7, 0, 3])
            ])
        );
        assert_eq!(
            triangulate(&[
                [-3.2304164326398697, 46.47409596433369],
                [-10.592059055883897, 86.59967917340744],
                [-12.919502794675186, -40.31647296002591],
                [-5.557860171431159, -80.44205616909967]
            ]),
            Some(vec![(19, [1, 2, 0]), (20, [3, 0, 2])])
        );
    }
}
