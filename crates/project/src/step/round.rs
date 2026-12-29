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
        let g = either(x, g, &["SURFACE_CURVE", "SEAM_CURVE"]).ok().and_then(|r| r.get(1)).unwrap_or(g);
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
        orca_occt::surface_face_oriented(&uv, &wire, &[n - 1], orca_occt::Surface::Sphere(r), deflection, eval)
            .ok_or_else(bad)?;
    let points =
        params.into_iter().enumerate().map(|(i, p)| if i < 2 * n { eval(uv[i % n]) } else { eval(p) }).collect();
    Ok((points, faces))
}

// Full conical bands have a closed rim at each end and two occurrences of
// the same generator. The smaller rim runs opposite the cone's U direction.
pub(super) fn cone(
    x: &Exchange,
    s: &Param,
    edges: &[Param],
    scale: f64,
    deflection: orca_occt::Deflection,
) -> Result<SurfaceMesh> {
    let [_, axis, r, a] = record(x, s, "CONICAL_SURFACE")? else { return Err(bad()) };
    let frame = Plane::frame(x, axis, scale)?;
    let radius = number(r)? * scale;
    let semi_angle = number(a)?;
    let [upper, left, lower, right] = edges else { return Err(bad()) };
    let top = Rim::read(x, upper, scale, deflection)?;
    let base = Rim::read(x, lower, scale, deflection)?;
    let [_, _, _, generator, _] = record(x, left, "ORIENTED_EDGE")? else { return Err(bad()) };
    let [_, _, _, other, _] = record(x, right, "ORIENTED_EDGE")? else { return Err(bad()) };
    if id(generator)? != id(other)?
        || base.radius != radius
        || top.radius >= radius
        || frame.u != top.center.u
        || frame.u != base.center.u
        || frame.v.map(|v| -v) != top.center.v
        || top.center.v != base.center.v
    {
        return Err(bad());
    }
    let [_, _, _, geom, _] = record(x, generator, "EDGE_CURVE")? else { return Err(bad()) };
    let [_, line, Param::List(pcurves), _] = record(x, geom, "SEAM_CURVE")? else { return Err(bad()) };
    let [_, origin, vector] = record(x, line, "LINE")? else { return Err(bad()) };
    let origin = point(x, origin, "CARTESIAN_POINT")?.map(|c| c * scale);
    let [_, dir, _] = record(x, vector, "VECTOR")? else { return Err(bad()) };
    let dir = unit(point(x, dir, "DIRECTION")?)?;
    let mut first = TAU;
    for pc in pcurves {
        let [_, surf, repr] = record(x, pc, "PCURVE")? else { return Err(bad()) };
        if id(surf)? != id(s)? {
            return Err(bad());
        }
        let [_, Param::List(items), _] = record(x, repr, "DEFINITIONAL_REPRESENTATION")? else { return Err(bad()) };
        let [_, p, _] = record(x, items.first().ok_or_else(bad)?, "LINE")? else { return Err(bad()) };
        let [_, Param::List(xy)] = record(x, p, "CARTESIAN_POINT")? else { return Err(bad()) };
        first = first.min(TAU + number(xy.first().ok_or_else(bad)?)?);
    }
    let normal = cross(frame.u, frame.v);
    let height = dot(normal, std::array::from_fn(|i| base.center.origin[i] - top.center.origin[i]));
    let length = dot(dir, std::array::from_fn(|i| top.seam[i] - origin[i]));
    let v = height * semi_angle.cos() + (radius - top.radius) * semi_angle.sin();
    if first.abs() > 1e-7
        || length <= 0.
        || (length - v).abs() > 1e-7
        || (radius - v * semi_angle.sin() - top.radius).abs() > 1e-7
        || (0..3).any(|i| {
            (origin[i] - base.seam[i]).abs() > 1e-7 || (origin[i] + length * dir[i] - top.seam[i]).abs() > 1e-7
        })
    {
        return Err(bad());
    }
    let dv = deflection.cone_spacing(radius, v.max(length)).ok_or_else(bad)?;
    if length / dv > 2048. {
        return Err(bad());
    }
    let n = top.samples.len() - 1;
    let mut nodes = vec![];
    let mut uv = vec![];
    for i in 0..=n {
        nodes.push(top.point(i));
        uv.push(if i == 0 {
            [TAU, -length]
        } else if i == n {
            [first, -length]
        } else {
            [TAU - top.samples[i][0], -v]
        });
    }
    for u in [TAU, first] {
        nodes.push(base.seam);
        uv.push([u, 0.]);
        for k in 1..=2048 {
            let t = k as f64 * dv;
            if t >= length - 1e-9 {
                break;
            }
            nodes.push(std::array::from_fn(|i| origin[i] + dir[i] * t));
            uv.push([u, -t]);
        }
    }
    let m = (nodes.len() - n - 1) / 2;
    let start = nodes.len();
    for i in 1..base.samples.len() - 1 {
        nodes.push(base.point(i));
        uv.push([TAU - base.samples[i][0], 0.]);
    }
    let wire: Vec<_> =
        (0..=n).rev().chain((n + 1..=n + m).rev()).chain(start..nodes.len()).chain(n + m + 1..start).collect();
    let eval = |[u, v]: [f64; 2]| {
        let r = radius + v * semi_angle.sin();
        let z = v * semi_angle.cos();
        std::array::from_fn(|i| r * u.cos() * frame.u[i] + r * u.sin() * frame.v[i] + z * normal[i] + frame.origin[i])
    };
    let (p, f) = orca_occt::surface_face_oriented(
        &uv,
        &wire,
        &[n, m],
        orca_occt::Surface::Cone { radius, semi_angle },
        deflection,
        eval,
    )
    .ok_or_else(bad)?;
    nodes.extend(p.into_iter().skip(uv.len()).map(eval));
    Ok((nodes, f))
}

// One periodic edge occurs twice on each axis. OCCT assigns the second
// pcurve node IDs immediately after registering the first pcurve.
pub(super) fn torus(
    x: &Exchange,
    s: &Param,
    edges: &[Param],
    scale: f64,
    deflection: orca_occt::Deflection,
) -> Result<SurfaceMesh> {
    let [_, axis, a, b] = record(x, s, "TOROIDAL_SURFACE")? else { return Err(bad()) };
    let frame = Plane::frame(x, axis, scale)?;
    let (major, minor) = (number(a)? * scale, number(b)? * scale);
    let [top, left, base, right] = edges else { return Err(bad()) };
    let mut ends = [0.; 2];
    for (idx, (first, last)) in [(left, right), (top, base)].into_iter().enumerate() {
        let [_, _, _, e, d] = record(x, first, "ORIENTED_EDGE")? else { return Err(bad()) };
        let [_, _, _, e2, d2] = record(x, last, "ORIENTED_EDGE")? else { return Err(bad()) };
        if truth(d) || !truth(d2) || id(e)? != id(e2)? {
            return Err(bad());
        }
        let [_, _, _, g, _] = record(x, e, "EDGE_CURVE")? else { return Err(bad()) };
        let [_, _, Param::List(curves), _] = record(x, g, "SEAM_CURVE")? else { return Err(bad()) };
        for pc in curves {
            let [_, surf, repr] = record(x, pc, "PCURVE")? else { return Err(bad()) };
            if id(surf)? != id(s)? {
                return Err(bad());
            }
            let [_, Param::List(items), _] = record(x, repr, "DEFINITIONAL_REPRESENTATION")? else { return Err(bad()) };
            let [_, p, _] = record(x, items.first().ok_or_else(bad)?, "LINE")? else { return Err(bad()) };
            let [_, Param::List(xy)] = record(x, p, "CARTESIAN_POINT")? else { return Err(bad()) };
            ends[idx] = f64::max(ends[idx], number(xy.get(idx).ok_or_else(bad)?)?);
        }
    }
    let [u_end, v_end] = ends;
    let around = Rim::read(x, top, scale, deflection)?;
    let section = Rim::read(x, left, scale, deflection)?;
    if ends.iter().any(|e| (e - TAU).abs() > 1e-7)
        || major <= minor
        || (around.radius - major - minor).abs() > 1e-7
        || section.radius != minor
        || around.seam != section.seam
    {
        return Err(bad());
    }
    let n = around.samples.len() - 1;
    let m = section.samples.len() - 1;
    let mut nodes = vec![];
    let mut uv = vec![];
    for y in [v_end, 0.] {
        for i in 0..=n {
            nodes.push(around.point(i));
            uv.push([
                if i == n { u_end } else { around.samples[i][0] },
                if y > 0. && (i == 0 || i == n) { TAU } else { y },
            ]);
        }
    }
    let l = nodes.len();
    for x in [0., u_end] {
        for i in 1..m {
            nodes.push(section.point(i));
            uv.push([x, section.samples[i][0]]);
        }
    }
    let wire: Vec<_> =
        (0..=n).rev().chain((l..l + m - 1).rev()).chain(n + 1..l).chain(l + m - 1..nodes.len()).collect();
    let normal = cross(frame.u, frame.v);
    let eval = |[u, v]: [f64; 2]| {
        let r = major + minor * v.cos();
        let eps = 10. * (major + minor) * f64::EPSILON;
        let [x, y, z] = [r * u.cos(), r * u.sin(), minor * v.sin()].map(|a| if a.abs() <= eps { 0. } else { a });
        std::array::from_fn(|i| x * frame.u[i] + y * frame.v[i] + z * normal[i] + frame.origin[i])
    };
    let (p, f) = orca_occt::surface_face_oriented(
        &uv,
        &wire,
        &[n, m],
        orca_occt::Surface::Torus { major, minor },
        deflection,
        eval,
    )
    .ok_or_else(bad)?;
    nodes.extend(p.into_iter().skip(uv.len()).map(eval));
    Ok((nodes, f))
}
