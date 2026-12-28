//! GCode/OrderingStrategies.cpp and ShortestPath.cpp point postprocessing.
use super::*;
use crate::segments_intersect;
use orca_clipper2::libstdcxx_sort::sort_by;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintOrder {
    Default,
    AsObjectList,
    Snake,
    BestOfStrategies,
}

pub fn tsp_exact_cycle(points: &[Point]) -> Vec<usize> {
    if points.len() <= 3 {
        return (0..points.len()).collect();
    }
    let s: Vec<_> = points[1..].iter().map(|&p| ChainSegment { first: p, last: p, can_reverse: false }).collect();
    let order = exact(&s, &endpoints(&s), Some(xy(points[0])), true);
    std::iter::once(0).chain(order.into_iter().map(|a| a.0 + 1)).collect()
}
fn edges<'a>(path: &'a [usize], points: &'a [Point]) -> impl Iterator<Item = f64> + 'a {
    path.iter().enumerate().map(|(i, &a)| squared(xy(points[a]), xy(points[path[(i + 1) % path.len()]])))
}
pub fn tsp_cycle_path_length(path: &[usize], points: &[Point]) -> f64 {
    edges(path, points).map(f64::sqrt).sum()
}
pub fn tsp_max_edge_length(path: &[usize], points: &[Point]) -> f64 {
    edges(path, points).fold(0., f64::max).sqrt()
}
pub fn tsp_rotate_minimize_closing(path: &mut [usize], points: &[Point]) {
    let n = path.len();
    let mut best = f64::MAX;
    let mut index = 0;
    for i in 0..n {
        let d = squared(xy(points[path[i]]), xy(points[path[(i + n - 1) % n]]));
        if d < best {
            best = d;
            index = i
        }
    }
    path.rotate_left(index)
}
pub fn tsp_2opt_improve(path: &mut [usize], points: &[Point], max_passes: i32) -> bool {
    let n = path.len();
    let mut pass = 0;
    while max_passes <= 0 || pass < max_passes {
        let lengths: Vec<_> = edges(path, points).map(|d| (d, d.sqrt())).collect();
        let at = |i: usize| xy(points[path[i % n]]);
        let mut best = 0.;
        let mut run = None;
        for i in 0..n {
            for j in i + 2..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                let a = squared(at(i), at(j));
                let b = squared(at(i + 1), at(j + 1));
                if a >= lengths[i].0 && b >= lengths[j].0 {
                    continue;
                }
                let gain = lengths[i].1 + lengths[j].1 - a.sqrt() - b.sqrt();
                if gain > best {
                    best = gain;
                    run = Some(i + 1..=j)
                }
            }
        }
        let Some(range) = run else { break };
        path[range].reverse();
        pass += 1;
    }
    pass > 0
}
fn first_crossing(path: &[usize], points: &[Point]) -> Option<(usize, usize)> {
    let n = path.len();
    let line = |i: usize| Line::new(points[path[i]], points[path[(i + 1) % n]]);
    let intersects = |i: usize, j: usize| {
        if j < i + 2 || (i == 0 && j == n - 1) {
            return false;
        }
        let a = line(i);
        let b = line(j);
        a.a.x.max(a.b.x) >= b.a.x.min(b.b.x)
            && b.a.x.max(b.b.x) >= a.a.x.min(a.b.x)
            && a.a.y.max(a.b.y) >= b.a.y.min(b.b.y)
            && b.a.y.max(b.b.y) >= a.a.y.min(a.b.y)
            && segments_intersect(a, b)
    };
    if n < 500 {
        for i in 0..n {
            for j in i + 2..n {
                if intersects(i, j) {
                    return Some((i, j));
                }
            }
        }
    } else {
        let mut bounds = BoundingBox::default();
        for &i in path {
            bounds.merge(points[i])
        }
        let side = ((n as f64).sqrt() as i64).min(256);
        let cell = |p: Point| {
            let d = p - bounds.min;
            [d.x / (bounds.size().x / side + 1), d.y / (bounds.size().y / side + 1)]
        };
        let cells = |i| {
            let l = line(i);
            let [x, y] = cell(l.a);
            let [u, v] = cell(l.b);
            (y.min(v)..=y.max(v)).flat_map(move |row| (x.min(u)..=x.max(u)).map(move |col| (row * side + col) as usize))
        };
        let mut bins = vec![vec![]; (side * side) as usize];
        for j in 0..n {
            for c in cells(j) {
                bins[c].push(j)
            }
        }
        for i in 0..n {
            if let Some(j) = cells(i).filter_map(|c| bins[c].iter().copied().find(|&j| intersects(i, j))).min() {
                return Some((i, j));
            }
        }
    }
    None
}
pub fn tsp_remove_crossings(path: &mut [usize], points: &[Point]) -> bool {
    if path.len() <= 3 {
        return false;
    }
    let hash = |p: &[usize]| p.iter().fold(1469598103934665603u64, |h, &i| (h ^ i as u64).wrapping_mul(1099511628211));
    let mut seen = HashMap::new();
    seen.insert(hash(path), 0);
    let mut limit = path.len() * path.len();
    let mut it = 0;
    while it < limit {
        let Some((i, j)) = first_crossing(path, points) else { break };
        path[i + 1..=j].reverse();
        it += 1;
        if let Some(prev) = seen.insert(hash(path), it) {
            limit = it + (limit - it) % (it - prev)
        }
    }
    it > 0
}
fn improve_cycle_by_or_opt(path: &mut [usize], points: &[Point], eps: f64) -> bool {
    let n = path.len();
    if n < 5 {
        return false;
    }
    let p: Vec<_> = points.iter().copied().map(xy).collect();
    let grid = search::Grid::new(&p);
    let near: Vec<_> = (0..p.len()).map(|e| grid.query(p[e], 8, |j| j != e)).collect();
    let mut pos = vec![0; points.len()];
    let refresh = |pos: &mut [usize], path: &[usize]| {
        for (i, &j) in path.iter().enumerate() {
            pos[j] = i
        }
    };
    refresh(&mut pos, path);
    let mut improved = false;
    loop {
        let mut moved = false;
        for len in 1..=3 {
            'run: for i in 1..=n - len {
                let j = i + len - 1;
                let d = |a: usize, b: usize| dist(p[path[a % n]], p[path[b % n]]);
                let removal = d(i - 1, i) + d(j, j + 1) - d(i - 1, j + 1);
                if removal <= eps {
                    continue;
                }
                for e in [path[i], path[j]] {
                    for &q in &near[e] {
                        for k in [(pos[q] + n - 1) % n, pos[q]] {
                            if k + 1 >= i && k <= j {
                                continue;
                            }
                            let base = d(k, k + 1);
                            let kept = d(k, i) + d(j, k + 1) - base;
                            let rev = d(k, j) + d(i, k + 1) - base;
                            if kept.min(rev) > removal - eps {
                                continue;
                            }
                            if rev < kept {
                                path[i..=j].reverse()
                            }
                            if k < i {
                                path[k + 1..=j].rotate_right(len)
                            } else {
                                path[i..=k].rotate_left(len)
                            }
                            refresh(&mut pos, path);
                            moved = true;
                            continue 'run;
                        }
                    }
                }
            }
        }
        if !moved {
            return improved;
        }
        improved = true
    }
}
pub fn chain_points_with_postprocessing(points: &[Point], start: Option<Point>, scale: Scale) -> Vec<usize> {
    let mut path = if points.len() <= 10 {
        let mut path = tsp_exact_cycle(points);
        if let Some(q) = start.filter(|_| path.len() > 2) {
            let nearest = path
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| (points[**a] - q).norm_squared().total_cmp(&(points[**b] - q).norm_squared()))
                .unwrap()
                .0;
            path.rotate_left(nearest);
            let d = |i: usize| (points[path[i]] - points[path[0]]).norm_squared();
            if d(path.len() - 1) < d(1) {
                path[1..].reverse()
            }
        }
        path
    } else {
        let mut path = chain_points(points, start);
        for _ in 0..3 {
            if !(tsp_2opt_improve(&mut path, points, 10)
                | improve_cycle_by_or_opt(&mut path, points, scale.scaled_epsilon())
                | tsp_remove_crossings(&mut path, points))
            {
                break;
            }
        }
        path
    };
    if start.is_none() {
        tsp_rotate_minimize_closing(&mut path, points)
    }
    path
}
fn threshold(points: &[Point]) -> f64 {
    let mut ys: Vec<_> = points.iter().map(|p| p.y as f64).collect();
    ys.sort_unstable_by(f64::total_cmp);
    let mut last = ys[0];
    let mut gaps = vec![];
    for pair in ys.windows(2) {
        if pair[1] - pair[0] > 1. {
            gaps.push(pair[1] - last);
            last = pair[1]
        }
    }
    gaps.sort_unstable_by(f64::total_cmp);
    if !gaps.is_empty() && ((gaps.len() + 1) * 2 <= points.len() || gaps[gaps.len() - 1] < 2. * gaps[0]) {
        let median = gaps[gaps.len() / 2];
        0.5 * if median < 1.5 * gaps[0] { gaps[0] } else { median }
    } else {
        ((ys[ys.len() - 1] - ys[0]) * 0.02).max(1e4)
    }
}
pub fn snake_core(points: &[Point]) -> Vec<usize> {
    if points.is_empty() {
        return vec![];
    }
    let dy = threshold(points);
    let mut rows = BTreeMap::new();
    // Disjoint Y buckets have the same order as their mean Y coordinates.
    for (i, p) in points.iter().enumerate() {
        rows.entry((p.y as f64 / dy).floor() as i64).or_insert_with(Vec::new).push(i)
    }
    let mut path = Vec::with_capacity(points.len());
    for mut row in rows.into_values() {
        sort_by(&mut row, |&a, &b| points[a].x.cmp(&points[b].x));
        if let Some(&prev) = path.last() {
            let d = |i: usize| squared(xy(points[prev]), xy(points[i]));
            if d(row[0]) > d(row[row.len() - 1]) {
                row.reverse()
            }
        }
        path.extend(row)
    }
    for _ in 0..3 {
        if !(tsp_2opt_improve(&mut path, points, 10) | tsp_remove_crossings(&mut path, points)) {
            break;
        }
    }
    path
}
pub fn order_points_with_strategy(
    points: &[Point],
    order: PrintOrder,
    start: Option<Point>,
    scale: Scale,
) -> Vec<usize> {
    if points.is_empty() {
        return vec![];
    }
    let default = || chain_points_with_postprocessing(points, start, scale);
    if !matches!(order, PrintOrder::Snake | PrintOrder::BestOfStrategies) {
        return default();
    }
    let mut path = snake_core(points);
    if let Some(q) = start {
        let d = |i: usize| squared(xy(points[i]), xy(q));
        let i = (0..points.len()).min_by(|&a, &b| d(a).total_cmp(&d(b))).unwrap();
        let k = path.iter().position(|&v| v == i).unwrap();
        path.rotate_left(k)
    } else {
        tsp_rotate_minimize_closing(&mut path, points)
    }
    if order == PrintOrder::BestOfStrategies {
        let other = default();
        let score = |p: &[usize]| (tsp_cycle_path_length(p, points), tsp_max_edge_length(p, points));
        if score(&other) <= score(&path) {
            return other;
        }
    }
    path
}
