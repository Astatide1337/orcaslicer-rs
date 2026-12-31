use orca_geometry::Transformation;
use orca_mesh::{Axis, its_make_cube};
use orca_model::{Model, ModelVolumeType};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let [n, k, op]: [usize; 3] = std::array::from_fn(|_| t.next().unwrap().parse().unwrap());
    let mut s = String::new();
    let mut m = Model::default();
    let base = m.id.0;
    write!(s, "{} ", m.add_material("PLA").id.0 - base).unwrap();
    let o = m.add_object();
    write!(s, "{} ", o.id.0 - base).unwrap();
    let mut number = || t.next().unwrap().parse::<f64>().unwrap();
    let matrix = |read: &mut dyn FnMut() -> f64| Transformation {
        matrix: std::array::from_fn(|_| std::array::from_fn(|_| read())),
    };
    for i in 0..n {
        let kind = if i % 3 == 2 { ModelVolumeType::NegativeVolume } else { ModelVolumeType::ModelPart };
        let v = o.add_volume(its_make_cube(number(), number(), number()), kind);
        write!(s, "{} ", v.id.0 - base).unwrap();
        for x in v.transform.offset() {
            write!(s, "{:x} ", x.to_bits()).unwrap()
        }
        {
            v.material_id = "PLA".into();
        }
        v.transform = matrix(&mut number);
    }
    for _ in 0..k {
        let inst = o.add_instance(matrix(&mut number));
        write!(s, "{} ", inst.id.0 - base).unwrap();
    }
    let axis = [Axis::X, Axis::Y, Axis::Z][op % 3];
    o.add_instance_components([4., -3., 1.], [0.75, 1.5, 2.], [-0.13, 0.42, 0.73], [-1., 1., 1.]);
    for x in o.min_max_z().unwrap() {
        write!(s, "{:x} ", x.to_bits()).unwrap();
    }
    for inst in &o.instances {
        let bb = o.instance_convex_hull_bounding_box(inst, op % 2 == 1).unwrap();
        for x in o.instance_z_range(inst).unwrap().into_iter().chain(bb.min).chain(bb.max) {
            write!(s, "{:x} ", x.to_bits()).unwrap();
        }
        let mut p = o.convex_hull_2d(inst.transform, Default::default()).unwrap();
        for i in 0..2 {
            if i != 0 {
                inst.transform_polygon(&mut p);
            }
            write!(s, "{} ", p.points.len()).unwrap();
            for pt in &p.points {
                write!(s, "{} {} ", pt.x, pt.y).unwrap();
            }
        }
    }
    o.center_around_origin(op % 2 == 1);
    o.scale([0.73, 1.2, 1.1]);
    o.mirror(axis);
    o.rotate(0.375 * (op as f64 - 2.), axis);
    o.translate_instances([10., -4., if op % 2 == 1 { -200. } else { 30. }]);
    o.ensure_on_bed(op % 2 == 1);
    for x in o.origin_translation.into_iter().chain(o.instances.iter().flat_map(|i| i.transform.offset())) {
        write!(s, "{:x} ", x.to_bits()).unwrap();
    }
    for bb in [o.bounding_box_exact(), o.bounding_box_approx()] {
        for x in bb.min.into_iter().chain(bb.max) {
            write!(s, "{:x} ", x.to_bits()).unwrap();
        }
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
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn place() {
    let actual = include_str!("../../../oracle/model/cases.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/model/place_expected.txt").trim());
}
