//! FillSpiralInset.cpp, constant-width insets.
use super::*;
use std::f64::consts::PI;

fn corner(loop_: &Polygon) -> usize {
    let pts = &loop_.points;
    let n = pts.len();
    let turn = if loop_.is_counter_clockwise() { 1. } else { -1. };
    let (mut best_right, mut best_wide) = (0.08716, 1.);
    let (mut right, mut wide) = (None, 0);
    for i in 0..n {
        let a = pts[i] - pts[(i + n - 1) % n];
        let b = pts[(i + 1) % n] - pts[i];
        if turn * a.cross(b) <= 0. {
            continue;
        }
        let cos = -a.dot(b) / (a.norm_squared().sqrt() * b.norm_squared().sqrt());
        if cos.abs() < best_right {
            best_right = cos.abs();
            right = Some(i)
        }
        if cos > -0.99985 && cos < best_wide {
            best_wide = cos;
            wide = i
        }
    }
    right.unwrap_or(wide)
}
fn clip_length(path: &Polyline, gap: f64) -> f64 {
    let pts = &path.points;
    let a = pts[0] - pts[pts.len() - 2];
    let b = pts[1] - pts[0];
    let angle = a.cross(b).abs().atan2(a.dot(b));
    if angle > PI / 4. && angle < 2. * PI / 3. { gap / angle.sin() } else { gap }
}

fn spirals(loops: &[Polygon], distance: f64, inward: bool) -> Vec<Polyline> {
    let mut out = vec![];
    let mut spiral = Polyline::default();
    let mut inner: Option<&Polygon> = None;
    // The reference has already moved the region into the offset accumulator.
    // Its empty contour rejects hops longer than the unconditional free hop.
    let reachable = |a: Point, b: Point| a.distance_to(b) <= 1.5 * distance;
    let mut flush = |spiral: &mut Polyline, inner: Option<&Polygon>| {
        if let Some(ring) = inner
            && let Some(&last) = spiral.points.last()
        {
            if let Some(c) = ring.centroid()
                && c != last
                && reachable(last, c)
                && ring.contains(c, true)
                && !offset_polygon(ring, -((0.5 * distance) as f32), Join::MITER).is_empty()
            {
                spiral.points.push(c)
            }
            out.push(std::mem::take(spiral));
        }
    };
    for (i, ring) in loops.iter().enumerate() {
        if !ring.is_valid() {
            continue;
        }
        let mut start = corner(ring);
        if let Some(&last) = spiral.points.last() {
            let j = last.nearest_point_index(&ring.points).unwrap();
            let next = ring.points[j];
            if inner.is_some_and(|p| p.contains(next, true)) && reachable(last, next) {
                start = j
            } else {
                flush(&mut spiral, inner.take())
            }
        }
        let mut path = ring.split_at_index(start).unwrap();
        let gap = if i + 1 == loops.len() { 0.5 * distance } else { distance };
        path.clip_end(clip_length(&path, gap));
        if !path.is_valid() {
            continue;
        }
        let skip = usize::from(spiral.points.last() == path.points.first());
        spiral.points.extend_from_slice(&path.points[skip..]);
        inner = Some(ring);
    }
    flush(&mut spiral, inner);
    if !inward {
        for p in &mut out {
            p.reverse()
        }
        out.reverse()
    }
    out
}
impl Fill {
    pub fn spiral_inset(&mut self, surface: &ExPolygon, params: FillParams) -> Vec<Polyline> {
        self.spiral_inset_regions(self.regions(surface), params)
    }
    pub(super) fn spiral_inset_regions(&mut self, regions: Vec<ExPolygon>, params: FillParams) -> Vec<Polyline> {
        let mut out = vec![];
        for region in regions {
            let min = self.scale.scaled(self.spacing);
            let mut step = (min as f32 / params.density) as Coord;
            if min <= 0 || step <= 0 || params.density <= 0. {
                continue;
            }
            if params.density > 0.9999 && !params.dont_adjust {
                step = adjust_solid_spacing(region.extents().size().x, step);
                self.spacing = self.scale.unscaled(step);
            }
            let mut rings = vec![];
            let mut last = vec![region];
            while !last.is_empty() {
                rings.extend(last.paths().map(|p| Polygon::new(p.to_vec())));
                last = offset2_ex(&last, -((step + min / 2) as f32), (min / 2) as f32, Join::MITER);
            }
            out.extend(spirals(
                &union_pt_chained_outside_in(&rings),
                step as f64,
                params.order == SurfaceFillOrder::Inward,
            ));
        }
        out
    }
}

fn clip_wall(p: &mut ThickPolyline, mut distance: f64) {
    let pts = &mut p.path.points;
    while distance > 0. && pts.len() >= 2 {
        let last = pts.pop().unwrap();
        let end = p.width.pop().unwrap();
        let start = p.width.pop().unwrap();
        let v = *pts.last().unwrap() - last;
        let len = v.norm_squared().sqrt();
        if len > distance {
            let t = distance / len;
            pts.push(Point::new((last.x as f64 + v.x as f64 * t) as Coord, (last.y as f64 + v.y as f64 * t) as Coord));
            p.width.extend([start, start + (end - start) * (1. - t)]);
            return;
        }
        distance -= len;
    }
    pts.clear();
    p.width.clear()
}
fn open_wall(w: &ThickPolyline, i: usize) -> ThickPolyline {
    let mut p = w.clone();
    if p.path.points.first() != p.path.points.last() {
        p.path.points.push(p.path.points[0]);
        p.width.extend([*p.width.last().unwrap(), p.width[0]])
    }
    p.start_at_index(i);
    p
}
fn append(dst: &mut ThickPolyline, mut src: ThickPolyline) {
    if let Some(&last) = dst.path.points.last() {
        if last == src.path.points[0] {
            src.path.points.remove(0);
            src.width.drain(..2);
        } else {
            dst.width.extend([*dst.width.last().unwrap(), src.width[0]])
        }
    }
    dst.path.points.append(&mut src.path.points);
    dst.width.append(&mut src.width);
}
pub(super) fn wall_spirals(walls: Vec<Wall>, region: &ExPolygon, d: f64, inward: bool) -> Vec<ThickPolyline> {
    let (closed, open): (Vec<_>, Vec<_>) = walls.into_iter().partition(|w| w.closed);
    let rings: Vec<_> = closed.iter().map(|w| Polygon::new(w.line.path.points.clone())).collect();
    // An inset may surround a hole. Determine parents by containment, not inset number.
    let inside: Vec<Vec<usize>> = rings
        .iter()
        .enumerate()
        .map(|(i, r)| {
            rings
                .iter()
                .enumerate()
                .filter_map(|(j, s)| (i != j && s.contains(r.points[0], true)).then_some(j))
                .collect()
        })
        .collect();
    let n = rings.len();
    let mut children = vec![vec![]; n + 1];
    for (i, parents) in inside.iter().enumerate() {
        let parent = parents.iter().rev().copied().max_by_key(|&j| inside[j].len()).unwrap_or(n);
        children[parent].push(i)
    }
    let mut todo: Vec<_> = children[n].iter().rev().copied().collect();
    let mut order = vec![];
    while let Some(i) = todo.pop() {
        order.push(i);
        todo.extend(children[i].iter().rev().copied())
    }
    let mut spirals = vec![];
    let mut current = ThickPolyline::default();
    let mut inner: Option<&Polygon> = None;
    for (k, &i) in order.iter().enumerate() {
        let r = &rings[i];
        let mut path = if let Some(&p) = current.path.points.last() {
            let j = p.nearest_point_index(&r.points).unwrap();
            let mut path = open_wall(&closed[i].line, j);
            let q = path.path.points[0];
            let hop = p.distance_to(q);
            if !inner.unwrap().contains(q, true)
                || hop > 4. * d
                || hop > 1.5 * d && !diff_pl(&Polyline::new(vec![p, q]), region).is_empty()
            {
                spirals.push(std::mem::take(&mut current));
                path = open_wall(&closed[i].line, corner(r))
            }
            path
        } else {
            open_wall(&closed[i].line, corner(r))
        };
        if path.path.points.len() < 3 {
            continue;
        }
        let gap = clip_length(&path.path, if k + 1 == order.len() { 0.5 * d } else { d });
        clip_wall(&mut path, gap);
        if path.path.is_valid() {
            append(&mut current, path);
            inner = Some(r)
        }
    }
    if current.path.is_valid() {
        spirals.push(current)
    }
    if spirals.is_empty() {
        return open.into_iter().map(|w| w.line).collect();
    }
    if !inward {
        spirals.reverse();
        for p in &mut spirals {
            p.reverse()
        }
    }
    let center = |p: &ThickPolyline| if inward { *p.path.points.last().unwrap() } else { p.path.points[0] };
    let dist = |p: &ThickPolyline, q: Point, flip: bool| {
        (if flip { *p.path.points.last().unwrap() } else { p.path.points[0] } - q).norm_squared()
    };
    let mut beside = vec![vec![]; spirals.len()];
    for w in open {
        let i = (0..spirals.len())
            .min_by_key(|&i| {
                let q = center(&spirals[i]);
                dist(&w.line, q, false).min(dist(&w.line, q, true)).to_bits()
            })
            .unwrap();
        beside[i].push(w.line)
    }
    let mut out = vec![];
    for (p, mut walls) in spirals.into_iter().zip(beside) {
        let mut pos = center(&p);
        for i in 0..walls.len() {
            let (j, flip) = (i..walls.len())
                .flat_map(|j| [(j, false), (j, true)])
                .min_by_key(|&(j, f)| dist(&walls[j], pos, f).to_bits())
                .unwrap();
            walls.swap(i, j);
            if flip {
                walls[i].reverse()
            }
            pos = *walls[i].path.points.last().unwrap();
        }
        if inward {
            out.push(p);
            out.append(&mut walls)
        } else {
            for mut w in walls.into_iter().rev() {
                w.reverse();
                out.push(w)
            }
            out.push(p)
        }
    }
    out
}
