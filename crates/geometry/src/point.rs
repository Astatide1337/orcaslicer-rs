//! Point.hpp and Point.cpp
use crate::{Coord, EPSILON, Line, Line3, Scale, fast_round_up};
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

macro_rules! point {
($name:ident, $($field:ident),+) => {
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq,PartialOrd,Ord,Hash)]
pub struct $name {$(pub $field:Coord),+}
impl $name{
pub const fn new($($field:Coord),+)->Self{Self{$($field),+}}
pub fn rounded($($field:f64),+)->Self{Self::new($($field.round() as Coord),+)}
pub fn new_scale(scale:Scale,$($field:f64),+)->Self{Self::new($(scale.scaled($field)),+)}
pub fn mul_trunc(self,t:f64)->Self{Self::new($((self.$field as f64*t) as Coord),+)}
pub fn mul_round(self,t:f64)->Self{Self::rounded($(self.$field as f64*t),+)}
pub fn lerp(self,b:Self,t:f64)->Self{Self::new($(((1.-t)*self.$field as f64+t*b.$field as f64) as Coord),+)}
pub fn distance_to(self,b:Self)->f64{(b-self).norm_squared().sqrt()}
pub fn rotated(self,angle:f64)->Self{let(s,c)=angle.sin_cos(); self.rotated_cs(c,s)}
pub fn rotated_cs(mut self,c:f64,s:f64)->Self{let(x,y)=(self.x as f64,self.y as f64);self.x=(c*x-s*y).round() as Coord; self.y=(c*y+s*x).round() as Coord;self}
pub fn rotate_90_degree_ccw(mut self)->Self{(self.x,self.y)=(-self.y,self.x);self}
}
impl Add for $name {type Output=Self;fn add(self,b:Self)->Self{Self::new($(self.$field+b.$field),+)}}
impl Sub for $name {type Output=Self;fn sub(self,b:Self)->Self{Self::new($(self.$field-b.$field),+)}}
impl Neg for $name {type Output=Self;fn neg(self)->Self{Self::new($(-self.$field),+)}}
impl AddAssign for $name {fn add_assign(&mut self,b:Self){*self=*self+b}}
impl SubAssign for $name {fn sub_assign(&mut self,b:Self){*self=*self-b}}
}}
point!(Point, x, y);
point!(Point3, x, y, z);

impl Point {
    pub fn with_z(self, z: Coord) -> Point3 {
        Point3::new(self.x, self.y, z)
    }
    pub fn dot(self, b: Self) -> f64 {
        self.x as f64 * b.x as f64 + self.y as f64 * b.y as f64
    }
    pub fn cross(self, b: Self) -> f64 {
        self.x as f64 * b.y as f64 - self.y as f64 * b.x as f64
    }
    pub fn norm_squared(self) -> f64 {
        self.dot(self)
    }
    pub fn is_approx(self, b: Self, epsilon: Coord) -> bool {
        (self.x - b.x).abs() < epsilon && (self.y - b.y).abs() < epsilon
    }
    pub fn rotated_about(self, angle: f64, center: Self) -> Self {
        let (s, c) = angle.sin_cos();
        let (x, y) = (center.x as f64, center.y as f64);
        let (dx, dy) = (self.x as f64 - x, self.y as f64 - y);
        Self::new(
            fast_round_up(x + c * dx - s * dy),
            fast_round_up(y + s * dx + c * dy),
        )
    }
    pub fn ccw(self, a: Self, b: Self) -> f64 {
        (b - a).cross(self - a)
    }
    pub fn ccw_angle(self, a: Self, b: Self) -> f64 {
        let angle = |p: Point| (p.x as f64).atan2(p.y as f64);
        let d = angle(a - self) - angle(b - self);
        if d <= 0. {
            d + std::f64::consts::TAU
        } else {
            d
        }
    }
    /// Equal distances prefer the last candidate, except an exact match stops the scan.
    pub fn nearest_point_index(self, points: &[Point]) -> Option<usize> {
        let mut best = None;
        let mut distance = f64::INFINITY;
        for (i, &p) in points.iter().enumerate() {
            let d = (self - p).norm_squared();
            if d <= distance {
                distance = d;
                best = Some(i);
                if d < EPSILON {
                    break;
                }
            }
        }
        best
    }
    pub fn nearest_point(self, points: &[Point]) -> Option<Self> {
        self.nearest_point_index(points).map(|i| points[i])
    }
    pub fn projection_onto(self, line: Line) -> Self {
        let Line { a, b } = line;
        if a == b {
            return a;
        }
        let v = b - a;
        let t = (b - self).dot(v) / v.norm_squared();
        if (0. ..=1.).contains(&t) {
            Self::new(
                (t * a.x as f64 + (1. - t) * b.x as f64) as Coord,
                (t * a.y as f64 + (1. - t) * b.y as f64) as Coord,
            )
        } else if (a - self).norm_squared() < (b - self).norm_squared() {
            a
        } else {
            b
        }
    }
}
impl Point3 {
    pub fn xy(self) -> Point {
        Point::new(self.x, self.y)
    }
    pub fn norm_squared(self) -> f64 {
        let (x, y, z) = (self.x as f64, self.y as f64, self.z as f64);
        (x * x + y * y) + z * z
    }
    pub fn rotated_about(self, angle: f64, center: Self) -> Self {
        (self - center).rotated(angle) + center
    }
    pub fn nearest_point(self, points: &[Point]) -> Option<Self> {
        self.xy().nearest_point(points).map(|p| p.with_z(self.z))
    }
    pub fn projection_onto(self, line: Line3) -> Self {
        let p = self.xy().projection_onto(line.xy());
        let len = line.length();
        if len < EPSILON {
            return p.with_z(line.a.z);
        }
        let t = (p.distance_to(line.a.xy()) / len).clamp(0., 1.);
        p.with_z((line.a.z as f64 + t * (line.b.z - line.a.z) as f64) as Coord)
    }
}
pub fn collect_duplicates(mut points: Vec<Point>) -> Vec<Point> {
    points.sort_unstable();
    points
        .chunk_by(|a, b| a == b)
        .filter(|g| g.len() > 1)
        .map(|g| g[0])
        .collect()
}
pub fn has_duplicate_successive_points(points: &[Point], closed: bool) -> bool {
    points.windows(2).any(|p| p[0] == p[1])
        || (closed && points.len() >= 2 && points.first() == points.last())
}

/// Point.cpp int128 predicates. Native i128 makes the approximate filter unnecessary.
pub fn cross_sign(a: Point, b: Point) -> i8 {
    (a.x as i128 * b.y as i128 - a.y as i128 * b.x as i128).signum() as i8
}
pub fn orient(a: Point, b: Point, c: Point) -> i8 {
    cross_sign(b - a, c - a)
}

/// Int128.hpp comparison, with the reference sign convention for denominators.
pub fn compare_rationals(p1: Coord, q1: Coord, p2: Coord, q2: Coord) -> i8 {
    let sign = cross_sign(Point::new(p1, q1), Point::new(p2, q2));
    if (q1 < 0) == (q2 < 0) { sign } else { -sign }
}

/// Point.hpp ClosestPointInRadiusLookup. Store equal keys in insertion
/// order and walk each cell backwards to match libstdc++ equal_range.
#[derive(Debug)]
pub struct ClosestPointInRadiusLookup {
    radius2: f64,
    shift: u32,
    cells: std::collections::HashMap<Point, Vec<(usize, Point)>>,
}
impl ClosestPointInRadiusLookup {
    pub fn new(radius: Coord) -> Self {
        assert!((0..(1 << 29) - 2).contains(&radius));
        let shift = (2 * radius + 4).ilog2() + 1;
        Self {
            radius2: radius as f64 * radius as f64,
            shift,
            cells: Default::default(),
        }
    }
    fn key(&self, p: Point) -> Point {
        Point::new(p.x >> self.shift, p.y >> self.shift)
    }
    pub fn insert(&mut self, id: usize, p: Point) {
        self.cells.entry(self.key(p)).or_default().push((id, p))
    }
    pub fn erase(&mut self, id: usize, p: Point) -> bool {
        let key = self.key(p);
        let Some(cell) = self.cells.get_mut(&key) else {
            return false;
        };
        let Some(i) = cell.iter().rposition(|e| *e == (id, p)) else {
            return false;
        };
        cell.remove(i);
        true
    }
    pub fn find_all(&self, p: Point) -> impl Iterator<Item = (usize, f64)> + '_ {
        let half = 1 << (self.shift - 1);
        let corner = self.key(p + Point::new(half, half));
        (-1..=0)
            .flat_map(move |y| (-1..=0).map(move |x| corner + Point::new(x, y)))
            .filter_map(|key| self.cells.get(&key))
            .flat_map(|cell| cell.iter().rev())
            .filter_map(move |&(id, q)| {
                let d = (p - q).norm_squared();
                (d <= self.radius2).then_some((id, d))
            })
    }
    pub fn find(&self, p: Point) -> Option<(usize, f64)> {
        self.find_all(p)
            .filter(|(_, d)| *d < self.radius2)
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }
}
