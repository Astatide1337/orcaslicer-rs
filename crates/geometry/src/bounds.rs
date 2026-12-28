//! BoundingBox.hpp and BoundingBox.cpp
use crate::{Coord, ExPolygon, Line, Point, Polygon, align_to_grid};

#[derive(Clone, Copy, Debug, Default)]
pub struct BoundingBox {
    pub min: Point,
    pub max: Point,
    pub defined: bool,
}
impl PartialEq for BoundingBox {
    fn eq(&self, b: &Self) -> bool {
        self.min == b.min && self.max == b.max
    }
}
impl Eq for BoundingBox {}

/// `get_extents`. Contours without an area do not count, except that the corners
/// of an undefined box are those of the first polygon.
pub trait Extents {
    fn extents(&self) -> BoundingBox;
}
impl Extents for [Polygon] {
    fn extents(&self) -> BoundingBox {
        let mut boxes = self.iter().map(|p| BoundingBox::from_points(&p.points, false));
        let mut out = boxes.next().unwrap_or_default();
        boxes.for_each(|b| out.merge_box(b));
        out
    }
}
impl Extents for [ExPolygon] {
    fn extents(&self) -> BoundingBox {
        let mut out = BoundingBox::default();
        self.iter().for_each(|e| out.merge_box(BoundingBox::from_points(&e.contour.points, false)));
        out
    }
}
impl BoundingBox {
    pub fn new(min: Point, max: Point) -> Self {
        Self { min, max, defined: min.x < max.x && min.y < max.y }
    }
    pub fn from_points(points: &[Point], include_boundary: bool) -> Self {
        let mut out = Self::default();
        for &p in points {
            out.merge(p)
        }
        if !include_boundary {
            out.defined = out.min.x < out.max.x && out.min.y < out.max.y
        }
        out
    }
    pub fn merge(&mut self, p: Point) {
        if self.defined {
            self.min = Point::new(self.min.x.min(p.x), self.min.y.min(p.y));
            self.max = Point::new(self.max.x.max(p.x), self.max.y.max(p.y))
        } else {
            self.min = p;
            self.max = p;
            self.defined = true
        }
    }
    pub fn merge_box(&mut self, b: Self) {
        if b.defined {
            self.merge(b.min);
            self.merge(b.max)
        }
    }
    pub fn size(self) -> Point {
        self.max - self.min
    }
    pub fn area(self) -> f64 {
        let d = self.size();
        d.x as f64 * d.y as f64
    }
    pub fn center(self) -> Point {
        Line::new(self.min, self.max).midpoint()
    }
    pub fn radius(self) -> f64 {
        0.5 * self.min.distance_to(self.max)
    }
    pub fn contains(self, p: Point) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }
    pub fn overlap(self, b: Self) -> bool {
        self.max.x >= b.min.x && self.min.x <= b.max.x && self.max.y >= b.min.y && self.min.y <= b.max.y
    }
    pub fn translate(&mut self, v: Point) {
        self.min += v;
        self.max += v
    }
    pub fn offset(&mut self, delta: f64) {
        let v = Point::rounded(delta, delta);
        self.min -= v;
        self.max += v
    }
    pub fn scaled(mut self, factor: f64) -> Self {
        self.min = self.min.mul_trunc(factor);
        self.max = self.max.mul_trunc(factor);
        self
    }
    pub fn corners(self) -> [Point; 4] {
        [self.min, Point::new(self.max.x, self.min.y), self.max, Point::new(self.min.x, self.max.y)]
    }
    pub fn polygon(self) -> Polygon {
        Polygon::new(self.corners().to_vec())
    }
    pub fn rotated(self, angle: f64, center: Option<Point>) -> Self {
        Self::from_points(
            &self.corners().map(|p| match center {
                Some(c) => p.rotated_about(angle, c),
                None => p.rotated(angle),
            }),
            true,
        )
    }
    pub fn align_to_grid(&mut self, size: Coord) {
        if self.defined {
            self.min.x = align_to_grid(self.min.x, size, 0);
            self.min.y = align_to_grid(self.min.y, size, 0)
        }
    }
}

use crate::{Transformation, Vec3d};
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BoundingBoxf3 {
    pub min: Vec3d,
    pub max: Vec3d,
    pub defined: bool,
}
impl BoundingBoxf3 {
    pub fn new(min: Vec3d, max: Vec3d) -> Self {
        Self { min, max, defined: (0..3).all(|i| min[i] < max[i]) }
    }
    pub fn from_points(points: &[Vec3d]) -> Option<Self> {
        let mut b = Self::default();
        points.first()?;
        for &p in points {
            b.merge(p)
        }
        Some(Self::new(b.min, b.max))
    }
    pub fn merge(&mut self, p: Vec3d) {
        if !self.defined {
            self.min = p;
            self.max = p;
            self.defined = true;
            return;
        }
        for (i, x) in p.into_iter().enumerate() {
            if x < self.min[i] {
                self.min[i] = x
            }
            if x > self.max[i] {
                self.max[i] = x
            }
        }
    }
    pub fn size(self) -> Vec3d {
        std::array::from_fn(|i| self.max[i] - self.min[i])
    }
    pub fn center(self) -> Vec3d {
        std::array::from_fn(|i| (self.max[i] + self.min[i]) / 2.)
    }
    pub fn radius(self) -> f64 {
        let [x, y, z] = self.size();
        0.5 * (x * x + y * y + z * z).sqrt()
    }
    pub fn max_size(self) -> f64 {
        let [x, y, z] = self.size();
        x.max(y.max(z))
    }
    pub fn contains(self, p: Vec3d) -> bool {
        (0..3).all(|i| self.min[i] <= p[i] && p[i] <= self.max[i])
    }
    pub fn intersects(self, b: Self) -> bool {
        (0..3).all(|i| self.min[i] < b.max[i] && self.max[i] > b.min[i])
    }
    pub fn offset(&mut self, d: f64) {
        for i in 0..3 {
            self.min[i] -= d;
            self.max[i] += d
        }
    }
    pub fn translate(&mut self, v: Vec3d) {
        for (i, x) in v.into_iter().enumerate() {
            self.min[i] += x;
            self.max[i] += x
        }
    }
    pub fn transformed(self, t: Transformation) -> Self {
        let mut out = Self::default();
        for mask in [0, 1, 3, 2, 4, 5, 7, 6] {
            let p: Vec3d = std::array::from_fn(|i| if mask & (1 << i) == 0 { self.min[i] } else { self.max[i] });
            // The 3x8 homogeneous matrix product uses a scalar reduction on row 2.
            let mut v = t.transform_point(p);
            let [a, b, c, d] = t.matrix[2];
            v[2] = a * p[0] + (b * p[1] + c * p[2]) + d;
            out.merge(v)
        }
        Self::new(out.min, out.max)
    }
}
