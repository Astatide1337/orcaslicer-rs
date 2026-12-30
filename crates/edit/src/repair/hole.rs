//! MeshRepair.cpp fill_holes. For non-planar loops minimize
//! the largest fold between adjacent triangles, then the area.
use super::{Face, plane};
use std::collections::HashMap;

type V = [f64; 3];
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn fold([a, b, c, d]: [V; 4]) -> f64 {
    let ab = sub(b, a);
    let n = cross(ab, sub(c, a));
    let m = cross(ab, sub(d, a));
    let y = dot(ab, ab).sqrt() * dot(n, m);
    let z = dot(cross(ab, n), m);
    180. - (z.atan2(y) * 180. / std::f64::consts::PI).abs()
}

#[derive(Clone, Copy, Default)]
struct Patch {
    angle: f64,
    area: f64,
    middle: usize,
}

fn emit(i: usize, k: usize, table: &[Vec<Option<Patch>>], ids: &[usize], out: &mut Vec<Face>) {
    if k == i + 1 {
        return;
    }
    let j = table[i][k].unwrap().middle;
    emit(i, j, table, ids, out);
    emit(j, k, table, ids, out);
    let [a, b, c] = [i, j, k].map(|v| ids[v]);
    // add_face_to_border stores the new diagonal. fill_hole closes
    // the last face with the halfedge returned by the right child.
    out.push(if i == 0 && k + 1 == ids.len() { [c, a, b] } else { [a, b, c] });
}

// For a convex planar loop, split each interval at the vertex whose
// circumcircle contains no other vertex of that interval. CGAL breaks
// ties by excluding the greatest projected vertex from the diagonal.
fn planar(ids: &[usize], points: &[[f32; 3]], table: &mut [Vec<Option<Patch>>]) -> bool {
    use robust::{Coord, incircle, orient2d};
    // Triangulate_hole_polyline projects near-planar boundaries onto
    // the averaged fan normal. Its default threshold uses the Z span.
    let mut n = [0.; 3];
    let mut count = 0;
    for pair in ids[1..].windows(2) {
        let (m, _) = plane([ids[0], pair[0], pair[1]], points);
        if let Some(first) = m.iter().find(|&&x| x != 0.) {
            for i in 0..3 {
                n[i] += m[i] * first.signum();
            }
            count += 1;
        }
    }
    if count == 0 {
        return false;
    }
    let n = n.map(|x| x / f64::from(count));
    let vertices: Vec<_> = ids.iter().map(|&i| points[i].map(f64::from)).collect();
    let p = std::array::from_fn(|i| vertices.iter().map(|v| v[i]).sum::<f64>() / ids.len() as f64);
    let high = vertices.iter().map(|v| v[2]).fold(f64::NEG_INFINITY, f64::max);
    let low = vertices.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min);
    // The closed polyline contributes its first point twice to this sum.
    let sum = vertices.iter().chain(&vertices[..1]).map(|&v| dot(n, sub(v, p)).powi(2) / dot(n, n)).sum::<f64>();
    if sum / ids.len() as f64 > (high - low).powi(2) / 16. {
        return false;
    }
    let [x, y, z] = n;
    let u = if z.abs() >= y.abs() { [z, 0., -x] } else { [y, -x, 0.] };
    let v = cross(n, u);
    let norm = |a: V| a[0].hypot(a[1]).hypot(a[2]);
    let (length_u, length_v) = (norm(u), norm(v));
    let mut xy = vec![];
    let vertices_origin = vertices[0];
    for vertex in vertices {
        let q = sub(vertex, vertices_origin);
        xy.push(Coord { x: dot(u, q) / length_u, y: dot(v, q) / length_v });
    }
    let len = ids.len();
    let sign = orient2d(xy[0], xy[1], xy[2]).signum();
    for i in 0..len {
        for j in 0..len {
            if j != i && j != (i + 1) % len && sign * orient2d(xy[i], xy[(i + 1) % len], xy[j]) <= 0. {
                return false;
            }
        }
    }
    let mut todo = vec![(0, len - 1)];
    while let Some((i, k)) = todo.pop() {
        if i + 1 == k {
            continue;
        }
        let mut j = i + 1;
        for t in i + 2..k {
            let det = sign * incircle(xy[i], xy[j], xy[k], xy[t]);
            let replace = if det == 0. {
                let max = [i, j, k, t]
                    .into_iter()
                    .max_by(|&a, &b| (xy[a].x, xy[a].y).partial_cmp(&(xy[b].x, xy[b].y)).unwrap())
                    .unwrap();
                max == j || max == k
            } else {
                det > 0.
            };
            if replace {
                j = t;
            }
        }
        table[i][k] = Some(Patch { middle: j, ..Default::default() });
        todo.extend([(i, j), (j, k)]);
    }
    true
}

type Edge = (usize, usize);

// Split at repeated vertices and restore the original halfedge order.
// Two holes can touch at a single vertex without sharing an edge.
pub(super) fn cycles(border: &[Edge]) -> Result<Vec<Vec<Edge>>, &'static str> {
    let mut next = HashMap::<usize, Vec<usize>>::new();
    for (i, &(a, _)) in border.iter().enumerate().rev() {
        next.entry(a).or_default().push(i);
    }
    let mut out = vec![];
    for &(start, _) in border {
        let mut path = vec![];
        let mut position = HashMap::new();
        let mut current = start;
        loop {
            if let Some(&offset) = position.get(&current) {
                let mut cycle = path.split_off(offset);
                for &index in &cycle {
                    let (a, _) = border[index];
                    position.remove(&a);
                }
                if cycle.len() < 3 {
                    return Err("degenerate boundary");
                }
                let first = cycle.iter().enumerate().min_by_key(|(_, id)| *id).unwrap().0;
                cycle.rotate_left(first);
                out.push(cycle);
                if current == start {
                    break;
                }
            }
            let Some(index) = next.get_mut(&current).and_then(Vec::pop) else {
                if !path.is_empty() {
                    return Err("broken boundary");
                }
                break;
            };
            position.insert(current, path.len());
            path.push(index);
            current = border[index].1;
        }
    }
    out.sort_unstable_by_key(|cycle| cycle[0]);
    Ok(out.into_iter().map(|cycle| cycle.into_iter().map(|i| border[i]).collect()).collect())
}

pub(super) fn fill(border: &[(usize, usize)], faces: &[Face], points: &[[f32; 3]]) -> Result<Vec<Face>, &'static str> {
    let n = border.len();
    if !(4..=100).contains(&n) {
        return Err("unsupported hole boundary");
    }
    let mut ids = vec![border[0].0];
    while ids.len() < n {
        let i = *ids.last().unwrap();
        let prev = border.iter().find(|e| e.1 == i).ok_or("open boundary")?.0;
        if ids.contains(&prev) {
            return Err("multiple hole boundaries");
        }
        ids.push(prev);
    }
    if ids[n - 1] != border[0].1 {
        return Err("broken boundary");
    }
    let mut edges = HashMap::new();
    for f in faces {
        for i in 0..3 {
            edges.insert((f[i], f[(i + 1) % 3]), f[(i + 2) % 3]);
        }
    }
    triangulate(&ids, points, &edges, None)
}

pub(super) fn triangulate(
    ids: &[usize],
    points: &[[f32; 3]],
    edges: &HashMap<(usize, usize), usize>,
    local: Option<&HashMap<(usize, usize), V>>,
) -> Result<Vec<Face>, &'static str> {
    let n = ids.len();
    let mut table = vec![vec![None; n]; n];
    if local.is_none() && planar(ids, points, &mut table) {
        let mut out = Vec::new();
        emit(0, n - 1, &table, ids, &mut out);
        // A planar diagonal may already belong to the surrounding mesh.
        // In that case use the search with existing edges excluded.
        if out.iter().all(|f| (0..3).all(|i| !edges.contains_key(&(f[i], f[(i + 1) % 3])))) {
            return Ok(out);
        }
        table.iter_mut().for_each(|row| row.fill(None));
    }
    for i in 0..n - 1 {
        table[i][i + 1] = Some(Patch::default());
    }
    for span in 2..n {
        for i in 0..n - span {
            let k = i + span;
            if local.is_none() && span < n - 1 && edges.contains_key(&(ids[i], ids[k])) {
                continue;
            }
            for j in i + 1..k {
                let (Some(l), Some(r)) = (table[i][j], table[j][k]) else {
                    continue;
                };
                let (normal, _) = plane([ids[i], ids[j], ids[k]], points);
                let area = dot(normal, normal).sqrt() / 2.;
                if area == 0. {
                    continue;
                }
                let mut angle = l.angle.max(r.angle);
                for (a, b, c) in [(i, j, k), (j, k, i), (k, i, j)] {
                    let other = if (a + 1) % n == b {
                        edges[&(ids[b], ids[a])]
                    } else if a < b {
                        ids[table[a][b].unwrap().middle]
                    } else {
                        continue;
                    };
                    let mut q = [ids[a], ids[b], ids[c], other].map(|v| points[v].map(f64::from));
                    if let Some(v) = local.and_then(|m| m.get(&(ids[a], ids[b]))) {
                        q[3] = *v;
                    }
                    angle = angle.max(fold(q));
                }
                let area = l.area + r.area + area;
                if table[i][k].is_none_or(|old| (angle, area) < (old.angle, old.area)) {
                    table[i][k] = Some(Patch { angle, area, middle: j });
                }
            }
        }
    }
    table[0][n - 1].ok_or("no valid triangulation")?;
    let mut out = Vec::with_capacity(n - 2);
    emit(0, n - 1, &table, ids, &mut out);
    if local.is_some() {
        // Polyline tracer visits the root, right, then left. Patch
        // replacement takes the first halfedge of each new triangle.
        out.last_mut().unwrap().rotate_left(1);
        out.reverse();
        for f in &mut out {
            f.rotate_left(1);
        }
    }
    Ok(out)
}

// construct_artificial_third_point supplies a continuation of the local
// surface at an edge shared with another section of the patch.
pub(super) fn third([a, b, c]: [V; 3]) -> V {
    let e = sub(b, a);
    let v = sub(c, a);
    let d = dot(e, v);
    let u = std::array::from_fn(|i| v[i] - e[i] * d);
    let scale = 0.5 * 3f64.sqrt() * dot(e, e).sqrt() / dot(u, u).sqrt();
    std::array::from_fn(|i| 0.5 * (a[i] + b[i]) - scale * u[i])
}
