//! MeshBoolean.cpp. Mesh booleans on closed shells.
mod mcut;
use orca_mesh::IndexedTriangleSet as Mesh;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy)]
pub enum BooleanBackend {
    Mcut,
    Cgal,
}
#[derive(Debug, Clone, Copy)]
pub enum BooleanOp {
    Union,
    Difference,
    Intersection,
}

// A supporting plane of either operand can prove separation even when
// axis-aligned bounds overlap. Sample candidate faces to bound the work
// on detailed meshes, but always verify every vertex on both sides.
fn separating_face(a: &Mesh, b: &Mesh) -> bool {
    use robust::{Coord3D, orient3d};
    let point = |[x, y, z]: [f32; 3]| Coord3D { x, y, z };
    let stride = a.indices().len().div_ceil(64);
    (0..a.indices().len()).step_by(stride).any(|i| {
        let [p, q, r] = a.triangle(i).map(point);
        let side = |&v| orient3d(p, q, r, point(v));
        // The second mesh must lie strictly outside. Contact needs
        // corefinement, even when only one vertex touches the plane.
        b.vertices().iter().all(|v| side(v) < 0.) && a.vertices().iter().all(|v| side(v) >= 0.)
    })
}

fn contains(a: &Mesh, b: &Mesh) -> bool {
    // A convex shell contains every edge of B if it strictly contains every vertex.
    a.indices().iter().enumerate().all(|(i, _)| {
        let [p, q, r] = a.triangle(i).map(|v| v.map(f64::from));
        let n: [f64; 3] = std::array::from_fn(|i| {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            (q[j] - p[j]) * (r[k] - p[k]) - (q[k] - p[k]) * (r[j] - p[j])
        });
        let distance = |v: &[f32; 3]| (0..3).map(|i| n[i] * (v[i] as f64 - p[i])).sum::<f64>();
        b.vertices().iter().all(|v| distance(v) < 0.) && a.vertices().iter().all(|v| distance(v) <= 0.)
    })
}

// A closed CGAL patch emits a vertex when its representative incoming
// halfedge is copied. The last border edge at that vertex is retained.
fn patch(m: &Mesh, reverse: bool) -> Result<Mesh, &'static str> {
    let mut border = vec![Vec::new(); m.vertices().len()];
    let mut held = vec![None; m.vertices().len()];
    let mut used = HashSet::new();
    for f in m.indices() {
        for i in 0..3 {
            let (a, v, b) = (f[(i + 2) % 3], f[i], f[(i + 1) % 3]);
            let prev = !used.contains(&(v, a));
            let next = !used.contains(&(b, v));
            let outgoing = &mut border[v];
            if !prev {
                outgoing.retain(|&x| x != a);
            }
            if next {
                if !prev || held[v].is_none() {
                    held[v] = Some(b);
                }
                outgoing.push(b);
            }
            if (prev && !next || held[v] == Some(a)) && !outgoing.is_empty() {
                if outgoing.len() != 1 {
                    return Err("ambiguous patch boundary order");
                }
                held[v] = Some(outgoing[0]);
            }
        }
        for i in 0..3 {
            if !used.insert((f[i], f[(i + 1) % 3])) {
                return Err("non-manifold boolean input");
            }
        }
    }
    if border.iter().any(|v| !v.is_empty()) {
        return Err("open boolean input");
    }
    used.clear();
    let mut points = vec![];
    let mut map = vec![usize::MAX; held.len()];
    for f in m.indices() {
        for i in 0..3 {
            let (a, b) = (f[(i + 2) % 3], f[i]);
            if used.contains(&(b, a)) {
                continue;
            }
            used.insert((a, b));
            for (v, other) in [(b, a), (a, b)] {
                if held[v] == Some(other) {
                    map[v] = points.len();
                    points.push(m.vertices()[v]);
                }
            }
        }
    }
    let faces = m
        .indices()
        .iter()
        .map(|f| {
            let mut f = f.map(|v| map[v]);
            if reverse {
                f.reverse();
            }
            f
        })
        .collect();
    Mesh::new(points, faces).map_err(|_| "invalid boolean patch")
}

/// The mesh as CGAL writes it after copying it whole, as in a union with an empty mesh.
pub fn cgal_copy(mesh: &Mesh) -> Result<Mesh, &'static str> {
    patch(mesh, false)
}

/// The union or difference of meshes whose boundaries stay apart: CGAL keeps the faces of `a` and appends those of
/// each shell of `b` that changes the solid. None when a shell of `b` cannot be shown to stay clear of one of `a`.
pub(crate) fn combine_apart(a: &Mesh, b: &Mesh, op: BooleanOp) -> Option<Mesh> {
    let shells = |m: &Mesh| if m.is_splittable() { m.split() } else { vec![m.clone()] };
    let solids = shells(a);
    let mut out = a.clone();
    for mut tool in shells(b) {
        let mut inside = false;
        for solid in &solids {
            let (lo, hi) = solid.bounds();
            let (min, max) = tool.bounds();
            if (0..3).any(|i| hi[i] < min[i] || max[i] < lo[i]) {
                continue;
            }
            if contains(solid, &tool) {
                inside = true;
            } else if !separating_face(solid, &tool) && !separating_face(&tool, solid) {
                return None;
            }
        }
        match op {
            BooleanOp::Union if !inside => out.merge(&tool),
            BooleanOp::Difference if inside => {
                let faces = tool.indices().iter().map(|&[x, y, z]| [z, y, x]).collect();
                tool = Mesh::new(tool.vertices().to_vec(), faces).ok()?;
                out.merge(&tool);
            }
            BooleanOp::Intersection => return None,
            _ => {}
        }
    }
    Some(out)
}

pub fn boolean_mesh(
    a: &Mesh,
    b: &Mesh,
    op: BooleanOp,
    backend: BooleanBackend,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Mesh, &'static str> {
    if !progress(0, 1) {
        return Err("boolean cancelled");
    }
    if a.indices().is_empty() || b.indices().is_empty() {
        return Err("empty boolean operand");
    }
    let (lo, hi) = a.bounds();
    let (other_min, other_max) = b.bounds();
    let separate = (0..3).any(|i| hi[i] < other_min[i] || other_max[i] < lo[i]);
    let a_contains_b = !separate && contains(a, b);
    let b_contains_a = !separate && !a_contains_b && contains(b, a);
    if !separate && !a_contains_b && !b_contains_a && !separating_face(a, b) && !separating_face(b, a) {
        if matches!(backend, BooleanBackend::Cgal) {
            return Err("intersecting boundaries require CGAL corefinement");
        }
        let result = mcut::dispatch(a, b, op, &mut progress)?;
        return progress(1, 1).then_some(result).ok_or("boolean cancelled");
    }
    let mut out = Mesh::default();
    match backend {
        BooleanBackend::Mcut => {
            // With no fragments mcut appends both for UNION and leaves
            // the split source in place for A_NOT_B.
            if !matches!(op, BooleanOp::Intersection) {
                let tools = b.split();
                for part in a.split() {
                    out.merge(&part);
                    if matches!(op, BooleanOp::Union) {
                        for tool in &tools {
                            out.merge(tool);
                        }
                    }
                }
            }
        }
        BooleanBackend::Cgal => {
            if a.is_splittable() || b.is_splittable() {
                return Err("multiple CGAL shells unavailable");
            }
            let (left, right) = match op {
                BooleanOp::Union => (!b_contains_a, !a_contains_b),
                BooleanOp::Difference => (!b_contains_a, a_contains_b),
                BooleanOp::Intersection => (b_contains_a, a_contains_b),
            };
            if left {
                out.merge(&patch(a, false)?);
            }
            if right {
                out.merge(&patch(b, matches!(op, BooleanOp::Difference))?);
            }
        }
    }
    if !progress(1, 1) {
        return Err("boolean cancelled");
    }
    Ok(out)
}

/// GLGizmoMeshBoolean applies each volume transform before dispatch.
pub fn boolean_volumes(
    left: &orca_model::ModelVolume,
    right: &orca_model::ModelVolume,
    op: BooleanOp,
    progress: impl FnMut(usize, usize) -> bool,
) -> Result<Mesh, &'static str> {
    let world = |v: &orca_model::ModelVolume| {
        let mut mesh = (*v.mesh).clone();
        mesh.transform(v.transform, false);
        mesh
    };
    boolean_mesh(&world(left), &world(right), op, BooleanBackend::Mcut, progress)
}

#[test]
fn touching_and_crossing_meshes_are_not_separated() {
    let a = orca_mesh::its_make_cube(10., 20., 10.);
    for x in [10., 9., 0.] {
        let mut b = a.clone();
        b.translate([x, 0., 0.]);
        assert!(!separating_face(&a, &b));
        assert!(!separating_face(&b, &a));
    }
}

#[test]
fn crossing_volume_identity_without_perturbation() {
    // Integer intersections allow an exact signed tetrahedron sum without
    // the normalizations and intermediate f32 rounding in mesh.volume().
    let six_volume = |m: &Mesh| {
        m.indices()
            .iter()
            .map(|f| {
                let [a, b, c] = f.map(|v| m.vertices()[v].map(f64::from));
                (0..3)
                    .map(|i| {
                        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                        a[i] * (b[j] * c[k] - b[k] * c[j])
                    })
                    .sum::<f64>()
            })
            .sum::<f64>()
    };
    let a = orca_mesh::its_make_cube(20., 20., 20.);
    let mut b = a.clone();
    b.translate([7., 9., 12.]);
    let [u, d, i] = [BooleanOp::Union, BooleanOp::Difference, BooleanOp::Intersection]
        .map(|op| boolean_mesh(&a, &b, op, BooleanBackend::Mcut, |_, _| true).unwrap());
    assert_eq!(six_volume(&i), 6. * 13. * 11. * 8.);
    assert_eq!(six_volume(&a) + six_volume(&b), six_volume(&u) + six_volume(&i));
    assert_eq!(six_volume(&a), six_volume(&d) + six_volume(&i));
}
