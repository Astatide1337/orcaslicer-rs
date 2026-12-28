//! FillCornerSmoothing.cpp. The tangent polygon turns through equal angles.
use orca_geometry::{Coord, EPSILON, Point};
use std::{
    cell::RefCell,
    collections::HashMap,
    ops::{Add, Div, Mul, Sub},
};

#[derive(Clone, Copy)]
pub(super) struct V(pub(super) f64, pub(super) f64);
impl Add for V {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self(self.0 + b.0, self.1 + b.1)
    }
}
impl Sub for V {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self(self.0 - b.0, self.1 - b.1)
    }
}
impl Mul<f64> for V {
    type Output = Self;
    fn mul(self, b: f64) -> Self {
        Self(self.0 * b, self.1 * b)
    }
}
impl Div<f64> for V {
    type Output = Self;
    fn div(self, b: f64) -> Self {
        Self(self.0 / b, self.1 / b)
    }
}
impl V {
    pub(super) fn cross(self, b: Self) -> f64 {
        self.0 * b.1 - self.1 * b.0
    }
    pub(super) fn dot(self, b: Self) -> f64 {
        self.0 * b.0 + self.1 * b.1
    }
    pub(super) fn norm(self) -> f64 {
        self.dot(self).sqrt()
    }
    fn point(self) -> Point {
        Point::new((self.0 + 0.5).floor() as Coord, (self.1 + 0.5).floor() as Coord)
    }
}

type Control = [V; 6];
fn reduce(mut p: Control, t: f64, n: usize) -> Control {
    for count in (n..6).rev() {
        for i in 0..count {
            p[i] = p[i] * (1. - t) + p[i + 1] * t
        }
    }
    p
}
fn derivatives(p: Control, t: f64) -> (V, V) {
    let p = reduce(p, t, 3);
    (((p[1] - p[0]) * (1. - t) + (p[2] - p[1]) * t) * 5., (p[2] - p[1] * 2. + p[0]) * 20.)
}
fn peak(p: Control) -> f64 {
    let mut peak = 0f64;
    for i in 0..=256 {
        let (a, b) = derivatives(p, i as f64 / 256.);
        let speed = a.norm();
        if speed > EPSILON {
            peak = peak.max(a.cross(b).abs() / (speed * speed * speed))
        }
    }
    peak
}
struct Corner {
    vertices: Vec<V>,
    deviation: f64,
}
fn tangent_polygon(turn: f64, p: Control, n: usize) -> Corner {
    let mut tangents = Vec::with_capacity(2 * n + 1);
    tangents.push((p[0], V(1., 0.)));
    let mut from = 0.;
    for i in 1..2 * n {
        let angle = 0.5 * turn * i as f64 / n as f64;
        let (mut low, mut high) = (from, 1.);
        let mut t = 0.5 * (low + high);
        for _ in 0..64 {
            if high - low <= 1e-15 {
                break;
            }
            let (a, b) = derivatives(p, t);
            let error = a.1.atan2(a.0) - angle;
            if error.abs() < 1e-14 {
                break;
            }
            if error < 0. {
                low = t
            } else {
                high = t
            }
            let rate = a.cross(b) / a.dot(a);
            let next = if rate > 0. { t - error / rate } else { low };
            t = if next > low && next < high { next } else { 0.5 * (low + high) };
        }
        from = low;
        let a = derivatives(p, t).0;
        tangents.push((reduce(p, t, 1)[0], a / a.norm()));
    }
    tangents.push((p[5], p[5]));
    let mut vertices = Vec::with_capacity(n);
    let mut deviation = 0f64;
    for i in 0..n {
        let (a, u) = tangents[2 * i];
        let (b, v) = tangents[2 * i + 2];
        let q = a + u * ((b - a).cross(v) / u.cross(v));
        deviation = deviation.max((q - tangents[2 * i + 1].0).norm());
        let along = q.1 / p[5].1;
        vertices.push(V(q.0 - along * p[5].0, along));
    }
    Corner { vertices, deviation }
}

#[derive(Default)]
struct Cache {
    peaks: HashMap<u64, f64>,
    corners: HashMap<(u64, usize), Corner>,
}
thread_local! {static CACHE:RefCell<Cache>=RefCell::default();}
impl Cache {
    fn vertices(&mut self, cos: f64, reach: f64, tol: f64) -> &[V] {
        let key = cos.to_bits();
        let turn = cos.clamp(-1., 1.).acos();
        let out = V(cos, turn.sin());
        let p = [V(-1., 0.), V(-0.7, 0.), V(-0.4, 0.), out * 0.4, out * 0.7, out];
        if self.peaks.len() >= 4096 {
            self.peaks.clear()
        }
        let curvature = *self.peaks.entry(key).or_insert_with(|| peak(p)) / reach;
        let most = (turn / (2. * curvature * tol).sqrt()).min(256.) as usize;
        let mut n = most.min((turn / (8. * curvature * tol).sqrt() - EPSILON).ceil() as usize);
        if n < 2 {
            return &[];
        }
        loop {
            if self.corners.len() >= 4096 {
                self.corners.clear()
            }
            let shape = self.corners.entry((key, n)).or_insert_with(|| tangent_polygon(turn, p, n));
            let deviation = reach * shape.deviation;
            if deviation <= tol || n >= most {
                break;
            }
            n = most.min((n + 1).max((n as f64 * (deviation / tol).sqrt()).ceil() as usize));
        }
        &self.corners[&(key, n)].vertices
    }
}

pub fn smooth_corners(
    points: &mut Vec<Point>,
    closed: bool,
    factor: f64,
    tolerance: f64,
    max_distance: f64,
    allow: impl Fn([f64; 2], [f64; 2]) -> bool,
) {
    if !factor.is_finite() || factor <= 0. || points.len() < 3 {
        return;
    }
    let raw = points.iter().map(|p| [p.x as f64, p.y as f64]).collect::<Vec<_>>();
    *points = rounded(&raw, closed, factor, tolerance, max_distance, allow, 1.);
}
pub(super) fn rounded(
    raw: &[[f64; 2]],
    closed: bool,
    factor: f64,
    tolerance: f64,
    max_distance: f64,
    allow: impl Fn([f64; 2], [f64; 2]) -> bool,
    scale: f64,
) -> Vec<Point> {
    let tol = if tolerance.is_finite() && tolerance > 0. { tolerance } else { EPSILON };
    let mut run: Vec<V> = Vec::with_capacity(raw.len() + 2);
    for &[x, y] in raw.last().filter(|_| closed).into_iter().chain(raw).chain(raw.first().filter(|_| closed)) {
        let c = V(x, y);
        if let [.., a, b] = run.as_mut_slice() {
            let u = *b - *a;
            let v = c - *b;
            let (l, r) = (u.norm(), v.norm());
            if l < EPSILON || r < EPSILON || ((u / l).dot(v / r) > 0. && (u / l).cross(v / r).abs() < EPSILON) {
                *b = c;
                continue;
            }
        }
        run.push(c);
    }
    let mut points = Vec::with_capacity(run.len() * 2);
    if !closed {
        points.push((run[0] * scale).point())
    }
    CACHE.with_borrow_mut(|cache| {
        for w in run.windows(3) {
            let b = w[1];
            let u = b - w[0];
            let v = w[2] - b;
            let (l, r) = (u.norm(), v.norm());
            let (u, v) = (u / l, v / r);
            let cos = (u.dot(v) * 1e12).round() * 1e-12;
            if l < EPSILON || r < EPSILON || u.cross(v).abs() < EPSILON || cos < -0.9 {
                points.push((b * scale).point());
                continue;
            }
            let mut reach = 0.5 * factor.min(1.) * l.min(r);
            if max_distance > 0. {
                reach = reach.min(max_distance)
            }
            let vertices = cache.vertices(cos, reach, tol);
            let from = b - u * reach;
            let to = b + v * reach;
            if vertices.is_empty() || !allow([from.0, from.1], [to.0, to.1]) {
                points.push((b * scale).point());
                continue;
            }
            points.extend(vertices.iter().map(|q| ((b + (u * q.0 + v * q.1) * reach) * scale).point()));
        }
    });
    if !closed {
        points.push((*run.last().unwrap() * scale).point())
    }
    points.dedup();
    if closed && points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    points
}
