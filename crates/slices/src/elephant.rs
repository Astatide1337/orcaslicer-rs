//! ElephantFootCompensation.cpp. Preserve thin walls by limiting the local inset.
use orca_geometry::{BoundingBox, Coord, EdgeGrid, ExPolygon, Point, Scale, variable_offset_ex};
use orca_toolpath::Flow;
use std::f64::consts::PI;

pub trait ContourWidth {
    fn min_width(self) -> f64;
}
impl ContourWidth for f64 {
    fn min_width(self) -> f64 {
        self
    }
}
impl ContourWidth for &Flow {
    fn min_width(self) -> f64 {
        (self.width + self.spacing).into()
    }
}

pub fn elephant_foot_compensation_all(
    input: &[ExPolygon],
    width: impl ContourWidth,
    amount: f64,
    scale: Scale,
) -> Vec<ExPolygon> {
    let width = width.min_width();
    input.iter().map(|p| elephant_foot_compensation(p, width, amount, scale)).collect()
}

pub fn elephant_foot_compensation(input: &ExPolygon, width: impl ContourWidth, amount: f64, scale: Scale) -> ExPolygon {
    let width = scale.scale(width.min_width());
    let amount = scale.scale(amount);
    let limit = width + 2. * amount;
    let radius = limit + 0.5 * width;
    let epsilon = scale.scaled_epsilon();
    let size = BoundingBox::from_points(&input.contour.points, false).size();
    if (size.x.min(size.y) as f64) < limit + epsilon || input.area() < limit * limit * 5. {
        return input.clone();
    }
    let Some(mut poly) = input.simplify(epsilon).into_iter().next() else { return input.clone() };
    let mut bounds = BoundingBox::from_points(&poly.contour.points, false);
    bounds.offset(epsilon);
    let paths: Vec<_> = std::iter::once(&poly.contour).chain(&poly.holes).map(|p| p.points.clone()).collect();
    let Ok(grid) = EdgeGrid::with_bounds(&paths, (0.7 * radius) as Coord, false, bounds) else { return input.clone() };
    let step = scale.scale(0.5);
    let mut deltas = Vec::with_capacity(paths.len());
    for (idx, ring) in std::iter::once(&mut poly.contour).chain(&mut poly.holes).enumerate() {
        let samples = Samples::new(&ring.points, step);
        let mut offsets: Vec<_> = (0..samples.points.len())
            .map(|i| {
                let d = samples.distance(i, idx, &paths, &grid, 0.5 * amount * PI, radius) as f32;
                if (d as f64) < width {
                    0.
                } else if d as f64 > limit {
                    -(amount as f32)
                } else {
                    -(d - width as f32) / 2.
                }
            })
            .collect();
        smooth(&samples.points, (0.8 * step) as f32, &mut offsets);
        ring.points = samples.points;
        deltas.push(offsets);
    }
    let mut out = variable_offset_ex(&poly, &deltas, 2.);
    if out.len() == 1 { out.pop().unwrap() } else { input.clone() }
}

// Arc length zero is at the last vertex, before the closing edge.
struct Samples {
    points: Vec<Point>,
    arc: Vec<f64>,
    starts: Vec<f64>,
}
impl Samples {
    fn new(path: &[Point], step: f64) -> Self {
        let mut points = Vec::new();
        let mut arc = Vec::new();
        let mut starts = Vec::with_capacity(path.len());
        let mut length = 0.;
        let mut a = path[path.len() - 1];
        for &b in path {
            let v = b - a;
            let l = v.norm_squared().sqrt();
            let n = (l / step).ceil().max(1.) as usize;
            let dl = l / n as f64;
            for i in 1..n {
                let t = i as f64 / n as f64;
                points.push(Point::new((a.x as f64 + v.x as f64 * t) as Coord, (a.y as f64 + v.y as f64 * t) as Coord));
                length += dl;
                arc.push(length);
            }
            points.push(b);
            length += dl;
            arc.push(length);
            starts.push(length);
            a = b;
        }
        *starts.last_mut().unwrap() = 0.;
        Self { points, arc, starts }
    }

    fn distance(&self, i: usize, idx: usize, paths: &[Vec<Point>], grid: &EdgeGrid, reject: f64, radius: f64) -> f64 {
        let p = self.points[i];
        let n = self.points.len();
        let inside = (self.points[(i + 1) % n] - self.points[(i + n - 1) % n]).rotate_90_degree_ccw();
        let r = Point::new(radius as Coord, radius as Coord);
        let mut best = radius;
        grid.visit_box(BoundingBox::new(p - r, p + r), |row, col| {
            for &(k, j) in grid.cell(row, col).unwrap() {
                let path = &paths[k];
                let next = (j + 1) % path.len();
                let a = path[j];
                let v = path[next] - a;
                let l2 = v.norm_squared();
                let t = if l2 == 0. { 0. } else { ((p - a).dot(v) / l2).clamp(0., 1.) };
                let x = a.x as f64 + t * v.x as f64 - p.x as f64;
                let y = a.y as f64 + t * v.y as f64 - p.y as f64;
                let dist = (x * x + y * y).sqrt();
                if dist >= best || inside.x as f64 * x + inside.y as f64 * y <= 0. {
                    continue;
                }
                if k == idx {
                    let u = self.arc[i];
                    let w = self.starts[j] + t * l2.sqrt();
                    let (lo, hi) = (u.min(w), u.max(w));
                    let along = (hi - lo).min(lo + self.arc.last().unwrap() - hi);
                    if along < reject || along <= 0.6 * PI * dist {
                        continue;
                    }
                    let faces = if t == 0. {
                        inside_corner(path, j, p)
                    } else if t == 1. {
                        inside_corner(path, next, p)
                    } else {
                        v.cross(p - a) > 0.
                    };
                    if !faces {
                        continue;
                    }
                }
                best = dist;
            }
            true
        });
        best
    }
}

fn inside_corner(path: &[Point], i: usize, p: Point) -> bool {
    let n = path.len();
    let prev = path[(i + n - 1) % n];
    let a = path[i] - prev;
    let b = path[(i + 1) % n] - path[i];
    let left = a.cross(p - prev) > 0.;
    let right = b.cross(p - path[i]) > 0.;
    if a.cross(b) > 0. { left && right } else { left || right }
}

fn smooth(path: &[Point], band: f32, values: &mut Vec<f32>) {
    let n = path.len();
    let mut out = values.clone();
    let squared = |i: usize, j: usize| {
        let x = path[i].x as f32 - path[j].x as f32;
        let y = path[i].y as f32 - path[j].y as f32;
        x * x + y * y
    };
    for _ in 0..3 {
        for i in 0..n {
            let sample = |stride: usize| {
                let mut j = (i + stride) % n;
                let l2 = squared(i, j);
                if l2 >= band * band {
                    return values[j];
                }
                let mut l = l2.sqrt();
                loop {
                    let k = (j + stride) % n;
                    if k == i {
                        return values[j];
                    }
                    let step = squared(k, j).sqrt();
                    if l + step > band {
                        let t = (band - l) / step;
                        return (1. - t) * values[j] + t * values[k];
                    }
                    l += step;
                    j = k;
                }
            };
            out[i] = values[i].max(values[i] * 0.7 + 0.15 * (sample(n - 1) + sample(1)));
        }
        std::mem::swap(values, &mut out);
    }
}

/// AvoidCrossingPerimeters.cpp uses the same opposing-wall test on pre-sampled vertices.
/// Its arc lengths start at vertex zero and accumulate in single precision.
pub fn contour_distances(paths: &[Vec<Point>], idx: usize, grid: &EdgeGrid, amount: f64, radius: f64) -> Vec<f32> {
    let points = paths[idx].clone();
    let n = points.len();
    let mut length = 0f32;
    let mut arc = Vec::with_capacity(n + 1);
    arc.push(0.);
    for i in 0..n {
        length += points[i].distance_to(points[(i + 1) % n]) as f32;
        arc.push(f64::from(length));
    }
    let mut starts = arc[..n].to_vec();
    starts[n - 1] = 0.;
    let samples = Samples { points, arc, starts };
    (0..n).map(|i| samples.distance(i, idx, paths, grid, 0.5 * amount * PI, radius) as f32).collect()
}
