//! NSVGUtils.cpp: the shapes of an SVG drawing, filled and along their lines, with y upwards.
use super::*;
use orca_geometry::{BoundingBox, EndType, FillRule, JoinType, contour_to_polygons, offset_lines};
use orca_project::nanosvg::{Image, LineCap, LineJoin, P, Paint, Path, Shape};

/// More points than this are too many.
const MANY: usize = 1_000_000;

/// A filled shape or a line of a drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    /// Twice the place of the shape in the drawing, and one more for its line.
    pub id: usize,
    pub shape: Vec<ExPolygon>,
    /// False when crossings could not be taken away.
    pub healed: bool,
}

/// `create_shape_with_ids`: the shapes around their common middle. `scale` is the steps per unit of the drawing, and
/// `tolerance` the square of how far lines may be from curves, in steps.
pub fn drawn(image: &Image, scale: f64, tolerance: f64) -> Result<Vec<Drawn>, &'static str> {
    let (mut out, mut room) = (vec![], MANY);
    for (i, s) in image.shapes.iter().enumerate().filter(|(_, s)| s.visible) {
        let line = s.stroke != Paint::None && s.stroke_width > 1e-5;
        if s.fill == Paint::None && !line {
            continue;
        }
        let (closed, open) = lines(&s.paths, scale, tolerance, &mut room)?;
        if s.fill != Paint::None {
            let rule = if s.even_odd { FillRule::EvenOdd } else { FillRule::NonZero };
            let (shape, healed) = heal::polygons(&[&closed[..], &open].concat(), rule);
            out.push(Drawn { id: 2 * i, shape, healed });
        }
        if line {
            let (shape, healed) = stroke(s, (closed, open), scale, tolerance, &mut room)?;
            out.push(Drawn { id: 2 * i + 1, shape, healed });
        }
    }
    let points: Vec<_> = out.iter().flat_map(|d| &d.shape).flat_map(|p| p.contour.points.iter().copied()).collect();
    if !points.is_empty() {
        let middle = BoundingBox::from_points(&points, true).center();
        let rings = out.iter_mut().flat_map(|d| &mut d.shape).flat_map(ExPolygon::contours_mut);
        rings.flat_map(|r| &mut r.points).for_each(|p| *p -= middle);
    }
    Ok(out)
}

/// `linearize_path`: closed and open paths as lines.
fn lines(
    paths: &[Path],
    scale: f64,
    tolerance: f64,
    room: &mut usize,
) -> Result<(Vec<Polygon>, Vec<Polygon>), &'static str> {
    let (mut closed, mut open) = (vec![], vec![]);
    for path in paths {
        let mut points = vec![point(path.points[0], scale)];
        for i in (0..path.points.len() - 1).step_by(3) {
            let curve: [P; 4] = std::array::from_fn(|k| path.points[i + k]);
            if straight(curve) {
                points.push(point(curve[3], scale));
            } else {
                cubic(&mut points, curve.map(|p| p.map(|v| v * scale as f32)), tolerance as f32, 10);
            }
            if points.len() > *room {
                return Err("SVG too complex");
            }
        }
        *room -= points.len();
        points.iter_mut().for_each(|p| p.y = -p.y);
        let mut ring = Polygon::new(points);
        if path.closed {
            ring.remove_same_neighbor();
            closed.push(ring);
        } else {
            ring.points.dedup();
            open.push(ring);
        }
    }
    closed.retain(|r| r.points.len() > 2);
    open.retain(|r| r.points.len() > 1);
    Ok((closed, open))
}

/// `is_line`
fn straight([a, b, c, d]: [P; 4]) -> bool {
    let near = |x: f32, y: f32| (f64::from(x) - f64::from(y)).abs() < f64::from(1e-4f32);
    (0..2).all(|i| {
        let third = (d[i] - a[i]) / 3.;
        near(b[i], a[i] + third) && near(c[i], d[i] - third)
    })
}

/// `stroke_to_expolygons`
fn stroke(
    s: &Shape,
    (closed, open): (Vec<Polygon>, Vec<Polygon>),
    scale: f64,
    tolerance: f64,
    room: &mut usize,
) -> Result<(Vec<ExPolygon>, bool), &'static str> {
    let sharp = f64::from(s.miter_limit) * scale;
    let join = match s.join {
        LineJoin::Miter => Join::new(JoinType::Miter, sharp),
        LineJoin::Bevel => Join::new(JoinType::Square, sharp),
        LineJoin::Round => Join::new(JoinType::Round, tolerance.powf(1. / 3.)),
    };
    let end = match s.cap {
        LineCap::Butt => EndType::Butt,
        LineCap::Round => EndType::Round,
        LineCap::Square => EndType::Square,
    };
    let width = (f64::from(s.stroke_width) * scale) as f32;
    let rings = if s.dashes.is_empty() {
        let mut rings = contour_to_polygons(&closed, width, join);
        rings.extend(offset_lines(&open, width / 2., join, end, 0.));
        rings
    } else {
        let pattern: Vec<f32> = s.dashes.iter().map(|d| (f64::from(*d) * scale) as f32).collect();
        let offset = (f64::from(s.dash_offset) * scale) as f32;
        let around = closed.into_iter().map(|mut r| {
            r.points.push(r.points[0]);
            r
        });
        let mut all = vec![];
        for line in open.into_iter().chain(around) {
            dashes(&line.points, &pattern, offset, &mut all, room)?;
        }
        offset_lines(&all, width / 2., join, end, 0.)
    };
    Ok(heal::polygons(&rings, FillRule::NonZero))
}

/// `DashesParam` and `to_dashes`
fn dashes(
    line: &[Point],
    pattern: &[f32],
    offset: f32,
    out: &mut Vec<Polygon>,
    room: &mut usize,
) -> Result<(), &'static str> {
    let mut all = pattern.iter().fold(0., |sum, d| sum + d);
    if pattern.len() % 2 == 1 {
        all *= 2.;
    }
    let mut offset = offset % all;
    if offset < 0. {
        offset += all;
    }
    let (mut i, mut drawn) = (0, true);
    while offset > pattern[i] {
        // Lengths below zero never use up the offset; the original hangs.
        *room = room.checked_sub(1).ok_or("SVG too complex")?;
        offset -= pattern[i];
        i = (i + 1) % pattern.len();
        drawn = !drawn;
    }
    let mut left = pattern[i] - offset;
    let mut dash = vec![];
    let mut at = line[0];
    for &to in &line[1..] {
        let mut by = to - at;
        let mut long = (by.x as f32 * by.x as f32 + by.y as f32 * by.y as f32).sqrt();
        while left < long {
            *room = room.checked_sub(1).ok_or("SVG too complex")?;
            let share = f64::from(left / long);
            let step = Point::rounded(by.x as f64 * share, by.y as f64 * share);
            let next = at + step;
            if drawn {
                dash.extend([at, next]);
                out.push(Polygon::new(std::mem::take(&mut dash)));
            }
            by -= step;
            long -= left;
            at = next;
            drawn = !drawn;
            i = (i + 1) % pattern.len();
            left = pattern[i];
        }
        if drawn {
            dash.push(at);
        }
        left -= long;
        at = to;
    }
    if drawn {
        dash.push(at);
        out.push(Polygon::new(dash));
    }
    Ok(())
}
