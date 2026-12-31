//! Editor settings (AppConfig.cpp). The caller supplies the data directory.
use super::*;
use orca_config::enums::{BedType, ConfigEnum};
use serde::Serialize;

#[derive(Debug)]
pub struct AppConfig {
    pub settings: Json,
    pub checksum_valid: bool,
}
impl Default for AppConfig {
    fn default() -> Self {
        // Dumped by AppConfig::save in the reference editor, omitting the per-install UUID.
        let mut settings: Json = serde_json::from_str(include_str!("defaults.json")).expect("editor defaults");
        if !cfg!(target_os = "linux") {
            settings["app"]["use_encrypted_token_file"] = Json::Bool(false);
        }
        if cfg!(windows) {
            for key in ["associate_3mf", "associate_drc", "associate_stl", "associate_step"] {
                settings["app"][key] = Json::Bool(false);
            }
            settings["app"]["use_legacy_3DConnexion"] = Json::Bool(true);
            settings["app"]["dark_color_mode"] = "0".into();
            settings["app"]["sys_menu_enabled"] = "1".into();
        }
        if cfg!(target_os = "macos") {
            settings["app"]["use_retina_opengl"] = Json::Bool(true);
        }
        settings["app"]["slicer_uuid"] = Json::String(Uuid::new_v4().to_string());
        Self { settings, checksum_valid: false }
    }
}
fn checksum(body: &str) -> String {
    format!("# MD5 checksum {:X}\n", md5::compute(body))
}
fn enabled(v: &Json) -> bool {
    v == true || v == "1" || v == "true"
}
fn empty(v: &Json) -> bool {
    v.is_null() || v == ""
}
impl AppConfig {
    pub fn load(path: &Path) -> Result<Self> {
        Self::load_with_backup(path, cfg!(windows))
    }
    fn load_with_backup(path: &Path, windows: bool) -> Result<Self> {
        let _lock = windows.then(|| Self::lock(path)).transpose()?;
        Self::read_config(path, windows, None)
    }
    fn read_config(path: &Path, windows: bool, previous: Option<Self>) -> Result<Self> {
        let bytes = match fs::read(path) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(previous.unwrap_or_default()),
            Err(e) => return Err(e.into()),
        };
        // Do not run startup migrations on every save. In particular, the presets
        // exporter clears legacy filament colors that load() would insert again.
        if let Some(previous) = previous
            && bytes == previous.encode(windows)?.as_bytes()
        {
            return Ok(previous);
        }
        let result = std::str::from_utf8(&bytes).map_err(Into::into).and_then(Self::parse);
        if result.is_err() && windows {
            let backup = path.with_added_extension("bak");
            if let Ok(text) = fs::read_to_string(&backup)
                && let Ok(config) = Self::parse(&text)
                && config.checksum_valid
            {
                collection::write_atomic(path, text.as_bytes())?;
                return Ok(config);
            }
        }
        result
    }
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim_start_matches('\u{feff}');
        let end = text.rfind('}').ok_or("invalid settings JSON")? + 1;
        let body = &text[..end];
        let checksum_valid = text[end..].strip_prefix('\n').is_some_and(|line| line == checksum(body));
        let mut settings: Json = serde_json::from_str(body)?;
        if !settings.is_object() {
            return Err("expected settings object".into());
        }
        for key in ["app", "presets", "print"] {
            if settings[key].is_null() || (key != "presets" && !settings[key].is_object()) {
                settings[key] = serde_json::json!({});
            }
            if !settings[key].is_object() {
                return Err(format!("invalid {key} section").into());
            }
        }
        validate_sections(&mut settings)?;
        normalize_sections(&mut settings)?;
        if let Some(extras) = settings.get_mut("extras").and_then(Json::as_object_mut) {
            let printer = extras.remove("physical_printer");
            if extras.is_empty() {
                settings.as_object_mut().unwrap().remove("extras");
            }
            if let Some(p) = printer {
                settings["presets"]["physical_printer"] = p
            }
        }
        if let Some(items) = settings["models"].as_array() {
            let mut models = BTreeMap::<_, BTreeSet<_>>::new();
            for item in items {
                let key = (field(item, "vendor").to_owned(), field(item, "model").to_owned());
                let mut variants = vec![];
                if unescape_strings(field(item, "nozzle_diameter"), &mut variants) {
                    models.entry(key).or_default().extend(variants);
                }
            }
            let models: Vec<_> = models
                .into_iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|((vendor, model), v)| {
                    let variants: Vec<_> = v.into_iter().collect();
                    let nozzles = orca_config::escape::escape_strings(&variants);
                    serde_json::json!({"vendor":vendor,"model":model,"nozzle_diameter":nozzles})
                })
                .collect();
            if models.is_empty() {
                settings.as_object_mut().unwrap().remove("models");
            } else {
                settings["models"] = Json::Array(models);
            }
        }
        if let Some(items) = settings["filaments"].as_array() {
            let names: BTreeSet<_> = items.iter().filter_map(Json::as_str).collect();
            if names.is_empty() {
                settings.as_object_mut().unwrap().remove("filaments");
            } else {
                settings["filaments"] = serde_json::json!(names);
            }
        }
        if settings["presets"]["filaments"].as_array().is_some_and(Vec::is_empty) {
            settings["presets"]["filaments"] = Json::Null;
        }
        if let Some(items) = settings["orca_presets"].as_array() {
            let mut machines = BTreeMap::new();
            for item in items {
                let key = item["machine"].as_str().ok_or("missing machine name")?;
                let mut item = item.clone();
                for value in item.as_object_mut().unwrap().values_mut() {
                    if !value.is_string() {
                        *value = Json::String(value.to_string());
                    }
                }
                machines.insert(key, item);
            }
            let machines: Vec<_> = machines.into_values().collect();
            if machines.is_empty() {
                settings.as_object_mut().unwrap().remove("orca_presets");
            } else {
                settings["orca_presets"] = Json::Array(machines);
            }
        }
        let app = &mut settings["app"];
        if field(app, "version") < "01.06.00.00" {
            app["backup_switch"] = Json::Bool(true);
        }
        for (old, new) in [("linear_defletion", "linear_deflection"), ("angle_defletion", "angle_deflection")] {
            if app[new] == "" && !empty(&app[old]) {
                app[new] = app[old].clone();
            }
        }
        if enabled(&app["legacy_networking"]) && empty(&app["network_plugin_version"]) {
            app["network_plugin_version"] =
                Json::String(if cfg!(windows) { "01.10.01.09" } else { "01.10.01.01" }.into());
        }
        if empty(&app["cloud_providers"]) {
            app["cloud_providers"] =
                Json::String(if enabled(&app["installed_networking"]) { "orca;bbl" } else { "orca" }.into());
        }
        for key in [
            "use_legacy_opengl",
            "legacy_networking",
            "main_frame_maximized",
            "main_frame_pos",
            "main_frame_size",
            "object_settings_maximized",
            "object_settings_pos",
            "object_settings_size",
            "severity_level",
        ] {
            app.as_object_mut().unwrap().remove(key);
        }
        let defaults = Self::default().settings;
        for section in ["app", "print", "presets"] {
            for (k, v) in defaults[section].as_object().unwrap() {
                if empty(&settings[section][k]) {
                    settings[section][k] = v.clone()
                }
            }
        }
        for section in ["app", "print"] {
            for value in settings[section].as_object_mut().unwrap().values_mut() {
                if let Some("true" | "false") = value.as_str() {
                    *value = Json::Bool(value == "true");
                }
            }
        }
        settings["header"] = defaults["header"].clone();
        Ok(Self { settings, checksum_valid })
    }
    pub fn encode(&self, with_checksum: bool) -> Result<String> {
        let mut bytes = vec![];
        self.settings.serialize(&mut serde_json::Serializer::with_formatter(
            &mut bytes,
            serde_json::ser::PrettyFormatter::with_indent(b"\t"),
        ))?;
        let body = String::from_utf8(bytes)?;
        let suffix = if with_checksum { checksum(&body) } else { String::new() };
        Ok(format!("{body}\n{suffix}"))
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        Self::write_locked(path, self.encode(cfg!(windows))?.as_bytes(), cfg!(windows))
    }
    /// Serialize the entire read-modify-replace operation across editor processes.
    pub fn update(path: &Path, baseline: &Json, edit: impl FnOnce(&mut Self) -> Result<()>) -> Result<Self> {
        let _lock = Self::lock(path)?;
        let previous = Self { settings: baseline.clone(), checksum_valid: cfg!(windows) };
        let mut current = Self::read_config(path, cfg!(windows), Some(previous))?;
        edit(&mut current)?;
        Self::write_files(path, current.encode(cfg!(windows))?.as_bytes(), cfg!(windows))?;
        Ok(current)
    }
    fn write_locked(path: &Path, bytes: &[u8], backup: bool) -> Result<()> {
        let _lock = Self::lock(path)?;
        Self::write_files(path, bytes, backup)
    }
    fn lock(path: &Path) -> Result<fs::File> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_added_extension("lock"))?;
        lock.lock()?;
        Ok(lock)
    }
    fn write_files(path: &Path, bytes: &[u8], backup: bool) -> Result<()> {
        collection::write_atomic(path, bytes)?;
        if backup {
            collection::write_atomic(&path.with_added_extension("bak"), bytes)?
        }
        Ok(())
    }
}

#[test]
fn windows_backup_recovery() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("orca-settings-{}", Uuid::new_v4()));
    let path = dir.join("OrcaSlicer.conf");
    let text = AppConfig::default().encode(true)?;
    AppConfig::write_locked(&path, text.as_bytes(), true)?;
    fs::write(&path, "{")?;
    assert!(AppConfig::load_with_backup(&path, true)?.checksum_valid);
    assert_eq!(fs::read_to_string(&path)?, text);
    fs::write(&path, "{")?;
    fs::write(path.with_added_extension("bak"), text.replace("OrcaSlicer", "changed"))?;
    assert!(AppConfig::load_with_backup(&path, true).is_err());
    for ending in ["", "\n"] {
        fs::write(&path, "{not json")?;
        fs::write(path.with_added_extension("bak"), format!(r#"{{"app":{{"k":"v"}}}}{ending}"#))?;
        assert!(AppConfig::load_with_backup(&path, true).is_err());
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}
// Typed sections in AppConfig::load use get<T>(). A type error is a load failure,
// not permission to overwrite the file with partially restored defaults.
fn validate_sections(settings: &mut Json) -> Result<()> {
    use serde_json::json;
    let sections = settings.as_object_mut().ok_or("expected settings object")?;
    for name in ["models", "orca_presets", "filaments", "calis"] {
        let Some(section) = sections.get_mut(name) else { continue };
        if section.is_null() {
            sections.remove(name);
            continue;
        }
        if let Some(map) = section.as_object() {
            *section = Json::Array(map.values().cloned().collect());
        }
        if !section.is_array() {
            *section = Json::Array(vec![section.take()]);
        }
    }
    if settings["local_machines"].is_null() {
        settings.as_object_mut().unwrap().remove("local_machines");
    }
    let string = |v: &Json| if v.is_string() { Ok(()) } else { Err("expected string in AppConfig") };
    for m in settings["models"].as_array().into_iter().flatten() {
        for key in ["model", "vendor", "nozzle_diameter"] {
            string(&m[key])?;
        }
    }
    for f in settings["filaments"].as_array().into_iter().flatten() {
        string(f)?;
    }
    if let Some(machines) = settings.get("local_machines") {
        for m in machines.as_object().ok_or("invalid local machines")?.values() {
            for key in
                ["dev_name", "dev_ip", "model_code", "printer_type", "printer_agent_id", "access_code", "ca_file"]
            {
                if let Some(v) = m.get(key) {
                    string(v)?;
                }
            }
        }
    }
    for c in settings["calis"].as_array().into_iter().flatten() {
        if let Some(v) = c.get("dev_id") {
            string(v)?;
        }
        for key in ["cali_finished", "flow_ratio", "cache_flow_rate_calibration_type"] {
            if c.get(key).is_some_and(|v| !v.is_number()) {
                return Err(format!("invalid calibration {key}").into());
            }
        }
        if let Some(items) = c.get("presets").filter(|v| !v.is_null()) {
            for item in items.as_array().ok_or("invalid calibration presets")? {
                for key in ["filament_id", "setting_id", "name"] {
                    string(&item[key])?;
                }
                if let Some(v) = item.get("nozzle_sn") {
                    string(v)?;
                }
                if !item["tray_id"].is_number() {
                    return Err("invalid tray_id".into());
                }
                for key in ["extruder_id", "nozzle_volume_type", "bed_type", "nozzle_pos_id"] {
                    if item.get(key).is_some_and(|v| !v.is_number()) {
                        return Err(format!("invalid preset {key}").into());
                    }
                }
            }
        }
    }
    let presets = settings["presets"].as_object_mut().ok_or("invalid presets")?;
    let mut indexed = BTreeMap::new();
    for (key, v) in presets.iter() {
        if key == "filaments" {
            let values = match v {
                Json::Null => vec![],
                Json::Array(a) => a.iter().collect(),
                Json::Object(o) => o.values().collect(),
                _ => vec![v],
            };
            for (i, f) in values.into_iter().enumerate() {
                string(f)?;
                indexed.insert(if i == 0 { "filament".to_owned() } else { format!("filament_{i:02}") }, f.clone());
            }
        } else {
            string(v)?;
            if key.starts_with("filament")
                && !matches!(key.as_str(), "filament_colors" | "filament_multi_colors" | "filament_color_types")
            {
                indexed.insert(key.to_owned(), v.clone());
            }
        }
    }
    presets.retain(|key, _| !indexed.contains_key(key));
    if !indexed.is_empty() {
        presets.insert("filaments".into(), json!(indexed.into_values().collect::<Vec<_>>()));
    }
    let mut arrays = BTreeMap::new();
    for (name, section) in settings.as_object_mut().unwrap() {
        if matches!(name.as_str(), "models" | "orca_presets" | "filaments" | "calis" | "local_machines" | "presets") {
            continue;
        }
        if let Some(map) = section.as_object_mut() {
            for key in ["filament_presets", "filament_colors", "filament_multi_colors", "filament_color_types"] {
                if map.get(key).is_some_and(|v| !v.is_boolean()) {
                    let v = map.remove(key).unwrap();
                    for item in v.as_array().ok_or("invalid filament list")? {
                        string(item)?;
                    }
                    arrays.insert(key, v);
                }
            }
        }
    }
    for (key, value) in arrays {
        settings["app"][key] = value;
    }
    Ok(())
}

// AppConfig.cpp AppConfig::load/save. Calibration caches are floats promoted
// back to doubles by nlohmann::json. Preserve that rounding on both reads.
fn normalize_sections(settings: &mut Json) -> Result<()> {
    use serde_json::json;
    let sections = settings.as_object_mut().ok_or("invalid configuration")?;
    sections.retain(|name, section| {
        if matches!(name.as_str(), "models" | "orca_presets" | "filaments" | "presets" | "calis" | "local_machines") {
            return true;
        }
        let Some(fields) = section.as_object_mut() else { return false };
        fields.retain(|key, value| {
            if name == "app"
                && !value.is_boolean()
                && matches!(
                    key.as_str(),
                    "filament_presets" | "filament_colors" | "filament_multi_colors" | "filament_color_types"
                )
            {
                return value.as_array().is_some_and(|v| !v.is_empty());
            }
            if let Some("true" | "false") = value.as_str() {
                *value = Json::Bool(value == "true")
            }
            value.is_boolean() || value.is_string()
        });
        !name.is_empty() && (!fields.is_empty() || matches!(name.as_str(), "app" | "print"))
    });
    if let Some(machines) = sections.get_mut("local_machines").and_then(Json::as_object_mut) {
        for (id, m) in machines {
            let ip = field(m, "dev_ip");
            let mut agent = field(m, "printer_agent_id");
            if agent.is_empty() && id != ip && !id.contains(['.', ':']) {
                agent = "bbl"
            }
            let mut machine = json!({"dev_name":field(m,"dev_name"),"dev_ip":ip,"printer_type":field(m,"printer_type"),"printer_agent_id":agent,"access_code":field(m,"access_code")});
            for key in ["model_code", "ca_file"] {
                if !field(m, key).is_empty() {
                    machine[key] = m[key].clone()
                }
            }
            *m = machine;
        }
    }
    if let Some(calis) = sections.get_mut("calis").and_then(Json::as_array_mut) {
        for item in calis {
            let mut record = json!({"dev_id":field(item,"dev_id"),"flow_ratio":item["flow_ratio"].as_f64().unwrap_or_default() as f32 as f64,
                "cali_finished":i32::from(item["cali_finished"].as_i64()!=Some(0)),
                "cache_flow_rate_calibration_type":item["cache_flow_rate_calibration_type"].as_i64().unwrap_or_default()});
            if let Some(presets) = item["presets"].as_array().filter(|v| !v.is_empty()) {
                let mut saved = vec![];
                for p in presets {
                    let mut preset = json!({"nozzle_sn":field(p,"nozzle_sn"),"filament_id":field(p,"filament_id"),"setting_id":field(p,"setting_id"),"name":field(p,"name"),"nozzle_diameter":p["nozzle_diameter"].as_f64().ok_or("missing nozzle diameter")? as f32 as f64});
                    for key in ["tray_id", "extruder_id", "nozzle_volume_type", "bed_type", "nozzle_pos_id"] {
                        preset[key] = json!(p[key].as_i64().unwrap_or(if key == "nozzle_pos_id" { -1 } else { 0 }));
                    }
                    saved.push(preset);
                }
                record["presets"] = Json::Array(saved);
            }
            *item = record;
        }
    }
    sections.retain(|name, section| {
        !matches!(name.as_str(), "local_machines" | "calis")
            || section.as_array().is_some_and(|v| !v.is_empty())
            || section.as_object().is_some_and(|v| !v.is_empty())
    });
    Ok(())
}

#[test]
fn settings_migration_and_checksum() -> Result<()> {
    let config = AppConfig::parse(
        r#"{"app":{"legacy_networking":true,"angle_defletion":"1.2","main_frame_pos":"0"},"extras":{"physical_printer":"Test"}}"#,
    )?;
    assert_eq!(config.settings["app"]["angle_deflection"], "0.5");
    assert!(config.settings["app"]["main_frame_pos"].is_null());
    assert_eq!(config.settings["presets"]["physical_printer"], "Test");
    let text = config.encode(true)?;
    assert!(AppConfig::parse(&text)?.checksum_valid);
    assert!(!AppConfig::parse(&text.replace("Test", "Edit"))?.checksum_valid);
    assert_eq!(checksum("{}"), "# MD5 checksum 99914B932BD37A50B983C5E7C90AE93B\n");
    Ok(())
}

const COLORS: [(&str, &str); 3] = [
    ("filament_colors", "filament_colour"),
    ("filament_multi_colors", "filament_multi_colour"),
    ("filament_color_types", "filament_colour_type"),
];
const MIX_FLAGS: [&str; 3] = ["filament_is_mixed", "filament_mixed_gradient", "filament_mixed_gradient_per_part"];
const MIX_TEXT: [&str; 3] =
    ["filament_mixed_components", "filament_mixed_sublayer_ratios", "filament_mixed_gradient_range"];
const CURVE: &str = "filament_mixed_gradient_curve";
const FLUSH: [&str; 3] = ["flush_multiplier", "flush_volumes_matrix", "flush_volumes_vector"];

impl PresetBundle {
    /// `Preset::get_default_bed_type`
    pub fn default_bed_type(&self, config: &DynamicConfig) -> BedType {
        let name = config.string("default_bed_type").unwrap_or_default();
        if name.is_empty() {
            let model = config.string("printer_model").unwrap_or_default();
            let mut models = self.vendors.values().flat_map(|v| v.models.values());
            let id = models.find(|m| m.name == model).map_or("", |m| &m.model_id);
            return if matches!(id, "BL-P001" | "BL-P002" | "C13") { BedType::Pc } else { BedType::Pei };
        }
        let number = || {
            let digits: String = name.trim_start().chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        };
        let known = BedType::MAP.value(name).filter(|v| *v > 0).or_else(number);
        known.filter(|v| *v > 0).and_then(BedType::from_i32).unwrap_or(BedType::Pei)
    }

    /// PresetBundle::load_selections starts from the selected machine after the wizard.
    pub fn restore_bed(&mut self, app: &AppConfig) -> Result<()> {
        let printer = self.printers.selected()?;
        let saved = app.settings["orca_presets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| field(item, "machine") == printer.name)
            .and_then(|row| field(row, "curr_bed_type").parse::<i32>().ok())
            .filter(|v| *v > 0)
            .and_then(BedType::from_i32);
        let bed = saved.unwrap_or_else(|| self.default_bed_type(&printer.config));
        self.project_config.set("curr_bed_type", Value::Enum(bed.to_i32()))?;
        Ok(())
    }

    /// PresetBundle::export_selections keeps separate snapshots for each printer.
    pub fn export_selections(&self, app: &mut AppConfig) -> Result<()> {
        use serde_json::json;
        let name = &self.printers.selected()?.name;
        let mut machines: BTreeMap<String, Json> = app.settings["orca_presets"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| (field(item, "machine").to_owned(), item.clone()))
            .collect();
        machines.remove(name);
        if name != "Default Printer" {
            let mut row = json!({"machine":name,"process":self.prints.selected()?.name,
                "filament":self.filament_names.first().ok_or("missing filament")?,
                "curr_bed_type":field(&app.settings["app"],"curr_bed_type"),
                "extruder_ams_count":self.extruder_ams_count.join(",")});
            for (i, f) in self.filament_names.iter().enumerate().skip(1) {
                row[format!("filament_{i:02}")] = json!(f);
            }
            let c = &self.project_config;
            for (field, key) in COLORS {
                row[field] = json!(c.strings(key).unwrap_or_default().join(","));
            }
            for key in FLUSH {
                row[key] = json!(
                    c.floats(key).unwrap_or_default().iter().map(|v| format!("{v:.6}")).collect::<Vec<_>>().join("|")
                );
            }
            for key in MIX_FLAGS {
                if let Some(Value::Bools(values)) = c.get(key).map(|o| &o.value) {
                    row[key] =
                        json!(values.iter().map(|&v| if v == 0 { "0" } else { "1" }).collect::<Vec<_>>().join(","));
                }
            }
            for key in MIX_TEXT {
                if let Some(values) = c.strings(key) {
                    row[key] = json!(values.join("|"));
                }
            }
            if let Some(values) = c.strings(CURVE) {
                row[CURVE] = json!(orca_config::escape::escape_strings(values));
            }
            machines.insert(name.clone(), row);
        }
        app.settings["presets"] = json!({"machine":name,"filaments":null});
        if machines.is_empty() {
            app.settings.as_object_mut().ok_or("invalid settings")?.remove("orca_presets");
        } else {
            app.settings["orca_presets"] = Json::Array(machines.into_values().collect());
        }
        Ok(())
    }

    /// Restore the selected base printer's saved nozzle volumes, filling missing entries from the preset.
    pub fn restore_nozzle_volumes(&mut self, app: &AppConfig) -> Result<()> {
        let printer = self.printers.selected()?;
        let mut option =
            printer.config.get("default_nozzle_volume_type").cloned().unwrap_or_else(|| Value::Enums(vec![0]).into());
        let defaults = printer.config.enums("default_nozzle_volume_type").unwrap_or(&[0]);
        let base = self.printers.base_of(printer).unwrap_or(printer);
        let saved = field(&app.settings["nozzle_volume_types"], &base.name);
        if !saved.is_empty() {
            let mut restored = option.clone();
            if restored.deserialize(saved, false).unwrap_or(false) {
                option = restored;
            }
        }
        if let Value::Enums(values) = &mut option.value {
            values.extend(defaults.iter().skip(values.len()));
        }
        self.project_config.insert("nozzle_volume_type", option);
        Ok(())
    }

    /// `load_installed_filaments`: the usual filaments of the printers that have none yet.
    pub fn default_filaments(&self, visible: impl Fn(&Preset) -> bool, have: &BTreeSet<String>) -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        let installed: Vec<_> = have.iter().filter_map(|name| self.filaments.find(name)).collect();
        for p in self.printers.presets.values().filter(|p| visible(p)) {
            let Some(vendor) = p.vendor.as_ref().and_then(|id| self.vendors.get(id)) else { continue };
            let Some(model) = p.config.string("printer_model").and_then(|id| vendor.models.get(id)) else { continue };
            if !installed.iter().any(|f| f.compatible_with(p)) {
                let usual = model.default_materials.iter().filter_map(|name| self.filaments.find(name));
                all.extend(usual.filter(|f| f.vendor.is_some()).map(|f| f.name.clone()));
            }
        }
        all
    }

    /// Restore a saved FFF selection after loading installed and user profiles.
    pub fn load_selections(&mut self, app: &AppConfig) -> Result<()> {
        let presets = &app.settings["presets"];
        let name = field(presets, "machine");
        let name = name.strip_suffix(".ini").unwrap_or(name);
        let row = app.settings["orca_presets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|v| field(v, "machine") == name)
            // `get_printer_setting` knows nothing of a printer without a row.
            .unwrap_or(&Json::Null);
        let models = app.settings["models"].as_array();
        let printer_visible = |p: &Preset| {
            let Some(vendor) = &p.vendor else { return true };
            let model = p.config.string("printer_model").unwrap_or_default();
            let variant = p.config.string("printer_variant").unwrap_or_default();
            models.is_none_or(|rows| {
                rows.iter().any(|row| {
                    field(row, "vendor") == vendor
                        && field(row, "model") == model
                        && list(field(row, "nozzle_diameter")).iter().any(|v| v == variant)
                })
            })
        };
        let machine = self
            .printers
            .find(name)
            .filter(|p| printer_visible(p))
            .or_else(|| self.printers.ordered().find(|p| printer_visible(p)))
            .ok_or_else(|| format!("unknown preset {name}"))?
            .name
            .clone();
        self.printers.select(&machine, true)?;
        // Strict selection does not consult renamed system presets.
        self.prints.edited = self.prints.presets.get(field(row, "process")).cloned();
        let mut installed: BTreeSet<String> = app.settings["filaments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect();
        let defaults = self.default_filaments(printer_visible, &installed);
        installed.extend(defaults);
        let visible = |p: &Preset| {
            p.vendor.is_none()
                || installed.is_empty()
                || std::iter::once(&p.name).chain(&p.renamed_from).any(|name| installed.contains(name))
        };
        let legacy = row["filaments"].as_array();
        let first = legacy.and_then(|v| v.first()?.as_str()).unwrap_or_else(|| field(row, "filament"));
        self.filaments.edited = self.filaments.presets.get(first).filter(|p| visible(p)).cloned();
        self.filament_names = vec![first.into()];
        for i in 1..1000 {
            let f = legacy.and_then(|v| v.get(i)?.as_str()).unwrap_or_else(|| field(row, &format!("filament_{i:02}")));
            if f.is_empty() {
                break;
            }
            self.filament_names.push(f.strip_suffix(".ini").unwrap_or(f).to_owned());
        }
        let ams: Vec<_> = field(row, "extruder_ams_count").split(',').take(2).map(str::to_owned).collect();
        // The sidebar initializes both AMS cards, inserting zeros for the supported sizes.
        use orca_config::variants::{get_extruder_ams_count, save_extruder_ams_count_to_string};
        let mut counts = get_extruder_ams_count(&ams).unwrap_or_default();
        counts.resize_with(2, BTreeMap::new);
        for row in &mut counts {
            for slots in [1, 4] {
                row.entry(slots).or_insert(0);
            }
        }
        self.extruder_ams_count = save_extruder_ams_count_to_string(&counts);
        let n = self.filament_names.len();
        let c = &mut self.project_config;
        for key in FLUSH {
            let s = field(row, key);
            if !s.is_empty() {
                c.insert(key, Value::Floats(s.split('|').map(str::parse).collect::<std::result::Result<_, _>>()?));
            }
        }
        for (label, key) in COLORS {
            let mut values: Vec<String> = field(row, label).split(',').map(str::to_owned).collect();
            if key == "filament_multi_colour" {
                if row[label].is_null() {
                    values = c.strings("filament_colour").unwrap_or_default().to_vec();
                }
            } else {
                if field(row, label).is_empty() {
                    values.clear();
                }
                values.resize(n, if key == "filament_colour" { "#26A69A" } else { "1" }.into());
            }
            c.insert(key, Value::Strings(values));
        }
        for key in MIX_FLAGS {
            let mut values: Vec<_> = field(row, key).split(',').map(|s| u8::from(s == "1")).collect();
            values.resize(n, 0);
            c.insert(key, Value::Bools(values));
        }
        for key in MIX_TEXT.into_iter().chain([CURVE]) {
            let mut values = if key == CURVE {
                list(field(row, key))
            } else {
                field(row, key).split('|').map(str::to_owned).collect()
            };
            values.resize(n, String::new());
            c.insert(key, Value::Strings(values));
        }
        self.update_compatible_selections(visible)?;
        self.restore_nozzle_volumes(app)?;
        let n = self.filament_names.len();
        let c = &mut self.project_config;
        let first_volume = c.enums("nozzle_volume_type").and_then(|v| v.first()).copied().unwrap_or_default();
        for (key, default) in [("filament_map", 1), ("filament_nozzle_map", 0), ("filament_volume_map", first_volume)] {
            c.insert(key, Value::Ints(vec![default; n]));
        }
        self.restore_bed(app)?;
        let physical = field(presets, "physical_printer");
        self.physical_printers.select(physical.strip_suffix(".ini").unwrap_or(physical));
        Ok(())
    }
}

#[test]
fn restore_per_printer_slots() -> Result<()> {
    let mut b = PresetBundle::default();
    let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
    for (kind, name) in [(Kind::Machine, "M"), (Kind::Process, "P"), (Kind::Filament, "F"), (Kind::Filament, "G")] {
        let c = b.collection_mut(kind);
        let data = serde_json::json!({"name":name,"version":"2.5.5"});
        c.presets.insert(name.into(), c.parse_user(kind, &serde_json::to_vec(&data)?, &mut ctx)?);
    }
    let app = AppConfig::parse(
        r##"{"presets":{"machine":"M"},"orca_presets":[{"machine":"M","process":"P","filament":"F","filament_01":"G","filament_colors":"#ff0000,#00ff00","flush_volumes_matrix":"0|101|222|0","filament_is_mixed":"0,1","filament_mixed_components":"|1,2"}]}"##,
    )?;
    b.load_selections(&app)?;
    assert_eq!(b.filament_names, ["F", "G"]);
    assert_eq!(b.project_config.get("curr_bed_type").unwrap().serialize()?, "High Temp Plate");
    let mut overridden = AppConfig::parse(&app.encode(false)?)?;
    overridden.settings["orca_presets"][0]["curr_bed_type"] = "4".into();
    b.load_selections(&overridden)?;
    assert_eq!(b.full_config_secure()?.get("curr_bed_type").unwrap().serialize()?, "Textured PEI Plate");
    assert_eq!(b.project_config.floats("flush_volumes_matrix").unwrap(), [0., 101., 222., 0.]);
    let mut saved = AppConfig::default();
    b.export_selections(&mut saved)?;
    let saved = AppConfig::parse(&saved.encode(false)?)?;
    for key in [
        "machine",
        "process",
        "filament",
        "filament_01",
        "filament_colors",
        "filament_is_mixed",
        "filament_mixed_components",
    ] {
        assert_eq!(saved.settings["orca_presets"][0][key], app.settings["orca_presets"][0][key]);
    }
    Ok(())
}

#[test]
fn startup_reselects_missing_process_and_restores_tool_changer_slots() -> Result<()> {
    let mut b = PresetBundle::default();
    let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
    for (kind, data) in [
        (
            Kind::Machine,
            r#"{"version":"2.5.5","name":"Z-Bolt S600 0.4 nozzle","default_print_profile":"0.20mm Standard @Z-Bolt S600"}"#,
        ),
        (Kind::Process, r#"{"version":"2.5.5","name":"0.12mm Fine @Z-Bolt 0.4 nozzle","layer_height":"0.12"}"#),
        (Kind::Process, r#"{"version":"2.5.5","name":"0.20mm Standard @Z-Bolt 0.4 nozzle","layer_height":"0.20"}"#),
        (
            Kind::Machine,
            r#"{"version":"2.5.5","name":"Xplorer IQEX 0.6 nozzle","nozzle_diameter":["0.6","0.6","0.6","0.6"],"single_extruder_multi_material":"0","default_nozzle_volume_type":["High Flow","High Flow","High Flow","High Flow"],"extruder_variant_list":["Direct Drive High Flow","Direct Drive High Flow","Direct Drive High Flow","Direct Drive High Flow"],"default_print_profile":"0.30mm Standard @Xplorer 0.6"}"#,
        ),
        (Kind::Process, r#"{"version":"2.5.5","name":"0.30mm Standard @Xplorer 0.6","layer_height":"0.30"}"#),
        (Kind::Filament, r#"{"version":"2.5.5","name":"PLA","filament_type":["PLA"]}"#),
    ] {
        let collection = b.collection_mut(kind);
        let p = collection.parse_user(kind, data.as_bytes(), &mut ctx)?;
        collection.presets.insert(p.name.clone(), p);
    }
    b.prints.renamed.insert("0.20mm Standard @Z-Bolt S600".into(), "0.20mm Standard @Z-Bolt 0.4 nozzle".into());
    let mut app = AppConfig::parse(
        r##"{"presets":{"machine":"Z-Bolt S600 0.4 nozzle"},"orca_presets":[
            {"machine":"Z-Bolt S600 0.4 nozzle","process":"0.20mm Standard @Z-Bolt S600","filament":"PLA"},
            {"machine":"Xplorer IQEX 0.6 nozzle","process":"0.30mm Standard @Xplorer 0.6","filament":"PLA","filament_colors":"#26A69A"}
        ]}"##,
    )?;
    b.load_selections(&app)?;
    assert_eq!(b.prints.selected()?.name, "0.12mm Fine @Z-Bolt 0.4 nozzle");

    app.settings["presets"]["machine"] = "Xplorer IQEX 0.6 nozzle".into();
    // Startup opens a fresh bundle with the default flush multiplier.
    b.project_config = PresetBundle::default().project_config;
    b.load_selections(&app)?;
    let c = b.full_config_secure()?;
    assert_eq!(c.ints("printer_extruder_id").unwrap(), [1, 2, 3, 4]);
    assert_eq!(c.enums("nozzle_volume_type").unwrap(), [1; 4]);
    assert_eq!(c.ints("filament_volume_map").unwrap(), [1; 4]);
    assert_eq!(c.strings("filament_colour").unwrap(), ["#26A69A"; 4]);
    assert_eq!(c.strings("filament_multi_colour").unwrap(), ["#26A69A"; 4]);
    assert_eq!(c.strings("extruder_ams_count").unwrap(), ["1#0|4#0"; 2]);
    assert_eq!(c.floats("flush_multiplier").unwrap(), [0.3, 1., 1., 1.]);
    assert_eq!(c.floats("flush_volumes_vector").unwrap(), [140.; 8]);
    let block = [0., 280., 280., 280., 280., 0., 280., 280., 280., 280., 0., 280., 280., 280., 280., 0.];
    assert_eq!(c.floats("flush_volumes_matrix").unwrap(), block.repeat(4));

    app.settings["nozzle_volume_types"] = serde_json::json!({"Xplorer IQEX 0.6 nozzle":"Standard,High Flow"});
    b.load_selections(&app)?;
    assert_eq!(b.project_config.enums("nozzle_volume_type").unwrap(), [0, 1, 1, 1]);
    Ok(())
}

#[test]
fn startup_installs_model_materials_when_the_configured_material_is_incompatible() -> Result<()> {
    let mut b = PresetBundle::default();
    let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
    for (kind, data) in [
        (
            Kind::Machine,
            r#"{"version":"2.5.5","name":"Snapmaker A250 Dual (0.8 nozzle)","printer_model":"Snapmaker A250 Dual","printer_variant":"0.8","nozzle_diameter":["0.8","0.8"],"single_extruder_multi_material":"0","default_filament_profile":["Snapmaker PLA"]}"#,
        ),
        (Kind::Process, r#"{"version":"2.5.5","name":"0.24 Standard @Snapmaker (0.8 nozzle)"}"#),
        (
            Kind::Filament,
            r#"{"version":"2.5.5","name":"Snapmaker PLA","filament_type":["PLA"],"compatible_printers":["Snapmaker A250 (0.8 nozzle)"]}"#,
        ),
        (
            Kind::Filament,
            r#"{"version":"2.5.5","name":"Snapmaker Dual PLA","filament_type":["PLA"],"compatible_printers":["Snapmaker A250 Dual (0.8 nozzle)"]}"#,
        ),
        (Kind::Filament, r#"{"version":"2.5.5","name":"Generic PLA @System","filament_type":["PLA"]}"#),
    ] {
        let c = b.collection_mut(kind);
        let mut p = c.parse_user(kind, data.as_bytes(), &mut ctx)?;
        p.vendor = Some("Snapmaker".into());
        c.presets.insert(p.name.clone(), p);
    }
    let model = "Snapmaker A250 Dual";
    b.vendors.insert(
        "Snapmaker".into(),
        VendorProfile {
            name: "Snapmaker".into(),
            version: "2.5.5".into(),
            config_update_url: String::new(),
            models: BTreeMap::from([(
                model.into(),
                PrinterModel::parse(&serde_json::json!({
                    "name":model,"nozzle_diameter":"0.8","default_materials":"Snapmaker Dual PLA"
                })),
            )]),
            order: vec![model.into()],
        },
    );
    let app = AppConfig::parse(
        r#"{"presets":{"machine":"Snapmaker A250 Dual (0.8 nozzle)"},
            "models":[{"vendor":"Snapmaker","model":"Snapmaker A250 Dual","nozzle_diameter":"0.8"}],
            "filaments":["Snapmaker PLA"],"orca_presets":[
                {"machine":"Snapmaker A250 Dual (0.8 nozzle)","filament":"Snapmaker PLA"}
            ]}"#,
    )?;
    b.load_selections(&app)?;
    assert_eq!(b.filament_names, ["Snapmaker Dual PLA"; 2]);
    Ok(())
}
