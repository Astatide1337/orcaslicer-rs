//! Geometry/MedialAxis.cpp
use crate::{Coord, ExPolygon, Join, Line, MultiPoint, Point, Scale, ThickPolyline, closing_ex};
use orca_voronoi::{
    BvError, Diagram, EdgeId,
    slicer::{Segment, construct_checked, inside_vertices, source_point},
};
use std::f64::consts::{PI, TAU};

fn point(d: &Diagram, id: EdgeId) -> Point {
    let v = d.vertex(d.edge(id).unwrap().vertex0().unwrap()).unwrap();
    Point::rounded(v.x(), v.y())
}

struct Skeleton<'a> {
    d: &'a Diagram,
    lines: &'a [Line],
    segments: &'a [Segment],
    epsilon: f64,
    min: f64,
    max: f64,
}
impl Skeleton<'_> {
    fn validate(&self, id: EdgeId) -> Option<[f64; 2]> {
        let d = self.d;
        let twin = d.edge(id).ok()?.twin().ok()?;
        let [a, b] = [id, twin].map(|i| point(d, i));
        let [l, r] = [id, twin].map(|i| d.cell(d.edge(i).unwrap().cell().unwrap()).unwrap());
        let [left, right] = [l, r].map(|c| self.lines[c.source_index().usize()]);
        let [w0, w1] = [(r, right, a), (l, left, b)].map(|(cell, line, p)| {
            2. * source_point(cell, self.segments)
                .map_or_else(|| line.distance_to(p), |[x, y]| Point::new(x, y).distance_to(p))
        });
        let narrow = w0 < self.epsilon || w1 < self.epsilon;
        if l.contains_segment() && r.contains_segment() {
            let mut angle = (right.orientation() - left.orientation()).abs();
            if angle > PI {
                angle = TAU - angle
            }
            if PI - angle > PI / 8. && (narrow || a.distance_to(b) >= self.min) {
                return None;
            }
        } else if narrow {
            return None;
        }
        ((w0 >= self.min || w1 >= self.min) && (w0 <= self.max || w1 <= self.max)).then_some([w0, w1])
    }
}

fn extend(d: &Diagram, active: &mut [Option<[f64; 2]>], mut id: EdgeId, path: &mut ThickPolyline) {
    loop {
        let twin = d.edge(id).unwrap().twin().unwrap();
        let mut neighbors = d.edge_rot_next_iterator(twin).filter(|n| active[n.usize() / 2].is_some());
        let Some(next) = neighbors.next() else {
            path.endpoints[1] = true;
            return;
        };
        if neighbors.next().is_some() {
            return;
        }
        let mut widths = active[next.usize() / 2].take().unwrap();
        if next.usize() % 2 == 1 {
            widths.reverse()
        }
        path.width.extend(widths);
        path.path.points.push(point(d, d.edge(next).unwrap().twin().unwrap()));
        id = next;
    }
}

pub fn medial_axis(poly: &ExPolygon, min: f64, max: f64, scale: Scale) -> Result<Vec<ThickPolyline>, BvError> {
    let epsilon = scale.scaled_epsilon();
    let segments_for = |lines: &[Line]| lines.iter().map(|l| [l.a.x, l.a.y, l.b.x, l.b.y]).collect::<Vec<_>>();
    let mut lines: Vec<_> = poly.lines().collect();
    let mut segments = segments_for(&lines);
    let mut checked = construct_checked(&segments)?;
    if checked.issue.is_some() {
        let delta = (2. * epsilon) as f32;
        lines = closing_ex(std::slice::from_ref(poly), delta, delta, Join::default())
            .iter()
            .flat_map(ExPolygon::lines)
            .collect();
        segments = segments_for(&lines);
        checked = orca_voronoi::slicer::validate_and_repair(checked.diagram, &segments)?;
    }
    let d = &checked.diagram;
    let inside = inside_vertices(d, &segments);
    let skeleton = Skeleton { d, lines: &lines, segments: &segments, epsilon, min, max };
    let mut active: Vec<_> = d
        .edges()
        .chunks_exact(2)
        .map(|pair| {
            let a = pair[0].vertex0()?;
            let b = pair[1].vertex0()?;
            if pair[0].is_primary() && (inside[a.usize()] || inside[b.usize()]) {
                skeleton.validate(pair[0].id())
            } else {
                None
            }
        })
        .collect();
    let mut result = Vec::new();
    let mut reverse = ThickPolyline::default();
    for i in 0..active.len() {
        let Some(widths) = active[i].take() else { continue };
        let id = d.edges()[2 * i].id();
        let twin = d.edges()[2 * i + 1].id();
        let mut path = ThickPolyline::default();
        path.path.points.extend([point(d, id), point(d, twin)]);
        path.width.extend(widths);
        extend(d, &mut active, id, &mut path);
        // ThickPolyline::clear preserves the endpoint flags across seeds.
        reverse.path.points.clear();
        reverse.width.clear();
        extend(d, &mut active, twin, &mut reverse);
        path.path.points.splice(..0, reverse.path.points.iter().rev().copied());
        path.width.splice(..0, reverse.width.iter().rev().copied());
        path.endpoints[0] = reverse.endpoints[1];
        if path.path.points.first() == path.path.points.last() {
            path.endpoints = [false; 2]
        }
        result.push(path);
    }
    Ok(result)
}

impl ExPolygon {
    /// ExPolygon.cpp extends and prunes the raw Geometry::MedialAxis paths.
    pub fn medial_axis(&self, min: f64, max: f64, scale: Scale) -> Result<Vec<ThickPolyline>, BvError> {
        let mut paths = medial_axis(self, min, max, scale)?;
        let max_width = paths.iter().flat_map(|p| p.width.iter()).fold(0f32, |w, &v| w.max(v as f32)) as f64;
        let count = paths.len();
        paths.retain_mut(|p| {
            let pts = &mut p.path.points;
            let last = pts.len() - 1;
            // Compute both intersections before changing either endpoint.
            let extend_end = |i: usize, j: usize, front: bool| {
                let end = pts[i];
                if self.on_boundary(end, scale.scaled_epsilon()) {
                    return end;
                }
                let [x, y] = [end.x as f64, end.y as f64];
                let mut a = pts[j].x as f64;
                let mut b = pts[j].y as f64;
                if last == 1 {
                    a = (x + a) * 0.5;
                    b = (y + b) * 0.5
                }
                let dx = x - a;
                let dy = y - b;
                let len = (dx * dx + dy * dy).sqrt();
                if len == 0. {
                    return end;
                }
                let outer = Point::new((x + dx / len * max) as Coord, (y + dy / len * max) as Coord);
                let inner = Point::new(a as Coord, b as Coord);
                let line = if front { Line::new(outer, inner) } else { Line::new(inner, outer) };
                self.contour.intersection(line).unwrap_or(end)
            };
            let a = if p.endpoints[0] { extend_end(0, 1, true) } else { pts[0] };
            let b = if p.endpoints[1] { extend_end(last, last - 1, false) } else { pts[last] };
            pts[0] = a;
            pts[last] = b;
            p.endpoints == [false; 2] || p.path.length() >= max_width * 2.
        });
        if paths.len() != count {
            reconnect(&mut paths)
        }
        Ok(paths)
    }
}

fn reconnect(paths: &mut Vec<ThickPolyline>) {
    let mut i = 0;
    while i < paths.len() {
        if paths[i].endpoints != [true; 2] {
            let mut j = i + 1;
            while j < paths.len() {
                let (left, right) = paths.split_at_mut(j);
                let a = &mut left[i];
                let b = &mut right[0];
                let p = &a.path.points;
                let q = &b.path.points;
                if p.last() == q.last() {
                    b.reverse()
                } else if p.first() == q.last() {
                    a.reverse();
                    b.reverse()
                } else if p.first() == q.first() {
                    a.reverse()
                } else if p.last() != q.first() {
                    j += 1;
                    continue;
                }
                a.path.points.extend_from_slice(&b.path.points[1..]);
                a.width.append(&mut b.width);
                a.endpoints[1] = b.endpoints[1];
                paths.remove(j);
                j = i + 1;
            }
        }
        i += 1;
    }
}
