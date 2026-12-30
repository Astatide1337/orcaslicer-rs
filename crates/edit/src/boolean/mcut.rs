//! Closed triangle meshes, deps_src/mcut/source/{preproc,kernel,frontend}.cpp.
//! Intersection points belong to an edge and an opposite face. Both incident
//! faces reuse that descriptor, including when several seams cross one edge.
mod cdt;
use super::{BooleanOp, Mesh};
use orca_geometry::Aabb;
use robust::{Coord3D, orient3d};
use std::collections::{HashMap, HashSet, VecDeque};

type Point = [f64; 3];
type Face = [usize; 3];
type Edge = (usize, usize);
type Result<T> = std::result::Result<T, &'static str>;
const CONTACT: &str = "mcut general position violation";
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}
fn orient(a: Point, b: Point, c: Point, d: Point) -> f64 {
    let p = |[x, y, z]: Point| Coord3D { x, y, z };
    orient3d(p(a), p(b), p(c), p(d))
}
fn edges(f: &[usize]) -> impl Iterator<Item = Edge> + '_ {
    f.iter().copied().zip(f.iter().copied().cycle().skip(1))
}
fn key((a, b): Edge) -> Edge {
    (a.min(b), a.max(b))
}

pub(super) fn dispatch(
    a: &Mesh,
    b: &Mesh,
    op: BooleanOp,
    progress: &mut impl FnMut(usize, usize) -> bool,
) -> Result<Mesh> {
    let tools = b.split();
    let mut out = Mesh::default();
    for src in a.split() {
        let mut parts = vec![src];
        for tool in &tools {
            let mut next = vec![];
            for mut part in parts {
                // MeshBoolean.cpp treats a failed dispatch like an empty
                // fragment list. Cancellation still aborts the entire operation.
                let hit = match single(&part, tool, op, progress) {
                    Err("boolean cancelled") => return Err("boolean cancelled"),
                    Err(_) => None,
                    Ok(hit) => hit,
                };
                match op {
                    BooleanOp::Intersection => {
                        if let Some(m) = hit {
                            out.merge(&m)
                        }
                        next.push(part)
                    }
                    BooleanOp::Difference => {
                        if let Some(m) = hit {
                            next.extend(m.split())
                        } else {
                            next.push(part)
                        }
                    }
                    BooleanOp::Union => {
                        if let Some(m) = hit {
                            part = m
                        } else {
                            part.merge(tool)
                        }
                        next.push(part)
                    }
                }
            }
            parts = next;
        }
        if !matches!(op, BooleanOp::Intersection) {
            for part in parts {
                out.merge(&part)
            }
        }
    }
    Ok(out)
}

// hmesh.cpp reuses the oldest removed edge descriptor first. Splitting
// a source face therefore changes the descriptors of the first tool edges.
#[derive(Clone, Default)]
struct SoupEdges {
    order: HashMap<Edge, (usize, usize)>,
    free: VecDeque<usize>,
}
impl SoupEdges {
    fn add(&mut self, e: Edge) {
        let n = self.order.len();
        self.order.entry(key(e)).or_insert_with(|| (self.free.pop_front().unwrap_or(n), e.0));
    }
}
fn single(a: &Mesh, b: &Mesh, op: BooleanOp, progress: &mut impl FnMut(usize, usize) -> bool) -> Result<Option<Mesh>> {
    let mut points: Vec<_> = a.vertices().iter().chain(b.vertices()).map(|p| p.map(f64::from)).collect();
    let mut faces: Vec<_> = a.indices().iter().map(|f| f.to_vec()).collect();
    faces.extend(b.indices().iter().map(|&[x, y, z]| [y, z, x].map(|i| i + a.vertices().len()).to_vec()));
    let mut split = a.indices().len();
    let mut original = points.len();
    let (lo, hi) = b.bounds();
    let diagonal = sub(hi.map(f64::from), lo.map(f64::from));
    let scale = dot(diagonal, diagonal).sqrt() * 1e-4;
    // preproc.cpp starts a new API thread for each context. The default
    // libstdc++ engine seeded with 1 supplies 16807 to mt19937.
    let mut rng = orca_config::placeholder::Mt19937::new(16807);
    let mut source_order = SoupEdges::default();
    let mut source_boxes = vec![];
    let mut tool_boxes = vec![];
    for attempt in 0..=4 {
        points.truncate(original);
        if attempt > 0 {
            let delta: [f64; 3] = std::array::from_fn(|_| rng.real(-1., 1.) * scale);
            for (p, q) in points[a.vertices().len()..].iter_mut().zip(b.vertices()) {
                *p = std::array::from_fn(|i| f64::from(q[i]) + delta[i]);
            }
        }
        loop {
            let mut soup = source_order.clone();
            let mut owners = HashMap::new();
            for (i, f) in faces.iter().enumerate() {
                for e in edges(f) {
                    soup.add(e);
                    if owners.insert(e, i).is_some() {
                        return Err("non-manifold boolean operand");
                    }
                }
            }
            if source_order.order.is_empty() {
                for f in &faces[..split] {
                    for e in edges(f) {
                        source_order.add(e)
                    }
                }
            }
            // A missing triangle away from the seam need not prevent
            // dispatch. Only original border edges may remain unpaired.
            let border = owners.keys().filter(|&&(x, y)| !owners.contains_key(&(y, x))).copied().map(key).collect();
            update_boxes(&mut source_boxes, &faces[..split], &points, 0.);
            update_boxes(&mut tool_boxes, &faces[split..], &points, scale);
            let mut kernel = Kernel {
                points: &mut points,
                faces: &faces,
                order: &soup.order,
                paths: vec![vec![]; faces.len()],
                pierced: vec![],
                border,
                hits: HashMap::new(),
                multi: HashMap::new(),
                split,
            };
            match kernel.intersect(&source_boxes, &tool_boxes, progress) {
                Err(CONTACT) => break,
                Err(e) => return Err(e),
                Ok(()) if kernel.hits.is_empty() => return Ok(None),
                Ok(()) => {
                    // Each closed path has its own registry entries. Other
                    // paths can cross the boundary of the same pierced face.
                    let paths = kernel.cutpaths()?;
                    let pierced = |v: usize| kernel.pierced[v - original];
                    let mut floating = std::collections::BTreeMap::<_, Vec<_>>::new();
                    for path in &paths {
                        let i = pierced(path[0].0);
                        if path.iter().all(|&(x, y)| pierced(x) == i && pierced(y) == i) {
                            floating.entry(i).or_default().push(floating_ring(path, kernel.points));
                        }
                    }
                    if floating.is_empty() {
                        return kernel.seal(op, paths).map(Some);
                    }
                    // preproc.cpp processes the whole registry in face order
                    // before redispatch. Retracing midway changes descriptors
                    // and can reverse the next chord's endpoints.
                    points.truncate(original);
                    let old_split = split;
                    for (face, rings) in floating {
                        let i = if face < old_split { face } else { face + (split - old_split) };
                        let mut plane = faces[i].clone();
                        plane.rotate_left(1);
                        let project = cdt::projection(&plane, &points);
                        let mut children = vec![i];
                        for ring in rings {
                            let ring: Vec<_> = ring.into_iter().map(&project).collect();
                            // A previous chord may already cross this loop.
                            // Otherwise one convex child still contains it.
                            let Some(&child) = children
                                .iter()
                                .find(|&&j| children.len() == 1 || contains_ring(&faces[j], &points, &project, &ring))
                            else {
                                continue;
                            };
                            let new = if child < split { split } else { faces.len() };
                            partition(&mut points, &mut faces, &mut split, child, &ring, &project, &mut source_order)?;
                            children.push(new);
                        }
                    }
                    original = points.len();
                }
            }
        }
    }
    Err(CONTACT)
}

fn contains_ring(
    face: &[usize],
    points: &[Point],
    project: &impl Fn(Point) -> robust::Coord<f64>,
    ring: &[robust::Coord<f64>],
) -> bool {
    use robust::orient2d;
    let mut positive = false;
    let mut negative = false;
    for (x, y) in edges(face) {
        let (a, b) = (project(points[x]), project(points[y]));
        for &p in ring {
            let side = orient2d(a, b, p);
            positive |= side > 0.;
            negative |= side < 0.;
            if positive && negative {
                return false;
            }
        }
    }
    true
}

fn floating_ring(path: &[Edge], points: &[Point]) -> Vec<Point> {
    let mut adj = HashMap::<usize, Vec<usize>>::new();
    for &(x, y) in path {
        adj.entry(x).or_default().push(y);
        adj.entry(y).or_default().push(x)
    }
    let mut v = descriptor_order(path.iter().flat_map(|&(x, y)| [y, x]))[0];
    let mut ring = vec![];
    let mut prev = None;
    while let Some(next) = adj.remove(&v) {
        let u = if prev == Some(next[0]) { next[1] } else { next[0] };
        ring.push(points[v]);
        prev = Some(v);
        v = u;
    }
    ring
}

// preproc.cpp::partition_floating_polygons. A cutpath lying entirely
// inside one face needs a chord before the kernel can walk both sides.
fn partition(
    points: &mut Vec<Point>,
    faces: &mut Vec<Vec<usize>>,
    split: &mut usize,
    i: usize,
    ring: &[robust::Coord<f64>],
    project: &impl Fn(Point) -> robust::Coord<f64>,
    source_order: &mut SoupEdges,
) -> Result<()> {
    use robust::{Coord, orient2d};
    let original = points.len();
    if i >= *split {
        for f in &mut faces[*split..] {
            f.rotate_right(1)
        }
    }
    let f = &faces[i];
    let mid: Vec<_> = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| Coord { x: (a.x + b.x) / 2., y: (a.y + b.y) / 2. })
        .collect();
    // Keep only the longest usable chord. Visit pairs in preproc.cpp
    // order and check collinearity only when the candidate improves it.
    let mut best = None;
    for (k, &a) in mid.iter().enumerate() {
        for &b in &mid[k + 1..] {
            let distance = (a.x - b.x).powi(2) + (a.y - b.y).powi(2);
            if best.is_none_or(|(d, _, _)| distance > d)
                && f.iter()
                    .map(|&v| project(points[v]))
                    .chain(ring.iter().copied())
                    .all(|p| orient2d(a, b, p).abs() >= 1e-6)
            {
                best = Some((distance, b, a));
            }
        }
    }
    let (_, a, b) = best.ok_or("no chord for floating mcut polygon")?;

    let mut intersections = vec![];
    for (x, y) in edges(f) {
        let u = orient2d(a, b, project(points[x]));
        let v = orient2d(a, b, project(points[y]));
        if (u > 0.) != (v > 0.) {
            let (l, r) = (project(points[x]), project(points[y]));
            let den = l.x * (b.y - a.y) + r.x * (a.y - b.y) + b.x * (r.y - l.y) + a.x * (l.y - r.y);
            let num = l.x * (b.y - a.y) + a.x * (l.y - b.y) + b.x * (a.y - l.y);
            let t = num / den;
            if !(0. < t && t < 1.) {
                return Err("invalid chord intersection");
            }
            let p = std::array::from_fn(|k| points[x][k] + t * (points[y][k] - points[x][k]));
            let q = project(p);
            let d = (q.x - (a.x + b.x) / 2.).powi(2) + (q.y - (a.y + b.y) / 2.).powi(2);
            intersections.push((d, x, y, p))
        }
    }
    intersections.sort_by(|a, b| a.0.total_cmp(&b.0));
    if intersections.len() != 2 {
        return Err("invalid floating polygon chord");
    }
    let mut boundary = vec![];
    for (x, y) in edges(f) {
        boundary.push(x);
        if let Some(k) = intersections.iter().position(|e| e.1 == x && e.2 == y) {
            boundary.push(original + k)
        }
    }
    if i < *split {
        source_order.add((original, original + 1));
        for (k, &(_, x, y, _)) in intersections.iter().enumerate() {
            source_order.add((x, original + k));
            source_order.add((original + k, y))
        }
        for &(_, x, y, _) in &intersections {
            let (id, _) = source_order.order.remove(&key((x, y))).ok_or("missing partition edge")?;
            source_order.free.push_back(id);
        }
    }
    for (_, x, y, p) in intersections {
        let v = points.len();
        points.push(p);
        let j = faces.iter().position(|f| edges(f).any(|e| e == (y, x))).ok_or("missing partition neighbour")?;
        let other = &mut faces[j];
        let k = other.iter().position(|&z| z == y).ok_or("missing partition vertex")?;
        other.insert(k + 1, v);
        other.rotate_left(1);
    }

    let k = boundary.iter().position(|&z| z == original + 1).ok_or("missing chord")?;
    boundary.rotate_left(k);
    let k = boundary.iter().position(|&z| z == original).ok_or("missing chord")?;
    faces[i] = boundary[..=k].to_vec();
    let mut second = boundary[k..].to_vec();
    second.push(original + 1);
    if i < *split {
        faces.insert(*split, second);
        *split += 1;
    } else {
        faces.push(second);
        for f in &mut faces[*split..] {
            f.rotate_left(1)
        }
    }
    Ok(())
}

// libstdc++ traverses nonempty buckets in reverse creation order,
// newest descriptor first within each bucket. Rehash reinserts in
// traversal order. This affects both edge splits and patch seeds.
fn descriptor_order(keys: impl IntoIterator<Item = usize>) -> Vec<usize> {
    let mut sizes = [
        13, 29, 59, 127, 257, 541, 1109, 2357, 5087, 10273, 20753, 42043, 85229, 172933, 351061, 712697, 1447153,
        2938679, 5967347, 12117689, 24607243,
    ]
    .into_iter();
    let mut n = sizes.next().unwrap();
    let mut buckets = HashMap::<usize, Vec<usize>>::new();
    let mut order = vec![];
    let mut seen = std::collections::HashSet::new();
    fn drain(order: &mut Vec<usize>, buckets: &mut HashMap<usize, Vec<usize>>) -> Vec<usize> {
        order.drain(..).rev().flat_map(|b| buckets.remove(&b).unwrap().into_iter().rev()).collect()
    }
    for x in keys {
        if !seen.insert(x) {
            continue;
        }
        let mut old = vec![];
        if seen.len() > n {
            n = sizes.next().unwrap_or(usize::MAX);
            old = drain(&mut order, &mut buckets);
        }
        for k in old.into_iter().chain([x]) {
            let bucket = buckets.entry(k % n).or_default();
            if bucket.is_empty() {
                order.push(k % n)
            }
            bucket.push(k);
        }
    }
    drain(&mut order, &mut buckets)
}

struct Hit {
    v: usize,
    t: f64,
    inside: bool,
}
struct Kernel<'a> {
    points: &'a mut Vec<Point>,
    faces: &'a [Vec<usize>],
    order: &'a HashMap<Edge, (usize, usize)>,
    paths: Vec<Vec<Edge>>,
    pierced: Vec<usize>,
    border: HashSet<Edge>,
    hits: HashMap<Edge, Vec<Hit>>,
    multi: HashMap<usize, usize>,
    split: usize,
}

// bvh.cpp::build_oibvh resizes the existing face boxes on partition.
// A reused descriptor keeps its previous bounds. Each rebuild enlarges
// the tool boxes by the perturbation scale, even on the first dispatch.
// This changes candidate membership and hence edge descriptor order.
fn update_boxes(boxes: &mut Vec<Aabb<3>>, faces: &[Vec<usize>], points: &[Point], scale: f64) {
    if boxes.len() == faces.len() {
        return;
    }
    boxes.resize(faces.len(), Aabb { min: [f64::INFINITY; 3], max: [f64::NEG_INFINITY; 3] });
    for (bounds, face) in boxes.iter_mut().zip(faces) {
        for &v in face {
            for (k, x) in points[v].into_iter().enumerate() {
                bounds.min[k] = bounds.min[k].min(x);
                bounds.max[k] = bounds.max[k].max(x);
            }
        }
        bounds.min = bounds.min.map(|x| x - scale);
        bounds.max = bounds.max.map(|x| x + scale);
    }
}

impl Kernel<'_> {
    fn intersect(
        &mut self,
        source: &[Aabb<3>],
        tool: &[Aabb<3>],
        progress: &mut impl FnMut(usize, usize) -> bool,
    ) -> Result<()> {
        // The kernel consumes face pairs in descriptor order, independent
        // of the traversal order of the bounding volume hierarchy.
        let tools: Vec<_> = tool.iter().map(|&b| (b, std::array::from_fn(|k| (b.min[k] + b.max[k]) * 0.5))).collect();
        let tree = orca_geometry::AabbTreeIndirect::new(&tools);
        let mut candidates = vec![];
        let mut candidate = vec![false; self.faces.len()];
        let mut registry = HashMap::new();
        for (i, &Aabb { min: lo, max: hi }) in source.iter().enumerate() {
            if i % 128 == 0 && !progress(i, self.split) {
                return Err("boolean cancelled");
            }
            candidates.clear();
            tree.visit(|b| (0..3).all(|k| lo[k] <= b.max[k] && b.min[k] <= hi[k]), |j| candidates.push(j + self.split));
            candidates.sort_unstable();
            for &j in &candidates {
                candidate[i] = true;
                candidate[j] = true;
                let mut pair = vec![];
                for (s, f) in [(i, j), (j, i)] {
                    let face = &self.faces[f];
                    let a = self.points[face[1]];
                    let (b, c) = (2..face.len())
                        .map(|k| (self.points[face[k]], self.points[face[(k + 1) % face.len()]]))
                        .max_by(|&(b, c), &(u, v)| {
                            let size = |b, c| {
                                let n = cross(sub(b, a), sub(c, a));
                                dot(n, n)
                            };
                            size(b, c).total_cmp(&size(u, v))
                        })
                        .ok_or("empty face")?;
                    for edge in edges(&self.faces[s]) {
                        let (x, y) = key(edge);
                        if let Some(&v) = registry.get(&((x, y), f)) {
                            pair.push(v);
                            continue;
                        }
                        let forward = self.order[&(x, y)].1 == x;
                        let (q, r) =
                            if forward { (self.points[x], self.points[y]) } else { (self.points[y], self.points[x]) };
                        let u = orient(a, b, c, q);
                        let w = orient(a, b, c, r);
                        if (u > 0. && w > 0.) || (u < 0. && w < 0.) {
                            continue;
                        }
                        let signs: Vec<_> =
                            edges(face).map(|(l, h)| orient(q, r, self.points[l], self.points[h])).collect();
                        if signs.iter().any(|&x| x < 0.) && signs.iter().any(|&x| x > 0.) {
                            continue;
                        }
                        if u == 0. || w == 0. || signs.contains(&0.) {
                            return Err(CONTACT);
                        }
                        let mut normal = [0.; 3];
                        for k in 2..face.len() {
                            let n =
                                cross(sub(self.points[face[k]], a), sub(self.points[face[(k + 1) % face.len()]], a));
                            normal = std::array::from_fn(|k| normal[k] + n[k]);
                        }
                        let t = (dot(a, normal) - dot(q, normal)) / dot(sub(r, q), normal);
                        if !(0.0 < t && t < 1.0) {
                            return Err(CONTACT);
                        }
                        let v = self.points.len();
                        self.points.push(std::array::from_fn(|k| q[k] + t * (r[k] - q[k])));
                        self.hits.entry((x, y)).or_default().push(Hit {
                            v,
                            t: if forward { t } else { 1. - t },
                            inside: (u > 0.) == forward,
                        });
                        registry.insert(((x, y), f), v);
                        pair.push(v);
                    }
                }
                match pair[..] {
                    [] => (),
                    [x, y] => {
                        self.paths[i].push((x, y));
                        self.paths[j].push((x, y));
                    }
                    _ => return Err(CONTACT),
                }
            }
        }
        if registry.is_empty() {
            return Ok(());
        }
        let descriptors = descriptor_order(
            self.faces
                .iter()
                .enumerate()
                .filter(|(i, _)| candidate[*i])
                .flat_map(|(_, f)| edges(f))
                .map(|e| self.order[&key(e)].0),
        );
        let mut by_edge = HashMap::<usize, Vec<_>>::new();
        for ((e, f), v) in registry {
            by_edge.entry(self.order[&e].0).or_default().push((f, v))
        }
        let hit_order = descriptor_order(descriptors.iter().copied().filter(|k| by_edge.contains_key(k)));
        let multiple = descriptor_order(hit_order.into_iter().filter(|k| by_edge[k].len() > 1));
        self.multi = descriptor_order(multiple).into_iter().enumerate().map(|(i, k)| (k, i)).collect();
        let mut remap = HashMap::new();
        let base = self.points.len() - by_edge.values().map(Vec::len).sum::<usize>();
        let coords = self.points.split_off(base);
        for e in descriptors {
            if let Some(list) = by_edge.get_mut(&e) {
                list.sort_unstable();
                for &(f, v) in list.iter() {
                    self.pierced.push(f);
                    remap.insert(v, self.points.len());
                    self.points.push(coords[v - base]);
                }
            }
        }
        for (x, y) in self.paths.iter_mut().flatten() {
            (*x, *y) = key((remap[x], remap[y]))
        }
        for hits in self.hits.values_mut() {
            for hit in hits.iter_mut() {
                hit.v = remap[&hit.v]
            }
            hits.sort_by(|a, b| a.t.total_cmp(&b.t))
        }
        Ok(())
    }

    // Trace each child polygon starting with an unused exterior halfedge.
    // On reaching a seam follow its interior halfedges until the next
    // boundary hit. The two directions of a seam belong to opposite sides.
    fn trace(&self, i: usize) -> Result<Vec<Polygon>> {
        let f = &self.faces[i];
        if self.paths[i].is_empty() {
            return Ok(vec![Polygon { ring: f.to_vec(), inside: None }]);
        }
        let mut boundary = vec![];
        let mut sides = HashMap::new();
        for (x, y) in edges(f) {
            boundary.push(x);
            if let Some(hits) = self.hits.get(&key((x, y))) {
                for j in 0..hits.len() {
                    let hit = &hits[if x < y { j } else { hits.len() - 1 - j }];
                    sides.insert(*boundary.last().unwrap(), hit.inside == (x < y));
                    boundary.push(hit.v);
                    sides.insert(hit.v, hit.inside != (x < y));
                }
            }
        }
        // kernel.cpp partitions the incident edge list with boundary
        // edges first. The last ordinary soup edge replaces the first
        // interior edge. A split edge starts at its original vertex.
        let mut incident = vec![None; self.paths[i].len()];
        let mut sorted: Vec<_> = edges(f).collect();
        sorted.sort_by_key(|&e| {
            let k = key(e);
            let id = self.order[&k].0;
            (!self.multi.contains_key(&id), self.multi.get(&id).copied().unwrap_or(id))
        });
        for (x, y) in sorted {
            let k = key((x, y));
            let mut chain = vec![Some(x)];
            if let Some(hits) = self.hits.get(&k) {
                for j in 0..hits.len() - 1 {
                    chain.push(Some(hits[if x < y { j } else { hits.len() - 1 - j }].v));
                }
                // An intersection-to-original halfedge cannot start the walk.
                chain.push(None);
                if self.order[&k].1 == x {
                    chain.reverse()
                }
            }
            incident.extend(chain);
        }
        let m = self.paths[i].len();
        let n = incident.len();
        for k in 0..m.min(n - m) {
            incident.swap(k, n - 1 - k)
        }
        let first = incident.into_iter().take(n - m).flatten().next().ok_or("missing boundary")?;
        let offset = boundary.iter().position(|&x| x == first).ok_or("invalid boundary")?;
        boundary.rotate_left(offset);
        let mut path: HashMap<usize, Vec<usize>> = HashMap::new();
        for &(x, y) in &self.paths[i] {
            path.entry(x).or_default().push(y);
            path.entry(y).or_default().push(x);
        }
        let mut exterior: HashMap<_, _> = edges(&boundary).collect();
        let mut remaining = 2 * self.paths[i].len();
        let mut polys = vec![];
        for start in boundary {
            if !exterior.contains_key(&start) {
                continue;
            }
            let mut ring = vec![];
            let mut x = start;
            let mut inside = None;
            loop {
                ring.push(x);
                if let Some(&s) = sides.get(&x) {
                    inside = Some(s)
                }
                x = exterior.remove(&x).ok_or("broken mcut boundary")?;
                if let Some(adj) = path.get(&x) {
                    if adj.len() != 1 {
                        return Err("ambiguous seam");
                    }
                    let mut prev = x;
                    ring.push(x);
                    x = adj[0];
                    loop {
                        remaining = remaining.checked_sub(1).ok_or("cyclic mcut path")?;
                        let adj = &path[&x];
                        if adj.len() == 1 {
                            break;
                        }
                        if adj.len() != 2 {
                            return Err("branched mcut path");
                        }
                        ring.push(x);
                        (prev, x) = (x, if adj[0] == prev { adj[1] } else { adj[0] });
                    }
                }
                if x == start {
                    break;
                }
            }
            if ring.len() < 3 || inside.is_none() {
                return Err("invalid mcut polygon");
            }
            polys.push(Polygon { ring, inside });
        }
        if remaining != 0 {
            return Err("floating mcut polygon requires face partitioning");
        }
        Ok(polys)
    }
    fn patch(&self, range: std::ops::Range<usize>, inside: bool) -> Result<Vec<Vec<usize>>> {
        let mut polys = vec![];
        for i in range {
            polys.extend(self.trace(i)?)
        }
        let mut map = HashMap::new();
        let mut queue = VecDeque::new();
        for (i, p) in polys.iter().enumerate() {
            for e in edges(&p.ring) {
                map.insert(e, i);
            }
            if p.inside.is_some() {
                queue.push_back(i)
            }
        }
        while let Some(i) = queue.pop_front() {
            for k in 0..polys[i].ring.len() {
                let f = &polys[i].ring;
                let e = (f[(k + 1) % f.len()], f[k]);
                if self.border.contains(&key(e)) {
                    continue;
                }
                let j = *map.get(&e).ok_or("open mcut fragment")?;
                if polys[j].inside.is_none() {
                    polys[j].inside = polys[i].inside;
                    queue.push_back(j)
                }
            }
        }
        Ok(polys.into_iter().filter(|p| p.inside == Some(inside)).map(|p| p.ring).collect())
    }
    fn cutpaths(&self) -> Result<Vec<Vec<Edge>>> {
        let mut incident = HashMap::<usize, Vec<Edge>>::new();
        let vertices = descriptor_order(self.paths[..self.split].iter().flatten().flat_map(|&(x, y)| [y, x]));
        for &(x, y) in self.paths[..self.split].iter().flatten() {
            for v in [y, x] {
                incident.entry(v).or_default().push((x, y));
            }
        }
        let mut paths = vec![];
        for v in vertices {
            if !incident.contains_key(&v) {
                continue;
            }
            let mut w = v;
            let mut path = vec![];
            loop {
                let adj = incident.remove(&w).ok_or("broken mcut seam")?;
                if adj.len() != 2 {
                    return Err("non-manifold mcut seam");
                }
                let e = if path.last() == Some(&adj[0]) { adj[1] } else { adj[0] };
                path.push(e);
                w = if w == e.0 { e.1 } else { e.0 };
                if w == v {
                    break;
                }
            }
            paths.push(path)
        }
        Ok(paths)
    }
    fn seal(&self, op: BooleanOp, paths: Vec<Vec<Edge>>) -> Result<Mesh> {
        let mut rings = self.patch(0..self.split, matches!(op, BooleanOp::Intersection))?;
        let mut patch = self.patch(self.split..self.faces.len(), !matches!(op, BooleanOp::Union))?;
        if matches!(op, BooleanOp::Difference) {
            for p in &mut patch {
                p.reverse();
                p.rotate_right(1)
            }
        }
        let mut map = HashMap::new();
        for (i, p) in patch.iter().enumerate() {
            for e in edges(p) {
                map.insert(e, i);
            }
        }
        let mut labels = vec![None; patch.len()];
        let mut groups = vec![];
        let mut seeds = vec![];
        let mut queue = VecDeque::new();
        // Discover patches from the last cut path first, starting with
        // halfedge 1. Difference uses the opposite winding when stitching.
        for path in paths.into_iter().rev() {
            let (x, y) = path[0];
            let first = if matches!(op, BooleanOp::Difference) { (x, y) } else { (y, x) };
            let seed = if map.contains_key(&first) { first } else { (first.1, first.0) };
            let &i = map.get(&seed).ok_or("missing patch seed")?;
            let label = labels[i].unwrap_or(groups.len());
            seeds.push((label, seed == first));
            if labels[i].is_some() {
                continue;
            }
            let mut group = vec![];
            queue.push_back((i, seed));
            labels[i] = Some(label);
            while let Some((j, e)) = queue.pop_front() {
                let mut p = std::mem::take(&mut patch[j]);
                let start = edges(&p).position(|v| v == e).ok_or("missing patch seed")?;

                for (x, y) in edges(&p) {
                    if let Some(&k) = map.get(&(y, x))
                        && labels[k].is_none()
                    {
                        queue.push_back((k, (y, x)));
                        labels[k] = Some(label)
                    }
                }
                p.rotate_left(start);
                group.push(p)
            }
            groups.push(group);
        }
        // kernel.cpp colors patch zero red. Blue patches are emitted
        // in adjacency-map order, built in forward cut-path order.
        if seeds[0].1 {
            rings.extend(groups.into_iter().flatten());
        } else {
            for id in descriptor_order(seeds.into_iter().rev().map(|(id, _)| id)) {
                rings.append(&mut groups[id]);
            }
        }
        // The polygon soup copies the partitioned source before the tool.
        // Our partition vertices are appended after both inputs instead.
        let mut source = vec![false; self.points.len()];
        for &v in self.faces[..self.split].iter().flatten() {
            source[v] = true;
        }
        components(rings, self.points, &source, &self.border)
    }
}
struct Polygon {
    ring: Vec<usize>,
    inside: Option<bool>,
}

fn components(mut rings: Vec<Vec<usize>>, points: &[Point], source: &[bool], border: &HashSet<Edge>) -> Result<Mesh> {
    let mut map = HashMap::new();
    for (i, p) in rings.iter().enumerate() {
        for e in edges(p) {
            if map.insert(e, i).is_some() {
                return Err("non-manifold mcut result");
            }
        }
    }
    let mut out = Mesh::default();
    let mut pieces = vec![];
    let mut seen = vec![false; rings.len()];
    for i in 0..rings.len() {
        if seen[i] {
            continue;
        }
        let mut stack = vec![i];
        let mut component = vec![];
        seen[i] = true;
        while let Some(j) = stack.pop() {
            component.push(j);
            for (x, y) in edges(&rings[j]) {
                if border.contains(&key((x, y))) {
                    continue;
                }
                let &k = map.get(&(y, x)).ok_or("unsealed mcut result")?;
                if !seen[k] {
                    seen[k] = true;
                    stack.push(k)
                }
            }
        }
        component.sort_unstable();
        let mut ids = HashMap::new();
        let mut vertices = vec![];
        let mut faces = vec![];
        for j in component {
            let p = &mut rings[j];
            // get_vertices_around_face returns the targets of halfedges.
            let n = p.len();
            p.rotate_left(2 % n);
            for &v in p.iter() {
                ids.entry(v).or_insert_with(|| {
                    vertices.push(points[v].map(|x| x as f32));
                    vertices.len() - 1
                });
            }
            p.rotate_left(1);
            if let &[a, b, c] = p.as_slice() {
                faces.push([ids[&a], ids[&b], ids[&c]])
            } else {
                for tri in cdt::triangulate(p, points)? {
                    faces.push(tri.map(|v| ids[&v]))
                }
            }
        }
        let first = ids.keys().map(|&v| (!source[v], v)).min().ok_or("empty component")?;
        pieces.push((first, Mesh::new(vertices, faces).map_err(|_| "invalid mcut component")?));
    }
    // preproc.cpp pushes each component to the front of the context.
    pieces.sort_by_key(|p| std::cmp::Reverse(p.0));
    for (_, m) in pieces {
        out.merge(&m)
    }
    Ok(out)
}
