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
    use orca_geometry::{AabbTreeLines, AabbTreeTriangles, KDTreeIndirect, Linef};
    let points: Vec<_> = mesh.vertices().iter().map(|v| v.map(f64::from)).collect();
    let kd = KDTreeIndirect::new(&points);
    kd.visit_nearby(p, 10., |j| write!(s, "{j} ").unwrap());
    s.push_str("| ");
    for j in kd.nearby_filtered(p, 10., |i| i % 2 == 0) {
        write!(s, "{j} ").unwrap();
    }
    s.push_str("| ");
    for j in kd.in_box_filtered(p.map(|x| x - 6.), p.map(|x| x + 6.), |i| i % 2 == 0) {
        write!(s, "{j} ").unwrap();
    }
    s.push_str("| ");
    let xy = |v: [f64; 3]| [v[0], v[1]];
    let lines: Vec<_> = (0..n).map(|i| Linef { a: xy(points[i]), b: xy(points[(i + 1) % n]) }).collect();
    let dist = AabbTreeLines::new(&lines);
    let (len, idx, [x, y]) = dist.distance_from_lines(xy(p), true);
    write!(s, "{} {} {} {} ", len.to_bits(), idx.unwrap(), x.to_bits(), y.to_bits()).unwrap();
    for ([x, y], i) in dist.sorted_intersections(Linef { a: xy(p), b: [11., 11.] }) {
        write!(s, "{i} {} {} ", x.to_bits(), y.to_bits()).unwrap();
    }
    let aabb = AabbTreeTriangles::new_f32(mesh.vertices(), mesh.indices(), 0.).unwrap();
    write!(s, "| {} ", aabb.any_in_radius_squared(p, 5.) as u8).unwrap();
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
