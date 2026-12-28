//! FillBase.cpp::join_close_ends.
use orca_geometry::*;
use std::collections::HashMap;

fn root(parent: &[usize], mut i: usize) -> usize {
    while parent[i] != i {
        i = parent[i]
    }
    i
}
fn float_line(a: Point, b: Point) -> Linef {
    Linef { a: [a.x as f64, a.y as f64], b: [b.x as f64, b.y as f64] }
}

pub fn join_close_ends(lines: &mut Vec<Polyline>, max_gap: f64, can_reverse: bool, scale: Scale) {
    if lines.len() < 2 || max_gap <= 0. {
        return;
    }
    let eps = scale.scaled_epsilon();
    lines.retain(MultiPoint::is_valid);
    let ends: Vec<_> = lines.iter().flat_map(|l| [l.points[0], *l.points.last().unwrap()]).collect();
    let trailing = |i: usize| {
        let d = ends[i | 1] - ends[i & !1];
        let backwards = if d.x.abs() >= d.y.abs() { d.x < 0 } else { d.y < 0 };
        (i % 2 == 1) != backwards
    };
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut gaps = vec![];
    for (j, &b) in ends.iter().enumerate() {
        let (x, y) = ((b.x as f64 / max_gap).floor() as i64, (b.y as f64 / max_gap).floor() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(ids) = grid.get(&(x + dx, y + dy)) {
                    for &i in ids {
                        if i / 2 == j / 2 || (!can_reverse && i % 2 == j % 2) {
                            continue;
                        }
                        let d = ends[i].distance_to(b);
                        if d <= max_gap {
                            gaps.push((d > eps, d > eps && (trailing(i) || trailing(j)), d, i, j))
                        }
                    }
                }
            }
        }
        grid.entry((x, y)).or_default().push(j);
    }
    if gaps.is_empty() {
        return;
    }
    // Endpoint indices make each sort key unique.
    gaps.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());
    let segments: Vec<_> = if max_gap > 2. * eps {
        lines.iter().flat_map(|l| l.lines().map(|l| float_line(l.a, l.b))).collect()
    } else {
        vec![]
    };
    let tree = AabbTreeLines::new(&segments);
    let mut joins = vec![];
    let mut partner = vec![None; ends.len()];
    let mut parent: Vec<_> = (0..lines.len()).collect();
    for (_, _, d, a, b) in gaps {
        if partner[a].is_some() || partner[b].is_some() {
            continue;
        }
        let (i, j) = (root(&parent, a / 2), root(&parent, b / 2));
        if i == j {
            continue;
        }
        let (p, q) = (ends[a], ends[b]);
        if d > 2. * eps {
            let ux = (q.x - p.x) as f64 / d;
            let uy = (q.y - p.y) as f64 / d;
            let shift = |v: Point, e: f64| Point::new((v.x as f64 + e * ux) as Coord, (v.y as f64 + e * uy) as Coord);
            let inner = Line::new(shift(p, eps), shift(q, -eps));
            if !tree.intersections(float_line(inner.a, inner.b)).is_empty()
                || joins.iter().any(|&l| segments_intersect(inner, l))
            {
                continue;
            }
        }
        joins.push(Line::new(p, q));
        parent[i] = j;
        partner[a] = Some(b);
        partner[b] = Some(a);
    }
    let mut out = vec![];
    let mut done = vec![false; lines.len()];
    for side in 0..2 {
        for i in 0..lines.len() {
            let mut e = i * 2 + side;
            if done[i] || partner[e].is_some() {
                continue;
            }
            let mut points = vec![];
            loop {
                done[e / 2] = true;
                let line = &mut lines[e / 2];
                if e % 2 == 1 {
                    line.reverse()
                }
                let skip = usize::from(points.last() == line.points.first());
                points.extend_from_slice(&line.points[skip..]);
                let Some(next) = partner[e ^ 1] else { break };
                e = next;
            }
            out.push(Polyline::new(points));
        }
    }
    *lines = out;
}
