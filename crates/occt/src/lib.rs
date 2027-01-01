//! BRepMesh_Delaun, BRepMesh_CircleTool and BRepMesh_DataStructureOfDelaun.
//! Derived from Open CASCADE Technology 8.0.1, © 1993-1999 Matra Datavision, © 1999-2014 OPEN CASCADE SAS.
//! LGPL-2.1 with the Open CASCADE exception, see the files in this crate.
mod delaun;
mod range;
mod refine;
mod wire;
use delaun::{Delaun, Kind};
pub use range::*;
pub use wire::Outlines;
use wire::Wire;
pub type Point = [f64; 2];
pub type Face = [usize; 3];
const EPS: f64 = 1e-7 * 0.01;
/// BRepMesh_DefaultRangeSplitter widens the resolution of a face.
const TOLERANCE: f64 = 1e-7 * 1.1;
fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn norm2(a: Point) -> f64 {
    a[0] * a[0] + a[1] * a[1]
}
fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
/// One counter-clockwise wire. Return the OCCT element numbers as well as the triangle nodes.
pub fn triangulate(points: &[Point]) -> Option<Vec<(usize, Face)>> {
    triangulate_wire(points, &(0..points.len()).collect::<Vec<_>>())
}
/// Vertex registration follows the underlying edges, which may be reversed
/// relative to traversal of the outer wire.
pub fn triangulate_wire(points: &[Point], wire: &[usize]) -> Option<Vec<(usize, Face)>> {
    with_interior(points, &links(wire, &[], &[points.len()]), &[], None, [TOLERANCE; 2])
}
/// The links of closed wires, with the number of the wire. A reversed pcurve
/// registers its links in increasing parameter order.
fn links(wire: &[usize], reversed_runs: &[usize], lengths: &[usize]) -> Vec<(usize, usize, usize)> {
    let mut next = vec![0; wire.len()];
    let mut offset = 0;
    for &len in lengths {
        for i in 0..len {
            next[offset + i] = offset + (i + 1) % len;
        }
        offset += len;
    }
    let ring = |j: usize| {
        let mut end = 0;
        lengths
            .iter()
            .take_while(|&&len| {
                end += len;
                end <= j
            })
            .count()
    };
    let mut order = vec![];
    for &len in reversed_runs {
        let start = order.len();
        order.extend((start..start + len).rev());
    }
    order.extend(order.len()..wire.len());
    order.into_iter().map(|j| (wire[j], wire[next[j]], ring(j))).collect()
}

/// BRepMesh_DelaunayNodeInsertionMeshAlgo: triangles to the left of the links, and nodes inside.
/// Points that are closer than the tolerance become one, the first of them.
fn with_interior(
    points: &[Point],
    links: &[(usize, usize, usize)],
    interior: &[Point],
    control: Option<refine::Control<'_>>,
    tolerance: Point,
) -> Option<Vec<(usize, Face)>> {
    if points.iter().flatten().any(|x| !x.is_finite() || x.abs() > 1e12) {
        return None;
    }
    let mut m = Delaun::new(tolerance);
    // The point that each node stands for
    let mut origin = vec![];
    let ids: Vec<_> = points
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let id = m.add_node(p, Kind::Frontier);
            if id == origin.len() {
                origin.push(i);
            }
            id
        })
        .collect();
    for &(a, b, wire) in links {
        let (a, b) = (*ids.get(a)?, *ids.get(b)?);
        if a != b {
            let count = m.link_count();
            let id = m.add_link(a, b, Kind::Frontier).unsigned_abs() as usize;
            if wire != 0 && id <= count {
                // Prevent holes around a wire without an area.
                m.fix_link(id);
            }
        }
    }
    m.perform()?;
    if !interior.is_empty() {
        let mut added = vec![];
        for (i, &p) in interior.iter().enumerate() {
            // For a single biquadratic span the splitter has just one
            // interior knot in each direction. filterParameters appends
            // both first and last, so all four entries reuse one node ID.
            for _ in 0..if control.is_some() { 4 } else { 1 } {
                let id = m.add_node(p, Kind::Free);
                if id == origin.len() {
                    origin.push(points.len() + i);
                }
                added.push(id);
            }
        }
        m.add_vertices(added)?;
    }
    if let Some(control) = control {
        control.perform(&mut m, &mut origin)?;
    }
    let faces = m.faces();
    (!faces.is_empty()).then(|| faces.into_iter().map(|(id, f)| (id, f.map(|i| origin[i]))).collect())
}

// DefaultRangeSplitter computes a physical distance along three isocurves,
// even for a plane. The rounding in these additions decides cocircular ties.
/// Parameter change per unit of sampled length along a planar axis.
pub fn planar_delta(origin: f64, direction: f64, first: f64, last: f64) -> f64 {
    axis_delta([origin, 0.], [direction, 0.], first, last)
}
pub fn planar_span(origin: f64, direction: f64, first: f64, last: f64) -> f64 {
    (last - first) / planar_delta(origin, direction, first, last)
}

fn axis_delta(origin: Point, dir: Point, first: f64, last: f64) -> f64 {
    let d = (last - first) * 0.05;
    let eval = |x: f64| [origin[0] + x * dir[0], origin[1] + x * dir[1]];
    let mut p = eval(first);
    let mut length = 0.;
    let mut x = first + d;
    for _ in 0..20 {
        let q = eval(x);
        let distance = norm2(sub(p, q)).sqrt();
        length += distance + distance + distance;
        p = q;
        x += d;
    }
    (last - first) / (length / 3.)
}

// BRepMesh_FaceChecker rejects significant crossings, but
// ignores tangencies under five degrees and contacts at a segment end.
fn wires_cross(wires: &[Vec<[Point; 2]>]) -> bool {
    fn on_segment(a: Point, b: Point, p: Point) -> bool {
        let u = sub(b, a);
        let v = sub(p, a);
        let d = cross(u, v).abs();
        (d <= EPS || d * d / norm2(u) <= EPS * EPS) && u[0] * v[0] >= 0. && u[1] * v[1] >= 0. && norm2(v) <= norm2(u)
    }
    let mut segments = Vec::with_capacity(wires.iter().map(Vec::len).sum());
    for (w, wire) in wires.iter().enumerate() {
        segments.extend(wire.iter().enumerate().map(|(i, &[a, b])| (a[0].min(b[0]), a[0].max(b[0]), w, i, a, b)));
    }
    segments.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (i, &(_, right, start, i1, a, b)) in segments.iter().enumerate() {
        for &(left, _, other, i2, c, d) in &segments[i + 1..] {
            if left > right {
                break;
            }
            if a[1].max(b[1]) < c[1].min(d[1]) || c[1].max(d[1]) < a[1].min(b[1]) {
                continue;
            }
            let (u, v, w) = (sub(b, a), sub(d, c), sub(c, a));
            let det = cross(u, v);
            if det.abs() < f64::MIN_POSITIVE {
                continue;
            }
            let interior = EPS..=1. - EPS;
            if interior.contains(&(cross(w, v) / det))
                && interior.contains(&(cross(w, u) / det))
                && !on_segment(a, b, c)
                && !on_segment(a, b, d)
                && !on_segment(c, d, a)
                && !on_segment(c, d, b)
                && det.atan2(u[0] * v[0] + u[1] * v[1]).abs() >= 5f64.to_radians()
            {
                if start == other {
                    // FaceChecker tests the area swept between the earlier
                    // and later edge, with twice the SVG face deflection.
                    let t = cross(w, v) / det;
                    let hit = [a[0] + u[0] * t, a[1] + u[1] * t];
                    let mut prev = [0.; 2];
                    let mut sum = 0.;
                    for &[_, point] in &wires[start][i1.min(i2)..i1.max(i2)] {
                        let next = sub(point, hit);
                        if norm2(next) >= f64::MIN_POSITIVE {
                            sum += cross(prev, next);
                            prev = next;
                        }
                    }
                    let tolerance = 2. * 0.005;
                    if (sum / 2.).abs() < std::f64::consts::PI * tolerance * tolerance {
                        continue;
                    }
                }
                return true;
            }
        }
    }
    false
}

/// The two parameter axes on a straight prism wall are distance along the
/// generating edge and minus the height. TopExp visits walls before caps.
pub fn prism(points: &[Point], height: f64) -> Option<Vec<Face>> {
    mesh_prism(points, &mut [Wire::ring(points, 0)], height, None)
}
impl Outlines {
    /// The first wire determines the projection plane. Subsequent wires are
    /// traversed as inner loops on that plane, before the two end caps.
    /// A vertex has its lower point at twice its number, and then the upper one.
    pub fn prism(&mut self, height: f64) -> Option<Vec<Face>> {
        mesh_prism(&self.vertices, &mut self.wires, height, None)
    }
}

/// Text and SVG sketches supply a plane, so its origin is the origin of
/// the projected cap instead of the inferred outer-wire centroid.
pub fn sketch_prism(points: &[Point], lengths: &[usize], height: f64, reversed: &[bool]) -> Option<Vec<Face>> {
    if reversed.len() != lengths.len() || lengths.iter().any(|&n| n < 3) {
        return None;
    }
    let mut first = 0;
    let mut wires = vec![];
    for &n in lengths {
        wires.push(Wire::ring(points.get(first..)?.get(..n)?, first));
        first += n;
    }
    (first == points.len()).then(|| mesh_prism(points, &mut wires, height, Some(reversed)))?
}

/// From one point to another, with the number of the wire
type Link = (usize, usize, usize);

/// The points of a sketch in the order of their registration, and the links between them.
fn sketch_links(lengths: &[usize], reversed: &[bool]) -> (Vec<usize>, Vec<Link>) {
    let mut ids: Vec<_> = (0..lengths.iter().sum()).collect();
    let mut wire = ids.clone();
    let mut base = 0;
    for (i, &size) in lengths.iter().enumerate() {
        if reversed[i] {
            if i == 0 {
                // The first original edge now ends at the last vertex.
                wire[base..base + size].rotate_right(2);
            } else {
                // Register the endpoints of the first reversed edge
                // in parameter order before walking the other edges.
                ids[base + 1..base + size].rotate_right(1);
                wire.swap(base, base + 1);
            }
        }
        base += size;
    }
    (ids, links(&wire, &[], lengths))
}

fn mesh_prism(vertices: &[Point], wires: &mut [Wire], height: f64, sketch: Option<&[bool]>) -> Option<Vec<Face>> {
    if !height.is_finite() || height <= 0. {
        return None;
    }
    // The V domain runs from minus the extrusion depth to zero.
    // DefaultRangeSplitter samples it even on a straight wall.
    let height = height / axis_delta([0.; 2], [1., 0.], -height, 0.);
    let mut center = [0.; 2];
    let mut weight = 0.;
    let mut outer_walls = 0;
    let mut faces = Vec::with_capacity(4 * wires.iter().map(|w| w.edges.len()).sum::<usize>());
    for (w, wire) in wires.iter().enumerate() {
        for edge in &wire.edges {
            let [p, q] = edge.line;
            let d = norm2(sub(q, p)).sqrt();
            if d < EPS {
                return None;
            }
            let [i, j] = edge.ends;
            let ids = [2 * i, 2 * i + 1, 2 * j + 1, 2 * j];
            let tangent = sub(q, p).map(|x| x / d);
            // BRepLib_FindSurface samples both ends of every line, weighting
            // each point by the distance to its neighbour on that curve.
            let end = [p[0] + d * tangent[0], p[1] + d * tangent[1]];
            let length = norm2(sub(end, p)).sqrt();
            if w == 0 {
                for v in [p, end] {
                    center[0] += v[0] * length;
                    center[1] += v[1] * length;
                    weight += length;
                }
            }
            let width = if let Some(reversed) = sketch {
                let backwards = reversed[w];
                let norm = norm2(tangent).sqrt();
                let axis = tangent.map(|a| if backwards { -a / norm } else { a / norm });
                d / axis_delta(if backwards { q } else { p }, axis, 0., d)
            } else {
                d / axis_delta(p, tangent, 0., d)
            };
            for (_, f) in triangulate(&[[0., height], [0., 0.], [width, 0.], [width, height]])? {
                let [a, b, c] = f.map(|k| ids[k]);
                faces.push(if edge.back { [a, c, b] } else { [a, b, c] })
            }
        }
        if w == 0 {
            outer_walls = faces.len();
        }
    }
    let origin = if sketch.is_some() { [0., 0.] } else { center.map(|c| c / weight) };
    let project = |u: f64, p: Point| [(p[0] - origin[0]) * u, p[1] - origin[1]];
    // ProjLib_Plane normalizes the projected gp_Dir again when constructing gp_Dir2d.
    let pcurve = |u: f64, [p, q]: [Point; 2]| {
        let edge = sub(q, p);
        let len = norm2(edge).sqrt();
        let projected = [edge[0] / len * u, edge[1] / len];
        let norm = norm2(projected).sqrt();
        wire::Line { from: project(u, p), dir: projected.map(|x| x / norm), length: len }
    };
    let (flipped, reversed) = if sketch.is_some() {
        let area = wires.first()?.area();
        // Without a plane, only the walls remain.
        if area.abs() < EPS * EPS {
            return Some(faces);
        }
        (area < 0., false)
    } else {
        wires.first()?.facing(pcurve)
    };
    // Only the outer wire may have been reversed.
    let (outer, inner) = faces.split_at_mut(outer_walls);
    for (walls, back) in [(outer, flipped != reversed), (inner, flipped)] {
        if !back {
            walls.iter_mut().for_each(|f| f.swap(1, 2));
        }
    }
    let u = if flipped { -1. } else { 1. };
    let project = |p| project(u, p);
    let pcurve = |line| pcurve(u, line).ends();
    let mut nodes = vec![];
    let mut links = vec![];
    // The points that the domain is made from
    let mut domain = vec![];
    let crossed = if let Some(reversed) = sketch {
        for wire in wires.iter() {
            domain.extend(wire.edges.iter().map(|e| project(e.line[0])));
            let first = domain.len() - wire.edges.len();
            domain[first] = pcurve(wire.edges[wire.edges.len() - 1].line)[1];
        }
        let uv: Vec<_> = wires.iter().map(|w| w.edges.iter().map(|e| e.ends.map(|i| domain[i])).collect()).collect();
        let ids;
        (ids, links) = sketch_links(&wires.iter().map(|w| w.edges.len()).collect::<Vec<_>>(), reversed);
        nodes.extend(ids.into_iter().map(|i| (domain[i], i)));
        wires_cross(&uv)
    } else {
        if reversed {
            wires[0].reverse();
        }
        // ShapeAnalysis::OuterWire takes the first one that runs to the left.
        let left = |w: &Wire| {
            let way = |e: &wire::Edge| {
                let [a, b] = pcurve(e.line);
                if e.back { [b, a] } else { [a, b] }
            };
            let points: Vec<_> = w.edges.iter().flat_map(way).collect();
            let area = |(a, b): (&Point, &Point)| (a[0] - b[0]) * (a[1] + b[1]) / 2.;
            points.iter().zip(points.iter().cycle().skip(1)).map(area).sum::<f64>() >= 0.
        };
        let outer = wires.iter().position(left).unwrap_or(wires.len() - 1);
        wires[..=outer].rotate_right(1);
        let mut uv = vec![];
        for (w, wire) in wires.iter_mut().enumerate() {
            wire.sort(vertices);
            let mut lines: Vec<_> = wire.edges.iter().map(|e| pcurve(e.line)).collect();
            let whole = wire.heal(&mut lines, vertices);
            for (e, line) in wire.edges.iter().zip(&lines) {
                // NodeInsertionMeshAlgo leaves out the ends, and other open wires.
                if whole || w == 0 {
                    domain.push(line[e.back as usize]);
                }
                let [a, b] = [0, 1].map(|k| {
                    nodes.push((line[k], e.ends[k]));
                    nodes.len() - 1
                });
                links.push(if e.back { (b, a, w) } else { (a, b, w) });
            }
            uv.push(lines);
        }
        wires_cross(&uv)
    };
    // A failed cap is skipped by FaceDiscret. The wall faces are
    // independent and remain in the exported mesh.
    if crossed {
        return Some(faces);
    }
    let low = [0, 1].map(|k| domain.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min));
    let high = [0, 1].map(|k| domain.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max));
    let spans = sub(high, low);
    let mut delta = [0, 1].map(|k| axis_delta(origin, if k == 0 { [u, 0.] } else { [0., 1.] }, low[k], high[k]));
    // The cap may join short edges of a stroke offset while the walls
    // retain both endpoints. Use the first registered 3D point on the cap.
    let mut tolerance = spans.map(|span| (1e-7 * span).max(TOLERANCE));
    for k in 0..2 {
        let length = spans[k] / delta[k];
        if length.is_nan() || length <= 1e-9 {
            return Some(faces);
        }
        if length < tolerance[k] {
            delta[k] = spans[k];
        }
        tolerance[k] /= delta[k];
    }
    let points: Vec<_> = nodes.iter().map(|(p, _)| [0, 1].map(|k| (p[k] - low[k]) / delta[k])).collect();
    let caps = with_interior(&points, &links, &[], None, tolerance).unwrap_or_default();
    for z in 0..2 {
        for &(_, [a, b, c]) in &caps {
            let mut f = [a, b, c].map(|i| 2 * nodes[i].1 + z);
            if (z == 1) == flipped {
                f.swap(1, 2)
            }
            faces.push(f);
        }
    }
    Some(faces)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_wire() {
        assert_eq!(
            triangulate(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]),
            Some(vec![(15, [2, 0, 1]), (16, [2, 3, 0])])
        );
        assert_eq!(
            triangulate(&[[0., 0.], [2., 0.], [2., 1.], [0., 1.]]),
            Some(vec![(14, [2, 0, 1]), (15, [2, 3, 0])])
        );
    }
    #[test]
    fn crossing_links_are_retriangulated_in_frontier_order() {
        // Reduced from a stroked SVG polyline. The first walk crosses
        // the opposite frontier, so the second walk replaces its tail.
        let wire = [[101., 48.], [0., 48.], [0., 44.], [97., 44.], [48., 25.], [101., 0.]];
        assert_eq!(triangulate(&wire), Some(vec![(19, [3, 4, 5]), (25, [0, 3, 5]), (27, [0, 1, 3]), (29, [2, 3, 1])]));
    }
    #[test]
    fn two_patches_can_leave_an_unused_exterior_link() {
        let wire = [[171., 76.], [0., 76.], [0., 57.], [152., 57.], [170., 35.], [171., 0.]];
        assert_eq!(triangulate(&wire), Some(vec![(20, [3, 1, 2]), (26, [0, 3, 4]), (30, [0, 1, 3]), (31, [5, 0, 4])]));
    }
    #[test]
    fn a_detached_exterior_triangle_does_not_block_the_wire() {
        let wire = [[103., 2.], [60., 2.], [-39., 4.], [54., -3.], [39., -1.], [67., 0.], [30., 0.]];
        assert_eq!(
            triangulate(&wire),
            Some(vec![(18, [3, 6, 2]), (20, [3, 4, 6]), (35, [1, 2, 6]), (36, [4, 5, 6]), (37, [6, 0, 1])])
        );
    }
    #[test]
    fn auxiliary_links_split_thin_regions() {
        // oracle/occt/compare.py 9110, cases 497 and 500.
        assert_eq!(
            triangulate(&[
                [3.5597572346155477, 42.34259530779758],
                [2.4473176505079817, 70.0519325170927],
                [1.1538471367722327, 59.23744022043981],
                [0.4370431778250077, 16.23410133503881],
                [0.7167998112548639, -33.7673114473687],
                [1.8292393953624306, -61.476648656663826],
                [3.12270990909818, -50.662156360010925],
                [3.8395138680454046, -7.658817474609917]
            ]),
            Some(vec![
                (11, [4, 5, 6]),
                (32, [2, 3, 0]),
                (37, [1, 2, 0]),
                (38, [3, 4, 7]),
                (39, [6, 7, 4]),
                (40, [7, 0, 3])
            ])
        );
        assert_eq!(
            triangulate(&[
                [-3.2304164326398697, 46.47409596433369],
                [-10.592059055883897, 86.59967917340744],
                [-12.919502794675186, -40.31647296002591],
                [-5.557860171431159, -80.44205616909967]
            ]),
            Some(vec![(19, [1, 2, 0]), (20, [3, 0, 2])])
        );
    }
}
