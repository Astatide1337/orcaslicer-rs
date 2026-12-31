//! tests/libslic3r/test_buildvolume.cpp
use orca_geometry::{BoundingBoxf3, Scale, Transformation};
use orca_plates::{BedOpenEdge, BuildVolume, BuildVolumeType, ObjectState};

fn rect_area(w: f64, d: f64) -> Vec<[f64; 2]> {
    vec![[0., 0.], [w, 0.], [w, d], [0., d]]
}

fn volume(bed: [f64; 2], height: f64, areas: &[Vec<[f64; 2]>], heights: &[f64]) -> BuildVolume {
    BuildVolume::new(&rect_area(bed[0], bed[1]), height, areas, heights, Scale::Standard)
}

fn bbox(min: [f64; 3], max: [f64; 3]) -> BoundingBoxf3 {
    let mut b = BoundingBoxf3::default();
    b.merge(min);
    b.merge(max);
    b
}

#[test]
fn falls_back_to_the_bed_height_when_extruder_printable_height_is_short() {
    let v = volume([200., 200.], 250., &[rect_area(200., 200.), rect_area(100., 200.)], &[180.]);
    assert_eq!(v.extruders.len(), 2);
    assert!((v.extruders[0].bbox.max[2] - 180.).abs() <= 1e-6);
    assert!((v.extruders[1].bbox.max[2] - 250.).abs() <= 1e-6);
}

#[test]
fn keeps_per_extruder_heights_when_both_vectors_match() {
    let v = volume([200., 200.], 250., &[rect_area(120., 200.), rect_area(100., 200.)], &[180., 200.5]);
    assert_eq!(v.extruders.len(), 2);
    assert!((v.extruders[0].bbox.max[2] - 180.).abs() <= 1e-6);
    assert!((v.extruders[1].bbox.max[2] - 200.5).abs() <= 1e-6);
}

#[test]
fn an_open_edge_ignores_only_that_edge() {
    use ObjectState::{Colliding, Inside};
    let mut v = volume([170., 200.], 200., &[], &[]);
    assert_eq!(v.kind, BuildVolumeType::Rectangle);

    let past_far_y = bbox([10., 50., 0.], [150., 1700., 1.]);
    let past_near_y = bbox([10., -50., 0.], [150., 100., 1.]);
    let past_near_x = bbox([-10., 50., 0.], [150., 100., 1.]);
    let past_far_x = bbox([10., 50., 0.], [190., 100., 1.]);
    let too_tall = bbox([10., 50., 0.], [150., 100., 250.]);

    let long_mesh = orca_mesh::its_make_cube(140., 1650., 1.);
    let mut trafo = Transformation::default();
    trafo.set_offset([10., 50., 0.]);
    let long = |v: &BuildVolume| v.object_state(&long_mesh, trafo, false, true);

    assert_eq!(v.volume_state_bbox(past_far_y, true), Colliding);
    assert_eq!(long(&v), Colliding);

    v.set_open_edge(Some(BedOpenEdge::MaxY));
    assert_eq!(v.volume_state_bbox(past_far_y, true), Inside);
    assert_eq!(long(&v), Inside);
    assert_eq!(v.volume_state_bbox(past_near_y, true), Colliding);
    assert_eq!(v.volume_state_bbox(past_near_x, true), Colliding);
    assert_eq!(v.volume_state_bbox(too_tall, true), Colliding);

    v.set_open_edge(Some(BedOpenEdge::MinX));
    assert_eq!(v.volume_state_bbox(past_near_x, true), Inside);
    assert_eq!(v.volume_state_bbox(past_far_x, true), Colliding);
    assert_eq!(v.volume_state_bbox(past_far_y, true), Colliding);
    assert_eq!(v.volume_state_bbox(past_near_y, true), Colliding);

    // The bed geometry itself stays finite.
    assert!((v.bbox.max[1] - 200.).abs() <= 1e-6);
    assert!(v.bbox.min[0].abs() <= 1e-6);
}
