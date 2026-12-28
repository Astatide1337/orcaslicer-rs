use super::{
    Face, Hit, IndexedTriangleSet, MeshSlicingParams, Polygon, Segment, Vec3f, connect,
    slice_facet, transform_vertices,
};
use crate::{Neighbors, cross, normalized, sub};
#[derive(Default, Debug)]
pub struct Slabs {
    pub top: Vec<Vec<Polygon>>,
    pub bottom: Vec<Vec<Polygon>>,
    pub vertical_points: Vec<(Vec3f, Vec3f)>,
}
fn edge_ids(mesh: &IndexedTriangleSet, neighbors: &[Neighbors]) -> (Vec<Face>, usize) {
    let mut ids = vec![[0; 3]; neighbors.len()];
    let mut count = 0;
    for (i, row) in neighbors.iter().enumerate() {
        for (j, &n) in row.iter().enumerate() {
            if let Some(n) = n {
                if n <= i {
                    continue;
                }
                let f = mesh.indices[i];
                let g = mesh.indices[n];
                if let Some(k) = (0..3).find(|&k| g[k] == f[(j + 1) % 3] && g[(k + 1) % 3] == f[j])
                {
                    ids[n][k] = count
                }
            }
            ids[i][j] = count;
            count += 1
        }
    }
    (ids, count)
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Both,
    Top,
    Bottom,
}
fn key([a, b]: Segment) -> impl Ord {
    (a.edge, b.edge, a.vertex, b.vertex, a.p, b.p)
}
fn turn(mut line: Segment, reverse: bool) -> Segment {
    if reverse {
        line.reverse()
    }
    line
}
fn offset(mut h: Hit, count: usize) -> Hit {
    h.edge = h.edge.map(|e| e + count);
    h
}
struct Projection<'a> {
    vertices: &'a [Vec3f],
    faces: &'a [Face],
    neighbors: &'a [Neighbors],
    ids: &'a [Face],
    count: usize,
    zs: &'a [f32],
    orientation: Vec<i8>,
}
impl Projection<'_> {
    fn project(&self, top: bool) -> Vec<Vec<Polygon>> {
        let zs = self.zs;
        let n = zs.len();
        let mut at = vec![Vec::new(); n];
        let mut between = vec![Vec::new(); n];
        let accepts =
            |i: usize| self.orientation[i] == if top { 1 } else { -1 } || self.orientation[i] == 2;
        for (i, &f) in self.faces.iter().enumerate() {
            if !accepts(i) {
                continue;
            }
            let ns = self.neighbors[i].map(|o| o.filter(|&j| accepts(j)));
            let ids = self.ids[i];
            let v = f.map(|j| self.vertices[j]);
            let hits = std::array::from_fn::<_, 3, _>(|j| Hit::vertex(f[j], v[j]));
            let [a, b, c] = v.map(|p| p[2]);
            let min = a.min(b.min(c));
            let max = a.max(b.max(c));
            let lo = zs.partition_point(|&z| z < min);
            let hi = zs.partition_point(|&z| z <= max);
            if min == max && lo < hi {
                let pos = lo + usize::from(!top);
                if pos < n {
                    for j in 0..3 {
                        if ns[j].is_none() {
                            at[pos].push((
                                [hits[j], hits[(j + 1) % 3]],
                                if top { Side::Bottom } else { Side::Top },
                            ))
                        }
                    }
                }
                continue;
            }
            let low = if min == b {
                1
            } else if min == c {
                2
            } else {
                0
            };
            let mut prev: Option<Segment> = None;
            for t in lo..=hi {
                let mut line = None;
                if t < hi {
                    let z = zs[t];
                    if let Some(j) = (0..3).find(|&j| v[j][2] == z && v[(j + 1) % 3][2] == z) {
                        let upper = v[(j + 2) % 3][2] < z;
                        let mut side = if upper { Side::Top } else { Side::Bottom };
                        let include = if ns[j].is_some() {
                            side = Side::Both;
                            upper
                        } else {
                            true
                        };
                        if include {
                            at[t].push((turn([hits[j], hits[(j + 1) % 3]], upper == top), side))
                        }
                    } else {
                        line = slice_facet(z, v, f, ids, low);
                        if let Some(s) = line {
                            at[t].push((turn(s, !top), Side::Both))
                        }
                    }
                }
                if (top && t > 0) || (!top && t < n) {
                    let slab = t - usize::from(top);
                    for j in 0..3 {
                        if ns[j].is_some() {
                            continue;
                        }
                        let k = (j + 1) % 3;
                        let up = v[k][2] > v[j][2];
                        let intersect = |s: Option<Segment>| {
                            s.and_then(|pair| pair.into_iter().find(|h| h.edge == Some(ids[j])))
                        };
                        let start = intersect(prev);
                        let end = intersect(line);
                        if start.is_some() || end.is_some() {
                            let x = start.unwrap_or(hits[if up { j } else { k }]);
                            let y = end
                                .map(|h| offset(h, self.count))
                                .unwrap_or(hits[if up { k } else { j }]);
                            between[slab].push(turn([x, y], top != up))
                        } else if (t == hi || v[j][2] < zs[t] || v[k][2] < zs[t])
                            && (t == lo || v[j][2] > zs[t - 1] || v[k][2] > zs[t - 1])
                        {
                            between[slab].push(turn([hits[j], hits[k]], !top))
                        }
                    }
                }
                prev = line
            }
        }
        for a in &mut at {
            a.sort_unstable_by_key(|&(s, side)| (key(s), side))
        }
        between
            .into_iter()
            .enumerate()
            .map(|(i, mut middle)| {
                middle.sort_unstable_by_key(|&s| key(s));
                let mut lines = Vec::new();
                if top || i > 0 {
                    for &(s, side) in &at[i - usize::from(!top)] {
                        if side != Side::Top {
                            lines.push(s)
                        }
                    }
                }
                lines.append(&mut middle);
                if !top || i + 1 < n {
                    for &(s, side) in &at[i + usize::from(top)] {
                        if side != Side::Bottom {
                            lines.push(turn(s, true).map(|h| offset(h, self.count)))
                        }
                    }
                }
                connect(&lines, &[]).0
            })
            .collect()
    }
}
/// Project upward and downward facets onto the sorted slab boundaries.
pub fn slice_mesh_slabs(mesh: &IndexedTriangleSet, zs: &[f32], params: MeshSlicingParams) -> Slabs {
    let vertices = transform_vertices(mesh, params, false);
    let neighbors = mesh.face_neighbors();
    let (ids, count) = edge_ids(mesh, &neighbors);
    let [[a, b, c, _], [d, e, f, _], [g, h, i, _]] = params.trafo.matrix;
    let mirror = if a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g) < 0. {
        -1
    } else {
        1
    };
    let mut vertical_points = Vec::new();
    let orientation = mesh
        .indices
        .iter()
        .map(|face| {
            let [a, b, c] = face.map(|j| vertices[j]);
            let [p, q, r] = [a, b, c].map(|v| Hit::vertex(0, v).p);
            let u = q - p;
            let v = r - q;
            let area =
                u.x.wrapping_mul(v.y)
                    .wrapping_sub(u.y.wrapping_mul(v.x))
                    .wrapping_mul(mirror);
            if area != 0 {
                return area.signum() as i8;
            }
            if a == b || b == c || a == c {
                return 2;
            }
            vertical_points.push((
                std::array::from_fn(|j| (a[j] + b[j] + c[j]) / 3.),
                normalized(cross(sub(b, a), sub(c, a))),
            ));
            0
        })
        .collect();
    let ctx = Projection {
        vertices: &vertices,
        faces: &mesh.indices,
        neighbors: &neighbors,
        ids: &ids,
        count,
        zs,
        orientation,
    };
    Slabs {
        top: ctx.project(true),
        bottom: ctx.project(false),
        vertical_points,
    }
}
