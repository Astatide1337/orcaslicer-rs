//! Booleans of solids whose surfaces do not cross everywhere. The mesh boolean only follows
//! the seams where two closed surfaces cross, so a surface that lies wholly inside or outside
//! the other solid is kept or dropped here, and only the ones that cross go to it.
use crate::Result;
use glam::{DMat3, DVec3 as W};
use orca_edit::{BooleanBackend, BooleanOp, boolean_mesh};
use orca_geometry::{Aabb, AabbTreeIndirect};
use orca_mesh::IndexedTriangleSet as Mesh;

const FAILED: &str = "boolean operation failed";
/// More hollow parts than this in one another do not come from a drawing.
const DEPTH: usize = 32;

fn corners(m: &Mesh, i: usize) -> [W; 3] {
    m.triangle(i).map(|p| W::from(p.map(f64::from)))
}

fn volume(m: &Mesh) -> f64 {
    (0..m.indices().len()).map(|i| corners(m, i)).map(|[a, b, c]| a.dot(b.cross(c)) / 6.).sum()
}

/// The same surface with its inside out.
fn reversed(m: &Mesh) -> Result<Mesh> {
    let faces = m.indices().iter().map(|&[a, b, c]| [a, c, b]).collect();
    Mesh::new(m.vertices().to_vec(), faces).map_err(|_| FAILED)
}

/// The mesh with each of its faces moved out by about `by`: some a little more than others, so that
/// a corner on a line of the other mesh, as the diagonal of a square, does not stay on it.
pub(crate) fn grown(m: &Mesh, by: f64) -> Result<Mesh> {
    let mut planes = vec![(DMat3::ZERO, W::ZERO); m.vertices().len()];
    for (i, face) in m.indices().iter().enumerate() {
        let [a, b, c] = corners(m, i);
        let n = (b - a).cross(c - a).normalize_or_zero();
        for &v in face {
            planes[v].0 += DMat3::from_cols(n * n.x, n * n.y, n * n.z);
            planes[v].1 += n * (1. + 0.5 * n.dot(W::new(0.37, 0.61, 0.23)));
        }
    }
    // The step that takes a corner to all of its moved planes; the small part of the unit
    // matrix picks the shortest one where fewer than three meet.
    let points = m.vertices().iter().zip(planes).map(|(&p, (sum, way))| {
        let step = (sum + DMat3::from_diagonal(W::splat(1e-6))).inverse() * way;
        (W::from(p.map(f64::from)) + step.clamp_length_max(10.) * by).as_vec3().to_array()
    });
    Mesh::new(points.collect(), m.indices().to_vec()).map_err(|_| FAILED)
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Contact {
    Apart,
    Touch,
    Cross,
}

/// How the edge from `p` to `q` meets a triangle. One that lies in its plane is left to the
/// other edges.
fn pierces(p: W, q: W, [a, b, c]: [W; 3]) -> Contact {
    let side = |a: W, b: W, c: W, d: W| {
        let v = (b - a).cross(c - a).dot(d - a);
        if v.abs() < 1e-9 { 0. } else { v.signum() }
    };
    let ends = [side(a, b, c, p), side(a, b, c, q)];
    if ends[0] * ends[1] > 0. || ends == [0.; 2] {
        return Contact::Apart;
    }
    let round = [side(p, q, a, b), side(p, q, b, c), side(p, q, c, a)];
    if round.contains(&1.) && round.contains(&-1.) {
        Contact::Apart
    } else if ends.contains(&0.) || round.contains(&0.) {
        Contact::Touch
    } else {
        Contact::Cross
    }
}

fn contact(a: &Mesh, b: &Mesh) -> Contact {
    let bounds = |t: [W; 3]| {
        let (low, high) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
        (Aabb { min: low.to_array(), max: high.to_array() }, ((low + high) / 2.).to_array())
    };
    let boxes: Vec<_> = (0..b.indices().len()).map(|i| bounds(corners(b, i))).collect();
    let tree = AabbTreeIndirect::new(&boxes);
    let mut found = Contact::Apart;
    for i in 0..a.indices().len() {
        let s = corners(a, i);
        let own = bounds(s).0;
        tree.visit(
            |other| (0..3).all(|k| own.min[k] <= other.max[k] && other.min[k] <= own.max[k]),
            |j| {
                let t = corners(b, j);
                for k in 0..3 {
                    for next in [pierces(s[k], s[(k + 1) % 3], t), pierces(t[k], t[(k + 1) % 3], s)] {
                        if next > found {
                            found = next;
                        }
                    }
                }
            },
        );
        if found == Contact::Cross {
            break;
        }
    }
    found
}

/// How often the surface goes round the point: 1 inside, 0 outside and between them on it.
fn winding(m: &Mesh, p: W) -> f64 {
    let angle = |i| {
        let [a, b, c] = corners(m, i).map(|v| v - p);
        let [x, y, z] = [a, b, c].map(W::length);
        let down = x * y * z + a.dot(b) * z + b.dot(c) * x + c.dot(a) * y;
        a.dot(b.cross(c)).atan2(down)
    };
    (0..m.indices().len()).map(angle).sum::<f64>() / std::f64::consts::TAU
}

/// Whether points of the surface `part` lie in the solid; one that is on its surface says nothing.
fn samples<'a>(part: &'a Mesh, solid: &'a Mesh) -> impl Iterator<Item = bool> + 'a {
    let faces = part.indices().len();
    let middles = (0..faces).step_by(faces.div_ceil(200).max(1)).flat_map(|i| {
        let [a, b, c] = corners(part, i);
        [(a + b + c) / 3., (a + b) / 2., (b + c) / 2., (c + a) / 2., a, b, c]
    });
    middles.map(|p| winding(solid, p)).filter(|w| (w - w.round()).abs() < 1e-3).map(|w| w.round() != 0.)
}

fn inside(part: &Mesh, solid: &Mesh) -> bool {
    // A part that lies on the surface everywhere is as good as inside.
    samples(part, solid).next().unwrap_or(true)
}

fn straddles(part: &Mesh, solid: &Mesh) -> bool {
    let mut all = samples(part, solid);
    all.next().is_some_and(|first| all.any(|other| other != first))
}

/// The second solid of a boolean, and the same one a hair larger for all comparisons.
#[derive(Clone, Copy)]
pub(crate) struct Tool<'a> {
    pub plain: &'a Mesh,
    pub grown: &'a Mesh,
}

impl<'a> Tool<'a> {
    fn exact(mesh: &'a Mesh) -> Self {
        Self { plain: mesh, grown: mesh }
    }
}

/// The mesh without the skins that a step of this size leaves where two faces met.
pub(crate) fn solid_parts(m: &Mesh, step: f64) -> Mesh {
    let area = |m: &Mesh| -> f64 {
        (0..m.indices().len()).map(|i| corners(m, i)).map(|[a, b, c]| (b - a).cross(c - a).length() / 2.).sum()
    };
    joined(&m.split().into_iter().filter(|part| volume(part).abs() > step * area(part) / 2.).collect::<Vec<_>>())
}

fn joined<'a>(parts: impl IntoIterator<Item = &'a Mesh>) -> Mesh {
    let mut out = Mesh::default();
    parts.into_iter().for_each(|part| out.merge(part));
    out
}

fn without(parts: &[Mesh], k: usize) -> Mesh {
    joined(parts.iter().enumerate().filter(|&(i, _)| i != k).map(|(_, part)| part))
}

/// Two single surfaces that cross.
fn cross(a: &Mesh, b: &Mesh, op: BooleanOp) -> Result<Mesh> {
    let out = boolean_mesh(a, b, op, BooleanBackend::Mcut, |_, _| true).map_err(|_| FAILED)?;
    // Without a seam it hands back what it got, which is wrong for surfaces that cross.
    let (faces, size) = (out.indices().len(), volume(&out));
    let same = |n: usize, v: f64| faces == n && (size - v).abs() < 1e-9 * v.abs().max(1.);
    let missed = match op {
        BooleanOp::Union => same(a.indices().len() + b.indices().len(), volume(a) + volume(b)),
        BooleanOp::Difference => same(a.indices().len(), volume(a)),
        BooleanOp::Intersection => faces == 0,
    };
    if missed { Err(FAILED) } else { Ok(out) }
}

pub(crate) fn combine(a: &Mesh, b: Tool, op: BooleanOp, depth: usize) -> Result<Mesh> {
    use BooleanOp::{Difference as Cut, Intersection as Common, Union as Join};
    if depth > DEPTH {
        return Err(FAILED);
    }
    let run = |a: &Mesh, b: Tool, op| combine(a, b, op, depth + 1);
    let (left, right, large) = (a.split(), b.plain.split(), b.grown.split());
    if right.len() != large.len() {
        return Err(FAILED);
    }
    let mut crossing = (vec![false; left.len()], vec![false; right.len()]);
    for (i, s) in left.iter().enumerate() {
        for (j, t) in large.iter().enumerate() {
            let meet = contact(s, t);
            if meet == Contact::Cross || meet == Contact::Touch && (straddles(s, t) || straddles(t, s)) {
                (crossing.0[i], crossing.1[j]) = (true, true);
            }
        }
    }
    // The wall of a room inside a solid is not a solid. Take it apart: a = rest - room.
    let room = |parts: &[Mesh], crossing: &[bool]| (0..parts.len()).find(|&i| crossing[i] && volume(&parts[i]) < 0.);
    if let Some(i) = room(&left, &crossing.0) {
        let (rest, room) = (without(&left, i), reversed(&left[i])?);
        return match op {
            Join => run(&run(&rest, b, Join)?, Tool::exact(&run(&room, b, Cut)?), Cut),
            Cut => run(&rest, Tool::exact(&run(&room, b, Join)?), Cut),
            Common => run(&run(b.plain, Tool::exact(&room), Cut)?, Tool::exact(&rest), Common),
        };
    }
    if let Some(j) = room(&right, &crossing.1) {
        let (rest, room) = (without(&right, j), reversed(&right[j])?);
        let rest = Tool { plain: &rest, grown: &without(&large, j) };
        return match op {
            Join => run(&run(a, rest, Join)?, Tool::exact(&run(&room, Tool::exact(a), Cut)?), Cut),
            Cut => Ok(joined([&run(a, rest, Cut)?, &run(a, Tool::exact(&room), Common)?])),
            Common => run(&run(a, Tool::exact(&room), Cut)?, rest, Common),
        };
    }
    let mut out = Mesh::default();
    for (part, _) in left.iter().zip(&crossing.0).filter(|(_, crosses)| !**crosses) {
        if inside(part, b.grown) == matches!(op, Common) {
            out.merge(part);
        }
    }
    for (j, part) in right.iter().enumerate().filter(|&(j, _)| !crossing.1[j]) {
        match (op, inside(&large[j], a)) {
            (Join, false) | (Common, true) => out.merge(part),
            (Cut, true) => out.merge(&reversed(part)?),
            _ => {}
        }
    }
    let pick = |parts: Vec<Mesh>, crossing: Vec<bool>| -> Vec<Mesh> {
        parts.into_iter().zip(crossing).filter(|(_, crosses)| *crosses).map(|(part, _)| part).collect()
    };
    let (left, right) = (pick(left, crossing.0), pick(large, crossing.1));
    match (op, &left[..], &right[..]) {
        (_, [], _) | (_, _, []) => {}
        (_, [one], [other]) => out.merge(&cross(one, other, op)?),
        (Join, ..) => {
            let mut parts = [left, right].concat();
            while !parts.is_empty() {
                let mut sum = parts.remove(0);
                while let Some(k) = parts.iter().position(|p| contact(&sum, p) != Contact::Apart) {
                    sum = run(&sum, Tool::exact(&parts.remove(k)), Join)?;
                }
                out.merge(&sum);
            }
        }
        (Cut, ..) => {
            for part in left {
                let rest = right.iter().try_fold(part, |rest, tool| run(&rest, Tool::exact(tool), Cut))?;
                out.merge(&rest);
            }
        }
        (Common, ..) => {
            for part in &left {
                for tool in &right {
                    out.merge(&run(part, Tool::exact(tool), Common)?);
                }
            }
        }
    }
    Ok(out)
}
