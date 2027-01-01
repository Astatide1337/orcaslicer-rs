//! GCPnts_TangentialDeflection and BRepMesh analytic range splitters.
//! Derived from OCCT 8.0.1, © OPEN CASCADE SAS, LGPL-2.1 with OCCT exception.
use super::{EPS, Point};
#[derive(Clone, Copy)]
pub struct Deflection {
    pub chord: f64,
    pub angle: f64,
}
pub const STEP: Deflection = Deflection { chord: 0.003, angle: 0.5 };
pub const SVG: Deflection = Deflection { chord: 0.005, angle: 1. };
impl Deflection {
    fn step(self, r: f64, edge: bool) -> Option<f64> {
        if ![r, self.chord, self.angle].iter().all(|x| x.is_finite() && *x > 0.) {
            return None;
        }
        let k = if edge { 0.5 } else { 1. };
        let min_len = (self.chord * 0.1).max(1e-7);
        let ratio = if r > 1e-7 { (1. - (self.chord * k).max(1e-7) / r).max(0.) } else { 0. };
        let min_angle = if r > 1e-7 && min_len > 1e-7 { (min_len / r).min(std::f64::consts::FRAC_PI_2) } else { 0. };
        let step = (2. * ratio.acos()).min(self.angle * k).max(min_angle);
        (step > 0.).then_some(step)
    }
    /// PerformCircular advances the parameter by repeated additions. The last
    /// point is evaluated at the exact endpoint rather than the running sum.
    pub fn arc(self, r: f64, [start, end]: Point) -> Option<Vec<[f64; 3]>> {
        if !(end - start).is_finite() || end <= start {
            return None;
        }
        let count = (((end - start) / self.step(r, true)?).ceil() as usize).clamp(3, 1_000_000);
        let du = (end - start) / count as f64;
        let mut u = start;
        let mut samples = Vec::with_capacity(count + 1);
        for i in 0..=count {
            let t = if i == count { end } else { u };
            samples.push([t, r * t.cos(), r * t.sin()]);
            u += du;
        }
        Some(samples)
    }
    /// ModelPreProcessor uses the V grid spacing for the conical seam too.
    pub fn cone_spacing(self, r: f64, span: f64) -> Option<f64> {
        let scale = self.step(r, false)? * r;
        let ratio = (span / scale).ln().max(1.);
        let dv = span / ((span / scale / ratio).floor() + ratio.floor());
        (dv.is_finite() && dv > 0.).then_some(dv)
    }
    /// Candidate parameter values before wire classification.
    pub fn surface_nodes(self, surface: Surface, u: Point, v: Point, edges: &[Point]) -> Option<Vec<Point>> {
        let [a, b] = u;
        let [c, d] = v;
        let (su, sv) = (b - a, d - c);
        if !(su > 0. && sv > 0. && su.is_finite() && sv.is_finite()) || edges.len() > 100_000 {
            return None;
        }
        let (du, dv, shift) = match surface {
            Surface::Plane | Surface::Cylinder(_) => return Some(vec![]),
            Surface::Biquadratic => return Some(vec![[(a + b) / 2., (c + d) / 2.]]),
            Surface::Sphere(r) => {
                let step = 0.7 * self.step(r, false)?;
                (su / ((su / step).floor() + 1.), sv / ((sv / step).floor() + 1.), true)
            }
            Surface::Cone { radius, semi_angle } => {
                let r = (radius + c * semi_angle.sin()).abs().max((radius + d * semi_angle.sin()).abs());
                let step = self.step(r, false)?;
                (su / ((su / step).floor() + 1.), self.cone_spacing(r, sv)?, false)
            }
            Surface::Torus { major, minor } => {
                let old = self.step(minor, false)?;
                let nv = (sv / old).floor().max(2.);
                let dv = sv / (nv + 1.);
                let mut du = self.step(major + minor, false)?;
                du *= old.min(du) / (du * du + old * old).sqrt();
                let nu = (su / du).floor().max(2.).max((nv * su * major / (sv * minor) / 5.).floor());
                if nu > 1e6 || nv > 1e6 {
                    return None;
                }
                du = su / (nu + 1.);
                let us = if major < minor {
                    (0..=nu as usize).map(|i| a + i as f64 * du).collect()
                } else {
                    params(edges, 0, su, nu, 0.5)
                };
                let vs = params(edges, 1, sv, nv, 2. / 3.);
                if us.len().checked_mul(vs.len())? > 1_000_000 {
                    return None;
                }
                let mut result = vec![];
                for x in us {
                    if x >= a + du * 0.1 && x < b - du * 0.1 {
                        for &y in &vs {
                            if y >= c + dv * 0.1 && y < d - dv * 0.1 {
                                result.push([x, y])
                            }
                        }
                    }
                }
                return Some(result);
            }
        };
        if !(du > 0. && dv > 0.) || su / du * sv / dv > 1e6 || c + dv <= c || a + du <= a {
            return None;
        }
        let mut values = vec![];
        let mut y = c + dv;
        let mut odd = false;
        while y < d - if shift { EPS } else { dv * 0.5 } {
            odd = !odd;
            let mut x = a + if shift { if odd { du * 0.5 } else { 0. } } else { du };
            while x < b - if shift { EPS } else { du * 0.5 } {
                if values.len() >= 1_000_000 || x + du <= x {
                    return None;
                }
                values.push([x, y]);
                x += du;
            }
            if y + dv <= y {
                return None;
            }
            y += dv;
        }
        Some(values)
    }
}
pub enum Surface {
    Plane,
    Biquadratic,
    Cylinder(f64),
    Sphere(f64),
    Cone { radius: f64, semi_angle: f64 },
    Torus { major: f64, minor: f64 },
}
fn params(edges: &[Point], axis: usize, span: f64, count: f64, scale: f64) -> Vec<f64> {
    let mut p: Vec<_> = edges.iter().map(|v| v[axis]).collect();
    p.sort_by(f64::total_cmp);
    p.dedup();
    let (sum, n) =
        p.windows(2).map(|pair| pair[1] - pair[0]).filter(|&x| x > 1e-7).fold((0., 0usize), |(s, n), x| (s + x, n + 1));
    let avg = if n == 0 { -1. } else { sum / n as f64 };
    let threshold = (span / p.len() as f64).max(avg.max(span / count / 2.)) * scale;
    let mut last = f64::NEG_INFINITY;
    p.retain(|&v| {
        if v - last > threshold {
            last = v;
            true
        } else {
            false
        }
    });
    p
}

/// DefaultRangeSplitter samples three isocurves in each direction. Preserve
/// even the plane case because rounding changes the diagonals of rectangles.
pub fn surface_face(
    uv: &[Point],
    wire: &[usize],
    surface: Surface,
    deflection: Deflection,
    evaluate: impl Fn(Point) -> [f64; 3],
) -> Option<(Vec<Point>, Vec<super::Face>)> {
    surface_face_oriented(uv, wire, &[], surface, deflection, evaluate)
}

/// Lengths of consecutive reversed pcurves at the start of the wire,
/// in registration order. Forward runs then follow the wire as given.
pub fn surface_face_oriented(
    uv: &[Point],
    wire: &[usize],
    reversed_runs: &[usize],
    surface: Surface,
    deflection: Deflection,
    evaluate: impl Fn(Point) -> [f64; 3],
) -> Option<(Vec<Point>, Vec<super::Face>)> {
    if reversed_runs.iter().try_fold(0usize, |a, b| a.checked_add(*b))? > wire.len() {
        return None;
    }
    if uv.len() != wire.len() || uv.len() < 3 || uv.iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    let lo = [0, 1].map(|i| uv.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min));
    let mut hi = [0, 1].map(|i| uv.iter().map(|p| p[i]).fold(f64::NEG_INFINITY, f64::max));
    // DefaultRangeSplitter::updateRange clips periodic overshoot without
    // translating the original boundary nodes.
    for i in 0..2 {
        if (i == 0 && !matches!(surface, Surface::Plane | Surface::Biquadratic)
            || matches!(surface, Surface::Torus { .. }))
            && hi[i] - lo[i] > std::f64::consts::TAU
        {
            hi[i] = lo[i] + std::f64::consts::TAU;
        }
    }
    let lengths = [0, 1].map(|i| {
        let j = 1 - i;
        let at = |v| [lo[j], (lo[j] + hi[j]) * 0.5, hi[j]].map(|w| evaluate(if i == 0 { [v, w] } else { [w, v] }));
        let step = (hi[i] - lo[i]) * 0.05;
        let mut v = lo[i];
        let mut prev = at(v);
        let mut length = 0.;
        for _ in 0..20 {
            v += step;
            let next = at(v);
            let [a, b, c] = [0, 1, 2].map(|k| {
                let [x, y, z] = [0, 1, 2].map(|l| next[k][l] - prev[k][l]);
                (x * x + y * y + z * z).sqrt()
            });
            length += a + b + c;
            prev = next;
        }
        length / 3.
    });
    let delta = if let Surface::Cylinder(radius) = surface {
        [deflection.step(radius, false)? / lengths[1].max(hi[1] - lo[1]), 1.]
    } else {
        [0, 1].map(|i| (hi[i] - lo[i]) / lengths[i])
    };
    let mut nodes = uv.to_vec();
    let refine = matches!(surface, Surface::Biquadratic);
    let grid = deflection.surface_nodes(surface, [lo[0], hi[0]], [lo[1], hi[1]], uv)?;
    if grid.len().checked_mul(uv.len())? > 50_000_000 {
        return None;
    }
    for [x, y] in grid {
        let mut inside = false;
        let mut last = uv[*wire.last().filter(|&&i| i < uv.len())?];
        for &k in wire {
            let p = *uv.get(k)?;
            if (p[1] > y) != (last[1] > y) && x < p[0] + (y - p[1]) * (last[0] - p[0]) / (last[1] - p[1]) {
                inside = !inside;
            }
            last = p;
        }
        if inside && x > lo[0] + EPS {
            nodes.push([x, y]);
        }
        if nodes.len() > 16384 {
            return None;
        }
    }
    let scaled: Vec<_> = nodes.iter().map(|p| [0, 1].map(|i| (p[i] - lo[i]) / delta[i])).collect();
    let control =
        refine.then_some(super::refine::Control { nodes: &mut nodes, eval: &evaluate, lo, delta, deflection });
    let tolerance = [0, 1].map(|i| (1e-7 * (hi[i] - lo[i]) / delta[i]).max(super::TOLERANCE));
    let links = super::links(wire, reversed_runs, &[uv.len()]);
    let faces = super::with_interior(&scaled[..uv.len()], &links, &scaled[uv.len()..], control, tolerance)?;
    Some((nodes, faces.into_iter().map(|(_, f)| f).collect()))
}
