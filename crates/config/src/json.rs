//! JSON files with settings: profiles, presets and exported settings
//! (`ConfigBase::load_from_json` and `save_to_json`).

use crate::dynamic::{DynamicConfig, SubstitutionContext};
use crate::enums::{ConfigEnum, SupportMaterialStyle};
use crate::error::ConfigError;
use crate::escape::{escape_string, unescape_strings};
use crate::legacy::handle_legacy;
use crate::option::{OptionType, Value};
use serde::Serialize;
use serde_json::Value as Json;
use std::collections::BTreeMap;
use std::fmt;

/// Why a settings file could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Config(ConfigError),
    /// An entry that must be text has another type.
    NotAString(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "ifstreamError: {e}"),
            Self::Json(e) => write!(f, "JsonParseError: {e}"),
            Self::Config(e) => write!(f, "std::exception: {e}"),
            Self::NotAString(k) => write!(f, "std::exception: {k} must be a string"),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<ConfigError> for LoadError {
    fn from(e: ConfigError) -> Self {
        Self::Config(e)
    }
}

/// Entries that describe the file instead of setting an option.
const HEADER_KEYS: &[&str] = &[
    "version",
    "name",
    "url",
    "type",
    "setting_id",
    "filament_id",
    "from",
    "description",
    "instantiation",
    "renamed_from",
];

/// Joins an array into the text form of its option. `None` for arrays that
/// mix types or hold anything but strings and arrays.
fn join_array(items: &[Json], separator: char, quoted: bool) -> Option<String> {
    let mut out = String::new();
    let all_strings = items.iter().all(Json::is_string);
    let all_arrays = items.iter().all(Json::is_array);
    if !all_strings && !all_arrays {
        return None;
    }
    for (i, item) in items.iter().enumerate() {
        match item {
            Json::String(s) => {
                if i > 0 {
                    out.push(separator);
                }
                if quoted {
                    out.push('"');
                    out.push_str(&escape_string(s));
                    out.push('"');
                } else {
                    out.push_str(s);
                }
            }
            Json::Array(inner) => {
                if i > 0 {
                    out.push('#');
                }
                out.push_str(&join_array(inner, separator, quoted)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

impl DynamicConfig {
    /// `load_from_json`: loads a file and returns its header entries.
    ///
    /// With `inherits_as_option` the parent's name is stored as an option;
    /// otherwise `inherits` and `include` are returned with the header.
    pub fn load_json_file(
        &mut self,
        path: &std::path::Path,
        context: &mut SubstitutionContext,
        inherits_as_option: bool,
    ) -> Result<BTreeMap<String, String>, LoadError> {
        let text = std::fs::read(path).map_err(LoadError::Io)?;
        self.load_json(&text, context, inherits_as_option)
    }

    pub fn load_json(
        &mut self,
        text: &[u8],
        context: &mut SubstitutionContext,
        inherits_as_option: bool,
    ) -> Result<BTreeMap<String, String>, LoadError> {
        let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
        let root: serde_json::Map<String, Json> = serde_json::from_slice(text).map_err(LoadError::Json)?;
        let mut header = BTreeMap::new();
        let mut appended: Vec<&str> = vec![];
        let mut keeps_wall_sequence = false;
        let mut is_project = false;
        for (key, value) in &root {
            if key.eq_ignore_ascii_case("is_custom_defined") {
                continue;
            }
            let lower = key.to_ascii_lowercase();
            let is_header = HEADER_KEYS.contains(&lower.as_str()) || (!inherits_as_option && lower == "inherits");
            if is_header {
                let text = value.as_str().ok_or_else(|| LoadError::NotAString(key.clone()))?;
                is_project |= lower == "name" && text == "project_settings";
                header.entry(lower).or_insert_with(|| text.to_string());
                continue;
            }
            if !inherits_as_option && lower == "include" {
                header.entry(lower).or_insert_with(|| value.to_string());
                continue;
            }
            match value {
                Json::String(text) => {
                    self.set_deserialize(key, text, context)?;
                    match (key.as_str(), text.as_str()) {
                        ("support_type", "hybrid(auto)") => appended.extend(["support_type", "support_style"]),
                        ("wall_infill_order", order) => {
                            keeps_wall_sequence |= matches!(
                                order,
                                "outer wall/inner wall/infill"
                                    | "infill/outer wall/inner wall"
                                    | "inner-outer-inner wall/infill"
                            );
                            if matches!(order, "infill/outer wall/inner wall" | "infill/inner wall/outer wall") {
                                appended.push("is_infill_first");
                            }
                        }
                        _ => {}
                    }
                }
                Json::Array(items) => {
                    let Some((new_key, prefix)) = handle_legacy(key, "") else {
                        context.unrecognized_keys.push(key.clone());
                        continue;
                    };
                    let def = self.def().resolve(&new_key);
                    let new_key = def.map_or(new_key.as_str(), |d| d.key);
                    let (separator, quoted) = match def.map(|d| d.option_type) {
                        Some(OptionType::Strings) => (';', true),
                        Some(OptionType::PointsGroups) => ('#', false),
                        _ => (',', false),
                    };
                    // Upstream stops reading at the first malformed array.
                    let Some(text) = join_array(items, separator, quoted) else { break };
                    self.set_deserialize(new_key, &(prefix + &text), context)?;
                }
                _ => {}
            }
        }
        if !appended.is_empty() {
            self.note_converted_settings(&appended, is_project, keeps_wall_sequence)?;
        }
        self.handle_legacy_composite()?;
        Ok(header)
    }

    /// Settings that a conversion changed, which a project also has to list as
    /// different from the system preset.
    fn note_converted_settings(
        &mut self,
        appended: &[&str],
        is_project: bool,
        keeps_wall_sequence: bool,
    ) -> Result<(), ConfigError> {
        if appended.contains(&"support_style") {
            self.set("support_style", Value::Enum(SupportMaterialStyle::TreeHybrid.to_i32()))?;
        }
        if appended.contains(&"is_infill_first") {
            self.set("is_infill_first", Value::Bool(true))?;
        }
        if !is_project {
            return Ok(());
        }
        let filaments = self.strings("filament_settings_id").map_or(0, <[String]>::len);
        let Some(Value::Strings(lists)) =
            self.get_or_create("different_settings_to_system").map(|option| &mut option.value)
        else {
            return Ok(());
        };
        if lists.is_empty() {
            lists.resize(filaments + 2, String::new());
        }
        if !keeps_wall_sequence {
            for list in lists.iter_mut() {
                if let Some(at) = list.find("wall_sequence") {
                    let end = at + "wall_sequence".len();
                    let end = if list[end..].starts_with(';') { end + 1 } else { end };
                    list.replace_range(at..end, "");
                }
            }
        }
        let mut known = vec![];
        unescape_strings(&lists[0], &mut known);
        for key in appended {
            if known.iter().any(|k| k == key) {
                continue;
            }
            if !lists[0].is_empty() {
                lists[0].push(';');
            }
            lists[0].push_str(key);
        }
        Ok(())
    }

    /// `save_to_json`: the document that upstream writes, with a final newline.
    pub fn to_json(&self, name: &str, from: &str, version: &str) -> Result<String, ConfigError> {
        let mut root = serde_json::Map::new();
        for (key, text) in [("version", version), ("name", name), ("from", from)] {
            root.insert(key.into(), Json::String(text.into()));
        }
        for (key, option) in self.iter() {
            let json = match &option.value {
                Value::String(v) if key != "bed_custom_texture" && key != "bed_custom_model" => Json::String(v.clone()),
                _ if option.is_vector() => {
                    Json::Array(option.serialize_items()?.into_iter().map(Json::String).collect())
                }
                _ => Json::String(option.serialize()?),
            };
            root.insert(key.into(), json);
        }
        let mut out = vec![];
        let format = serde_json::ser::PrettyFormatter::with_indent(b"\t");
        Json::Object(root)
            .serialize(&mut serde_json::Serializer::with_formatter(&mut out, format))
            .expect("writing strings to memory cannot fail");
        out.push(b'\n');
        Ok(String::from_utf8(out).expect("serde_json writes UTF-8"))
    }
}
