use orca_arachne::{ExtrusionLine, ExtrusionSource, Junction, WallParams, extrusion_paths_append};
use orca_clipper2::z::Point64;
use orca_config::static_config::{PrintConfig, PrintObjectConfig};
use orca_geometry::{Point, Scale};

#[test]
fn first_layer_uses_smallest_nozzle() {
    let print = PrintConfig { nozzle_diameter: vec![0.8, 0.4], ..Default::default() };
    let obj = PrintObjectConfig {
        initial_layer_min_bead_width: 80.,
        min_bead_width: 60.,
        min_length_factor: 0.,
        wall_maximum_deviation: 0.,
        ..Default::default()
    };
    let params = |layer| WallParams::from_config(layer, &obj, &print, Scale::Standard).unwrap();
    assert_eq!(params(0).min_bead_width, 0.32);
    assert_eq!(params(1).min_bead_width, 0.24);
    assert_eq!(params(1).min_length_factor, 0.5);
    assert_eq!(params(0).wall_maximum_deviation, 25000);
}

#[test]
fn clipped_and_unclipped_width_pairs() {
    let path = vec![Point64::new_z(7, 8, 300000), Point64::new_z(11, 12, 400000), Point64::new_z(15, 18, 500000)];
    let line = ExtrusionLine {
        junctions: path.iter().map(|q| Junction { p: Point::new(q.x, q.y), width: q.z, perimeter_index: 0 }).collect(),
        ..Default::default()
    };
    let mut result = Vec::new();
    for src in [ExtrusionSource::Line(&line), ExtrusionSource::Clipped(&[path])] {
        extrusion_paths_append(&mut result, src, Scale::Standard, |path, res, eps| {
            assert_eq!((res, eps), (50000., 100.));
            [path]
        })
    }
    assert_eq!(result.len(), 2);
    assert_eq!(result[0], result[1]);
    assert_eq!(result[0].width, [300000., 400000., 400000., 500000.]);
}
