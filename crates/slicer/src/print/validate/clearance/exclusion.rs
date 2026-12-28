//! Model.cpp: clip the actual mesh to each triangular prism. A hull alone would
//! reject an exclusion area below an overhang or inside a hollow part.
use super::*;
use orca_geometry::{ExPolygon, Vec3d, triangulate_expolygons_2d};
use orca_mesh::AabbMesh;

fn sub(a: Vec3d, b: Vec3d) -> Vec3d {
    [0, 1, 2].map(|i| a[i] - b[i])
}
fn norm_sq(p: Vec3d) -> f64 {
    p[0] * p[0] + p[1] * p[1] + p[2] * p[2]
}
fn clip(input: &[Vec3d], distance: impl Fn(Vec3d) -> f64) -> Vec<Vec3d> {
    let mut out = Vec::with_capacity(input.len() + 1);
    let Some(mut prev) = input.last().copied() else { return out };
    let mut a = distance(prev);
    let mut push = |p| {
        if out.last().is_none_or(|&v| norm_sq(sub(v, p)) > 1e-16) {
            out.push(p)
        }
    };
    for &p in input {
        let b = distance(p);
        if (a >= -1e-8) != (b >= -1e-8) && (a - b).abs() > 1e-8 {
            let t = a / (a - b);
            push([0, 1, 2].map(|i| prev[i] + t * (p[i] - prev[i])))
        }
        if b >= -1e-8 {
            push(p)
        }
        a = b;
        prev = p
    }
    if out.len() > 1 && norm_sq(sub(out[0], out[out.len() - 1])) <= 1e-16 {
        out.pop();
    }
    out
}
fn has_area(points: &[Vec3d]) -> bool {
    let mut normal = [0.; 3];
    for p in points.windows(2).skip(1) {
        let a = sub(p[0], points[0]);
        let b = sub(p[1], points[0]);
        for (i, component) in normal.iter_mut().enumerate() {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            *component += a[j] * b[k] - a[k] * b[j]
        }
    }
    norm_sq(normal).sqrt() > 1e-8
}
fn side(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}
impl Instance<'_> {
    pub(super) fn intersects(&self, mut contour: Polygon, r: &BedExcludeRegion, s: Scale) -> bool {
        let (low, high) = (r.z_min, r.z_max);
        if high <= low + EPSILON || contour.points.len() < 3 {
            return false;
        }
        contour.set_counter_clockwise(true);
        let area = ExPolygon { contour, holes: vec![] };
        let mut points = triangulate_expolygons_2d(from_ref(&area), false, s);
        if points.is_empty() {
            let p = &area.contour.points;
            for pair in p[1..].windows(2) {
                points.extend([p[0], pair[0], pair[1]].map(|v| [s.unscaled(v.x), s.unscaled(v.y)]))
            }
        }
        let triangles: Vec<_> = points
            .chunks_exact(3)
            .filter_map(|p| {
                let d = side(p[0], p[1], p[2]);
                (d.abs() > EPSILON).then(|| if d < 0. { [p[0], p[2], p[1]] } else { [p[0], p[1], p[2]] })
            })
            .collect();
        let Some(t) = triangles.first() else { return false };
        let probe = [(t[0][0] + t[1][0] + t[2][0]) / 3., (t[0][1] + t[1][1] + t[2][1]) / 3., low + 0.5 * (high - low)];
        for m in self.o.model.volumes.iter().filter(|m| m.is_model_part() && !m.mesh.indices().is_empty()) {
            let transform = self.o.model.instances[self.copy.instance].transform.compose(m.transform);
            for face in m.mesh.indices() {
                let p = face.map(|i| transform.transform_point(m.mesh.vertices()[i].map(f64::from)));
                if p.iter().all(|q| q[2] < low) || p.iter().all(|q| q[2] > high) {
                    continue;
                }
                for tri in &triangles {
                    if (0..2).any(|i| {
                        tri.iter().all(|v| p.iter().all(|q| q[i] < v[i] - 1e-8))
                            || tri.iter().all(|v| p.iter().all(|q| q[i] > v[i] + 1e-8))
                    }) {
                        continue;
                    }
                    let mut poly = clip(&p, |q| q[2] - low);
                    poly = clip(&poly, |q| high - q[2]);
                    for i in 0..3 {
                        if poly.len() < 3 {
                            break;
                        }
                        poly = clip(&poly, |q| side(tri[i], tri[(i + 1) % 3], [q[0], q[1]]))
                    }
                    if has_area(&poly) {
                        return true;
                    }
                }
            }
            // A fully contained prism has no crossing triangles.
            let local = transform.inverse().transform_point(probe);
            let (lo, hi) = m.mesh.bounds();
            if (0..3).all(|i| (lo[i] as f64..=hi[i] as f64).contains(&local[i]))
                && AabbMesh::new(&m.mesh, false).query_ray_hit(local, [1., 0., 0.]).is_some_and(|h| h.is_inside())
            {
                return true;
            }
        }
        false
    }
}
