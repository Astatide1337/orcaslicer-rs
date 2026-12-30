//! BRepGProp_Gauss::Compute for axis-aligned planar extrusions.
//! U and V integration have order eight. Only the weights survive for a
//! constant face normal and edges parallel to the parameter axes.
use super::Body;
use glam::DVec2;

pub(super) fn contribution(distance: f64, u: f64, v: f64) -> f64 {
    const W: [f64; 4] = [0.10122853629037626, 0.22238103445337448, 0.31370664587788727, 0.362683783378362];
    let mut edge = 0.;
    for i in 0..8 {
        let mut local = 0.;
        for j in 0..8 {
            local += distance * (W[i % 4] * W[j % 4]) / 3.;
        }
        edge += local * (u * 0.5);
    }
    edge * (v * 0.5)
}

// In roughBaryCenter each occurrence of a vertex counts. End vertices
// occur six times, vertices on the fused wall seam eight times.
pub(super) fn pad(body: &Body, lengths: &[usize], clockwise: bool, a: f64, b: f64) -> Option<f64> {
    let n = lengths.iter().sum::<usize>();
    let ring: Vec<_> = body.vertices.get(..n)?.iter().map(|p| DVec2::new(p[0], p[1])).collect();
    let split = a != 0. && b != 0.;
    let caps = n - 2 + 2 * (lengths.len() - 1);
    let walls = if split { 2 * n } else { n };
    if body.triangles.len() != 2 * (caps + walls) {
        return None;
    }
    let center = ring.iter().copied().sum::<DVec2>() / n as f64;
    let z = (a + b) * 6. / if split { 20. } else { 12. };
    // BRepLib_FindSurface reverses the U axis for clockwise wires.
    let u = if clockwise { -1. } else { 1. };
    let min_x = ring.iter().map(|p| u * p.x).reduce(f64::min)?;
    let mut wall_mass = Vec::with_capacity(n);
    let mut cap_mass = [0.; 2];
    let mut cap_count = 0;
    let mut wall_count = 0;
    let mut next = Vec::with_capacity(n);
    for &length in lengths {
        let start = next.len();
        next.extend((0..length).map(|i| start + (i + 1) % length));
    }
    for (i, &p) in ring.iter().enumerate() {
        let q = ring[next[i]];
        let d = q - p;
        if d.x != 0. && d.y != 0. {
            return None;
        }
        let width = d.length();
        let distance = if d.y == 0. { (center.y - p.y) * d.x.signum() } else { (p.x - center.x) * d.y.signum() };
        wall_mass.push((distance, width));
        if d.y != 0. {
            for (k, h) in [a.min(b), a.max(b)].into_iter().enumerate() {
                cap_mass[k] += contribution((h - z).abs(), u * p.x - min_x, u * d.y);
            }
        }
    }
    // The mesh builder emits two triangles per wall and triangulates the caps,
    // in the same face order used by TopExp_Explorer.
    let mut faces = body.triangles.as_slice();
    let mut total = 0.;
    while let Some(t) = faces.first() {
        let [p, q, r] = t.map(|i| body.vertices[i as usize]);
        if p[2] == q[2] && p[2] == r[2] {
            total += cap_mass[usize::from(p[2] == a.max(b))];
            faces = faces.get(caps..)?;
            cap_count += 1;
        } else {
            let i = t[0] as usize % n;
            let j = t.iter().map(|&x| x as usize % n).find(|&j| j != i)?;
            let (dist, width) = wall_mass[if next[i] == j { i } else { j }];
            let height = p[2].max(q[2]).max(r[2]) - p[2].min(q[2]).min(r[2]);
            total += contribution(dist, width, height);
            faces = faces.get(2..)?;
            wall_count += 1;
        }
    }
    (cap_count == 2 && wall_count == walls && total.is_finite()).then_some(total.abs())
}
