//! `heal_polygons` and `union_with_delta` of Emboss.cpp: outlines without repeated points or crossings.
use super::*;
use orca_geometry::{
    AabbTreeLines, BoundingBox, FillRule, diff_ex, remove_same_neighbors, union_ex_filled, union_ex_with, union_filled,
};

/// `UNION_MAX_ITERATIN`, also of each letter.
const ROUNDS: usize = 10;
/// How far letters are grown to join with their neighbours, `UNION_DELTA`.
const DELTA: f32 = 50.;

/// The rings of one letter or shape as healed outlines, and whether nothing is wrong with them.
pub fn polygons(rings: &[Polygon], fill: FillRule) -> (Vec<ExPolygon>, bool) {
    let mut rings = union_filled(rings, fill);
    for ring in &mut rings {
        clean(&mut ring.points);
    }
    rings.retain(|ring| ring.points.len() >= 3);
    if rings.is_empty() {
        return (vec![], false);
    }
    let twice = duplicates(rings.iter().flat_map(|r| &r.points).copied().enumerate());
    rings.extend(twice.iter().map(|(p, _)| block(*p, -1)));
    let mut shape = union_ex_filled(&rings, fill);
    let healed = heal(&mut shape);
    (shape, healed)
}

/// All letters as one drawing, `union_with_delta`, and whether nothing is wrong with it.
pub fn joined(letters: &[Glyph]) -> (Vec<ExPolygon>, bool) {
    let grown: Vec<_> = letters.iter().flat_map(|l| offset_ex(&l.shape, DELTA, Join::MITER)).collect();
    let mut shape = offset_ex(&union_ex(&grown), -DELTA, Join::MITER);
    let healed = heal(&mut shape);
    (shape, healed)
}

/// The square from `low` to 1 around a point.
fn block(p: Point, low: i64) -> Polygon {
    Polygon::new([(low, low), (1, low), (1, 1), (low, 1)].map(|(x, y)| p + Point::new(x, y)).to_vec())
}

/// Points that appear more than once, in order, with where they are.
fn duplicates(points: impl Iterator<Item = (usize, Point)>) -> Vec<(Point, Vec<usize>)> {
    let mut at = std::collections::BTreeMap::<Point, Vec<usize>>::new();
    for (i, p) in points {
        at.entry(p).or_default().push(i);
    }
    at.into_iter().filter(|(_, i)| i.len() > 1).collect()
}

fn all_points(shape: &[ExPolygon]) -> impl Iterator<Item = (usize, Point)> {
    shape.iter().flat_map(ExPolygon::contours).flat_map(|r| &r.points).copied().enumerate()
}

/// Where sides cross that share no end, and which sides they are, `compute_intersections`.
fn crossings(shape: &[ExPolygon]) -> Vec<(Point, [usize; 2])> {
    let lines = sides(shape);
    if lines.len() < 3 {
        return vec![];
    }
    let tree = AabbTreeLines::new(&lines);
    let mut out = vec![];
    for (i, l) in lines[..lines.len() - 1].iter().enumerate() {
        for ([x, y], j) in tree.intersections(*l) {
            let m = lines[j];
            if (j != 0 && j <= i + 1) || [m.a, m.b].iter().any(|p| *p == l.a || *p == l.b) {
                continue;
            }
            out.push((Point::new(x as i64, y as i64), [i, j]));
        }
    }
    out
}

/// `heal_dupl_inter`. False when a part had to be replaced by a frame around it.
fn heal(shape: &mut Vec<ExPolygon>) -> bool {
    if shape.is_empty() {
        return true;
    }
    remove_same_neighbors(shape);
    let mut holes: Vec<Polygon> = vec![];
    for _ in 1..ROUNDS {
        let twice: Vec<_> = duplicates(all_points(shape)).into_iter().map(|(p, _)| p).collect();
        let mut crossed: Vec<_> = crossings(shape).into_iter().map(|(p, _)| p).collect();
        if twice.is_empty() && crossed.is_empty() {
            return true;
        }
        crossed.sort();
        crossed.dedup();
        // A hole that makes trouble itself is filled again.
        let touched = |points: &[Point]| -> Vec<Polygon> {
            holes.iter().flat_map(|h| points.iter().filter(|p| h.points.contains(p)).map(|_| h.clone())).collect()
        };
        let fill = [touched(&twice), touched(&crossed)].concat();
        if !fill.is_empty() {
            *shape = union_ex_with(&shape[..], &fill[..]);
            holes.clear();
            continue;
        }
        blunt(shape, &twice);
        holes = crossed.iter().map(|p| block(*p, 0)).chain(twice.iter().map(|p| block(*p, -1))).collect();
        *shape = diff_ex(&shape[..], &holes[..]);
    }
    let twice = duplicates(all_points(shape));
    let crossed = crossings(shape);
    if twice.is_empty() && crossed.is_empty() {
        return true;
    }
    let mut first = 0;
    for part in shape {
        let end = first + part.contours().map(|r| r.points.len()).sum::<usize>();
        let wrong = twice.iter().flat_map(|(_, i)| i).chain(crossed.iter().flat_map(|(_, i)| i));
        if wrong.into_iter().any(|i| (first..end).contains(i)) {
            *part = frame(part);
        }
        first = end;
    }
    false
}

/// `remove_spikes_in_duplicates`
fn blunt(shape: &mut Vec<ExPolygon>, twice: &[Point]) {
    let mut removed = false;
    for part in shape.iter_mut() {
        let bounds = BoundingBox::from_points(&part.contour.points, true);
        for p in twice.iter().filter(|p| bounds.contains(**p)) {
            for ring in part.contours_mut() {
                let mut any = false;
                let mut i = 0;
                while i < ring.points.len() {
                    any |= ring.points[i] == *p && blunt_corner(&mut ring.points, i);
                    i += 1;
                }
                removed |= any && ring.points.len() < 3;
            }
        }
    }
    if removed {
        shape.retain(|p| p.contour.points.len() >= 3);
        for part in shape {
            part.holes.retain(|h| h.points.len() >= 3);
        }
    }
}

/// `remove_when_spike`. True when the corner is gone.
fn blunt_corner(points: &mut Vec<Point>, i: usize) -> bool {
    /// Half the width of a cut spike.
    const HALF: f64 = 500.;
    let n = points.len();
    if n < 3 {
        return false;
    }
    let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
    let side = |p: Point| [(p.x - b.x) as f64, (p.y - b.y) as f64];
    let (ba, bc) = (side(a), side(c));
    let square = |[x, y]: [f64; 2]| x * x + y * y;
    let (long_a, long_c) = (square(ba), square(bc));
    let cos = (ba[0] * bc[0] + ba[1] * bc[1]) / (long_a * long_c).sqrt();
    // A spike is at least five times as long as it is wide.
    if cos < (2. * 5f64.atan2(0.5)).cos().abs() {
        return false;
    }
    let size = HALF / (cos.min(1.).acos() / 2.).cos();
    let along = |v: [f64; 2], square: f64| {
        let [x, y] = v.map(|x| (size * (x / square.sqrt())) as i64);
        Point::new(x, y)
    };
    let short = size * size;
    match (long_a < short, long_c < short) {
        (true, true) => {
            points.remove(i);
            return true;
        }
        (false, true) => points[i] = b + along(ba, long_a),
        (cut_a, false) => {
            points[i] = b + along(bc, long_c);
            // The original refers to the corner that it has just moved.
            let other = points[i] + along(ba, long_a);
            if !cut_a && other == points[i] {
                points.remove(i);
                return true;
            }
            if !cut_a {
                points.insert(i, other);
            }
        }
    }
    false
}

/// `create_bounding_rect`, which shows where a part could not be healed.
fn frame(part: &ExPolygon) -> ExPolygon {
    let b = BoundingBox::from_points(&part.contour.points, true);
    let (min, mut max) = (b.min, b.max);
    max.x += if max.x - min.x < 10 { 10 } else { 0 };
    max.y += if max.y - min.y < 10 { 10 } else { 0 };
    let by = Point::rounded((max.x - min.x) as f64 * 0.1, (max.y - min.y) as f64 * 0.1);
    let ring = |lo: Point, hi: Point| vec![lo, Point::new(hi.x, lo.y), hi, Point::new(lo.x, hi.y)];
    let mut hole = ring(min + by, max - by);
    hole[1..].reverse();
    ExPolygon { contour: Polygon::new(ring(min, max)), holes: vec![Polygon::new(hole)] }
}

/// `clean_polygon`, which takes out near-collinear vertices.
fn clean(points: &mut Vec<Point>) {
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
