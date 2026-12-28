//! ArcFitter.cpp, Circle.cpp and Geometry/ArcWelder.hpp
use crate::{Circle, EPSILON, Point, Scale, douglas_peucker};
use std::f64::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcSegment {
    pub circle: Circle,
    pub start: Point,
    pub end: Point,
    pub ccw: bool,
    pub angle: f64,
    pub length: f64,
    pub polar_start: f64,
    pub polar_end: f64,
}

fn ray_hits(c: Circle, ray: Point, a: Point, b: Point, scale: Scale) -> bool {
    let u = c.center - a;
    let v = b - a;
    let ray = ray - c.center;
    let x = -(ray.y as f64 / c.radius);
    let y = ray.x as f64 / c.radius;
    let dot = v.x as f64 * x + v.y as f64 * y;
    if dot.abs() < scale.scaled_epsilon() {
        return false;
    }
    let t1 = (v.x as f64 * u.y as f64 - v.y as f64 * u.x as f64) / dot;
    let t2 = (u.x as f64 * x + u.y as f64 * y) / dot;
    t1 >= 0. && (0. ..=1.).contains(&t2)
}

impl ArcSegment {
    pub fn fit(
        pts: &[Point],
        approximate_length: f64,
        max_radius: f64,
        tolerance: f64,
        path_tolerance: f64,
        scale: Scale,
    ) -> Option<Self> {
        let circle = Circle::fit(pts, max_radius, tolerance, scale)?;
        let n = pts.len();
        let start = pts[0];
        let end = pts[n - 1];
        let [a, m, b] = [start, pts[n / 2], end].map(|p| circle.polar_radians(p));
        let (mut ccw, angle) = if a < b && a < m && m < b {
            (true, b - a)
        } else if a < b && ((0. <= m && m < a) || (b < m && m < TAU)) {
            (false, a + (TAU - b))
        } else if a > b && ((a < m && m < TAU) || (0. < m && m < b)) {
            (true, b + (TAU - a))
        } else if a > b && b < m && m < a {
            (false, a - b)
        } else {
            return None;
        };
        if angle.abs() < EPSILON {
            return None;
        }
        let too_long = |length: f64| ((length - approximate_length) / approximate_length).abs() >= path_tolerance;
        let mut length = circle.radius * angle;
        if too_long(length) {
            // The complementary path changes length and direction, but not angle magnitude.
            length = circle.radius * (angle - TAU).abs();
            if too_long(length) {
                return None;
            }
            ccw = !ccw;
        }
        // Only the final two segments are tested when extending a candidate.
        let p = pts[n - 2];
        let theta = circle.polar_radians(p);
        let (lo, hi) = if ccw { (a, b) } else { (b, a) };
        let inside = if lo > hi { theta > lo || theta < hi } else { theta > lo && theta < hi };
        if !inside
            || (n > 3 && ray_hits(circle, start, pts[n - 3], p, scale))
            || ray_hits(circle, end, pts[n - 3], p, scale)
            || ray_hits(circle, start, p, end, scale)
        {
            return None;
        }
        Some(Self {
            circle,
            start,
            end,
            ccw,
            length,
            angle: if ccw { angle } else { -angle },
            polar_start: a,
            polar_end: b,
        })
    }

    pub fn reverse(&mut self) {
        std::mem::swap(&mut self.start, &mut self.end);
        std::mem::swap(&mut self.polar_start, &mut self.polar_end);
        self.ccw = !self.ccw;
        self.angle = -self.angle;
    }

    fn delta(&self, theta: f64) -> f64 {
        let d = theta - self.polar_start;
        if d < 0. && self.ccw {
            d + TAU
        } else if d > 0. && !self.ccw {
            d - TAU
        } else {
            d
        }
    }
    pub fn is_point_inside(&self, point: Point) -> bool {
        let d = self.delta(self.circle.polar_radians(point));
        if self.ccw { d > 0. && d < self.angle } else { d < 0. && d > self.angle }
    }
    fn update(&mut self) {
        self.polar_start = self.circle.polar_radians(self.start);
        self.polar_end = self.circle.polar_radians(self.end);
        self.angle = self.delta(self.polar_end);
        self.length = self.angle.abs() * self.circle.radius;
    }
    pub fn split_at(self, point: Point) -> Option<(Self, Self)> {
        if point == self.circle.center || !self.is_point_inside(point) {
            return None;
        }
        let p = self.circle.closest_point(point);
        let mut left = Self { end: p, ..self };
        let mut right = Self { start: p, ..self };
        left.update();
        right.update();
        Some((left, right))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathFittingData {
    pub start: usize,
    pub end: usize,
    pub arc: Option<ArcSegment>,
}

pub fn arc_fitting(pts: &[Point], tolerance: f64, scale: Scale) -> Vec<PathFittingData> {
    let mut paths = Vec::new();
    let mut front = 0;
    let mut last = None;
    let mut length = 0.;
    let linear = |paths: &mut Vec<PathFittingData>, start, end| {
        if let Some(p) = paths.last_mut()
            && p.arc.is_none()
        {
            p.end = end;
        } else {
            paths.push(PathFittingData { start, end, arc: None })
        }
    };
    for i in 1..pts.len() {
        let edge = pts[i - 1].distance_to(pts[i]);
        length += edge;
        if i - front < 2 {
            continue;
        }
        if let Some(arc) = ArcSegment::fit(&pts[front..=i], length, scale.scale(2000.), tolerance, 0.05, scale) {
            last = Some(arc);
        } else {
            if last.is_some() {
                paths.push(PathFittingData { start: front, end: i - 1, arc: last.take() });
            } else {
                linear(&mut paths, front, i - 1)
            }
            front = i - 1;
            length = edge;
        }
    }
    let end = pts.len().wrapping_sub(1);
    if last.is_some() {
        paths.push(PathFittingData { start: front, end, arc: last });
    } else {
        linear(&mut paths, front, end);
    }
    paths
}

pub fn arc_fitting_and_simplify(pts: &mut Vec<Point>, tolerance: f64, scale: Scale) -> Vec<PathFittingData> {
    let mut paths = if tolerance.abs() > scale.scaled_epsilon() {
        arc_fitting(pts, tolerance, scale)
    } else {
        vec![PathFittingData { start: 0, end: pts.len().wrapping_sub(1), arc: None }]
    };
    if pts.is_empty() {
        return paths;
    }
    let mut result = vec![pts[0]];
    for path in &mut paths {
        let reduced = douglas_peucker(&pts[path.start..=path.end], tolerance);
        path.start = result.len() - 1;
        result.extend(reduced.into_iter().skip(1));
        path.end = result.len() - 1;
    }
    *pts = result;
    paths
}

pub fn arc_center(start: [f32; 2], end: [f32; 2], radius: f32, ccw: bool) -> [f32; 2] {
    let x = end[0] - start[0];
    let y = end[1] - start[1];
    let t2 = radius * radius / (x * x + y * y) - 0.25;
    let t = if t2 > 0. { t2.sqrt() } else { 0. };
    let offset = [-y * t, x * t];
    std::array::from_fn(|i| {
        let mid = 0.5 * (start[i] + end[i]);
        if (radius > 0.) == ccw { mid + offset[i] } else { mid - offset[i] }
    })
}

pub fn arc_discretization_steps(radius: f64, angle: f64, deviation: f64) -> usize {
    let d = radius - deviation;
    if d < EPSILON {
        if angle < PI || radius * (1. + (PI - 0.5 * angle).cos()) < deviation { 1 } else { 2 }
    } else {
        (angle / (2. * (d / radius).acos())).ceil() as usize
    }
}

impl ArcSegment {
    pub fn clip_start(&mut self, point: Point) -> bool {
        if let Some((_, right)) = self.split_at(point) {
            *self = right;
            true
        } else {
            false
        }
    }
    pub fn clip_end(&mut self, point: Point) -> bool {
        if let Some((left, _)) = self.split_at(point) {
            *self = left;
            true
        } else {
            false
        }
    }
}

pub fn arc_radian(start: [f32; 2], end: [f32; 2], center: [f32; 2], ccw: bool) -> f32 {
    let [x, y] = [center[0] - start[0], center[1] - start[1]];
    let [u, v] = [center[0] - end[0], center[1] - end[1]];
    let dx = x - u;
    let dy = y - v;
    if ((dx * dx + dy * dy).sqrt() as f64) < 1e-6 {
        return TAU as f32;
    }
    let dot = x * u + y * v;
    let cross = x as f64 * v as f64 - y as f64 * u as f64;
    let angle = cross.atan2(dot as f64) as f32;
    match (ccw, angle < 0.) {
        (true, true) => (TAU + angle as f64) as f32,
        (false, false) => (TAU - angle as f64) as f32,
        (true, false) => angle,
        (false, true) => angle.abs(),
    }
}
pub fn arc_radius(start: [f32; 2], center: [f32; 2]) -> f32 {
    let x = center[0] - start[0];
    let y = center[1] - start[1];
    (x * x + y * y).sqrt()
}
pub fn arc_length(start: [f32; 2], end: [f32; 2], center: [f32; 2], ccw: bool) -> f32 {
    arc_radius(start, center) * arc_radian(start, end, center, ccw)
}
