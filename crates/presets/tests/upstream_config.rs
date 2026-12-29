//! File serialization cases from the pinned tests/libslic3r/test_config.cpp.

use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, Value};
use orca_presets::{Kind, PresetCollection, Result};
use std::{fs, path::PathBuf};
use uuid::Uuid;

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("orca-upstream-config-{}", Uuid::new_v4()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn preset_collection(config: DynamicConfig) -> Result<PresetCollection> {
    let mut presets = PresetCollection::default();
    let mut preset = presets.parse_user(
        Kind::Machine,
        br#"{"name":"test_preset","version":"1.0.0.0"}"#,
        &mut SubstitutionContext::new(SubstitutionRule::Disable),
    )?;
    preset.config = config;
    presets.edited = Some(preset);
    Ok(presets)
}

// test_config.cpp:746
#[test]
fn preset_file_matches_the_in_memory_document() -> Result<()> {
    let mut config = DynamicConfig::default();
    config.insert("layer_height", Value::Float(0.2));
    config.insert("wall_loops", Value::Int(3));
    config.insert("filament_type", Value::Strings(vec!["PLA".into(), "PETG".into()]));
    config.insert("machine_start_gcode", Value::String("G28\nG1 Z5".into()));

    let scratch = Scratch::new()?;
    let mut presets = preset_collection(config)?;
    presets.save_as(&scratch.0, "test_preset", "1.0.0.0", true)?;
    let contents = fs::read_to_string(scratch.0.join("test_preset.json"))?;
    assert!(contents.starts_with("{\n\t\""));
    assert!(contents.ends_with('\n'));
    let memory = presets.user_json(presets.selected()?, "1.0.0.0")?;
    assert_eq!(contents, memory);
    let json: serde_json::Value = serde_json::from_str(&memory)?;
    assert_eq!(json["machine_start_gcode"], "G28\nG1 Z5");
    Ok(())
}

// test_config.cpp:783
#[test]
fn preset_file_is_preserved_when_serialization_fails() -> Result<()> {
    let mut config = DynamicConfig::default();
    // The C++ test uses invalid UTF-8. A non-finite vector value is a serialization error in Rust.
    config.insert("nozzle_diameter", Value::Floats(vec![f64::INFINITY]));
    let scratch = Scratch::new()?;
    let path = scratch.0.join("test_preset.json");
    fs::write(&path, "previous")?;

    let mut presets = preset_collection(config)?;
    assert!(presets.user_json(presets.selected()?, "1.0.0.0").is_err());
    assert!(presets.save_as(&scratch.0, "test_preset", "1.0.0.0", true).is_err());
    assert_eq!(fs::read_to_string(path)?, "previous");
    Ok(())
}
