use orca_geometry::{ExPolygon, Point, Polygon, triangulate_expolygons_2d};
use std::fmt::Write;
use std::io::{self, BufRead};
fn replay(row: &str) -> String {
    let mut fields = row.split_ascii_whitespace();
    let flip = fields.next().unwrap() == "1";
    let n: usize = fields.next().unwrap().parse().unwrap();
    let mut ring = || {
        let count: usize = fields.next().unwrap().parse().unwrap();
        let mut val = || fields.next().unwrap().parse().unwrap();
        Polygon::new((0..count).map(|_| Point::new(val(), val())).collect())
    };
    let p = ExPolygon { contour: ring(), holes: (0..n).map(|_| ring()).collect() };
    let mut s = String::new();
    for x in triangulate_expolygons_2d(&[p], flip, Default::default()).unwrap().iter().flatten() {
        write!(s, "{:x} ", x.to_bits()).unwrap();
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
fn tess() {
    let actual = include_str!("../../../oracle/geometry/tess.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/tess_expected.txt").trim());
}
