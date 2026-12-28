//! ShortestPath.cpp. Even endpoint indices are entries, odd indices are exits
//! in the original direction. XOR with 1 crosses a segment.
use crate::{
    BoundingBox, ClosestPointInRadiusLookup, ExPolygon, KDTreeIndirect, Line, MultiPoint, Point, Polyline, Scale,
};
mod exchanges;
mod greedy;
mod ordering;
mod search;
use greedy::greedy;
pub use ordering::*;

#[derive(Clone, Copy, Debug)]
pub struct ChainSegment {
    pub first: Point,
    pub last: Point,
    pub can_reverse: bool,
}
pub type Chain = Vec<(usize, bool)>;
type Pos = [f64; 2];
fn xy(p: Point) -> Pos {
    [p.x as f64, p.y as f64]
}
fn squared(a: Pos, b: Pos) -> f64 {
    let x = a[0] - b[0];
    let y = a[1] - b[1];
    x * x + y * y
}
fn dist(a: Pos, b: Pos) -> f64 {
    squared(a, b).sqrt()
}
fn endpoints(s: &[ChainSegment]) -> Vec<Pos> {
    s.iter().flat_map(|a| [xy(a.first), xy(a.last)]).collect()
}
fn step(e: usize) -> (usize, bool) {
    (e / 2, e % 2 == 1)
}

// Subset DP shared by chain_segments_exact and tsp_exact_cycle. Scanning
// predecessor states in increasing order decides equal-cost paths.
fn exact(s: &[ChainSegment], p: &[Pos], start: Option<Pos>, cycle: bool) -> Chain {
    let n = s.len();
    if n == 0 {
        return vec![];
    }
    let width = 2 * n;
    let full = (1 << n) - 1;
    let mut cost = vec![f64::MAX; (full + 1) * width];
    let mut from = vec![usize::MAX; cost.len()];
    for (i, a) in s.iter().enumerate() {
        for e in 2 * i..=2 * i + a.can_reverse as usize {
            cost[(1 << i) * width + e] = start.map_or(0., |q| dist(p[e], q));
        }
    }
    for mask in 1..full {
        for state in mask * width..(mask + 1) * width {
            if cost[state] == f64::MAX {
                continue;
            }
            for (i, a) in s.iter().enumerate() {
                if mask >> i & 1 == 0 {
                    for e in 2 * i..=2 * i + a.can_reverse as usize {
                        let next = (mask | 1 << i) * width + e;
                        let c = cost[state] + dist(p[e], p[(state % width) ^ 1]);
                        if c < cost[next] {
                            cost[next] = c;
                            from[next] = state
                        }
                    }
                }
            }
        }
    }
    let total = |k: usize| cost[k] + if cycle { dist(p[(k % width) ^ 1], start.unwrap()) } else { 0. };
    let mut best = full * width;
    for k in best + 1..cost.len() {
        if total(k) < total(best) {
            best = k
        }
    }
    let mut out = vec![(0, false); n];
    for item in out.iter_mut().rev() {
        *item = step(best % width);
        best = from[best]
    }
    out
}
/// Extrusion entity core. Mark loops reversible and clear their reversal
/// flags in the caller after ordering.
pub fn chain_segments(s: &[ChainSegment], start: Option<Point>, improve: bool, scale: Scale) -> Chain {
    let p = endpoints(s);
    let eps = scale.scaled_epsilon();
    if improve && (2..=8).contains(&s.len()) {
        return exact(s, &p, start.map(xy), false);
    }
    let mut out = greedy(s, &p, start, false, eps);
    if improve && s.len() > 8 {
        search::refine(&mut out, s, &p, start.map(xy), eps)
    }
    out
}
/// Upstream's second greedy builder, used by chain_polylines. With a fixed
/// start the iteration limit can return a partial chain. For extrusion
/// entities use chain_segments, which always visits every segment.
pub fn chain_segments_greedy_constrained_reversals2(s: &[ChainSegment], start: Option<Point>, scale: Scale) -> Chain {
    greedy(s, &endpoints(s), start, true, scale.scaled_epsilon())
}
pub fn chain_points(points: &[Point], start: Option<Point>) -> Vec<usize> {
    let s: Vec<_> = points.iter().map(|&p| ChainSegment { first: p, last: p, can_reverse: true }).collect();
    chain_segments(&s, start, false, Scale::Standard).into_iter().map(|x| x.0).collect()
}
pub fn chain_expolygons(items: &[ExPolygon]) -> Vec<usize> {
    chain_points(
        &items.iter().map(|a| BoundingBox::from_points(&a.contour.points, true).center()).collect::<Vec<_>>(),
        None,
    )
}
/// The concentric infill caller orders thick paths without modifying widths.
pub trait TraverseStart {
    fn traverse_start(&self) -> Point;
}
impl<T: MultiPoint> TraverseStart for T {
    fn traverse_start(&self) -> Point {
        self.points()[0]
    }
}
impl TraverseStart for crate::ThickPolyline {
    fn traverse_start(&self) -> Point {
        self.path.points[0]
    }
}
pub fn reorder_by_shortest_traverse<T: TraverseStart>(items: &mut Vec<T>) {
    let order = chain_points(&items.iter().map(TraverseStart::traverse_start).collect::<Vec<_>>(), None);
    let mut old: Vec<_> = items.drain(..).map(Some).collect();
    items.extend(order.into_iter().map(|i| old[i].take().unwrap()))
}
pub fn chain_lines(lines: &[Line], epsilon: f64) -> Vec<Polyline> {
    // Upstream creates the lookup per call but the second distance check
    // uses a function-local static initialized by the first call.
    static FIRST_LIMIT: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    let limit = *FIRST_LIMIT.get_or_init(|| epsilon * epsilon);
    let mut lookup = ClosestPointInRadiusLookup::new(epsilon as i64);
    let p: Vec<_> = lines.iter().flat_map(|l| [l.a, l.b]).collect();
    for (i, &q) in p.iter().enumerate() {
        lookup.insert(i, q)
    }
    let mut used = vec![false; lines.len()];
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if used[i] {
            continue;
        }
        used[i] = true;
        lookup.erase(2 * i + 1, l.b);
        lookup.erase(2 * i, l.a);
        let mut path = vec![l.a, l.b];
        for _ in 0..2 {
            while let Some((j, d)) = lookup.find(*path.last().unwrap()) {
                if d >= limit {
                    break;
                }
                let q = path.last_mut().unwrap();
                *q = q.lerp(p[j], 0.5);
                path.push(p[j ^ 1]);
                lookup.erase(j, p[j]);
                lookup.erase(j ^ 1, p[j ^ 1]);
                used[j / 2] = true;
            }
            path.reverse()
        }
        out.push(Polyline::new(path))
    }
    out
}
pub fn chain_polylines(paths: Vec<Polyline>, start: Option<Point>, scale: Scale) -> Vec<Polyline> {
    let s: Vec<_> = paths
        .iter()
        .map(|l| ChainSegment { first: l.points[0], last: *l.points.last().unwrap(), can_reverse: true })
        .collect();
    let mut order = chain_segments_greedy_constrained_reversals2(&s, start, scale);
    if start.is_none() && s.len() > 1 {
        exchanges::improve(&mut order, &endpoints(&s))
    }
    let mut old: Vec<_> = paths.into_iter().map(Some).collect();
    order
        .into_iter()
        .map(|(i, r)| {
            let mut path = old[i].take().unwrap();
            if r {
                path.reverse()
            }
            path
        })
        .collect()
}
