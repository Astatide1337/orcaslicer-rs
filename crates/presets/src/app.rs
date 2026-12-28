//! Editor settings (AppConfig.cpp). The caller supplies the data directory.
use super::*;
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
