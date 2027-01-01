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
    pub(super) fn perform(self, m: &mut Delaun, origin: &mut Vec<usize>) -> Option<()> {
        let mut visited = std::collections::HashSet::new();
        let mut xyz: Vec<_> = origin.iter().map(|&i| (self.eval)(self.nodes[i])).collect();
        let min_size = (self.deflection.chord * 0.1).max(1e-7).powi(2);
        let limit = self.deflection.chord.powi(2);
        for _ in 0..11 {
            let mut candidates = vec![];
            for (id, f) in m.faces() {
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
                let frontier = m.on_frontier(id);
                for i in 0..3 {
                    let j = (i + 1) % 3;
                    if frontier[i] || !visited.insert([f[i].min(f[j]), f[i].max(f[j])]) {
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
            let mut added = vec![];
            for p in candidates {
                let v = (self.eval)(p);
                let scaled = self.scale(p);
                if m.select(scaled).iter().any(|&id| {
                    m.nodes(id).iter().any(|&i| {
                        let d = minus(v, xyz[i]);
                        dot(d, d) < min_size
                    })
                }) {
                    continue;
                }
                if self.nodes.len() >= 16384 || !scaled.iter().all(|x| x.is_finite()) {
                    return None;
                }
                let id = m.add_node(scaled, Kind::Free);
                if id == origin.len() {
                    origin.push(self.nodes.len());
                    self.nodes.push(p);
                    xyz.push(v);
                }
                added.push(id);
            }
            if added.is_empty() {
                break;
            }
            m.add_vertices(added)?;
        }
        Some(())
    }
}
