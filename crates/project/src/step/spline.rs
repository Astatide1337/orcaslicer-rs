//! A clamped quadratic tensor product patch with four straight boundary
//! curves. Evaluate each span in the midpoint basis used by the OCCT cache.
use super::*;

fn span(degree: &Param, mults: &Param, knots: &Param) -> Result<()> {
    let (Param::List(m), Param::List(k)) = (mults, knots) else { return Err(bad()) };
    if number(degree)? != 2.
        || m.len() != 2
        || k.len() != 2
        || number(&m[0])? != 3.
        || number(&m[1])? != 3.
        || number(&k[0])? != 0.
        || number(&k[1])? != 1.
    {
        return Err(Error::new(io::ErrorKind::Unsupported, "Unsupported STEP B_SPLINE knot vector"));
    }
    Ok(())
}
fn row(x: &Exchange, p: &Param, scale: f64) -> Result<[V; 3]> {
    let Param::List(points) = p else { return Err(bad()) };
    let [a, b, c] = points.as_slice() else { return Err(bad()) };
    let pt = |r| point(x, r, "CARTESIAN_POINT").map(|p| p.map(|v| v * scale));
    Ok([pt(a)?, pt(b)?, pt(c)?])
}
fn value([a, b, c]: [V; 3], t: f64) -> V {
    let h = t - 0.5;
    std::array::from_fn(|i| {
        let mid = (a[i] + 2. * b[i] + c[i]) * 0.25;
        let slope = c[i] - a[i];
        let curve = a[i] - 2. * b[i] + c[i];
        (curve * h + slope) * h + mid
    })
}
pub(super) fn patch(
    x: &Exchange,
    s: &Param,
    edges: &[Param],
    scale: f64,
    d: orca_occt::Deflection,
) -> Result<(Vec<V>, Vec<[usize; 3]>)> {
    let [_, du, dv, Param::List(rows), _, cu, cv, _, mu, mv, ku, kv, _] = record(x, s, "B_SPLINE_SURFACE_WITH_KNOTS")?
    else {
        return Err(bad());
    };
    span(du, mu, ku)?;
    span(dv, mv, kv)?;
    let [a, b, c] = rows.as_slice() else { return Err(bad()) };
    let net = [row(x, a, scale)?, row(x, b, scale)?, row(x, c, scale)?];
    if truth(cu) || truth(cv) || edges.len() != 4 {
        return Err(bad());
    }
    let bounds = [net[0], net.map(|r| r[0]), net[2], net.map(|r| r[2])];
    for (i, edge) in edges.iter().enumerate() {
        let [_, _, _, e, dir] = record(x, edge, "ORIENTED_EDGE")? else { return Err(bad()) };
        let [_, a, b, g, same] = record(x, e, "EDGE_CURVE")? else { return Err(bad()) };
        let curve = record(x, g, "SURFACE_CURVE").ok().and_then(|p| p.get(1)).unwrap_or(g);
        let [_, degree, ctrl, _, closed, _, mults, knots, _] = either(x, curve, &["B_SPLINE_CURVE_WITH_KNOTS"])? else {
            return Err(bad());
        };
        span(degree, mults, knots)?;
        let pts = row(x, ctrl, scale)?;
        for (r, expected) in [(a, pts[0]), (b, pts[2])] {
            let [_, pt] = record(x, r, "VERTEX_POINT")? else { return Err(bad()) };
            if point(x, pt, "CARTESIAN_POINT")?.map(|c| c * scale) != expected {
                return Err(bad());
            }
        }
        if !truth(same)
            || truth(closed)
            || truth(dir) != matches!(i, 1 | 2)
            || pts != bounds[i]
            || (0..3).any(|j| (pts[0][j] + pts[2][j] - 2. * pts[1][j]).abs() > 1e-7)
        {
            return Err(Error::new(io::ErrorKind::Unsupported, "Unsupported STEP B_SPLINE_CURVE_WITH_KNOTS trim"));
        }
    }
    let eval = |[u, v]: [f64; 2]| value(net.map(|r| value(r, v)), u);
    let (uv, faces) = orca_occt::surface_face(
        &[[0., 0.], [0., 1.], [1., 0.], [1., 1.]],
        &[1, 0, 2, 3],
        orca_occt::Surface::Biquadratic,
        d,
        eval,
    )
    .ok_or_else(bad)?;
    let mut xyz = vec![net[0][0], net[0][2], net[2][0], net[2][2]];
    xyz.extend(uv.into_iter().skip(4).map(eval));
    Ok((xyz, faces))
}
