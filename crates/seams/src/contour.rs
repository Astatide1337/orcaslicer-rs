//! GCode/SeamContour.cpp. Match a wall across adjacent layers.
use std::collections::HashMap;
type P = [f64; 2];
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn advance(a: P, d: P, t: f64) -> P {
    [a[0] + t * d[0], a[1] + t * d[1]]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn norm(a: P) -> f64 {
    dot(a, a).sqrt()
}

#[derive(Debug)]
pub struct Contour {
    pub points: Vec<P>,
    pub hole: bool,
    pub reliable: bool,
    pub width: f64,
    pub nozzle: f64,
}
struct Wall {
    c: Contour,
    min: P,
    max: P,
}
impl From<Contour> for Wall {
    fn from(c: Contour) -> Self {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for p in &c.points {
            for j in 0..2 {
                min[j] = min[j].min(p[j]);
                max[j] = max[j].max(p[j]);
            }
        }
        Self { c, min, max }
    }
}
impl Wall {
    fn intersects(&self, p: P, r: f64) -> bool {
        (0..2).all(|j| self.min[j] <= p[j] + r && self.max[j] >= p[j] - r)
    }
    fn distance(&self, p: P) -> f64 {
        norm(std::array::from_fn(|j| (self.min[j] - p[j]).max(0.) + (p[j] - self.max[j]).max(0.)))
    }
    fn edges(&self) -> impl Iterator<Item = (P, P)> + '_ {
        let v = &self.c.points;
        v.iter().copied().zip(v.iter().copied().cycle().skip(1))
    }
    fn projections(&self, p: P) -> impl Iterator<Item = (P, f64, Option<P>)> + '_ {
        self.edges().map(move |(a, b)| {
            let d = sub(b, a);
            let l = dot(d, d);
            let t = if l > 0. { (dot(sub(p, a), d) / l).clamp(0., 1.) } else { 0. };
            let q = advance(a, d, t);
            let normal = (l > 1e-18).then(|| {
                let len = if self.c.hole { -l.sqrt() } else { l.sqrt() };
                [d[1] / len, -d[0] / len]
            });
            (q, norm(sub(q, p)), normal)
        })
    }
    fn normals(&self, p: P) -> impl Iterator<Item = P> + '_ {
        self.projections(p).filter_map(|(_, d, n)| n.filter(|_| d <= 1e-6))
    }
    fn closest(&self, p: P, normals: Option<&[P]>, cos: f64) -> (P, f64) {
        let mut best = ([0.; 2], f64::INFINITY);
        for (q, d, n) in self.projections(p) {
            if d < best.1 && normals.is_none_or(|ns| n.is_some_and(|n| ns.iter().any(|&a| dot(a, n) >= cos))) {
                best = (q, d)
            }
        }
        best
    }
}
fn material(layer: &[Wall], p: P) -> bool {
    let mut inside = false;
    for w in layer.iter().filter(|w| w.c.reliable && w.intersects(p, 0.)) {
        for (a, b) in w.edges() {
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
                inside = !inside
            }
        }
    }
    inside
}
fn near(layer: &[Wall], p: P, noise: f64) -> bool {
    layer.iter().any(|w| {
        w.intersects(p, noise)
            && w.distance(p) <= noise
            && (w.c.points.iter().any(|&q| norm(sub(q, p)) <= noise) || w.projections(p).any(|(_, d, _)| d <= noise))
    })
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolution {
    pub contours: Vec<usize>,
    pub by_bounds: bool,
    pub uncertain: bool,
}
impl Resolution {
    fn unknown() -> Self {
        Self { uncertain: true, ..Self::default() }
    }
}
pub struct Options {
    pub bounds_nozzle_factor: f64,
    pub radius_width_factor: f64,
    pub noise_width_factor: f64,
    pub normal_cosine: f64,
    pub dominance_width_factor: f64,
    pub dominance_angle_degrees: f64,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            bounds_nozzle_factor: 1.25,
            radius_width_factor: 4.,
            noise_width_factor: 0.125,
            normal_cosine: 0.5,
            dominance_width_factor: 0.25,
            dominance_angle_degrees: 5.,
        }
    }
}
pub struct Resolver {
    layers: Vec<Vec<Wall>>,
    options: Options,
    cache: HashMap<(usize, usize, usize, isize, u64), Resolution>,
}
impl Resolver {
    pub fn new(layers: Vec<Vec<Contour>>, options: Options) -> Self {
        Self {
            layers: layers.into_iter().map(|l| l.into_iter().map(Wall::from).collect()).collect(),
            options,
            cache: HashMap::new(),
        }
    }
    pub fn resolve(
        &mut self,
        layer: usize,
        contour: usize,
        vertex: usize,
        direction: isize,
        radius: f64,
    ) -> Resolution {
        if !matches!(direction, -1 | 1) {
            return Resolution::default();
        }
        let c = &self.layers[layer][contour].c;
        if !c.reliable {
            return Resolution::unknown();
        }
        let radius = if radius < 0. { c.width * self.options.radius_width_factor } else { radius };
        let target = layer.wrapping_add_signed(direction);
        if !radius.is_finite() || target >= self.layers.len() || c.points.len() < 3 {
            return Resolution::default();
        }
        let key = (layer, contour, vertex, direction, radius.to_bits());
        if let Some(v) = self.cache.get(&key) {
            return v.clone();
        }
        let result = self.select(layer, contour, c.points[vertex], target, radius, true);
        self.cache.insert(key, result.clone());
        result
    }
    fn select(&self, layer: usize, contour: usize, p: P, target: usize, radius: f64, reverse: bool) -> Resolution {
        let current = &self.layers[layer];
        let next = &self.layers[target];
        let src = &current[contour];
        let opts = &self.options;
        let bounds = src.c.nozzle * opts.bounds_nozzle_factor;
        let noise = src.c.width * opts.noise_width_factor;
        let reach = radius.max(bounds).max(noise);
        if current.iter().chain(next).any(|w| !w.c.reliable && w.intersects(p, reach)) {
            return Resolution::unknown();
        }
        let mut nearby = Vec::new();
        let mut fast = Vec::new();
        for (i, w) in next.iter().enumerate() {
            if w.c.points.len() < 3 || !w.intersects(p, reach) {
                continue;
            }
            if w.distance(p) <= radius {
                nearby.push(i)
            }
            if w.c.hole == src.c.hole
                && (0..2).all(|k| (w.min[k] - src.min[k]).abs() <= bounds && (w.max[k] - src.max[k]).abs() <= bounds)
            {
                fast.push(i)
            }
        }
        let normals: Vec<_> = src.normals(p).collect();
        let compatible = |i: usize| {
            let w = &next[i];
            w.closest(p, (w.c.hole == src.c.hole).then_some(normals.as_slice()), opts.normal_cosine)
        };
        let agreement = |i: usize, q: P| {
            next[i].normals(q).flat_map(|n| normals.iter().map(move |&a| dot(a, n))).fold(-1., f64::max)
        };
        let back = |i, q| self.select(target, i, q, layer, radius, false);
        if let &[i] = fast.as_slice() {
            let (q, d) = compatible(i);
            if d <= noise
                && agreement(i, q) >= opts.normal_cosine
                && !nearby.iter().any(|&j| {
                    if j == i || next[j].distance(p) > noise {
                        return false;
                    }
                    let (r, d) = compatible(j);
                    d <= noise && agreement(j, r) >= opts.normal_cosine
                })
            {
                let mut valid = true;
                if reverse {
                    let b = back(i, q);
                    if b.uncertain {
                        return b;
                    }
                    valid = b.contours.contains(&contour)
                }
                if valid {
                    return Resolution { contours: vec![i], by_bounds: true, uncertain: false };
                }
            }
        }
        let mut witnesses = Vec::new();
        for i in nearby {
            let (q, d) = compatible(i);
            if d > radius {
                continue;
            }
            let a = agreement(i, q);
            if a < opts.normal_cosine {
                continue;
            }
            if d > noise
                && [0.25, 0.5, 0.75].into_iter().any(|t| {
                    let probe = advance(p, sub(q, p), t);
                    material(current, probe) == material(next, probe)
                        && !near(current, probe, noise)
                        && !near(next, probe, noise)
                })
            {
                continue;
            }
            if reverse {
                let b = back(i, q);
                if b.uncertain {
                    return b;
                }
                if !b.contours.contains(&contour) {
                    continue;
                }
            }
            witnesses.push((i, d, a.clamp(-1., 1.).acos() * 180. / std::f64::consts::PI));
        }
        let dm = (src.c.width * opts.dominance_width_factor).max(1e-6);
        let am = opts.dominance_angle_degrees.max(1e-6);
        let contours = witnesses
            .iter()
            .filter_map(|&(i, d, a)| (!witnesses.iter().any(|&(_, e, b)| e + dm <= d && b + am <= a)).then_some(i))
            .collect();
        Resolution { contours, ..Resolution::default() }
    }
}

// GCode/SeamPlacer.cpp. The interpolated normal must pass through the fitted target.
use crate::{Paint, Perimeter};
fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn unit(a: P) -> P {
    let l = norm(a);
    if l > 0. { [a[0] / l, a[1] / l] } else { [0.; 2] }
}
fn normal(a: P, b: P) -> P {
    let [x, y] = sub(b, a);
    unit([-y, x])
}
impl Perimeter<'_> {
    fn xy(&self, i: usize) -> P {
        let [x, y, _] = self.points[i].position;
        [x.into(), y.into()]
    }
    fn step(&self, i: usize, forward: bool) -> usize {
        let n = self.points.len();
        if forward { (i + 1) % n } else { (i + n - 1) % n }
    }
    fn vertex_normal(&self, i: usize) -> P {
        let p = self.xy(i);
        let distinct = |forward| {
            let mut j = i;
            for _ in 1..self.points.len() {
                j = self.step(j, forward);
                if self.xy(j) != p {
                    return self.xy(j);
                }
            }
            p
        };
        unit(advance(normal(distinct(false), p), normal(p, distinct(true)), 1.))
    }
    fn allowed_arc(&self, index: usize, forward: bool) -> (f64, P) {
        let paint = self.points[index].paint;
        let enforced = paint == Paint::Enforced;
        let mut arc = 0.;
        let mut extension = if enforced && !self.exact_enforced_ends { f64::from(0.2f32) } else { 0. };
        let mut in_run = true;
        let mut i = index;
        for _ in self.points {
            let j = self.step(i, forward);
            let kind = self.points[j].paint;
            if enforced && kind != Paint::Enforced || paint == Paint::Neutral && kind == Paint::Blocked {
                in_run = false
            }
            if !in_run && (!enforced || kind == Paint::Blocked) {
                return (arc, self.xy(i));
            }
            let d = sub(self.xy(j), self.xy(i));
            let length = norm(d);
            if !in_run {
                let reach = length.min(extension);
                extension -= reach;
                if reach < length {
                    return (arc + reach, advance(self.xy(i), d, reach / length));
                }
            }
            arc += length;
            i = j;
        }
        (f64::INFINITY, self.xy(index))
    }
    pub fn place_on_loop(&self, index: usize, target: [f32; 2]) -> [f32; 3] {
        let p = target.map(f64::from);
        let mut best = None;
        let mut best_distance = f64::INFINITY;
        let mut arc = [0.; 2];
        let mut cursor = [index; 2];
        for _ in self.points {
            let forward = arc[1] <= arc[0];
            let side = usize::from(forward);
            let i = cursor[side];
            let j = self.step(i, forward);
            let (a, b) = if forward { (i, j) } else { (j, i) };
            let d = sub(self.xy(b), self.xy(a));
            let length = norm(d);
            let g = sub(p, self.xy(a));
            let distance = |u: f64| {
                let v = advance(g, d, -u);
                dot(v, v)
            };
            let closest = (dot(g, d) / (length * length)).clamp(0., 1.);
            if length > 0. && distance(closest) < best_distance {
                let mut na = self.vertex_normal(a);
                let mut nb = self.vertex_normal(b);
                if na == [0.; 2] || nb == [0.; 2] {
                    na = normal(self.xy(a), self.xy(b));
                    nb = na
                }
                let m = sub(nb, na);
                let c0 = cross(g, na);
                let c1 = cross(g, m) - cross(d, na);
                let c2 = -cross(d, m);
                let mut consider = |u: f64| {
                    if (0. ..=1.).contains(&u) && distance(u) < best_distance {
                        best_distance = distance(u);
                        best = Some((
                            advance(self.xy(a), d, u),
                            forward,
                            arc[side] + if forward { u } else { 1. - u } * length,
                        ))
                    }
                };
                if c2.abs() < 1e-12 {
                    if c1.abs() >= 1e-12 {
                        consider(-c0 / c1)
                    } else if c0.abs() < 1e-12 {
                        consider(closest)
                    }
                } else {
                    let disc = c1 * c1 - 4. * c2 * c0;
                    if disc >= 0. {
                        let root = disc.sqrt();
                        consider((-c1 - root) / (2. * c2));
                        consider((-c1 + root) / (2. * c2))
                    }
                }
            }
            arc[side] += length;
            cursor[side] = j;
        }
        let Some((mut q, forward, travel)) = best else { return self.points[index].position };
        let total = arc[0] + arc[1];
        let ahead = if forward { travel } else { total - travel };
        let (a, x) = self.allowed_arc(index, true);
        let (b, y) = self.allowed_arc(index, false);
        if ahead > a && total - ahead > b {
            let dx = sub(x, q);
            let dy = sub(y, q);
            q = if dot(dx, dx) <= dot(dy, dy) { x } else { y }
        }
        [q[0] as f32, q[1] as f32, self.points[index].position[2]]
    }
}
