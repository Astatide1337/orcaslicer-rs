//! Segment-only helpers from Geometry/Voronoi.cpp and VoronoiUtils.cpp.
//! Segment order and endpoint direction must be those used by the builder.
use crate::{
    BvError, Diagram, EdgeId, VertexId, construct_voronoi,
    diagram::{Cell, Vertex},
};
mod exact;
pub use exact::{planar_angle, planar_intersection};
pub type Point = [i64; 2];
pub type Segment = [i64; 4];
pub type Range = (EdgeId, EdgeId);
fn ends([a, b, c, d]: Segment) -> [Point; 2] {
    [[a, b], [c, d]]
}
pub fn source_point(cell: &Cell, segments: &[Segment]) -> Option<Point> {
    let pair = ends(*segments.get(cell.source_index().usize())?);
    if cell.contains_segment_startpoint() {
        Some(pair[0])
    } else if cell.contains_segment_endpoint() {
        Some(pair[1])
    } else {
        None
    }
}
pub fn source_segment(cell: &Cell, segments: &[Segment]) -> Option<Segment> {
    if !cell.contains_segment() {
        return None;
    }
    segments.get(cell.source_index().usize()).copied()
}
pub fn to_point(v: &Vertex) -> Point {
    [v.x().round() as i64, v.y().round() as i64]
}
pub fn is_finite(v: &Vertex) -> bool {
    v.x().is_finite() && v.y().is_finite()
}
fn vertices(d: &Diagram, e: EdgeId) -> Option<[VertexId; 2]> {
    Some([d.edge(e).ok()?.vertex0()?, d.edge_get_vertex1(e).ok()??])
}
fn points(d: &Diagram, e: EdgeId) -> Option<[&Vertex; 2]> {
    Some(vertices(d, e)?.map(|id| d.vertex(id).unwrap()))
}
pub fn segment_cell_range(d: &Diagram, cell: &Cell, segments: &[Segment]) -> Option<Range> {
    let [from, to] = ends(source_segment(cell, segments)?);
    let (mut begin, mut end, mut after, mut early) = (None, None, false, false);
    for e in d.cell_edge_iterator(cell.id()) {
        let Some([a, b]) = points(d, e) else { continue };
        if to_point(a) == to && !after {
            begin = Some(e)
        } else if begin.is_some() {
            after = true
        }
        if to_point(b) == from && (end.is_none() || early) {
            early = !after;
            end = Some(e)
        }
    }
    let range = (begin?, end?);
    (range.0 != range.1).then_some(range)
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Issue {
    MissingVertex,
    NonPlanar,
    IntersectingInput,
    NonFinite,
    MissingFocus,
    SourceOutOfRange,
}
pub fn detect_known_issues(d: &Diagram, segments: &[Segment]) -> Option<Issue> {
    for e in d.edges() {
        if let Some([a, b]) = points(d, e.id()) {
            if !is_finite(a) || !is_finite(b) {
                return Some(Issue::NonFinite);
            }
            if e.is_curved()
                && [e, d.edge(e.twin().unwrap()).unwrap()]
                    .iter()
                    .all(|h| !d.cell(h.cell().unwrap()).unwrap().contains_point())
            {
                return Some(Issue::MissingFocus);
            }
        }
    }
    for cell in d.cells().iter().filter(|c| c.contains_segment() && !c.is_degenerate()) {
        if cell.source_index().usize() >= segments.len() {
            return Some(Issue::SourceOutOfRange);
        }
        let Some((mut e, end)) = segment_cell_range(d, cell, segments) else {
            return Some(Issue::MissingVertex);
        };
        let [x, y, u, v] = segments[cell.source_index().usize()].map(|a| a as f64);
        while e != end {
            let Some([_, p]) = points(d, e) else {
                return Some(Issue::MissingVertex);
            };
            if (u - x) * (p.y() - y) - (v - y) * (p.x() - x) < 0.0 {
                return Some(Issue::IntersectingInput);
            }
            e = d.edge(e).unwrap().next().unwrap()
        }
    }
    (!planar_angle(d, segments)).then_some(Issue::NonPlanar)
}
pub struct CheckedDiagram {
    pub diagram: Diagram,
    pub initial_issue: Option<Issue>,
    pub issue: Option<Issue>,
    pub rotation: Option<f64>,
}
fn rotate([x, y]: Point, c: f64, s: f64) -> Point {
    [(c * x as f64 - s * y as f64).round() as i64, (c * y as f64 + s * x as f64).round() as i64]
}
/// Keep the last rotated diagram on failure, as Orca does.
pub fn construct_checked(segments: &[Segment]) -> Result<CheckedDiagram, BvError> {
    validate_and_repair(construct_voronoi(&[], segments)?, segments)
}

/// MedialAxis retries on the same VoronoiDiagram. After rotation its
/// accessors still select the local copy until the next rotation.
pub fn validate_and_repair(mut diagram: Diagram, segments: &[Segment]) -> Result<CheckedDiagram, BvError> {
    let initial_issue = detect_known_issues(&diagram, segments);
    if initial_issue == Some(Issue::SourceOutOfRange) {
        return Err(BvError::IndexError("Voronoi cell source index is out of range!".into()));
    }
    let mut issue = initial_issue;
    let mut rotation = None;
    for divisor in [6., 5., 7., 11.] {
        if issue.is_none() {
            break;
        }
        let angle = std::f64::consts::PI / divisor;
        rotation = Some(angle);
        let (s, c) = (angle.sin(), angle.cos());
        let rotated: Vec<_> = segments
            .iter()
            .map(|&line| {
                let [[x, y], [u, v]] = ends(line).map(|p| rotate(p, c, s));
                [x, y, u, v]
            })
            .collect();
        diagram = construct_voronoi(&[], &rotated)?;
        issue = detect_known_issues(&diagram, &rotated);
        let mut mapped = vec![None; diagram.num_vertices()];
        for cell in diagram.cells() {
            if let Some((a, b)) = segment_cell_range(&diagram, cell, &rotated) {
                let [p, q] = ends(segments[cell.source_index().usize()]);
                mapped[vertices(&diagram, b).unwrap()[1].usize()].get_or_insert(p);
                mapped[vertices(&diagram, a).unwrap()[0].usize()].get_or_insert(q);
            }
        }
        for (id, endpoint) in diagram.decoupled_vertices_iter().zip(mapped) {
            let v = diagram.vertex_mut(id);
            [v.x_, v.y_] =
                endpoint.map_or_else(|| [c * v.x() + s * v.y(), c * v.y() - s * v.x()], |p| p.map(|x| x as f64));
        }
    }
    Ok(CheckedDiagram { diagram, initial_issue, issue, rotation })
}

/// The previous and next vertices must belong to the same oriented ring.
/// Passing these explicitly avoids guessing connectivity at touching contours.
pub fn point_cell_range(d: &Diagram, cell: &Cell, segments: &[Segment], previous: Point, next: Point) -> Option<Range> {
    let origin = source_point(cell, segments)?;
    let [a, b] = points(d, cell.get_incident_edge()?)?;
    if ![a, b].into_iter().all(|v| is_finite(v) && [v.x(), v.y()].into_iter().all(|x| x.abs() <= i64::MAX as f64)) {
        return None;
    }
    let query = if to_point(a) == origin { to_point(b) } else { to_point(a) };
    let unit = |[x, y]: Point| {
        let x = (x - origin[0]) as f64;
        let y = (y - origin[1]) as f64;
        let len = (x * x + y * y).sqrt();
        if len == 0. { [0., 0.] } else { [x / len, y / len] }
    };
    let [qx, qy] = unit(query);
    let project = |p| {
        let [x, y] = unit(p);
        (y * qx - x * qy, x * qx + y * qy)
    };
    let (an, at) = project(previous);
    let (cn, ct) = project(next);
    let inside = if (an > 0.) != (cn > 0.) { an > 0. } else { (an > 0.) == (ct < at) };
    if !inside {
        return None;
    }
    let mut range = None;
    for e in d.cell_edge_iterator(cell.id()) {
        if to_point(points(d, e)?[1]) == origin {
            let start = d.edge(e).ok()?.next().ok()?;
            range = (start != e).then_some((start, e))
        }
    }
    range
}

/// Geometry/VoronoiUtils.cpp, adapted there from CuraEngine by Tim Kuipers
/// and Ghostkeeper. The step is measured along the directrix.
pub fn discretize_parabola(focus: Point, line: Segment, start: Point, end: Point, step: i64, angle: f32) -> Vec<Point> {
    let [a, b] = ends(line);
    let sub = |p: Point, q: Point| [p[0] - q[0], p[1] - q[1]];
    let dot = |p: Point, q: Point| p[0] * q[0] + p[1] * q[1];
    let ab = sub(b, a);
    let size = (dot(ab, ab) as f64).sqrt() as i64;
    if size == 0 || step <= 0 {
        return vec![start, end];
    }
    let [sx, ex, px] = [start, end, focus].map(|p| dot(sub(p, a), ab) / size);
    let [x, y] = ab.map(|x| x as f64);
    let [u, v] = sub(focus, a).map(|x| x as f64);
    let t = (u * x + v * y) / (x * x + y * y);
    let foot = [(a[0] as f64 + t * x) as i64, (a[1] as f64 + t * y) as i64];
    let delta = sub(foot, focus);
    let d = (dot(delta, delta) as f64).sqrt() as i64;
    if d == 0 {
        return vec![start, end];
    }
    let [x, y] = delta.map(|x| x as f64);
    let len = (x * x + y * y).sqrt();
    let sample = |x: i64| {
        let [u, v] = rotate([x, x * x / (2 * d) + d / 2], -y / len, delta[0] as f64 / len);
        [u + foot[0], v + foot[1]]
    };
    let dir = if sx > ex { -1 } else { 1 };
    let mark = ((angle as f64 * 0.5).atan() * d as f64) as i64;
    let mut markers =
        [-mark * dir, 0, mark * dir].map(|x| ((sx - px) * dir < x * dir && x * dir < (ex - px) * dir).then_some(x));
    let mut out = vec![start];
    let count = ((ex - sx).abs() as f64 / step as f64).round() as i64;
    for i in 1..count {
        let x = sx + (ex - sx) * i / count - px;
        for marker in &mut markers {
            if marker.is_some_and(|m| m * dir < x * dir) {
                out.push(sample(marker.take().unwrap()))
            }
        }
        out.push(sample(x));
    }
    // The reference flushes the apex and final marker only.
    out.extend(markers[1..].iter().flatten().copied().map(sample));
    out.push(end);
    out
}

/// VoronoiUtils.cpp. The caller supplies successors within each ring, including wraparound.
pub fn source_point_index(cell: &Cell, successors: &[usize]) -> Option<usize> {
    let i = cell.source_index().usize();
    let &next = successors.get(i)?;
    if cell.contains_segment_startpoint() { Some(i) } else { cell.contains_segment_endpoint().then_some(next) }
}

/// Vertex portion of Geometry/VoronoiOffset.cpp annotate_inside_outside.
/// A segment site provides orientation. Point-only edges inherit it from their cells.
pub fn inside_vertices(d: &Diagram, segments: &[Segment]) -> Vec<bool> {
    use crate::utils::ctypes::ulp_comparison;
    let matches = |id: VertexId, p: Point| {
        let v = d.vertex(id).unwrap();
        ulp_comparison(v.x(), p[0] as f64, 128).is_eq() && ulp_comparison(v.y(), p[1] as f64, 128).is_eq()
    };
    let mut contour = vec![false; d.num_vertices()];
    let mut inside = vec![None; d.num_vertices()];
    let mut cells = vec![None; d.num_cells()];
    let sites = |id: EdgeId| {
        let e = d.edge(id).unwrap();
        [e, d.edge(e.twin().unwrap()).unwrap()].map(|h| d.cell(h.cell().unwrap()).unwrap())
    };
    for e in d.edges() {
        let Some(a) = e.vertex0() else { continue };
        let [l, r] = sites(e.id());
        let on_site = source_point(l, segments)
            .map_or_else(|| ends(segments[l.source_index().usize()]).iter().any(|&p| matches(a, p)), |p| matches(a, p));
        contour[a.usize()] |= on_site;
        if e.is_secondary() {
            let b = d.edge_get_vertex1(e.id()).unwrap();
            let p = source_point(l, segments).or_else(|| source_point(r, segments)).unwrap();
            let endpoint = if matches(a, p) { a } else { b.unwrap_or(a) };
            contour[endpoint.usize()] = true;
        }
    }
    let mut unresolved = Vec::new();
    for e in d.edges() {
        let Some(a) = e.vertex0() else { continue };
        let pair = sites(e.id());
        let Some(b) = d.edge_get_vertex1(e.id()).unwrap() else {
            if e.is_primary() {
                inside[a.usize()] = Some(false)
            }
            for c in pair {
                if c.contains_point() {
                    cells[c.id().usize()] = Some(false)
                }
            }
            continue;
        };
        let Some([x, y, u, v]) = pair.iter().find_map(|c| source_segment(c, segments)) else {
            unresolved.push((a.usize(), b.usize(), pair.map(|c| c.id().usize())));
            continue;
        };
        if contour[b.usize()] {
            continue;
        }
        let q = d.vertex(b).unwrap();
        let value = (q.x() - x as f64) * (v - y) as f64 <= (q.y() - y as f64) * (u - x) as f64;
        inside[b.usize()] = Some(value);
        if !contour[a.usize()] {
            inside[a.usize()] = Some(value)
        }
        for c in pair {
            if c.contains_point() {
                cells[c.id().usize()] = Some(value)
            }
        }
    }
    for (a, b, [i, j]) in unresolved {
        if let Some(value) = cells[i].or(cells[j]).or(inside[a]) {
            inside[a] = Some(value);
            inside[b] = Some(value);
            cells[i] = Some(value);
            cells[j] = Some(value);
        }
    }
    inside.into_iter().map(|v| v == Some(true)).collect()
}
