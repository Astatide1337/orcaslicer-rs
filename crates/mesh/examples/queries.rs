use orca_mesh::{AabbMesh, IndexedTriangleSet};
use std::fmt::Write;
use std::io::{self, BufRead};
fn replay(row: &str) -> String {
    let mut fields = row.split_ascii_whitespace();
    macro_rules! val {
        () => {
            fields.next().unwrap().parse().unwrap()
        };
    }
    let n: usize = val!();
    let m: usize = val!();
    let eps: u8 = val!();
    let mesh = IndexedTriangleSet::new(
        (0..n).map(|_| std::array::from_fn(|_| val!())).collect(),
        (0..m).map(|_| std::array::from_fn(|_| val!())).collect(),
    )
    .unwrap();
    let p = std::array::from_fn(|_| val!());
    let d = std::array::from_fn(|_| val!());
    let tree = AabbMesh::new(&mesh, eps != 0);
    let (i, dd, c) = tree.squared_distance(p).unwrap();
    let mut s = format!("{} {i} ", dd.to_bits());
    for v in c {
        write!(s, "{} ", v.to_bits()).unwrap();
    }
    let first = tree.query_ray_hit(p, d);
    if first.is_none() {
        s.push_str("-1 ");
    }
    for h in first.into_iter().chain(tree.query_ray_hits(p, d)) {
        write!(s, "{} {} ", h.face, h.distance.to_bits()).unwrap();
        for v in h.normal.into_iter().chain(h.position()) {
            write!(s, "{} ", v.to_bits()).unwrap();
        }
        write!(s, "{} ", h.is_inside() as u8).unwrap();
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
fn queries() {
    let actual =
        include_str!("../../../oracle/geometry/queries.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/queries_expected.txt").trim());
}
