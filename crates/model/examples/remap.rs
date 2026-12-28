use orca_geometry::Transformation;
use orca_mesh::its_make_cube;
use orca_model::{ModelObject, ModelVolumeType, TriangleSelector};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let [x, y, z]: [f64; 3] = std::array::from_fn(|_| t.next().unwrap().parse().unwrap());
    let reuse = t.next() == Some("1");
    let mut tr = Transformation::default();
    tr.set_offset(std::array::from_fn(|_| t.next().unwrap().parse().unwrap()));
    let mut obj = ModelObject::default();
    let v = obj.add_volume(its_make_cube(x, y, z), ModelVolumeType::ModelPart);
    let p = &mut v.mmu_segmentation_facets;
    for (i, text) in t.enumerate() {
        if text != "-" {
            p.set_triangle_from_string(i, text);
        }
    }
    let result = TriangleSelector::remap_painting(&v.mesh, p, &v.mesh, tr, reuse.then_some(p));
    let mut s = String::new();
    for i in 0..12 {
        write!(s, "{}/", result.get_triangle_as_string(i)).unwrap();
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
fn remap() {
    let actual = include_str!("../../../oracle/model/remap.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/model/remap_expected.txt").trim());
}
