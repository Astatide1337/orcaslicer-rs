use std::fmt::Write;
use std::io::{self, BufRead};
fn replay(row: &str) -> String {
    let mut fields = row.split_ascii_whitespace();
    let n: usize = fields.next().unwrap().parse().unwrap();
    let pts: Vec<_> = (0..n).map(|_| std::array::from_fn(|_| fields.next().unwrap().parse::<f32>().unwrap())).collect();
    let m = orca_mesh::its_convex_hull(&pts).unwrap();
    let mut out = String::new();
    for v in m.vertices() {
        write!(out, "{} ", pts.iter().position(|x| x == v).unwrap()).unwrap();
    }
    out.push_str("| ");
    for i in m.indices().iter().flatten() {
        write!(out, "{i} ").unwrap();
    }
    out + "end"
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?));
    }
    Ok(())
}
#[test]
fn hulls() {
    let actual = include_str!("../../../oracle/geometry/hulls.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/hulls_expected.txt").trim());
}
