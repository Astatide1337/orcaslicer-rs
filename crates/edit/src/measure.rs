//! Measure.cpp. Inputs are in world coordinates, with unit normals.
mod circles;
use orca_geometry::Vec3d as V;
pub type Edge = [V; 2];
#[derive(Clone, Copy, Debug)]
pub enum Feature<'a> {
    Point(V),
    Edge(Edge),
    Circle { center: V, normal: V, radius: f64 },
    Plane { normal: V, origin: V, edges: &'a [Edge] },
}
use Feature::*;
#[derive(Clone, Copy, Debug)]
pub struct Distance {
    pub length: f64,
    pub from: V,
    pub to: V,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Angle {
    pub radians: f64,
    pub center: V,
    pub edges: [Edge; 2],
    pub radius: f64,
    pub coplanar: bool,
}
#[derive(Default, Debug)]
pub struct Measurement {
    pub strict: Option<Distance>,
    pub infinite: Option<Distance>,
    pub xyz: Option<V>,
    pub angle: Option<Angle>,
    pub can_set_xyz: bool,
}
#[derive(Default, Debug)]
pub struct Assembly {
    pub reverse_first: bool,
    pub reverse_second: bool,
    pub coincide: bool,
    pub set_parallel: bool,
    pub around_center: bool,
    pub parallel_distance: Option<f32>,
    pub angle: f32,
}
fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: V, k: f64) -> V {
    a.map(|x| x * k)
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}
fn sq(a: V) -> f64 {
    dot(a, a)
}
fn norm(a: V) -> f64 {
    sq(a).sqrt()
}
fn unit(a: V) -> V {
    let d = norm(a);
    if d > 0. { a.map(|v| v / d) } else { a }
}
fn orthogonal(a: V) -> V {
    let mut i = 0;
    for j in 1..3 {
        if a[j].abs() > a[i].abs() {
            i = j
        }
    }
    let mut b = [0.; 3];
    let j = (i + 1) % 3;
    b[i] = a[j];
    b[j] = -a[i];
    unit(b)
}
fn approx(a: V, b: V) -> bool {
    sq(sub(a, b)) <= 1e-24 * sq(a).min(sq(b))
}
fn parallel(a: V, b: V) -> bool {
    (dot(a, b).abs() - 1.).abs() < 1e-4
}
pub fn assembly(a: Feature<'_>, b: Feature<'_>) -> Assembly {
    let mut s = Assembly::default();
    if let Plane { normal: n, origin: p, .. } = a {
        s.reverse_first = true;
        if let Plane { normal: m, origin: q, .. } = b {
            s.reverse_second = true;
            s.coincide = true;
            if parallel(n, m) {
                let u = unit(n);
                let d = sub(q, add(q, mul(u, dot(sub(p, q), u))));
                s.around_center = true;
                s.parallel_distance = Some(if dot(d, n) < 0. { -norm(d) } else { norm(d) } as f32);
            } else {
                s.set_parallel = true;
                s.angle = dot(m, mul(n, -1.)).clamp(-1., 1.).acos() as f32;
            }
        }
    }
    s
}
fn between(from: V, to: V) -> Distance {
    Distance { length: norm(sub(to, from)), from, to }
}
fn project(from: V, n: V, o: V) -> Distance {
    let d = dot(n, from) - dot(n, o);
    Distance { length: d.abs(), from, to: sub(from, mul(n, d)) }
}
fn point_edge(from: V, [a, b]: Edge) -> (Distance, Distance) {
    let v = sub(b, a);
    let u = unit(v);
    let f = sub(from, a);
    let along = mul(u, dot(f, u));
    let to = add(a, along);
    let length = norm(sub(f, along));
    let inf = Distance { length, from, to };
    let x = sq(sub(to, a));
    let y = sq(sub(to, b));
    let strict = if x < sq(v) && y < sq(v) {
        inf
    } else {
        Distance { length: (x.min(y) + length * length).sqrt(), from, to: if x < y { a } else { b } }
    };
    (strict, inf)
}
fn point_circle(p: V, c: V, n: V, r: f64, centers: bool) -> Distance {
    let q = project(p, n, c).to;
    if approx(q, c) {
        Distance { length: r, from: c, to: add(c, mul(orthogonal(n), r)) }
    } else if centers {
        between(p, c)
    } else {
        let d = sub(q, c);
        Distance { length: ((norm(d) - r).powi(2) + sq(sub(p, q))).sqrt(), from: p, to: add(c, mul(unit(d), r)) }
    }
}
fn closest(ds: impl IntoIterator<Item = Distance>) -> Option<Distance> {
    ds.into_iter().reduce(|a, b| if b.length < a.length { b } else { a })
}
fn on_edge(p: V, [a, b]: Edge) -> bool {
    let d = sub(p, a);
    let e = sub(b, a);
    dot(d, e) >= 0. && norm(d) < norm(e)
}
fn edge_distance(a: Edge, b: Edge) -> Distance {
    let endpoints = a.into_iter().flat_map(|p| b.map(|q| between(p, q)));
    let projected = [(a, b), (b, a)]
        .into_iter()
        .flat_map(|(e, f)| e.map(|p| point_edge(p, f).0).into_iter().filter(move |d| on_edge(d.to, f)));
    closest(endpoints.chain(projected)).unwrap()
}
fn intersection([a, b]: Edge, n: V, o: V) -> V {
    let u = unit(sub(b, a));
    add(a, mul(u, -(dot(n, a) - dot(n, o)) / dot(n, u)))
}
fn edge_circle(e: Edge, c: V, n: V, r: f64, centers: bool) -> Distance {
    let i = intersection(e, unit(sub(e[1], e[0])), c);
    let d = closest(e.into_iter().chain(on_edge(i, e).then_some(i)).map(|p| point_circle(p, c, n, r, false))).unwrap();
    if centers { between(d.from, c) } else { d }
}
fn circles(a: V, b: V, n: V, r: f64, s: f64) -> Distance {
    let v = sub(b, a);
    let t = sub(v, mul(n, dot(n, v)));
    let d = norm(t);
    let u = if d == 0. { orthogonal(n) } else { unit(t) };
    let (x, y, length) = if d - s >= r {
        (r, -s, d - s - r)
    } else if d + s <= r {
        (r, s, r - (d + s))
    } else if d - s <= -r {
        if d == 0. { (r, s, -r - (d - s)) } else { (-r, -s, -r - (d - s)) }
    } else {
        return between(a, b);
    };
    Distance { length, from: add(a, mul(u, x)), to: add(b, mul(u, y)) }
}
fn rank(f: Feature<'_>) -> u8 {
    match f {
        Point(_) => 1,
        Edge(_) => 2,
        Circle { .. } => 4,
        Plane { .. } => 8,
    }
}
pub fn measure(a: Feature<'_>, b: Feature<'_>, centers: bool) -> Result<Measurement, &'static str> {
    if rank(a) > rank(b) {
        let mut m = measure(b, a, centers)?;
        for d in [&mut m.strict, &mut m.infinite].into_iter().flatten() {
            std::mem::swap(&mut d.from, &mut d.to)
        }
        return Ok(m);
    }
    let mut m = Measurement::default();
    match (a, b) {
        (Point(p), Point(q)) => {
            m.strict = Some(between(p, q));
            m.xyz = Some(sub(q, p));
            m.can_set_xyz = true
        }
        (Point(p), Edge(e)) => {
            let (s, i) = point_edge(p, e);
            m.strict = Some(s);
            m.infinite = Some(i)
        }
        (Point(p), Circle { center, normal, radius }) => {
            m.strict = Some(point_circle(p, center, normal, radius, centers))
        }
        (Point(p), Plane { normal, origin, .. }) => m.infinite = Some(project(p, normal, origin)),
        (Edge(e), Edge(f)) => {
            m.infinite = Some(edge_distance(e, f));
            m.angle = Some(edge_angle(e, f))
        }
        (Edge(e), Circle { center, normal, radius }) => {
            m.infinite = Some(edge_circle(e, center, normal, radius, centers))
        }
        (Edge(e), Plane { normal, origin, edges }) => {
            if dot(unit(sub(e[1], e[0])), normal).abs() < 1e-4 {
                m.infinite = closest(e.map(|p| project(p, normal, origin)));
                m.angle = Some(dummy())
            } else {
                m.infinite = closest(edges.iter().map(|&f| edge_distance(f, e)));
                m.angle = Some(edge_plane(e, normal, origin))
            }
        }
        (Circle { center: a, normal: n, radius: r }, Circle { center: b, normal: k, radius: s }) => {
            m.can_set_xyz = true;
            if centers {
                m.strict = Some(between(a, b))
            } else if parallel(n, k) {
                m.infinite = Some(circles(a, b, n, r, s))
            } else {
                m.infinite = Some(circles::closest(a, b, n, k, r, s));
            }
        }
        (Circle { center: c, normal: n, radius: r }, Plane { normal: k, origin: o, edges }) => {
            if parallel(n, k) && project(o, n, c).length < 1e-4 {
                m.strict = Some(Distance { length: 0., from: c, to: o })
            } else {
                m.infinite =
                    closest(edges.iter().map(|&e| edge_circle(e, c, n, r, false))).or_else(|| Some(project(c, k, o)))
            }
        }
        (Plane { normal: n, origin: p, .. }, Plane { normal: k, origin: q, .. }) => {
            if parallel(n, k) {
                m.infinite = Some(project(p, k, q))
            } else {
                m.angle = Some(planes(n, p, k, q))
            }
        }
        _ => unreachable!(),
    }
    Ok(m)
}
fn dummy() -> Angle {
    Angle { coplanar: true, ..Default::default() }
}
fn rotate(p: V, v: V, w: f64) -> V {
    let t = mul(cross(v, p), 2.);
    add(add(p, mul(t, w)), cross(v, t))
}
fn line([a, b]: Edge) -> V {
    let [x, y, _] = sub(b, a);
    let [u, v, _] = unit([-y, x, 0.]);
    [u, v, -(a[0] * u + a[1] * v)]
}
fn edge_angle(a: Edge, b: Edge) -> Angle {
    let dirs = [a, b].map(|[p, q]| sub(q, p));
    // The pair overload compares raw differences, unlike the SurfaceFeature overload.
    if parallel(dirs[0], dirs[1]) {
        return dummy();
    }
    let mut u = dirs.map(unit);
    let n = unit(cross(u[0], u[1]));
    let projected = [a, b].map(|e| e.map(|p| project(p, n, a[0]).to));
    let coplanar = (0..2).all(|i| norm(sub(b[i], projected[1][i])) < 1e-4);
    let z = [0., 0., 1.];
    let v = unit(n);
    let c = dot(v, z);
    let (v, w) = if c < -1. + 1e-12 {
        let h = (1. + c.max(-1.)) * 0.5;
        (mul(crate::face::common_normal(v, z), (1. - h).sqrt()), h.sqrt())
    } else {
        let s = ((1. + c) * 2.).sqrt();
        (mul(cross(v, z), 1. / s), s * 0.5)
    };
    let rot = projected.map(|e| e.map(|p| rotate(p, v, w)));
    let [[x, y, d], [i, j, f]] = rot.map(line);
    let det = x * j - y * i;
    let [cx, cy] = if det.abs() <= 1e-12 {
        if y.abs() > x.abs() { [y, -d / y - x] } else { [-d / x - y, x] }
    } else {
        let k = 1. / det;
        [k * (y * f - j * d), k * (i * d - x * f)]
    };
    let len = (v[0] * v[0] + v[2] * v[2]) + (v[1] * v[1] + w * w);
    let center = rotate([cx, cy, rot[0][0][2]], v.map(|k| -k / len), w / len);
    let mut edges = [a, b];
    let dist = |p: V| (cx - p[0]).powi(2) + (cy - p[1]).powi(2);
    for k in 0..2 {
        if dist(rot[k][0]) > dist(rot[k][1]) {
            edges[k].swap(0, 1);
            u[k] = mul(u[k], -1.)
        }
    }
    let [r, s] = projected.map(|[p, q]| norm(sub(center, mul(add(p, q), 0.5))));
    Angle { radians: dot(u[0], u[1]).clamp(-1., 1.).acos(), center, edges, radius: r.min(s), coplanar }
}
fn edge_plane(mut e: Edge, n: V, o: V) -> Angle {
    let center = intersection(e, n, o);
    let mut u = unit(sub(e[1], e[0]));
    if sq(sub(e[0], center)) > sq(sub(e[1], center)) {
        e.swap(0, 1);
        u = mul(u, -1.)
    }
    let radius = norm(sub(mul(add(e[0], e[1]), 0.5), center));
    if parallel(u, n) {
        let v = unit(u);
        let t = unit(cross(v, orthogonal(v)));
        let delta = mul(t, if dot(t, sub(o, center)) >= 0. { radius } else { -radius });
        let coplanar = approx(center, e[0]);
        let p = if coplanar { center } else { add(center, delta) };
        return Angle {
            radians: std::f64::consts::FRAC_PI_2,
            center,
            edges: [e, [p, add(p, delta)]],
            radius,
            coplanar,
        };
    }
    let d = sub(e[1], e[0]);
    let t = cross(n, d);
    let v = mul(unit(cross(n, t)), norm(d));
    let mut end = add(o, v);
    if dot(cross(sub(end, o), d), t) < 0. {
        end = sub(o, v)
    }
    Angle { radius, ..edge_angle(e, [o, end]) }
}
// First two pivots of Eigen's column-pivoted Householder solve for two planes.
fn solve(n: V, m: V, mut a: f64, mut b: f64) -> V {
    let mut order = [0, 1, 2];
    let mut x = n;
    let mut y = m;
    let mut norms: V = std::array::from_fn(|i| (n[i] * n[i] + m[i] * m[i]).sqrt());
    for i in 1..3 {
        if norms[i] > norms[order[0]] {
            order.swap(0, i)
        }
    }
    let [i, j, k] = order;
    if y[i] * y[i] > f64::MIN_POSITIVE {
        let beta = if x[i] >= 0. { -norms[i] } else { norms[i] };
        let h = y[i] / (x[i] - beta);
        let t = (beta - x[i]) / beta;
        let reflect = |a: &mut f64, b: &mut f64| {
            let sum = *a + h * *b;
            *a -= t * sum;
            *b -= t * h * sum;
        };
        for l in [j, k] {
            reflect(&mut x[l], &mut y[l]);
        }
        reflect(&mut a, &mut b);
        x[i] = beta;
    }
    for l in [j, k] {
        if norms[l] != 0. {
            let r = x[l].abs() / norms[l];
            let t = ((1. + r) * (1. - r)).max(0.);
            norms[l] = if t <= f64::EPSILON.sqrt() { y[l].abs() } else { norms[l] * t.sqrt() }
        }
    }
    let j = if norms[k] > norms[j] { k } else { j };
    let mut o = [0.; 3];
    o[j] = b / y[j];
    o[i] = (a - x[j] * o[j]) / x[i];
    o
}
fn planes(n: V, p: V, m: V, q: V) -> Angle {
    let o = solve(n, m, dot(n, p), dot(m, q));
    let u = unit(cross(n, m));
    let proj = [p, q].map(|v| add(o, mul(u, dot(u, sub(v, o)))));
    let d = [sub(p, proj[0]), sub(q, proj[1])];
    let radius = 10_f64.max(norm(d[0])).max(norm(d[1]));
    let [a, b] = [0, 1].map(|i| [radius, 2. * radius].map(|r| add(proj[i], mul(unit(d[i]), r))));
    Angle { radius, ..edge_angle(a, b) }
}

/// A connected patch in local mesh coordinates. An open border gives the
/// reference plane an undefined center. Non-manifold walks may fail entirely.
#[derive(Debug)]
pub struct Patch {
    pub facets: Vec<usize>,
    pub normal: V,
    pub boundary: Option<Boundary>,
}
#[derive(Debug)]
pub struct Boundary {
    pub origin: V,
    pub edges: Vec<Edge>,
    pub features: Vec<Outline>,
}
#[derive(Debug, Clone, Copy)]
pub enum Outline {
    Edge(Edge, Option<V>),
    Circle(V, f64),
}
impl Patch {
    pub fn plane(&self) -> Option<Feature<'_>> {
        let Boundary { origin, edges, .. } = self.boundary.as_ref()?;
        Some(Plane { normal: self.normal, origin: *origin, edges })
    }
}
pub fn patches(
    mesh: &orca_mesh::IndexedTriangleSet,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Vec<Patch>, &'static str> {
    let count = mesh.indices().len();
    let neighbors = mesh.face_neighbors();
    let normals: Vec<_> = (0..count).map(|i| mesh.face_normal(i)).collect();
    let mut ids = vec![usize::MAX; count];
    let mut result = vec![];
    for seed in 0..count {
        if ids[seed] != usize::MAX {
            continue;
        }
        if !progress(seed, count) {
            return Err("measurement cancelled");
        }
        let normal = normals[seed];
        let mut stack = vec![seed];
        ids[seed] = result.len();
        let mut facets = vec![];
        while let Some(i) = stack.pop() {
            // Mark on pop. Measure.cpp retains repeated facet IDs at cycles.
            ids[i] = result.len();
            facets.push(i);
            for j in neighbors[i].into_iter().flatten() {
                if ids[j] == usize::MAX && (0..3).all(|k| f64::from((normal[k] - normals[j][k]).abs()) < 0.001) {
                    stack.push(j)
                }
            }
        }
        facets.sort_unstable();
        let boundary = extract_boundary(mesh, &facets, &neighbors, &ids, normal.map(f64::from));
        result.push(Patch { facets, normal: normal.map(f64::from), boundary });
    }
    Ok(result)
}
fn extract_boundary(
    mesh: &orca_mesh::IndexedTriangleSet,
    faces: &[usize],
    neighbors: &[orca_mesh::Neighbors],
    ids: &[usize],
    normal: V,
) -> Option<Boundary> {
    let mut border = vec![];
    for (k, &i) in faces.iter().enumerate() {
        if k > 0 && faces[k - 1] == i {
            continue;
        }
        let f = mesh.indices()[i];
        for j in 0..3 {
            let Some(other) = neighbors[i][j] else {
                // PLANE_FAILURE clears all rings. C++ divides the zero sum
                // by zero, producing a negative quiet NaN on x86-64.
                return Some(Boundary { origin: [-f64::NAN; 3], edges: vec![], features: vec![] });
            };
            if ids[other] != ids[i] {
                border.push((f[j], f[(j + 1) % 3]));
            }
        }
    }
    if border.len() < 3 {
        return None;
    }
    let mut links: std::collections::HashMap<_, _> = border.iter().copied().collect();
    if links.len() != border.len() {
        return None;
    }
    let mut points = 0;
    let mut sum = [0.; 3];
    let mut features = vec![];
    for (start, _) in border {
        if !links.contains_key(&start) {
            continue;
        }
        let mut ring = vec![];
        let mut next = start;
        loop {
            let p = mesh.vertices()[next].map(f64::from);
            points += 1;
            sum = add(sum, p);
            ring.push(p);
            next = links.remove(&next)?;
            if next == start {
                break;
            }
        }
        if ring.len() < 3 {
            return None;
        }
        extract_ring(&ring, normal, &mut features);
    }
    let edges =
        features.iter().filter_map(|f| if let Outline::Edge(edge, _) = f { Some(*edge) } else { None }).collect();
    Some(Boundary { origin: sum.map(|x| x / points as f64), features, edges })
}
fn fit_circle(ring: &[V], normal: V) -> Option<(V, f64)> {
    let frame = crate::face::flatten(normal);
    let mut z = 0.;
    let xy: Vec<_> = ring
        .iter()
        .map(|&p| {
            let [x, y, h] = frame.transform_point(p);
            z = h;
            [x, y]
        })
        .collect();
    let n = ring.len();
    let (fit, error) = orca_geometry::circle_ransac(
        &xy,
        if n < 10 {
            2
        } else if n < 100 {
            4
        } else {
            6
        },
    )?;
    let center = frame.inverse().transform_point([fit.center[0], fit.center[1], z]);
    (error < 0.05).then_some((center, fit.radius))
}
fn extract_ring(ring: &[V], normal: V, out: &mut Vec<Outline>) {
    let n = ring.len();
    if n > 4
        && ring.windows(3).all(|p| (sq(sub(p[2], p[1])) - sq(sub(p[1], p[0]))).abs() < 0.01)
        && let Some((c, r)) = fit_circle(ring, normal)
    {
        if n > 8 {
            out.push(Outline::Circle(c, r))
        } else {
            for i in 0..n {
                out.push(Outline::Edge([ring[(i + n - 1) % n], ring[i]], Some(c)))
            }
        }
        return;
    }
    let mut angles = vec![];
    let mut lengths = vec![];
    let mut first = 0;
    for i in 0..n {
        let v = sub(ring[(i + 1) % n], ring[i]);
        let w = sub(ring[i], ring[(i + n - 1) % n]);
        let angle = (-dot(normal, cross(v, w))).atan2(-dot(v, w)) + std::f64::consts::PI;
        let angle = if angle > std::f64::consts::PI { std::f64::consts::TAU - angle } else { angle };
        angles.push(angle);
        lengths.push(norm(w));
        if first == 0 && i > 0 && (angles[i] - angles[i - 1]).abs() >= 0.01 {
            first = i
        }
    }
    let mut arcs = vec![];
    let mut start = None;
    let mut arc = vec![];
    let mut length = 0.;
    for step in 1..=n {
        let i = (first + step) % n;
        let prev = (i + n - 1) % n;
        if (angles[i] - angles[prev]).abs() < 0.01 && i != first && Some(i) != start {
            if arc.is_empty() {
                let j = (i + n - 2) % n;
                start = Some(j);
                arc.extend([ring[j], ring[prev]]);
                length = lengths[prev];
            }
            arc.push(ring[i]);
            length += lengths[i];
        } else {
            if arc.len() >= 5 {
                arc.push(ring[i]);
                length += lengths[i];
                let j = start.unwrap();
                let equal = (3..arc.len() - 1).all(|k| (lengths[(j + k - 1) % n] - lengths[(j + k) % n]).abs() < 0.01);
                if equal
                    && let Some((c, r)) = fit_circle(&arc, normal)
                    && length / r > 0.9 * std::f64::consts::PI / 2.
                {
                    arcs.push((j, i));
                    out.push(Outline::Circle(c, r))
                }
            }
            arc.clear();
        }
    }
    let mut edges = vec![];
    if arcs.is_empty() {
        edges.extend(ring.windows(2).map(|w| [w[0], w[1]]));
        edges.push([ring[0], ring[n - 1]]);
    } else if arcs.len() > 1 || arcs[0].0 != arcs[0].1 {
        let mut i = arcs[0].1;
        let mut next = 1;
        for _ in 0..n {
            edges.push([ring[i], ring[(i + 1) % n]]);
            i = (i + 1) % n;
            if next < arcs.len() && arcs[next].0 == i {
                i = arcs[next].1;
                next += 1
            }
            if i == arcs[0].0 {
                break;
            }
        }
    }
    for i in (0..edges.len()).rev() {
        let j = if i == 0 { edges.len() - 1 } else { i - 1 };
        let [a, b] = edges[j];
        let [c, d] = edges[i];
        if b == c && (dot(unit(sub(b, a)), unit(sub(d, c))) - 1.).abs() < 1e-4 {
            edges[j] = [a, d];
            edges.remove(i);
        }
    }
    out.extend(edges.into_iter().map(|e| Outline::Edge(e, None)));
}
/// A selection owns the transformed boundary so callers can borrow both
/// picked features while computing distances between them.
#[derive(Clone, Debug)]
pub enum Picked {
    Point(V),
    Edge(Edge, Option<V>),
    Circle { center: V, normal: V, radius: f64 },
    Plane { index: usize, origin: V, normal: V, edges: Vec<Edge> },
}
impl Picked {
    pub fn feature(&self) -> Feature<'_> {
        match self {
            Self::Point(p) => Point(*p),
            Self::Edge(e, _) => Edge(*e),
            Self::Circle { center, normal, radius } => Circle { center: *center, normal: *normal, radius: *radius },
            Self::Plane { origin, normal, edges, .. } => Plane { origin: *origin, normal: *normal, edges },
        }
    }
    /// The point that stands for it, where it has one: `get_feature_offset`.
    pub fn middle(&self) -> Option<V> {
        match self {
            Self::Point(p) | Self::Circle { center: p, .. } => Some(*p),
            Self::Edge(_, center) => *center,
            Self::Plane { .. } => None,
        }
    }
    /// `SurfaceFeature::operator==`
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Point(a), Self::Point(b)) => approx(*a, *b),
            (Self::Edge([a, b], _), Self::Edge([c, d], _)) => {
                approx(*a, *c) && approx(*b, *d) || approx(*a, *d) && approx(*b, *c)
            }
            (Self::Circle { center: a, normal: n, radius: r }, Self::Circle { center: b, normal: m, radius: s }) => {
                approx(*a, *b) && approx(*n, *m) && (r - s).abs() < 1e-4
            }
            (
                Self::Plane { index: i, origin: a, normal: n, .. },
                Self::Plane { index: j, origin: b, normal: m, .. },
            ) => i == j && approx(*a, *b) && approx(*n, *m),
            _ => false,
        }
    }
    /// Moves it with its part, which turns, grows or shrinks alike in all directions.
    pub fn carry(&mut self, by: orca_geometry::Transformation) {
        let at = |p| by.transform_point(p);
        let along = |v| unit(sub(at(v), at([0.; 3])));
        match self {
            Self::Point(p) => *p = at(*p),
            Self::Edge(e, center) => {
                *e = e.map(at);
                *center = center.map(at);
            }
            Self::Circle { center, normal, radius } => {
                let rim = at(add(*center, mul(orthogonal(*normal), *radius)));
                *center = at(*center);
                *normal = along(*normal);
                *radius = norm(sub(rim, *center));
            }
            Self::Plane { origin, normal, edges, .. } => {
                *origin = at(*origin);
                *normal = along(*normal);
                edges.iter_mut().for_each(|e| *e = e.map(at));
            }
        }
    }
}

/// Measure.cpp get_feature tests hover distances in mesh space, then
/// transforms only the selected feature into the instance's frame.
pub fn pick(
    patches: &[Patch],
    face: usize,
    point: V,
    world: orca_geometry::Transformation,
    only_plane: bool,
) -> Result<Option<Picked>, &'static str> {
    let Some((index, patch)) = patches.iter().enumerate().find(|(_, p)| p.facets.binary_search(&face).is_ok()) else {
        return Ok(None);
    };
    let Some(Boundary { origin, edges, features }) = &patch.boundary else {
        return Err("complex patch boundary required");
    };
    let transform = |p| world.transform_point(p);
    if !only_plane {
        let mut min = 0.5;
        let mut nearest = None;
        for &f in features {
            let distance = match f {
                Outline::Edge(e, _) => point_edge(point, e).0.length,
                Outline::Circle(c, r) => point_circle(point, c, patch.normal, r, false).length,
            };
            if distance < min {
                min = distance;
                nearest = Some(f)
            }
        }
        if let Some(Outline::Circle(center, radius)) = nearest {
            let n = patch.normal;
            let dir = if n[0].abs() > f64::from(1. - 1e-3f32) { [0., 1., 0.] } else { [1., 0., 0.] };
            let project = |p: V| add(p, mul(unit(n), dot(sub(center, p), unit(n))));
            let r = unit(sub(project(project(add(center, dir))), center));
            let c = transform(center);
            return Ok(Some(Picked::Circle {
                center: c,
                normal: unit(sub(transform(add(center, n)), c)),
                radius: norm(sub(transform(add(center, mul(r, radius))), c)),
            }));
        }
        if let Some(Outline::Edge(edge, polygon_center)) = nearest {
            let limit = (0.1 * 0.1 * sq(sub(edge[1], edge[0]))).clamp(0.025 * 0.025, 0.5 * 0.5);
            for p in edge {
                if sq(sub(point, p)) < limit {
                    return Ok(Some(Picked::Point(transform(p))));
                }
            }
            return Ok(Some(Picked::Edge(edge.map(transform), polygon_center.map(transform))));
        }
    }
    let m = world.inverse().linear();
    let normal = unit(std::array::from_fn(|i| dot([m[0][i], m[1][i], m[2][i]], patch.normal)));
    if !normal.iter().all(|x| x.is_finite()) {
        return Err("invalid plane transform");
    }
    Ok(Some(Picked::Plane {
        index,
        origin: transform(*origin),
        normal,
        edges: edges.iter().map(|e| e.map(transform)).collect(),
    }))
}
