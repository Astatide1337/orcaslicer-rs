//! MeshRepair.cpp take_closed_shells and resolve_shells.
use super::{Face, Mesh, RepairStats, shell};
use robust::{Coord, Coord3D, orient2d, orient3d};

struct Shell {
    faces: Vec<Face>,
    lo: [f32; 3],
    hi: [f32; 3],
    sign: i32,
    crossing: bool,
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

// orient_soup connects triangle corners only across two-use edges. In
// particular, two closed shells can share a vertex or an entire edge.
fn fans(mesh: &Mesh) -> (Vec<usize>, Vec<bool>) {
    let mut border = vec![false; mesh.vertices().len()];
    let mut parent: Vec<_> = (0..3 * mesh.indices().len()).collect();
    let mut edges = std::collections::HashMap::new();
    for (i, f) in mesh.indices().iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (f[k], f[(k + 1) % 3]);
            let mut ends = [3 * i + k, 3 * i + (k + 1) % 3];
            if a > b {
                ends.reverse();
            }
            let (count, pair) = edges.entry((a.min(b), a.max(b))).or_insert((0, [[0; 2]; 2]));
            if *count < 2 {
                pair[*count] = ends;
            }
            *count += 1;
        }
    }
    for ((u, v), (count, [a, b])) in edges {
        if count == 1 {
            border[u] = true;
            border[v] = true;
        }
        if count == 2 {
            for (u, v) in a.into_iter().zip(b) {
                let x = super::root(&mut parent, u);
                let y = super::root(&mut parent, v);
                parent[x.max(y)] = x.min(y);
            }
        }
    }
    for i in 0..parent.len() {
        super::root(&mut parent, i);
    }
    (parent, border)
}

fn split_fans(
    mesh: &Mesh,
    cuts: &mut Vec<(usize, usize)>,
    stitched: &mut Vec<(usize, usize)>,
) -> Result<Option<Mesh>, &'static str> {
    // A collinear flap with an isolated tip vanishes before the boundary
    // cycles are joined. It does not contribute to removed_triangles.
    let mut degree = vec![0; mesh.vertices().len()];
    for &i in mesh.indices().iter().flatten() {
        degree[i] += 1;
    }

    let trimmed;
    let mesh = if degree.contains(&1) {
        let faces = mesh
            .indices()
            .iter()
            .copied()
            .filter(|&f| {
                let Some(k) = f.iter().position(|&i| degree[i] == 1) else {
                    return true;
                };
                if super::plane(f, mesh.vertices()).0 != [0.; 3] {
                    return true;
                }
                cuts.push((f[(k + 1) % 3], f[(k + 2) % 3]));
                false
            })
            .collect();
        trimmed = Mesh::new(mesh.vertices().to_vec(), faces).map_err(|_| "invalid trimmed soup")?;
        &trimmed
    } else {
        mesh
    };
    let (roots, border) = fans(mesh);
    // A three-use edge cut at just one open endpoint is zipped back
    // together. The second face takes the first border halfedge.
    for &(a, b) in cuts.iter() {
        if border[a] != border[b] {
            stitched.push(if border[a] { (a, b) } else { (b, a) });
        }
    }
    let mut points = mesh.vertices().to_vec();
    let mut used = vec![false; points.len()];
    let mut copies = vec![None; roots.len()];
    let mut faces = mesh.indices().to_vec();
    for (v, root) in faces.iter_mut().flatten().zip(roots) {
        // The boundary pass merges coincident tips of open fans. Leave
        // them joined so snapping and cycle extraction see the same tip.
        if border[*v] {
            continue;
        }
        *v = *copies[root].get_or_insert_with(|| {
            if std::mem::replace(&mut used[*v], true) {
                points.push(points[*v]);
                points.len() - 1
            } else {
                *v
            }
        });
    }
    if points.len() == mesh.vertices().len() && cuts.is_empty() {
        return Ok(None);
    }
    Mesh::new(points, faces).map(Some).map_err(|_| "invalid split fans")
}

// take_closed_shells partitions by vertex connectivity before clean_soup.
// Four-use edges can pair all halfedges, so also reject repeated directions.
fn partition(mesh: &Mesh) -> (Vec<Face>, Vec<Face>) {
    let mut parent: Vec<_> = (0..mesh.vertices().len()).collect();
    let mut damaged = vec![false; parent.len()];
    let mut fan = vec![None; parent.len()];
    for (&v, r) in mesh.indices().iter().flatten().zip(fans(mesh).0) {
        if fan[v].replace(r).is_some_and(|old| old != r) {
            damaged[v] = true;
        }
    }
    drop(fan);
    let mut edges = std::collections::HashSet::new();
    for face in mesh.indices() {
        for k in 0..3 {
            let (a, b) = (face[k], face[(k + 1) % 3]);
            let x = super::root(&mut parent, a);
            let y = super::root(&mut parent, b);
            parent[x.max(y)] = x.min(y);
            if !edges.insert((a, b)) || a == b {
                damaged[a] = true;
            }
        }
    }
    for &(a, b) in &edges {
        if damaged[a] || !edges.contains(&(b, a)) {
            damaged[super::root(&mut parent, a)] = true;
        }
    }
    mesh.indices().iter().copied().partition(|f| !damaged[super::root(&mut parent, f[0])])
}

// snap_borders followed by stitch_borders: two oppositely directed
// boundary edges can overlap without sharing either endpoint.
fn overlap(soup: &Mesh, tolerance: f64) -> Option<(Mesh, super::EdgeOrder)> {
    let points = soup.vertices();
    let coords: Vec<_> = points.iter().map(|p| p.map(f64::from)).collect();
    let mut outgoing = vec![vec![]; points.len()];
    let mut edges = vec![];
    let mut existing = super::EdgeOrder::new();
    for (i, (f, adj)) in soup.indices().iter().zip(soup.face_neighbors()).enumerate() {
        for k in 0..3 {
            let (a, b, c) = (f[k], f[(k + 1) % 3], f[(k + 2) % 3]);
            let id = existing.len();
            existing.entry((a.min(b), a.max(b))).or_insert(id);
            if adj[k].is_none() {
                outgoing[a].push((i, b, c));
                edges.push((i, a, b, c));
            }
        }
    }
    let tree = orca_geometry::KDTreeIndirect::with_indices(&coords, edges.iter().map(|e| e.1).collect());
    let project = |v: [f64; 3], start: [f64; 3], b: usize| {
        let dir: [f64; 3] = std::array::from_fn(|k| coords[b][k] - start[k]);
        let t = (0..3).map(|k| (v[k] - start[k]) * dir[k]).sum::<f64>() / dir.iter().map(|x| x * x).sum::<f64>();
        if !(t > 0. && t < 1.) {
            return None;
        }
        let p: [f64; 3] = std::array::from_fn(|k| start[k] + t * dir[k]);
        ((0..3).map(|k| (v[k] - p[k]).powi(2)).sum::<f64>() <= tolerance * tolerance).then_some((t, p))
    };
    let mut vertices = points.to_vec();
    let mut faces = soup.indices().to_vec();
    let mut used = vec![false; faces.len()];
    let key = |(x, y): (usize, usize)| (x.min(y), x.max(y));
    let mut rank = existing.len();
    for (i, a, b, c) in edges {
        let lo = std::array::from_fn(|k| coords[a][k].min(coords[b][k]) - tolerance);
        let hi = std::array::from_fn(|k| coords[a][k].max(coords[b][k]) + tolerance);
        let mut candidates = tree.in_box(lo, hi);
        candidates.sort_unstable();
        for m in candidates {
            let Some((tm, pm)) = (if m == b { Some((1., coords[b])) } else { project(coords[m], coords[a], b) }) else {
                continue;
            };
            for &(j, n, d) in &outgoing[m] {
                if used[i] || used[j] || i == j || c == d || [m, n].contains(&c) || [a, b].contains(&d) {
                    continue;
                }
                // Each split leaves a tail on the original border and creates
                // a diagonal. Reserve every edge before changing either face.
                let mut add = vec![];
                let mut remove = vec![(a, b)];
                let mut patch = vec![];
                let mut second = faces[j];
                let first;
                let mut moved = vec![(m, pm)];
                if let Some((tn, pn)) = if n == a { Some((0., coords[a])) } else { project(coords[n], coords[a], b) } {
                    if tn >= tm || (m == b && n == a) {
                        continue;
                    }
                    moved.push((n, pn));
                    if m != b {
                        add.extend([(m, b), (m, c)]);
                        patch.push([m, b, c]);
                    }
                    if n != a {
                        add.extend([(n, c), (a, n)]);
                        patch.push([m, c, n]);
                        first = [c, a, n];
                    } else if i < j {
                        first = [c, a, m];
                        second = [a, d, m];
                    } else {
                        first = [m, c, a];
                    }
                } else {
                    if i >= j || m == b {
                        continue;
                    }
                    // Snap in encounter order, using the already projected endpoint.
                    let Some((_, target)) = project(coords[a], coords[m], n) else { continue };
                    let Some((_, pa)) = project(target, pm, n) else { continue };
                    moved.push((a, pa));
                    add.extend([(m, b), (m, c), (a, n), (a, d), (a, m)]);
                    remove.push((m, n));
                    first = [c, a, m];
                    second = [a, d, m];
                    patch.extend([[m, b, c], [a, n, d]]);
                }
                if add.iter().any(|&e| existing.contains_key(&key(e))) {
                    continue;
                }
                for e in remove {
                    existing.remove(&key(e));
                }
                for e in add {
                    existing.insert(key(e), rank);
                    rank += 1;
                }
                for (id, p) in moved {
                    vertices[id] = p.map(|x| x as f32);
                }
                faces[i] = first;
                faces[j] = second;
                faces.extend(patch);
                used[i] = true;
                used[j] = true;
            }
        }
    }
    if faces.len() == soup.indices().len() { None } else { Mesh::new(vertices, faces).ok().map(|m| (m, existing)) }
}

// Keep face order within each connected component. Winding is resolved
// across the entire model only after all parts have been closed.
fn close_parts(
    soup: &Mesh,
    tolerance: f64,
    stats: &mut RepairStats,
    order_before_split: Option<&super::EdgeOrder>,
    cuts: &[(usize, usize)],
) -> Result<Mesh, &'static str> {
    // A weld may join two otherwise disconnected fans at a single vertex.
    // Surface_mesh keeps separate vertex handles for such fans.
    let neighbors = soup.face_neighbors();
    let mut parent: Vec<_> = (0..neighbors.len()).collect();
    // Winding has not been repaired yet. An edge shared in the same
    // direction still connects the faces for the orientation vote.
    let mut incident = std::collections::HashMap::new();
    for (i, f) in soup.indices().iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (f[k], f[(k + 1) % 3]);
            let Some(j) = incident.insert((a.min(b), a.max(b)), i) else { continue };
            let x = super::root(&mut parent, i);
            let y = super::root(&mut parent, j);
            parent[x.max(y)] = x.min(y);
        }
    }
    let mut vertices = soup.vertices().to_vec();
    let mut fan = vec![None; vertices.len()];
    let mut copies = std::collections::HashMap::new();
    let mut groups = vec![];
    let mut indices = vec![None; parent.len()];
    let mut order = Vec::new();
    let mut bounds = vec![];
    for (face, (&f, adj)) in soup.indices().iter().zip(neighbors).enumerate() {
        let id = *indices[super::root(&mut parent, face)].get_or_insert_with(|| {
            groups.push(Vec::new());
            bounds.push(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3], false));
            groups.len() - 1
        });
        let (lo, hi, open) = &mut bounds[id];
        *open |= adj.contains(&None);
        for i in f {
            for (k, x) in soup.vertices()[i].map(f64::from).into_iter().enumerate() {
                lo[k] = lo[k].min(x - tolerance);
                hi[k] = hi[k].max(x + tolerance);
            }
        }
        order.push((id, groups[id].len()));
        groups[id].push(f.map(|v| {
            if *fan[v].get_or_insert(id) == id {
                v
            } else {
                *copies.entry((v, id)).or_insert_with(|| {
                    vertices.push(vertices[v]);
                    vertices.len() - 1
                })
            }
        }));
    }
    // soup_units processes touching open bounds as one mesh.
    let mut units: Vec<_> = (0..groups.len()).collect();
    let mut sorted: Vec<_> = (0..groups.len()).filter(|&i| bounds[i].2).collect();
    sorted.sort_unstable_by(|&i, &j| bounds[i].0[0].total_cmp(&bounds[j].0[0]));
    for (pos, &i) in sorted.iter().enumerate() {
        let (lo, hi, _) = bounds[i];
        for &j in &sorted[pos + 1..] {
            let (a, b, _) = bounds[j];
            if a[0] > hi[0] {
                break;
            }
            if (1..3).all(|k| a[k] <= hi[k] && b[k] >= lo[k]) {
                let x = super::root(&mut units, i);
                let y = super::root(&mut units, j);
                units[x.max(y)] = x.min(y);
            }
        }
    }
    let mut members = vec![vec![]; groups.len()];
    let mut streams = vec![vec![]; groups.len()];
    for (id, k) in order {
        streams[super::root(&mut units, id)].push((id, k));
    }
    for (id, group) in groups.iter_mut().enumerate() {
        let mut part = RepairStats::default();
        let n = group.len();
        super::close_part(group, &vertices, &mut part, order_before_split, cuts)?;
        stats.filled_holes += part.filled_holes;
        stats.reversed_shells += part.reversed_shells;
        let unit = super::root(&mut units, id);
        members[unit].push(id);
        streams[unit].extend((n..group.len()).map(|k| (id, k)));
    }
    // split_shells copies smaller shells in encounter order. Surface_mesh
    // compacts the largest one by moving the last live face into each gap.
    let mut faces = Vec::with_capacity(soup.indices().len());
    for (ids, mut stream) in members.into_iter().zip(streams) {
        let Some(&largest) = ids.iter().min_by_key(|&&id| std::cmp::Reverse(groups[id].len())) else { continue };
        let mut i = 0;
        while i < stream.len() {
            if stream[i].0 == largest {
                i += 1;
            } else {
                stream.swap_remove(i);
            }
        }
        faces.extend(stream.into_iter().map(|(id, k)| groups[id][k]));
        for id in ids {
            if id != largest {
                faces.append(&mut groups[id]);
            }
        }
    }
    Mesh::new(vertices, faces).map_err(|_| "invalid repaired components")
}

pub(super) fn closed(
    mesh: &Mesh,
    progress: &mut impl FnMut(usize, usize) -> bool,
) -> Result<Option<(Mesh, RepairStats)>, &'static str> {
    let tolerance = shell::tolerance(mesh);
    let (intact, mut damaged) = partition(mesh);
    if !progress(10, 100) {
        return Err("repair cancelled");
    }
    let dirty = !damaged.is_empty();
    let mut removed = 0;
    let mut stats = RepairStats::default();
    let mut combined;
    let mut patches = vec![];
    let mesh = if dirty {
        // Coincident vertices connect damaged regions for duplicate cancellation.
        // A closed shell touching the soup at the same coordinates stays separate.
        let vertices = super::compact(mesh, &mut damaged);
        let mut soup = Mesh::new(vertices, damaged).map_err(|_| "invalid triangle soup")?;
        soup.merge_vertices();
        let mut faces = super::clean(&soup);
        removed = soup.indices().len() - faces.len();
        let vertices = super::compact(&soup, &mut faces);
        soup = Mesh::new(vertices, faces).map_err(|_| "invalid cleaned shell")?;
        if let Some((candidate, count)) = super::weld::close(&soup, tolerance) {
            removed += soup.indices().len() - candidate.indices().len();
            stats.welded_vertices = count;
            soup = candidate;
        }
        if !progress(25, 100) {
            return Err("repair cancelled");
        }
        let mut cuts = vec![];
        let mut stitched = vec![];
        let split = split_fans(&soup, &mut cuts, &mut stitched)?;
        let pinched = split.is_some();
        if let Some(m) = split {
            soup = m;
        }
        if let Some(filled) = super::region::fill(&soup, tolerance, progress)? {
            soup = filled.mesh;
            stats.filled_holes += filled.rims;
            patches = filled.patches;
        }
        if soup.face_neighbors().iter().flatten().any(Option::is_none) {
            if pinched || !intact.is_empty() || stats.welded_vertices > 0 || soup.is_splittable() {
                let order = overlap(&soup, tolerance).map(|(joined, ranks)| {
                    soup = joined;
                    ranks
                });
                soup = close_parts(&soup, tolerance, &mut stats, order.as_ref(), &cuts)?;
                patches.clear();
            } else {
                return Ok(None);
            }
        }
        if !stitched.is_empty() {
            let mut faces = soup.indices().to_vec();
            for f in &mut faces {
                if let Some(i) = (0..3).find(|&i| stitched.contains(&(f[i], f[(i + 1) % 3]))) {
                    f.rotate_left((i + 1) % 3);
                }
            }
            soup = Mesh::new(soup.vertices().to_vec(), faces).map_err(|_| "invalid stitched shell")?;
        }
        if intact.is_empty() {
            combined = soup;
        } else {
            combined = Mesh::new(mesh.vertices().to_vec(), intact).map_err(|_| "invalid intact shell")?;
            combined.merge(&soup);
        }
        &combined
    } else {
        mesh
    };
    let neighbors = mesh.face_neighbors();
    if neighbors.iter().flatten().any(Option::is_none) {
        return Ok(None);
    }
    if dirty && !progress(60, 100) {
        return Err("repair cancelled");
    }
    let mut points = mesh.vertices().to_vec();
    let mut seen = vec![false; neighbors.len()];
    let mut shells = vec![];
    let mut patch_ids = vec![];
    if !patches.is_empty() {
        let offset = mesh.indices().len() - patches.last().unwrap().end;
        patch_ids.resize(mesh.indices().len(), 0);
        for (i, range) in patches.into_iter().enumerate() {
            patch_ids[range.start + offset..range.end + offset].fill(i + 1);
        }
    }
    let mut flat = 0;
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
        if !dirty && group.len() == neighbors.len() {
            return Ok(None);
        }
        group.sort_unstable();
        let mut faces: Vec<_> = group.iter().map(|&i| mesh.indices()[i]).collect();
        for &v in faces.iter().flatten() {
            if owner[v].replace(shells.len()).is_some_and(|id| id != shells.len()) {
                return Err("pinched shell repair unavailable");
            }
        }
        let patch_ids = if patch_ids.is_empty() { vec![] } else { group.iter().map(|&i| patch_ids[i]).collect() };
        let Some(inward) = shell::inward(&mut faces, &mut stats, &mut points, tolerance, &patch_ids, |_, _| {
            progress(if dirty { 60 } else { 10 }, 100)
        })?
        else {
            flat += 1;
            for &v in faces.iter().flatten() {
                owner[v] = Some(usize::MAX);
            }
            continue;
        };
        owner.resize(points.len(), Some(shells.len()));
        // Intersection repair can remove an extremal vertex. Containment
        // must use the resulting shell, including any projected vertices.
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for &v in faces.iter().flatten() {
            for k in 0..3 {
                lo[k] = lo[k].min(points[v][k]);
                hi[k] = hi[k].max(points[v][k]);
            }
        }
        let sign = if inward { -1 } else { 1 };
        shells.push(Shell { faces, lo, hi, sign, crossing: false });
    }
    if !progress(90, 100) {
        return Err("repair cancelled");
    }
    if shells.is_empty() {
        return Err("The mesh does not enclose any volume.");
    }
    let points = points.as_slice();
    // Query all shells against one tree so overlapping part bounds do
    // not require comparing every pair of triangles.
    let rebuilt;
    let index = if stats.fixed_intersections > 0 {
        rebuilt = shells.iter().flat_map(|shell| shell.faces.iter().copied()).collect::<Vec<_>>();
        &rebuilt[..]
    } else {
        mesh.indices()
    };
    let tree = orca_geometry::AabbTreeTriangles::new_f32(points, index, 0.).ok_or("invalid shell index")?;
    for (i, &face) in index.iter().enumerate() {
        if i % 64 == 0 && !progress(90, 100) {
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
            let other = index[j];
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
    let mut enclosing = vec![vec![]; shells.len()];
    for i in 0..shells.len() {
        if !progress(95, 100) {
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
    stats.removed_shells = flat;
    stats.removed_triangles = removed;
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
    stats.modified = dirty || stats.fixed_intersections > 0 || stats.removed_shells + stats.reversed_shells > 0;
    if !progress(95, 100) {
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

#[test]
fn merge_coincident_vertices_only_in_damaged_components_before_cancellation() {
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    for split in [true, false] {
        let mut faces = cube.indices().to_vec();
        faces.extend(cube.indices().iter().map(|&[a, b, c]| [a, c, b]));
        let mut mesh = Mesh::new(cube.vertices().to_vec(), faces).unwrap();
        let mut other = cube.indices().to_vec();
        let mut points: Vec<_> = cube.vertices().iter().map(|p| p.map(|x| x + 20.)).collect();
        if split {
            other[0][2] = points.len();
            points.push(points[2]);
        }
        mesh.merge(&Mesh::new(points, other).unwrap());
        let (fixed, stats) = super::repair_mesh(&mesh, |_, _| true).unwrap();
        assert_eq!(fixed.indices().len(), if split { 12 } else { 24 });
        assert_eq!(stats.removed_triangles, if split { 24 } else { 12 });
    }
}

#[test]
fn repair_open_parts_before_resolving_material_and_cavities() {
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    for (offset, reverse, expected) in [(30., false, 24), (4., false, 12), (4., true, 24)] {
        let mut mesh = Mesh::new(cube.vertices().to_vec(), cube.indices()[..10].to_vec()).unwrap();
        let points = cube.vertices().iter().map(|p| p.map(|x| x * 0.25 + offset)).collect();
        let mut faces = cube.indices()[..11].to_vec();
        if reverse {
            for f in &mut faces {
                f.swap(1, 2);
            }
        }
        mesh.merge(&Mesh::new(points, faces).unwrap());
        let (fixed, stats) = super::repair_mesh(&mesh, |_, _| true).unwrap();
        assert_eq!(stats.filled_holes, 2);
        assert_eq!(fixed.indices().len(), expected);
        assert!(fixed.face_neighbors().iter().flatten().all(Option::is_some));
    }
}

#[test]
fn largest_shell_is_compacted_after_copying_the_other_open_part() {
    let cube = orca_mesh::its_make_cube(20., 20., 20.);
    let mut mesh = Mesh::new(cube.vertices().to_vec(), cube.indices()[..10].to_vec()).unwrap();
    let points = cube.vertices().iter().map(|p| p.map(|x| x * 0.3 + 5.)).collect();
    mesh.merge(&Mesh::new(points, cube.indices()[..10].to_vec()).unwrap());
    let (fixed, stats) = super::repair_mesh(&mesh, |_, _| true).unwrap();
    assert_eq!(stats.removed_shells, 1);
    assert_eq!(fixed.triangle(10), [[20., 20., 20.], [20., 20., 0.], [0., 20., 0.]]);
    assert_eq!(fixed.triangle(11), [[20., 20., 20.], [0., 20., 0.], [0., 20., 20.]]);
}

#[test]
fn stitch_panels_overlapping_along_only_part_of_an_edge() {
    let mesh = Mesh::new(
        vec![
            [0., 0., 0.],
            [0., 0., 20.],
            [0., 20., 20.],
            [0., 20., 0.],
            [20., 20., 22.],
            [20., 20., 2.],
            [0., 20., 2.],
            [0., 20., 22.],
        ],
        vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]],
    )
    .unwrap();
    let (joined, ranks) = overlap(&mesh, shell::tolerance(&mesh)).unwrap();
    let mut actual = std::collections::HashSet::new();
    for f in joined.indices() {
        for k in 0..3 {
            let (a, b) = (f[k], f[(k + 1) % 3]);
            actual.insert((a.min(b), a.max(b)));
        }
    }
    assert_eq!(ranks.keys().copied().collect::<std::collections::HashSet<_>>(), actual);
    assert_eq!(ranks.values().collect::<std::collections::HashSet<_>>().len(), actual.len());
    let (fixed, stats) = super::repair_mesh(&mesh, |_, _| true).unwrap();
    assert_eq!(stats.filled_holes, 1);
    assert_eq!(
        fixed.indices(),
        &[
            [2, 0, 1],
            [6, 0, 2],
            [6, 4, 5],
            [6, 2, 4],
            [0, 6, 3],
            [4, 2, 7],
            [5, 3, 6],
            [5, 0, 3],
            [1, 7, 2],
            [1, 4, 7],
            [1, 5, 4],
            [5, 1, 0]
        ]
    );
}

#[test]
fn inset_panel_endpoints_project_to_the_long_edge() {
    for (lo, hi, count) in [(2., 18., 12), (0., 18., 10), (2., 20., 10)] {
        let mesh = Mesh::new(
            vec![
                [0., 0., 0.],
                [0., 0., 20.],
                [0., 20., 20.],
                [0., 20., 0.],
                [20., 20., hi],
                [20., 20., lo],
                [0.0003, 20., lo],
                [0.0003, 20., hi],
            ],
            vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]],
        )
        .unwrap();
        let (fixed, stats) = super::repair_mesh(&mesh, |_, _| true).unwrap();
        assert_eq!(stats.filled_holes, 1);
        assert_eq!(fixed.indices().len(), count);
        assert!(fixed.face_neighbors().iter().flatten().all(Option::is_some));
        assert!(fixed.vertices().iter().all(|p| p[0] == 0. || p[0] == 20.));
    }
}
