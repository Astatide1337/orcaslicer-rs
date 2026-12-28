//! Fill.cpp: separate short vibrating sweeps from line-based solid infill.
use super::SurfaceFill;
use orca_config::enums::InfillPattern::{AlignedRectilinear, Monotonic, MonotonicLine, Rectilinear};
use orca_geometry::*;
use std::collections::VecDeque;

#[derive(Default, Clone, Copy)]
struct State {
    skips: usize,
    short: usize,
    touches_long: bool,
}
struct Node {
    line: Line,
    short: bool,
    removed: bool,
    prev: Vec<usize>,
    next: Vec<usize>,
    state: State,
}

fn filter_vibrating_extrusions(sections: &mut [Vec<Line>], scale: Scale) {
    let mut nodes: Vec<Node> = vec![];
    let mut spans = vec![];
    let mut previous = 0usize..0;
    for section in sections.iter() {
        let start = nodes.len();
        for (k, &line) in section.iter().enumerate() {
            let mut prev = vec![];
            for j in previous.clone() {
                let other = &mut nodes[j];
                if line.a.y <= other.line.b.y && other.line.a.y <= line.b.y {
                    other.next.push(start + k);
                    prev.push(j)
                }
            }
            nodes.push(Node {
                line,
                short: line.length() < scale.scale(4.),
                removed: false,
                prev,
                next: vec![],
                state: State::default(),
            });
        }
        previous = start..nodes.len();
        spans.push(previous.clone());
    }
    for (i, span) in spans.iter().enumerate() {
        for id in span.clone() {
            let n = &nodes[id];
            if !n.removed && n.short {
                nodes[id].state = State {
                    short: 1,
                    skips: 0,
                    touches_long: n.prev.iter().any(|&p| !nodes[p].removed && !nodes[p].short),
                };
            }
        }
        for j in i..spans.len() {
            if let Some(next) = spans.get(j + 1) {
                for id in next.clone() {
                    nodes[id].state = State::default()
                }
            }
            let mut propagated = false;
            for id in spans[j].clone() {
                let state = nodes[id].state;
                if nodes[id].removed || state.short == 0 {
                    continue;
                }
                for idx in 0..nodes[id].next.len() {
                    let next = nodes[id].next[idx];
                    let n = &mut nodes[next];
                    if n.removed || (!n.short && state.skips >= 2) {
                        continue;
                    }
                    propagated = true;
                    let count = state.short + usize::from(n.short);
                    let skips = state.skips + usize::from(!n.short);
                    if n.state.short > 0 {
                        // Both assignments in the original update the skip counter.
                        n.state.skips = n.state.skips.max(count).min(skips);
                        n.state.touches_long &= state.touches_long;
                    } else {
                        n.state = State { short: count, skips, touches_long: state.touches_long }
                    }
                }
                let mut queue = VecDeque::from([id]);
                while let Some(k) = queue.pop_front() {
                    let n = &nodes[k];
                    if !n.removed
                        && n.short
                        && (n.state.short > 5
                            || (!n.prev.iter().any(|&p| nodes[p].state.touches_long)
                                && !n.next.iter().any(|&p| !nodes[p].removed)))
                    {
                        queue.extend(n.prev.iter().copied());
                        nodes[k].removed = true;
                    }
                }
            }
            if !propagated {
                break;
            }
        }
    }
    for (section, span) in sections.iter_mut().zip(spans) {
        *section = nodes[span].iter().filter(|n| !n.removed).map(|n| n.line).collect()
    }
}

fn trace(sections: Vec<Vec<Line>>, step: Coord) -> Vec<Polygon> {
    let mut active: Vec<[Vec<Point>; 2]> = vec![];
    let mut result = vec![];
    let dx = Point::new(step / 2, 0);
    let dy = Point::new(0, (step + 1) / 2);
    let close = |[mut low, high]: [Vec<Point>; 2]| {
        low.extend(high.into_iter().rev());
        Polygon::new(low)
    };
    for mut slice in sections {
        for l in &mut slice {
            l.a = l.a - dy;
            l.b = l.b + dy;
        }
        let mut used = vec![false; slice.len()];
        let mut next = vec![];
        for mut pair in active {
            let begin = slice.partition_point(|s| s.b.y <= pair[0].last().unwrap().y);
            let end = slice.partition_point(|s| s.a.y <= pair[1].last().unwrap().y);
            if (begin..end).any(|k| !used[k]) {
                // Upstream uses the first candidate even when a later one was unused.
                used[begin] = true;
                for (path, q) in pair.iter_mut().zip([slice[begin].a, slice[begin].b]) {
                    let last = *path.last().unwrap();
                    if (last - q).norm_squared() >= (2. * step as f64).powi(2) {
                        path.extend([last + dx, q - dx]);
                    }
                    path.push(q);
                }
                next.push(pair);
            } else {
                for path in &mut pair {
                    path.push(*path.last().unwrap() + dx)
                }
                result.push(close(pair));
            }
        }
        for (s, taken) in slice.into_iter().zip(used) {
            if !taken {
                next.push([vec![s.a - dx, s.a], vec![s.b - dx, s.b]])
            }
        }
        active = next;
    }
    result.extend(active.into_iter().map(close));
    result
}

pub(super) fn split_solid_surface(id: usize, g: &SurfaceFill, scale: Scale) -> (Vec<ExPolygon>, Vec<ExPolygon>) {
    let step = scale.scaled(g.spacing);
    let d = step as f32;
    let mut normal = vec![];
    let mut narrow = vec![];
    if !matches!(g.pattern, Rectilinear | AlignedRectilinear | Monotonic | MonotonicLine) {
        for e in &g.expolygons {
            let inner = intersection(e, &opening(e, d, d, Join::MITER));
            if inner.is_empty() {
                narrow.push(e.clone());
                continue;
            }
            let area = union_ex(&inner);
            narrow.extend(diff_ex(e, &area));
            normal.extend(intersection_ex(e, &area));
        }
        return (normal, narrow);
    }
    let mut base = (g.angle + std::f32::consts::FRAC_PI_2) as f64;
    if g.pattern != AlignedRectilinear && (id / usize::from(g.surface.thickness_layers.max(1))) % 2 == 1 {
        base += std::f32::consts::FRAC_PI_2 as f64
    }
    let rotation = std::f64::consts::PI - base;
    let mut reconstructed = vec![];
    for e in &g.expolygons {
        let mut area = e.clone();
        area.rotate(rotation, Point::new(0, 0));
        let b = area.extents();
        let inner = intersection(&area, &opening(&area, 2. * d, 3. * d, Join::MITER));
        let walls = offset(&inner, -0.5 * d, Join::MITER);
        let mut sections = vec![];
        for x in (b.min.x..b.max.x).step_by(step.max(1) as usize) {
            let scan = Line::new(Point::new(x, b.min.y), Point::new(x, b.max.y));
            let mut hits: Vec<_> =
                walls.iter().flat_map(MultiPoint::lines).filter_map(|l| scan.intersection(l)).collect();
            hits.sort_by_key(|p| p.y);
            let mut lines = vec![];
            for w in hits.windows(2) {
                if w[1].y - w[0].y <= step {
                    continue;
                }
                let q = Point::new(x, (w[0].y + w[1].y) / 2);
                if walls.iter().filter(|p| p.contains(q, false)).count() % 2 == 1 {
                    lines.push(Line::new(w[0], w[1]))
                }
            }
            sections.push(lines)
        }
        filter_vibrating_extrusions(&mut sections, scale);
        reconstructed.extend(trace(sections, step));
    }
    for p in &mut reconstructed {
        p.rotate(-rotation, Point::new(0, 0))
    }
    let mut areas = union_safety_offset_ex(&reconstructed);
    for part in diff_ex(&g.expolygons, &areas) {
        if offset_ex(&part, -0.5 * d, Join::MITER).is_empty()
            && !intersection_ex(&areas, &offset_ex(&part, 0.3 * d, Join::MITER)).is_empty()
        {
            areas.push(part)
        } else {
            narrow.push(part)
        }
    }
    if !narrow.is_empty() {
        normal = intersection_ex(&offset_ex(&areas, 0.5 * d, Join::MITER), &g.expolygons)
    }
    (normal, narrow)
}
