use orca_geometry::{Axis, Transformation};
use std::fmt::Write;
use std::io::{self, BufRead};
fn replay(row: &str) -> String {
    let mut fields = row.split_ascii_whitespace();
    let i: usize = fields.next().unwrap().parse().unwrap();
    let axis = [Axis::X, Axis::Y, Axis::Z][i];
    let mut next = || fields.next().unwrap().parse::<f64>().unwrap();
    let m = Transformation { matrix: std::array::from_fn(|_| std::array::from_fn(|_| next())) };
    let v = [next(), next(), next()];
    let mut output = String::new();
    for k in 0..12 {
        let mut t = m;
        match k {
            0 => t.set_rotation(v),
            1 => t.set_rotation_axis(axis, v[i]),
            2 => t.set_scaling_factor(v.map(f64::abs)),
            3 => t.set_scaling_factor_axis(axis, v[i].abs()),
            4 => t.set_mirror(v),
            5 => t.set_mirror_axis(axis, v[i]),
            6 => t.reset_rotation(),
            7 => t.reset_scaling_factor(),
            8 => t.reset_skew(),
            9 => t = t.with_shrinkage_compensation(v),
            11 => t = t.inverse(),
            _ => {
                t = t.volume_to_bed_transformation(orca_geometry::BoundingBoxf3::new(
                    v.map(|x| -x.abs()),
                    v.map(|x| 2. * x.abs()),
                ))
            }
        }
        for x in t.matrix.iter().flatten() {
            write!(output, "{:x} ", x.to_bits()).unwrap();
        }
    }
    output + "end"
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
fn transforms() {
    let actual =
        include_str!("../../../oracle/geometry/transforms.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/transforms_expected.txt").trim());
}
