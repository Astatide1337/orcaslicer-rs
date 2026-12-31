use orca_mesh::*;
use std::fmt::Write;
use std::io::{self, BufRead};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let op = t.next().unwrap();
    let [r, h, a, b]: [f64; 4] = std::array::from_fn(|_| t.next().unwrap().parse().unwrap());
    let m = match op {
        "0" => its_make_cube(r, h, a),
        "1" => its_make_cylinder(r, h, a),
        "2" => its_make_frustum(r, h, a),
        "3" => its_make_cone(r, h, a),
        "4" => its_make_torus(r, h, a, b),
        "5" => its_make_sphere(r, a),
        "6" => its_make_frustum_dowel(r, h, a as usize),
        "7" => its_make_snap(r, h, a as f32, b as f32),
        _ => panic!(),
    };
    let mut s = format!("{} {} ", m.vertices().len(), m.indices().len());
    for x in m.vertices().iter().flatten() {
        write!(s, "{:x} ", x.to_bits()).unwrap()
    }
    for i in m.indices().iter().flatten() {
        write!(s, "{i} ").unwrap()
    }
    let p = m.mass_properties();
    let transform = orca_geometry::Transformation {
        matrix: [[-0.3, 0.1, -0.7, 10.], [0.4, 1.1, 0.5, -12.], [0.03, 0.8, 1.7, 13.]],
    };
    for q in [p, p.transformed(transform)] {
        for x in [q.mass, q.volume].into_iter().chain(q.center).chain(q.spread.into_iter().flatten()) {
            write!(s, "{:x} ", x.to_bits()).unwrap();
        }
    }
    let solid = TriangleMesh::new(m);
    for bb in [
        solid.transformed_bounding_box(transform),
        solid.transformed_bounding_box_above(transform, 13. + h * 0.25),
        solid.transformed_bounding_box_above(transform, 1e6),
    ] {
        write!(s, "{} ", u8::from(bb.defined)).unwrap();
        if bb.defined {
            for x in bb.min.into_iter().chain(bb.max) {
                write!(s, "{:x} ", x.to_bits()).unwrap();
            }
        }
    }
    s.push_str("end");
    s
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?));
    }
    Ok(())
}
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn solids() {
    let actual = include_str!("../../../oracle/geometry/solids.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/solids_expected.txt").trim());
}
