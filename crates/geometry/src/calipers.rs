//! MinAreaBoundingBox.cpp and libnest2d/utils/rotcalipers.hpp.
use crate::Point;
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MinAreaBoundingBox {
    pub axis: Point,
    bottom: i64,
    right: i64,
}

fn dot(a: Point, b: Point) -> i64 {
    a.x * b.x + a.y * b.y
}
fn normal(p: Point) -> Point {
    Point::new(-p.y, p.x)
}

// Compare nonnegative ratios without overflowing a cross product. Reciprocating
// the fractional parts reverses the ordering at every step.
type Ratio = (u128, u128);
fn compare((mut a, mut b): Ratio, (mut c, mut d): Ratio) -> Ordering {
    loop {
        let ord = (a / b).cmp(&(c / d));
        if ord != Ordering::Equal {
            return ord;
        }
        let (x, y) = (a % b, c % d);
        if x == 0 || y == 0 {
            return x.cmp(&y);
        }
        (a, b, c, d) = (d, y, b, x);
    }
}

// x86 long double rounds the square root and quotient to 64 significant
// bits before the caller converts the result to double.
fn extended_extent(value: i64, squared: u128) -> (u128, i32) {
    if value == 0 {
        return (0, 0);
    }
    let exponent = squared.ilog2() / 2;
    let scaled = squared << (126 - 2 * exponent);
    let floor = scaled.isqrt();
    let root = floor + u128::from(scaled - floor * floor > floor);
    let value = value.unsigned_abs() as u128;
    let shift = 63 - value.ilog2();
    let shift = shift + u32::from((value << shift) < root);
    let num = value << (shift + 63);
    let q = num / root;
    let twice = (num % root) * 2;
    let rounded = q + u128::from(twice > root || (twice == root && q % 2 == 1));
    (rounded, -((shift + exponent) as i32))
}

fn extent(value: i64, squared: u128) -> f64 {
    let (mantissa, exponent) = extended_extent(value, squared);
    mantissa as f64 * 2f64.powi(exponent)
}

impl MinAreaBoundingBox {
    pub fn width(self) -> f64 {
        extent(self.bottom, dot(self.axis, self.axis) as u128)
    }
    pub fn height(self) -> f64 {
        extent(self.right, dot(self.axis, self.axis) as u128)
    }
    /// fitIntoBoxRotation casts only the numerator to double. Rounding
    /// both extents first changes the branch for nominally square boxes.
    pub fn fit_aspect_ratio(self) -> f64 {
        let squared = dot(self.axis, self.axis) as u128;
        let (w, we) = extended_extent(self.bottom, squared);
        let (h, he) = extended_extent(self.right, squared);
        if w == 0 || h == 0 {
            return self.width() / self.height();
        }
        let w = (w as f64) as u128;
        let shift = 63 + u32::from(w < h);
        let num = w << shift;
        let q = num / h;
        let twice = 2 * (num % h);
        let rounded = q + u128::from(twice > h || (twice == h && q % 2 == 1));
        rounded as f64 * 2f64.powi(we - he - shift as i32)
    }
    pub fn angle_to_x(self) -> f64 {
        let angle = (self.axis.y as f64).atan2(self.axis.x as f64);
        if angle.is_sign_negative() { -(angle + std::f64::consts::TAU) } else { -angle }
    }
    pub fn from_convex(input: &[Point]) -> Option<Self> {
        Self::visit_convex(input, |_| true)
    }
    /// Visit support boxes in libnest2d order. Stop on false, returning the
    /// minimum-area box encountered before the stop.
    pub fn visit_convex(input: &[Point], mut visit: impl FnMut(Self) -> bool) -> Option<Self> {
        let mut points = input;
        if points.len() > 1 && points.first() == points.last() {
            points = &points[..points.len() - 1];
        }
        let n = points.len();
        if n < 3 {
            return None;
        }
        let reversed;
        if dot(normal(points[1] - points[0]), points[n - 1] - points[0]) < 0 {
            reversed = points.iter().copied().rev().collect::<Vec<_>>();
            points = &reversed;
        }
        let x = |&i: &usize| (points[i].x, points[i].y);
        let y = |&i: &usize| (points[i].y, -points[i].x);
        let mut rect = [(0..n).min_by_key(y)?, (0..n).max_by_key(x)?, (0..n).max_by_key(y)?, (0..n).min_by_key(x)?];
        let mut w = Point::new(1, 0);
        let mut seen = vec![false; n];
        let mut best = None;
        let mut area = (i64::MAX as u128, 1);
        for _ in 0..=n {
            let [b, r, t, l] = rect.map(|i| points[i]);
            let bottom = dot(w, r - l);
            let right = dot(normal(w), t - b);
            let d = dot(w, w) as u128;
            if !visit(Self { axis: w, bottom, right }) {
                break;
            }
            let candidate = ((bottom as u128) * (right as u128), d);
            if compare(candidate, area) != Ordering::Greater {
                best = Some(Self { axis: w, bottom, right });
                area = candidate;
            }
            let directions = [w, normal(w), -w, -normal(w)];
            let mut largest = (0, 1);
            let mut advance = [false; 4];
            let mut pivot = None;
            // Equal angles advance together. The last tie is inserted first.
            for i in [3, 0, 1, 2] {
                if rect[i] == rect[(i + 1) % 4] {
                    continue;
                }
                let edge = points[(rect[i] + 1) % n] - points[rect[i]];
                let proj = dot(directions[i], edge) as i128;
                let denom = dot(edge, edge) as u128;
                let angle = ((proj * proj) as u128, denom);
                if angle.0 >= d * denom {
                    continue;
                }
                match compare(angle, largest) {
                    Ordering::Less => continue,
                    Ordering::Greater => {
                        advance.fill(false);
                        largest = angle;
                    }
                    Ordering::Equal => {}
                }
                advance[i] = true;
                pivot = Some(i);
            }
            let Some(pivot) = pivot else { break };
            for (j, step) in rect.iter_mut().zip(advance) {
                if step {
                    *j = (*j + 1) % n
                }
            }
            rect.rotate_left(pivot);
            let i = rect[0];
            if seen[i] {
                break;
            }
            seen[i] = true;
            w = points[i] - points[(i + n - 1) % n];
        }
        best
    }
}
