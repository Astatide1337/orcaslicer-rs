//! Tesselate.cpp and GLU contour triangulation.
mod sweep;
use crate::{ExPolygon, Scale, Vec3d};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// The sweep cannot resolve a degenerate arrangement of coincident vertices.
pub struct SweepRequired;

/// The GLU cache accepts a fan only if all nondegenerate triangles have
/// consistent winding. Larger contours and holes require the sweep.
pub fn triangulate_expolygons_3d(
    polygons: &[ExPolygon],
    z: f64,
    flip: bool,
    scale: Scale,
) -> Result<Vec<Vec3d>, SweepRequired> {
    let mut result = vec![];
    'polygons: for poly in polygons {
        if poly.contour.points.len() > 100 || !poly.holes.is_empty() {
            sweep::triangulate(poly, z, flip, scale, &mut result)?;
            continue;
        }
        let points: Vec<_> =
            poly.contour.points.iter().map(|p| [scale.unscaled(p.x), scale.unscaled(p.y), z]).collect();
        let Some((&a, rest)) = points.split_first() else { continue };
        let mut sign = None;
        let begin = result.len();
        for pair in rest.windows(2) {
            let (b, c) = (pair[0], pair[1]);
            let normal = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if normal != 0. && sign.replace(normal > 0.).is_some_and(|prev| prev != (normal > 0.)) {
                result.truncate(begin);
                sweep::triangulate(poly, z, flip, scale, &mut result)?;
                continue 'polygons;
            }
            result.extend(if flip { [a, c, b] } else { [a, b, c] });
        }
        if sign.is_none() {
            result.truncate(begin)
        }
    }
    Ok(result)
}
pub fn triangulate_expolygons_2d(
    polygons: &[ExPolygon],
    flip: bool,
    scale: Scale,
) -> Result<Vec<[f64; 2]>, SweepRequired> {
    Ok(triangulate_expolygons_3d(polygons, 0., flip, scale)?.into_iter().map(|[x, y, _]| [x, y]).collect())
}
pub fn triangulate_expolygons_2f(
    polygons: &[ExPolygon],
    flip: bool,
    scale: Scale,
) -> Result<Vec<[f32; 2]>, SweepRequired> {
    Ok(triangulate_expolygons_2d(polygons, flip, scale)?.into_iter().map(|p| p.map(|x| x as f32)).collect())
}
