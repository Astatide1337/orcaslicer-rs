//! Discovery callbacks and resource formats from DevManager, DevConfigUtil and HMS.cpp.

use std::{collections::BTreeMap, fs, io, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discovery {
    pub dev_name: String,
    pub dev_id: String,
    pub dev_ip: String,
    pub dev_type: String,
    pub dev_signal: String,
    pub connect_type: String,
    pub bind_state: String,
    #[serde(default)]
    pub sec_link: String,
    #[serde(default)]
    pub ssdp_version: String,
    #[serde(default)]
    pub connection_name: String,
}

impl Discovery {
    /// Parses the agent's SSDP discovery callback payload.
    pub fn parse(message: &str) -> Result<Self, serde_json::Error> {
        let mut event: Self = serde_json::from_str(message)?;
        if event.connect_type == "farm" {
            event.connect_type = "lan".into();
            event.bind_state = "free".into();
        }
        Ok(event)
    }
}

pub struct PrinterConfig(Value);

impl PrinterConfig {
    pub fn read(resources: &Path, model: &str) -> io::Result<Self> {
        if model.is_empty() || !model.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid printer model"));
        }
        let path = resources.join("printers").join(format!("{model}.json"));
        let bytes = fs::read(path)?;
        Ok(Self(serde_json::from_slice(&bytes)?))
    }

    pub fn base(&self) -> &Value {
        &self.0["00.00.00.00"]
    }

    /// Device firmware definitions are applied in ascending version order.
    pub fn settings_for_firmware(&self, firmware: &str) -> Value {
        let mut settings = Value::Null;
        let firmware = if firmware.is_empty() { "00.00.00.00" } else { firmware };
        for (version, section) in self.0.as_object().into_iter().flatten() {
            if version.as_str() <= firmware {
                crate::decoder::overlay(&mut settings, section);
            }
        }
        settings
    }

    pub fn fan_text(&self, key: &str) -> Option<&str> {
        self.base()["fan"][key].as_str()
    }
}

#[derive(Default)]
pub struct ErrorCatalog {
    device: BTreeMap<String, BTreeMap<String, String>>,
    hms: BTreeMap<String, BTreeMap<String, String>>,
}

impl ErrorCatalog {
    /// Loads the localized error text bundle shipped alongside the reference.
    pub fn load(resources: &Path, locale: &str, model: &str) -> io::Result<Self> {
        let safe = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !safe(locale) || !safe(model) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid HMS locale or model"));
        }
        let path = resources.join("hms").join(format!("hms_{locale}_{model}.json"));
        let mut catalog = Self::default();
        catalog.extend(&fs::read_to_string(path)?)?;
        Ok(catalog)
    }

    pub fn extend(&mut self, source: &str) -> Result<(), serde_json::Error> {
        let doc: Value = serde_json::from_str(source)?;
        let data = doc.get("data").unwrap_or(&doc);
        for (field, catalog) in [("device_error", &mut self.device), ("device_hms", &mut self.hms)] {
            for (locale, entries) in data[field].as_object().into_iter().flatten() {
                if let Some(entries) = entries.as_array() {
                    let localized = catalog.entry(locale.clone()).or_default();
                    for entry in entries {
                        if let (Some(code), Some(text)) = (entry["ecode"].as_str(), entry["intro"].as_str()) {
                            localized.entry(code.to_ascii_uppercase()).or_insert_with(|| text.into());
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn print_error(&self, locale: &str, error: i32) -> Option<&str> {
        let code = format!("{:08X}", error as u32);
        match self.device.get(locale) {
            Some(localized) => localized.get(&code),
            None => self.device.values().find_map(|localized| localized.get(&code)),
        }
        .map(String::as_str)
    }

    pub fn hms(&self, locale: &str, code: &str) -> Option<&str> {
        if code.is_empty() {
            return None;
        }
        match self.hms.get(locale) {
            Some(localized) => localized.get(code),
            None if locale.is_empty() => self.hms.values().find_map(|localized| localized.get(code)),
            None => None,
        }
        .map(String::as_str)
    }
}
