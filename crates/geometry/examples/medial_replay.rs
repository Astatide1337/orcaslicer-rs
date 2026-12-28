use orca_geometry::{ExPolygon, Point, Polygon, Scale, medial_axis};
use std::fmt::Write;
fn answer(row: &str) -> String {
    let mut input = row.split_whitespace().map(|x| x.parse::<i64>().unwrap());
    let mut read = || input.next().unwrap();
    let (min, max, n) = (read(), read(), read());
    let mut poly = ExPolygon::default();
    for i in 0..n {
        let points = (0..read()).map(|_| Point::new(read(), read())).collect();
        if i == 0 { poly.contour = Polygon { points } } else { poly.holes.push(Polygon { points }) }
    }
    let paths = match medial_axis(&poly, min as f64, max as f64, Scale::Standard) {
        Ok(paths) => paths,
        Err(orca_voronoi::BvError::IndexError(message)) => return message,
        Err(err) => panic!("{err}"),
    };
    let mut out = paths.len().to_string();
    for p in paths {
        write!(out, " {} {} {}", p.endpoints[0] as u8, p.endpoints[1] as u8, p.path.points.len()).unwrap();
        for q in p.path.points {
            write!(out, " {} {}", q.x, q.y).unwrap()
        }
        for w in p.width {
            write!(out, " {:x}", w.to_bits()).unwrap()
        }
    }
    out
}
fn main() {
    use rayon::prelude::*;
    use std::io::Read;
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let rows = input.lines().collect::<Vec<_>>();
    for line in rows.par_iter().map(|row| answer(row)).collect::<Vec<_>>() {
        println!("{line}")
    }
}
#[test]
fn matches_reference() {
    let cases = include_str!("../tests/medial_requests.txt");
    let expected = include_str!("../tests/medial_answers.txt");
    assert_eq!(cases.lines().count(), expected.lines().count());
    for (case, result) in cases.lines().zip(expected.lines()) {
        assert_eq!(answer(case), result, "{case}")
    }
}
