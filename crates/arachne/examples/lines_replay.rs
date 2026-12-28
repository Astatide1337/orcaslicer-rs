use orca_arachne::{ExtrusionLine, Junction, stitch};
use orca_geometry::{Point, Scale};
use std::fmt::Write;

fn answer(row: &str) -> String {
    let mut input = row.split_whitespace().map(|x| x.parse::<i64>().unwrap());
    let mut read = || input.next().unwrap();
    let width = read();
    let mut lines = Vec::new();
    for _ in 0..read() {
        let odd = read() != 0;
        let junctions = (0..read())
            .map(|_| Junction { p: Point::new(read(), read()), width: read(), perimeter_index: 0 })
            .collect();
        lines.push(ExtrusionLine { odd, junctions, ..Default::default() });
    }
    let paths = stitch(&lines, width, Scale::Standard);
    let mut out = paths.len().to_string();
    for mut l in paths {
        l.simplify(2500000000, 625000000, 100000000, Scale::Standard);
        write!(out, " {} {} {} {}", l.odd as u8, l.closed as u8, l.length(), l.junctions.len()).unwrap();
        for j in l.junctions {
            write!(out, " {} {} {}", j.p.x, j.p.y, j.width).unwrap()
        }
    }
    out
}
fn main() {
    let mut out = String::new();
    for row in std::io::stdin().lines() {
        writeln!(out, "{}", answer(&row.unwrap())).unwrap()
    }
    print!("{out}")
}
#[test]
fn matches_reference() {
    let cases = include_str!("../tests/lines_requests.txt");
    let expected = include_str!("../tests/lines_answers.txt");
    assert_eq!(cases.lines().count(), expected.lines().count());
    for (case, result) in cases.lines().zip(expected.lines()) {
        assert_eq!(answer(case), result, "{case}")
    }
}
