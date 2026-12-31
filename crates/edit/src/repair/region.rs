//! Coplanar nested borders in MeshRepair.cpp. Face handles survive edge
//! flips, so both the slot and the starting corner matter in the output.
use super::{Face, Mesh, hole};
use robust::{Coord, incircle, orient2d};
use std::collections::HashSet;

type Point = Coord<f64>;
const INF: usize = usize::MAX;
fn edge(f: Face, i: usize) -> (usize, usize) {
    (f[(i + 1) % 3], f[(i + 2) % 3])
}

fn opposite(faces: &[Face], f: usize, i: usize) -> Option<(usize, usize)> {
    let (a, b) = edge(faces[f], i);
    faces.iter().enumerate().find_map(|(g, &t)| (0..3).find(|&j| edge(t, j) == (b, a)).map(|j| (g, j)))
}

fn flip(faces: &mut [Face], f: usize, i: usize, g: usize, j: usize) {
    faces[f][(i + 2) % 3] = faces[g][j];
    faces[g][(j + 2) % 3] = faces[f][i];
}

fn inside([a, b, c]: [Point; 3], p: Point) -> bool {
    let d = incircle(a, b, c, p);
    if d != 0. {
        return d > 0.;
    }
    // Symbolic perturbation excludes the lexicographically greatest
    // vertex of the cocircular quadrilateral from its diagonal.
    let pts = [a, b, c, p];
    let greatest =
        pts.iter().enumerate().max_by(|(_, a), (_, b)| (a.x, a.y).partial_cmp(&(b.x, b.y)).unwrap()).unwrap().0;
    match greatest {
        0 => orient2d(p, b, c) > 0.,
        1 => orient2d(a, p, c) > 0.,
        2 => orient2d(a, b, p) > 0.,
        _ => false,
    }
}

fn triangulate(xy: &[Point]) -> Option<Vec<Face>> {
    if orient2d(xy[0], xy[1], xy[2]) <= 0. {
        return None;
    }
    // Raising the initial line to dimension two leaves slots 5 and 2
    // on the free list, consumed by the next face split.
    let mut faces = vec![[1, INF, 2], [0, 1, 2], [INF; 3], [INF, 0, 2], [1, 0, INF], [INF; 3]];
    for (v, &p) in xy.iter().enumerate().skip(3) {
        let mut found = None;
        let mut on_edge = None;
        for (f, &t) in faces.iter().enumerate() {
            if t == [INF; 3] {
                continue;
            }
            if let Some(i) = t.iter().position(|&k| k == INF) {
                let (a, b) = edge(t, i);
                if orient2d(xy[a], xy[b], p) > 0. {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(f);
                }
            } else {
                let side = [0, 1, 2].map(|i| {
                    let (a, b) = edge(t, i);
                    orient2d(xy[a], xy[b], p)
                });
                if side.iter().all(|&s| s >= 0.) {
                    found = Some(f);
                    on_edge = side.iter().position(|&s| s == 0.);
                    break;
                }
            }
        }
        let mut f = found?;
        // Locate starts at the hull. For an insertion on a diagonal, split
        // the incident face on the side from which the walk approaches.
        if let Some(i) = on_edge {
            let (a, b) = edge(faces[f], i);
            if orient2d(xy[a], xy[b], xy[v - 1]) < 0. {
                let (g, j) = opposite(&faces, f, i)?;
                f = g;
                on_edge = Some(j);
            }
        }
        let [a, b, c] = faces[f];
        faces[f] = [v, b, c];
        let extra = [[a, v, c], [a, b, v]];
        if v == 3 {
            [faces[5], faces[2]] = extra;
        } else {
            faces.extend(extra);
        }
        if let Some(i) = on_edge {
            let t = [f, faces.len() - 2, faces.len() - 1][i];
            let (g, j) = opposite(&faces, t, i)?;
            flip(&mut faces, g, j, t, i);
        }
        // Walk around the new vertex, propagating illegal edges depth first.
        let mut stack = vec![];
        let mut current = f;
        loop {
            let i = faces[current].iter().position(|&k| k == v)?;
            stack.push(current);
            current = opposite(&faces, current, (i + 1) % 3)?.0;
            if current == f {
                break;
            }
            if stack.len() > faces.len() {
                return None;
            }
        }
        stack.reverse();
        while let Some(t) = stack.pop() {
            if faces[t].contains(&INF) {
                continue;
            }
            let i = faces[t].iter().position(|&k| k == v)?;
            let (g, j) = opposite(&faces, t, i)?;
            if !faces[g].contains(&INF) && inside(faces[g].map(|k| xy[k]), p) {
                flip(&mut faces, t, i, g, j);
                stack.extend([g, t]);
            }
        }
    }
    faces.retain(|f| !f.contains(&INF));
    Some(faces)
}

type V = [f64; 3];
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}
fn unit(a: V) -> V {
    let len = dot(a, a).sqrt();
    a.map(|x| x / len)
}

struct Rim {
    ids: Vec<usize>,
    normal: V,
    offset: f64,
    lo: V,
    hi: V,
}

fn annulus(outer: &Rim, inner: &Rim, points: &[[f32; 3]]) -> Option<Vec<Face>> {
    let n = outer.normal;
    let u = unit(cross(n, if n[0].abs() < 0.9 { [1., 0., 0.] } else { [0., 1., 0.] }));
    let v = cross(n, u);
    let ids: Vec<_> = outer.ids.iter().chain(&inner.ids).copied().collect();
    let xy: Vec<_> = ids
        .iter()
        .map(|&i| {
            let p = points[i].map(f64::from);
            Coord { x: dot(p, u), y: dot(p, v) }
        })
        .collect();
    let mut unique = HashSet::new();
    let bits = |x: f64| if x == 0. { 0 } else { x.to_bits() };
    if !xy.iter().all(|p| unique.insert((bits(p.x), bits(p.y)))) {
        return None;
    }
    let mut patch = triangulate(&xy)?;
    let count = outer.ids.len();
    patch.retain(|f| f.iter().any(|&i| i < count));
    // For convex rims whose constraints are already Delaunay edges,
    // removing the inner disk gives the odd nesting level. Require all
    // directed constraints and exactly paired interior edges.
    let mut edges = HashSet::new();
    for f in &mut patch {
        *f = f.map(|i| ids[i]);
        for i in 0..3 {
            let (a, b) = edge(*f, i);
            if !edges.remove(&(b, a)) && !edges.insert((a, b)) {
                return None;
            }
        }
    }
    for rim in [outer, inner] {
        for (i, &a) in rim.ids.iter().enumerate() {
            if !edges.remove(&(a, rim.ids[(i + 1) % rim.ids.len()])) {
                return None;
            }
        }
    }
    edges.is_empty().then_some(patch)
}

pub(super) fn fill(mesh: &Mesh, tolerance: f64) -> Option<(Mesh, usize)> {
    let points = mesh.vertices();
    let mut border = vec![];
    let mut directed = HashSet::new();
    for (&face, adj) in mesh.indices().iter().zip(mesh.face_neighbors()) {
        for i in 0..3 {
            let e = (face[i], face[(i + 1) % 3]);
            if !directed.insert(e) {
                return None;
            }
            if adj[i].is_none() {
                border.push(e);
            }
        }
    }
    let cycles = hole::cycles(&border).ok()?;
    if cycles.len() < 2 {
        return None;
    }
    let mut rims = vec![];
    for cycle in cycles {
        let ids: Vec<_> = cycle[..1].iter().chain(cycle[1..].iter().rev()).map(|e| e.1).collect();
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut sum = [0.; 3];
        for (i, &a) in ids.iter().enumerate() {
            let p = points[a].map(f64::from);
            let q = points[ids[(i + 1) % ids.len()]].map(f64::from);
            let d = cross(p, q);
            for k in 0..3 {
                sum[k] += d[k];
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let normal = unit(sum);
        let offset = dot(normal, points[ids[0]].map(f64::from));
        if ids.iter().all(|&i| (dot(normal, points[i].map(f64::from)) - offset).abs() <= tolerance) {
            rims.push(Rim { ids, normal, offset, lo, hi });
        }
    }
    let mut done = vec![false; rims.len()];
    let mut faces = mesh.indices().to_vec();
    for (i, a) in rims.iter().enumerate() {
        for (j, b) in rims.iter().enumerate() {
            if done[i]
                || done[j]
                || dot(a.normal, b.normal) > -0.99
                || !(0..3).all(|k| a.lo[k] <= b.lo[k] + tolerance && a.hi[k] >= b.hi[k] - tolerance)
                || !b.ids.iter().all(|&k| (dot(a.normal, points[k].map(f64::from)) - a.offset).abs() <= tolerance)
            {
                continue;
            }
            if let Some(patch) = annulus(a, b, points) {
                faces.extend(patch);
                done[i] = true;
                done[j] = true;
            }
        }
    }
    let filled = done.into_iter().filter(|x| *x).count();
    if filled == 0 {
        return None;
    }
    Some((Mesh::new(points.to_vec(), faces).ok()?, filled))
}
