use orca_config::{
    DynamicConfig, bed::get_shared_poly, static_config::PrintConfig, variants::effective_physical_extruder_map,
};
use orca_geometry::{BoundingBox, Point, Scale};

const WHOLE_BED: [[f64; 2]; 4] = [[0., 0.], [350., 0.], [350., 350.], [0., 350.]];

fn strip(left: f64, right: f64) -> Vec<[f64; 2]> {
    vec![[left, 0.], [right, 0.], [right, 350.], [left, 350.]]
}

fn printer(areas: Vec<Vec<[f64; 2]>>) -> PrintConfig {
    PrintConfig { printable_area: WHOLE_BED.to_vec(), extruder_printable_area: areas, ..PrintConfig::default() }
}

fn check_bounds(points: &[Point], left: f64, right: f64) {
    let bounds = BoundingBox::from_points(points, true);
    assert_eq!(bounds.min, Point::new_scale(Scale::Standard, left, 0.));
    assert_eq!(bounds.max, Point::new_scale(Scale::Standard, right, 350.));
}

// test_config.cpp:1921
#[test]
fn overlapping_extruder_areas_share_the_intersection() {
    let areas = vec![strip(0., 200.), strip(150., 350.)];
    let shared = get_shared_poly(&areas, &WHOLE_BED);
    check_bounds(&shared.points, 150., 200.);
    let config = DynamicConfig::from_static(&printer(areas));
    assert_eq!(config.get_bed_shape_with_share(true), shared.points);
}

// test_config.cpp:1933
#[test]
fn touching_or_disjoint_extruder_areas_have_no_shared_polygon() {
    for areas in [
        vec![strip(0., 175.), strip(175., 350.)],
        vec![strip(0., 100.), strip(250., 350.)],
        vec![strip(0., 200.), strip(150., 350.), strip(300., 350.)],
    ] {
        assert!(get_shared_poly(&areas, &WHOLE_BED).points.is_empty(), "{areas:?}");
    }
}

// test_config.cpp:1943
#[test]
fn malformed_extruder_areas_do_not_limit_the_shared_polygon() {
    let whole = printer(vec![]).get_bed_shape(false);
    assert_eq!(whole.len(), WHOLE_BED.len());
    assert_eq!(get_shared_poly(&[], &WHOLE_BED).points, whole);
    for count in 0..=2 {
        assert_eq!(get_shared_poly(&[vec![[10., 10.]; count]], &WHOLE_BED).points, whole);
    }
    for areas in [vec![vec![], strip(0., 200.)], vec![strip(0., 200.), vec![]]] {
        check_bounds(&get_shared_poly(&areas, &WHOLE_BED).points, 0., 200.);
    }
}

// test_config.cpp:1969
#[test]
fn placement_falls_back_to_whole_bed_without_a_shared_polygon() {
    let print = printer(vec![strip(0., 175.), strip(175., 350.)]);
    let config = DynamicConfig::from_static(&print);
    let whole = config.get_bed_shape_with_share(false);
    assert_eq!(whole.len(), WHOLE_BED.len());
    assert_eq!(config.get_bed_shape_with_share(true), whole);
    assert_eq!(print.get_bed_shape(true), whole);
}

// test_config.cpp:1982
#[test]
fn bed_outline_survives_exclusions_without_a_shared_polygon() {
    let config = PrintConfig {
        bed_exclude_area: vec![[0., 0.], [20., 0.], [20., 20.], [0., 20.]],
        ..printer(vec![strip(0., 175.), strip(175., 350.)])
    };
    let outline = config.get_bed_shape_with_excluded_area(true);
    check_bounds(&outline.points, 0., 350.);
}

// test_config.cpp:2002, 2010
#[test]
fn authored_physical_extruder_maps_preserve_sharing_and_permutations() {
    assert_eq!(effective_physical_extruder_map(Some(&[0, 0, 0, 0, 1, 2, 3]), 7), [0, 0, 0, 0, 1, 2, 3]);
    assert_eq!(effective_physical_extruder_map(Some(&[1, 0]), 2), [1, 0]);
}

// test_config.cpp:2026
#[test]
fn physical_extruder_map_has_one_entry_per_nozzle() {
    for count in [1, 2, 4, 7] {
        assert_eq!(effective_physical_extruder_map(None, count).len(), count as usize);
        assert_eq!(effective_physical_extruder_map(Some(&[0]), count).len(), count as usize);
    }
}

// test_config.cpp:2038
#[test]
fn physical_extruder_map_is_usable_without_a_nozzle_count() {
    assert_eq!(effective_physical_extruder_map(None, 0), [0]);
}
