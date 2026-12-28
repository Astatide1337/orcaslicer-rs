//! Arachne/utils/ExtrusionLine.cpp and PolylineStitcher.hpp.
use orca_geometry::{Coord, Line, Point, Polygon, Scale, ThickPolyline};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Junction {
    pub p: Point,
    pub width: Coord,
    pub perimeter_index: usize,
}
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct ExtrusionLine {
    pub inset: usize,
    pub odd: bool,
    pub closed: bool,
    pub junctions: Vec<Junction>,
}
pub(crate) fn squared(a: Point, b: Point) -> Coord {
    let d = a - b;
    d.x * d.x + d.y * d.y
}
pub(crate) fn length(a: Point, b: Point) -> Coord {
    (squared(a, b) as f64).sqrt() as Coord
}
pub(crate) fn cross(a: Point, b: Point) -> Coord {
    a.x * b.y - a.y * b.x
}
fn area_error(a: Junction, b: Junction, c: Junction) -> Coord {
    let ab = length(a.p, b.p);
    let bc = length(b.p, c.p);
    let diff = (b.width - a.width).abs().max((c.width - b.width).abs());
    if diff <= 1 {
        return diff * ab.min(bc);
    }
    let area = ab * ((a.width + b.width) / 2) + bc * ((b.width + c.width) / 2);
    (area - (area / (ab + bc)) * length(a.p, c.p)).abs()
}
impl ExtrusionLine {
    pub fn length(&self) -> Coord {
        let j = &self.junctions;
        let mut sum = j.windows(2).map(|p| length(p[0].p, p[1].p)).sum::<Coord>();
        if self.closed && !j.is_empty() {
            sum += length(j[0].p, j.last().unwrap().p)
        }
        sum
    }
    pub fn area(&self) -> f64 {
        let j = &self.junctions;
        if j.len() < 3 {
            return 0.;
        }
        let mut prev = j.last().unwrap().p;
        let mut area = 0.;
        for q in j {
            area += prev.cross(q.p);
            prev = q.p
        }
        area * 0.5
    }
    pub fn is_contour(&self) -> bool {
        self.closed && self.area() < 0.
    }
    pub fn to_points(&self) -> Vec<Point> {
        self.junctions.iter().map(|j| j.p).collect()
    }
    /// Convert a closed ring, omitting its repeated final junction.
    pub fn to_polygon(&self) -> Polygon {
        Polygon { points: self.junctions.iter().take(self.junctions.len().saturating_sub(1)).map(|j| j.p).collect() }
    }
    pub fn to_thick_polyline(&self) -> ThickPolyline {
        let mut result = ThickPolyline::default();
        result.path.points.extend(self.junctions.iter().map(|j| j.p));
        for pair in self.junctions.windows(2) {
            result.width.extend([pair[0].width as f64, pair[1].width as f64])
        }
        result
    }
    pub fn simplify(&mut self, small2: Coord, error2: Coord, max_area: Coord, scale: Scale) {
        let j = &self.junctions;
        let n = j.len();
        if n <= if self.closed { 3 } else { 2 } {
            return;
        }
        let tol = scale.scaled_epsilon() as Coord;
        let mut out = vec![j[0]];
        let mut prev = j[0];
        let mut prior = if self.closed { j[n - 2] } else { prev };
        // Accumulate the shoelace area over consecutive removals.
        let mut area = cross(prev.p, j[1].p);
        for i in 1..n - usize::from(!self.closed) {
            let mut cur = if i + 1 == n { out[0] } else { j[i] };
            if self.closed && out.len() + n - i <= 3 {
                out.push(cur);
                continue;
            }
            let next = if self.closed && i + 2 >= n && i + 2 - n < out.len() { out[i + 2 - n] } else { j[i + 1] };
            let blade = cross(cur.p, next.p);
            area += blade;
            let len2 = squared(cur.p, prev.p);
            let base = squared(next.p, prev.p);
            if len2 < scale.scaled(0.005).pow(2) || base == 0 {
                continue;
            }
            let cut = (area + cross(next.p, prev.p)) as f64;
            let height = (cut * cut / base as f64) as Coord;
            if height <= tol * tol
                && Line::new(prev.p, next.p).closest(cur.p, true).0.sqrt() <= tol as f64
                && area_error(prev, cur, next) <= max_area
            {
                continue;
            }
            if len2 < small2 && height <= error2 {
                if squared(cur.p, next.p) <= 4 * small2 {
                    continue;
                }
                if let Some(p) = Line::new(prior.p, prev.p).intersection_infinite(Line::new(cur.p, next.p))
                    && Line::new(prev.p, cur.p).closest(p, true).0 <= error2 as f64
                    && [prev.p, cur.p].iter().all(|q| {
                        let d = p - *q;
                        d.x.abs() <= small2
                            && d.y.abs() <= small2
                            && d.x as i128 * d.x as i128 + d.y as i128 * d.y as i128 <= small2 as i128
                    })
                {
                    out.pop();
                    prev = prior;
                    cur.p = p;
                }
            }
            area = blade;
            prior = prev;
            prev = cur;
            out.push(cur)
        }
        if self.closed {
            out[0].p = out.last().unwrap().p
        } else {
            out.push(j[n - 1])
        }
        self.junctions = out;
    }
}

/// WallToolPaths.cpp stitchToolPaths, for a single inset.
pub fn stitch(lines: &[ExtrusionLine], width: Coord, scale: Scale) -> Vec<ExtrusionLine> {
    let dist = width - 1;
    let snap = scale.scaled(0.01);
    let mut grid = HashMap::<_, Vec<_>>::new();
    for (i, line) in lines.iter().enumerate() {
        let j = &line.junctions;
        if j.is_empty() {
            continue;
        }
        for k in [0, j.len() - 1] {
            let p = j[k].p;
            grid.entry((p.x / dist, p.y / dist)).or_default().push((i, k, p));
        }
    }
    let mut used = vec![false; lines.len()];
    let mut result = Vec::new();
    let mut polygons = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if used[i] || line.junctions.is_empty() {
            continue;
        }
        used[i] = true;
        let mut chain = line.clone();
        let mut prefer_close = line.odd;
        let mut closed = false;
        for reverse in [false, true] {
            if reverse {
                chain.junctions.reverse()
            }
            let mut total = chain.length();
            let j = &mut chain.junctions;
            loop {
                let from = j.last().unwrap().p;
                let mut best = None;
                let mut min = Coord::MAX;
                'search: for y in (from.y - dist) / dist..=(from.y + dist) / dist {
                    for x in (from.x - dist) / dist..=(from.x + dist) / dist {
                        let Some(cell) = grid.get(&(x, y)) else { continue };
                        // libstdc++ inserts equivalent multimap keys at the front.
                        for &(idx, k, p) in cell.iter().rev() {
                            let mut d = length(from, p);
                            if d > dist {
                                continue;
                            }
                            let closing = squared(p, j[0].p) < snap * snap;
                            if closing {
                                if total + d < 3 * dist || j.len() <= 2 {
                                    continue;
                                }
                                d += if prefer_close { -snap } else { snap };
                            } else if used[idx] {
                                continue;
                            }
                            if (!lines[idx].odd && ((k != 0) != reverse)) || chain.odd != lines[idx].odd {
                                continue;
                            }
                            if d < min {
                                min = d;
                                best = Some((idx, k, p));
                                closed = closing
                            }
                            if d < snap {
                                break 'search;
                            }
                        }
                    }
                }
                let Some((idx, k, p)) = best else { break };
                if closed {
                    break;
                }
                let old = j.len();
                let skip = usize::from(length(from, p) < snap);
                let other = &lines[idx].junctions;
                if k == 0 {
                    j.extend(other.iter().skip(skip))
                } else {
                    j.extend(other.iter().rev().skip(skip))
                }
                total += j[old - 1..].windows(2).map(|a| length(a[0].p, a[1].p)).sum::<Coord>();
                prefer_close &= !lines[idx].odd;
                used[idx] = true;
            }
            if closed {
                if reverse {
                    j.reverse()
                }
                break;
            }
        }
        let j = &mut chain.junctions;
        if closed {
            let last = j.last().unwrap().p;
            if j[0].p != last && last.distance_to(j[0].p) < dist as f64 {
                j.push(j[0])
            }
            chain.closed = true;
            polygons.push(chain)
        } else {
            if !line.odd {
                j.reverse()
            }
            result.push(chain)
        }
    }
    result.extend(polygons);
    result
}

/// Both overloads of ExtrusionLine.cpp extrusion_paths_append. The caller
/// supplies thick_polyline_to_multi_path with its extrusion role and flow.
pub enum ExtrusionSource<'a> {
    Line(&'a ExtrusionLine),
    Clipped(&'a [orca_clipper2::z::Path64]),
}
pub fn extrusion_paths_append<T, I: IntoIterator<Item = T>>(
    dst: &mut Vec<T>,
    source: ExtrusionSource<'_>,
    scale: Scale,
    mut convert: impl FnMut(ThickPolyline, f32, f32) -> I,
) {
    let mut append = |path| dst.extend(convert(path, scale.scale(0.05) as f32, scale.scaled_epsilon() as f32));
    match source {
        ExtrusionSource::Line(line) => append(line.to_thick_polyline()),
        ExtrusionSource::Clipped(paths) => {
            for path in paths {
                let mut line = ThickPolyline::default();
                line.path.points.extend(path.iter().map(|j| Point::new(j.x, j.y)));
                for pair in path.windows(2) {
                    line.width.extend([pair[0].z as f64, pair[1].z as f64])
                }
                append(line);
            }
        }
    }
}
