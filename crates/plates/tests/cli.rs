use orca_config::{DynamicConfig, Value};
use orca_geometry::Transformation;
use orca_mesh::its_make_cube;
use orca_model::{Model, ModelVolumeType};
use orca_plates::*;
use orca_project::Plate;

fn model() -> Model {
    let mut m = Model::default();
    let o = m.add_object();
    o.add_volume(its_make_cube(20., 20., 20.), ModelVolumeType::ModelPart);
    o.add_instance(Transformation::default()).translate([40., 40., 0.]);
    m
}
fn plates() -> PartPlateList {
    PartPlateList::new(
        [200., 200., 150.],
        Shapes { bed: vec![[0., 0.], [200., 0.], [200., 200.], [0., 200.]], ..Default::default() },
    )
}
#[test]
fn plain_model_without_arrangement() {
    let mut m = model();
    let mut l = plates();
    l.reload_all_objects(&m).unwrap();
    let p = &l.plates[0];
    assert_eq!(p.printable_instance_size(&m), 1);
    assert_eq!(p.get_objects_bounding_box(&m).min, [40., 40., 0.]);
    let mut c = DynamicConfig::default();
    c.set("filament_colour", Value::Strings(vec!["#fff".into(), "#000".into()])).unwrap();
    c.set("support_filament", Value::Int(2)).unwrap();
    c.set("enable_support", Value::Bool(true)).unwrap();
    assert_eq!(p.get_extruders_under_cli(&m, &c, true, true).unwrap(), [1, 2]);
    assert_eq!(p.volume.update_print_volume_state(&mut m).unwrap(), 1);
    p.translate_all_instance(&mut m, [150., 0., 0.]);
    l.notify_instance_update(&m, (0, 0)).unwrap();
    assert_eq!(l.find_instance((0, 0)), Some(0));
    assert_eq!(l.find_instance_totally((0, 0)), None);
    assert!(!l.plates[0].has_printable_instances(&m));
    assert!(l.add_to_plate(&mut m, (0, 0), 2).is_err());
    l.create_plate(&mut m, false).unwrap();
    l.add_to_plate(&mut m, (0, 0), 1).unwrap();
    assert_eq!(l.find_instance_totally((0, 0)), Some(1));
    l.plates[1].duplicate_all_instance(&mut m, 1, &Default::default()).unwrap();
    assert_eq!(m.objects.len(), 2);
    assert_ne!(m.objects[0].id, m.objects[1].id);
    assert_eq!(l.plates[1].printable_instance_size(&m), 2);
}
#[test]
fn project_plate_data() {
    let m = model();
    let mut l = plates();
    let data = Plate {
        settings: [
            ("plater_name", "Left"),
            ("locked", "true"),
            ("spiral_mode", "false"),
            ("filament_maps", "0 2"),
            ("filament_volume_maps", "1 3"),
            ("first_layer_print_sequence", "2 1"),
            ("other_layers_print_sequence", "2 5 2 1"),
            ("other_layers_print_sequence_nums", "1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect(),
        instances: vec![],
        objects_and_instances: vec![],
        ..Default::default()
    };
    l.load_from_3mf_structure(&m, &[data]).unwrap();
    let p = &l.plates[0];
    assert!(p.locked);
    assert_eq!(p.name, "Left");
    assert_eq!(p.get_first_layer_print_sequence(), [2, 1]);
    assert_eq!(p.get_other_layers_print_sequence(), [&[2, 5, 2, 1]]);
    let data = l.store_to_3mf_structure().unwrap();
    assert_eq!(data[0].objects_and_instances, [(0, 0)]);
    assert_eq!(data[0].settings["filament_maps"], "1 2");
    assert_eq!(data[0].settings["filament_volume_maps"], "1 0");
    l.load_from_3mf_structure(&m, &data).unwrap();
    assert_eq!(l.store_to_3mf_structure().unwrap()[0].settings, data[0].settings);
}

#[test]
fn imex_plate_modes_and_head_assignments_are_editable_after_load() {
    let m = model();
    let mut l = plates();
    let data = Plate {
        settings: [("imex_parallel_mode", "Mirror"), ("imex_head_filament_map", "1:2")]
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
        ..Default::default()
    };
    l.load_project_plates(&m, &[data]).unwrap();
    let p = &mut l.plates[0];
    assert_eq!(p.imex_mode(&DynamicConfig::default()), "Mirror");
    assert_eq!(p.config.string("imex_head_filament_map"), Some("1:2"));
    p.config.insert("imex_parallel_mode", Value::String("Copy".into()));
    p.config.remove("imex_head_filament_map");
    let saved = l.store_to_3mf_structure().unwrap();
    assert_eq!(saved[0].settings["imex_parallel_mode"], "Copy");
    assert!(!saved[0].settings.contains_key("imex_head_filament_map"));
}
