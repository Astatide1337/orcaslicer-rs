//! Closed circular rims and cylindrical seams in an advanced B-rep.
use super::*;
use std::f64::consts::TAU;
type SurfaceMesh = (Vec<V>, Vec<[usize; 3]>);
struct Rim {
    center: Plane,
    radius: f64,
    seam: V,
    samples: Vec<[f64; 3]>,
}
impl Rim {
    fn read(x: &Exchange, edge: &Param, scale: f64, deflection: orca_occt::Deflection) -> Result<Self> {
        let [_, _, _, curve, _] = record(x, edge, "ORIENTED_EDGE")? else { return Err(bad()) };
        let [_, a, b, g, same] = record(x, curve, "EDGE_CURVE")? else { return Err(bad()) };
        if id(a)? != id(b)? || !truth(same) {
            return Err(bad());
        }
        let [_, pt] = record(x, a, "VERTEX_POINT")? else { return Err(bad()) };
        let seam = point(x, pt, "CARTESIAN_POINT")?.map(|v| v * scale);
        let g = record(x, g, "SURFACE_CURVE").ok().and_then(|r| r.get(1)).unwrap_or(g);
        let [_, frame, r] = either(x, g, &["CIRCLE"])? else { return Err(bad()) };
        let center = Plane::frame(x, frame, scale)?;
        let radius = number(r)? * scale;
        let p = center.eval([radius, 0.]);
        if (0..3).any(|i| (p[i] - seam[i]).abs() > 1e-7) || !(1e-7..=2000.).contains(&radius) {
            return Err(bad());
        }
        let samples = deflection.arc(radius, [0., TAU]).ok_or_else(bad)?;
        if samples.len() > 4097 {
            return Err(bad());
        }
        Ok(Self { center, radius, seam, samples })
    }
    fn point(&self, i: usize) -> V {
        if i == 0 || i + 1 == self.samples.len() {
            self.seam
        } else {
            let [_, a, b] = self.samples[i];
            self.center.eval([a, b])
        }
    }
}
pub(super) fn disk(
    x: &Exchange,
    edge: &Param,
    scale: f64,
    plane: &Plane,
    deflection: orca_occt::Deflection,
) -> Result<SurfaceMesh> {
    let rim = Rim::read(x, edge, scale, deflection)?;
    let n = rim.samples.len() - 1;
    let nodes: Vec<_> = (0..n).map(|i| rim.point(i)).collect();
    let uv: Vec<_> = nodes.iter().map(|&p| plane.uv(p)).collect();
    let wire: Vec<_> = (0..n).collect();
    let (_, faces) = orca_occt::surface_face(&uv, &wire, orca_occt::Surface::Plane, deflection, |p| plane.eval(p))
        .ok_or_else(bad)?;
    Ok((nodes, faces))
}
pub(super) fn cylinder(
    x: &Exchange,
    s: &Param,
    edges: &[Param],
    scale: f64,
    deflection: orca_occt::Deflection,
) -> Result<SurfaceMesh> {
    let [_, axis, r] = record(x, s, "CYLINDRICAL_SURFACE")? else { return Err(bad()) };
    let plane = Plane::frame(x, axis, scale)?;
    let r = number(r)? * scale;
    let [top, left, base, right] = edges else { return Err(bad()) };
    let top = Rim::read(x, top, scale, deflection)?;
    let base = Rim::read(x, base, scale, deflection)?;
    let [_, _, _, a, _] = record(x, left, "ORIENTED_EDGE")? else { return Err(bad()) };
    let [_, _, _, b, _] = record(x, right, "ORIENTED_EDGE")? else { return Err(bad()) };
    if id(a)? != id(b)?
        || top.radius != r
        || base.radius != r
        || top.center.u != plane.u
        || base.center.u != plane.u
        || top.center.v != plane.v
        || base.center.v != plane.v
    {
        return Err(bad());
    }
    let [_, _, _, g, _] = record(x, a, "EDGE_CURVE")? else { return Err(bad()) };
    let [_, _, Param::List(curves), _] = record(x, g, "SEAM_CURVE")? else { return Err(bad()) };
    let mut end = 0f64;
    for c in curves {
        let [_, surface, repr] = record(x, c, "PCURVE")? else { return Err(bad()) };
        if id(s)? != id(surface)? {
            continue;
        }
        let [_, Param::List(lines), _] = record(x, repr, "DEFINITIONAL_REPRESENTATION")? else { return Err(bad()) };
        let [_, p, _] = record(x, lines.first().ok_or_else(bad)?, "LINE")? else { return Err(bad()) };
        let [_, Param::List(coords)] = record(x, p, "CARTESIAN_POINT")? else { return Err(bad()) };
        end = end.max(number(coords.first().ok_or_else(bad)?)?);
    }
    if (end - TAU).abs() > 1e-7 {
        return Err(bad());
    }
    let n = top.samples.len() - 1;
    let normal = cross(plane.u, plane.v);
    let height = |p: V| dot(normal, std::array::from_fn(|i| p[i] - plane.origin[i]));
    let (lo, hi) = (height(base.center.origin), height(top.center.origin));
    if hi <= lo {
        return Err(bad());
    }
    // The first seam registers the two end points before the opposite rim.
    let mut uv = Vec::with_capacity(2 * n + 2);
    let mut nodes = Vec::with_capacity(2 * n + 2);
    for (rim, v, order) in
        [(&top, hi, (0..=n).collect::<Vec<_>>()), (&base, lo, [0, n].into_iter().chain(1..n).collect())]
    {
        for i in order {
            nodes.push(rim.point(i));
            uv.push([if i == n { end } else { rim.samples[i][0] }, v]);
        }
    }
    let wire: Vec<_> = (0..=n).rev().chain([n + 1]).chain(n + 3..2 * n + 2).chain([n + 2]).collect();
    let (_, faces) = orca_occt::surface_face(&uv, &wire, orca_occt::Surface::Cylinder(r), deflection, |[u, v]| {
        let p = plane.eval([r * u.cos(), r * u.sin()]);
        std::array::from_fn(|i| p[i] + v * normal[i])
    })
    .ok_or_else(bad)?;
    Ok((nodes, faces))
}

// STEPControl expands a spherical vertex loop into two copies of the same
// meridian and degenerate edges at the poles. Both seams reuse the 3D curve.
pub(super) fn sphere(
    x: &Exchange,
    s: &Param,
    scale: f64,
    pole: V,
    deflection: orca_occt::Deflection,
) -> Result<SurfaceMesh> {
    use std::f64::consts::FRAC_PI_2;
    let [_, axis, r] = either(x, s, &["SPHERICAL_SURFACE"])? else { return Err(bad()) };
    let frame = Plane::frame(x, axis, scale)?;
    let normal = cross(frame.u, frame.v);
    let r = number(r)? * scale;
    let eval = |[u, v]: [f64; 2]| {
        let d = r * v.cos();
        let p = frame.eval([d * u.cos(), d * u.sin()]);
        std::array::from_fn(|i| p[i] + normal[i] * (r * v.sin()))
    };
    let south = eval([0., -FRAC_PI_2]);
    if (0..3).any(|i| (pole[i] - south[i]).abs() > 1e-6) {
        return Err(bad());
    }
    let arc = deflection.arc(r, [-FRAC_PI_2, FRAC_PI_2]).ok_or_else(bad)?;
    let n = arc.len();
    if n > 2048 {
        return Err(bad());
    }
    let uv: Vec<_> = [0., TAU].into_iter().flat_map(|u| arc.iter().map(move |a| [u, a[0]])).collect();
    let wire: Vec<_> = (0..n).rev().chain(n..2 * n).collect();
    let (params, faces) =
        orca_occt::surface_face(&uv, &wire, orca_occt::Surface::Sphere(r), deflection, eval).ok_or_else(bad)?;
    let points =
        params.into_iter().enumerate().map(|(i, p)| if i < 2 * n { eval(uv[i % n]) } else { eval(p) }).collect();
    Ok((points, faces))
}
