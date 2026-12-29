//! BRepMesh_DelaunayDeflectionControlMeshAlgo, OCCT 8.0.1.
//! © OPEN CASCADE SAS, LGPL-2.1 with the OCCT exception.
use super::*;
type V = [f64; 3];
fn minus(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn normal([a, b, c]: V, [d, e, f]: V) -> V {
    let v = [b * f - c * e, c * d - a * f, a * e - b * d];
    let length = dot(v, v).sqrt();
    if length == 0. { [0.; 3] } else { v.map(|c| c / length) }
}
pub(super) struct Control<'a> {
    pub nodes: &'a mut Vec<Point>,
    pub eval: &'a dyn Fn(Point) -> V,
    pub lo: Point,
    pub delta: Point,
    pub deflection: Deflection,
}
impl Control<'_> {
    fn scale(&self, p: Point) -> Point {
        [0, 1].map(|i| (p[i] - self.lo[i]) / self.delta[i])
    }
    fn unscale(&self, p: Point) -> Point {
        [0, 1].map(|i| p[i] * self.delta[i] + self.lo[i])
    }
    fn surface_normal(&self, [u, v]: Point) -> V {
        let d = 1e-6;
        normal(
            minus((self.eval)([u + d, v]), (self.eval)([u - d, v])),
            minus((self.eval)([u, v + d]), (self.eval)([u, v - d])),
        )
    }
    pub(super) fn perform(self, m: &mut Mesh) -> Option<()> {
        let mut visited = std::collections::HashSet::new();
        let mut xyz: Vec<_> = self.nodes.iter().copied().map(self.eval).collect();
        let min_size = (self.deflection.chord * 0.1).max(1e-7).powi(2);
        let limit = self.deflection.chord.powi(2);
        for _ in 0..11 {
            let mut faces: Vec<_> = m.triangles.iter().map(|(&id, t)| (id, t.nodes)).collect();
            m.domain.order(&mut faces);
            let mut candidates = vec![];
            for (id, f) in faces {
                let uv = f.map(|i| self.unscale(m.points[i]));
                let p = f.map(|i| xyz[i]);
                let edges = [0, 1, 2].map(|i| minus(p[(i + 1) % 3], p[i]));
                if edges.iter().any(|&e| dot(e, e) < 1e-12) || cross(sub(uv[1], uv[0]), sub(uv[2], uv[1])).abs() <= 1e-9
                {
                    continue;
                }
                let n = normal(edges[0], edges[1]);
                let center = [0, 1].map(|i| (uv[0][i] + uv[1][i] + uv[2][i]) / 3.);
                if dot(n, minus((self.eval)(center), p[0])).powi(2) >= limit {
                    candidates.push(center);
                }
                for i in 0..3 {
                    let j = (i + 1) % 3;
                    if m.triangles[&id].links[i] <= m.n || !visited.insert(key(f[i], f[j])) {
                        continue;
                    }
                    let mid = [0, 1].map(|k| (uv[i][k] + uv[j][k]) / 2.);
                    let q = (self.eval)(mid);
                    let d = minus(q, p[i]);
                    let e = edges[i];
                    let perp = minus(d, e.map(|x| x * (dot(e, d) / dot(e, e))));
                    if dot(perp, perp) >= limit
                        || dot(self.surface_normal(uv[i]), self.surface_normal(uv[j]))
                            < (2. * self.deflection.angle).min(std::f64::consts::PI).cos()
                    {
                        candidates.push(mid);
                    }
                }
            }
            let start = m.points.len();
            for p in candidates {
                let v = (self.eval)(p);
                let scaled = self.scale(p);
                if m.grid.as_ref()?.select(scaled, &m.triangles).iter().any(|id| {
                    m.triangles[id].nodes.iter().any(|&i| {
                        let d = minus(v, xyz[i]);
                        dot(d, d) < min_size
                    })
                }) {
                    continue;
                }
                if self.nodes.len() >= 16384 || !scaled.iter().all(|x| x.is_finite()) {
                    return None;
                }
                self.nodes.push(p);
                xyz.push(v);
                m.points.push(scaled);
            }
            if start == m.points.len() {
                break;
            }
            for i in order(&m.points[start..]) {
                m.insert(start + i);
                if m.triangles.len() > 4 * m.points.len() + 10 {
                    return None;
                }
            }
        }
        Some(())
    }
}
