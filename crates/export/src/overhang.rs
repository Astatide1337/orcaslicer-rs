//! GCode/ExtrusionProcessor.hpp: how far each part of a path hangs over the layer below, and how fast it may print.
use orca_config::option::FloatOrPercent;
use orca_geometry::*;
use orca_slicer::print::{CurledLine, Layer};
use orca_toolpath::ExtrusionPath;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
pub struct ProcessedPoint {
    pub p: Point3,
    pub speed: f32,
    pub overlap: f32,
}

#[derive(Clone, Copy)]
struct Extended {
    position: [f64; 3],
    distance: f32,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn along(a: [f64; 3], v: [f64; 3], t: f64) -> [f64; 3] {
    [a[0] + t * v[0], a[1] + t * v[1], a[2] + t * v[2]]
}
/// Eigen adds three doubles from the left, but the squares of three floats from the right.
fn norm([x, y, z]: [f64; 3]) -> f64 {
    (x * x + y * y + z * z).sqrt()
}

/// The outlines of the layer below, at height zero.
pub struct Boundaries(AabbTreeLines<'static>);
impl Boundaries {
    pub fn new(islands: &[ExPolygon], scale: Scale) -> Self {
        let f = |p: Point| [scale.unscaled(p.x), scale.unscaled(p.y)];
        let lines = islands.iter().flat_map(ExPolygon::lines).map(|l| Linef { a: f(l.a), b: f(l.b) });
        Self(AabbTreeLines::from(lines.collect::<Vec<_>>()))
    }
    fn signed_distance(&self, [x, y, z]: [f64; 3]) -> f64 {
        self.0.signed_distance_at_height([x, y], z)
    }
    /// Where a line crosses the outlines, from its start to its end.
    fn crossings(&self, a: [f64; 3], b: [f64; 3]) -> Vec<[f64; 3]> {
        if a[2].min(b[2]) > 0. || a[2].max(b[2]) < 0. {
            return vec![];
        }
        let line = Linef { a: [a[0], a[1]], b: [b[0], b[1]] };
        let v = sub(b, a);
        // The crossing of the reference has a height too, which counts for the order.
        let mut hits: Vec<_> = self
            .0
            .intersection_parameters(line)
            .into_iter()
            .map(|(t, _)| along(a, v, t))
            .map(|p| (norm2(sub(p, a)), p))
            .collect();
        orca_clipper2::libstdcxx_sort::sort_by(&mut hits, |a, b| a.0.total_cmp(&b.0));
        hits.into_iter().map(|(_, p)| p).collect()
    }
}
fn norm2([x, y, z]: [f64; 3]) -> f64 {
    x * x + y * y + z * z
}

struct Sampler<'a> {
    below: &'a Boundaries,
    offset: f32,
    min_spacing: f64,
    fan_overlap: f32,
    width_inv: f32,
    speed: &'a dyn Fn(f32) -> f32,
}
impl Sampler<'_> {
    fn point(&self, position: [f64; 3]) -> Extended {
        Extended { position, distance: (self.below.signed_distance(position) + f64::from(self.offset)) as f32 }
    }
    fn fan_on(&self, distance: f32) -> bool {
        self.fan_overlap >= 0. && 1. - distance * self.width_inv <= self.fan_overlap
    }
    fn alike(&self, a: f32, b: f32) -> bool {
        ((self.speed)(a) - (self.speed)(b)).abs() <= 1. && self.fan_on(a) == self.fan_on(b)
    }
    fn slower_or_cooled(&self, a: f32, b: f32) -> bool {
        (self.speed)(a) < (self.speed)(b) - 1. || self.fan_on(a) && !self.fan_on(b)
    }
    fn apart(&self, a: [f64; 3], b: [f64; 3]) -> bool {
        norm(sub(a, b)) > self.min_spacing
    }

    /// The points of the path and where it crosses the outlines below.
    fn with_crossings(&self, points: &[[f64; 3]]) -> Vec<Extended> {
        let hangs = |p: Extended| f64::from(p.distance) > f64::from(self.offset) + EPSILON;
        let mut out = vec![self.point(points[0])];
        for &p in &points[1..] {
            let next = self.point(p);
            let previous = out[out.len() - 1];
            if hangs(previous) != hangs(next) {
                for position in self.below.crossings(previous.position, next.position) {
                    if self.apart(position, previous.position) && self.apart(next.position, position) {
                        out.push(Extended { position, distance: self.offset });
                    }
                }
            }
            out.push(next);
        }
        out
    }

    /// Looks inside long segments for places where the speed or the fan changes.
    fn probe(&self, points: Vec<Extended>) -> Vec<Extended> {
        let max_spacing = f64::max(2., 4. * self.min_spacing);
        let mut out = vec![points[0]];
        for w in points.windows(2) {
            let [current, next] = [w[0], w[1]];
            let step = sub(next.position, current.position);
            let length = norm(step);
            let mut inner: Vec<(f64, f32)> = vec![];
            let mut pending = vec![];
            if length >= max_spacing {
                pending.push((0., 1., 10));
            }
            while let Some((t0, t1, depth)) = pending.pop() {
                if depth <= 0 || (t1 - t0) * length < max_spacing {
                    continue;
                }
                let t = 0.5 * (t0 + t1);
                inner.push((t, self.point(along(current.position, step, t)).distance));
                pending.extend([(t0, t, depth - 1), (t, t1, depth - 1)]);
            }
            inner.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut before = current.distance;
            let mut at_start = true;
            for i in 0..inner.len() {
                let (t, sample) = inner[i];
                let at_end = i + 1 == inner.len();
                let after = if at_end { next.distance } else { inner[i + 1].1 };
                if !self.alike(sample, before) && (!at_start || self.slower_or_cooled(sample, before))
                    || !self.alike(sample, after) && (!at_end || self.slower_or_cooled(sample, after))
                {
                    out.push(Extended { position: along(current.position, step, t), distance: sample });
                    before = sample;
                    at_start = false;
                }
            }
            out.push(next);
        }
        out
    }

    /// Cuts segments that start or end near an edge of the layer below.
    fn split_near_edges(&self, points: &[Extended]) -> Vec<Extended> {
        let near = |d: f32| d > -self.offset && d < self.offset + 2.;
        let mut out = vec![points[0]];
        for w in points.windows(2) {
            let [current, next] = [w[0], w[1]];
            let length = norm(sub(next.position, current.position));
            if (near(current.distance) || near(next.distance))
                && length >= 2.
                && (self.slower_or_cooled(current.distance, 0.) || self.slower_or_cooled(next.distance, 0.))
            {
                let a0 = (f64::from(current.distance + 3. * self.offset) / length).clamp(0., 1.);
                let a1 = (1. - f64::from(next.distance + 3. * self.offset) / length).clamp(0., 1.);
                let [t0, t1] = [a0.min(a1), a0.max(a1)];
                let cut = |t: f64| {
                    let p = self.point(along(current.position, sub(next.position, current.position), t));
                    (self.apart(p.position, current.position) && self.apart(next.position, p.position)).then_some(p)
                };
                let mut first = if t0 >= 1. { None } else { cut(t0) };
                let mut second = if t1 <= 0. { None } else { cut(t1) };
                if let Some(p) = first
                    && self.alike(p.distance, current.distance)
                    && self.alike(p.distance, second.unwrap_or(next).distance)
                {
                    first = None;
                }
                if let Some(p) = second
                    && self.alike(p.distance, first.unwrap_or(current).distance)
                    && self.alike(p.distance, next.distance)
                {
                    second = None;
                }
                if let (Some(a), Some(b)) = (first, second)
                    && !self.apart(b.position, a.position)
                {
                    second = None;
                }
                out.extend(first);
                out.extend(second);
            }
            out.push(next);
        }
        out
    }
}

struct Below {
    source: usize,
    boundaries: Boundaries,
    curled: Vec<CurledLine>,
    curled_tree: ScaledLines,
}

/// Remembers the layer below for each object, by the address or index the caller chooses.
#[derive(Default)]
pub struct Estimator {
    layers: HashMap<usize, Option<Below>>,
}

pub struct SpeedLimits<'a> {
    /// The part of the line width that lies on the layer below, in percent, and the speeds for it.
    pub overlaps: &'a [f64],
    pub speeds: &'a [FloatOrPercent],
    pub external_perimeter_speed: f32,
    pub original_speed: f32,
    pub slow_down_for_curled_edges: bool,
    pub fan_overlap: f32,
}

impl Estimator {
    /// `below` is the layer under the one that is printed next, with its index.
    pub fn prepare(&mut self, object: usize, below: Option<(usize, &Layer)>, scale: Scale) {
        let kept = self.layers.get(&object).and_then(|l| l.as_ref()).map(|l| l.source);
        if kept.is_some() && kept == below.map(|b| b.0) {
            return;
        }
        let below = below.map(|(source, layer)| Below {
            source,
            boundaries: Boundaries::new(&layer.lslices, scale),
            curled: layer.curled_lines.clone(),
            curled_tree: ScaledLines::new(layer.curled_lines.iter().map(|c| c.line)),
        });
        self.layers.insert(object, below);
    }

    pub fn estimate(
        &self,
        object: usize,
        path: &ExtrusionPath,
        limits: &SpeedLimits<'_>,
        scale: Scale,
    ) -> Vec<ProcessedPoint> {
        let original = limits.original_speed;
        let mut sections: Vec<(f32, f32)> = limits
            .overlaps
            .iter()
            .zip(limits.speeds)
            .map(|(overlap, speed)| {
                let distance = f64::from(path.width) * (1. - overlap / 100.);
                (distance as f32, speed.abs_value(f64::from(limits.external_perimeter_speed)) as f32)
            })
            .collect();
        sections.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)));
        for i in 1..sections.len() {
            if sections[i].0 == sections[i - 1].0 {
                sections[i].1 = sections[i - 1].1;
            }
        }
        let slower = sections.iter().find(|s| s.1 <= original).map_or(-1., |s| s.0);
        let speed_at = |distance: f32| {
            let [first, last] = [sections[0], sections[sections.len() - 1]];
            let speed = if distance <= first.0 {
                original
            } else if distance >= last.0 {
                last.1
            } else {
                let mut i = 0;
                while distance > sections[i + 1].0 {
                    i += 1;
                }
                let [a, b] = [sections[i], sections[i + 1]];
                let t = ((distance - a.0) / (b.0 - a.0)).clamp(0., 1.);
                (1. - t) * a.1 + t * b.1
            };
            speed.round()
        };
        let empty = Boundaries(AabbTreeLines::from(vec![]));
        let below = self.layers.get(&object).and_then(|l| l.as_ref());
        let sampler = Sampler {
            below: below.map_or(&empty, |b| &b.boundaries),
            offset: (0.5 * f64::from(path.width)) as f32,
            min_spacing: f64::from(path.width) * 0.25,
            fan_overlap: limits.fan_overlap,
            width_inv: 1. / path.width,
            speed: &|d| speed_at(d).min(original),
        };
        let unscaled = |p: &Point3| [scale.unscaled(p.x), scale.unscaled(p.y), scale.unscaled(p.z)];
        let source: Vec<_> = path.polyline.points.iter().map(unscaled).collect();
        let mut points = sampler.with_crossings(&source);
        if slower > 0. || limits.fan_overlap >= 0. {
            points = sampler.probe(points);
        }
        let points = sampler.split_near_edges(&points);
        (0..points.len())
            .map(|i| {
                let [current, next] = [points[i], points[(i + 1).min(points.len() - 1)]];
                let mut speed = speed_at(current.distance).min(speed_at(next.distance)).min(original);
                let mut curled = 0.;
                if limits.slow_down_for_curled_edges {
                    curled = below.map_or(0., |b| b.distance_to_curled(current.position, next.position, path, scale));
                    speed = speed_at(curled).min(speed);
                }
                let overlap = |d: f32| 1. - (d + curled) * sampler.width_inv;
                let [x, y, z] = current.position;
                ProcessedPoint {
                    p: Point3::new_scale(scale, x, y, z),
                    speed,
                    overlap: overlap(current.distance).min(overlap(next.distance)),
                }
            })
            .collect()
    }
}

impl Below {
    /// Lines that curled up below slow a path down as if it hung over an edge.
    fn distance_to_curled(&self, a: [f64; 3], b: [f64; 3], path: &ExtrusionPath, scale: Scale) -> f32 {
        let limit = 10. * f64::from(path.width);
        let middle = Point::new_scale(scale, 0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1]));
        let radius = scale.scale(limit);
        let mut near = self.curled_tree.all_in_radius_squared(middle, radius * radius);
        if near.is_empty() {
            return 0.;
        }
        let v = sub(b, a);
        let length = norm(v);
        if length > 2. {
            let dir = [v[0] / length, v[1] / length];
            let right = [-dir[1], dir[0]];
            let corner = |p: [f64; 3], side: f64| {
                Point::new_scale(scale, p[0] + side * (right[0] * limit), p[1] + side * (right[1] * limit))
            };
            let area = Polygon::new(vec![corner(a, 1.), corner(b, 1.), corner(b, -1.), corner(a, -1.)]);
            let mut covered = 0.;
            for &i in &near {
                if let Some(inside) = intersection_ln(&[self.curled[i].line], std::slice::from_ref(&area)).last() {
                    let v = inside.vector();
                    covered += (dir[0] * scale.unscaled(v.x) + dir[1] * scale.unscaled(v.y)).abs();
                }
            }
            if covered < 0.4 * length {
                near.clear();
            }
        }
        let mut out = 0f32;
        for i in near {
            let line = self.curled[i];
            let from_curled = f64::from((line.line.distance_to(middle) * scale.factor()) as f32);
            let rest = 1. - from_curled / limit;
            let distance = f64::from(path.width) * rest * rest * f64::from(line.height / (path.height * 10.));
            out = out.max(distance as f32);
        }
        out
    }
}

#[cfg(test)]
mod upstream;
