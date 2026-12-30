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
    let (mut n, p) = plane([ids[0], ids[1], ids[2]], points);
    let Some(first) = n.iter().find(|&&x| x != 0.) else {
        return false;
    };
    if *first < 0. {
        n = n.map(|x| -x);
    }
    let [x, y, z] = n;
    let u = if z.abs() >= y.abs() { [z, 0., -x] } else { [y, -x, 0.] };
    let v = cross(n, u);
    let norm = |a: V| a[0].hypot(a[1]).hypot(a[2]);
    let (length_u, length_v) = (norm(u), norm(v));
    let mut xy = vec![];
    for &id in ids {
        let q = sub(points[id].map(f64::from), p);
        if dot(n, q) != 0. {
            return false;
        }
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
    let mut table = vec![vec![None; n]; n];
    if planar(&ids, points, &mut table) {
        let mut out = Vec::new();
        emit(0, n - 1, &table, &ids, &mut out);
        return Ok(out);
    }
    for i in 0..n - 1 {
        table[i][i + 1] = Some(Patch::default());
    }
    for span in 2..n {
        for i in 0..n - span {
            let k = i + span;
            if span < n - 1 && edges.contains_key(&(ids[i], ids[k])) {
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
                    angle = angle.max(fold([ids[a], ids[b], ids[c], other].map(|v| points[v].map(f64::from))));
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
    emit(0, n - 1, &table, &ids, &mut out);
    Ok(out)
}
