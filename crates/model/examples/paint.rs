use orca_mesh::its_make_cube;
use orca_model::{ModelObject, ModelVolumeType};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let state = t.next().unwrap().parse().unwrap();
    let mut obj = ModelObject::default();
    let volume = obj.add_volume(its_make_cube(4.1, 5.2, 6.3), ModelVolumeType::ModelPart);
    let paint = &mut volume.mmu_segmentation_facets;
    let mut s = String::new();
    for (i, text) in t.enumerate() {
        if text != "-" {
            paint.set_triangle_from_string(i, text);
        }
        write!(s, "{}/", paint.get_triangle_as_string(i)).unwrap();
    }
    s.push(' ');
    let selector = orca_model::TriangleSelector::new(&volume.mesh, paint);
    for m in [selector.get_facets(state), selector.get_facets_strict(state).0] {
        write!(s, "{} {} ", m.vertices().len(), m.indices().len()).unwrap();
        for x in m.vertices().iter().flatten() {
            write!(s, "{:x} ", x.to_bits()).unwrap()
        }
        for i in m.indices().iter().flatten() {
            write!(s, "{i} ").unwrap()
        }
    }
    let mut dump = |volume: &orca_model::ModelVolume| {
        write!(s, "{} ", volume.is_mm_painted_everywhere() as u8).unwrap();
        for id in volume.get_extruders_from_multi_material_painting() {
            write!(s, "{id},").unwrap();
        }
        s.push(' ');
        for i in 0..12 {
            write!(s, "{}/", volume.mmu_segmentation_facets.get_triangle_as_string(i)).unwrap();
        }
    };
    dump(volume);
    volume.mmu_segmentation_facets.shift_states_above(&volume.mesh, 2, -1);
    dump(volume);
    volume
        .mmu_segmentation_facets
        .remap_states(&volume.mesh, &std::array::from_fn(|i| if i == 0 { 0 } else { 33 - i as u8 }));
    dump(volume);
    volume.mmu_segmentation_facets.set_enforcer_block_type_limit(&volume.mesh, 20, 17, 3);
    dump(volume);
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
fn paint() {
    let actual = include_str!("../../../oracle/model/paint.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/model/paint_expected.txt").trim());
}
