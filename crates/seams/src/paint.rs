//! Candidate marking from GCode/PreciseSeam.cpp and GCode/SeamPlacer.cpp.
use crate::{Candidate, Paint};
use orca_geometry::{AabbTreeTriangles, Point, Polygon, Scale, Vec3f};

pub fn mark_nearby(
    points: &mut [Candidate],
    width: f32,
    enforcers: &AabbTreeTriangles<'_>,
    blockers: &AabbTreeTriangles<'_>,
) {
    let limit = f64::from(width * width);
    for p in points {
        let pos = p.position.map(f64::from);
        p.paint = if blockers.any_in_radius_squared(pos, limit) {
            Paint::Blocked
        } else if enforcers.any_in_radius_squared(pos, limit) {
            Paint::Enforced
        } else {
            Paint::Neutral
        };
    }
}

/// Insert in descending edge order. A cut on the closing edge stays at the end.
pub fn insert(polygon: &mut Polygon, edge: usize, point: Point) -> usize {
    let pts = &mut polygon.points;
    for i in [edge, (edge + 1) % pts.len()] {
        if (point - pts[i]).norm_squared() < 1_000_000. {
            return i;
        }
    }
    pts.insert(edge + 1, point);
    edge + 1
}
fn xy(p: Point, s: Scale) -> [f32; 2] {
    [s.unscaled(p.x) as f32, s.unscaled(p.y) as f32]
}

pub struct Segment {
    pub paint: Paint,
    /// None covers the whole perimeter.
    pub ends: Option<[Point; 2]>,
}
/// A later segment overrides an earlier one. Return missing boundary indices.
pub fn apply_weak(points: &mut [Candidate], segments: &[Segment], s: Scale) -> Vec<usize> {
    let mut missing = vec![];
    for (i, seg) in segments.iter().enumerate() {
        if let Some(ends) = seg.ends {
            let [Some(mut a), Some(b)] = ends.map(|p| points.iter().position(|q| q.position[..2] == xy(p, s))) else {
                missing.push(i);
                continue;
            };
            loop {
                points[a].paint = seg.paint;
                if a == b {
                    break;
                }
                a = (a + 1) % points.len();
            }
        } else {
            for p in &mut *points {
                p.paint = seg.paint
            }
        }
    }
    missing
}

pub fn apply_strong(points: &mut [Candidate], point: Point, s: Scale) -> Option<usize> {
    let target = xy(point, s);
    let mut result = None;
    for (i, p) in points.iter_mut().enumerate() {
        p.central = p.position[..2] == target;
        if p.central {
            result = Some(i);
            p.paint = Paint::Enforced
        } else {
            p.paint = Paint::Blocked
        }
    }
    result
}

/// Choose the longest enforced run by candidate count, including runs across the closing edge.
pub fn mark_center(points: &mut [Candidate], middles: &[(Vec3f, f64)]) {
    let n = points.len();
    let enforced = |i: usize| points[i % n].paint == Paint::Enforced;
    let mut best = 0..0;
    for i in 0..n {
        if !enforced(i) && enforced(i + 1) {
            let start = i + 1;
            let mut end = start + 1;
            while enforced(end) {
                end += 1
            }
            if end - start > best.len() {
                best = start..end
            }
        }
    }
    if best.is_empty() {
        return;
    }
    let sharp: Vec<_> =
        best.clone().map(|i| i % n).filter(|&i| points[i].angle.abs() > 55. * std::f32::consts::PI / 180.).collect();
    if !sharp.is_empty() {
        points[sharp[sharp.len() / 2]].central = true;
        return;
    }
    let mut center = (best.start + best.len() / 2) % n;
    let mut longest = -1.;
    for i in best.map(|i| i % n) {
        for &(mid, len) in middles {
            let d = points[i].position.iter().zip(mid).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt();
            if len > longest && f64::from(d) <= 1e-3 {
                center = i;
                longest = len
            }
        }
    }
    points[center].central = true;
}
