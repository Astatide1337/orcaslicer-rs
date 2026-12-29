//! CustomGCode.hpp and CustomGCode.cpp.
use serde_json::Value as Json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    ColorChange,
    PausePrint,
    ToolChange,
    Template,
    Custom,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub print_z: f64,
    pub kind: Type,
    pub extruder: u32,
    pub color: String,
    pub extra: String,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Undef,
    SingleExtruder,
    MultiAsSingle,
    MultiExtruder,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Info {
    pub mode: Mode,
    pub gcodes: Vec<Item>,
}
impl Info {
    /// `Info::from_json`. Like a stream, it ignores what follows the first value.
    pub fn from_json(text: &[u8]) -> Result<Self, String> {
        let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
        let value: Option<Result<Json, _>> = serde_json::Deserializer::from_slice(text).into_iter().next();
        let value = value.ok_or("unexpected end of input")?.map_err(|e| e.to_string())?;
        let at = |value: &Json, key: &str| {
            let found = value.as_object().and_then(|o| o.get(key)).cloned();
            found.ok_or_else(|| format!("key '{key}' not found"))
        };
        let text = |value: Json| match value {
            Json::String(text) => Ok(text),
            other => Err(format!("type must be string, but is {other}")),
        };
        let mode = match at(&value, "mode").ok().map(text).transpose()?.as_deref() {
            Some("SingleExtruder") => Mode::SingleExtruder,
            Some("MultiAsSingle") => Mode::MultiAsSingle,
            Some("MultiExtruder") => Mode::MultiExtruder,
            _ => Mode::Undef,
        };
        let items: Vec<Json> = match at(&value, "gcodes")? {
            Json::Null => vec![],
            Json::Array(items) => items,
            Json::Object(items) => items.into_iter().map(|(_, item)| item).collect(),
            other => vec![other],
        };
        let item = |value: Json| {
            let kind = match text(at(&value, "type")?)?.as_str() {
                "ColorChange" => Type::ColorChange,
                "PausePrint" => Type::PausePrint,
                "ToolChange" => Type::ToolChange,
                "Template" => Type::Template,
                "Custom" => Type::Custom,
                _ => Type::Unknown,
            };
            let print_z = at(&value, "print_z")?.as_f64().ok_or("type must be number")?;
            let color = text(at(&value, "color")?)?;
            let extruder = match at(&value, "extruder")? {
                Json::Bool(on) => i32::from(on),
                Json::Number(n) => n.as_i64().map(|n| n as i32).or(n.as_f64().map(|n| n as i32)).unwrap_or(0),
                _ => return Err("type must be number".to_string()),
            };
            let extra = at(&value, "extra").ok().map(text).transpose()?.unwrap_or_default();
            Ok(Item { print_z, kind, extruder: extruder as u32, color, extra })
        };
        Ok(Self { mode, gcodes: items.into_iter().map(item).collect::<Result<_, String>>()? })
    }
    pub fn check_mode(&mut self) {
        if self.mode != Mode::Undef {
            return;
        }
        self.mode = Mode::SingleExtruder;
        for item in &self.gcodes {
            match item.kind {
                Type::ToolChange => {
                    self.mode = Mode::MultiAsSingle;
                    return;
                }
                Type::ColorChange if item.extruder > 1 => self.mode = Mode::MultiExtruder,
                _ => {}
            }
        }
    }
    pub fn custom_tool_changes(&self, num_extruders: usize) -> Vec<(f64, u32)> {
        // The source preserves input order even for non-monotone Z.
        self.gcodes
            .iter()
            .filter(|g| g.kind == Type::ToolChange)
            .map(|g| (g.print_z, if g.extruder as usize > num_extruders { 1 } else { g.extruder }))
            .collect()
    }
}
