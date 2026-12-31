//! tests/libslic3r/test_calib.cpp
use orca_calibration::{Params, refresh_pressure_pattern};
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use orca_geometry::Transformation;
use orca_model::{Model, ModelVolumeType};

fn generate(settings: &[(&str, &str)], p: &Params) -> String {
    let mut config = DynamicConfig::full_print_config();
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    for &(key, value) in settings {
        config.set_deserialize(key, value, &mut context).unwrap();
    }
    let mut model = Model::default();
    let object = model.add_object();
    object.add_volume(orca_mesh::its_make_cube(20., 20., 20.), ModelVolumeType::ModelPart);
    object.add_instance(Transformation::default());
    refresh_pressure_pattern(&mut model, &config, p).unwrap();
    model.custom_gcode.gcodes.iter().map(|item| item.extra.as_str()).collect()
}

fn extrusion(gcode: &str) -> impl Iterator<Item = f64> {
    gcode.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        matches!(words.next(), Some("G0" | "G1" | "G92"))
            .then(|| words.find_map(|w| w.strip_prefix('E')?.parse().ok()))
            .flatten()
    })
}

#[test]
fn zero_calibration_line_width_resolves_to_a_positive_default() {
    let gcode = generate(&[("line_width", "0"), ("initial_layer_line_width", "0")], &Params::default());
    assert!(extrusion(&gcode).any(|e| e > 0.));
}

#[test]
fn pattern_resets_the_extruder_after_the_final_layer_in_absolute_e_mode() {
    let p = Params { start: 0., end: 0.08, step: 0.002, ..Default::default() };
    let settings = [("use_relative_e_distances", "0"), ("line_width", "0.45"), ("initial_layer_line_width", "0.45")];
    let values: Vec<f64> = extrusion(&generate(&settings, &p)).collect();
    assert!(values.iter().copied().fold(0., f64::max) > 1.);
    assert!(values.last().unwrap().abs() <= 1e-9);
}
