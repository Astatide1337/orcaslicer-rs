//! First launch compatibility. Never modify the legacy files.
use orca_presets::{AppConfig, Result};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub fn flatpak(target: &Path) -> Result<()> {
    if target.try_exists()? {
        return Ok(());
    }
    let legacy = target.to_string_lossy().replacen("com.orcaslicer.OrcaSlicer", "io.github.softfever.OrcaSlicer", 1);
    let source = Path::new(&legacy);
    if source == target || !source.is_dir() {
        return Ok(());
    }
    let parent = target.parent().ok_or("Missing Flatpak data parent")?;
    fs::create_dir_all(parent)?;
    let stage = tempfile::tempdir_in(parent)?;
    copy(source, stage.path())?;
    fs::rename(stage.path(), target)?;
    Ok(())
}

fn copy(source: &Path, target: &Path) -> Result<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let path = target.join(entry.file_name());
        let ty = entry.file_type()?;
        if ty.is_dir() {
            fs::create_dir(&path)?;
            copy(&entry.path(), &path)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), path)?;
        }
    }
    Ok(())
}

/// The old property-tree loader used vendor/model sections and indexed filaments.
/// Import only when the JSON file is absent. The source remains a backup.
pub fn load(path: &Path) -> Result<AppConfig> {
    let ini = path.with_extension("ini");
    if path.try_exists()? || !ini.try_exists()? {
        return AppConfig::load(path);
    }
    let config = parse_ini(&fs::read_to_string(&ini)?)?;
    AppConfig::update(path, &config.settings, |_| Ok(()))
}

fn parse_ini(text: &str) -> Result<AppConfig> {
    let mut section = "app";
    let mut data = json!({});
    let mut models = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim();
            if section.is_empty() || !seen.insert((section, "")) {
                return Err(format!("Invalid INI section at line {}", i + 1).into());
            }
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| format!("Invalid INI line {}", i + 1))?;
        let (key, value) = (key.trim(), value.trim());
        if key.is_empty() || !seen.insert((section, key)) {
            return Err(format!("Invalid INI key at line {}", i + 1).into());
        }
        if let Some(vendor) = section.strip_prefix("vendor:") {
            if let Some(model) = key.strip_prefix("model:") {
                models.push(json!({"vendor":vendor,"model":model,"nozzle_diameter":value}));
            }
        } else if section == "filaments" {
            if matches!(value, "true" | "1") {
                data.as_object_mut()
                    .unwrap()
                    .entry(section)
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .unwrap()
                    .push(json!(key));
            }
        } else {
            data[section][key] = Value::String(value.to_owned());
        }
    }
    if !models.is_empty() {
        data["models"] = Value::Array(models);
    }
    AppConfig::parse(&data.to_string())
}

#[test]
fn flatpak_and_ini_are_one_time_imports() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let old = tmp.path().join("io.github.softfever.OrcaSlicer/config/OrcaSlicer");
    let new = tmp.path().join("com.orcaslicer.OrcaSlicer/config/OrcaSlicer");
    fs::create_dir_all(old.join("user/default"))?;
    fs::write(old.join("user/default/marker"), "profile")?;
    let input = "language = de_DE\n[recent_projects]\n001 = A=B.3mf\n[vendor:BBL]\nmodel:A1=0.4;0.2\n[presets]\nmachine=A1\nfilament=PLA\nfilament_01=PETG";
    fs::write(old.join("OrcaSlicer.ini"), input)?;
    flatpak(&new)?;
    let path = new.join("OrcaSlicer.conf");
    let config = load(&path)?;
    assert_eq!(config.settings["presets"]["filaments"], json!(["PLA", "PETG"]));
    assert_eq!(config.settings["recent_projects"]["001"], "A=B.3mf");
    assert_eq!(config.settings["models"][0]["model"], "A1");
    assert_eq!(fs::read_to_string(old.join("OrcaSlicer.ini"))?, input);
    fs::write(new.join("OrcaSlicer.ini"), "invalid")?;
    fs::write(new.join("user/default/marker"), "updated")?;
    flatpak(&new)?;
    assert_eq!(load(&path)?.settings["app"]["language"], "de_DE");
    assert_eq!(fs::read_to_string(new.join("user/default/marker"))?, "updated");
    assert!(parse_ini("invalid").is_err());
    assert!(parse_ini("key=a\nkey=b").is_err());
    Ok(())
}
