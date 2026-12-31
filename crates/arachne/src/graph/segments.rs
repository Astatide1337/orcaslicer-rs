//! SkeletalTrapezoidation.cpp: propagate beadings, place and connect junctions.
use super::{Graph, fraction};
use crate::{Beading, ExtrusionLine, Junction, Strategy};
use orca_clipper2::libstdcxx_sort::{pop_heap_by, push_heap_by, sort_by};
use orca_geometry::Point;

#[derive(Clone, Default)]
struct Propagation {
    b: Beading,
    bottom: i64,
    top: i64,
}
fn interpolate(a: &Beading, r: f64, b: &Beading, switch: Option<i64>) -> Beading {
    let mut result = if a.total_thickness > b.total_thickness { a.clone() } else { b.clone() };
    // Only the right term of each sum is evaluated in single precision.
    let mix = |x: i64, y: i64| (r * x as f64 + ((1. - r) as f32 * y as f32) as f64) as i64;
    for i in 0..a.widths.len().min(b.widths.len()) {
        let (x, y) = (a.widths[i], b.widths[i]);
        result.widths[i] = if x == 0 || y == 0 { 0 } else { mix(x, y) };
        result.locations[i] = mix(a.locations[i], b.locations[i]);
    }
    if let Some(radius) = switch
        && let Some(i) = a.locations.iter().rposition(|&x| x < radius)
        && i + 1 < a.locations.len()
        && result.locations.get(i).is_some_and(|&x| x > radius)
        && let Some(&y) = b.locations.get(i)
    {
        let ratio = (radius - y) as f32 / (a.locations[i] - y) as f32;
        return interpolate(a, ((ratio as f64 + 0.1).min(1.) as f32) as f64, b, None);
    }
    result
}
fn close(a: Point, b: Point, d: i64) -> bool {
    let v = a - b;
    v.x.abs() <= d && v.y.abs() <= d && v.x * v.x + v.y * v.y <= d * d
}
fn add(paths: &mut Vec<Vec<ExtrusionLine>>, pair: [Junction; 2], odd: bool, new: bool, branch: [bool; 2], snap: i64) {
    let [a, b] = pair;
    if a == b {
        return;
    }
    let inset = a.perimeter_index;
    if inset >= paths.len() {
        paths.resize_with(inset + 1, Vec::new)
    }
    let lines = &mut paths[inset];
    if !new
        && let Some(line) = lines.last_mut()
        && line.odd == odd
        && let Some(&last) = line.junctions.last()
        && last.perimeter_index == inset
    {
        for i in 0..=usize::from(odd) {
            let j = pair[i];
            if !branch[i] && close(last.p, j.p, snap) && (last.width - j.width).abs() < snap {
                line.junctions.push(pair[1 - i]);
                return;
            }
        }
    }
    lines.push(ExtrusionLine { inset, odd, closed: false, junctions: vec![a, b] });
}
impl Graph {
    fn nearest(&self, v: usize, max: i64, values: &[Option<Propagation>]) -> Option<usize> {
        let mut queue = Vec::new();
        let cmp = |a: &(i64, usize), b: &(i64, usize)| b.0.cmp(&a.0);
        for i in self.around(v) {
            queue.push((self.length(i), i));
            push_heap_by(&mut queue, cmp)
        }
        for _ in 0..1000 {
            if queue.is_empty() {
                break;
            }
            pop_heap_by(&mut queue, cmp);
            let (d, i) = queue.pop()?;
            if d > max {
                break;
            }
            let u = self.edges[i].to;
            if values[u].is_some() {
                return Some(u);
            }
            for j in self.outgoing(i) {
                queue.push((d + self.length(j), j));
                push_heap_by(&mut queue, cmp)
            }
        }
        None
    }
    fn assigned(&mut self, v: usize, s: &Strategy, values: &mut [Option<Propagation>]) -> usize {
        if values[v].is_some() {
            return v;
        }
        if self.nodes[v].count == -1 {
            if let Some(id) = self.nearest(v, s.scale.scaled(0.1), values) {
                return id;
            }
            let d = self.around(v).map(|i| self.nodes[self.edges[i].to].radius + self.length(i)).min().unwrap();
            self.nodes[v].count = s.optimal_count(d * 2);
        }
        let a = self.nodes[v];
        values[v] = Some(Propagation { b: s.compute(2 * a.radius, a.count), ..Default::default() });
        v
    }
    fn propagate(&mut self, s: &Strategy, dist: i64) -> Vec<Option<Propagation>> {
        let mut order: Vec<_> = (0..self.edges.len())
            .filter(|&i| {
                let e = self.edges[i];
                e.prev.is_some() && e.next.is_some() && self.upward(i)
            })
            .collect();
        let key = |i: usize| {
            let e = self.edges[i];
            let r = self.nodes[e.to].radius;
            let level = r == self.nodes[e.from].radius;
            let d = if level {
                self.distance_up(i).unwrap_or(i64::MAX).min(self.distance_up(e.twin).unwrap_or(i64::MAX))
                    - self.length(i)
            } else {
                0
            };
            (-r, !level, d)
        };
        sort_by(&mut order, |&a, &b| key(a).cmp(&key(b)));
        let mut values: Vec<_> = self
            .nodes
            .iter()
            .map(|v| {
                if v.count <= 0 {
                    return None;
                }
                let mut b = s.compute(v.radius * 2, v.count);
                if v.ratio != 0. {
                    b = interpolate(&b, 1. - v.ratio as f64, &s.compute(v.radius * 2, v.count + 1), None)
                }
                Some(Propagation { b, ..Default::default() })
            })
            .collect();
        for &i in order.iter().rev() {
            let e = self.edges[i];
            if self.nodes[e.to].count < 0
                && values[e.to].is_none()
                && let Some(mut a) = values[e.from].clone()
            {
                a.bottom += self.length(i);
                values[e.to] = Some(a)
            }
        }
        for i in order {
            let mut e = self.edges[i];
            if e.central {
                continue;
            }
            if self.nodes[e.from].radius == self.nodes[e.to].radius
                && values[e.from].is_some()
                && values[e.to].is_none()
            {
                e = self.edges[e.twin]
            }
            let len = self.length(i);
            let source = self.assigned(e.to, s, &mut values);
            let mut top = values[source].clone().unwrap();
            if let Some(bottom) = &values[e.from] {
                let total = top.top + len + bottom.bottom;
                let r = (bottom.bottom as f32 / total.min(dist) as f32).max(0.) as f64;
                if r < 1. {
                    let b = interpolate(&top.b, r, &bottom.b, Some(self.nodes[e.from].radius));
                    values[e.from] = Some(Propagation { b, ..Default::default() });
                    continue;
                }
            }
            top.top += len;
            values[e.from] = Some(top);
        }
        values
    }
    pub fn segments(&mut self, s: &Strategy, dist: i64) -> Vec<Vec<ExtrusionLine>> {
        let mut values = self.propagate(s, dist);
        let tolerance = s.scale.scaled(0.005);
        let mut junctions = vec![Vec::new(); self.edges.len()];
        for (i, list) in junctions.iter_mut().enumerate() {
            let e = self.edges[i];
            let (a, b) = (self.nodes[e.to], self.nodes[e.from]);
            if a.radius <= b.radius || (a.count == b.count && b.count >= 0) {
                continue;
            }
            let v = self.assigned(e.to, s, &mut values);
            let bead = &values[v].as_ref().unwrap().b;
            let loc = &bead.locations;
            let mut count = loc.len().div_ceil(2);
            while count > 0 && loc[count - 1] > a.radius + 1 {
                count -= 1
            }
            if count < loc.len() && loc[count] <= a.radius + tolerance && bead.total_thickness < a.radius + tolerance {
                count += 1
            }
            for k in (0..count).rev() {
                let r = loc[k];
                if r < b.radius {
                    break;
                }
                let p = if r > a.radius - tolerance {
                    a.p
                } else {
                    a.p + fraction(b.p - a.p, r - a.radius, b.radius - a.radius)
                };
                list.push(Junction { p, width: bead.widths[k], perimeter_index: k })
            }
        }
        let mut paths = self.connect(&junctions, s);
        for (v, value) in values.into_iter().enumerate() {
            let Some(value) = value else { continue };
            let n = value.b.widths.len();
            if n % 2 == 0 || !self.maximum(v, true) || self.around(v).any(|i| self.edges[i].central) {
                continue;
            }
            let inset = n / 2;
            let width = value.b.widths[inset];
            let r = (width / 8) as f32;
            if inset >= paths.len() {
                paths.resize_with(inset + 1, Vec::new)
            }
            let junctions = (0..6)
                .map(|k| {
                    let a = (std::f64::consts::TAU / 6. * k as f64) as f32;
                    Junction {
                        p: self.nodes[v].p + Point::rounded((r * a.cos()) as f64, (r * a.sin()) as f64),
                        width,
                        perimeter_index: inset,
                    }
                })
                .collect();
            paths[inset].push(ExtrusionLine { inset, odd: true, closed: false, junctions });
        }
        paths
    }
    fn connect(&self, junctions: &[Vec<Junction>], s: &Strategy) -> Vec<Vec<ExtrusionLine>> {
        let tol = s.scale.scaled(0.005);
        let mut paths = Vec::new();
        // unordered_dense iterates insertion order and fills erased slots from the back.
        let mut pending = Vec::new();
        let mut index = vec![0; self.edges.len()];
        let mut passed = vec![false; self.edges.len()];
        for (i, e) in self.edges.iter().enumerate() {
            if e.prev.is_none() {
                index[i] = pending.len();
                pending.push(i)
            }
        }
        while let Some(&start) = pending.first() {
            let mut i = start;
            loop {
                let slot = index[i];
                pending.swap_remove(slot);
                if slot < pending.len() {
                    index[pending[slot]] = slot
                }
                let mut end = i;
                let mut peak = i;
                while let Some(j) = self.edges[end].next {
                    end = j;
                    if self.nodes[self.edges[j].to].radius > self.nodes[self.edges[peak].to].radius {
                        peak = j
                    }
                }
                if peak == end && self.nodes[self.edges[end].to].radius - tol < self.nodes[self.edges[end].from].radius
                {
                    peak = self.edges[end].prev.unwrap()
                }
                let next = self.edges[peak].next.unwrap();
                let join = |id: usize, other: Option<usize>| {
                    let mut v = junctions[id].clone();
                    if let Some(k) = other
                        && let Some(first) = junctions[k].first()
                    {
                        while v.last().is_some_and(|x| x.perimeter_index <= first.perimeter_index) {
                            v.pop();
                        }
                        v.extend_from_slice(&junctions[k]);
                    }
                    v
                };
                let from = join(peak, self.edges[peak].prev);
                let to = join(self.edges[next].twin, self.edges[next].next.map(|j| self.edges[j].twin));
                let n = from.len().min(to.len());
                let mid = self.edges[i].next.unwrap();
                for (k, (&a, &b)) in from.iter().rev().zip(to.iter().rev()).enumerate() {
                    let ends = [(self.edges[i].to, a), (self.edges[end].from, b)];
                    let odd = ends.map(|(id, j)| {
                        let v = self.nodes[id];
                        v.count > 0 && v.count % 2 == 1 && v.ratio == 0. && k + 1 == n && close(j.p, v.p, tol)
                    });
                    let both = odd[0] && odd[1];
                    if both && passed[self.edges[mid].twin] {
                        continue;
                    }
                    let branches =
                        [0, 1].map(|h| odd[h] && self.around(ends[h].0).filter(|&e| self.edges[e].central).count() > 2);
                    passed[mid] = true;
                    add(&mut paths, [a, b], both, i == start, branches, s.scale.scaled(0.01));
                }
                i = self.edges[end].twin;
                if i == start {
                    break;
                }
            }
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// test_arachne_walls.cpp: the merged beading follows the thicker side, which may have fewer
    /// insets than the index taken from the other side.
    #[test]
    fn interpolation_tolerates_a_thicker_side_with_fewer_insets() {
        let mm = |x: f64| orca_geometry::Scale::Standard.scaled(x);
        let beading = |thickness, locations: &[f64]| Beading {
            total_thickness: mm(thickness),
            widths: vec![mm(0.42); locations.len()],
            locations: locations.iter().map(|&x| mm(x)).collect(),
            left_over: 0,
        };
        let left = beading(1.0, &[0.1, 0.3, 0.5, 0.7]);
        let right = beading(2.0, &[0.1, 0.3]);
        // Just past the third location of `left`, past the end of the merged beading.
        assert_eq!(interpolate(&left, 0.5, &right, Some(mm(0.6))), interpolate(&left, 0.5, &right, None));
    }
}
