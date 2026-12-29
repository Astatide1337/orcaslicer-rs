//! Z-labelled path conversions and clipping from ClipperZUtils.cpp.

use orca_clipper2::z::{ClipType, Clipper64, FillRule, Path64, Paths64, Point64, ZCallback64};

use crate::{Coord, ExPolygon, Point};

pub type ZFill = Box<dyn ZCallback64>;

pub fn zpoint_lower(left: &Point64, right: &Point64) -> bool {
    (left.x, left.y, left.z) < (right.x, right.y, right.z)
}

pub fn to_zpath<const REPEAT_START: bool>(points: &[Point], label: Coord) -> Path64 {
    let mut path: Path64 = points.iter().map(|p| Point64::new_z(p.x, p.y, label)).collect();
    if REPEAT_START && let Some(first) = path.first().copied() {
        path.push(first);
    }
    path
}

pub fn to_zpaths<const REPEAT_START: bool>(paths: &[Vec<Point>], label: Coord) -> Paths64 {
    paths.iter().map(|path| to_zpath::<REPEAT_START>(path, label)).collect()
}

pub fn expolygons_to_zpaths<const REPEAT_START: bool>(shapes: &[ExPolygon], label: &mut Coord) -> Paths64 {
    let mut paths = Paths64::new();
    for shape in shapes {
        paths.push(to_zpath::<REPEAT_START>(&shape.contour.points, *label));
        paths.extend(shape.holes.iter().map(|hole| to_zpath::<REPEAT_START>(&hole.points, *label)));
        *label = label.wrapping_add(1);
    }
    paths
}

pub fn from_zpath<const REPEAT_START: bool>(path: &Path64) -> Vec<Point> {
    let mut points: Vec<_> = path.iter().map(|p| Point::new(p.x, p.y)).collect();
    if REPEAT_START && let Some(first) = points.first().copied() {
        points.push(first);
    }
    points
}

/// The returning upstream overload uses the default, non-repeating conversion.
pub fn from_zpaths(paths: &Paths64) -> Vec<Vec<Point>> {
    let mut output = Vec::with_capacity(paths.len());
    append_from_zpaths::<false>(paths, &mut output);
    output
}

pub fn append_from_zpaths<const REPEAT_START: bool>(paths: &Paths64, output: &mut Vec<Vec<Point>>) {
    output.extend(paths.iter().map(from_zpath::<REPEAT_START>));
}

pub fn z_area(path: &Path64) -> f64 {
    if path.len() < 3 {
        return 0.0;
    }
    let previous = path.iter().cycle().skip(path.len() - 1);
    let sum = previous.zip(path).fold(0.0, |sum, (a, b)| sum + (a.x as f64 + b.x as f64) * (a.y as f64 - b.y as f64));
    -sum * 0.5
}

pub fn clip_zpaths(
    kind: ClipType,
    subject: &Paths64,
    subject_open: bool,
    clip: &Paths64,
    callback: Option<ZFill>,
    preserve_collinear: bool,
) -> Paths64 {
    let mut clipper = Clipper64::new();
    clipper.set_preserve_collinear(preserve_collinear);
    if let Some(mut callback) = callback {
        clipper.set_z_callback(move |a, b, c, d, point| {
            if ![a, b, c, d].contains(&&*point) {
                let mut result = *point;
                callback(a, b, c, d, &mut result);
                point.z = result.z;
            }
        });
    }
    if subject_open {
        clipper.add_open_subject(subject);
    } else {
        clipper.add_subject(subject);
    }
    clipper.add_clip(clip);
    let (mut closed, mut open) = (Paths64::new(), Paths64::new());
    clipper.execute(kind, FillRule::NonZero, &mut closed, Some(&mut open));
    closed.append(&mut open);
    closed
}

pub fn track_z_intersection(labels: [Coord; 4], intersections: &mut Vec<(Coord, Coord)>) -> Coord {
    let mut labels = labels;
    labels.sort_unstable();
    if labels[0] == labels[3] {
        return labels[0];
    }
    let next = labels.iter().copied().find(|other| *other != labels[0]).unwrap_or(labels[0]);
    intersections.push((labels[0], next));
    -(intersections.len() as Coord)
}
