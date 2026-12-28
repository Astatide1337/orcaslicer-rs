//! MutablePolygon.cpp, smooth_outward. The next vertex is at the front.
//! Keep the original head when inserting new points across the closing edge.
use orca_geometry::{Point, Polygon};
use std::collections::VecDeque;

struct Ring {
    points: VecDeque<Point>,
    head: usize,
    pending: usize,
}
impl Ring {
    fn front(&mut self) -> Point {
        let p = self.points.pop_front().unwrap();
        self.pending = self.pending.saturating_sub(1);
        self.head = self.head.saturating_sub(1);
        p
    }
    fn back(&mut self) {
        self.points.pop_back();
        self.pending = self.pending.min(self.points.len());
        if self.head == self.points.len() {
            self.head = 0;
        }
    }
    fn keep(&mut self) {
        self.points.rotate_left(1);
        self.pending -= 1;
        self.head = if self.head == 0 { self.points.len() - 1 } else { self.head - 1 };
    }
    fn narrow(&mut self, tip: Point, length: f64) -> bool {
        #[derive(PartialEq, Clone, Copy)]
        enum State {
            Free,
            Blocked,
            Far,
        }
        use State::*;
        let (mut forward, mut backward) = (Free, Free);
        let limit = length * length;
        let mut next = 0.;
        while self.points.len() >= 3 {
            let n = self.points.len();

            let (prev, after) = (self.points[n - 2], self.points[1]);
            if forward == Far && backward == Far {
                next = (after - prev).norm_squared();
                if next > limit {
                    break;
                }
                self.back();
                self.front();
                if self.points.len() <= 2 {
                    return true;
                }
                forward = Free;
                backward = Free;
            } else if forward != Free && backward != Free {
                break;
            }
            let n = self.points.len();
            let (a, b) = (self.points[n - 1], self.points[0]);
            let (prev, after) = (self.points[n - 2], self.points[1]);
            if forward == Free && (backward != Free || (b - tip).norm_squared() < (a - tip).norm_squared()) {
                if (b - a).cross(after - a) > 0. {
                    forward = Blocked;
                } else if (after - a).norm_squared() > limit {
                    forward = Far;
                    next = (after - a).norm_squared();
                } else {
                    self.front();
                }
            } else if (prev - b).cross(a - b) > 0. {
                backward = Blocked;
            } else if (b - prev).norm_squared() > limit {
                backward = Far;
                next = (b - prev).norm_squared();
            } else {
                self.back();
            }
        }
        let n = self.points.len();
        if n <= 3 {
            if n < 3 || (forward == Far && backward == Far) {
                self.points.clear();
            }
            return true;
        }
        let (a, b) = (self.points[n - 1], self.points[0]);
        let (prev, after) = (self.points[n - 2], self.points[1]);
        let cur = (b - a).norm_squared();
        let threshold = (length - 100.).powi(2);
        if (forward == Blocked && backward == Blocked) || cur > threshold {
            return false;
        }
        if next < threshold {
            if forward == Far {
                self.back();
            }
            if backward == Far {
                self.front();
            }
            return self.points.len() <= 2;
        }
        if forward == Blocked || backward == Blocked {
            let (v, d) = if forward == Far { (after - b, b - a) } else { (prev - a, a - b) };
            let aa = v.norm_squared();
            let bb = 2. * d.dot(v);
            let t = (-bb + (bb * bb - 4. * aa * (cur - limit)).sqrt()) / (2. * aa);
            self.points[if backward == Far { 0 } else { n - 1 }] += v.mul_trunc(t);
        } else {
            let t = (length - cur.sqrt()) / (next.sqrt() - cur.sqrt());
            self.points[n - 1] += (prev - a).mul_trunc(t);
            self.points[0] += (after - b).mul_trunc(t);
        }
        false
    }

    fn cut(&mut self, p: Point, mut a: Point, mut b: Point, length: f64) {
        let swap = a.norm_squared() > b.norm_squared();
        if swap {
            std::mem::swap(&mut a, &mut b);
        }
        let (u, v) = (a.norm_squared().sqrt(), b.norm_squared().sqrt());
        let x = a.x as f64 / u + b.x as f64 / v;
        let y = a.y as f64 / u + b.y as f64 / v;
        let d2 = a.norm_squared() - (a.x as f64 * x + a.y as f64 * y).powi(2) / (x * x + y * y);
        let limit = length * length;
        if d2 < 10000. {
            return;
        }
        if d2 < 0.25 * limit + 100. {
            let k = -2. * a.dot(b);
            let t =
                (-k + (k * k - 4. * b.norm_squared() * (a.norm_squared() - limit)).sqrt()) / (2. * b.norm_squared());
            self.points.push_back(p + b.mul_trunc(t));
        } else {
            let t = (0.25 * limit / d2).sqrt();
            let mut pair = [p + a.mul_trunc(t), p + b.mul_trunc(t * u / v)];
            if swap {
                pair.reverse();
            }
            self.points.extend(pair);
        }
    }
}
fn smooth(poly: &mut Polygon, length: f64) {
    poly.points.dedup_by(|a, b| (*a - *b).norm_squared() < 1e8);
    let mut ring = Ring { pending: poly.points.len(), points: std::mem::take(&mut poly.points).into(), head: 0 };
    while ring.pending > 0 && ring.points.len() > 2 {
        let p = ring.points[0];
        let a = *ring.points.back().unwrap() - p;
        let b = ring.points[1] - p;
        let dot = a.dot(b);
        if a.cross(b) <= 0. || (dot <= 0. && dot * dot * 2. >= a.norm_squared() * b.norm_squared()) {
            ring.keep();
            continue;
        }
        ring.front();
        let distance = (b - a).norm_squared();
        if distance < length * length {
            if ring.narrow(p, length) {
                // clip_narrow_corner finishes the polygon. A surviving triangle
                // bypasses the final height check in smooth_outward.
                if ring.points.len() == 3 {
                    ring.points.rotate_left(ring.head);
                    poly.points = ring.points.into();
                }
                return;
            }
        } else if distance > (length + 100.).powi(2) {
            ring.cut(p, a, b, length);
        }
    }
    if ring.points.len() < 3 {
        return;
    }
    ring.points.rotate_left(ring.head);
    if ring.points.len() == 3 {
        let mut a = ring.points[2] - ring.points[0];
        let mut b = ring.points[1] - ring.points[0];
        if a.cross(b) > 0. {
            let c = b - a;
            let (u, v, w) = (a.norm_squared(), b.norm_squared(), c.norm_squared());
            if v > u && v > w {
                std::mem::swap(&mut a, &mut b);
            } else if w > u && w > v {
                a = c;
            }
            if b.norm_squared() - a.dot(b).powi(2) / a.norm_squared() < length * length {
                return;
            }
        }
    }
    poly.points = ring.points.into();
}

pub fn smooth_outward(mut polygons: Vec<Polygon>, length: i64) -> Vec<Polygon> {
    for poly in &mut polygons {
        smooth(poly, length as f64);
    }
    polygons.retain(|p| !p.points.is_empty());
    polygons
}

#[test]
fn narrow_corner_keeps_the_last_triangle() {
    // The small hole in the third organic layer of s72_4.
    let mut hole = Polygon::new(vec![
        Point::new(9403712, 218393),
        Point::new(9346378, 238454),
        Point::new(9362761, 285274),
        Point::new(9391258, 538199),
        Point::new(9420601, 798620),
        Point::new(9362760, 1311969),
        Point::new(9341807, 1371847),
        Point::new(9428778, 1228037),
        Point::new(9535651, 1087447),
        Point::new(9767251, 850590),
        Point::new(9920205, 720670),
        Point::new(9995119, 672978),
        Point::new(9805243, 488949),
        Point::new(9690258, 378164),
        Point::new(9678564, 362781),
        Point::new(9532486, 137478),
    ]);
    smooth(&mut hole, 419999.);
    assert_eq!(hole.points, [Point::new(9420601, 798620), Point::new(9362760, 1311969), Point::new(9631182, 439938)]);
}
