//! GCode/PreciseSeam.cpp. Bind clipped fragments to occurrences of perimeter edges.
use orca_geometry::{ExPolygon, MultiPoint, Point, Polygon, Polyline, intersection_pl};

#[derive(Debug, Clone, Copy)]
struct Interval {
    edge: usize,
    begin: f64,
    end: f64,
    first: Point,
    last: Point,
}
fn interval(p: &[Point], edge: usize, mut first: Point, mut last: Point) -> Option<Interval> {
    let a = p[edge];
    let b = p[(edge + 1) % p.len()];
    let d = b - a;
    let parameter = |q: Point| {
        if q == a {
            return Some(0.);
        }
        if q == b {
            return Some(1.);
        }
        let v = q - a;
        let t = (v.dot(d) / d.norm_squared()).clamp(0., 1.);
        let x = v.x as f64 - t * d.x as f64;
        let y = v.y as f64 - t * d.y as f64;
        (x * x + y * y <= 2.5).then_some(t)
    };
    let mut begin = parameter(first)?;
    let mut end = parameter(last)?;
    if begin == end {
        return None;
    }
    if begin > end {
        std::mem::swap(&mut begin, &mut end);
        std::mem::swap(&mut first, &mut last)
    }
    if begin == 0. {
        first = a
    }
    if end == 1. {
        last = b
    }
    Some(Interval { edge, begin, end, first, last })
}

fn bind(p: &[Point], f: &[Point]) -> Option<Vec<Interval>> {
    let n = p.len();
    if f.len() >= 3 && f.len() <= n + 2 {
        for anchor in (0..n).filter(|&i| p[i] == f[1]) {
            for step in [1, n - 1] {
                let at = |j: usize| (anchor + j * step) % n;
                if !f[1..f.len() - 1].iter().enumerate().all(|(j, &q)| p[at(j)] == q) {
                    continue;
                }
                let first = if step == 1 { (anchor + n - 1) % n } else { anchor };
                if let Some(v) = f
                    .windows(2)
                    .enumerate()
                    .map(|(j, pair)| interval(p, (first + j * step) % n, pair[0], pair[1]))
                    .collect::<Option<Vec<_>>>()
                {
                    return Some(v);
                }
            }
        }
    }
    let mut out = Vec::<Interval>::new();
    let mut forward = true;
    for pair in f.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a == b {
            continue;
        }
        let orientation = |e: usize| (b - a).dot(p[(e + 1) % n] - p[e]) > 0.;
        let item = if let Some(prev) = out.last() {
            let edge = prev.edge;
            let end = if forward { prev.end } else { prev.begin };
            if let Some(mut seg) = interval(p, edge, a, b).filter(|_| orientation(edge) == forward) {
                if forward {
                    seg.begin = end
                } else {
                    seg.end = end
                }
                seg
            } else {
                let vertex = if forward { (edge + 1) % n } else { edge };
                if end != if forward { 1. } else { 0. } || a != p[vertex] {
                    return None;
                }
                let adjacent = if forward { vertex } else { (edge + n - 1) % n };
                interval(p, adjacent, a, b).filter(|_| orientation(adjacent) == forward)?
            }
        } else {
            let item = (0..n).find_map(|i| interval(p, i, a, b))?;
            forward = orientation(item.edge);
            item
        };
        out.push(item)
    }
    (!out.is_empty()).then_some(out)
}
fn snap(p: &[Point], cut: Point, neighbor: Point) -> Option<Point> {
    if p.contains(&cut) || !p.contains(&neighbor) {
        return None;
    }
    if cut.distance_to(neighbor) < 1000. {
        return Some(neighbor);
    }
    let mut target = None;
    for i in (0..p.len()).filter(|&i| p[i] == neighbor) {
        for q in [p[(i + p.len() - 1) % p.len()], p[(i + 1) % p.len()]] {
            if cut.distance_to(q) < 1000. {
                if target.is_some_and(|v| v != q) {
                    return None;
                }
                target = Some(q)
            }
        }
    }
    target
}

#[derive(Default, Debug)]
pub struct Extraction {
    pub valid: bool,
    pub full: bool,
    pub discarded: usize,
    pub recovered: usize,
    runs: Vec<Vec<Interval>>,
}
impl Extraction {
    pub fn segments(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        self.runs.iter().map(|r| (r[0].first, r.last().unwrap().last))
    }
}
pub fn extract(polygon: &Polygon, regions: &[ExPolygon]) -> Extraction {
    let p = &polygon.points;
    let n = p.len();
    let mut out = Extraction::default();
    if n < 3 || (0..n).any(|i| p[i] == p[(i + 1) % n]) {
        return out;
    }
    out.valid = true;
    let mut line = Polyline::new(p.clone());
    line.points.push(p[0]);
    let mut intervals = vec![];
    for region in regions {
        for fragment in intersection_pl(&line, region) {
            let mut f = fragment.points.clone();
            if f.len() < 2 {
                continue;
            }
            if let Some(v) = bind(p, &f) {
                intervals.extend(v);
                continue;
            }
            for _ in 0..2 {
                if f.len() >= 2
                    && let Some(q) = snap(p, f[0], f[1])
                {
                    if q == f[1] {
                        f.remove(0);
                    } else {
                        f[0] = q
                    }
                }
                f.reverse()
            }
            if let Some(v) = bind(p, &f) {
                intervals.extend(v);
                out.recovered += 1
            } else if f.len() < 2 || fragment.length() < 1000. {
                out.recovered += 1
            } else {
                out.discarded += 1
            }
        }
    }
    intervals.sort_by(|a, b| a.edge.cmp(&b.edge).then(a.begin.total_cmp(&b.begin)).then(a.end.total_cmp(&b.end)));
    let mut merged = Vec::<Interval>::new();
    for item in intervals {
        if let Some(prev) = merged.last_mut()
            && prev.edge == item.edge
            && (item.begin <= prev.end || item.first == prev.last)
        {
            if item.end > prev.end {
                prev.end = item.end;
                prev.last = item.last
            }
        } else {
            merged.push(item)
        }
    }
    let position = |edge: usize, t: f64| if t == 1. { ((edge + 1) % n, 0.) } else { (edge, t) };
    let joins = |a: &Interval, b: &Interval| position(a.edge, a.end) == position(b.edge, b.begin);
    out.full = merged.len() == n && merged.iter().enumerate().all(|(i, m)| m.edge == i && m.begin == 0. && m.end == 1.);
    for item in merged {
        if let Some(run) = out.runs.last_mut()
            && joins(run.last().unwrap(), &item)
        {
            run.push(item)
        } else {
            out.runs.push(vec![item])
        }
    }
    if out.runs.len() > 1 && joins(out.runs.last().unwrap().last().unwrap(), &out.runs[0][0]) {
        let mut tail = out.runs.pop().unwrap();
        tail.append(&mut out.runs[0]);
        out.runs[0] = tail;
    }
    if !out.full && out.runs.len() == 1 {
        let a = out.runs[0][0];
        let b = *out.runs[0].last().unwrap();
        if a.first.distance_to(b.last) < 2000. {
            let (i, t) = position(b.edge, b.end);
            let (j, u) = position(a.edge, a.begin);
            let len = |i: usize| p[i].distance_to(p[(i + 1) % n]);
            let gap = if i == j && t <= u {
                (u - t) * len(i)
            } else {
                let mut d = (1. - t) * len(i);
                let mut k = (i + 1) % n;
                while d < 1000. && k != j {
                    d += len(k);
                    k = (k + 1) % n
                }
                d + u * len(j)
            };
            out.full = gap < 1000.
                || (i + 1) % n == j && a.first.distance_to(p[j]) < 1000. && b.last.distance_to(p[j]) < 1000.;
        }
    }
    out
}
#[derive(Clone, Copy, PartialEq)]
pub enum Strong {
    Left,
    Center,
    Right,
}
pub fn insert_strong(polygon: &mut Polygon, regions: &[ExPolygon], mode: Strong) -> Option<Point> {
    let result = extract(polygon, regions);
    place_strong(polygon, result, mode)
}
fn place_strong(polygon: &mut Polygon, result: Extraction, mode: Strong) -> Option<Point> {
    if result.full {
        return None;
    }
    let n = polygon.points.len();
    let mut longest = -1.;
    let mut target = Point::default();
    let mut edge = 0;
    for run in result.runs {
        let length = run.iter().map(|m| m.first.distance_to(m.last)).sum::<f64>();
        let last = run.last().unwrap();
        let mut q = last.last;
        let mut e = if last.end == 1. { (last.edge + 1) % n } else { last.edge };
        if mode == Strong::Left {
            q = run[0].first;
            e = run[0].edge
        }
        if mode == Strong::Center {
            let mut left = length * 0.5;
            for m in &run {
                let d = m.first.distance_to(m.last);
                if left <= d && d > 0. {
                    q = m.first + (m.last - m.first).mul_trunc(left / d);
                    e = m.edge;
                    break;
                }
                left -= d;
            }
        }
        if length > longest || length == longest && (q.y > target.y || q.y == target.y && q.x < target.x) {
            target = q;
            longest = length;
            edge = e
        }
    }
    if longest < 0. {
        return None;
    }
    let i = crate::paint::insert(polygon, edge, target);
    let p = &mut polygon.points;
    let q = p[i];
    refine(p, i, true);
    refine(p, i, false);
    Some(q)
}
fn refine(p: &mut Vec<Point>, i: usize, forward: bool) {
    let q = p[i];
    let e = if forward { i } else { (i + p.len() - 1) % p.len() };
    let d = p[(e + 1) % p.len()] - p[e];
    let len = d.norm_squared().sqrt();
    if len >= 2000. {
        let off = Point::new((1000. * (d.x as f64 / len)) as i64, (1000. * (d.y as f64 / len)) as i64);
        p.insert(e + 1, if forward { q + off } else { q - off });
    }
}

use crate::{Paint, paint::Segment};
use orca_geometry::Scale;
use orca_mesh::slicer::{MeshSlicingParamsEx, slice_mesh_ex};
use orca_model::ModelVolumeType;
use orca_slicer::print::PrintObject;

/// Per-volume diagnostics for one object. A contact alone does not count as reaching a wall.
#[derive(Default, Debug)]
pub struct Usage {
    pub checked: bool,
    pub reached: bool,
    pub fully_blocked: bool,
    pub multiple_intersections: bool,
    pub full_containment: bool,
    pub discarded: usize,
    pub recovered: usize,
}
impl Usage {
    fn record(&mut self, result: &Extraction, strong: bool) {
        if !result.valid {
            return;
        }
        self.checked = true;
        self.reached |= result.full || !result.runs.is_empty() || result.discarded > 0;
        self.discarded += result.discarded;
        self.recovered += result.recovered;
        self.full_containment |= strong && result.full;
        self.multiple_intersections |= strong && !result.full && result.runs.len() > 1;
    }
}

pub(crate) struct Modifiers {
    pub usage: std::collections::BTreeMap<usize, Usage>,
    pub whole_blocker: Option<usize>,
    strong: Vec<(usize, Strong, Vec<Vec<ExPolygon>>)>,
    weak: Vec<(usize, Paint, Vec<Vec<ExPolygon>>)>,
}
impl Modifiers {
    pub fn new(o: &PrintObject, s: Scale) -> Self {
        use ModelVolumeType::*;
        let mut strong = vec![];
        let mut weak = vec![];
        let zs: Vec<_> = o.layers.iter().map(|l| l.slice_z as f32).collect();
        let mut usage = std::collections::BTreeMap::new();
        for (id, v) in o.model.volumes.iter().enumerate() {
            if !v.kind.is_precise_seam_strong() && !v.kind.is_precise_seam_weak() {
                continue;
            }
            usage.insert(id, Usage::default());
            let mut params = MeshSlicingParamsEx::default();
            params.base.scale = s;
            params.base.trafo = o.trafo_centered(s).compose(v.transform);
            let slices = slice_mesh_ex(&v.mesh, &zs, params);
            match v.kind {
                PreciseSeamLeft => strong.push((id, Strong::Left, slices)),
                PreciseSeamRight => strong.push((id, Strong::Right, slices)),
                PreciseSeamCenter => strong.push((id, Strong::Center, slices)),
                PreciseSeamEnforced => weak.push((id, Paint::Enforced, slices)),
                PreciseSeamBlocked => weak.push((id, Paint::Blocked, slices)),
                PreciseSeamNeutral => weak.push((id, Paint::Neutral, slices)),
                _ => unreachable!(),
            }
        }
        weak.reverse();
        Self { strong, weak, usage, whole_blocker: None }
    }
    pub fn active(&self) -> bool {
        !self.strong.is_empty() || !self.weak.is_empty()
    }
    pub fn apply(&mut self, l: usize, poly: &mut Polygon, s: Scale) -> (Option<Point>, Vec<Segment>) {
        self.whole_blocker = None;
        for (id, kind, slices) in &self.strong {
            let Some(zones) = slices.get(l) else { continue };
            let result = extract(poly, zones);
            self.usage.get_mut(id).unwrap().record(&result, true);
            if let Some(q) = place_strong(poly, result, *kind) {
                return (Some(q), vec![]);
            }
        }
        let mut segments = vec![];
        let mut cuts = vec![];
        for &(id, paint, ref slices) in &self.weak {
            let Some(zones) = slices.get(l) else { continue };
            let result = extract(poly, zones);
            self.usage.get_mut(&id).unwrap().record(&result, false);
            if result.full {
                self.whole_blocker = (paint == Paint::Blocked).then_some(id);
                segments.push(Segment { paint, ends: None });
                continue;
            }
            for run in result.runs {
                let a = run[0];
                let b = *run.last().unwrap();
                cuts.push((a.edge, a.begin, segments.len(), 0));
                let (edge, t) = if b.end == 1. { ((b.edge + 1) % poly.points.len(), 0.) } else { (b.edge, b.end) };
                cuts.push((edge, t, segments.len(), 1));
                segments.push(Segment { paint, ends: Some([a.first, b.last]) })
            }
        }
        if segments.is_empty() {
            return (None, segments);
        }
        cuts.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
        for (edge, _, i, side) in cuts {
            let point = &mut segments[i].ends.as_mut().unwrap()[side];
            let index = crate::paint::insert(poly, edge, *point);
            *point = poly.points[index];
        }
        let p = &mut poly.points;
        for i in (0..p.len()).rev() {
            let before = segments.iter().any(|s| s.ends.is_some_and(|e| e[0] == p[i]));
            let after = segments.iter().any(|s| s.ends.is_some_and(|e| e[1] == p[i]));
            if after {
                refine(p, i, true)
            }
            if before {
                refine(p, i, false)
            }
        }
        let mut types = vec![Paint::Neutral; p.len()];
        for seg in &segments {
            let Some([a, b]) = seg.ends else {
                types.fill(seg.paint);
                continue;
            };
            let Some(mut i) = p.iter().position(|&v| v == a) else { continue };
            let Some(end) = p.iter().position(|&v| v == b) else { continue };
            while i != end {
                types[i] = seg.paint;
                i = (i + 1) % p.len()
            }
        }
        if types.contains(&Paint::Enforced) {
            let mut out = vec![];
            let step = s.scale(f64::from(0.2f32));
            for (i, &a) in p.iter().enumerate() {
                out.push(a);
                if types[i] != Paint::Enforced {
                    continue;
                }
                let d = p[(i + 1) % p.len()] - a;
                let len = d.norm_squared().sqrt();
                if len <= step {
                    continue;
                }
                let count = (len / step).ceil() as usize;
                let dl = len / count as f64;
                let (mut x, mut y) = (a.x as f64, a.y as f64);
                for _ in 1..count {
                    x += d.x as f64 / len * dl;
                    y += d.y as f64 / len * dl;
                    out.push(Point::new(x as i64, y as i64))
                }
            }
            *p = out;
        }
        (None, segments)
    }
}

/// Combine warnings in print order. Instances can share a model volume.
pub fn warning(print: &orca_slicer::print::Print, placers: &[crate::placer::Placer]) -> String {
    const TYPES: [&str; 6] =
        ["Seam Center", "Seam Left", "Seam Right", "Seam Enforced", "Seam Blocked", "Seam Neutral"];
    let mut reasons = [[false; 6]; 3];
    let mut seen = std::collections::HashMap::new();
    let mut volumes = vec![];
    assert_eq!(print.objects.len(), placers.len());
    for (object, placer) in print.objects.iter().zip(placers) {
        for (&id, u) in &placer.modifier_usage {
            let v = &object.model.volumes[id];
            let i = (v.kind as i32 - ModelVolumeType::PreciseSeamCenter as i32) as usize;
            reasons[0][i] |= u.discarded != 0;
            reasons[1][i] |= u.multiple_intersections;
            reasons[2][i] |= u.full_containment;
            let index = *seen.entry(v.id).or_insert_with(|| {
                volumes.push((&v.name, &object.model.name, Usage::default()));
                volumes.len() - 1
            });
            let entry = &mut volumes[index].2;
            entry.checked |= u.checked;
            entry.reached |= u.reached;
            entry.fully_blocked |= u.fully_blocked;
        }
    }
    let mut parts = vec![];
    for (mask, text) in reasons.into_iter().zip([
        "failed to process some intersections",
        "multiple intersections with a perimeter, only one was used",
        "a perimeter is fully inside a modifier, the modifier was not applied to it",
    ]) {
        let names = TYPES.into_iter().zip(mask).filter_map(|(name, used)| used.then_some(name)).collect::<Vec<_>>();
        if !names.is_empty() {
            parts.push(format!("{text} ({})", names.join(", ")))
        }
    }
    for blocked in [true, false] {
        let mut matches =
            volumes.iter().filter(|(_, _, u)| if blocked { u.fully_blocked } else { u.checked && !u.reached });
        let Some((name, object, _)) = matches.next() else { continue };
        let count = matches.count() + 1;
        let total = if count > 1 { format!(" ({count} in total)") } else { String::new() };
        let who = format!("modifier \"{name}\" of \"{object}\"{total}");
        parts.push(if blocked {
            format!("Seam Blocked {who} covers an entire perimeter")
        } else {
            format!("{who} had no effect on the seam (it might not reach the centerline of the printed perimeter)")
        });
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("Precise Seam: {}. Seam placement may differ from expected.", parts.join("; "))
    }
}
