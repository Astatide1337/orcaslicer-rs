//! Geometry.cpp and Geometry.hpp
use crate::{Coord, EPSILON, Line, Point, Polygon, Scale};
use std::f64::consts::PI;
pub fn rad2deg(a: f64) -> f64 {
    180. * a / PI
}
/// Rounds like the reference, which `f64::to_radians` does not.
pub fn deg2rad(a: f64) -> f64 {
    PI * a / 180.
}
pub fn rad2deg_dir(a: f64) -> f64 {
    let a = if a < PI { -a + PI / 2. } else { a + PI / 2. };
    rad2deg(if a < 0. { a + PI } else { a })
}
pub fn directions_parallel(a: f64, b: f64, tolerance: f64) -> bool {
    let d = (a - b).abs();
    let t = tolerance + EPSILON;
    d < t || (d - PI).abs() < t
}
pub fn directions_perpendicular(a: f64, b: f64, tolerance: f64) -> bool {
    let d = (a - b).abs();
    let t = tolerance + EPSILON;
    (d - 0.5 * PI).abs() < t || (d - 1.5 * PI).abs() < t
}
pub fn linint(x: f64, lo: f64, hi: f64, new_lo: f64, new_hi: f64) -> f64 {
    (x - lo) * (new_hi - new_lo) / (hi - lo) + new_lo
}

pub type Vec3d = [f64; 3];
pub type Vec3f = [f32; 3];
/// Row-major affine matrix. The implicit fourth row is [0, 0, 0, 1].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transformation {
    pub matrix: [[f64; 4]; 3],
}
impl Default for Transformation {
    fn default() -> Self {
        Self { matrix: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]] }
    }
}
impl Transformation {
    pub fn offset(self) -> Vec3d {
        self.matrix.map(|row| row[3])
    }
    pub fn set_offset(&mut self, v: Vec3d) {
        for (row, x) in self.matrix.iter_mut().zip(v) {
            row[3] = x
        }
    }
    /// Geometry.cpp extract_euler_angles(Transform3d), using Eigen 5's legacy
    /// eulerAngles(2,1,0). This normalizes columns without removing shear.
    pub fn extract_euler_angles(self) -> Vec3d {
        let mut m = self.matrix;
        for j in 0..3 {
            let [x, y, z] = m.map(|r| r[j]);
            let l = (x * x + y * y + z * z).sqrt();
            if l > 0. {
                for r in &mut m {
                    r[j] /= l
                }
            }
        }
        Self { matrix: m }.rotation_angles()
    }
    /// Matrix overload assumes its input is already a rotation.
    pub fn rotation_angles(self) -> Vec3d {
        let m = self.matrix;
        let mut z = m[1][0].atan2(m[0][0]);
        let (a, b) = (m[2][2].abs(), m[2][1].abs());
        let p = a.max(b);
        let mut c2 = if p == 0. {
            0.
        } else {
            let t = a.min(b) / p;
            p * (1. + t * t).sqrt()
        };
        if z < 0. {
            z += PI;
            c2 = -c2
        }
        let y = (-m[2][0]).atan2(c2);
        let (s, c) = z.sin_cos();
        let x = (s * m[0][2] - c * m[1][2]).atan2(c * m[1][1] - s * m[0][1]);
        [x, y, z]
    }
}
// Eigen 5 Geometry_SIMD.h double quaternion product, lane ordering xyzw.
fn product([x, y, z, w]: [f64; 4], [a, b, c, d]: [f64; 4]) -> [f64; 4] {
    [
        (w * a + y * c) - (z * b - x * d),
        (w * b + y * d) + (z * a - x * c),
        (w * c - y * a) + (z * d + x * b),
        (w * d - y * b) - (z * c + x * a),
    ]
}
pub(crate) fn axis_rotation(rotation: Vec3d, order: [usize; 3]) -> [Vec3d; 3] {
    let axis = |i: usize| {
        let (s, c) = (rotation[i] * 0.5).sin_cos();
        let mut q = [0. * s, 0. * s, 0. * s, c];
        q[i] = s;
        q
    };
    let [x, y, z, w] = product(product(axis(order[0]), axis(order[1])), axis(order[2]));
    let (tx, ty, tz) = (2. * x, 2. * y, 2. * z);
    [
        [1. - (ty * y + tz * z), ty * x - tz * w, tz * x + ty * w],
        [ty * x + tz * w, 1. - (tx * x + tz * z), tz * y - tx * w],
        [tz * x - ty * w, tz * y + tx * w, 1. - (tx * x + ty * y)],
    ]
}
/// The angle about Z between two rotations that differ in nothing else.
pub fn rotation_diff_z(from: Vec3d, to: Vec3d) -> f64 {
    let axis = |i: usize, angle: f64| {
        let (s, c) = (angle * 0.5).sin_cos();
        let mut q = [0. * s, 0. * s, 0. * s, c];
        q[i] = s;
        q
    };
    let turns = [(1, to[1]), (0, to[0]), (0, -from[0]), (1, -from[1]), (2, -from[2])];
    let [x, y, z, w] = turns.into_iter().fold(axis(2, to[2]), |q, (i, angle)| product(q, axis(i, angle)));
    let n = (x * x + y * y + z * z).sqrt();
    if n == 0. {
        return 0.;
    }
    let angle = 2. * n.atan2(w.abs());
    if z / (if w < 0. { -n } else { n }) < 0. { -angle } else { angle }
}
/// `AngleAxis` about Z as a matrix.
pub fn rotation_z(angle: f64) -> Transformation {
    let (s, c) = angle.sin_cos();
    Transformation { matrix: [[c, 0. - s, 0., 0.], [0. + s, c, 0., 0.], [0., 0., (1. - c) + c, 0.]] }
}
pub fn assemble_transform(translation: Vec3d, rotation: Vec3d, scale: Vec3d, mirror: Vec3d) -> Transformation {
    let r = axis_rotation(rotation, [2, 1, 0]);
    let mut t = Transformation::default();
    for (i, row) in t.matrix.iter_mut().enumerate() {
        for j in 0..3 {
            row[j] = (t_identity_product(i, r, j)) * (scale[j] * mirror[j]);
        }
        row[3] = translation[i];
    }
    t
}
// Multiplication by Identity still affects the signs of zero components.
fn t_identity_product(i: usize, r: [Vec3d; 3], j: usize) -> f64 {
    let e = Transformation::default().matrix[i];
    e[0] * r[0][j] + e[1] * r[1][j] + e[2] * r[2][j]
}

/// Geometry/ConvexHull.cpp uses Geometry::orient, distinct from int128::orient.
fn ccw(a: Point, b: Point, c: Point) -> bool {
    if [a, b, c].iter().all(|p| p.x <= u32::MAX as i64 && p.y <= u32::MAX as i64) {
        let cross = |p: Point, q: Point| p.x.wrapping_mul(q.y).wrapping_sub(p.y.wrapping_mul(q.x));
        cross(b, c).wrapping_sub(cross(a, c)).wrapping_add(cross(a, b)) > 0
    } else {
        b.cross(c) - a.cross(c) + a.cross(b) > 0.
    }
}
pub fn convex_hull(mut points: Vec<Point>) -> Polygon {
    points.sort_unstable();
    points.dedup();
    if points.len() < 3 {
        return Polygon::default();
    }
    let mut hull = Vec::with_capacity(2 * points.len());
    let append = |h: &mut Vec<Point>, p: Point, min: usize| {
        while h.len() >= min && !ccw(p, h[h.len() - 2], h[h.len() - 1]) {
            h.pop();
        }
        h.push(p)
    };
    for &p in &points {
        append(&mut hull, p, 2)
    }
    let min = hull.len() + 1;
    for &p in points.iter().rev().skip(1) {
        append(&mut hull, p, min)
    }
    hull.pop();
    Polygon::new(hull)
}

/// Circle.hpp and Circle.cpp
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Circle {
    pub center: Point,
    pub radius: f64,
}
impl Circle {
    pub fn through(p: Point, q: Point, r: Point, max_radius: f64, scale: Scale) -> Option<Self> {
        let [(x1, y1), (x2, y2), (x3, y3)] = [p, q, r].map(|v| (v.x as f64, v.y as f64));
        if ((y1 - y2) * (x1 - x3) - (y1 - y3) * (x1 - x2)).abs() <= scale.scale(scale.scale(0.0001)) {
            return None;
        }
        let a = x1 * (y2 - y3) - y1 * (x2 - x3) + x2 * y3 - x3 * y2;
        if a.abs() < scale.scaled_epsilon() {
            return None;
        }
        let b = p.norm_squared() * (y3 - y2) + q.norm_squared() * (y1 - y3) + r.norm_squared() * (y2 - y1);
        let c = p.norm_squared() * (x2 - x3) + q.norm_squared() * (x3 - x1) + r.norm_squared() * (x1 - x2);
        let (x, y) = (-b / (2. * a), -c / (2. * a));
        let (dx, dy) = (x - x1, y - y1);
        let radius = (dx * dx + dy * dy).sqrt();
        (radius <= max_radius).then(|| Self { center: Point::rounded(x, y), radius })
    }
    pub fn closest_point(self, p: Point) -> Point {
        let v = p - self.center;
        let l = v.norm_squared().sqrt();
        if l == 0. {
            return self.center;
        }
        self.center + Point::new((v.x as f64 / l * self.radius) as Coord, (v.y as f64 / l * self.radius) as Coord)
    }
    pub fn polar_radians(self, p: Point) -> f64 {
        Line::new(self.center, p).orientation()
    }
}
impl Transformation {
    pub fn transform_point(self, [x, y, z]: Vec3d) -> Vec3d {
        self.matrix.map(|[a, b, c, d]| a * x + b * y + c * z + d)
    }
    /// `transform(const Pointf3s&, const Transform3d&)`. Eigen computes the coordinates of a list of points in pairs:
    /// x and y together, and z alone, whose sum goes from the right.
    pub fn transform_points(self, points: &mut [Vec3d]) {
        for p in points {
            let [x, y, z] = *p;
            let [a, b, c, d] = self.matrix[2];
            *p = self.transform_point(*p);
            p[2] = a * x + (b * y + c * z) + d;
        }
    }
    pub fn transform_point_f32(self, [x, y, z]: Vec3f) -> Vec3f {
        self.matrix.map(|[a, b, c, d]| a as f32 * x + b as f32 * y + c as f32 * z + d as f32)
    }
}
pub fn norm_squared4([x, y, z, w]: [f64; 4]) -> f64 {
    (x * x + z * z) + (y * y + w * w)
}
pub fn norm_squared4_f32([x, y, z, w]: [f32; 4]) -> f32 {
    (x * x + z * z) + (y * y + w * w)
}

pub const ZERO_TOLERANCE: f64 = 0.000005;
impl Circle {
    pub fn perpendicular_point(a: Point, b: Point, c: Point) -> Option<Point> {
        let (x, y) = (a.x as f64, a.y as f64);
        let (dx, dy) = (b.x as f64 - x, b.y as f64 - y);
        let t = ((c.x as f64 - x) * dx + (c.y as f64 - y) * dy) / (dx * dx + dy * dy);
        if !(ZERO_TOLERANCE..=1.).contains(&t) || (1. - t).abs() < ZERO_TOLERANCE {
            return None;
        }
        Some(Point::new((x + t * dx) as Coord, (y + t * dy) as Coord))
    }
    pub fn deviation_sum_squared(self, pts: &[Point], tolerance: f64) -> Option<f64> {
        let mut total = 0.;
        for p in pts
            .iter()
            .copied()
            .skip(1)
            .take(pts.len().saturating_sub(2))
            .chain(pts.windows(2).filter_map(|w| Self::perpendicular_point(w[0], w[1], self.center)))
        {
            let d = (p.distance_to(self.center) - self.radius).abs();
            if d > tolerance {
                return None;
            }
            total += d * d
        }
        Some(total)
    }
    pub fn fit(pts: &[Point], max_radius: f64, tolerance: f64, scale: Scale) -> Option<Self> {
        let n = pts.len();
        if n < 3 {
            return None;
        }
        let mid = n / 2;
        let middle = if n == 3 { pts[1] } else { Line::new(pts[mid - 1], pts[mid + n % 2]).midpoint() };
        let test = |p| {
            let circle = Self::through(pts[0], p, pts[n - 1], max_radius, scale)?;
            Some((circle, circle.deviation_sum_squared(pts, tolerance)?))
        };
        if let Some((circle, _)) = test(middle) {
            return Some(circle);
        }
        (1..n - 1).filter(|&i| i != mid).filter_map(|i| test(pts[i])).min_by(|a, b| a.1.total_cmp(&b.1)).map(|v| v.0)
    }
    pub fn tangential_vector(p: Vec3f, c: Vec3f, ccw: bool) -> Vec3f {
        let (mut x, mut y) = (c[0] - p[0], c[1] - p[1]);
        let n = (x * x + y * y).sqrt();
        if n > 0. {
            x /= n;
            y /= n
        }
        if ccw { [y, -x, 0.] } else { [-y, x, 0.] }
    }
}

/// XY hull retaining the original elevation of each selected point.
pub fn convex_hull_xy(mut points: Vec<Vec3d>, scale: Scale) -> Vec<Vec3d> {
    if points.len() < 3 {
        return Vec::new();
    }
    fn key(x: f64) -> u64 {
        let b = if x == 0. { 0 } else { x.to_bits() };
        if x < 0. { !b } else { b ^ (1 << 63) }
    }
    crate::libstdcxx_sort::sort(&mut points, |p| (key(p[0]), key(p[1])));
    let to_point = |p: Vec3d| Point::new_scale(scale, p[0], p[1]);
    let mut hull = Vec::with_capacity(2 * points.len());
    let append = |h: &mut Vec<Vec3d>, p: Vec3d, min: usize| {
        while h.len() >= min && !ccw(to_point(p), to_point(h[h.len() - 2]), to_point(h[h.len() - 1])) {
            h.pop();
        }
        h.push(p)
    };
    for &p in &points {
        append(&mut hull, p, 2)
    }
    let min = hull.len() + 1;
    for &p in points.iter().rev().skip(1) {
        append(&mut hull, p, min)
    }
    hull.pop();
    hull
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ConvexChains {
    bottom: Vec<[f64; 2]>,
    top: Vec<[f64; 2]>,
}
impl ConvexChains {
    pub fn bottom(&self) -> &[[f64; 2]] {
        &self.bottom
    }
    pub fn top(&self) -> &[[f64; 2]] {
        &self.top
    }
    pub fn new(src: &[[f64; 2]]) -> Self {
        if src.len() < 2 {
            return Self::default();
        }
        let mut left = 0;
        let mut right = 0;
        for i in 1..src.len() {
            if src[i] < src[left] {
                left = i
            }
            if src[i] > src[right] {
                right = i
            }
        }
        let chain = |a: usize, b: usize| {
            let mut points: Vec<_> = (0..=(b + src.len() - a) % src.len()).map(|j| src[(a + j) % src.len()]).collect();
            while points.len() > 1 && points[points.len() - 2][0] == src[b][0] {
                points.pop();
            }
            points
        };
        let bottom = chain(left, right);
        let mut top = chain(right, left);
        top.reverse();
        if bottom.len() < 2 || top.len() < 2 {
            return Self::default();
        }
        Self { bottom, top }
    }
    pub fn contains(&self, [x, y]: [f64; 2]) -> bool {
        let i = self.bottom.partition_point(|p| p[0] < x);
        let j = self.top.partition_point(|p| p[0] < x);
        if i == self.bottom.len() || j == self.top.len() {
            return false;
        }
        if i == 0 || j == 0 {
            return x == self.bottom[0][0] && self.bottom[0][1] <= y && y <= self.top[0][1];
        }
        let side = |p: &[[f64; 2]], i: usize| {
            let [a, b] = p[i - 1];
            (p[i][0] - a) * (y - b) - (p[i][1] - b) * (x - a)
        };
        side(&self.bottom, i) >= 0. && side(&self.top, j) <= 0.
    }
}
