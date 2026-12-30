use orca_edit::{auto_brim_ears, lay_on_face, lay_on_face_planes};
use orca_model::{ModelObject, ModelVolumeType};
use std::fmt::Write;
fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [x, y, z, angle, detection, threshold, index] =
        std::array::from_fn(|_| fields.next().unwrap().parse::<f64>().unwrap());
    let mut obj = ModelObject::default();
    obj.add_volume(orca_mesh::its_make_cube(x, y, z), ModelVolumeType::ModelPart);
    obj.add_instance(Default::default());
    auto_brim_ears(&mut obj, 0, detection as f32, threshold as f32, 2., |_, _| true).unwrap();
    let mut out = String::new();
    for p in &obj.brim_points {
        for x in p.pos {
            write!(out, "{:x} ", x.to_bits()).unwrap();
        }
    }
    obj.instances[0].transform = orca_geometry::assemble_transform([0.; 3], [angle, 0., 0.], [1.; 3], [1.; 3]);
    let planes = lay_on_face_planes(&obj).unwrap();
    write!(out, "planes {} ", planes.len()).unwrap();
    for p in &planes {
        for x in p.normal.into_iter().chain(p.center) {
            write!(out, "{:x} ", x.to_bits()).unwrap();
        }
        write!(out, "{:x} ", p.area.to_bits()).unwrap();
    }
    if !planes.is_empty() {
        lay_on_face(&mut obj, 0, planes[index as usize % planes.len()].normal).unwrap();
    }
    for x in obj.instances[0].transform.matrix.into_iter().flatten() {
        write!(out, "{:x} ", x.to_bits()).unwrap();
    }
    let mut model = orca_model::Model::default();
    model.objects.push(obj);
    for i in 1..4 {
        let obj = model.add_object();
        obj.add_volume(orca_mesh::its_make_cube(y, z, x), ModelVolumeType::ModelPart);
        let d = i as f64;
        obj.add_instance(Default::default()).transform.set_offset([d * z, d * d * x, angle * d]);
    }
    use orca_edit::Alignment::*;
    let index = index as usize;
    orca_edit::align_instances(
        &mut model,
        &[(0, 0), (1, 0), (2, 0), (3, 0)],
        index % 3,
        [Min, Max, Center, Distribute][index % 4],
        None,
    )
    .unwrap();
    for obj in model.objects {
        for d in obj.instances[0].transform.offset() {
            write!(out, "{:x} ", d.to_bits()).unwrap();
        }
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
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference_layout() {
    let input = include_str!("../../../oracle/edit/layout.txt");
    let expected = include_str!("../../../oracle/edit/layout_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
