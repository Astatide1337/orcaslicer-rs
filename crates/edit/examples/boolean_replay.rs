use orca_edit::{BooleanBackend::*, BooleanOp::*, boolean_mesh};
use std::fmt::Write;
fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [engine, op, x, y, z, a, b, c, dx, dy, dz] =
        std::array::from_fn(|_| fields.next().unwrap().parse::<f32>().unwrap());
    let left = orca_mesh::its_make_cube(x.into(), y.into(), z.into());
    let mut right = orca_mesh::its_make_cube(a.into(), b.into(), c.into());
    right.translate([dx, dy, dz]);
    let m = boolean_mesh(
        &left,
        &right,
        [Union, Difference, Intersection][op as usize],
        [Mcut, Cgal][engine as usize],
        |_, _| true,
    )
    .unwrap();
    let mut out = format!("{} {} ", m.vertices().len(), m.indices().len());
    for x in m.vertices().iter().flatten() {
        write!(out, "{:x} ", x.to_bits()).unwrap();
    }
    for i in m.indices().iter().flatten() {
        write!(out, "{i} ").unwrap();
    }
    out.push_str("end");
    out
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference_booleans() {
    let input = include_str!("../../../oracle/edit/boolean.txt");
    let expected = include_str!("../../../oracle/edit/boolean_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
