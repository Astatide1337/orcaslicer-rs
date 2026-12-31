//! Join, cut and intersect, done on the meshes of the bodies.
use crate::{Body, BooleanMode, Feature, Import, Result};
use glam::DVec3;
use orca_edit::{BooleanBackend, BooleanOp, boolean_mesh};
use orca_mesh::IndexedTriangleSet;

/// How far the tool reaches past its own faces, in millimetres. A tool that starts on a face
/// of the target would otherwise leave the two surfaces in one plane, which the mesh boolean
/// can not decide.
const OVERLAP: f64 = 0.001;

fn mesh(body: &Body, grow: f64) -> Result<IndexedTriangleSet> {
    let points: Vec<DVec3> = body.vertices.iter().map(|&p| p.into()).collect();
    let (low, high) =
        points.iter().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(low, high), &p| (low.min(p), high.max(p)));
    let middle = (low + high) / 2.;
    let scale = DVec3::ONE + DVec3::splat(2. * grow) / (high - low).max(DVec3::ONE);
    let points = points.iter().map(|&p| (middle + (p - middle) * scale).as_vec3().to_array()).collect();
    let triangles = body.triangles.iter().map(|t| t.map(|i| i as usize)).collect();
    IndexedTriangleSet::new(points, triangles).map_err(|_| "boolean: a body has no geometry")
}

pub(crate) fn combine(target: &Body, tool: &Body, mode: BooleanMode) -> Result<Body> {
    let op = match mode {
        BooleanMode::Add => BooleanOp::Union,
        BooleanMode::Cut => BooleanOp::Difference,
        BooleanMode::Intersect => BooleanOp::Intersection,
        BooleanMode::New => return Err("boolean: choose Union, Subtract or Intersect"),
    };
    let result = boolean_mesh(&mesh(target, 0.)?, &mesh(tool, OVERLAP)?, op, BooleanBackend::Mcut, |_, _| true)
        .map_err(|_| "boolean operation failed")?;
    let points: Vec<_> = result.vertices().iter().map(|p| p.map(f64::from)).collect();
    let triangles: Vec<_> = result.indices().iter().map(|t| t.map(|i| i as u32)).collect();
    Ok(Import::new(&points, &triangles).map_err(|_| "boolean produced an empty shape")?.body)
}

/// The Boolean feature: the target takes the result and the tool is used up.
pub(crate) fn apply(bodies: &mut Vec<Body>, f: &Feature) -> Result<()> {
    let target = usize::try_from(f.target_body)
        .ok()
        .or_else(|| bodies.len().checked_sub(1))
        .filter(|&i| i < bodies.len())
        .ok_or("boolean: no target body")?;
    let tool = usize::try_from(f.bool_tool_body)
        .ok()
        .filter(|&i| i < bodies.len())
        .ok_or("boolean: no tool body — pick a second body")?;
    if target == tool {
        return Err("boolean: the target and the tool are the same body");
    }
    bodies[target] = combine(&bodies[target], &bodies[tool], f.mode)?;
    if !f.bool_keep_tool {
        bodies.remove(tool);
    }
    Ok(())
}

/// A block that fills everything on one side of the plane, as far as the body reaches.
fn half(body: &Body, origin: DVec3, normal: DVec3) -> Result<Body> {
    let reach = body.vertices.iter().map(|&p| DVec3::from(p).distance(origin)).fold(1., f64::max) * 2.;
    let x = normal.any_orthonormal_vector() * reach;
    let y = normal.cross(x);
    let base = [origin - x - y, origin + x - y, origin + x + y, origin - x + y];
    let points: Vec<_> = base.iter().copied().chain(base.map(|p| p + normal * reach)).map(|p| p.to_array()).collect();
    let quads = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]];
    let triangles: Vec<_> = quads.iter().flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]]).collect();
    Ok(Import::new(&points, &triangles)?.body)
}

/// The Cut feature: the plane splits the target; the kept pieces take its place.
pub(crate) fn split(bodies: &mut Vec<Body>, f: &Feature) -> Result<()> {
    let target = usize::try_from(f.target_body)
        .ok()
        .or_else(|| bodies.len().checked_sub(1))
        .filter(|&i| i < bodies.len())
        .ok_or("cut: no target body")?;
    if !f.cut_keep_upper && !f.cut_keep_lower {
        return Err("cut keeps nothing");
    }
    let plane = match usize::try_from(f.cut_face) {
        Ok(face) => {
            let of = usize::try_from(f.cut_face_body).unwrap_or(target);
            let body = bodies.get(of).ok_or("cut: face body is empty")?;
            body.topology().plane(face).ok_or("cut: face not found")?
        }
        Err(_) => f.plane.clone(),
    };
    let normal = DVec3::from(plane.normal).try_normalize().ok_or("cut operation failed")?;
    let origin = DVec3::from(plane.origin) + normal * f.cut_offset;
    let normal = if f.cut_flip { -normal } else { normal };
    let mut pieces = vec![];
    for (keep, way) in [(f.cut_keep_upper, normal), (f.cut_keep_lower, -normal)] {
        if keep {
            let tool = half(&bodies[target], origin, way)?;
            pieces.push(combine(&bodies[target], &tool, BooleanMode::Intersect)?);
        }
    }
    bodies.splice(target..=target, pieces);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CadFeatureType, Document, SketchEntity};

    /// A square of side `size` at (x, y), pulled up by `high`.
    fn block(x: f64, size: f64, high: f64, mode: BooleanMode) -> Feature {
        let corners = [[x, x], [x + size, x], [x + size, x + size], [x, x + size]];
        let entities =
            (0..4).map(|i| SketchEntity { p0: corners[i], p1: corners[(i + 1) % 4], ..Default::default() }).collect();
        Feature { kind: CadFeatureType::Extrude, entities, distance: high, mode, ..Default::default() }
    }

    fn volumes(features: Vec<Feature>) -> Vec<f64> {
        let mut d = Document::default();
        d.recipe.features = features;
        let bodies = d.recompute().unwrap();
        bodies.iter().map(|b| b.volume).collect()
    }

    #[test]
    fn two_bodies_join_subtract_and_intersect() {
        // Cubes of 10 that share a corner of 5 by 5, as high as each other.
        let two = || [block(0., 10., 10., BooleanMode::New), block(5., 10., 20., BooleanMode::New)];
        for (mode, volume) in [(BooleanMode::Add, 2750.), (BooleanMode::Cut, 750.), (BooleanMode::Intersect, 250.)] {
            let feature = Feature {
                kind: CadFeatureType::Boolean,
                target_body: 0,
                bool_tool_body: 1,
                mode,
                ..Default::default()
            };
            let out = volumes([&two()[..], &[feature]].concat());
            assert!(out.len() == 1 && (out[0] - volume).abs() < 1., "{mode:?} {out:?}");
        }
    }

    #[test]
    fn a_plane_cuts_a_body_in_two_or_keeps_one_side() {
        for (lower, pieces) in [(true, &[700., 300.][..]), (false, &[700.])] {
            let cut =
                Feature { kind: CadFeatureType::Cut, cut_offset: 3., cut_keep_lower: lower, ..Default::default() };
            let out = volumes(vec![block(0., 10., 10., BooleanMode::New), cut]);
            assert_eq!(out.len(), pieces.len(), "{out:?}");
            assert!(out.iter().zip(pieces).all(|(a, b)| (a - b).abs() < 1.), "{out:?}");
        }
    }

    #[test]
    fn an_extrude_cuts_into_and_joins_the_body_before_it() {
        for (mode, high, volume) in [(BooleanMode::Cut, 4., 1000. - 64.), (BooleanMode::Add, 20., 1000. + 160.)] {
            let out = volumes(vec![block(0., 10., 10., BooleanMode::New), block(3., 4., high, mode)]);
            assert!(out.len() == 1 && (out[0] - volume).abs() < 1., "{mode:?} {out:?}");
        }
    }
}
