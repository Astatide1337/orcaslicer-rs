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
fn planar(ids: &[usize], points: &[[f32; 3]]) -> Option<Vec<Face>> {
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
        return None;
    }
    let n = n.map(|x| x / f64::from(count));
    let vertices: Vec<_> = ids.iter().map(|&i| points[i].map(f64::from)).collect();
    let p = std::array::from_fn(|i| vertices.iter().map(|v| v[i]).sum::<f64>() / ids.len() as f64);
    let high = vertices.iter().map(|v| v[2]).fold(f64::NEG_INFINITY, f64::max);
    let low = vertices.iter().map(|v| v[2]).fold(f64::INFINITY, f64::min);
    // The closed polyline contributes its first point twice to this sum.
    let sum = vertices.iter().chain(&vertices[..1]).map(|&v| dot(n, sub(v, p)).powi(2) / dot(n, n)).sum::<f64>();
    if sum / ids.len() as f64 > (high - low).powi(2) / 16. {
        return None;
    }
    let [x, y, z] = n;
    let u = if z.abs() >= y.abs() { [z, 0., -x] } else { [y, -x, 0.] };
    let v = cross(n, u);
    let norm = |a: V| a[0].hypot(a[1]).hypot(a[2]);
    let (length_u, length_v) = (norm(u), norm(v));
    let mut xy = vec![];
    let vertices_origin = vertices[0];
    for vertex in vertices {
        // Avoid rounding an axis-aligned projection before the exact
        // incircle test, especially for symmetric, cocircular vertices.
        if x == 0. && y == 0. {
            xy.push(Coord { x: vertex[0], y: vertex[1] });
            continue;
        }
        let q = sub(vertex, vertices_origin);
        xy.push(Coord { x: dot(u, q) / length_u, y: dot(v, q) / length_v });
    }
    let len = ids.len();
    let sign = orient2d(xy[0], xy[1], xy[2]).signum();
    for i in 0..len {
        for j in 0..len {
            if j != i && j != (i + 1) % len && sign * orient2d(xy[i], xy[(i + 1) % len], xy[j]) <= 0. {
                return None;
            }
        }
    }
    // Reverse root-right-left traversal to get the same postorder as
    // emit(), without allocating the cubic search's quadratic table.
    let mut out = Vec::with_capacity(len - 2);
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
        let [a, b, c] = [i, j, k].map(|v| ids[v]);
        out.push(if i == 0 && k + 1 == len { [c, a, b] } else { [a, b, c] });
        todo.extend([(i, j), (j, k)]);
    }
    out.reverse();
    Some(out)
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
    if n < 4 {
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
    if local.is_none()
        && let Some(out) = planar(ids, points)
    {
        // A planar diagonal may already belong to the surrounding mesh.
        // In that case use the search with existing edges excluded.
        if out.iter().all(|f| (0..3).all(|i| !edges.contains_key(&(f[i], f[(i + 1) % 3])))) {
            return Ok(out);
        }
    }
    if local.is_none() && n > 200 {
        return Err("long non-planar boundary requires Delaunay search");
    }
    let mut table = vec![vec![None; n]; n];
    for i in 0..n - 1 {
        table[i][i + 1] = Some(Patch::default());
    }
    let facets = local.map(|_| facets(ids, points));
    for limited in [true, false] {
        for span in 2..n {
            for i in 0..n - span {
                let k = i + span;
                if local.is_none() && span < n - 1 && edges.contains_key(&(ids[i], ids[k])) {
                    continue;
                }
                for j in i + 1..k {
                    if limited && facets.as_ref().is_some_and(|f| !f[(i * n + j) * n + k]) {
                        continue;
                    }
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
        if table[0][n - 1].is_some() || facets.is_none() {
            break;
        }
        for (i, row) in table.iter_mut().enumerate() {
            for cell in row.iter_mut().skip(i + 2) {
                *cell = None;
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

// A triangle admits an empty sphere iff the constraints on the center
// along its circumaxis have a common interval. Keep its two tightest
// bounds as input points, so the comparisons use insphere directly.
fn facets(ids: &[usize], points: &[[f32; 3]]) -> Vec<bool> {
    use robust::{Coord3D, insphere, orient3d};
    let p: Vec<_> = ids
        .iter()
        .map(|&i| {
            let [x, y, z] = points[i].map(f64::from);
            Coord3D { x, y, z }
        })
        .collect();
    let n = p.len();
    let mut out = vec![false; n * n * n];
    let mut border = vec![false; n];
    for i in 0..n {
        for j in i + 1..n {
            'candidate: for k in j + 1..n {
                let [a, b, c] = [i, j, k].map(|v| p[v]);
                let (normal, origin) = plane([ids[i], ids[j], ids[k]], points);
                if normal == [0.; 3] {
                    continue;
                }
                let [x, y, z] = std::array::from_fn(|axis| origin[axis] + normal[axis]);
                let tip = Coord3D { x, y, z };
                let mut bounds = [None, None];
                for (l, &q) in p.iter().enumerate() {
                    if i == l || j == l || k == l {
                        continue;
                    }
                    let side = orient3d(a, b, c, q);
                    if side == 0. {
                        let circle = insphere(a, b, c, tip, q);
                        // CGAL's symbolic perturbation excludes the lexicographically
                        // greatest point of a cocircular quad from the diagonal.
                        if circle == 0. {
                            let vs = [i, j, k, l];
                            let m = (0..4)
                                .max_by(|&r, &s| {
                                    points[ids[vs[r]]]
                                        .partial_cmp(&points[ids[vs[s]]])
                                        .unwrap_or(std::cmp::Ordering::Equal)
                                })
                                .unwrap();
                            if m < 3 {
                                let [u, v, w] = [m, (m + 1) % 3, (m + 2) % 3].map(|r| p[vs[r]]);
                                if orient3d(v, w, u, tip) * orient3d(v, w, q, tip) > 0. {
                                    continue 'candidate;
                                }
                            }
                        }
                        if circle * orient3d(a, b, c, tip) > 0. {
                            continue 'candidate;
                        }
                        continue;
                    }
                    let pos = usize::from(side > 0.);
                    if let Some(v) = bounds[1 - pos]
                        && insphere(a, b, c, v, q) * side < 0.
                    {
                        continue 'candidate;
                    }
                    if bounds[pos].is_none_or(|v| insphere(a, b, c, v, q) * side > 0.) {
                        bounds[pos] = Some(q);
                    }
                }
                out[(i * n + j) * n + k] = true;
                for (a, b) in [(i, j), (j, k), (k, i)] {
                    if (a + 1) % n == b {
                        border[a] = true;
                    }
                }
            }
        }
    }
    for (i, &present) in border.iter().enumerate() {
        if present {
            continue;
        }
        for j in 0..n {
            let mut t = [i, (i + 1) % n, j];
            t.sort_unstable();
            out[(t[0] * n + t[1]) * n + t[2]] = true;
        }
    }
    out
}

#[test]
fn cocircular_diagonal_excludes_the_lexicographically_largest_point() {
    let points = [[0., 0., 0.], [2., 0., 0.], [2., 1., 0.], [0., 1., 0.]];
    let mut ids = [0, 1, 2, 3];
    for _ in 0..4 {
        let allowed = facets(&ids, &points);
        for i in 0..4 {
            let mut t = ids.iter().enumerate().filter(|&(_, v)| *v != i).map(|(k, _)| k);
            let [a, b, c] = std::array::from_fn(|_| t.next().unwrap());
            assert_eq!(allowed[(a * 4 + b) * 4 + c], i == 0 || i == 2);
        }
        ids.rotate_left(1);
    }
}
