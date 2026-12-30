//! MeshRepair.cpp take_closed_shells and resolve_shells.
use super::{Face, Mesh, RepairStats, shell};
use robust::{Coord, Coord3D, orient2d, orient3d};

struct Shell {
    faces: Vec<Face>,
    lo: [f32; 3],
    hi: [f32; 3],
    sign: i32,
    crossing: bool,
    repaired: bool,
}

// Odd-even ray along X. A half-open edge rule counts a shared projected
// edge once, including when the ray hits a triangulation diagonal.
fn contains(shell: &Shell, points: &[[f32; 3]], sample: [f32; 3]) -> bool {
    let project = |[_, y, z]: [f32; 3]| Coord { x: y, y: z };
    let coord = |[x, y, z]: [f32; 3]| Coord3D { x, y, z };
    let mut inside = false;
    for f in &shell.faces {
        let [mut a, mut b, c] = f.map(|i| points[i]);
        let winding = orient2d(project(a), project(b), project(c));
        if winding == 0. {
            continue;
        }
        if winding < 0. {
            std::mem::swap(&mut a, &mut b);
        }
        if [(a, b), (b, c), (c, a)].iter().all(|&(u, v)| {
            let side = orient2d(project(u), project(v), project(sample));
            side > 0. || (side == 0. && u[1..] < v[1..])
        }) && orient3d(coord(a), coord(b), coord(c), coord(sample)) > 0.
        {
            inside = !inside;
        }
    }
    inside
}

pub(super) fn closed(
    mesh: &Mesh,
    progress: &mut impl FnMut(usize, usize) -> bool,
) -> Result<Option<(Mesh, RepairStats)>, &'static str> {
    // A four-use edge can pair every halfedge while still being
    // non-manifold. Cancel duplicate triangles before grouping it.
    let cleaned;
    let faces = super::clean(mesh);
    let removed = mesh.indices().len() - faces.len();
    let mut touched = vec![false; mesh.vertices().len()];
    let mesh = if removed != 0 && !faces.is_empty() {
        let mut retained = faces.iter().peekable();
        for f in mesh.indices() {
            if retained.peek() == Some(&f) {
                retained.next();
            } else {
                for &v in f {
                    touched[v] = true;
                }
            }
        }
        cleaned = Mesh::new(mesh.vertices().to_vec(), faces).map_err(|_| "invalid cleaned shell")?;
        &cleaned
    } else {
        mesh
    };
    let original = mesh.face_neighbors();
    let open = original.iter().flatten().any(Option::is_none);
    let mut welded_vertices = 0;
    let welded;
    let closed;
    let (mesh, neighbors) = if open {
        let Some((candidate, count)) = super::weld::close(mesh, &original) else {
            return Ok(None);
        };
        welded_vertices = count;
        welded = candidate;
        closed = welded.face_neighbors();
        if closed.iter().flatten().any(Option::is_none) {
            return Ok(None);
        }
        (&welded, &closed)
    } else {
        (mesh, &original)
    };
    let points = mesh.vertices();
    let mut seen = vec![false; neighbors.len()];
    let mut shells = vec![];
    let mut flat = 0;
    let tolerance = shell::tolerance(mesh);
    let mut owner = vec![None; points.len()];
    for start in 0..neighbors.len() {
        if seen[start] {
            continue;
        }
        let mut pending = vec![start];
        let mut group = vec![];
        while let Some(i) = pending.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            group.push(i);
            pending.extend(neighbors[i].iter().flatten().copied());
        }
        if !open && group.len() == neighbors.len() {
            return Ok(None);
        }
        group.sort_unstable();
        let repaired = group.iter().any(|&i| {
            original[i].iter().any(Option::is_none) || (!open && mesh.indices()[i].iter().any(|&v| touched[v]))
        });
        let faces: Vec<_> = group.iter().map(|&i| mesh.indices()[i]).collect();
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for &v in faces.iter().flatten() {
            if owner[v].replace(shells.len()).is_some_and(|id| id != shells.len()) {
                return Err("pinched shell repair unavailable");
            }
            for k in 0..3 {
                lo[k] = lo[k].min(points[v][k]);
                hi[k] = hi[k].max(points[v][k]);
            }
        }
        let Some(inward) = shell::inward(&faces, points, tolerance, &mut *progress)? else {
            flat += 1;
            for &v in faces.iter().flatten() {
                owner[v] = Some(usize::MAX);
            }
            continue;
        };
        let sign = if inward { -1 } else { 1 };
        shells.push(Shell { faces, lo, hi, sign, repaired, crossing: false });
    }
    if shells.is_empty() {
        return Err("The mesh does not enclose any volume.");
    }
    // Query all shells against one tree so overlapping part bounds do
    // not require comparing every pair of triangles.
    let tree = orca_geometry::AabbTreeTriangles::new_f32(points, mesh.indices(), 0.).ok_or("invalid shell index")?;
    for (i, &face) in mesh.indices().iter().enumerate() {
        if i % 64 == 0 && !progress(i, mesh.indices().len()) {
            return Err("repair cancelled");
        }
        let a = owner[face[0]].unwrap();
        if a == usize::MAX {
            continue;
        }
        let [p, q, r] = face.map(|v| points[v]);
        let lo = std::array::from_fn(|k| f64::from(p[k].min(q[k]).min(r[k])));
        let hi = std::array::from_fn(|k| f64::from(p[k].max(q[k]).max(r[k])));
        for j in tree.intersecting_boxes(lo, hi) {
            let other = mesh.indices()[j];
            let b = owner[other[0]].unwrap();
            if i < j
                && b != usize::MAX
                && a != b
                && !(shells[a].crossing && shells[b].crossing)
                && shell::intersects(face, other, points)
            {
                shells[a].crossing = true;
                shells[b].crossing = true;
            }
        }
    }
    // The reference extracts intact shells before repairing open components.
    shells.sort_by_key(|s| s.repaired);
    let mut enclosing = vec![vec![]; shells.len()];
    for i in 0..shells.len() {
        if !progress(i, shells.len()) {
            return Err("repair cancelled");
        }
        for j in 0..i {
            let (a, b) = (&shells[i], &shells[j]);
            if (0..3).any(|k| a.hi[k] < b.lo[k] || b.hi[k] < a.lo[k]) {
                continue;
            }
            for (inner, outer) in [(i, j), (j, i)] {
                if (0..3)
                    .all(|k| shells[inner].lo[k] >= shells[outer].lo[k] && shells[inner].hi[k] <= shells[outer].hi[k])
                {
                    enclosing[inner].push(outer);
                }
            }
        }
    }
    let mut stats =
        RepairStats { welded_vertices, removed_shells: flat, removed_triangles: removed, ..Default::default() };
    let mut output = Mesh::default();
    for (i, s) in shells.iter().enumerate() {
        let mut winding = 0;
        if !s.crossing {
            for &j in &enclosing[i] {
                let other = &shells[j];
                if contains(other, points, points[s.faces[0][0]]) {
                    winding += if other.crossing { 1 } else { other.sign };
                }
            }
        }
        let inside = winding + s.sign != 0;
        if (winding != 0) == inside {
            stats.removed_shells += 1;
            continue;
        }
        let reverse = inside != (s.sign > 0);
        stats.reversed_shells += usize::from(reverse);
        let mut ids: Vec<_> = s.faces.iter().flatten().copied().collect();
        ids.sort_unstable();
        ids.dedup();
        let vertices = ids.iter().map(|&i| points[i]).collect();
        let faces = s
            .faces
            .iter()
            .map(|f| {
                let mut face = f.map(|i| ids.binary_search(&i).unwrap());
                if reverse {
                    face.swap(1, 2)
                } else {
                    face.rotate_right(1)
                }
                face
            })
            .collect();
        output.merge(&Mesh::new(vertices, faces).map_err(|_| "invalid shell")?);
    }
    stats.modified = removed != 0 || open || stats.removed_shells + stats.reversed_shells > 0;
    if !progress(shells.len(), shells.len()) {
        return Err("repair cancelled");
    }
    Ok(Some((if stats.modified { output } else { mesh.clone() }, stats)))
}

#[test]
fn nested_solid_is_removed_but_cavity_and_separate_parts_survive() {
    use super::repair_mesh;
    for (offset, cavity, removed) in [(4., false, 1), (4., true, 0), (17., false, 0), (25., false, 0)] {
        let mut outer = orca_mesh::its_make_cube(20., 20., 20.);
        let mut inner = orca_mesh::its_make_cube(6., 6., 6.);
        inner.translate([offset; 3]);
        if cavity {
            inner.flip_triangles();
        }
        outer.merge(&inner);
        let (result, stats) = repair_mesh(&outer, |_, _| true).unwrap();
        assert_eq!(stats.removed_shells, removed);
        assert_eq!(result.indices().len(), 24 - 12 * removed);
        if removed == 0 {
            assert!(!stats.modified);
            assert_eq!(result.indices(), outer.indices());
            assert_eq!(result.vertices(), outer.vertices());
        }
    }
}
