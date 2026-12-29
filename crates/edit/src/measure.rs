//! Measure.cpp. Inputs are in world coordinates, with unit normals.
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
                return Err("skew circle extrema required");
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

/// A connected patch in local mesh coordinates. A missing boundary means the
/// patch needs circular feature fitting or has non-manifold edges.
#[derive(Debug)]
pub struct Patch {
    pub facets: Vec<usize>,
    pub normal: V,
    pub boundary: Option<(V, Vec<Edge>)>,
}
impl Patch {
    pub fn plane(&self) -> Option<Feature<'_>> {
        let (origin, edges) = self.boundary.as_ref()?;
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
        let boundary = straight_boundary(mesh, &facets, &neighbors, &ids);
        result.push(Patch { facets, normal: normal.map(f64::from), boundary });
    }
    Ok(result)
}
fn straight_boundary(
    mesh: &orca_mesh::IndexedTriangleSet,
    faces: &[usize],
    neighbors: &[orca_mesh::Neighbors],
    ids: &[usize],
) -> Option<(V, Vec<Edge>)> {
    let mut border = vec![];
    for &i in faces {
        let f = mesh.indices()[i];
        for j in 0..3 {
            if ids[neighbors[i][j]?] != ids[i] {
                border.push((f[j], f[(j + 1) % 3]));
            }
        }
    }
    // Longer borders may be circles or contain arc segments.
    if !(3..=4).contains(&border.len()) {
        return None;
    }
    let mut ring = vec![];
    let start = border[0].0;
    let mut next = start;
    while !border.is_empty() {
        let i = border.iter().position(|&(v, _)| v == next)?;
        ring.push(mesh.vertices()[next].map(f64::from));
        next = border.remove(i).1;
    }
    if next != start {
        return None;
    }
    let origin = ring.iter().copied().fold([0.; 3], add).map(|x| x / ring.len() as f64);
    let mut edges: Vec<_> = ring.windows(2).map(|p| [p[0], p[1]]).collect();
    edges.push([ring[0], *ring.last()?]);
    for i in (0..edges.len()).rev() {
        let j = if i == 0 { edges.len() - 1 } else { i - 1 };
        let [a, b] = edges[j];
        let [c, d] = edges[i];
        if b == c && (dot(unit(sub(b, a)), unit(sub(d, c))) - 1.).abs() < 1e-4 {
            edges[j] = [a, d];
            edges.remove(i);
        }
    }
    Some((origin, edges))
}
