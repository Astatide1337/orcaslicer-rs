use orca_config::Value;
use orca_mesh::{IndexedTriangleSet, its_make_cube};
use orca_model::{Model, ModelVolumeType};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let n: usize = t.next().unwrap().parse().unwrap();
    let [a, b]: [i32; 2] = std::array::from_fn(|_| t.next().unwrap().parse().unwrap());
    let mut m = IndexedTriangleSet::default();
    for _ in 0..n {
        let mut num = || t.next().unwrap().parse().unwrap();
        let mut cube = its_make_cube(num(), num(), num());
        cube.translate(std::array::from_fn(|_| t.next().unwrap().parse().unwrap()));
        m.merge(&cube);
    }
    let mut model = Model::default();
    let obj = model.add_object();
    if a >= 0 {
        obj.config.insert("extruder", Value::Int(a));
    }
    let v = obj.add_volume(m, ModelVolumeType::ModelPart);
    if b >= 0 {
        v.config.insert("extruder", Value::Int(b));
    }
    v.name = "block".into();
    let base = v.id.0;
    if b == 6 {
        for i in 0..n {
            v.mmu_segmentation_facets.set_triangle_from_string(i * 12, "841");
        }
    }
    let mut s = format!("{} ", obj.split_volume_with_paint(0, b == 6).unwrap());
    for part in &obj.volumes {
        write!(s, "{} {} {} ", part.name, part.id.0 - base, part.extruder_id(&obj.config)).unwrap();
        for x in part.transform.offset().into_iter().chain(part.source.mesh_offset) {
            write!(s, "{:x} ", x.to_bits()).unwrap();
        }
        let m = &part.mesh;
        write!(s, "{} {} ", m.vertices().len(), m.indices().len()).unwrap();
        for x in m.vertices().iter().flatten() {
            write!(s, "{:x} ", x.to_bits()).unwrap();
        }
        for x in m.indices().iter().flatten() {
            write!(s, "{x} ").unwrap();
        }
        if b == 6 {
            for j in 0..12 {
                write!(s, "{}/", part.mmu_segmentation_facets.get_triangle_as_string(j)).unwrap();
            }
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
fn parts() {
    let actual = include_str!("../../../oracle/model/parts.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/model/parts_expected.txt").trim());
}
