use orca_edit::{BooleanBackend::*, BooleanOp::*, boolean_mesh};
use std::fmt::Write;
fn replay(line: &str) -> String {
    replay_with_shear(line, false)
}
fn replay_with_shear(line: &str, shear: bool) -> String {
    let mut fields = line.split_whitespace();
    let engine = fields.next().unwrap().parse::<usize>().unwrap();
    let op = fields.next().unwrap().parse::<usize>().unwrap();
    let (mut left, mut right) = if engine == 2 {
        let mut mesh = || {
            let nv = fields.next().unwrap().parse::<usize>().unwrap();
            let nf = fields.next().unwrap().parse::<usize>().unwrap();
            orca_mesh::IndexedTriangleSet::new(
                (0..nv).map(|_| std::array::from_fn(|_| fields.next().unwrap().parse().unwrap())).collect(),
                (0..nf).map(|_| std::array::from_fn(|_| fields.next().unwrap().parse().unwrap())).collect(),
            )
            .unwrap()
        };
        (mesh(), mesh())
    } else {
        let [x, y, z, a, b, c, dx, dy, dz] = std::array::from_fn(|_| fields.next().unwrap().parse::<f32>().unwrap());
        let left = orca_mesh::its_make_cube(x.into(), y.into(), z.into());
        let mut right = orca_mesh::its_make_cube(a.into(), b.into(), c.into());
        right.translate([dx, dy, dz]);
        (left, right)
    };
    if shear {
        let t = orca_geometry::Transformation::from_linear([[1., 1., 0.], [0., 1., 0.], [0., 0., 1.]]);
        left.transform(t, false);
        right.transform(t, false);
    }
    let m = boolean_mesh(&left, &right, [Union, Difference, Intersection][op], [Mcut, Cgal, Mcut][engine], |_, _| true);
    let m = match m {
        Ok(m) => m,
        Err(e) => return format!("error {e}"),
    };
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

#[test]
fn disjoint_sheared_parts_with_overlapping_bounds() {
    let input = include_str!("../../../oracle/edit/sheared.txt");
    let expected = include_str!("../../../oracle/edit/sheared_expected.txt");
    assert_eq!(input.lines().count(), 6);
    assert_eq!(expected.lines().count(), 6);
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay_with_shear(line, true), answer, "{line}");
    }
}
