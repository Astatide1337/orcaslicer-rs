//! Printer filament blacklist resource rules from DevFilaBlackList.cpp.

use std::{collections::BTreeMap, fs, io, path::Path};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct FilamentCheck {
    pub model_id: String,
    pub fila_id: String,
    pub fila_type: String,
    pub fila_name: String,
    pub fila_vendor: String,
    pub calib_mode: String,
    pub has_filament_switch: bool,
    pub used_for_print_support: Option<bool>,
    pub used_for_print_object: Option<bool>,
    pub ams_id: i32,
    pub slot_id: i32,
    pub extruder_id: Option<i32>,
    pub nozzle_flow: Option<String>,
    pub nozzle_diameter: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FilamentNotice {
    pub action: String,
    pub message: String,
    pub wiki_url: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Rule {
    action: String,
    description: String,
    wiki: String,
    vendor: String,
    #[serde(rename = "type")]
    material: String,
    types: Vec<String>,
    type_suffix: String,
    name: String,
    name_suffix: String,
    slot: String,
    used_for_print_support: Option<bool>,
    used_for_print_object: Option<bool>,
    has_filament_switch: Option<bool>,
    model_id: Vec<String>,
    extruder_id: Vec<i32>,
    nozzle_flows: Vec<String>,
    nozzle_diameters: Vec<f32>,
    calib_mode: String,
    white_names: Vec<String>,
    white_fila_ids: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct FilamentBlacklist {
    blacklist: Vec<Rule>,
}

impl FilamentBlacklist {
    pub fn read(resources: &Path) -> io::Result<Self> {
        Ok(serde_json::from_reader(fs::File::open(resources.join("printers/filaments_blacklist.json"))?)?)
    }

    /// The caller resolves a preset name and printer-side filament ID before
    /// invoking the resource check. The returned keys preserve rule severity.
    pub fn check(&self, filament: &FilamentCheck, demote_prohibitions: bool) -> BTreeMap<String, Vec<FilamentNotice>> {
        let mut result: BTreeMap<String, Vec<FilamentNotice>> = BTreeMap::new();
        if filament.ams_id < 0 || filament.slot_id < 0 {
            return result;
        }
        let name = filament.fila_name.to_ascii_lowercase();
        let material = filament.fila_type.to_ascii_lowercase();
        for rule in &self.blacklist {
            if rule.matches(filament, &name, &material) {
                let notice = FilamentNotice {
                    action: rule.action.clone(),
                    message: rule.message(filament),
                    wiki_url: rule.wiki.clone(),
                };
                result.entry(rule.action.clone()).or_default().push(notice);
            }
        }
        if demote_prohibitions && let Some(items) = result.remove("prohibition") {
            result.entry("warning".into()).or_default().extend(items);
        }
        result
    }
}

impl Rule {
    fn matches(&self, input: &FilamentCheck, name: &str, material: &str) -> bool {
        let vendor = match self.vendor.to_ascii_lowercase().as_str() {
            "" => true,
            "bambu lab" => input.fila_vendor.eq_ignore_ascii_case("bambu lab"),
            "third party" => !input.fila_vendor.eq_ignore_ascii_case("bambu lab"),
            _ => false,
        };
        let slot = if matches!(input.ams_id, 254 | 255) { "ext" } else { "ams" };
        let eq = |wanted: &str, value: &str| wanted.is_empty() || wanted.eq_ignore_ascii_case(value);
        vendor
            && (self.slot.is_empty() || self.slot == slot)
            && eq(&self.calib_mode, &input.calib_mode)
            && eq(&self.name, name)
            && eq(&self.material, material)
            && (self.types.is_empty() || self.types.iter().any(|kind| kind.eq_ignore_ascii_case(material)))
            && name.ends_with(&self.name_suffix.to_ascii_lowercase())
            && material.ends_with(&self.type_suffix.to_ascii_lowercase())
            && (self.model_id.is_empty() || self.model_id.contains(&input.model_id))
            && (self.nozzle_flows.is_empty()
                || self.nozzle_flows.iter().any(|flow| flow == input.nozzle_flow.as_deref().unwrap_or("")))
            && (self.nozzle_diameters.is_empty()
                || input.nozzle_diameter.is_none_or(|value| self.nozzle_diameters.contains(&value)))
            && (self.extruder_id.is_empty() || input.extruder_id.is_none_or(|value| self.extruder_id.contains(&value)))
            && (self.used_for_print_support.is_none() || self.used_for_print_support == input.used_for_print_support)
            && (self.used_for_print_object.is_none() || self.used_for_print_object == input.used_for_print_object)
            && self.has_filament_switch.is_none_or(|value| value == input.has_filament_switch)
            && (name.is_empty() || !self.white_names.iter().any(|item| name.contains(&item.to_ascii_lowercase())))
            && (input.fila_id.is_empty() || !self.white_fila_ids.contains(&input.fila_id))
    }

    fn message(&self, input: &FilamentCheck) -> String {
        let argument = match self.description.as_str() {
            "%s filaments are hard and brittle and could break in AMS, and there is also a risk of nozzle clogging when using 0.4mm high-flow nozzles. Use with caution." => {
                &input.fila_type
            }
            "%s has a risk of nozzle clogging when using 0.4mm high-flow nozzles. Use with caution."
            | "%s has a risk of nozzle clogging when using 0.4, 0.6, 0.8mm high-flow nozzles. Use with caution."
            | "%s may fail to load or unload due to the Filament Track Switch. If you wish to continue." => {
                &input.fila_name
            }
            _ => return self.description.clone(),
        };
        self.description.replacen("%s", argument, 1)
    }
}
