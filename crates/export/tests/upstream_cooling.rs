//! tests/fff_print/test_cooling.cpp
use orca_arrange::{ArrangeParams, Bed, arrange_objects};
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, option::Value};
use orca_export::{export, plate};
use orca_geometry::{Point, Scale};
use orca_mesh::{IndexedTriangleSet, its_make_cube, its_make_cylinder, its_make_sphere};
use orca_model::{Model, ModelVolumeType};
use orca_slicer::print::Print;
use std::f64::consts::PI;

fn slice(mesh: IndexedTriangleSet, options: &[(&str, &str)]) -> String {
    let mut config = DynamicConfig::full_print_config();
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    for &(key, value) in options {
        config.set_deserialize(key, value, &mut context).unwrap();
    }
    config.insert("gcode_comments", Value::Bool(true));
    let mut model = Model::default();
    let object = model.add_object();
    object.add_volume(mesh, ModelVolumeType::ModelPart);
    object.add_instance(Default::default());
    object.ensure_on_bed(false);
    let distance = Scale::Standard.scaled(config.min_object_distance());
    let params = ArrangeParams { min_obj_distance: distance, ..Default::default() };
    arrange_objects(&mut model, &Bed::Infinite(Point::default()), &params, |_| {}).unwrap();
    let mut print = Print::default();
    print.apply(model, config).unwrap();
    let plate = plate::process_valid(&mut print, 0).unwrap();
    export(&print, &plate, 0).unwrap().gcode
}

#[test]
fn the_fan_is_held_off_for_the_initial_layers() {
    let options = [("cooling", "1"), ("close_fan_the_first_x_layers", "5")];
    assert!(slice(its_make_cube(20., 20., 20.), &options).contains("M106 S0"));
}

#[test]
fn cooling_consumes_its_internal_speed_markers() {
    let gcode = slice(its_make_cube(20., 20., 20.), &[("layer_height", "0.2")]);
    assert!(!gcode.contains(";_EXTRUDE_SET_SPEED"));
}

const OVERHANG_FAN: [(&str, &str); 6] = [
    ("enable_overhang_bridge_fan", "1"),
    ("fan_max_speed", "20"),
    ("fan_min_speed", "20"),
    ("overhang_fan_speed", "100"),
    ("overhang_fan_threshold", "50%"),
    ("slow_down_for_layer_cooling", "0"),
];

fn arc(line: &str) -> bool {
    line.starts_with("G2 ") || line.starts_with("G3 ")
}

#[test]
fn arc_fitting_remains_active_with_overhang_fan_control() {
    let slice_with = |mesh, speed| {
        let mut options = OVERHANG_FAN.to_vec();
        options.extend([
            ("enable_arc_fitting", "1"),
            ("enable_overhang_speed", speed),
            ("initial_layer_print_height", "0.2"),
            ("layer_height", "0.2"),
            ("layer_change_gcode", ";TEST_LAYER=[layer_num]"),
        ]);
        slice(mesh, &options)
    };
    let cylinder = || its_make_cylinder(25., 10., 2. * PI / 72.);
    for speed in ["1", "0"] {
        let gcode = slice_with(cylinder(), speed);
        let mut layers = 0;
        assert!(
            gcode.lines().any(|line| {
                layers += usize::from(line.starts_with(";TEST_LAYER="));
                layers > 1 && arc(line)
            }),
            "overhang speed {speed}"
        );
    }
    let (mut fan, mut outer) = (false, false);
    let found = slice_with(its_make_sphere(50., 2. * PI / 72.), "0").lines().any(|line| {
        if line.starts_with("M106 S255") {
            fan = true;
        } else if line.starts_with("M106 S0") || line.starts_with("M107") {
            fan = false;
        } else if line.starts_with(";TYPE:") {
            outer = line == ";TYPE:Outer wall";
        }
        fan && outer && arc(line)
    });
    assert!(found);
}

#[test]
fn overhang_fan_transitions_do_not_depend_on_overhang_speed() {
    let slice_with = |speed| {
        let mut options = OVERHANG_FAN.to_vec();
        options.extend([
            ("bridge_speed", "2"),
            ("enable_arc_fitting", "0"),
            ("enable_overhang_speed", speed),
            ("initial_layer_print_height", "0.3"),
            ("inner_wall_speed", "30"),
            ("layer_height", "0.3"),
            ("outer_wall_speed", "30"),
            ("overhang_1_4_speed", "30"),
            ("overhang_2_4_speed", "29"),
            ("overhang_3_4_speed", "6"),
            ("overhang_4_4_speed", "3"),
            ("slowdown_for_curled_perimeters", "0"),
            ("layer_change_gcode", ";TEST_LAYER_Z=[layer_z]"),
        ]);
        slice(its_make_sphere(50., PI / 24.), &options)
    };
    let fan_commands = |gcode: &str| {
        let mut layer = String::new();
        let mut commands = vec![];
        for line in gcode.lines() {
            if line.starts_with(";TEST_LAYER_Z=") {
                layer = line.into();
            } else if !layer.is_empty() && (line.starts_with("M106") || line.starts_with("M107")) {
                commands.push((layer.clone(), line.to_owned()));
            }
        }
        commands
    };
    let feedrates = |gcode: &str| {
        gcode.split_ascii_whitespace().filter(|w| w.starts_with('F')).map(str::to_owned).collect::<Vec<_>>()
    };
    let (without, with) = (slice_with("0"), slice_with("1"));
    let fans = fan_commands(&without);
    assert!(!fans.is_empty());
    assert!(fans.iter().any(|(_, command)| command.contains("S255")));
    assert_ne!(feedrates(&with), feedrates(&without));
    assert_eq!(fan_commands(&with), fans);
}
