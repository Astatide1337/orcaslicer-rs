//! Format/svg.cpp profile sampling and 10 mm extrusion. The native constrained
//! triangulator does not reproduce OpenCASCADE face order.
use super::*;
use orca_geometry::{EndType, FillRule, Join, JoinType, Point, Polygon, offset_lines, triangulation, union_ex_filled};
use usvg::tiny_skia_path::{PathSegment, Point as P};

const MM: f32 = 25.4 / 96.;
const SCALE: f32 = 1_000_000.;
fn lerp(a: P, b: P, t: f32) -> P {
    P::from_xy((1. - t) * a.x + t * b.x, (1. - t) * a.y + t * b.y)
}
fn sample(out: &mut Vec<Point>, [a, b, c, d]: [P; 4]) -> Result<()> {
    let mut t = 0.;
    for _ in 0..9 {
        let q = lerp(b, c, t);
        let p = lerp(lerp(lerp(a, b, t), q, t), lerp(q, lerp(c, d, t), t), t);
        if !p.x.is_finite() || !p.y.is_finite() || p.x.abs().max(p.y.abs()) > 100_000. {
            return Err(bad());
        }
        let point = Point::new((p.x * SCALE) as i64, (-p.y * SCALE) as i64);
        if out.last().is_none_or(|v| (point.x - v.x).abs() >= 1000 || (point.y - v.y).abs() >= 1000) {
            out.push(point);
        }
        t += 1. / 9.;
    }
    Ok(())
}

fn profiles(path: &usvg::Path, budget: &mut usize) -> Result<Vec<Polygon>> {
    let map = |mut p: P| {
        path.abs_transform().map_point(&mut p);
        P::from_xy(p.x * MM, p.y * MM)
    };
    let mut rings = vec![];
    let mut open = vec![];
    let finish_open = |mut points: Vec<Point>, end: P| -> Result<Polygon> {
        if !end.x.is_finite() || !end.y.is_finite() || end.x.abs().max(end.y.abs()) > 100_000. {
            return Err(bad());
        }
        points.push(Point::new((end.x * SCALE) as i64, (-end.y * SCALE) as i64));
        Ok(Polygon::new(points))
    };
    let mut points = vec![];
    let mut a = P::default();
    let mut start = a;
    for segment in path.data().segments() {
        *budget = budget.checked_sub(1).ok_or_else(bad)?;
        let (b, c, d) = match segment {
            PathSegment::MoveTo(p) => {
                if !points.is_empty() {
                    open.push(finish_open(std::mem::take(&mut points), a)?);
                }
                a = map(p);
                start = a;
                continue;
            }
            PathSegment::LineTo(p) => {
                let d = map(p);
                (lerp(a, d, 1. / 3.), lerp(a, d, 2. / 3.), d)
            }
            PathSegment::QuadTo(p, q) => {
                let d = map(q);
                let p = map(p);
                (lerp(a, p, 2. / 3.), lerp(d, p, 2. / 3.), d)
            }
            PathSegment::CubicTo(p, q, r) => (map(p), map(q), map(r)),
            PathSegment::Close => (lerp(a, start, 1. / 3.), lerp(a, start, 2. / 3.), start),
        };
        sample(&mut points, [a, b, c, d])?;
        a = d;
        if matches!(segment, PathSegment::Close) && points.len() >= 3 {
            rings.push(Polygon::new(std::mem::take(&mut points)));
        }
    }
    if !points.is_empty() {
        open.push(finish_open(points, a)?);
    }
    if path.fill().is_none() {
        let stroke = path.stroke().ok_or_else(bad)?;
        let (x, y) = path.abs_transform().get_scale();
        let width = stroke.width().get() * (x + y) * 0.5 * MM * SCALE;
        if !width.is_finite() || width > 1e10 {
            return Err(bad());
        }
        let offset = |lines: &[Polygon], end| offset_lines(lines, width / 2., Join::new(JoinType::Miter, 2.), end, 0.);
        rings = offset(&rings, EndType::Joined);
        rings.extend(offset(&open, EndType::Square));
        return Ok(union_ex_filled(&rings, FillRule::NonZero)
            .into_iter()
            .flat_map(|p| std::iter::once(p.contour).chain(p.holes))
            .collect());
    } else {
        rings.extend(open);
    }
    Ok(rings)
}

fn extrude(mut rings: Vec<Polygon>) -> Result<IndexedTriangleSet> {
    let mut vertices = vec![];
    let mut faces = vec![];
    // Clipping removes collinear interpolation points. Retain them when a
    // simple outline already satisfies the triangulator's input conditions.
    let simple = if let [ring] = rings.as_slice() {
        let pts = &ring.points;
        let n = pts.len();
        let edge = |i| orca_geometry::Line::new(pts[i], pts[(i + 1) % n]);
        (3..=1024).contains(&n)
            && pts.iter().all(|p| p.x.abs() < 1_000_000_000 && p.y.abs() < 1_000_000_000)
            && (0..n).all(|i| {
                pts[i] != pts[(i + 1) % n]
                    && (i + 2..n)
                        .all(|j| (i == 0 && j == n - 1) || !orca_geometry::segments_intersect(edge(i), edge(j)))
            })
    } else {
        false
    };
    let polygons = if simple {
        let mut contour = rings.remove(0);
        contour.set_counter_clockwise(true);
        vec![orca_geometry::ExPolygon { contour, holes: vec![] }]
    } else {
        union_ex_filled(&rings, FillRule::EvenOdd)
    };
    for p in polygons {
        let base = vertices.len();
        for ring in std::iter::once(&p.contour).chain(&p.holes) {
            let first = vertices.len();
            for pt in &ring.points {
                let i = vertices.len();
                let j = if i + 2 == first + 2 * ring.points.len() { first } else { i + 2 };
                for z in [0., 10.] {
                    vertices.push([pt.x as f32 / SCALE, pt.y as f32 / SCALE, z]);
                }
                faces.extend([[i, j, j + 1], [j + 1, i + 1, i]]);
            }
        }
        for [a, b, c] in triangulation::triangulate(&p).into_iter().map(|f| f.map(|i| base + i * 2)) {
            faces.extend([[c, b, a], [a + 1, b + 1, c + 1]]);
        }
    }
    IndexedTriangleSet::new(vertices, faces).map_err(|_| bad())
}

// An external identifier may contain '>' inside either kind of quote.
fn no_internal_subset(declaration: &str) -> bool {
    let mut quote = None;
    for c in declaration.chars() {
        match quote {
            Some(q) if q == c => quote = None,
            Some(_) => {}
            None => match c {
                '\'' | '"' => quote = Some(c),
                '[' => return false,
                '>' => return true,
                _ => {}
            },
        }
    }
    false
}

/// Parses the XML and refuses oversized, deeply nested and unsupported documents.
fn document(data: &[u8], model: bool) -> Result<usvg::roxmltree::Document<'_>> {
    if data.len() > 8 << 20 {
        return Err(bad());
    }
    // NanoSVG ignores an SVG DOCTYPE. roxmltree never fetches the
    // external identifier. Keep internal subsets and entity declarations
    // disabled, and preserve the stricter emboss parser.
    let text = std::str::from_utf8(data).map_err(|_| bad())?;
    let allow_dtd = model && !text.contains("<!ENTITY") && text.split("<!DOCTYPE").skip(1).all(no_internal_subset);
    let doc = Document::parse_with_options(text, roxmltree::ParsingOptions { nodes_limit: 4_000_000, allow_dtd })
        .map_err(|_| bad())?;
    if doc
        .descendants()
        .any(|n| matches!(n.tag_name().name(), "image" | "text") || n.ancestors().take(129).count() > 128)
    {
        return Err(bad());
    }
    Ok(doc)
}

/// Shared parser for model import and emboss. External resource resolution is disabled.
pub fn parse_svg(data: &[u8]) -> Result<usvg::Tree> {
    outlines(&document(data, false)?)
}

fn outlines(doc: &usvg::roxmltree::Document) -> Result<usvg::Tree> {
    // Only the native model reader may ignore <use>. Never let the
    // fallback renderer expand references.
    if doc.descendants().any(|n| n.has_tag_name("use")) {
        return Err(bad());
    }
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    usvg::Tree::from_xmltree(doc, &options).map_err(|_| bad())
}

/// Geometry inspection also permits the approximate outline fallback.
pub fn load_svg(path: &Path) -> Result<Model> {
    read_svg(path, false)
}
/// CLI import accepts only the native NanoSVG / OCCT path.
pub fn load_svg_exact(path: &Path) -> Result<Model> {
    read_svg(path, true)
}
fn read_svg(path: &Path, strict: bool) -> Result<Model> {
    let mut data = vec![];
    std::fs::File::open(path)?.take((8 << 20) + 1).read_to_end(&mut data)?;
    let doc = document(&data, true)?;
    if let Some(model) = super::nano::parse(&doc, path) {
        return Ok(model);
    }
    if strict {
        let tag = doc.root_element().children().find(|n| n.is_element()).map_or("svg", |n| n.tag_name().name());
        return Err(Error::new(io::ErrorKind::Unsupported, format!("Unsupported SVG outline in <{tag}>")));
    }
    let tree = outlines(&doc)?;
    let mut model = Model::default();
    let obj = model.add_object();
    obj.input_file = path.to_string_lossy().into_owned();
    let mut budget = 50000usize;
    let mut nodes: Vec<_> = tree.root().children().iter().rev().collect();
    while let Some(node) = nodes.pop() {
        match node {
            usvg::Node::Group(g) => nodes.extend(g.children().iter().rev()),
            usvg::Node::Path(p) => {
                let mesh = extrude(profiles(p, &mut budget)?)?;
                if mesh.indices().is_empty() {
                    continue;
                }
                let n = obj.volumes.len();
                let input = obj.input_file.clone();
                let v = obj.add_volume(mesh, Kind::ModelPart);
                v.name = format!("part_{}", n + 1);
                v.source.input_file = input;
                v.source.object_idx = Some(0);
                v.source.volume_idx = Some(n);
            }
            _ => return Err(bad()),
        }
    }
    if obj.volumes.is_empty() {
        return Err(bad());
    }
    Ok(model)
}

#[test]
fn model_import_ignores_editor_metadata_and_unresolved_copies() {
    let rect = include_str!("../examples/fixtures/rect.svg");
    let path = Path::new("test.svg");
    let read = |s: &str| super::nano::parse(&document(s.as_bytes(), true).unwrap(), path).unwrap();
    let reference = read(rect);
    let original = &reference.objects[0].volumes[0].mesh;
    assert_eq!(original.indices().len(), 140);
    for input in [
        format!(
            r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">{rect}"#
        ),
        rect.replace(
            "<rect",
            r#"<sodipodi:namedview xmlns:sodipodi="http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd"/><rect"#,
        ),
        rect.replace("</svg>", r##"<use href="#a" x="50"/></svg>"##),
    ] {
        let model = read(&input);
        let parts = &model.objects[0].volumes;
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].mesh.vertices(), original.vertices());
        assert_eq!(parts[0].mesh.indices(), original.indices());
    }
}

#[test]
fn external_resources_and_entity_definitions_are_not_resolved() {
    assert!(document(br#"<!DOCTYPE svg SYSTEM 'a>b'><svg/>"#, true).is_ok());
    assert!(document(br#"<!DOCTYPE svg SYSTEM "a>b" [<!ELEMENT svg ANY>]><svg/>"#, true).is_err());
    assert!(document(br#"<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///missing">]><svg/>"#, true).is_err());
    assert!(document(br#"<!DOCTYPE svg [<!ENTITY x "abc">]><svg/>"#, true).is_err());
    assert!(parse_svg(br#"<svg xmlns="http://www.w3.org/2000/svg"><use href="remote.svg"/></svg>"#).is_err());
    assert!(parse_svg(br#"<svg xmlns="http://www.w3.org/2000/svg"><image href="remote.png"/></svg>"#).is_err());
}
