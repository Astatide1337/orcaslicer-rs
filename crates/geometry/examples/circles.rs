use orca_geometry::circle_ransac;
use std::io::{self, BufRead};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let n: usize = t.next().unwrap().parse().unwrap();
    let k = t.next().unwrap().parse().unwrap();
    let pts: Vec<_> = (0..n).map(|_| std::array::from_fn(|_| t.next().unwrap().parse().unwrap())).collect();
    let (c, err) = circle_ransac(&pts, k).unwrap();
    format!("{:x} {:x} {:x} {:x} end", c.center[0].to_bits(), c.center[1].to_bits(), c.radius.to_bits(), err.to_bits())
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?));
    }
    Ok(())
}
#[test]
fn circles() {
    let actual =
        include_str!("../../../oracle/geometry/circles.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/circles_expected.txt").trim());
}
