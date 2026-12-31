//! Join, cut and intersect, done on the meshes of the bodies.
use crate::{Body, BooleanMode, Feature, Import, Result, shells};
use glam::DVec3;
use orca_edit::BooleanOp;
use orca_mesh::IndexedTriangleSet;

/// How far the tool reaches past its own faces, in millimetres. A tool that starts on a face
/// of the target would otherwise leave the two surfaces in one plane, which the mesh boolean
/// can not decide.
const OVERLAP: f64 = 0.0001;

fn mesh(body: &Body) -> Result<IndexedTriangleSet> {
    let points = body.vertices.iter().map(|&p| p.map(|v| v as f32)).collect();
    let triangles = body.triangles.iter().map(|t| t.map(|i| i as usize)).collect();
    IndexedTriangleSet::new(points, triangles).map_err(|_| "boolean: a body has no geometry")
}

/// The triangles by their points, in an order that does not depend on how they are stored.
fn surface(mesh: &IndexedTriangleSet) -> Vec<[[u32; 3]; 3]> {
    let turned = |i| {
        // Adding zero makes one number of the two zeros.
        let mut t = mesh.triangle(i).map(|p| p.map(|v| (v + 0.).to_bits()));
        let first = (0..3).min_by_key(|&k| t[k]).unwrap_or(0);
        t.rotate_left(first);
        t
    };
    let mut all: Vec<_> = (0..mesh.indices().len()).map(turned).collect();
    all.sort_unstable();
    all
}

pub(crate) fn combine(target: &Body, tool: &Body, mode: BooleanMode) -> Result<Body> {
    const EMPTY: &str = "boolean produced an empty shape";
    let op = match mode {
        BooleanMode::Add => BooleanOp::Union,
        BooleanMode::Cut => BooleanOp::Difference,
        BooleanMode::Intersect => BooleanOp::Intersection,
        BooleanMode::New => return Err("boolean: choose Union, Subtract or Intersect"),
    };
    let (a, b) = (mesh(target)?, mesh(tool)?);
    if a.indices().len() == b.indices().len() && surface(&a) == surface(&b) {
        return if mode == BooleanMode::Cut { Err(EMPTY) } else { Ok(target.clone()) };
    }
    // Far from the origin the numbers of a mesh are coarser than that.
    let reach = target.vertices.iter().flatten().fold(0_f64, |far, v| far.max(v.abs()));
    let overlap = OVERLAP.max(reach * 1e-6);
    // Bodies that only touch have nothing in common, so there the tool falls short instead.
    let sign = if mode == BooleanMode::Intersect { -1. } else { 1. };
    let attempt = |part: f64| {
        let grown = shells::grown(&b, sign * part * overlap)?;
        shells::combine(&a, shells::Tool { plain: &b, grown: &grown }, op, 0)
    };
    // Where a corner still meets a line of the other body, another step moves it off.
    let result = attempt(1.).or_else(|_| attempt(1.7)).or_else(|_| attempt(0.6)).or_else(|_| attempt(2.9))?;
    let result = shells::solid_parts(&result, 4. * overlap);
    let points: Vec<_> = result.vertices().iter().map(|p| p.map(f64::from)).collect();
    let triangles: Vec<_> = result.indices().iter().map(|t| t.map(|i| i as u32)).collect();
    Ok(Import::new(&points, &triangles).map_err(|_| EMPTY)?.body)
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

    /// An outline in the plane at `z`, pulled up by `high`.
    fn solid(outline: &[[f64; 2]], z: f64, high: f64) -> Feature {
        let mut f = Feature { kind: CadFeatureType::Extrude, distance: high, ..Default::default() };
        f.profile.points = outline.to_vec();
        f.profile.closed = true;
        f.plane.origin[2] = z;
        f
    }

    fn rect([x, y]: [f64; 2], [w, h]: [f64; 2]) -> [[f64; 2]; 4] {
        [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
    }

    /// What join, subtract and intersect leave; nothing at all is 0.
    fn all(target: &Feature, tool: &Feature) -> [f64; 3] {
        [BooleanMode::Add, BooleanMode::Cut, BooleanMode::Intersect].map(|mode| {
            let mut d = Document::default();
            let kind = CadFeatureType::Boolean;
            let op = Feature { kind, target_body: 0, bool_tool_body: 1, mode, ..Default::default() };
            d.recipe.features = vec![target.clone(), tool.clone(), op];
            match d.recompute() {
                Ok(bodies) => {
                    assert_eq!(bodies.len(), 1);
                    assert!((bodies[0].signed_mesh_volume() - bodies[0].volume).abs() < 1e-6);
                    bodies[0].volume
                }
                Err(e) => {
                    assert_eq!(e, "boolean produced an empty shape");
                    0.
                }
            }
        })
    }

    #[test]
    fn a_body_inside_another_or_the_same_as_it_is_combined() {
        let cube = solid(&rect([0., 0.], [10., 10.]), 0., 10.);
        let ell = [[0., 0.], [30., 0.], [30., 10.], [10., 10.], [10., 30.], [0., 30.]];
        let ell = solid(&ell, 0., 10.);
        let small = |x, y, z| solid(&rect([x, y], [4., 4.]), z, 4.);
        let slab = solid(&rect([3., 3.], [4., 4.]), 3., 3.);
        for (n, (name, target, tool, volumes)) in [
            ("block in a cube", &cube, &slab, [1000., 952., 48.]),
            ("cube round a block", &slab, &cube, [1000., 0., 48.]),
            ("the same cubes", &cube, &cube, [1000., 0., 1000.]),
            ("the same angles", &ell, &ell, [5000., 0., 5000.]),
            ("cube in an angle", &ell, &small(15., 3., 3.), [5000., 4936., 64.]),
            ("angle round a cube", &small(15., 3., 3.), &ell, [5000., 0., 64.]),
            ("cube beside the angle, in its box", &ell, &small(20., 20., 3.), [5064., 5000., 0.]),
            ("cube in a corner of the angle", &ell, &small(0., 0., 0.), [5000., 4936., 64.]),
            ("cube against the inner side", &ell, &small(15., 6., 3.), [5000., 4936., 64.]),
            ("angle round a cube at its inner side", &small(15., 6., 3.), &ell, [5000., 0., 64.]),
            ("cube outside, against the inner side", &ell, &small(15., 10., 3.), [5064., 5000., 0.]),
            ("cubes side by side", &cube, &solid(&rect([10., 0.], [10., 10.]), 0., 10.), [2000., 1000., 0.]),
        ]
        .into_iter()
        .enumerate()
        {
            // The first ones do not touch, and are exact but for the rounding of a mesh.
            let near = if n < 7 { 1e-3 } else { 0.1 };
            let found = all(target, tool);
            assert!(found.iter().zip(volumes).all(|(a, b)| (a - b).abs() < near), "{name}: {found:?}, not {volumes:?}");
        }
    }

    #[test]
    fn a_hollow_body_is_combined_again() {
        // A cube with a room in it, then a block that crosses its wall, and one inside the room.
        let cube = solid(&rect([0., 0.], [10., 10.]), 0., 10.);
        let room = Feature { mode: BooleanMode::Cut, ..solid(&rect([3., 3.], [4., 4.]), 3., 4.) };
        for (next, volume) in [
            (Feature { mode: BooleanMode::Add, ..solid(&rect([1., 1.], [1., 1.]), 5., 10.) }, 936. + 5.),
            (Feature { mode: BooleanMode::Cut, ..solid(&rect([1., 1.], [1., 1.]), 5., 10.) }, 936. - 5.),
            (Feature { mode: BooleanMode::Add, ..solid(&rect([4., 4.], [1., 1.]), 4., 1.) }, 936. + 1.),
            // Through the roof into the room, and out of the room's side.
            (Feature { mode: BooleanMode::Add, ..solid(&rect([4., 4.], [1., 1.]), 5., 10.) }, 936. + 2. + 5.),
            (Feature { mode: BooleanMode::Cut, ..solid(&rect([4., 4.], [1., 1.]), 5., 10.) }, 936. - 3.),
            (Feature { mode: BooleanMode::Cut, ..solid(&rect([3.5, 3.5], [2., 2.]), 6., 2.) }, 936. - 4.),
            (Feature { mode: BooleanMode::Intersect, ..solid(&rect([5., 5.], [9., 9.]), 1., 8.) }, 200. - 16.),
            (Feature { mode: BooleanMode::Add, ..solid(&rect([2., 2.], [6., 6.]), 2., 6.) }, 1000.),
        ] {
            let out = volumes(vec![cube.clone(), room.clone(), next]);
            assert!(out.len() == 1 && (out[0] - volume).abs() < 0.1, "{out:?}, not {volume}");
        }
    }

    #[test]
    fn blocks_on_a_grid_combine_whatever_they_share() {
        // Three blocks of whole millimetres, one after the other, against a count of the cells.
        let mut seed = 7_u64;
        let mut pick = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let mut wrong = vec![];
        for round in 0..400 {
            let mut blocks = vec![];
            for _ in 0..3 {
                let low = [0; 3].map(|_| pick(6));
                blocks.push((low, low.map(|l| l + 1 + pick(6))));
            }
            let modes = [0; 2].map(|_| [BooleanMode::Add, BooleanMode::Cut, BooleanMode::Intersect][pick(3) as usize]);
            let cells = |b: &([u64; 3], [u64; 3])| {
                let (low, high) = *b;
                (0..12 * 12 * 12)
                    .map(|i| [i % 12, i / 12 % 12, i / 144])
                    .map(|c| (0..3).all(|k| low[k] <= c[k] && c[k] < high[k]))
                    .collect::<Vec<bool>>()
            };
            let body = |b: &([u64; 3], [u64; 3]), mode| {
                let ([x, y, z], high) = *b;
                let size = [high[0] - x, high[1] - y].map(|v| v as f64);
                Feature { mode, ..solid(&rect([x as f64, y as f64], size), z as f64, (high[2] - z) as f64) }
            };
            let mut left = cells(&blocks[0]);
            let mut d = Document::default();
            d.recipe.features = vec![body(&blocks[0], BooleanMode::New)];
            for (b, mode) in blocks[1..].iter().zip(modes) {
                for (l, other) in left.iter_mut().zip(cells(b)) {
                    *l = match mode {
                        BooleanMode::Add => *l || other,
                        BooleanMode::Cut => *l && !other,
                        _ => *l && other,
                    };
                }
                d.recipe.features.push(body(b, mode));
                let volume = left.iter().filter(|&&l| l).count() as f64;
                let found = d.recompute().map(|b| b[0].volume);
                if volume == 0. {
                    if !matches!(found, Err("boolean produced an empty shape")) {
                        wrong.push(format!("{round} {blocks:?} {modes:?}: {found:?}, not empty"));
                    }
                    break;
                }
                if !found.as_ref().is_ok_and(|v| (v - volume).abs() < 0.2) {
                    wrong.push(format!("{round} {blocks:?} {modes:?}: {found:?}, not {volume}"));
                    break;
                }
            }
        }
        assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
    }
}
