use orca_geometry::{ExPolygon, Point, Polygon, triangulation};
use std::fmt::Write;
use std::io::{self, BufRead};
fn replay(row: &str) -> String {
    let mut fields = row.split_ascii_whitespace();
    let n: usize = fields.next().unwrap().parse().unwrap();
    let mut ring = || {
        let count: usize = fields.next().unwrap().parse().unwrap();
        let mut val = || fields.next().unwrap().parse().unwrap();
        Polygon::new((0..count).map(|_| Point::new(val(), val())).collect())
    };
    let p = ExPolygon { contour: ring(), holes: (0..n).map(|_| ring()).collect() };
    let mut s = String::new();
    for x in triangulation::triangulate(&p).iter().flatten() {
        write!(s, "{x} ").unwrap();
    }
    s + "end"
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?));
    }
    Ok(())
}
#[test]
fn cdt() {
    let actual = include_str!("../../../oracle/geometry/cdt.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/cdt_expected.txt").trim());
}
