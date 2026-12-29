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
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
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
            if settings[key].is_null() {
                settings[key] = serde_json::json!({});
            }
            if !settings[key].is_object() {
                return Err(format!("invalid {key} section").into());
            }
        }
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
        collection::write_atomic(path, self.encode(cfg!(windows))?.as_bytes())
    }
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
            .unwrap_or(presets);
        self.printers.select(name, true)?;
        self.prints.edited = self.prints.find(field(row, "process")).cloned();
        let legacy = row["filaments"].as_array();
        let first = legacy.and_then(|v| v.first()?.as_str()).unwrap_or_else(|| field(row, "filament"));
        self.filaments.edited = self.filaments.find(first).cloned();
        self.filament_names = vec![first.into()];
        for i in 1..1000 {
            let f = legacy.and_then(|v| v.get(i)?.as_str()).unwrap_or_else(|| field(row, &format!("filament_{i:02}")));
            if f.is_empty() {
                break;
            }
            self.filament_names.push(f.strip_suffix(".ini").unwrap_or(f).to_owned());
        }
        self.extruder_ams_count =
            field(row, "extruder_ams_count").split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect();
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
        for (key, default) in [("filament_map", 1), ("filament_nozzle_map", 0), ("filament_volume_map", 0)] {
            c.insert(key, Value::Ints(vec![default; n]));
        }
        self.select_printer(name)?;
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
