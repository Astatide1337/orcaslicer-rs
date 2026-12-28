//! Line.hpp and Line.cpp
use crate::{Coord, EPSILON, Point, Point3, Scale};
use std::f64::consts::{PI, TAU};
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Segment<P> {
    pub a: P,
    pub b: P,
}
pub type Line = Segment<Point>;
pub type Line3 = Segment<Point3>;
impl<P> Segment<P> {
    pub const fn new(a: P, b: P) -> Self {
        Self { a, b }
    }
    pub fn reversed(self) -> Self {
        Self::new(self.b, self.a)
    }
}
impl Line3 {
    pub fn xy(self) -> Line {
        Line::new(self.a.xy(), self.b.xy())
    }
    pub fn length(self) -> f64 {
        self.a.distance_to(self.b)
    }
    pub fn vector(self) -> Point3 {
        self.b - self.a
    }
    pub fn midpoint(self) -> Point3 {
        let p = self.a + self.b;
        Point3::new(p.x / 2, p.y / 2, p.z / 2)
    }
}
impl Line {
    pub fn length(self) -> f64 {
        self.a.distance_to(self.b)
    }
    pub fn vector(self) -> Point {
        self.b - self.a
    }
    pub fn midpoint(self) -> Point {
        let p = self.a + self.b;
        Point::new(p.x / 2, p.y / 2)
    }
    pub fn normal(self) -> Point {
        let v = self.vector();
        Point::new(v.y, -v.x)
    }
    pub fn atan2(self) -> f64 {
        let v = self.vector();
        (v.y as f64).atan2(v.x as f64)
    }
    pub fn orientation(self) -> f64 {
        let a = self.atan2();
        if a < 0. { TAU + a } else { a }
    }
    pub fn direction(self) -> f64 {
        let a = self.atan2();
        if (a - PI).abs() < EPSILON {
            0.
        } else if a < 0. {
            a + PI
        } else {
            a
        }
    }
    pub fn parallel_to(self, b: Self) -> bool {
        let (u, v) = (self.vector(), b.vector());
        let c = u.cross(v);
        c * c < EPSILON * EPSILON * u.norm_squared() * v.norm_squared()
    }
    pub fn perpendicular_to(self, b: Self) -> bool {
        let (u, v) = (self.vector(), b.vector());
        let d = u.dot(v);
        d * d < EPSILON * EPSILON * u.norm_squared() * v.norm_squared()
    }
    pub fn overlap(self, b: Self, scale: Scale) -> Option<f64> {
        let connector = Self::new(self.a, b.a);
        if !self.parallel_to(b)
            || (connector.length() > scale.scaled(EPSILON) as f64 && !self.parallel_to(connector))
        {
            return None;
        }
        let extent = |l: Self| (l.a.x.min(l.b.x), l.a.x.max(l.b.x));
        let (lo, hi) = extent(self);
        let (l, h) = extent(b);
        if lo > h || hi < l {
            return None;
        }
        Some((hi.min(h) - lo.max(l)) as f64 / ((hi as f64 - lo as f64) / self.length()))
    }
    pub fn extend(&mut self, offset: f64) {
        let len = self.length();
        if len > 0. {
            let v = self.vector();
            let d = Point::new(
                (offset * (v.x as f64 / len)) as Coord,
                (offset * (v.y as f64 / len)) as Coord,
            );
            self.a -= d;
            self.b += d
        }
    }
    pub fn perp_distance_to(self, p: Point) -> f64 {
        if self.a == self.b {
            return self.a.distance_to(p);
        }
        self.vector().cross(p - self.a).abs() / self.length()
    }
    pub fn distance_to_squared(self, p: Point) -> f64 {
        self.closest(p, false).0
    }
    pub fn distance_to(self, p: Point) -> f64 {
        self.distance_to_squared(p).sqrt()
    }
    /// The squared distance uses the continuous projection, before integer truncation.
    pub fn closest(self, p: Point, infinite: bool) -> (f64, Point) {
        let v = self.vector();
        let w = p - self.a;
        let l = v.norm_squared();
        if l == 0. {
            return (w.norm_squared(), self.a);
        }
        let t = w.dot(v) / l;
        if !infinite {
            if t <= 0. {
                return (w.norm_squared(), self.a);
            }
            if t >= 1. {
                return ((p - self.b).norm_squared(), self.b);
            }
        }
        let x = t * v.x as f64 - w.x as f64;
        let y = t * v.y as f64 - w.y as f64;
        (x * x + y * y, self.at(t))
    }
    fn at(self, t: f64) -> Point {
        let v = self.vector();
        Point::new(
            (self.a.x as f64 + t * v.x as f64) as Coord,
            (self.a.y as f64 + t * v.y as f64) as Coord,
        )
    }
    pub fn intersection(self, b: Self) -> Option<Point> {
        let (u, v) = (self.vector(), b.vector());
        let d = u.cross(v);
        if d.abs() < EPSILON {
            return None;
        }
        let w = self.a - b.a;
        let t = v.cross(w) / d;
        let s = u.cross(w) / d;
        ((0. ..=1.).contains(&t) && (0. ..=1.).contains(&s)).then(|| self.at(t))
    }
    pub fn intersection_infinite(self, b: Self) -> Option<Point> {
        let (u, v) = (self.vector(), b.vector());
        let d = u.cross(v);
        if d.abs() < EPSILON {
            return None;
        }
        let t = (b.a - self.a).cross(v) / d;
        let x = self.a.x as f64 + t * u.x as f64;
        let y = self.a.y as f64 + t * u.y as f64;
        let valid = Coord::MIN as f64..=Coord::MAX as f64;
        (valid.contains(&x) && valid.contains(&y)).then(|| Point::new(x as Coord, y as Coord))
    }
}
impl Line3 {
    pub fn distance_to_squared(self, p: Point3) -> f64 {
        let v = self.vector();
        let w = p - self.a;
        let l = v.norm_squared();
        if l == 0. {
            return w.norm_squared();
        }
        let (x, y, z) = (v.x as f64, v.y as f64, v.z as f64);
        let (a, b, c) = (w.x as f64, w.y as f64, w.z as f64);
        let t = (a * x + b * y + c * z) / l;
        if t <= 0. {
            return w.norm_squared();
        }
        if t >= 1. {
            return (p - self.b).norm_squared();
        }
        let (dx, dy, dz) = (t * x - a, t * y - b, t * z - c);
        dx * dx + dy * dy + dz * dz
    }
}

/// Geometry.hpp segments_intersect. Shared endpoints on non-collinear
/// segments are excluded by the two zero products.
pub fn segments_intersect(a: Line, b: Line) -> bool {
    let signs = |l: Line, m: Line| {
        let v = l.vector();
        [m.a, m.b].map(|p| {
            let w = p - l.a;
            v.x.wrapping_mul(w.y)
                .wrapping_sub(v.y.wrapping_mul(w.x))
                .signum()
        })
    };
    let [s, t] = signs(a, b);
    let [u, v] = signs(b, a);
    if s * t > 0 || u * v > 0 {
        return false;
    }
    if s * t != 0 || u * v != 0 {
        return true;
    }
    if s != 0 || t != 0 {
        return false;
    }
    let delta = a.vector();
    let x = delta.x.abs() > delta.y.abs();
    let [i, j, k, l] = [a.a, a.b, b.a, b.b].map(|p| if x { p.x } else { p.y });
    i.min(j) <= k.max(l) && k.min(l) <= i.max(j)
}
