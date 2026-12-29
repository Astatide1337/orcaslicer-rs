//! Emboss.cpp and NSVGUtils.cpp. Shape coordinates are integer font or drawing units.
use orca_geometry::MultiPoint;
use orca_geometry::{ExPolygon, Point, Polygon, Transformation, Vec3d, triangulation, union, union_ex};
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
    unsupported: bool,
}
impl Outline {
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
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        self.unsupported = true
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
#[derive(Debug)]
pub struct Glyph {
    pub letter: char,
    pub shape: Vec<ExPolygon>,
}
/// Centered single-line TrueType outlines. Font units are multiplied by 1000.
pub fn text_shapes(
    data: &[u8],
    text: &str,
    size_mm: f32,
    gap: i32,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Vec<Glyph>, &'static str> {
    let face = ttf_parser::Face::parse(data, 0).map_err(|_| "invalid font")?;
    let ascent = face.tables().hhea.ascender;
    let flat = (ascent as f32 * 0.0125 / size_mm).max(0.0125);
    let mut cursor = 0;
    let mut letters = vec![];
    for (i, letter) in text.char_indices() {
        if !progress(i, text.len()) {
            return Err("emboss cancelled");
        }
        if letter == '\n' {
            return Err("multiline layout required");
        }
        let mut shape = vec![];
        if let Some(id) = face.glyph_index(if letter == '\t' { ' ' } else { letter }) {
            let mut path = Outline { rings: vec![], points: vec![], last: [0.; 2], flat, unsupported: false };
            face.outline_glyph(id, &mut path);
            if path.unsupported {
                return Err("cubic font outlines required");
            }
            shape = union_ex(&union(&path.rings));
            for p in &mut shape {
                for r in std::iter::once(&mut p.contour).chain(&mut p.holes) {
                    r.translate(Point::new(cursor, 0))
                }
            }
            cursor += (i64::from(face.glyph_hor_advance(id).unwrap_or(0)) + i64::from(gap))
                * if letter == '\t' { 4000 } else { 1000 };
        }
        letters.push(Glyph { letter, shape })
    }
    let mut xs = letters.iter().flat_map(|l| &l.shape).flat_map(|p| &p.contour.points).map(|p| p.x);
    if let Some((lo, hi)) = xs.next().map(|x| xs.fold((x, x), |(l, h), x| (l.min(x), h.max(x)))) {
        let offset = Point::new(-((lo + hi) / 2), -(ascent as f64 * 1000. / 3.).round() as i64);
        for p in letters.iter_mut().flat_map(|l| &mut l.shape) {
            for r in std::iter::once(&mut p.contour).chain(&mut p.holes) {
                r.translate(offset)
            }
        }
    }
    Ok(letters)
}
