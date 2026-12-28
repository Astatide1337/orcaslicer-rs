use orca_geometry::{MinAreaBoundingBox, Point};
use std::io::{self, BufRead};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let n: usize = t.next().unwrap().parse().unwrap();
    let mut val = || t.next().unwrap().parse().unwrap();
    let pts: Vec<_> = (0..n).map(|_| Point::new(val(), val())).collect();
    let b = MinAreaBoundingBox::from_convex(&pts).unwrap();
    format!(
        "{} {} {:x} {:x} {:x} {:x} {:x} end",
        b.axis.x,
        b.axis.y,
        b.angle_to_x().to_bits(),
        b.width().to_bits(),
        b.height().to_bits(),
        (b.width() * 1e-6).to_bits(),
        (b.height() * 1e-6).to_bits()
    )
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?));
    }
    Ok(())
}
#[test]
fn boxes() {
    let actual = include_str!("../../../oracle/geometry/boxes.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/boxes_expected.txt").trim());
}
