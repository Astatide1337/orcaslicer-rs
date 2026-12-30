//! tests/libslic3r/test_gcodereader.cpp
use orca_config::static_config::PrintConfig;
use orca_gcode::{Axis, GCodeReader};

/// The extrusion of the second of two moves that both give E1.
fn second_move_extrusion(reader: &mut GCodeReader) -> f32 {
    let mut extrusion = -1.;
    reader.parse_buffer("G1 X1 E1\nG1 X2 E1\n", |r, line| extrusion = line.dist(r, Axis::E));
    extrusion
}

#[test]
fn a_reader_measures_extrusion_as_relative_or_absolute_as_its_config_says() {
    for relative in [false, true] {
        let mut config = PrintConfig::default();
        config.use_relative_e_distances = relative;
        let mut reader = GCodeReader::new(&config);
        let mut copy = reader.clone();
        assert_eq!(copy.relative_e, relative);
        for reader in [&mut reader, &mut copy] {
            assert_eq!(second_move_extrusion(reader), if relative { 1. } else { 0. });
        }
    }
}

#[test]
fn a_reader_from_the_default_config_uses_its_extrusion_mode() {
    let config = PrintConfig::default();
    let mut reader = GCodeReader::new(&config);
    let expected = if config.use_relative_e_distances { 1. } else { 0. };
    assert_eq!(second_move_extrusion(&mut reader), expected);
}
