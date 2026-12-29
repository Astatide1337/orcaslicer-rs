use orca_edit::texture::{Blend, Layer, Projection, Tile, refined};
use orca_model::{Model, ModelVolumeType};

#[test]
fn eight_slots_share_refinement_and_blend_in_slot_order() {
    let mut model = Model::default();
    let mesh = orca_mesh::its_make_cube(8., 8., 8.);
    let v = model.add_object().add_shared_volume(mesh.into(), ModelVolumeType::ModelPart);
    let mut png = vec![];
    let mut enc = png::Encoder::new(&mut png, 2, 2);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&[255; 4]).unwrap();
    let mut layers: Vec<_> = (0..8)
        .rev()
        .map(|slot| {
            for i in 0..v.mesh.indices().len() {
                assert!(v.texture_displacement_facets[slot].set_triangle_from_string(i, "4"))
            }
            Layer {
                slot,
                png: &png,
                projection: Projection::Triplanar,
                midlevel: 0.,
                edge_smoothing: 0.,
                invert: false,
                offset: [0.; 2],
                rotation_deg: 0.,
                tile_mm: 1.,
                tile: Tile::Repeat,
                depth_mm: 0.125,
                blend: if slot == 7 { Blend::Override } else { Blend::Add },
                adjustments: Default::default(),
                color_enabled: false,
            }
        })
        .collect();
    let mut stages = vec![];
    let combined = refined(v, &layers, 2., |p| {
        stages.push(p);
        true
    })
    .unwrap()
    .unwrap();
    assert!(stages.is_sorted());
    assert_eq!(stages.last(), Some(&100));
    assert_ne!(v.mesh.vertices(), combined.vertices());
    assert!(refined(v, &layers, 2., |p| p < 50).is_err());
    assert!(v.texture_displacement_facets.iter().all(|m| !m.is_empty()));
    for slot in 0..7 {
        v.texture_displacement_facets[slot] = Default::default()
    }
    layers.truncate(1);
    let last = refined(v, &layers, 2., |_| true).unwrap().unwrap();
    assert_eq!(last, combined);
}
