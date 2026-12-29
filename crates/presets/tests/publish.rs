//! Published projects, against answers that the C++ program gave to `oracle/publish/compare.py`.
use serde_json::Value;

#[allow(dead_code)]
#[path = "../examples/publish_replay.rs"]
mod replay;

fn check(fixture: &str) {
    for (i, line) in fixture.lines().enumerate() {
        let [request, expected]: [Value; 2] = serde_json::from_str(line).unwrap();
        let answer = replay::answer(&request).unwrap();
        for (key, value) in expected.as_object().unwrap() {
            assert_eq!(answer[key], *value, "case {i}, {key}");
        }
    }
}
#[test]
fn selection_matches_reference() {
    check(include_str!("../../../oracle/publish/fixtures/export.jsonl"));
}
#[test]
fn import_matches_reference() {
    check(include_str!("../../../oracle/publish/fixtures/import.jsonl"));
}

/// The author's file, saved and opened again, carries the selection and its values only.
#[test]
fn metadata_survives_a_3mf() -> orca_presets::Result<()> {
    use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
    use orca_presets::publish::*;
    use orca_project::{LoadStrategy, Project, SaveStrategy, load_bbs_3mf, store_bbs_3mf};
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Disable);
    let mut full = DynamicConfig::default();
    for (key, value) in [
        ("layer_height", "0.28"),
        ("enable_support", "1"),
        ("post_process", "\"a\nb\""),
        ("filament_colour", "#FF0000;#00FF00"),
        ("filament_self_index", "1,2,2"),
        ("filament_extruder_variant", "Direct Drive Standard;Bowden Standard;Direct Drive Standard"),
        ("nozzle_temperature", "210,220,230"),
        ("printer_extruder_id", "1"),
        ("printer_extruder_variant", "Direct Drive Standard"),
        ("print_extruder_id", "1"),
        ("print_extruder_variant", "Direct Drive Standard"),
    ] {
        full.set_deserialize(key, value, &mut ctx)?;
    }
    let mut project = Project::default();
    project.metadata.insert("Title".into(), "Cube".into());
    let keys = ["layer_height", "post_process"].map(String::from);
    let entry = Material {
        slot: Some(1),
        preset_name: "Generic \"PLA\" <é>".into(),
        keys: vec!["nozzle_temperature".into()],
        ..Default::default()
    };
    write(&mut project.metadata, &full, &keys, vec![entry.clone(), Material::default()])?;
    let file = std::env::temp_dir().join(format!("{}.published.3mf", uuid::Uuid::new_v4()));
    std::fs::write(&file, store_bbs_3mf(&project, SaveStrategy::MINIMAL_PUBLISHED)?)?;
    let loaded = load_bbs_3mf(&file, LoadStrategy::LOAD_CONFIG | LoadStrategy::LOAD_MODEL);
    std::fs::remove_file(file)?;
    let mut loaded = loaded?;
    let (published, values) = read(&loaded.metadata, &mut ctx).ok_or("not published")?;
    assert_eq!(published.keys, keys);
    assert_eq!(published.materials[0].preset_name, entry.preset_name);
    assert_eq!(published.materials[0].slot, Some(1));
    assert!(published.materials[0].keys[0].starts_with("nozzle_temperature#"));
    assert_eq!(published.materials[1].slot, None);
    assert_eq!(published.printer_layout.extruder_ids, [1]);
    assert_eq!(values.float("layer_height"), Some(0.28));
    // The column that the author's printer uses, with the default in the others.
    assert_eq!(values.ints("nozzle_temperature"), Some(&[200, 220, 200][..]));
    // A line break travels escaped, and what was not selected stays with the author.
    assert_eq!(values.strings("post_process"), Some(&["a\nb".to_owned()][..]));
    assert!(!values.has("enable_support"));
    strip(&mut loaded.metadata);
    assert!(read(&loaded.metadata, &mut ctx).is_none() && loaded.metadata["Title"] == "Cube");
    Ok(())
}
