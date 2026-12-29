//! Geometry/Circle.hpp: smallest_enclosing_circle2_welzl.
use orca_geometry::{CircleF, Point, circle_center};
type P = [f64; 2];
fn squared(a: P, b: P) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}
fn diameter(p: P, q: P, eps: f64) -> (P, f64) {
    let c = [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5];
    (c, (squared(p, c).sqrt() + eps).powi(2))
}
/// The smallest circle around all points.
pub fn enclosing(points: &[Point], eps: f64) -> Option<CircleF> {
    let pts = points.iter().map(|p| [p.x as f64, p.y as f64]).collect::<Vec<_>>();
    let &a = pts.first()?;
    let Some(&b) = pts.get(1) else { return Some(CircleF { center: a, radius: eps }) };
    let (mut center, mut r2) = diameter(a, b, eps);
    for (i, &p) in pts.iter().enumerate().skip(2) {
        if squared(p, center) < r2 {
            continue;
        }
        (center, r2) = diameter(a, p, eps);
        for (j, &q) in pts[..i].iter().enumerate().skip(1) {
            if squared(q, center) < r2 {
                continue;
            }
            (center, r2) = diameter(p, q, eps);
            for &r in &pts[..j] {
                if squared(r, center) >= r2 {
                    center = circle_center(p, q, r, eps);
                    r2 = (squared(p, center).sqrt() + eps).powi(2);
                }
            }
        }
    }
    Some(CircleF { center, radius: r2.sqrt() })
}
