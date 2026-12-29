//! TextureBakePipeline.cpp, face-parent preserving mode.
use super::*;
use crate::texture::{cross, sq, sub as diff};
type V = [f32; 3];
fn face(p: &[V]) -> V {
    cross(diff(p[1], p[0]), diff(p[2], p[0]))
}
fn update(p: &[V], ns: &mut [V]) {
    let n = face(p);
    let l = sq(n).sqrt();
    ns.fill(if l > 0. { n.map(|x| x / l) } else { [0., 0., 1.] })
}
impl Subdivision {
    pub(crate) fn bottom(&mut self, z: f32) {
        let mut map = HashMap::new();
        let mut incidence: Vec<Vec<usize>> = vec![];
        for (i, (p, n)) in self.positions.chunks_exact_mut(3).zip(self.normals.chunks_exact_mut(3)).enumerate() {
            if p.iter().any(|q| q[2] < z) {
                for q in &mut *p {
                    q[2] = q[2].max(z)
                }
                update(p, n)
            }
            for (k, q) in p.iter().enumerate() {
                if q[2] == z || (q[2] as f64 - z as f64).abs() > 0.1 {
                    continue;
                }
                let id = *map.entry(q.map(|x| (x as f64 * 1e6 + 0.5).floor() as i64)).or_insert_with(|| {
                    incidence.push(vec![]);
                    incidence.len() - 1
                });
                incidence[id].push(3 * i + k);
            }
        }
        let cos = 75f64.to_radians().cos();
        for group in incidence {
            if !group.iter().all(|&i| {
                let j = i - i % 3;
                let mut p = [self.positions[j], self.positions[j + 1], self.positions[j + 2]];
                let a = face(&p).map(f64::from);
                p[i % 3][2] = z;
                let b = face(&p).map(f64::from);
                let d = dot(a, b);
                dot(b, b) >= 1e-20 && (dot(a, a) < 1e-20 || (d >= 0. && d * d >= cos * cos * dot(a, a) * dot(b, b)))
            }) {
                continue;
            }
            for i in group {
                self.positions[i][2] = z;
                let j = i - i % 3;
                update(&self.positions[j..j + 3], &mut self.normals[j..j + 3])
            }
        }
    }
}
pub fn pipeline(
    mesh: &Mesh,
    excluded: &[bool],
    length: f64,
    cap: usize,
    settings: Displace,
    sample: impl FnMut(V, V, V) -> f32,
    mut running: impl FnMut() -> bool,
) -> Result<Subdivision, &'static str> {
    let mut s = refine(mesh, excluded, length, cap, &mut running)?;
    s.displace(settings, sample);
    if !running() {
        return Err("Bake cancelled");
    }
    s.bottom(settings.min_z);
    Ok(s)
}

pub(crate) fn refine(
    mesh: &Mesh,
    excluded: &[bool],
    length: f64,
    cap: usize,
    mut running: impl FnMut() -> bool,
) -> Result<Subdivision, &'static str> {
    let mut s = subdivide(mesh, length, excluded, false, cap, |_| running())?;
    if !running() {
        return Err("Bake cancelled");
    }
    if s.regularize(length, true) > 0 {
        let mask: Vec<_> = s.excluded.chunks_exact(3).map(|v| v[0] > 0.99).collect();
        let m = s.welded()?;
        if m.indices().len() != s.parent.len() {
            return Err("Degenerate face after regularization");
        }
        let mut next = subdivide(&m, length * 1.1, &mask, false, cap, |_| running())?;
        for id in &mut next.parent {
            *id = s.parent[*id]
        }
        next.capped |= s.capped;
        s = next;
    }
    if !running() {
        return Err("Bake cancelled");
    }
    Ok(s)
}
