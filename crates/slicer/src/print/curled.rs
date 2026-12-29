//! Support/SupportSpotsGenerator.cpp and the curvature pass in GCode/ExtrusionProcessor.hpp.
use super::{CurledLine, Layer, Print, PrintObject, PrintSettings, Result};
use orca_geometry::*;
use orca_toolpath::{ExtrusionRole, FlowRole};

type V = [f64; 2];
type F = [f32; 2];
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}
fn diff(a: F, b: F) -> F {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn norm(a: V) -> f64 {
    dot(a, a).sqrt()
}
fn single(p: V) -> F {
    p.map(|v| v as f32)
}
fn wide(p: F) -> V {
    p.map(f64::from)
}
fn middle(a: F, b: F) -> F {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
}

struct Edge {
    a: F,
    b: F,
    height: f32,
}
struct Below {
    tree: AabbTreeIndirect<2>,
    edges: Vec<Edge>,
}
impl Below {
    fn new(edges: Vec<Edge>) -> Self {
        let boxes: Vec<_> = edges
            .iter()
            .map(|e| {
                let a = wide(e.a);
                let b = wide(e.b);
                (
                    Aabb { min: std::array::from_fn(|i| a[i].min(b[i])), max: std::array::from_fn(|i| a[i].max(b[i])) },
                    wide(middle(e.a, e.b)),
                )
            })
            .collect();
        Self { tree: AabbTreeIndirect::with_precision(&boxes, true), edges }
    }
    fn nearest(&self, q: F) -> (f32, f32) {
        self.tree
            .closest_by_f32(q, |i| {
                let Edge { a, b, .. } = self.edges[i];
                let v = wide(diff(b, a));
                let w = wide(diff(q, a));
                let t = dot(w, v) / dot(v, v);
                let d = if t >= 1. {
                    wide(diff(q, b))
                } else if t > 0. {
                    sub([t * v[0], t * v[1]], w)
                } else {
                    w
                };
                dot(d, d) as f32
            })
            .map_or((f32::INFINITY, 0.), |(i, d)| (d.sqrt(), self.edges[i].height))
    }
    fn crossings(&self, a: F, b: F) -> Vec<V> {
        let mut hits = vec![];
        let v = diff(b, a);
        let cross = |x: F, y: F| x[0] * y[1] - x[1] * y[0];
        self.tree.visit(
            |bb| (0..2).all(|i| bb.min[i] <= a[i].max(b[i]) as f64 && bb.max[i] >= a[i].min(b[i]) as f64),
            |i| {
                let e = &self.edges[i];
                let u = diff(e.b, e.a);
                let d = cross(v, u);
                if (d.abs() as f64) < EPSILON {
                    return;
                }
                let w = diff(a, e.a);
                let t = cross(u, w) / d;
                if (0. ..=1.).contains(&t) && (0. ..=1.).contains(&(cross(v, w) / d)) {
                    let p = [a[0] + t * v[0], a[1] + t * v[1]];
                    let [x, y] = diff(p, a);
                    hits.push(((x * x + y * y).to_bits(), wide(p)));
                }
            },
        );
        libstdcxx_sort::sort(&mut hits, |h| h.0);
        hits.into_iter().map(|h| h.1).collect()
    }
    fn sample(&self, pts: &[Point], width: f32, scale: Scale) -> Vec<V> {
        let spacing = width as f64 * 0.25;
        let mut points = vec![];
        let mut far = false;
        for &p in pts {
            let q = [scale.unscaled(p.x), scale.unscaled(p.y)];
            let next = self.nearest(single(q)).0 as f64 > EPSILON;
            if next != far
                && let Some(&a) = points.last()
            {
                for x in self.crossings(single(a), single(q)) {
                    if norm(sub(x, a)) > spacing && norm(sub(q, x)) > spacing {
                        points.push(x)
                    }
                }
            }
            points.push(q);
            far = next;
        }
        let mut out = Vec::with_capacity(points.len());
        for w in points.windows(2) {
            let (a, b) = (w[0], w[1]);
            out.push(a);
            let d = sub(b, a);
            let step = (256. / dot(d, d)).sqrt();
            for j in 1..=(1. / step) as usize {
                let t = j as f64 * step;
                let p = std::array::from_fn(|i| a[i] * (1. - t) + b[i] * t);
                if norm(sub(p, a)) > spacing && norm(sub(b, p)) > spacing {
                    out.push(p)
                }
            }
        }
        out.extend(points.last());
        out
    }
}
fn curvature(p: &[V]) -> Vec<f32> {
    let n = p.len();
    let mut out = vec![0f32; n];
    if n < 2 {
        return out;
    }
    let closed = p[0] == p[n - 1];
    let prev = |i: usize| {
        if i > 0 {
            i - 1
        } else if closed {
            n - 1
        } else {
            0
        }
    };
    let next = |i: usize| {
        if i + 1 < n {
            i + 1
        } else if closed {
            0
        } else {
            i
        }
    };
    let lengths: Vec<_> = (0..n).map(|i| norm(sub(p[prev(i)], p[i])) as f32).collect();
    if lengths.iter().sum::<f32>() as f64 <= EPSILON {
        return out;
    }
    for window in [3., 9., 16.] {
        for i in 0..n {
            // Upstream measures the edge before the current index, even when walking forwards.
            let sample = |forward: bool| {
                let mut j = i;
                let mut dist = 0f32;
                while (dist as f64) < window * 0.5 {
                    let k = if forward { next(j) } else { prev(j) };
                    if j == k {
                        break;
                    }
                    let length = lengths[if forward { j } else { k }];
                    if (dist + length) as f64 > window * 0.5 {
                        let d = sub(p[k], p[j]);
                        let len = norm(d);
                        if len == 0. {
                            return p[j];
                        }
                        return std::array::from_fn(|axis| p[j][axis] + (window * 0.5 - dist as f64) * (d[axis] / len));
                    }
                    dist += length;
                    j = k;
                }
                p[i]
            };
            let a = sub(p[i], sample(false));
            let b = sub(sample(true), p[i]);
            let c = ((a[0] * b[1] - a[1] * b[0]).atan2(dot(a, b)) / window) as f32;
            if out[i].abs() < c.abs() {
                out[i] = c
            }
        }
    }
    out
}
fn height(d: f32, c: f32, h: f32, w: f32, previous: f32) -> f32 {
    let mut curl = if (d.abs() as f64) < 3. * w as f64 { (previous - h * 0.75).max(0.) } else { 0. };
    if d > 0.2 * w && d < 1.1 * w {
        curl += (((h + d) / 2. - h) / 2.).max(0.);
        if c as f64 > 0.01 {
            let radius = (1. / c as f64) as f32;
            let b = (radius / 100.).sqrt() * w;
            curl += (d * d - b * b).max(0.).sqrt();
        }
        curl = curl.min(10. * h)
    }
    curl
}

pub fn estimate_malformations(
    layers: &mut [Layer],
    scale: Scale,
    mut width: impl FnMut(usize, &Layer) -> Result<f32>,
) -> Result<()> {
    let mut below = Below::new(vec![]);
    for idx in 0..layers.len() {
        let (lower, rest) = layers.split_at_mut(idx);
        let more = rest.len() > 1;
        let layer = &mut rest[0];
        layer.curled_lines.clear();
        let unscale = |p: Point| [scale.unscaled(p.x), scale.unscaled(p.y)];
        let boundary = AabbTreeLines::from(
            lower
                .last()
                .into_iter()
                .flat_map(|l| &l.lslices)
                .flat_map(ExPolygon::lines)
                .map(|l| Linef::new(unscale(l.a), unscale(l.b)))
                .collect::<Vec<_>>(),
        );
        let mut edges = vec![];
        for (i, region) in layer.regions.iter().enumerate() {
            for entity in region.perimeters.flatten(false).entities {
                if entity.role() != ExtrusionRole::ExternalPerimeter {
                    continue;
                }
                let mut pts = vec![];
                entity.collect_points(&mut pts);
                let w = width(i, layer)?;
                let p = below.sample(&pts, w, scale);
                let curv = if below.edges.is_empty() { vec![] } else { curvature(&p) };
                for j in 0..p.len() {
                    let k = j.saturating_sub(1);
                    let (a, b) = (single(p[k]), single(p[j]));
                    let m = middle(a, b);
                    if curv.is_empty() {
                        edges.push(Edge { a, b, height: 0. });
                        continue;
                    }
                    let (distance, old) = below.nearest(m);
                    let d = if distance > 0.2 * w
                        && distance < 1.1 * w
                        && boundary.distance_from_lines(wide(m), true).0 + 0.5 * (w as f64) < 0.
                    {
                        -distance
                    } else {
                        distance
                    };
                    let h = height(d, (curv[k] + curv[j]) * 0.5, layer.height as f32, w, old);
                    if h > 0.1 {
                        let pt = |q: F| Point::new_scale(scale, q[0] as f64, q[1] as f64);
                        layer.curled_lines.push(CurledLine { line: Line::new(pt(a), pt(b)), height: h });
                    }
                    edges.push(Edge { a, b, height: h })
                }
            }
        }
        if more {
            below = Below::new(edges);
        }
    }
    Ok(())
}

impl Print {
    pub fn estimate_curled_extrusions(&mut self) -> Result<()> {
        self.estimate_uncached_curled_extrusions(&[])
    }
    pub fn estimate_uncached_curled_extrusions(&mut self, loaded: &[bool]) -> Result<()> {
        let mut configs = self.objects.iter().flat_map(|o| &o.regions.all).map(|r| &r.config);
        let enabled = configs.clone().any(|c| c.enable_overhang_speed.iter().any(|&x| x != 0))
            && configs.any(|c| c.slowdown_for_curled_perimeters.iter().any(|&x| x != 0));
        for (i, o) in self.objects.iter_mut().enumerate() {
            if o.shared.is_some() || loaded.get(i) == Some(&true) {
                continue;
            }
            o.estimate_curled_extrusions(&self.settings, enabled)?
        }
        Ok(())
    }
}
impl PrintObject {
    pub fn estimate_curled_extrusions(&mut self, print: &PrintSettings, enabled: bool) -> Result<()> {
        if !enabled {
            for l in &mut self.layers {
                l.curled_lines.clear()
            }
            return Ok(());
        }
        estimate_malformations(&mut self.layers, print.scale, |i, l| {
            Ok(self.regions.all[i].flow(print, &self.config, FlowRole::ExternalPerimeter, l.height, l.id == 0)?.width)
        })
    }
}
