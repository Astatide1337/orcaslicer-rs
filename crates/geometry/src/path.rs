//! MultiPoint.cpp, Polygon.cpp, Polyline.cpp and ExPolygon.cpp.
use crate::{Coord, Line, Line3, Point, Point3, Scale};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Polygon {
    pub points: Vec<Point>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Polyline {
    pub points: Vec<Point>,
    pub fitting_result: Vec<PathFittingData>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PathFittingData {
    pub start: usize,
    pub end: usize,
    pub arc: Option<ArcMove>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ArcMove {
    pub center: Point,
    pub radius: f64,
    pub clockwise: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Polyline3 {
    pub points: Vec<Point3>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThickPolyline {
    pub path: Polyline,
    pub width: Vec<f64>,
    pub endpoints: [bool; 2],
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExPolygon {
    pub contour: Polygon,
    pub holes: Vec<Polygon>,
}

fn segments(points: &[Point]) -> impl Iterator<Item = Line> + '_ {
    points.windows(2).map(|p| Line::new(p[0], p[1]))
}
fn closing(points: &[Point]) -> Option<Line> {
    Some(Line::new(*points.last()?, *points.first()?))
}
fn rotate_about(p: Point, center: Point, c: f64, s: f64) -> Point {
    let v = p - center;
    Point::rounded(
        center.x as f64 + c * v.x as f64 - s * v.y as f64,
        center.y as f64 + c * v.y as f64 + s * v.x as f64,
    )
}

pub trait MultiPoint {
    const CLOSED: bool;
    fn points(&self) -> &[Point];
    fn points_mut(&mut self) -> &mut Vec<Point>;
    fn is_valid(&self) -> bool {
        self.points().len() >= if Self::CLOSED { 3 } else { 2 }
    }
    fn lines(&self) -> impl Iterator<Item = Line> + '_ {
        let p = if self.is_valid() { self.points() } else { &[] };
        segments(p).chain(closing(p).filter(|_| Self::CLOSED))
    }
    fn length(&self) -> f64 {
        let p = self.points();
        let start = if Self::CLOSED {
            closing(p).map_or(0., Line::length)
        } else {
            0.
        };
        segments(p).fold(start, |s, l| s + l.length())
    }
    fn scale(&mut self, x: f64, y: f64) {
        for p in self.points_mut() {
            p.x = (p.x as f64 * x) as Coord;
            p.y = (p.y as f64 * y) as Coord;
        }
    }
    fn translate(&mut self, v: Point) {
        for p in self.points_mut() {
            *p += v
        }
    }
    fn symmetric_y(&mut self, axis: Coord) {
        for p in self.points_mut() {
            p.x = 2 * axis - p.x
        }
    }
    fn rotate(&mut self, angle: f64, center: Point) {
        let (s, c) = angle.sin_cos();
        for p in self.points_mut() {
            *p = rotate_about(*p, center, c, s)
        }
    }
    fn find_point(&self, q: Point, epsilon: f64) -> Option<usize> {
        if epsilon == 0. {
            return self.points().iter().position(|&p| p == q);
        }
        let mut best = None;
        let mut d = epsilon * epsilon;
        for (i, &p) in self.points().iter().enumerate() {
            let x = (p - q).norm_squared();
            if x < d {
                best = Some(i);
                d = x
            }
        }
        best
    }
    fn remove_duplicate_points(&mut self) -> bool {
        let n = self.points().len();
        self.points_mut().dedup();
        self.points().len() != n
    }
    fn projection(&self, q: Point) -> Option<Point> {
        let mut best = *self.points().first()?;
        let mut dist = best.distance_to(q);
        for l in self.lines() {
            let p = q.projection_onto(l);
            let d = p.distance_to(q);
            if d < dist {
                best = p;
                dist = d
            }
        }
        Some(best)
    }
    fn has_boundary_point(&self, q: Point, scale: Scale) -> bool {
        self.projection(q)
            .is_some_and(|p| p.distance_to(q) < scale.scaled_epsilon())
    }
    fn intersection(&self, l: Line) -> Option<Point> {
        let p = self.points();
        if Self::CLOSED
            && let Some(hit) = closing(p)?.reversed().intersection(l)
        {
            return Some(hit);
        }
        segments(p).find_map(|e| e.intersection(l))
    }
    fn intersections(&self, l: Line) -> impl Iterator<Item = Point> + '_ {
        let p = self.points();
        closing(p)
            .filter(|_| Self::CLOSED)
            .into_iter()
            .chain(segments(p))
            .filter_map(move |e| e.intersection(l))
    }
    fn first_intersection(&self, l: Line) -> Option<Point> {
        let distance = |p: Point| {
            if Self::CLOSED {
                (p - l.a).norm_squared()
            } else {
                p.distance_to(l.a)
            }
        };
        self.intersections(l)
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
    }
}
impl MultiPoint for Polygon {
    const CLOSED: bool = true;
    fn points(&self) -> &[Point] {
        &self.points
    }
    fn points_mut(&mut self) -> &mut Vec<Point> {
        &mut self.points
    }
}
impl MultiPoint for Polyline {
    const CLOSED: bool = false;
    fn points(&self) -> &[Point] {
        &self.points
    }
    fn points_mut(&mut self) -> &mut Vec<Point> {
        &mut self.points
    }
}

pub fn douglas_peucker(points: &[Point], tolerance: f64) -> Vec<Point> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let mut out = vec![points[0]];
    let mut stack = vec![points.len() - 1];
    let mut start = 0;
    while let Some(&end) = stack.last() {
        let line = Line::new(points[start], points[end]);
        let mut max = 0.;
        let mut far = start;
        for (i, &p) in points.iter().enumerate().take(end).skip(start + 1) {
            let d = line.distance_to_squared(p);
            if d > max {
                far = i;
                max = d
            }
        }
        if max > tolerance * tolerance {
            stack.push(far)
        } else {
            out.push(points[end]);
            start = end;
            stack.pop();
        }
    }
    out
}

impl Polygon {
    pub fn new(points: Vec<Point>) -> Self {
        Self { points }
    }
    fn edges(&self) -> impl Iterator<Item = Line> + '_ {
        closing(&self.points)
            .into_iter()
            .chain(segments(&self.points))
    }
    pub fn area(&self) -> f64 {
        if !self.is_valid() {
            return 0.;
        }
        0.5 * self.edges().fold(0., |s, l| s + l.a.cross(l.b))
    }
    pub fn is_counter_clockwise(&self) -> bool {
        self.area() >= 0.
    }
    pub fn set_counter_clockwise(&mut self, ccw: bool) -> bool {
        let change = self.is_counter_clockwise() != ccw;
        if change {
            self.points.reverse()
        }
        change
    }
    pub fn centroid(&self) -> Option<Point> {
        let (mut sum, mut x, mut y) = (0., 0., 0.);
        for Line { a, b } in self.edges() {
            let d = a.cross(b);
            sum += d;
            x += (a.x as f64 + b.x as f64) * d;
            y += (a.y as f64 + b.y as f64) * d
        }
        (sum != 0.).then(|| Point::rounded(x / (3. * sum), y / (3. * sum)))
    }
    pub fn split_at_index(&self, i: usize) -> Option<Polyline> {
        self.points.get(i)?;
        Some(Polyline::new(
            [&self.points[i..], &self.points[..=i]].concat(),
        ))
    }
    pub fn split_at_vertex(&self, p: Point) -> Option<Polyline> {
        self.split_at_index(self.find_point(p, 0.)?)
    }
    pub fn douglas_peucker(&mut self, tolerance: f64) {
        if let Some(&first) = self.points.first() {
            self.points.push(first);
            self.points = douglas_peucker(&self.points, tolerance);
            self.points.pop();
        }
    }
    pub fn triangulate_convex(&self) -> Vec<Self> {
        self.points
            .windows(2)
            .skip(1)
            .map(|p| Self::new(vec![self.points[0], p[0], p[1]]))
            .filter(|t| t.area() > 0.)
            .collect()
    }
    pub fn contains(&self, p: Point, border: bool) -> bool {
        let mut inside = false;
        for Line { a, b } in self.lines() {
            if b.y == p.y && (b.x == p.x || (a.y == p.y && ((b.x > p.x) == (a.x < p.x)))) {
                return border;
            }
            if (a.y < p.y) != (b.y < p.y) {
                if a.x >= p.x && b.x > p.x {
                    inside = !inside
                } else if a.x >= p.x || b.x > p.x {
                    // Polygon.cpp uses signed 64-bit products. Keep x86 wrapping explicit.
                    let u = a - p;
                    let v = b - p;
                    let d = u.x.wrapping_mul(v.y).wrapping_sub(v.x.wrapping_mul(u.y));
                    if d == 0 {
                        return border;
                    }
                    if (d > 0) == (b.y > a.y) {
                        inside = !inside
                    }
                }
            }
        }
        inside
    }
    pub fn point_projection(&self, q: Point) -> Point {
        let mut best = q;
        let mut dist = f64::MAX;
        let mut consider = |p: Point| {
            let d = q.distance_to(p);
            if d < dist {
                dist = d;
                best = p
            }
        };
        for Line { a, b } in segments(&self.points).chain(closing(&self.points)) {
            consider(a);
            consider(b);
            let v = b - a;
            let div = v.norm_squared();
            if div > 0. {
                let t = v.dot(q - a) / div;
                if t > 0. && t < 1. {
                    consider(Point::new(
                        (a.x as f64 + t * v.x as f64 + 0.5).floor() as Coord,
                        (a.y as f64 + t * v.y as f64 + 0.5).floor() as Coord,
                    ))
                }
            }
        }
        best
    }
    pub fn on_boundary(&self, q: Point, eps: f64) -> bool {
        (self.point_projection(q) - q).norm_squared() < eps * eps
    }
    pub fn parameter_by_length(&self) -> Vec<f32> {
        let mut lengths = vec![0.];
        for l in segments(&self.points).chain(closing(&self.points)) {
            let v = l.vector();
            let (x, y) = (v.x as f32, v.y as f32);
            lengths.push(lengths.last().unwrap() + (x * x + y * y).sqrt())
        }
        lengths
    }
}
impl Polyline {
    pub fn new(points: Vec<Point>) -> Self {
        Self {
            points,
            fitting_result: vec![],
        }
    }
    pub fn leftmost_point(&self) -> Option<Point> {
        self.points.iter().min_by_key(|p| p.x).copied()
    }
    pub fn simplify(&mut self, tolerance: f64) {
        self.points = douglas_peucker(&self.points, tolerance);
        self.fitting_result.clear()
    }
    pub fn reverse(&mut self) {
        self.points.reverse();
        let n = self.points.len();
        for f in &mut self.fitting_result {
            (f.start, f.end) = (n - 1 - f.end, n - 1 - f.start);
            if let Some(a) = &mut f.arc {
                a.clockwise = !a.clockwise
            }
        }
        self.fitting_result.reverse()
    }
    /// Arc clipping needs ArcFitter. Invalidate fits after changing the vertices.
    pub fn clip_end(&mut self, mut distance: f64) {
        if distance > 0. {
            self.fitting_result.clear()
        }
        while distance > 0. {
            let Some(p) = self.points.pop() else { return };
            let Some(q) = self.points.last() else { return };
            let (x, y) = (q.x as f64 - p.x as f64, q.y as f64 - p.y as f64);
            let l = x * x + y * y;
            if l > distance * distance {
                let t = distance / l.sqrt();
                self.points.push(Point::new(
                    (p.x as f64 + x * t) as Coord,
                    (p.y as f64 + y * t) as Coord,
                ));
                break;
            }
            distance -= l.sqrt()
        }
    }
    pub fn clip_start(&mut self, distance: f64) {
        self.reverse();
        self.clip_end(distance);
        if self.points.len() >= 2 {
            self.reverse()
        }
    }
    pub fn extend_end(&mut self, distance: f64) {
        if let Some(mut l) = segments(&self.points).last() {
            l.extend(distance);
            self.points.push(l.b);
            self.fitting_result.clear()
        }
    }
    pub fn extend_start(&mut self, distance: f64) {
        self.reverse();
        self.extend_end(distance);
        self.reverse()
    }
}
impl Polyline3 {
    pub fn lines(&self) -> impl Iterator<Item = Line3> + '_ {
        self.points.windows(2).map(|p| Line3::new(p[0], p[1]))
    }
    pub fn length(&self) -> f64 {
        self.lines().fold(0., |s, l| s + l.length())
    }
    pub fn to_polyline(&self) -> Polyline {
        Polyline::new(self.points.iter().map(|p| p.xy()).collect())
    }
    pub fn rotate(&mut self, angle: f64, center: Point3) {
        let (s, c) = angle.sin_cos();
        for p in &mut self.points {
            *p = rotate_about(p.xy(), center.xy(), c, s).with_z(p.z)
        }
    }
}
impl ThickPolyline {
    pub fn thicklines(&self) -> impl Iterator<Item = (Line, [f64; 2])> + '_ {
        self.path
            .lines()
            .zip(self.width.chunks_exact(2).map(|w| [w[0], w[1]]))
    }
    pub fn reverse(&mut self) {
        self.path.reverse();
        self.width.reverse();
        self.endpoints.reverse()
    }
    pub fn start_at_index(&mut self, i: usize) {
        let p = &mut self.path.points;
        let n = p.len().saturating_sub(1);
        if i > 0
            && i < n
            && p.first() == p.last()
            && self.width.len() == 2 * n
            && self.width.first() == self.width.last()
        {
            p[..n].rotate_left(i);
            p[n] = p[0];
            self.width.rotate_left(2 * i)
        }
    }
}
impl ExPolygon {
    pub fn contours(&self) -> impl Iterator<Item = &Polygon> {
        std::iter::once(&self.contour).chain(&self.holes)
    }
    pub fn contours_mut(&mut self) -> impl Iterator<Item = &mut Polygon> {
        std::iter::once(&mut self.contour).chain(&mut self.holes)
    }
    pub fn area(&self) -> f64 {
        self.holes
            .iter()
            .fold(self.contour.area(), |s, h| s - -h.area())
    }
    pub fn is_valid(&self) -> bool {
        self.contour.is_valid()
            && self.contour.is_counter_clockwise()
            && self
                .holes
                .iter()
                .all(|h| h.is_valid() && !h.is_counter_clockwise())
    }
    pub fn contains(&self, q: Point, border: bool) -> bool {
        self.contour.contains(q, border) && !self.holes.iter().any(|h| h.contains(q, !border))
    }
    pub fn point_projection(&self, q: Point) -> Point {
        self.contours()
            .map(|p| p.point_projection(q))
            .min_by(|&a, &b| (a - q).norm_squared().total_cmp(&(b - q).norm_squared()))
            .unwrap()
    }
    pub fn on_boundary(&self, q: Point, eps: f64) -> bool {
        self.contours().any(|p| p.on_boundary(q, eps))
    }
    pub fn lines(&self) -> impl Iterator<Item = Line> + '_ {
        self.contours().flat_map(MultiPoint::lines)
    }
    pub fn douglas_peucker(&mut self, tolerance: f64) {
        for p in self.contours_mut() {
            p.douglas_peucker(tolerance)
        }
    }
    pub fn scale(&mut self, x: f64, y: f64) {
        for p in self.contours_mut() {
            p.scale(x, y)
        }
    }
    pub fn translate(&mut self, v: Point) {
        for p in self.contours_mut() {
            p.translate(v)
        }
    }
    pub fn rotate(&mut self, angle: f64, center: Point) {
        for p in self.contours_mut() {
            p.rotate(angle, center)
        }
    }
    pub fn symmetric_y(&mut self, axis: Coord) {
        for p in self.contours_mut() {
            p.symmetric_y(axis)
        }
    }
}
