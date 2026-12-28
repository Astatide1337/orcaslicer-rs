//! BoundingBox.hpp and BoundingBox.cpp
use crate::{Coord, Line, Point, Polygon, align_to_grid};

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
impl BoundingBox {
    pub fn new(min: Point, max: Point) -> Self {
        Self {
            min,
            max,
            defined: min.x < max.x && min.y < max.y,
        }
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
        self.max.x >= b.min.x
            && self.min.x <= b.max.x
            && self.max.y >= b.min.y
            && self.min.y <= b.max.y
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
        [
            self.min,
            Point::new(self.max.x, self.min.y),
            self.max,
            Point::new(self.min.x, self.max.y),
        ]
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
