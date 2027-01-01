//! Format/svg.cpp: a drawing as a model, with every shape 10 mm high.
use super::*;
use nanosvg::{P, Paint};
use orca_geometry::{EndType, Join, JoinType, Point, Polygon, offset_lines, union};

/// A line of an outline
type Line = [[f64; 2]; 2];

/// `get_profile_area`
fn area(lines: &[Line]) -> f64 {
    let min = lines.iter().map(|[p, _]| p[0]).fold(0., f64::min);
    lines.iter().map(|[p, q]| (q[0] + p[0] - 2. * min) * (q[1] - p[1]) / 2.).sum::<f64>().abs()
}

fn lerp(a: P, b: P, t: f32) -> P {
    let s = 1. - t;
    [s * a[0] + t * b[0], s * a[1] + t * b[1]]
}

/// Nine lines for every curve, without those that hardly have a length.
fn outline(path: &[P]) -> Vec<[P; 2]> {
    let mut lines = vec![];
    let flip = |[x, y]: P| [x, -y];
    for i in (0..path.len().saturating_sub(1)).step_by(3) {
        let [a, b, c, d]: [P; 4] = std::array::from_fn(|k| path[i + k]);
        let mut t = 0.;
        let mut prev = flip(a);
        for k in 1..=9 {
            t += 1f32 / 9.;
            let q = lerp(b, c, t);
            // A curve ends where the next one starts.
            let next = flip(if k == 9 && i + 4 < path.len() {
                d
            } else {
                lerp(lerp(lerp(a, b, t), q, t), lerp(q, lerp(c, d, t), t), t)
            });
            if (0..2).any(|i| (prev[i] as f64 - next[i] as f64).abs() >= 0.001) {
                lines.push([prev, next]);
            }
            prev = next;
        }
    }
    lines
}

/// The outlines of lines with a width.
fn stroked(paths: Vec<Vec<[P; 2]>>, width: f32) -> Vec<Vec<Line>> {
    let width = (width as f64 * 1e6) as f32;
    let mut closed = false;
    let mut rings = vec![];
    for path in paths {
        let point = |[x, y]: P| Point::new((x as f64 * 1e6).round() as i64, (y as f64 * 1e6).round() as i64);
        let pts: Vec<_> = path.iter().map(|l| l[0]).chain(path.last().map(|l| l[1])).map(point).collect();
        closed = pts.first() == pts.last();
        let end = if closed { EndType::Joined } else { EndType::Square };
        if width > 0. {
            rings.extend(offset_lines(&[Polygon::new(pts)][..], width / 2., Join::new(JoinType::Miter, 2.), end, 0.));
        }
    }
    // Only the last one decides this.
    if !closed {
        rings = union(&rings);
    }
    let lines = |r: Polygon| {
        let points: Vec<_> = r.points.into_iter().map(|p| [p.x as f64 / 1e6, p.y as f64 / 1e6]).collect();
        (0..points.len()).map(|i| [points[i], points[(i + 1) % points.len()]]).collect()
    };
    rings.into_iter().map(lines).collect()
}

/// The last line ends at the start, whatever was left out between them.
fn filled(mut path: Vec<[P; 2]>) -> Vec<Line> {
    let last = path.len() - 1;
    path[last][1] = path[0][0];
    path.into_iter().map(|l| l.map(|p| p.map(f64::from))).collect()
}

fn mesh(mut rings: Vec<Vec<Line>>) -> Result<Option<IndexedTriangleSet>> {
    let mut largest = 0.;
    let mut outer = 0;
    for (i, r) in rings.iter().enumerate() {
        let area = area(r);
        if area > largest {
            largest = area;
            outer = i;
        }
    }
    rings[..=outer].rotate_right(1);
    let mut outlines = orca_occt::Outlines::default();
    rings.iter().for_each(|r| outlines.add(r));
    // BRepBuilderAPI_MakeEdge refuses a line without a length.
    let faces = outlines.prism(10.).ok_or_else(|| io::Error::other("BRep_API: command not done"))?;
    let ends = |&[x, y]: &[f64; 2]| [[x as f32, y as f32, 0.], [x as f32 + 0., y as f32 + 0., 10.]];
    let vertices = outlines.vertices.iter().flat_map(ends).collect();
    let its = IndexedTriangleSet::new(vertices, faces).map(|its| its.repair_stl_facets());
    Ok(its.ok().filter(|its| !its.indices().is_empty()))
}

fn parse(data: &[u8]) -> Result<Model> {
    let image = nanosvg::parse(data, "mm", 96.);
    if image.shapes.is_empty() {
        return Err(Error::new(io::ErrorKind::InvalidData, "import SVG failed: could not parse imported SVG data."));
    }
    let mut model = Model::default();
    let obj = model.add_object();
    let mut index = 0;
    for shape in image.shapes {
        let paths: Vec<_> = shape.paths.iter().map(|p| outline(&p.points)).filter(|p| !p.is_empty()).collect();
        let rings = if shape.fill == Paint::None || shape.clear {
            stroked(paths, shape.stroke_width)
        } else {
            paths.into_iter().map(filled).collect()
        };
        if rings.is_empty() {
            continue;
        }
        index += 1;
        let Some(mesh) = mesh(rings)? else { continue };
        // from_stl computes statistics before ModelVolume centers the f32 vertices.
        let mesh = orca_mesh::TriangleMesh::new(mesh);
        let stats = *mesh.stats();
        let n = obj.volumes.len();
        let v = obj.add_volume(mesh.into_its(), Kind::ModelPart);
        v.loaded_stats = Some(stats);
        v.name = format!("part_{index}");
        v.source.object_idx = Some(0);
        v.source.volume_idx = Some(n);
    }
    Ok(model)
}

pub fn load_svg(path: &Path) -> Result<Model> {
    let mut data = vec![];
    std::fs::File::open(path)?.take(LIMIT).read_to_end(&mut data)?;
    let mut model = parse(&data)?;
    let name = path.to_string_lossy();
    for obj in &mut model.objects {
        obj.input_file = name.to_string();
        for v in &mut obj.volumes {
            v.source.input_file = name.to_string();
        }
    }
    Ok(model)
}

#[test]
fn separate_strokes_are_not_holes() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="0.85"><path d="M5 9h14M5 15h14"/></svg>"#;
    let model = parse(svg.as_bytes()).unwrap();
    let parts = &model.objects[0].volumes;
    assert_eq!(parts.len(), 1);
    let stats = parts[0].loaded_stats.unwrap();
    assert_eq!(stats.number_of_facets, 48);
    assert_eq!(stats.number_of_parts, 2);
    assert_eq!(stats.open_edges, 0);
}

#[test]
fn nested_same_winding_leaves_outer_walls_open() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0h49v17h-49Z M1 1h47v15h-47Z"/></svg>"#;
    let model = parse(svg.as_bytes()).unwrap();
    let stats = model.objects[0].volumes[0].loaded_stats.unwrap();
    assert_eq!(stats.number_of_facets, 212);
    assert_eq!(stats.open_edges, 72);
    assert_eq!(stats.number_of_parts, 2);
    assert_eq!(format!("{:.6}", stats.volume), "12603.335938");
}

#[test]
fn crossed_wires_leave_only_prism_walls() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0h23v28h-23ZM2 2h23v28h-23Z"/></svg>"#;
    let model = parse(svg.as_bytes()).unwrap();
    let stats = model.objects[0].volumes[0].loaded_stats.unwrap();
    assert_eq!(stats.number_of_facets, 144);
    assert_eq!(stats.open_edges, 144);
    assert_eq!(stats.number_of_parts, 2);
    assert_eq!(format!("{:.6}", stats.volume), "8586.659180");
}

#[test]
fn a_crossing_within_one_wire_skips_its_caps() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0L20 10L0 10L23 0Z"/></svg>"#;
    let model = parse(svg.as_bytes()).unwrap();
    let stats = model.objects[0].volumes[0].loaded_stats.unwrap();
    assert_eq!(stats.number_of_facets, 72);
    assert_eq!(stats.open_edges, 72);
    assert_eq!(stats.number_of_parts, 1);
    assert_eq!(format!("{:.6}", stats.volume), "99.999992");
}

#[test]
fn nested_wire_preserves_bound_corner_triangles() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0h5v6h-5ZM1 1h3v4h-3Z"/></svg>"#;
    let model = parse(svg.as_bytes()).unwrap();
    let stats = model.objects[0].volumes[0].loaded_stats.unwrap();
    assert_eq!(stats.number_of_facets, 220);
    assert_eq!(stats.open_edges, 64);
    assert_eq!(model.objects[0].volumes[0].mesh.indices()[144], [35, 36, 39]);
}

#[test]
fn off_center_wire_keeps_surrounded_faces() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0h20v11h-20ZM1 1h1v3h-1Z"/></svg>"#;
    let model = parse(svg.as_bytes()).unwrap();
    let mesh = &model.objects[0].volumes[0].mesh;
    assert_eq!(mesh.indices().len(), 266);
    assert_eq!(&mesh.indices()[168..171], &[[144, 50, 60], [144, 48, 50], [144, 6, 48]]);
}

#[test]
fn model_import_ignores_editor_metadata_and_unresolved_copies() {
    let rect = include_str!("../examples/fixtures/rect.svg");
    let read = |s: &str| parse(s.as_bytes()).unwrap();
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
fn only_invisible_black_counts_as_no_fill() {
    for (fill, facets) in [
        ("black", 32), // An outline of the line around the square
        ("#000000", 32),
        ("#0000", 32),
        ("rgb(0, 0%,0)", 32),
        ("#010000", 140),
        ("#00", 140),
        ("rgb(0,0)", 140),
        ("Black", 140),
    ] {
        let text =
            format!(r#"<svg width="9" height="9"><path fill="{fill}" fill-opacity="0" d="M1 1h6v6h-6z"/></svg>"#);
        let model = parse(text.as_bytes()).unwrap();
        assert_eq!(model.objects[0].volumes[0].mesh.indices().len(), facets, "{fill}");
    }
}

#[test]
fn a_line_without_a_length_is_an_error() {
    let read = |d: &str| parse(format!(r#"<svg width="9" height="9"><path d="{d}"/></svg>"#).as_bytes());
    assert_eq!(read("M1 1C1 1 1 1 1.0145 1").map(drop).unwrap_err().to_string(), "BRep_API: command not done");
    assert_eq!(read("M1 1h4").unwrap().objects[0].volumes.len(), 1);
}

#[test]
fn nothing_outside_the_drawing_is_read() {
    let text = r##"<!DOCTYPE svg [<!ENTITY e SYSTEM "file:///etc/hostname"><!ENTITY r "M1 1h6v6z">]><svg width="9" height="9">
        <image href="file:///etc/hostname" width="5" height="5"/><style>@import url("file:///etc/hostname");</style>
        <use href="other.svg#a"/><text>&e;</text><path d="&r;"/></svg>"##;
    assert!(parse(text.as_bytes()).is_err());
}
