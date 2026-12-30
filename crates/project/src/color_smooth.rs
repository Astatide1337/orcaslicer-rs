//! ColorUtils.cpp smooth_region_labels. The face pass updates in place,
//! whereas each polyline moves all of its interior vertices together.
use glam::DVec3;
use orca_geometry::KDTreeIndirect;
use orca_mesh::IndexedTriangleSet;
use std::collections::HashMap;

const BORDER: usize = usize::MAX;
type Face = [usize; 3];

fn adjacent(faces: &[Face]) -> Option<Vec<Face>> {
    let mut neighbors = vec![[BORDER; 3]; faces.len()];
    let mut edges = HashMap::new();
    for (i, f) in faces.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (f[k], f[(k + 1) % 3]);
            if a == b || edges.insert((a, b), (i, k)).is_some() {
                return None;
            }
            if let Some(&(j, l)) = edges.get(&(b, a)) {
                neighbors[i][k] = j;
                neighbors[j][l] = i;
            }
        }
    }
    Some(neighbors)
}

fn relabel(neighbors: &[Face], labels: &mut [usize]) {
    for _ in 0..20 {
        let mut changed = false;
        for (i, &[a, b, c]) in neighbors.iter().enumerate() {
            // Surface_mesh starts on the halfedge targeting the first vertex.
            let mut votes = [0; 3];
            let mut best = labels[i];
            let (mut same, mut high) = (0, 0);
            for (k, j) in [c, a, b].into_iter().filter(|&j| j != BORDER).enumerate() {
                let id = labels[j];
                votes[k] = id;
                if id == labels[i] {
                    same += 1;
                    continue;
                }
                let n = votes[..=k].iter().filter(|&&x| x == id).count();
                if n > high {
                    best = id;
                    high = n
                }
            }
            if high > same {
                labels[i] = best;
                changed = true
            }
        }
        if !changed {
            break;
        }
    }
}

// CGAL uses the first vertex of each face as its reference point. Split
// along the longest axis, testing leaves in pairs without individual boxes.
struct Projection<'a> {
    hints: &'a [[f64; 3]],
    nearest: KDTreeIndirect<'a, 3>,
    order: Vec<usize>,
    boxes: Vec<(DVec3, DVec3)>,
}
impl<'a> Projection<'a> {
    fn build(v: &[DVec3], faces: &[Face], hints: &'a [[f64; 3]]) -> Self {
        let mut tree = Self {
            hints,
            nearest: KDTreeIndirect::new(hints),
            order: (0..faces.len()).collect(),
            boxes: vec![(DVec3::ZERO, DVec3::ZERO); faces.len().next_power_of_two()],
        };
        tree.partition(1, 0, faces.len(), v, faces);
        tree
    }
    fn partition(&mut self, node: usize, first: usize, n: usize, v: &[DVec3], faces: &[Face]) {
        if n < 2 {
            return;
        }
        let order = &mut self.order[first..first + n];
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        for &id in order.iter() {
            for i in faces[id] {
                lo = lo.min(v[i]);
                hi = hi.max(v[i]);
            }
        }
        self.boxes[node] = (lo, hi);
        let span = hi - lo;
        let axis = if span.x >= span.y && span.x >= span.z {
            0
        } else if span.y >= span.z {
            1
        } else {
            2
        };
        orca_clipper2::libstdcxx_sort::nth_element_by(order, n / 2, |&a, &b| {
            v[faces[a][0]][axis].partial_cmp(&v[faces[b][0]][axis]).unwrap()
        });
        self.partition(2 * node, first, n / 2, v, faces);
        self.partition(2 * node + 1, first + n / 2, n - n / 2, v, faces);
    }
}

// CGAL constructs the plane relative to the third corner. Computing
// barycentrics directly changes which side wins near a fold.
fn triangle(p: DVec3, [a, b, c]: [DVec3; 3]) -> DVec3 {
    let normal = (a - c).cross(b - c);
    if normal == DVec3::ZERO {
        let ab = (b - a).max_element();
        let ac = (c - a).max_element();
        let bc = (c - b).max_element();
        let (x, y) = if ab > ac && ab > bc {
            (a, b)
        } else if ac >= ab && ac > bc {
            (a, c)
        } else {
            (b, c)
        };
        let d = y - x;
        if d == DVec3::ZERO {
            return x;
        }
        return x + d * (d.dot(p - x) / d.length_squared()).clamp(0., 1.);
    }
    let q = p - normal * ((normal.dot(p) - normal.dot(c)) / normal.length_squared());
    let mut outside = false;
    for (x, y) in [(a, b), (b, c), (c, a)] {
        let d = y - x;
        if d.cross(q - x).dot(normal) < 0. {
            if (q - x).dot(d) >= 0. && (q - y).dot(-d) >= 0. {
                return x + d * (d.dot(q - x) / d.length_squared());
            }
            outside = true;
        }
    }
    if !outside {
        return q;
    }
    let mut best = a;
    for x in [b, c] {
        if q.distance_squared(x) < q.distance_squared(best) {
            best = x
        }
    }
    best
}

fn project(tree: &Projection, p: DVec3, v: &[DVec3], faces: &[Face]) -> Option<DVec3> {
    let hint = tree.nearest.closest::<1>(p.to_array(), |_| true)[0]?;
    let h = DVec3::from_array(tree.hints[hint]);
    let mut best = Some(h);
    let mut limit = p.distance_squared(h);
    let mut todo = vec![(1usize, 0usize, faces.len())];
    while let Some((node, first, n)) = todo.pop() {
        if node != 1 && n >= 2 {
            let (lo, hi) = tree.boxes[node];
            if p.distance_squared(p.clamp(lo, hi)) > limit {
                continue;
            }
        }
        if n > 2 {
            todo.push((node * 2 + 1, first + n / 2, n - n / 2));
            todo.push((node * 2, first, n / 2));
        } else {
            for &i in &tree.order[first..first + n] {
                let q = triangle(p, faces[i].map(|j| v[j]));
                let d = p.distance_squared(q);
                if d <= limit {
                    best = Some(q);
                    limit = d;
                }
            }
        }
    }
    best
}

// In libstdc++ a new bucket is prepended, as is each entry within the
// bucket. A rehash reinserts in traversal order. CGAL hashes by edge id.
fn traversal(keys: &[usize]) -> Vec<usize> {
    let mut order = Vec::new();
    for count in [
        13, 29, 59, 127, 257, 541, 1109, 2357, 5087, 10273, 20753, 42043, 85229, 172933, 351061, 712697, 1447153,
        2938679, 5967347, 12117689, 24607243, 49969847,
    ] {
        let mut buckets = vec![BORDER; count];
        let mut starts = Vec::new();
        let mut links = vec![BORDER; keys.len().min(count)];
        let n = order.len();
        for i in order.drain(..).chain(n..links.len()) {
            let bucket = keys[i] % count;
            links[i] = buckets[bucket];
            if links[i] == BORDER {
                starts.push(bucket);
            }
            buckets[bucket] = i;
        }
        for b in starts.into_iter().rev() {
            let mut i = buckets[b];
            while i != BORDER {
                order.push(i);
                i = links[i];
            }
        }
        if order.len() == keys.len() {
            break;
        }
    }
    order
}

fn boundaries(v: &mut [DVec3], faces: &[Face], neighbors: &[Face], labels: &[usize], weight: f64) -> Option<()> {
    let normals: Vec<_> = faces
        .iter()
        .map(|f| {
            let [a, b, c] = f.map(|j| v[j]);
            (b - a).cross(c - a).normalize_or_zero()
        })
        .collect();
    let mut fixed = vec![false; v.len()];
    let mut links = vec![Vec::new(); v.len()];
    let mut edges = Vec::new();
    let mut keys = Vec::new();
    let mut endpoints = Vec::new();
    let mut next = 0;
    for (i, f) in faces.iter().enumerate() {
        for (k, &j) in neighbors[i].iter().enumerate() {
            if j >= i {
                next += 1;
            }
            if j == BORDER || j < i {
                continue;
            }
            let (a, b) = (f[k], f[(k + 1) % 3]);
            if normals[i].dot(normals[j]).acos().to_degrees() > 45. {
                fixed[a] = true;
                fixed[b] = true;
            }
            if labels[i] != labels[j] {
                keys.push(next - 1);
                if links[a].is_empty() {
                    endpoints.push(a)
                }
                if links[b].is_empty() {
                    endpoints.push(b)
                }
                links[a].push((b, edges.len()));
                links[b].push((a, edges.len()));
                edges.push((a, b));
            }
        }
    }
    if edges.is_empty() {
        return Some(());
    }
    // The order of branches affects projection on the mutable surface.
    // Start at the incoming border halfedge, or the last inserted face
    // on a closed fan. Advance by opposite(next(h)).
    let mut starts = vec![None; v.len()];
    for (i, f) in faces.iter().enumerate() {
        for (k, &a) in f.iter().enumerate() {
            if neighbors[i][k] == BORDER {
                starts[a] = Some((i, k, true))
            } else if !matches!(starts[a], Some((_, _, true))) {
                starts[a] = Some((i, k, false))
            }
        }
    }
    for (a, items) in links.iter_mut().enumerate() {
        if items.len() < 3 {
            continue;
        }
        let (mut i, mut k, border) = starts[a]?;
        let mut incoming = HashMap::new();
        if border {
            let mut j = i;
            let mut h = k;
            while neighbors[j][(h + 2) % 3] != BORDER {
                j = neighbors[j][(h + 2) % 3];
                h = faces[j].iter().position(|&id| id == a)?;
            }
            i = j;
            k = h;
        }
        let start = i;
        loop {
            if incoming.insert(faces[i][(k + 2) % 3], incoming.len()).is_some() {
                return None;
            }
            i = neighbors[i][k];
            if i == BORDER || i == start {
                break;
            }
            k = faces[i].iter().position(|&id| id == a)?;
        }
        items.sort_by_key(|&(b, _)| incoming.get(&b).copied());
    }
    let mut seen = vec![false; edges.len()];
    let mut lines = Vec::new();
    let ends = traversal(&endpoints)
        .into_iter()
        .map(|i| endpoints[i])
        .filter(|&a| links[a].len() != 2)
        .flat_map(|a| links[a].iter().map(move |&(b, e)| (a, b, e)));
    let loops = traversal(&keys).into_iter().map(|e| (edges[e].0, edges[e].1, e));
    for (a, mut b, e) in ends.chain(loops) {
        if seen[e] {
            continue;
        }
        seen[e] = true;
        let mut line = vec![a, b];
        while links[b].len() == 2 {
            let Some(&(next, id)) = links[b].iter().find(|&&(_, id)| !seen[id]) else { break };
            seen[id] = true;
            line.push(next);
            b = next;
        }
        if line.len() > 2 && !(a == b && fixed[a]) {
            lines.push(line)
        }
    }
    if lines.is_empty() {
        return Some(());
    }
    // The reference builds the boxes once but reads current triangle positions.
    let hints: Vec<_> = faces.iter().map(|f| v[f[0]].to_array()).collect();
    let tree = Projection::build(v, faces, &hints);
    let mut moved = Vec::new();
    for _ in 0..5 {
        for line in &lines {
            moved.clear();
            let last = line.len() - 1;
            let start = usize::from(line[0] != line[last]);
            for k in start..last {
                let i = line[k];
                if fixed[i] {
                    continue;
                }
                let prev = if k == 0 { last - 1 } else { k - 1 };
                let mid = (v[line[prev]] + v[line[k + 1]]) * 0.5;
                let p = mid * weight + v[i] * (1. - weight);
                moved.push((i, project(&tree, p, v, faces)?));
            }
            for &(i, p) in &moved {
                v[i] = p
            }
        }
    }
    for &i in lines.iter().flatten() {
        v[i] = project(&tree, v[i], v, faces)?
    }
    Some(())
}

pub fn smooth(mesh: &IndexedTriangleSet, labels: &mut [usize], level: u8) -> Option<IndexedTriangleSet> {
    let faces = mesh.indices();
    if level > 10 || labels.len() != faces.len() || mesh.vertices().iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    let neighbors = adjacent(faces)?;
    if level >= 3 {
        relabel(&neighbors, labels)
    }
    let mut v: Vec<_> = mesh.vertices().iter().map(|p| DVec3::from_array(p.map(f64::from))).collect();
    if level > 0 {
        boundaries(&mut v, faces, &neighbors, labels, f64::from(level) / 10.)?
    }
    IndexedTriangleSet::new(v.into_iter().map(|p| p.as_vec3().to_array()).collect(), faces.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn face_order_and_threshold() {
        let mesh = IndexedTriangleSet::new(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            vec![[0, 1, 2], [0, 3, 1], [1, 3, 2], [2, 3, 0]],
        )
        .unwrap();
        let mut ids = [0, 1, 2, 3];
        smooth(&mesh, &mut ids, 2).unwrap();
        assert_eq!(ids, [0, 1, 2, 3]);
        smooth(&mesh, &mut ids, 3).unwrap();
        assert_eq!(ids, [3; 4]);
    }

    #[test]
    fn uneven_boundary_matches_color_utils() {
        let mut vertices: Vec<_> = (0..9).map(|i| [(i % 3) as f32, (i / 3) as f32, 0.]).collect();
        vertices[4][0] = 1.5;
        let faces = [0, 1, 3, 4].into_iter().flat_map(|i| [[i, i + 1, i + 4], [i, i + 4, i + 3]]).collect();
        let mesh = IndexedTriangleSet::new(vertices, faces).unwrap();
        // Exact x coordinates from the pinned smooth_region, levels 0 through 10.
        for (level, bits) in [
            1069547520, 1067829911, 1066727606, 1066058153, 1065679365, 1065484288, 1065396166, 1065363408, 1065354558,
            1065353258, 1065353216,
        ]
        .into_iter()
        .enumerate()
        {
            let mut ids = [0, 0, 1, 1, 0, 0, 1, 1];
            let result = smooth(&mesh, &mut ids, level as u8).unwrap();
            assert_eq!(ids, [0, 0, 1, 1, 0, 0, 1, 1]);
            assert_eq!(result.indices(), mesh.indices());
            for (i, &p) in result.vertices().iter().enumerate() {
                assert_eq!(p, if i == 4 { [f32::from_bits(bits), 1., 0.] } else { mesh.vertices()[i] });
            }
        }
    }
}
