//! The fuzzy skin scenarios of the pinned tests/libslic3r/test_arachne_walls.cpp.

use orca_arachne::Junction;
use orca_config::{
    enums::{FuzzySkinMode, FuzzySkinType, NoiseType},
    placeholder::Mt19937,
};
use orca_geometry::{Point, Scale};
use orca_perimeters::fuzzy::FuzzySkin;

const S: Scale = Scale::Standard;

/// A closed 20 mm square of uniform width, fuzzed with a thickness of three line widths.
fn fuzzed(mode: FuzzySkinMode, noise: NoiseType, height: f64) -> Vec<Junction> {
    let (s, width) = (S.scaled(20.), S.scaled(0.42));
    let mut line: Vec<Junction> = [(0, 0), (s, 0), (s, s), (0, s), (0, 0)]
        .map(|(x, y)| Junction { p: Point::new(x, y), width, perimeter_index: 0 })
        .into();
    let skin = FuzzySkin {
        kind: FuzzySkinType::All,
        first_layer: true,
        layer: 5,
        thickness: S.scaled(3. * 0.42),
        distance: S.scaled(0.3),
        mode,
        noise,
        noise_scale: 1.,
        octaves: 4,
        persistence: 0.5,
        ripples: 0,
        offset: 0.,
        layers_between: 0,
        scale: S,
    };
    skin.extrusion(&mut line, true, 1., height, &mut Mt19937::new(1));
    assert!(line.len() > 100);
    line
}

#[test]
fn fuzzy_widths_are_floored_at_the_minimum_the_flow_accepts() {
    use NoiseType::*;
    for height in [0.08, 0.2, 0.28] {
        for mode in [FuzzySkinMode::Extrusion, FuzzySkinMode::Combined] {
            for noise in [Classic, Perlin, Billow, RidgedMulti, Voronoi] {
                let narrowest = S.unscaled(fuzzed(mode, noise, height).iter().map(|j| j.width).min().unwrap());
                let floor = height * (1. - 0.25 * std::f64::consts::PI);
                assert!(narrowest < 0.42, "clamp not exercised: {height} {noise:?} {narrowest}");
                assert!(narrowest > floor, "{height} {noise:?} {narrowest} <= {floor}");
            }
        }
    }
}

#[test]
fn displacement_mode_leaves_widths_untouched() {
    let line = fuzzed(FuzzySkinMode::Displacement, NoiseType::Classic, 0.2);
    assert!(line.iter().all(|j| j.width == S.scaled(0.42)));
}
