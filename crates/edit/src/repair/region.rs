//! Coplanar nested borders in MeshRepair.cpp. Face handles survive edge
//! flips, so both the slot and the starting corner matter in the output.
use super::{Face, Mesh, hole};
use robust::{Coord, incircle, orient2d};
use std::collections::{BTreeMap, HashSet};

type Point = Coord<f64>;
const INF: usize = usize::MAX;
fn edge(f: Face, i: usize) -> (usize, usize) {
    (f[(i + 1) % 3], f[(i + 2) % 3])
}

type Link = (usize, usize);

struct Triangulation {
    faces: Vec<Face>,
    links: Vec<[Link; 3]>,
    hull: usize,
    #[cfg(test)]
    visits: usize,
}

impl Triangulation {
    fn new() -> Self {
        // Raising the initial line to dimension two leaves slots 5 and 2
        // on the free list, consumed by the next face split.
        let faces = vec![[1, INF, 2], [0, 1, 2], [INF; 3], [INF, 0, 2], [1, 0, INF], [INF; 3]];
        let links = vec![
            [(3, 1), (1, 0), (4, 1)],
            [(0, 1), (3, 0), (4, 2)],
            [(INF, INF); 3],
            [(1, 1), (0, 0), (4, 0)],
            [(3, 2), (0, 2), (1, 2)],
            [(INF, INF); 3],
        ];
        Self {
            faces,
            links,
            hull: 0,
            #[cfg(test)]
            visits: 0,
        }
    }

    fn connect(&mut self, (f, i): Link, (g, j): Link) {
        self.links[f][i] = (g, j);
        self.links[g][j] = (f, i);
    }

    fn flip(&mut self, f: usize, i: usize) {
        let (g, j) = self.links[f][i];
        let next = |k| (k + 1) % 3;
        if self.hull == f && self.faces[f][(i + 2) % 3] == INF {
            self.hull = g;
        } else if self.hull == g && self.faces[g][(j + 2) % 3] == INF {
            self.hull = f;
        }
        self.faces[f][(i + 2) % 3] = self.faces[g][j];
        self.faces[g][(j + 2) % 3] = self.faces[f][i];
        let a = self.links[f][next(i)];
        let b = self.links[g][next(j)];
        self.connect((f, i), b);
        self.connect((g, j), a);
        self.connect((f, next(i)), (g, next(j)));
    }

    fn split(&mut self, f: usize, v: usize) -> [usize; 3] {
        let [a, b, c] = self.faces[f];
        let slots = if v == 3 {
            [f, 5, 2]
        } else {
            let len = self.faces.len();
            self.faces.resize(len + 2, [INF; 3]);
            self.links.resize(len + 2, [(INF, INF); 3]);
            [f, len, len + 1]
        };
        if self.hull == f && a == INF {
            self.hull = slots[2];
        }
        let links = self.links[f];
        for (i, (slot, face)) in slots.into_iter().zip([[v, b, c], [a, v, c], [a, b, v]]).enumerate() {
            self.faces[slot] = face;
            self.connect((slot, i), links[i]);
            for (j, &other) in slots[..i].iter().enumerate() {
                self.connect((slot, j), (other, i));
            }
        }
        slots
    }

    fn locate(&mut self, xy: &[Point], p: Point, mut f: usize) -> Option<(usize, Option<usize>)> {
        let mut incoming = INF;
        for _ in 0..self.faces.len() {
            #[cfg(test)]
            {
                self.visits += 1;
            }
            let t = self.faces[f];
            if t.contains(&INF) {
                return Some((f, None));
            }
            let mut on_edge = None;
            let mut next = None;
            let order = if incoming == 2 { [1, 0, 2] } else { [2, 0, 1] };
            for i in order.into_iter().filter(|&i| i != incoming) {
                let (a, b) = edge(t, i);
                let side = orient2d(xy[a], xy[b], p);
                if side < 0. {
                    next = Some(self.links[f][i]);
                    break;
                }
                if side == 0. {
                    on_edge = Some(i);
                }
            }
            match next {
                Some(link) => (f, incoming) = link,
                None => return Some((f, on_edge)),
            }
        }
        None
    }

    fn insert(&mut self, xy: &[Point], v: usize, start: usize) -> Option<usize> {
        let p = xy[v];
        let (mut f, mut on_edge) = self.locate(xy, p, start)?;
        // Multiple visible hull edges or an insertion on an existing diagonal
        // leave different face slots depending on the starting face.
        if on_edge.is_some() || self.faces[f].contains(&INF) {
            let infinity = self.faces[self.hull].iter().position(|&k| k == INF)?;
            let boundary = self.links[self.hull][infinity].0;
            if boundary != start {
                (f, on_edge) = self.locate(xy, p, boundary)?;
            }
        }
        let outside = self.faces[f].contains(&INF);
        let mut visible = [vec![], vec![]];
        if let Some(infinity) = self.faces[f].iter().position(|&k| k == INF) {
            // From the first visible hull edge, gather the rest in both
            // directions before the split changes the hull.
            for (run, step) in visible.iter_mut().zip([2, 1]) {
                let mut next = self.links[f][(infinity + step) % 3].0;
                while next != f {
                    let i = self.faces[next].iter().position(|&k| k == INF)?;
                    let (a, b) = edge(self.faces[next], i);
                    if orient2d(xy[a], xy[b], p) <= 0. {
                        break;
                    }
                    run.push((next, (i + 3 - step) % 3));
                    next = self.links[next][(i + step) % 3].0;
                }
            }
        }
        let slots = self.split(f, v);
        for (g, i) in visible.into_iter().flatten() {
            self.flip(g, i);
        }
        if let Some(i) = on_edge {
            let (g, j) = self.links[slots[i]][i];
            self.flip(g, j);
        }
        // Walk around the new vertex, propagating illegal edges depth first.
        let mut stack = vec![];
        let mut current = f;
        let mut near = start;
        let mut set_hull = outside;
        loop {
            let i = self.faces[current].iter().position(|&k| k == v)?;
            if self.faces[current].contains(&INF) {
                if set_hull {
                    self.hull = current;
                    set_hull = false;
                }
            } else {
                near = current;
                stack.push(current);
            }
            current = self.links[current][(i + 1) % 3].0;
            if current == f {
                break;
            }
        }
        stack.reverse();
        while let Some(t) = stack.pop() {
            let i = self.faces[t].iter().position(|&k| k == v)?;
            let g = self.links[t][i].0;
            if !self.faces[g].contains(&INF) && inside(self.faces[g].map(|k| xy[k]), p) {
                self.flip(t, i);
                stack.extend([g, t]);
            }
        }
        Some(near)
    }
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

fn triangulate(xy: &[Point], tick: &mut impl FnMut() -> bool) -> Option<Triangulation> {
    if orient2d(xy[0], xy[1], xy[2]) <= 0. {
        return None;
    }
    let mut triangulation = Triangulation::new();
    let mut start = 1;
    for v in 3..xy.len() {
        if !tick() {
            return None;
        }
        start = triangulation.insert(xy, v, start)?;
    }
    Some(triangulation)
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

fn patch(rims: &[&Rim], points: &[[f32; 3]], tick: &mut impl FnMut() -> bool) -> Option<Vec<Face>> {
    let n = rims[0].normal;
    let u = unit(cross(n, if n[0].abs() < 0.9 { [1., 0., 0.] } else { [0., 1., 0.] }));
    let v = cross(n, u);
    let ids: Vec<_> = rims.iter().flat_map(|rim| rim.ids.iter().copied()).collect();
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
    let triangulation = triangulate(&xy, tick)?;
    let mut constraints = HashSet::new();
    let mut offset = 0;
    for rim in rims {
        let count = rim.ids.len();
        for i in 0..count {
            constraints.insert((offset + i, offset + (i + 1) % count));
        }
        offset += count;
    }
    // Cross each boundary by toggling parity, starting on the exterior.
    // The edge check below rejects constraints that are absent from the Delaunay mesh.
    let mut inside = vec![None; triangulation.faces.len()];
    let start = triangulation.hull;
    let mut stack = vec![start];
    inside[start] = Some(false);
    while let Some(f) = stack.pop() {
        for i in 0..3 {
            let (a, b) = edge(triangulation.faces[f], i);
            let g = triangulation.links[f][i].0;
            let odd = inside[f]? ^ (constraints.contains(&(a, b)) || constraints.contains(&(b, a)));
            match inside[g] {
                Some(previous) if previous != odd => return None,
                Some(_) => (),
                None => {
                    inside[g] = Some(odd);
                    stack.push(g);
                }
            }
        }
    }
    let mut patch = Vec::new();
    // Require all directed constraints and exactly paired interior edges.
    let mut edges = HashSet::new();
    for (f, odd) in triangulation.faces.into_iter().zip(inside) {
        if odd != Some(true) || f.contains(&INF) {
            continue;
        }
        let f = f.map(|i| ids[i]);
        patch.push(f);
        for i in 0..3 {
            let (a, b) = edge(f, i);
            if !edges.remove(&(b, a)) && !edges.insert((a, b)) {
                return None;
            }
        }
    }
    for rim in rims {
        for (i, &a) in rim.ids.iter().enumerate() {
            if !edges.remove(&(a, rim.ids[(i + 1) % rim.ids.len()])) {
                return None;
            }
        }
    }
    edges.is_empty().then_some(patch)
}

pub(super) struct FilledRegion {
    pub mesh: Mesh,
    pub rims: usize,
    // Face IDs of each patch, in emission order. Projection certifies
    // that triangles from the same patch meet only at shared edges or vertices.
    pub patches: Vec<std::ops::Range<usize>>,
}

pub(super) fn fill(
    mesh: &Mesh,
    tolerance: f64,
    progress: &mut impl FnMut(usize, usize) -> bool,
) -> Result<Option<FilledRegion>, &'static str> {
    let points = mesh.vertices();
    let mut border = vec![];
    let mut directed = HashSet::new();
    for (&face, adj) in mesh.indices().iter().zip(mesh.face_neighbors()) {
        for i in 0..3 {
            let e = (face[i], face[(i + 1) % 3]);
            if !directed.insert(e) {
                return Ok(None);
            }
            if adj[i].is_none() {
                border.push(e);
            }
        }
    }
    let Ok(cycles) = hole::cycles(&border) else {
        return Ok(None);
    };
    if cycles.len() < 2 {
        return Ok(None);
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
    let mut parents: Vec<_> = (0..rims.len()).collect();
    let mut grouped = vec![false; rims.len()];
    for (i, a) in rims.iter().enumerate() {
        for (j, b) in rims.iter().enumerate() {
            if i == j
                || dot(a.normal, b.normal) > -0.99
                || !(0..3).all(|k| a.lo[k] <= b.lo[k] + tolerance && a.hi[k] >= b.hi[k] - tolerance)
                || !b.ids.iter().all(|&k| (dot(a.normal, points[k].map(f64::from)) - a.offset).abs() <= tolerance)
            {
                continue;
            }
            let x = super::root(&mut parents, i);
            let y = super::root(&mut parents, j);
            parents[x.max(y)] = x.min(y);
            grouped[i] = true;
            grouped[j] = true;
        }
    }
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (i, rim) in rims.iter().enumerate() {
        if grouped[i] {
            groups.entry(super::root(&mut parents, i)).or_default().push(rim);
        }
    }
    let total: usize = groups.values().flatten().map(|rim| rim.ids.len()).sum();
    let mut processed = 0;
    let mut filled = 0;
    let mut patches = vec![];
    let mut faces = mesh.indices().to_vec();
    for mut group in groups.into_values() {
        let extent = |rim: &Rim| (0..3).map(|k| rim.hi[k] - rim.lo[k]).sum::<f64>();
        group.sort_by(|a, b| extent(b).total_cmp(&extent(a)));
        let mut cancelled = false;
        let result = patch(&group, points, &mut || {
            if processed % 64 == 0 {
                cancelled = !progress(30 + 29 * processed / total, 100);
            }
            processed += 1;
            !cancelled
        });
        if cancelled {
            return Err("repair cancelled");
        }
        if let Some(patch) = result {
            patches.push(faces.len()..faces.len() + patch.len());
            faces.extend(patch);
            filled += group.len();
        }
    }
    Ok(if filled == 0 {
        None
    } else {
        Mesh::new(points.to_vec(), faces).ok().map(|mesh| FilledRegion { mesh, rims: filled, patches })
    })
}

#[test]
fn concentric_rims_locate_by_visiting_nearby_faces() {
    let segments = 256;
    let xy: Vec<_> = [10., 7.]
        .into_iter()
        .flat_map(|radius| {
            (0..segments).map(move |i| {
                let angle = std::f64::consts::TAU * f64::from(i) / f64::from(segments);
                Coord { x: f64::from((radius * angle.cos()) as f32), y: f64::from((radius * angle.sin()) as f32) }
            })
        })
        .collect();
    let triangulation = triangulate(&xy, &mut || true).unwrap();
    assert!(triangulation.visits < 16 * xy.len(), "visited {} faces", triangulation.visits);
    for (f, links) in triangulation.links.iter().enumerate() {
        for (i, &(g, j)) in links.iter().enumerate() {
            let (a, b) = edge(triangulation.faces[f], i);
            assert_eq!(edge(triangulation.faces[g], j), (b, a));
            assert_eq!(triangulation.links[g][j], (f, i));
        }
    }
}
