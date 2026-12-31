//! Geometry/Circle.cpp. Match libstdc++'s default mt19937 and std::sample.
use crate::EPSILON;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircleF {
    pub center: [f64; 2],
    pub radius: f64,
}
fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}
fn squared([x, y]: [f64; 2]) -> f64 {
    x * x + y * y
}

pub fn circle_center(a: [f64; 2], b: [f64; 2], c: [f64; 2], epsilon: f64) -> [f64; 2] {
    let u = sub(b, a);
    let v = sub(c, a);
    let lb = squared(u);
    let lc = squared(v);
    let d = u[0] * v[1] - u[1] * v[0];
    if d.abs() < epsilon {
        let lbc = squared(sub(c, b));
        let (p, q) = if lb > lc && lb > lbc {
            (a, b)
        } else if lc > lb && lc > lbc {
            (a, c)
        } else {
            (b, c)
        };
        return [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5];
    }
    let x = lc * u[0] - lb * v[0];
    let y = lc * u[1] - lb * v[1];
    [a[0] + (-y) / (2. * d), a[1] + x / (2. * d)]
}

pub fn circle_ransac(points: &[[f64; 2]], iterations: usize) -> Option<(CircleF, f64)> {
    if points.len() < 3 {
        return None;
    }
    let mut rng = orca_cxx::random::Mt19937::default();
    let mut best = CircleF { center: [0.; 2], radius: -1. };
    let mut min = f64::MAX;
    for _ in 0..iterations {
        let chosen = orca_cxx::random::sample(points.len(), 3, &mut rng);
        let [a, b, c] = std::array::from_fn(|i| points[chosen[i]]);
        let center = circle_center(a, b, c, EPSILON);
        let distances = points.iter().map(|&p| squared(sub(p, center)).sqrt());
        let radius = distances.clone().sum::<f64>() / points.len() as f64;
        let error = distances.fold(0.0_f64, |err, d| err.max((d - radius).abs()));
        if error < min {
            best = CircleF { center, radius };
            min = error;
        }
    }
    Some((best, min))
}
