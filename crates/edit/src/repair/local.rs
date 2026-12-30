//! Rebuild a compact disk containing local self-intersections.
use super::{Face, hole, plane, shell};
use std::collections::{BTreeSet, HashMap};
type Point = [f32; 3];
const UNSUPPORTED: &str = "self-intersection remeshing unavailable";

pub(super) fn repair(
    faces: &mut Vec<Face>,
    points: &mut Vec<Point>,
    mut involved: BTreeSet<usize>,
    volume: f64,
    progress: &mut impl FnMut(usize, usize) -> bool,
) -> Result<bool, &'static str> {
    let mut edges = HashMap::new();
    for (i, f) in faces.iter().enumerate() {
        for k in 0..3 {
            if edges.insert((f[k], f[(k + 1) % 3]), (i, f[(k + 2) % 3])).is_some() {
                return Err(UNSUPPORTED);
            }
        }
    }
    let tree = orca_geometry::AabbTreeTriangles::new_f32(points, faces, 0.).ok_or(UNSUPPORTED)?;
    let original_len = points.len();
    let mut candidate = faces.clone();
    // Surface_mesh reuses deleted face handles in reverse removal order.
    let mut deleted = Vec::new();
    while !involved.is_empty() {
        let faces = &candidate;
        let mut region = BTreeSet::new();
        let mut stack = vec![*involved.first().ok_or(UNSUPPORTED)?];
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        // Start with the edge-connected component of the first intersecting
        // face, then include adjacent faces contained in its bounding box.
        for expand in [false, true] {
            if expand {
                stack.extend(region.iter().copied());
            }
            while let Some(i) = stack.pop() {
                if !expand {
                    if !region.insert(i) {
                        continue;
                    }
                    for p in faces[i].map(|v| points[v]) {
                        for k in 0..3 {
                            lo[k] = lo[k].min(p[k]);
                            hi[k] = hi[k].max(p[k]);
                        }
                    }
                }
                let f = faces[i];
                for k in 0..3 {
                    let &(j, v) = edges.get(&(f[(k + 1) % 3], f[k])).ok_or(UNSUPPORTED)?;
                    if expand {
                        if (0..3).all(|k| (lo[k]..=hi[k]).contains(&points[v][k])) && region.insert(j) {
                            stack.push(j);
                        }
                    } else if involved.contains(&j) && !region.contains(&j) {
                        stack.push(j);
                    }
                }
            }
        }
        for i in &region {
            involved.remove(i);
        }
        if region.len() == 1 {
            continue;
        }
        let mut remaining = region.clone();
        let checkpoint = points.len();
        let mut patch = vec![];
        while let Some(start) = remaining.pop_first() {
            let mut part = BTreeSet::from([start]);
            let mut pending = vec![start];
            while let Some(i) = pending.pop() {
                let f = faces[i];
                for k in 0..3 {
                    let j = edges[&(f[(k + 1) % 3], f[k])].0;
                    if remaining.contains(&j) && !sharp(f, faces[j], points) {
                        remaining.remove(&j);
                        part.insert(j);
                        pending.push(j);
                    }
                }
            }
            if let Ok(mut next) = fill(&part, &region, faces, points, &edges, &tree) {
                patch.append(&mut next);
                if !valid(&patch, points) {
                    patch.clear();
                    break;
                }
            } else {
                patch.clear();
                break;
            }
        }
        if patch.is_empty() {
            points.truncate(checkpoint);
            patch = fill(&region, &region, faces, points, &edges, &tree)?;
            if !valid(&patch, points) {
                return Err(UNSUPPORTED);
            }
        }

        for &i in &region {
            let f = faces[i];
            for k in 0..3 {
                edges.remove(&(f[k], f[(k + 1) % 3]));
            }
        }
        for f in patch {
            let id = if let Some(id) = region.pop_last().or_else(|| deleted.pop()) {
                candidate[id] = f;
                id
            } else {
                candidate.push(f);
                candidate.len() - 1
            };
            for k in 0..3 {
                if edges.insert((f[k], f[(k + 1) % 3]), (id, f[(k + 2) % 3])).is_some() {
                    return Err(UNSUPPORTED);
                }
            }
        }
        deleted.extend(region);
    }
    if edges.keys().any(|&(a, b)| !edges.contains_key(&(b, a))) {
        return Err(UNSUPPORTED);
    }
    let mut region: BTreeSet<_> = deleted.into_iter().collect();
    // Surface_mesh::collect_garbage fills the first gap from the last live face.
    while let Some(i) = region.pop_first() {
        while region.remove(&(candidate.len() - 1)) {
            candidate.pop();
        }
        candidate.swap_remove(i);
    }
    let mut after = 0.;
    for (i, &f) in candidate.iter().enumerate() {
        if i % 64 == 0 && !progress(i, candidate.len()) {
            return Err("repair cancelled");
        }
        let (n, p) = plane(f, points);
        after += (0..3).map(|k| n[k] * (p[k] - f64::from(points[0][k]))).sum::<f64>() / 6.;
    }
    if (after - volume).abs() > 1e-3 * volume.abs() {
        // MeshRepair restores its backup when the patch changes the
        // signed volume by more than one part in a thousand.
        points.truncate(original_len);
        return Ok(false);
    }
    *faces = candidate;
    Ok(true)
}

fn sharp(f: Face, g: Face, points: &[Point]) -> bool {
    let n = plane(f, points).0;
    let m = plane(g, points).0;
    let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
    let len = (dot(n, n) * dot(m, m)).sqrt();
    len > 0. && dot(n, m).abs() <= len * 60f64.to_radians().cos()
}

pub(super) fn valid<T: Copy + Into<f64>>(patch: &[Face], points: &[[T; 3]]) -> bool {
    // The partial patch must itself be a manifold triangle soup after
    // each constrained sub-hole, even if the next one would close a fan.
    let mut links = HashMap::<usize, HashMap<usize, usize>>::new();
    for f in patch {
        for k in 0..3 {
            if links.entry(f[k]).or_default().insert(f[(k + 1) % 3], f[(k + 2) % 3]).is_some() {
                return false;
            }
        }
    }
    for fan in links.values() {
        let ends: BTreeSet<_> = fan.values().copied().collect();
        if ends.len() != fan.len() {
            return false;
        }
        let start = fan.keys().find(|k| !ends.contains(k)).or_else(|| fan.keys().next()).unwrap();
        let mut current = start;
        for step in 0..fan.len() {
            let Some(next) = fan.get(current) else {
                return false;
            };
            if next == start && step + 1 != fan.len() {
                return false;
            }
            current = next;
        }
    }
    patch.iter().enumerate().all(|(i, &f)| {
        plane(f, points).0 != [0.; 3] && !patch[i + 1..].iter().any(|&g| shell::intersects(f, g, points))
    })
}

type Edges = HashMap<(usize, usize), (usize, usize)>;
fn fill(
    region: &BTreeSet<usize>,
    whole: &BTreeSet<usize>,
    faces: &[Face],
    points: &mut Vec<Point>,
    edges: &Edges,
    tree: &orca_geometry::AabbTreeTriangles<'_>,
) -> Result<Vec<Face>, &'static str> {
    let mut border = vec![];
    for &i in region {
        let f = faces[i];
        for k in [2, 0, 1] {
            let (a, b) = (f[k], f[(k + 1) % 3]);
            if !region.contains(&edges[&(b, a)].0) {
                border.push((b, a));
            }
        }
    }
    if !(3..=100).contains(&border.len()) {
        return Err(UNSUPPORTED);
    }
    let mut ids = vec![border[0].1];
    while ids.len() < border.len() {
        let &(v, _) = border.iter().find(|e| Some(&e.1) == ids.last()).ok_or(UNSUPPORTED)?;
        if ids.contains(&v) {
            return Err(UNSUPPORTED);
        }
        ids.push(v);
    }
    if !border.contains(&(ids[0], *ids.last().unwrap())) {
        return Err(UNSUPPORTED);
    }
    let mut exterior = HashMap::new();
    for &a in &ids {
        for &b in &ids {
            if let Some(&(i, v)) = edges.get(&(a, b))
                && !region.contains(&i)
            {
                exterior.insert((a, b), v);
            }
        }
    }
    let mut third = HashMap::new();
    for &(b, a) in &border {
        if whole.contains(&edges[&(b, a)].0) {
            let c = edges[&(a, b)].1;
            third.insert((a, b), hole::third([a, b, c].map(|id| points[id].map(f64::from))));
        }
    }
    let mut patch = hole::triangulate(&ids, points, &exterior, Some(&third)).map_err(|_| UNSUPPORTED)?;
    super::refine::adapt(&mut patch, points, tree)?;
    // check_patch_compatibility follows triangulation. Trying another
    // diagonal here would retain a constraint the reference discards.
    if patch.iter().any(|f| (0..3).any(|k| exterior.contains_key(&(f[k], f[(k + 1) % 3])))) {
        return Err(UNSUPPORTED);
    }
    Ok(patch)
}

// A fan vertex just below and outside the top rim pierces two wall
// triangles. The twenty wall bands keep this within the 5% repair limit.
#[test]
fn crossing_cap_and_side_are_rebuilt_in_separate_regions() {
    let mut vertices = vec![];
    let mut faces = vec![[0, 2, 1], [0, 3, 2]];
    for z in 0..=20 {
        for [x, y] in [[0., 0.], [10., 0.], [10., 10.], [0., 10.]] {
            vertices.push([x, y, z as f32]);
        }
        if z < 20 {
            for i in 0..4 {
                let a = 4 * z + i;
                let b = 4 * z + (i + 1) % 4;
                faces.extend([[a, b, b + 4], [a, b + 4, a + 4]]);
            }
        }
    }
    vertices.push([10.1, 4., 19.999]);
    faces.extend((0..4).map(|i| [80 + i, 80 + (i + 1) % 4, 84]));
    let input = super::Mesh::new(vertices, faces).unwrap();
    let (output, stats) = super::repair_mesh(&input, |_, _| true).unwrap();
    assert_eq!(stats.fixed_intersections, 3);
    assert_eq!(output.vertices().len(), 84);
    assert_eq!(output.indices().len(), 164);
    assert_eq!(&output.indices()[156..158], &[[78, 82, 81], [77, 78, 81]]);
    assert_eq!(&output.indices()[162..], &[[80, 81, 83], [81, 82, 83]]);
    assert!(output.face_neighbors().iter().flatten().all(Option::is_some));
    let (_, second) = super::repair_mesh(&output, |_, _| true).unwrap();
    assert!(!second.modified);

    // The cap used to stick out through the outer shell. After repair
    // it is enclosed, and the inner solid must disappear.
    let outer = orca_mesh::its_make_cube(11.05, 12., 22.);
    let vertices = outer.vertices().iter().map(|p| p.map(|v| v - 1.)).collect();
    let outer = super::Mesh::new(vertices, outer.indices().to_vec()).unwrap();
    let mut nested = input.clone();
    nested.merge(&outer);
    let (solid, stats) = super::repair_mesh(&nested, |_, _| true).unwrap();
    assert_eq!(stats.removed_shells, 1);
    assert_eq!(solid.indices().len(), 12);

    let reversed = input.indices().iter().map(|&[a, b, c]| [a, c, b]).collect();
    let mut cavity = super::Mesh::new(input.vertices().to_vec(), reversed).unwrap();
    cavity.merge(&outer);
    let (hollow, stats) = super::repair_mesh(&cavity, |_, _| true).unwrap();
    assert_eq!(stats.removed_shells, 0);
    assert_eq!(stats.reversed_shells, 0);
    assert_eq!(hollow.indices().len(), 176);
    assert!(hollow.volume() < solid.volume());

    // A deeper fold changes the volume beyond the acceptance limit.
    let mut deeper = input.vertices().to_vec();
    deeper[84][2] = 19.9;
    let original = super::Mesh::new(deeper, input.indices().to_vec()).unwrap();
    let (unchanged, stats) = super::repair_mesh(&original, |_, _| true).unwrap();
    assert!(!stats.modified);
    assert_eq!(stats.fixed_intersections, 0);
    assert_eq!(unchanged.indices(), original.indices());
    assert_eq!(unchanged.vertices(), original.vertices());
}
