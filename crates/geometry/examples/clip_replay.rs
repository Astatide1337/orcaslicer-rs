//! Answers the clipping requests of oracle/clip/main.cpp.
use orca_geometry::*;
use std::fmt::Write;
use std::io::Read;

type Numbers<'a> = &'a mut dyn Iterator<Item = &'a str>;

fn next<T: std::str::FromStr>(input: &mut dyn Iterator<Item = &str>) -> T {
    input.next().and_then(|s| s.parse().ok()).expect("a number")
}
fn read(input: &mut dyn Iterator<Item = &str>) -> Vec<ExPolygon> {
    (0..next::<usize>(input))
        .map(|_| {
            let mut contours = (0..next::<usize>(input)).map(|_| {
                Polygon::new((0..next::<usize>(input)).map(|_| Point::new(next(input), next(input))).collect())
            });
            let contour = contours.next().unwrap_or_default();
            ExPolygon { contour, holes: contours.collect() }
        })
        .collect()
}

#[derive(Default)]
struct Answer(String);
impl Answer {
    fn points(&mut self, points: &[Point]) {
        write!(self.0, " {}", points.len()).unwrap();
        for p in points {
            write!(self.0, " {} {}", p.x, p.y).unwrap()
        }
    }
    fn p(&mut self, v: Vec<Polygon>) {
        write!(self.0, " P{}", v.len()).unwrap();
        v.iter().for_each(|p| self.points(&p.points))
    }
    fn l(&mut self, v: Vec<Polyline>) {
        write!(self.0, " L{}", v.len()).unwrap();
        v.iter().for_each(|p| self.points(&p.points))
    }
    fn e(&mut self, v: Vec<ExPolygon>) {
        write!(self.0, " E{}", v.len()).unwrap();
        for e in &v {
            write!(self.0, " ({}", e.holes.len()).unwrap();
            e.contours().for_each(|p| self.points(&p.points));
            self.0.push(')')
        }
    }
    fn ln(&mut self, v: Vec<Line>) {
        write!(self.0, " l{}", v.len()).unwrap();
        v.iter().for_each(|l| self.points(&[l.a, l.b]))
    }
}

fn answer(row: &str) -> String {
    let input: Numbers = &mut row.split_ascii_whitespace();
    let op: usize = next(input);
    let (d1, d2): (f32, f32) = (next(input), next(input));
    let join: usize = next(input);
    let join = Join::new([JoinType::Square, JoinType::Round, JoinType::Miter][join], next(input));
    let end = [EndType::Polygon, EndType::Joined, EndType::Butt, EndType::Square, EndType::Round][next::<usize>(input)];
    let (a, b) = (read(input), read(input));
    let flat = |v: &[ExPolygon]| -> Vec<Polygon> { v.iter().flat_map(|e| e.contours().cloned()).collect() };
    let (pa, pb) = (flat(&a), flat(&b));
    let safe = if d2 > 0. { Safety::Offset } else { Safety::None };
    let sa: Vec<Surface> = a.iter().map(|e| Surface { expolygon: e.clone(), ..Default::default() }).collect();
    let la: Vec<Polyline> = pa.iter().map(|p| Polyline::new(p.points.clone())).collect();
    let lines: Vec<Line> = pa.iter().flat_map(|p| p.lines()).collect();
    let solid: Vec<Polygon> = pa.iter().filter(|p| p.is_valid()).cloned().collect();
    let scale = Scale::Standard;
    let spread = |e: &ExPolygon, sign: f32| -> Vec<Vec<f32>> {
        let one = |p: &Polygon| (0..p.points.len()).map(|i| sign * d1.abs() * (i % 4) as f32 / 3.).collect();
        e.contours().map(one).collect()
    };
    let fills = [FillRule::EvenOdd, FillRule::NonZero, FillRule::Positive, FillRule::Negative];
    let mut out = Answer(op.to_string());
    match op {
        0 => out.p(offset(&pa, d1, join)),
        1 => out.e(offset_ex(&pa, d1, join)),
        2 => out.p(offset(&a, d1, join)),
        3 => out.e(offset_ex(&a, d1, join)),
        4 => pa.iter().for_each(|p| out.p(offset_polygon(p, d1, join))),
        5 => out.p(offset_lines(&la, d1.abs(), join, end, if d2 > 0. { 25. } else { 0. })),
        6 => out.p(contour_to_polygons(&pa, d1.abs() + 2., join)),
        7 => out.p(offset2(&a, d1, d2, join)),
        8 => out.e(offset2_ex(&sa, d1, d2, join)),
        9 => {
            out.p(closing(&pa, d1.abs(), d2.abs(), join));
            out.e(closing_ex(&pa, d1.abs(), d2.abs(), join))
        }
        10 => {
            out.p(opening(&a, d1.abs(), d2.abs(), join));
            out.p(opening(&sa, d1.abs(), d2.abs(), join));
            out.e(opening_ex(&a, d1.abs(), join))
        }
        11 => {
            out.p(diff_with(&pa, &pb, safe));
            out.p(diff_with(&a, &b, safe))
        }
        12 => {
            out.e(diff_ex_with(&a, &b, safe));
            out.e(diff_ex_with(&sa, &pb, safe))
        }
        13 => {
            out.p(intersection_with(&pa, &pb, safe));
            out.p(intersection_with(&a, &pb, safe))
        }
        14 => {
            out.e(intersection_ex_with(&a, &b, safe));
            out.e(intersection_ex_with(&pa, &pb, safe))
        }
        15 => out.e(xor_ex_with(&a, &b, safe)),
        16 => {
            out.p(union(&pa));
            out.p(union(&a));
            out.e(union_ex_with(&a, &pb))
        }
        17 => {
            for fill in fills {
                out.e(union_ex_filled(&pa, fill));
                out.p(union_filled(&pa, fill));
                out.p(intersection_filled(&pa, &pb, fill))
            }
        }
        18 => {
            out.p(diff_clipped(&pa, &pb, safe, scale));
            out.e(diff_ex_clipped(&a, &b, safe, scale));
            out.p(intersection_clipped(&pa, &pb, safe, scale))
        }
        19 => {
            out.e(diff_ex_by_piece(&a, &pb, safe, scale));
            out.e(intersection_ex_by_piece(&a, &pb, safe, scale))
        }
        20 => {
            let clip: Vec<Polygon> = pb.iter().filter(|p| p.is_valid()).cloned().collect();
            out.p(diff_expanded(&pa, &clip, d1.abs() + 1.))
        }
        21 => {
            out.l(diff_pl(&la, &b));
            out.l(intersection_pl(&la, &pb))
        }
        22 => {
            out.l(diff_outlines(&pa, &pb));
            out.l(intersection_outlines(&pa, &pb))
        }
        23 => {
            out.ln(diff_ln(&lines, &pb));
            out.ln(intersection_ln(&lines, &pb))
        }
        24 => {
            for l in &la {
                let mut pieces = intersection_pl(l, &pb);
                restore_source_path_order(l, &mut pieces);
                out.l(pieces)
            }
        }
        25 => {
            out.p(top_level_islands(&pa));
            let (top, nested) = top_level_expolygons(&a);
            out.e(top);
            out.e(nested)
        }
        26 => {
            for p in &pa {
                match interior_point(p) {
                    Some(q) => write!(out.0, " {} {}", q.x, q.y).unwrap(),
                    None => out.0.push_str(" -"),
                }
            }
        }
        27 if !pb.is_empty() => {
            let bbox = pb.extents();
            for entire in [false, true] {
                out.p(clip_all_to_bbox(&a, bbox, entire))
            }
        }
        28 => out.p(polygons_simplify(&solid, d1.abs() as f64)),
        29 | 30 => {
            for e in &a {
                let deltas = spread(e, if op == 29 { 1. } else { -1. });
                out.p(variable_offset(e, &deltas, join.limit));
                out.e(variable_offset_ex(e, &deltas, join.limit))
            }
        }
        // The order comes from ShortestPath.cpp; one loop per level needs none.
        31 => out.p(union_pt_chained_outside_in(&pa, |p| (0..p.len()).collect())),
        32 => {
            out.e(union_safety_offset_ex(&a));
            out.p(union_safety_offset(&pa))
        }
        _ => {}
    }
    out.0
}

fn main() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).expect("requests on stdin");
    let mut out = String::new();
    for row in input.lines() {
        out.push_str(&answer(row));
        out.push('\n')
    }
    print!("{out}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn answers_match_the_reference() {
        let requests = include_str!("../tests/clip_requests.txt");
        let answers = include_str!("../tests/clip_answers.txt");
        assert_eq!(requests.lines().count(), answers.lines().count());
        for (i, (request, answer)) in requests.lines().zip(answers.lines()).enumerate() {
            assert_eq!(super::answer(request), answer, "request {i}")
        }
    }
}
