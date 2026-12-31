//! TriangleMesh.cpp its_convex_hull. Follow Qhull's 3D initial simplex,
//! outside sets and breadth-first horizon order. Facets list newest vertex first.
use crate::{Face, IndexedTriangleSet, cross, sub};
use orca_geometry::{Vec3d, Vec3f};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HullMergeRequired;

fn minus(a: Vec3d, b: Vec3d) -> Vec3d {
    std::array::from_fn(|i| a[i] - b[i])
}
fn normal([a, b, c]: Vec3d, [x, y, z]: Vec3d) -> Vec3d {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}
fn dot(a: Vec3d, b: Vec3d) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

struct Facet {
    ids: Face,
    n: Vec3d,
    offset: f64,
    outside: Vec<usize>,
    active: bool,
    ridges: Vec<[usize; 2]>,
    merged: bool,
    had_ridges: bool,
}
impl Facet {
    fn new(ids: Face, pts: &[Vec3d], inside: Vec3d) -> Self {
        let [a, b, c] = ids.map(|i| pts[i]);
        let n = normal(minus(b, a), minus(c, a));
        let len = dot(n, n).sqrt().copysign(-dot(n, minus(inside, a)));
        let n = n.map(|v| v / len);
        Self {
            ids,
            n,
            offset: -dot(a, n),
            outside: vec![],
            active: true,
            ridges: vec![],
            merged: false,
            had_ridges: false,
        }
    }
    fn distance(&self, [x, y, z]: Vec3d) -> f64 {
        self.offset + x * self.n[0] + y * self.n[1] + z * self.n[2]
    }
    fn edges(&self) -> Vec<[usize; 2]> {
        if self.merged {
            return self.ridges.clone();
        }
        let [a, b, c] = self.ids;
        vec![[b, c], [a, c], [a, b]]
    }
    fn assign(&mut self, p: usize, pts: &[Vec3d]) {
        let n = self.outside.len();
        if let Some(&best) = self.outside.last() {
            let farther = self.distance(pts[p]) > self.distance(pts[best]);
            if !farther {
                self.outside.insert(n - 1, p);
                return;
            }
        }
        self.outside.push(p);
    }
}

fn simplex(pts: &[Vec3d]) -> Option<([usize; 4], f64)> {
    if pts.len() < 4 {
        return None;
    }
    let mut extrema = [0; 6];
    let mut sum = [0.; 3];
    let mut max_coord = 0f64;
    for j in 0..3 {
        let [mut lo, mut hi] = [0; 2];
        for (i, p) in pts.iter().enumerate() {
            if p[j] < pts[lo][j] {
                lo = i;
            }
            if p[j] > pts[hi][j] {
                hi = i;
            }
        }
        extrema[2 * j] = lo;
        extrema[2 * j + 1] = hi;
        let magnitude = pts[lo][j].abs().max(pts[hi][j].abs());
        max_coord = max_coord.max(magnitude);
        sum[j] = if j == 0 { magnitude } else { sum[j - 1] + magnitude };
    }
    if extrema[0] == extrema[1] {
        return None;
    }
    let mut ids = [extrema[0], extrema[1], 0, 0];
    let mut previous = pts[ids[1]][0] - pts[ids[0]][0];
    let width = (0..3).map(|j| pts[extrema[2 * j + 1]][j] - pts[extrema[2 * j]][j]).fold(0f64, f64::max);
    for dim in 2..4 {
        let target = previous * width;
        let near = 10. * (80. * sum[dim - 1] * f64::EPSILON);
        let mut best = -1.;
        for group in [&extrema[..], &[][..]] {
            let count = if group.is_empty() { pts.len() } else { group.len() };
            for j in 0..count {
                let i = group.get(j).copied().unwrap_or(j);
                if ids[..dim].contains(&i) {
                    continue;
                }
                let [a, b, c, _] = ids.map(|k| minus(pts[k], pts[i]));
                let det = if dim == 2 {
                    a[0] * b[1] - a[1] * b[0]
                } else {
                    a[0] * (b[1] * c[2] - b[2] * c[1]) - b[0] * (a[1] * c[2] - a[2] * c[1])
                        + c[0] * (a[1] * b[2] - a[2] * b[1])
                }
                .abs();
                if det > best {
                    ids[dim] = i;
                    best = det;
                    if group.is_empty() && best >= near && best > 0.01 * target {
                        break;
                    }
                }
            }
            if best >= near && best / target >= 0.001 {
                break;
            }
        }
        previous = best;
        if best <= 0. {
            return None;
        }
    }
    let round = f64::EPSILON * (3. * (3f64.sqrt() * max_coord).min(sum[2]) * 1.01 + max_coord);
    ids.reverse();
    Some((ids, round))
}

// On a simplicial hull, the two incident faces share the same ordered edge.
// XOR permits removing one incidence before adding its replacement.
#[derive(Default)]
struct Hull {
    faces: Vec<Facet>,
    incidence: HashMap<[usize; 2], usize>,
}
impl Hull {
    fn register(&mut self, i: usize) {
        for edge in self.faces[i].edges() {
            *self.incidence.entry(edge).or_default() ^= i;
        }
    }
    fn append(&mut self, f: Facet) {
        self.faces.push(f);
        self.register(self.faces.len() - 1);
    }
    fn neighbors(&self, i: usize) -> Vec<usize> {
        self.faces[i].edges().into_iter().map(|edge| self.incidence[&edge] ^ i).collect()
    }
    fn make_ridges(&mut self, i: usize) {
        for edge in self.faces[i].edges() {
            if !self.faces[i].ridges.contains(&edge) {
                let j = self.incidence[&edge] ^ i;
                self.faces[i].had_ridges = true;
                self.faces[j].had_ridges = true;
                self.faces[i].ridges.push(edge);
                self.faces[j].ridges.push(edge);
            }
        }
    }
    fn merge(&mut self, i: usize, j: usize) -> Result<(), HullMergeRequired> {
        self.make_ridges(i);
        self.make_ridges(j);
        self.register(i);
        self.register(j);
        let [new, old] = self.faces.get_disjoint_mut([i, j]).map_err(|_| HullMergeRequired)?;
        new.active = false;
        old.active = false;

        let mut ridges = std::mem::take(&mut old.ridges);
        if !new.ridges.iter().any(|r| ridges.contains(r)) {
            return Err(HullMergeRequired);
        }
        let mut k = 0;
        while k < new.ridges.len() {
            let edge = new.ridges[k];
            if let Some(index) = ridges.iter().position(|&r| r == edge) {
                ridges.swap_remove(index);
                new.ridges.swap_remove(k);
            } else {
                ridges.push(edge);
                k += 1;
            }
        }
        let merged = Facet {
            ids: new.ids,
            n: old.n,
            offset: old.offset,
            active: true,
            merged: true,
            had_ridges: true,
            ridges,
            outside: std::mem::take(&mut old.outside),
        };
        self.append(merged);
        Ok(())
    }
    fn assign(&mut self, p: usize, pts: &[Vec3d], first: usize, mut seed: usize, round: f64, scan: &mut bool) {
        while !*scan {
            let d = self.faces[seed].distance(pts[p]);
            if d >= 4. * round {
                self.faces[seed].assign(p, pts);
                return;
            }
            if let Some(j) =
                self.neighbors(seed).into_iter().find(|&j| j >= first && self.faces[j].distance(pts[p]) > d)
            {
                seed = j;
            } else {
                let signs = self.faces[first].n.map(|x| x > 0.);
                if d >= -round || self.faces[first..].iter().all(|f| f.n.map(|x| x > 0.) == signs) {
                    return;
                }
                *scan = true;
            }
        }
        let threshold = 8. * round;
        // qh_findbestnew wraps once, beginning with the replacement facet.
        if let Some(i) = (seed..self.faces.len())
            .chain(first..seed)
            .find(|&i| self.faces[i].active && self.faces[i].distance(pts[p]) >= threshold)
        {
            self.faces[i].assign(p, pts);
        }
    }
}
impl crate::TriangleMesh {
    pub fn convex_hull_3d(&self) -> Result<Self, HullMergeRequired> {
        its_convex_hull(self.its.vertices()).map(Self::new)
    }
}
pub fn its_convex_hull(points: &[Vec3f]) -> Result<IndexedTriangleSet, HullMergeRequired> {
    let pts: Vec<_> = points.iter().map(|p| p.map(f64::from)).collect();
    // Qhull reports an error for such points, and the original answers that with an empty hull.
    if pts.iter().flatten().any(|v| !v.is_finite()) {
        return Ok(IndexedTriangleSet::default());
    }
    let Some((ids, round)) = simplex(&pts) else {
        return Ok(IndexedTriangleSet::default());
    };
    let inside = std::array::from_fn(|i| ids.iter().map(|&j| pts[j][i]).sum::<f64>() / 4.);
    let mut hull = Hull::default();
    for i in 0..4 {
        let mut ids = ids.to_vec();
        ids.remove(i);
        hull.append(Facet::new(ids.try_into().unwrap(), &pts, inside));
    }
    // "Initial simplex is flat", an error in Qhull.
    if hull.faces.iter().any(|f| f.distance(inside) > -round) {
        return Ok(IndexedTriangleSet::default());
    }
    for (i, &p) in pts.iter().enumerate() {
        if ids.contains(&i) {
            continue;
        }
        if let Some(f) = hull.faces.iter_mut().find(|f| f.distance(p) >= 8. * round) {
            f.assign(i, &pts);
        }
    }
    let mut start = 0;
    let mut far = 0.;
    for (i, f) in hull.faces.iter().enumerate() {
        if let Some(&p) = f.outside.last() {
            let d = f.distance(pts[p]);
            if d > far {
                far = d;
                start = i;
            }
        }
    }
    let mut initial = true;
    let mut merge_count = 0;
    while start < hull.faces.len() {
        let f = &mut hull.faces[start];
        if !f.active || f.outside.is_empty() {
            start += 1;
            continue;
        }
        let apex = f.outside.pop().unwrap();

        f.active = false;
        let mut visible = vec![start];
        if initial {
            initial = false;
            start = 0;
        }
        let mut j = 0;
        while j < visible.len() {
            for k in hull.neighbors(visible[j]) {
                let neighbor = &mut hull.faces[k];
                if !neighbor.active {
                    continue;
                }
                let d = neighbor.distance(pts[apex]);
                if d > 2. * round {
                    neighbor.active = false;
                    visible.push(k);
                }
            }
            j += 1;
        }
        let first = hull.faces.len();
        let mut pending = vec![];
        let mut cone = vec![];
        let mut merges = vec![];
        // Qhull carries newfacet2 across visible faces that have never owned ridges.
        let mut ridge_seed = None;
        for &i in &visible {
            if hull.faces[i].had_ridges {
                ridge_seed = None;
            }
            let mut seed = None;
            let ridges = hull.faces[i].ridges.clone();
            let edges = hull.faces[i].edges();
            for &edge in ridges.iter().chain(edges.iter().filter(|e| !ridges.contains(e))) {
                let k = hull.incidence[&edge] ^ i;
                if !hull.faces[k].active {
                    continue;
                }
                let next = first + cone.len();
                if ridges.contains(&edge) {
                    ridge_seed = Some(next);
                } else {
                    seed = Some(next);
                }
                let [a, b] = edge;
                let mut f = Facet::new([apex, a, b], &pts, inside);
                if hull.faces[k].merged {
                    f.had_ridges = true;
                    f.ridges.push(edge);
                } else if let Some(r) = hull.faces[k].ridges.iter().position(|&r| r == edge) {
                    hull.faces[k].ridges.swap_remove(r);
                }
                if hull.faces[k].distance(pts[apex]) >= -2. * round {
                    merges.push((next, k));
                }
                cone.push(f);
            }
            pending.push((std::mem::take(&mut hull.faces[i].outside), ridge_seed.or(seed).unwrap_or(first)));
        }
        // Every facet faces the point, which only rounding can do. Also an error in Qhull.
        if cone.is_empty() {
            return Ok(IndexedTriangleSet::default());
        }
        for i in visible {
            hull.register(i);
        }
        for face in cone {
            hull.append(face);
        }
        merge_count += merges.len();
        let mut scan = !merges.is_empty() || merge_count > 50;
        let mut replacements = HashMap::new();
        for (i, old) in merges {
            let j = replacements.get(&old).copied().unwrap_or(old);
            let replacement = hull.faces.len();
            for (_, seed) in &mut pending {
                if *seed == i || *seed == j {
                    *seed = replacement;
                }
            }
            hull.merge(i, j)?;
            replacements.insert(old, replacement);
        }
        // qh_getmergeset_initial also checks adjacent cone facets against
        // each other's centrum, after merging the coplanar horizon.
        let end = hull.faces.len();
        for i in first..end {
            if !hull.faces[i].active || hull.faces[i].merged {
                continue;
            }
            for j in hull.neighbors(i) {
                if j >= first && j < i && !hull.faces[j].merged {
                    continue;
                }
                let a = &hull.faces[i];
                let b = &hull.faces[j];
                let dist = |a: &Facet, b: &Facet| a.ids.iter().map(|&v| b.distance(pts[v]).abs()).fold(0f64, f64::max);
                let ab = dist(a, b);
                let ba = if b.merged { f64::INFINITY } else { dist(b, a) };
                if !hull.faces[j].outside.is_empty() {
                    continue;
                }
                let center = |f: &Facet| {
                    let center = std::array::from_fn(|k| f.ids.iter().map(|&id| pts[id][k]).sum::<f64>() / 3.);
                    let d = f.distance(center);
                    std::array::from_fn(|k| center[k] - d * f.n[k])
                };
                if b.distance(center(a)) < -2. * round && (b.merged || a.distance(center(b)) < -2. * round) {
                    continue;
                }
                let (from, to) = if ab <= ba { (i, j) } else { (j, i) };
                for (_, seed) in &mut pending {
                    if *seed == from || *seed == to {
                        *seed = hull.faces.len();
                    }
                }
                hull.merge(from, to)?;
                hull.faces.last_mut().unwrap().ids[0] = apex;
                scan = true;
                merge_count += 1;
                break;
            }
        }
        // Two merged faces sharing consecutive ridges no longer need their
        // common middle vertex. Rename it to the apex before Qt fan output.
        for i in first..hull.faces.len() {
            if !hull.faces[i].active || !hull.faces[i].merged {
                continue;
            }
            for edge in hull.faces[i].ridges.clone() {
                if edge[0] != apex || !hull.faces[i].ridges.contains(&edge) {
                    continue;
                }
                let j = hull.incidence[&edge] ^ i;
                let mid = edge[1];
                if let Some(&other) = hull.faces[i]
                    .ridges
                    .iter()
                    .find(|&&r| r != edge && r.contains(&mid) && hull.faces[j].ridges.contains(&r))
                {
                    let end = if other[0] == mid { other[1] } else { other[0] };
                    for id in [i, j] {
                        hull.register(id);
                        let ridges = &mut hull.faces[id].ridges;
                        let idx = ridges.iter().position(|&r| r == edge).ok_or(HullMergeRequired)?;
                        ridges.swap_remove(idx);
                        *ridges.iter_mut().find(|r| **r == other).unwrap() = [apex, end];
                        hull.register(id);
                    }
                }
            }
        }
        for (outside, seed) in pending {
            for p in outside {
                hull.assign(p, &pts, first, seed, round, &mut scan);
            }
        }
    }
    let mut lookup = vec![None; points.len()];
    let mut vertices = vec![];
    let mut faces = vec![];
    let active = || hull.faces.iter().filter(|f| f.active);
    let simple = active().filter(|f| !f.merged).map(|f| (f.ids, f.n));
    let merged = active().filter(|f| f.merged).flat_map(|f| {
        let apex = f.ids[0];
        f.ridges.iter().filter(move |edge| !edge.contains(&apex)).map(move |&[a, b]| ([apex, a, b], f.n))
    });
    for (ids, n) in simple.chain(merged) {
        let mut face = ids.map(|i| {
            *lookup[i].get_or_insert_with(|| {
                vertices.push(points[i]);
                vertices.len() - 1
            })
        });
        let [a, b, c] = ids.map(|i| points[i]);
        if dot(cross(sub(b, a), sub(c, b)).map(f64::from), n) < 0. {
            face.swap(1, 2);
        }
        faces.push(face);
    }
    Ok(IndexedTriangleSet::new(vertices, faces).unwrap())
}
