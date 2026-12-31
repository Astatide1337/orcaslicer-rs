//! Emboss.cpp and NSVGUtils.cpp. Shape coordinates are integer font or drawing units.
use orca_geometry::{ExPolygon, Point, Polygon, Transformation, Vec3d, triangulation, union, union_ex};
use orca_geometry::{Join, MultiPoint, offset_ex};
use orca_mesh::IndexedTriangleSet;
use usvg::tiny_skia_path::PathSegment;

pub fn polygons_to_model(
    shape: &[ExPolygon],
    front: Transformation,
    direction: Vec3d,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<IndexedTriangleSet, &'static str> {
    let rings = || shape.iter().flat_map(|p| std::iter::once(&p.contour).chain(&p.holes));
    let points: Vec<_> = rings().flat_map(|p| p.points.iter().copied()).collect();
    if !progress(0, points.len()) {
        return Err("emboss cancelled");
    }
    if rings().any(|r| r.points.len() < 3) {
        return Err("invalid emboss ring");
    }
    let changes = triangulation::create_changes(&points);
    let mut vertices = vec![];
    let mut back = vec![];
    for (i, (&point, &index)) in points.iter().zip(&changes).enumerate() {
        if i % 1024 == 0 && !progress(i, points.len()) {
            return Err("emboss cancelled");
        }
        if index != vertices.len() {
            continue;
        }
        let p = front.transform_point([point.x as f64, point.y as f64, 0.]);
        vertices.push(p.map(|x| x as f32));
        back.push(std::array::from_fn(|j| (p[j] + direction[j]) as f32));
    }
    let n = vertices.len();
    vertices.extend(back);
    let triangles = triangulation::triangulate_expolygons(shape);
    let mut faces = Vec::with_capacity((points.len() + triangles.len()) * 2);
    for &[a, b, c] in &triangles {
        faces.push([changes[a], changes[c], changes[b]])
    }
    for t in triangles {
        faces.push(t.map(|i| changes[i] + n))
    }
    let mut offset = 0;
    for ring in rings() {
        let end = offset + ring.points.len();
        let mut prev = changes[end - 1];
        for &i in &changes[offset..end] {
            if i != prev {
                faces.extend([[i, i + n, prev], [prev + n, prev, i + n]]);
                prev = i
            }
        }
        offset = end;
    }
    IndexedTriangleSet::new(vertices, faces).map_err(|_| "invalid emboss volume")
}
type P = [f32; 2];
fn mid(a: P, b: P) -> P {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
}
fn point([x, y]: P, scale: f64) -> Point {
    Point::new((x as f64 * scale).round() as i64, (y as f64 * scale).round() as i64)
}
fn cubic(out: &mut Vec<Point>, [a, b, c, d]: [P; 4], tol: f32, depth: u8) {
    let dx = d[0] - a[0];
    let dy = d[1] - a[1];
    let det = |p: P| ((p[0] - d[0]) * dy - (p[1] - d[1]) * dx).abs();
    if (det(b) + det(c)).powi(2) < tol * (dx * dx + dy * dy) {
        out.push(point(d, 1.));
        return;
    }
    if depth == 1 {
        return;
    }
    let ab = mid(a, b);
    let bc = mid(b, c);
    let cd = mid(c, d);
    let abc = mid(ab, bc);
    let bcd = mid(bc, cd);
    let m = mid(abc, bcd);
    cubic(out, [a, ab, abc, m], tol, depth - 1);
    cubic(out, [m, bcd, cd, d], tol, depth - 1)
}
/// Visible filled paths, measured in SVG pixels before scaling. Y increases upwards.
pub fn svg_polygons(
    data: &[u8],
    scale: f64,
    tolerance: f32,
    mut progress: impl FnMut(usize) -> bool,
) -> Result<Vec<Polygon>, &'static str> {
    if !(scale > 0. && scale.is_finite() && tolerance > 0. && tolerance.is_finite()) {
        return Err("invalid SVG parameters");
    }
    let tree = orca_project::parse_svg(data).map_err(|_| "invalid SVG")?;
    let mut nodes: Vec<_> = tree.root().children().iter().rev().collect();
    let mut polygons = vec![];
    let mut count = 0;
    while let Some(node) = nodes.pop() {
        if let usvg::Node::Group(g) = node {
            nodes.extend(g.children().iter().rev());
            continue;
        }
        let usvg::Node::Path(path) = node else { continue };
        if !path.is_visible() || path.fill().is_none() {
            continue;
        }
        let map = |mut p: usvg::tiny_skia_path::Point| {
            path.abs_transform().map_point(&mut p);
            [p.x, p.y]
        };
        let mut points = vec![];
        let mut prev = [0.; 2];
        let finish = |points: &mut Vec<Point>, polygons: &mut Vec<Polygon>| {
            points.dedup();
            if points.len() > 1 && points.first() == points.last() {
                points.pop();
            }
            for p in points.iter_mut() {
                p.y = p.y.saturating_neg()
            }
            if points.len() >= 3 { polygons.push(Polygon::new(std::mem::take(points))) } else { points.clear() }
        };
        let first = polygons.len();
        for seg in path.data().segments() {
            if count > 1_000_000 {
                return Err("SVG too complex");
            }
            if !progress(count) {
                return Err("emboss cancelled");
            }
            let before = points.len();
            match seg {
                PathSegment::MoveTo(p) => {
                    finish(&mut points, &mut polygons);
                    prev = map(p);
                    points.push(point(prev, scale))
                }
                PathSegment::LineTo(p) => {
                    prev = map(p);
                    points.push(point(prev, scale))
                }
                PathSegment::CubicTo(b, c, d) => {
                    let d = map(d);
                    cubic(&mut points, [prev, map(b), map(c), d].map(|p| p.map(|x| x * scale as f32)), tolerance, 10);
                    prev = d
                }
                PathSegment::QuadTo(b, d) => {
                    let b = map(b);
                    let d = map(d);
                    let ctl = |a: P| std::array::from_fn(|i| (a[i] + 2. * b[i]) / 3.);
                    cubic(
                        &mut points,
                        [prev, ctl(prev), ctl(d), d].map(|p| p.map(|x| x * scale as f32)),
                        tolerance,
                        10,
                    );
                    prev = d
                }
                PathSegment::Close => finish(&mut points, &mut polygons),
            }
            count += points.len().saturating_sub(before);
        }
        finish(&mut points, &mut polygons);
        polygons[first..].reverse();
    }
    Ok(polygons)
}

struct Outline {
    rings: Vec<Polygon>,
    points: Vec<Point>,
    last: P,
    flat: f32,
}
impl Outline {
    // stbtt__tesselate_cubic uses the squared control polygon length
    // minus the squared chord, not the SVG flatness test.
    fn bezier(&mut self, [a, b, c, d]: [P; 4], depth: u8) {
        if depth > 16 {
            return;
        }
        let length = |p: P, q: P| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
        let long = length(a, b) + length(b, c) + length(c, d);
        let short = length(a, d);
        if long * long - short * short > self.flat * self.flat {
            let ab = mid(a, b);
            let bc = mid(b, c);
            let cd = mid(c, d);
            let x = mid(ab, bc);
            let y = mid(bc, cd);
            let center = mid(x, y);
            self.bezier([a, ab, x, center], depth + 1);
            self.bezier([center, y, cd, d], depth + 1);
        } else {
            self.points.push(point(d, 1000.));
        }
    }

    fn quad(&mut self, a: P, b: P, c: P, depth: u8) {
        if depth > 16 {
            return;
        }
        let m: P = std::array::from_fn(|i| (a[i] + 2. * b[i] + c[i]) * 0.25);
        let d = mid(a, c);
        if (d[0] - m[0]).powi(2) + (d[1] - m[1]).powi(2) > self.flat * self.flat {
            self.quad(a, mid(a, b), m, depth + 1);
            self.quad(m, mid(b, c), c, depth + 1)
        } else {
            self.points.push(point(c, 1000.))
        }
    }
}
impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.last = [x.floor(), y.floor()];
        self.points.push(point(self.last, 1000.))
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.move_to(x, y)
    }
    fn quad_to(&mut self, x: f32, y: f32, a: f32, b: f32) {
        let end = [a.floor(), b.floor()];
        self.quad(self.last, [x, y], end, 0);
        self.last = end;
    }
    fn curve_to(&mut self, x: f32, y: f32, u: f32, v: f32, a: f32, b: f32) {
        let end = [a.trunc(), b.trunc()];
        self.bezier([self.last, [x.trunc(), y.trunc()], [u.trunc(), v.trunc()], end], 0);
        self.last = end;
    }
    fn close(&mut self) {
        if self.points.first() == self.points.last() {
            self.points.pop();
        }
        self.points.reverse();
        if self.points.len() >= 3 {
            self.rings.push(Polygon::new(std::mem::take(&mut self.points)))
        } else {
            self.points.clear()
        }
    }
}
// Emboss::heal_polygons cleans near-collinear vertices between its two unions.
fn clean_glyph_ring(points: &mut Vec<Point>) {
    const DISTANCE_SQUARED: f64 = 1.415 * 1.415;
    let n = points.len();
    if n < 3 {
        points.clear();
        return;
    }
    let mut next: Vec<_> = (0..n).map(|i| (i + 1) % n).collect();
    let mut prev: Vec<_> = (0..n).map(|i| (i + n - 1) % n).collect();
    let mut done = vec![false; n];
    let close = |a: Point, b: Point| {
        let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
        dx * dx + dy * dy <= DISTANCE_SQUARED
    };
    let same_line = |a: Point, b: Point, c: Point| {
        let coordinate = |p: Point| if (a.x - b.x).abs() > (a.y - b.y).abs() { p.x } else { p.y };
        let [x, y, z] = [a, b, c].map(coordinate);
        let (p, start, end) = if (x > y) == (x < z) {
            (a, b, c)
        } else if (y > x) == (y < z) {
            (b, a, c)
        } else {
            (c, a, b)
        };
        let (a, b) = ((start.y - end.y) as f64, (end.x - start.x) as f64);
        let cross = a * p.x as f64 + b * p.y as f64 - (a * start.x as f64 + b * start.y as f64);
        cross * cross / (a * a + b * b) < DISTANCE_SQUARED
    };
    let mut len = n;
    let mut i = 0;
    while !done[i] && next[i] != prev[i] {
        let (before, after) = (prev[i], next[i]);
        let (a, b, c) = (points[before], points[i], points[after]);
        let remove = if close(a, b) {
            1
        } else if close(a, c) {
            2
        } else {
            usize::from(same_line(a, b, c))
        };
        if remove == 0 {
            done[i] = true;
            i = after;
        } else {
            let successor = if remove == 2 { next[after] } else { after };
            next[before] = successor;
            prev[successor] = before;
            done[before] = false;
            i = before;
            len -= remove;
        }
    }
    if len < 3 {
        points.clear();
    } else {
        *points = (0..len)
            .map(|_| {
                let point = points[i];
                i = next[i];
                point
            })
            .collect();
    }
}

#[derive(Debug)]
pub struct Glyph {
    pub letter: char,
    pub shape: Vec<ExPolygon>,
}
/// Emboss::get_text_shape_scale converts 1000 integer steps per font unit to mm.
pub fn text_scale(data: &[u8], size_mm: f32) -> Result<f64, &'static str> {
    text_scale_at(data, size_mm, 0)
}

pub fn text_scale_at(data: &[u8], size_mm: f32, index: u32) -> Result<f64, &'static str> {
    let face = ttf_parser::Face::parse(data, index).map_err(|_| "invalid font")?;
    Ok(f64::from(size_mm) / f64::from(face.units_per_em()) * 0.001)
}

/// Centered TrueType and CFF outlines. Font units are multiplied by 1000.
pub fn text_shapes(
    data: &[u8],
    text: &str,
    size_mm: f32,
    gap: i32,
    progress: impl FnMut(usize, usize) -> bool,
) -> Result<Vec<Glyph>, &'static str> {
    layout_text(
        data,
        text,
        size_mm,
        &orca_model::FontProperties { char_gap: Some(gap), ..Default::default() },
        progress,
    )
}

pub fn spacing_limit_at(data: &[u8], index: u32) -> Option<i32> {
    ttf_parser::Face::parse(data, index).ok().map(|face| i32::from(face.tables().hhea.ascender) / 2)
}

pub fn layout_text(
    data: &[u8],
    text: &str,
    size_mm: f32,
    props: &orca_model::FontProperties,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Vec<Glyph>, &'static str> {
    let face = ttf_parser::Face::parse(data, props.collection_number.unwrap_or(0)).map_err(|_| "invalid font")?;
    let ascent = face.tables().hhea.ascender;
    let flat = (ascent as f32 * 0.0125 / size_mm).max(0.0125);
    let hhea = face.tables().hhea;
    let height = (i64::from(ascent) - i64::from(hhea.descender)
        + i64::from(hhea.line_gap)
        + i64::from(props.line_gap.unwrap_or(0)))
        * 1000;
    let mut baseline = 0;
    let mut cursor = 0;
    let mut letters = vec![];
    for (i, letter) in text.char_indices() {
        if !progress(i, text.len()) {
            return Err("emboss cancelled");
        }
        if matches!(letter, '\n' | '\r') {
            if letter == '\n' {
                cursor = 0;
                baseline -= height;
            }
            letters.push(Glyph { letter, shape: vec![] });
            continue;
        }
        let mut shape = vec![];
        if let Some(id) = face.glyph_index(if letter == '\t' { ' ' } else { letter }) {
            let mut path = Outline { rings: vec![], points: vec![], last: [0.; 2], flat };
            face.outline_glyph(id, &mut path);
            let mut rings = union(&path.rings);
            for ring in &mut rings {
                clean_glyph_ring(&mut ring.points);
            }
            rings.retain(|ring| ring.points.len() >= 3);
            shape = union_ex(&rings);
            if let Some(boldness) = props.boldness.filter(|v| v.is_finite()) {
                shape = union_ex(&offset_ex(
                    &shape,
                    (f64::from(boldness) / 0.001 / f64::from(size_mm)) as f32,
                    Join::MITER,
                ));
            }
            for p in &mut shape {
                for r in std::iter::once(&mut p.contour).chain(&mut p.holes) {
                    if let Some(skew) = props.skew.filter(|v| v.is_finite()) {
                        for point in &mut r.points {
                            point.x += (point.y as f64 * f64::from(skew)).round() as i64;
                        }
                    }
                    r.translate(Point::new(cursor, baseline))
                }
            }
            cursor += (i64::from(face.glyph_hor_advance(id).unwrap_or(0)) + i64::from(props.char_gap.unwrap_or(0)))
                * if letter == '\t' { 4000 } else { 1000 };
        }
        letters.push(Glyph { letter, shape })
    }
    let extent = |line: &[Glyph]| {
        let mut xs = line.iter().flat_map(|l| &l.shape).flat_map(|p| &p.contour.points).map(|p| p.x);
        xs.next().map(|x| xs.fold((x, x), |(lo, hi), x| (lo.min(x), hi.max(x))))
    };
    if let Some((lo, hi)) = extent(&letters) {
        use orca_model::{HorizontalAlign as H, VerticalAlign as V};
        let y = match props.align.1 {
            V::Bottom => -baseline,
            V::Top => -i64::from(ascent) * 1000,
            V::Center => -(ascent as f64 * 1000. / 3.).round() as i64 - baseline / 2,
        } as f32 as i64;
        for line in letters.split_mut(|l| l.letter == '\n') {
            let Some((left, right)) = extent(line) else { continue };
            let spare = hi - lo - (right - left);
            let x = match props.align.0 {
                H::Left => 0,
                H::Center => -((lo + hi) / 2) + spare / 2,
                H::Right => -hi + spare,
            };
            let offset = Point::new(x, y);
            for p in line.iter_mut().flat_map(|l| &mut l.shape) {
                for r in std::iter::once(&mut p.contour).chain(&mut p.holes) {
                    r.translate(offset);
                }
            }
        }
    }
    Ok(letters)
}

pub mod surface;
