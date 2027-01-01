//! Text whose letters follow the surface one by one, "Per glyph": TextLines.cpp, and `create_mesh_per_glyph` and
//! `cut_per_glyph_surface` of EmbossJob.cpp.
use super::*;
use orca_geometry::{AabbTreeLines, BoundingBox, ExPolygonIndices, Extents, Scale};
use orca_mesh::slicer::{MeshSlicingParams, slice_mesh_plane};

/// How far a flat letter reaches into the surface, `SAFE_SURFACE_OFFSET`, in millimetres.
pub const OVERLAP: f64 = 0.015f32 as f64;
/// Half of the stretch of the contour that tells how a letter is turned, in millimetres.
const REACH: f64 = 5.;

/// The contour of the object in the middle of a line of text. Its plane looks down the Y of the text: a point lies at
/// X and -Z.
#[derive(Clone, Debug)]
pub struct TextLine {
    pub contour: Polygon,
    /// Where the contour comes closest to the origin of the text.
    start: Place,
    pub y: f32,
}

/// A point of a contour, on the side that begins at a corner.
#[derive(Clone, Copy, Debug)]
struct Place {
    corner: usize,
    point: Point,
}

/// The height of a line in millimetres.
pub fn line_height_mm(data: &[u8], size_mm: f32, props: &orca_model::FontProperties) -> Result<f64, &'static str> {
    let index = props.collection_number.unwrap_or(0);
    let face = ttf_parser::Face::parse(data, index).map_err(|_| "invalid font")?;
    Ok(line_height(&face.tables().hhea, props) as f64 * text_scale_at(data, size_mm, index)?)
}

/// `TextLinesModel::init`. The parts come with their place seen from the text.
pub fn text_lines(
    data: &[u8],
    size_mm: f32,
    props: &orca_model::FontProperties,
    count: usize,
    parts: &[(&IndexedTriangleSet, Transformation)],
) -> Result<Vec<TextLine>, &'static str> {
    let index = props.collection_number.unwrap_or(0);
    let face = ttf_parser::Face::parse(data, index).map_err(|_| "invalid font")?;
    let hhea = face.tables().hhea;
    let scale = text_scale_at(data, size_mm, index)?;
    let height = line_height(&hhea, props);
    let first = f64::from(size_mm) / 3. + scale * f64::from(align_y(&hhea, props, height * (count as i64 - 1)));
    let slice = |y: f32| -> Vec<Polygon> {
        let cut = |(mesh, place): &(&IndexedTriangleSet, Transformation)| {
            let [x, y_row, [a, b, c, d]] = place.matrix;
            let params = MeshSlicingParams {
                trafo: Transformation { matrix: [x, [-a, -b, -c, -d], y_row] },
                ..Default::default()
            };
            slice_mesh_plane(mesh, y, params)
        };
        parts.iter().flat_map(cut).collect()
    };
    Ok((0..count)
        .map(|i| {
            let y = (first - i as f64 * (height as f64 * scale)) as f32;
            let mut contours = slice(y);
            if contours.is_empty() {
                // The line has left the object.
                contours = slice(0.);
            }
            closest_contour(&contours, y)
        })
        .collect())
}

/// `select_closest_contour`
fn closest_contour(contours: &[Polygon], y: f32) -> TextLine {
    let shape = union_ex(contours);
    let lines = sides(&shape);
    let none = TextLine { contour: Polygon::new(vec![]), start: Place { corner: 0, point: Point::new(0, 0) }, y };
    if lines.is_empty() {
        return none;
    }
    let hit = AabbTreeLines::new(&lines).closest([0.; 2], f64::INFINITY);
    let at = hit.and_then(|(i, _, p)| Some((ExPolygonIndices::new(&shape)?.resolve(i)?, p)));
    let Some((id, [x, z])) = at else { return none };
    let contour = id.hole().map_or(&shape[id.shape].contour, |h| &shape[id.shape].holes[h]).clone();
    TextLine { contour, start: Place { corner: id.point, point: Point::new(x as i64, z as i64) }, y }
}

/// Goes along a contour until `distance` away as the crow flies, `point_in_distance` and `point_in_reverse_distance`.
fn walk(place: &mut Place, distance: i32, contour: &Polygon, back: bool) {
    let n = contour.points.len();
    let limit = f64::from(distance) * f64::from(distance);
    for step in 1..=n {
        if !back && step == n {
            return;
        }
        let end = (place.corner + if back { n + 1 - step } else { step }) % n;
        let p = contour.points[end];
        let (dx, dy) = ((p.x - place.point.x) as f64, (p.y - place.point.y) as f64);
        let square = dx * dx + dy * dy;
        if square < limit {
            continue;
        }
        if step == 1 {
            let part = (limit / square).sqrt();
            place.point += Point::rounded(dx * part, dy * part);
            return;
        }
        let begin = if back { (end + 1) % n } else { (end + n - 1) % n };
        place.corner = if back { end } else { begin };
        let q = contour.points[begin];
        let (lx, ly) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
        let (a, b, c) = (lx * lx + ly * ly, 2. * (dx * lx + dy * ly), square - limit);
        let root = b * b - 4. * a * c;
        // The original divides by zero on a side without a length, and the letter ends anywhere. Here it stays at the corner.
        let t = ((-b - root.sqrt()) / (2. * a)).min((-b + root.sqrt()) / (2. * a));
        place.point = if (0. ..=1.).contains(&t) { p + Point::new((t * lx) as i64, (t * ly) as i64) } else { p };
        return;
    }
}

/// Where the middle of every letter goes, `sample_slice`. Letters right of the origin follow each other to the right,
/// the others to the left.
fn places(line: &TextLine, letters: &[BoundingBox], scale: f64) -> Vec<Place> {
    let seen = |b: &&BoundingBox| b.defined;
    // As in the original, an empty letter is not counted here.
    let first = letters.iter().filter(seen).take_while(|b| b.min.x < 0).count();
    let mut out = vec![line.start; letters.len()];
    let mut go = |cursor: &mut Place, x: &mut i64, i: usize, back: bool| {
        if letters[i].defined {
            let center = letters[i].center().x;
            let by = (*x - center) as i32;
            *x = center;
            walk(cursor, Scale::Standard.scale(f64::from(by) * scale).round() as i32, &line.contour, back);
        }
        out[i] = *cursor;
    };
    let (mut cursor, mut x) = (line.start, 0);
    if first < letters.len() {
        go(&mut cursor, &mut x, first, false);
        x = letters[first].center().x;
    }
    let (mut left, mut left_x) = (cursor, x);
    for i in first + 1..letters.len() {
        go(&mut cursor, &mut x, i, false);
    }
    for i in (0..first).rev() {
        go(&mut left, &mut left_x, i, true);
    }
    out
}

/// `calculate_angle`
fn angle(place: Place, contour: &Polygon) -> f64 {
    let reach = Scale::Standard.scale(REACH).round() as i32;
    let (mut ahead, mut behind) = (place, place);
    walk(&mut ahead, reach, contour, false);
    walk(&mut behind, reach, contour, true);
    let (x, y) = (behind.point.x - ahead.point.x, behind.point.y - ahead.point.y);
    (x as f64).atan2(-y as f64)
}

/// Every letter that has a shape, where it goes in the text, and the middle of its width in steps.
fn placed(glyphs: &[Glyph], lines: &[TextLine], scale: f64) -> Vec<(usize, Transformation, i64)> {
    let mut out = vec![];
    let mut first = 0;
    for (letters, line) in glyphs.split_inclusive(|g| g.letter == '\n').zip(lines) {
        let boxes: Vec<_> = letters.iter().map(|g| g.shape.extents()).collect();
        for (i, (place, b)) in places(line, &boxes, scale).into_iter().zip(&boxes).enumerate() {
            if b.defined {
                let (sin, cos) = (angle(place, &line.contour) + std::f64::consts::FRAC_PI_2).sin_cos();
                let [x, z] = [place.point.x, -place.point.y].map(|v| Scale::Standard.unscaled(v));
                let to = Transformation { matrix: [[cos, 0., sin, x], [0., 1., 0., 0.], [-sin, 0., cos, z]] };
                out.push((first + i, to, b.center().x));
            }
        }
        first += letters.len();
    }
    out
}

/// Flat letters, each turned as the surface is under it. `offset` is how far their backs are above the surface.
pub fn flat(
    glyphs: &[Glyph],
    lines: &[TextLine],
    scale: f64,
    depth: f64,
    offset: f64,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<IndexedTriangleSet, &'static str> {
    let mut all = IndexedTriangleSet::default();
    for (i, to, center) in placed(glyphs, lines, scale) {
        let own = Transformation {
            matrix: [[scale, 0., 0., -(center as f64 * scale)], [0., scale, 0., 0.], [0., 0., scale, offset]],
        };
        let own = to.compose(own);
        let way = own.linear().map(|row| row[2] * (depth / scale));
        all.merge(&polygons_to_model(&glyphs[i].shape, own, way, |_, _| progress(i, glyphs.len()))?);
    }
    Ok(all)
}

/// Letters that are each cut out of the surface under them. `base` is the object seen from the text.
pub fn on_surface(
    glyphs: &[Glyph],
    lines: &[TextLine],
    scale: f64,
    base: &IndexedTriangleSet,
    (depth, outside): (f64, bool),
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<IndexedTriangleSet, &'static str> {
    let mut all = IndexedTriangleSet::default();
    for (i, to, center) in placed(glyphs, lines, scale) {
        let mut shape = glyphs[i].shape.clone();
        for ring in shape.iter_mut().flat_map(ExPolygon::contours_mut) {
            ring.translate(Point::new(-center, 0));
        }
        let mut seen = base.clone();
        seen.transform(to.inverse(), true);
        let cut = match surface::cut_surface(&shape, scale, [0.; 2], &seen, |_, _| progress(i, glyphs.len())) {
            Err("No emboss surface") => continue,
            cut => cut?,
        };
        let mut letter = cut.model(depth as f32, !outside)?;
        letter.transform(to, true);
        all.merge(&letter);
    }
    if all.indices().is_empty() { Err("No emboss surface") } else { Ok(all) }
}

/// Tubes along the contours, which show where the lines go: `create_its` of TextLines.cpp, with a joint cut to fit at
/// each corner instead of a ball.
pub fn tubes(lines: &[TextLine], radius: f32) -> Vec<[[f32; 3]; 3]> {
    const SIDES: usize = 12;
    let mut out = vec![];
    for line in lines {
        let points: Vec<_> =
            line.contour.points.iter().map(|p| [p.x, -p.y].map(|v| Scale::Standard.unscaled(v) as f32)).collect();
        let n = points.len();
        let way = |a: [f32; 2], b: [f32; 2]| {
            let (x, z) = (b[0] - a[0], b[1] - a[1]);
            let len = x.hypot(z).max(f32::EPSILON);
            [x / len, z / len]
        };
        let rings: Vec<[[f32; 3]; SIDES]> = (0..n)
            .map(|i| {
                let [x, z] = points[i];
                let (a, b) = (way(points[(i + n - 1) % n], points[i]), way(points[i], points[(i + 1) % n]));
                let [sx, sz] = [-a[1] - b[1], a[0] + b[0]];
                // The longer the sharper the corner, up to twice.
                let wide = (2. / (sx * sx + sz * sz).max(1.)) * radius;
                std::array::from_fn(|k| {
                    let (sin, cos) = (k as f32 * std::f32::consts::TAU / SIDES as f32).sin_cos();
                    [x + sx * sin * wide, line.y + cos * radius, z + sz * sin * wide]
                })
            })
            .collect();
        for i in 0..n {
            let (a, b) = (&rings[i], &rings[(i + 1) % n]);
            for k in 0..SIDES {
                let l = (k + 1) % SIDES;
                out.extend([[a[k], b[k], b[l]], [a[k], b[l], a[l]]]);
            }
        }
    }
    out
}
