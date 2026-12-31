//! `get_formatted_tooltip_text` and `OG_CustomCtrl::OnMotion`: the hint of a setting.
use crate::fields;
use orca_config::{DynamicConfig, OptionType, Value, defs::OptionDef};
use orca_i18n::Language;
use std::{collections::HashMap, sync::LazyLock};

pub struct Details {
    pub icon: &'static str,
    /// The end of the address of its page in the wiki.
    pub wiki: &'static str,
    /// The original names the first element of these lists.
    indexed: bool,
}
pub static DETAILS: LazyLock<HashMap<(&str, &str), Details>> = LazyLock::new(|| {
    let lines = include_str!("dial/settings.tsv").lines();
    lines
        .map(|line| {
            let f: Vec<_> = line.split('\t').collect();
            ((f[0], f[1]), Details { icon: f[2], wiki: f[3], indexed: f.len() > 4 })
        })
        .collect()
});
pub fn wiki(path: &str) -> String {
    format!("https://www.orcaslicer.com/wiki/{path}")
}
/// `double_to_string`
fn number(value: f64) -> String {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}
/// The hint without the reason and the address. The default is that of the parent of the process preset.
pub fn text(cat: &Language, tab: &str, def: &OptionDef, process: Option<&DynamicConfig>) -> String {
    let mut out = if def.tooltip.is_empty() { String::new() } else { format!("{}\n\n", cat.tr(def.tooltip)) };
    let index = if DETAILS.get(&(tab, def.key)).is_some_and(|d| d.indexed) { "[0]" } else { "" };
    out += &format!("{}: {}{index}", cat.tr("parameter name"), def.key);
    let Some(option) = process.and_then(|c| c.get(def.key)) else { return out };
    let mut unit = cat.tr(def.sidetext).to_string();
    if def.sidetext == "layers" {
        unit.insert(0, ' ');
    }
    use OptionType as T;
    match def.option_type {
        T::Float
        | T::Int
        | T::Percent
        | T::FloatOrPercent
        | T::Floats
        | T::Ints
        | T::Percents
        | T::FloatsOrPercents => {
            let value = fields::text(option, 0).unwrap_or_default();
            if matches!(def.option_type, T::FloatOrPercent | T::FloatsOrPercents) {
                unit = if value.ends_with('%') { "%".into() } else { unit.replacen(" or %", "", 1) };
            }
            if let Ok(value) = value.trim_end_matches('%').parse() {
                out += &format!("\n\n{}: {}{unit}", cat.tr("Default"), number(value));
            }
            if def.min > -f32::MAX && def.max < f32::MAX {
                let end = |value: f32| number(value.into()) + &unit;
                out += &format!("\n{}: [{}, {}]", cat.tr("Range"), end(def.min), end(def.max));
            }
        }
        T::Bool | T::Bools | T::String | T::Strings => {
            let value = match &option.value {
                Value::Bool(_) | Value::Bools(_) => match fields::text(option, 0).as_deref() {
                    Some("0") => "false".into(),
                    None => String::new(),
                    Some(_) => "true".into(),
                },
                _ => fields::text(option, 0).unwrap_or_default(),
            };
            let value = if value.is_empty() { cat.tr("Empty string").to_string() } else { value + &unit };
            out += &format!("\n\n{}: {value}", cat.tr("Default"));
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_name_the_parameter_its_default_and_its_range() {
        let cat = Language::load(std::path::Path::new(""), "en").unwrap();
        let mut parent = DynamicConfig::full_print_config();
        parent.insert("outer_wall_speed", Value::Floats(vec![120.]));
        let hint = |tab, key| text(&cat, tab, orca_config::defs::PRINT_CONFIG.get(key).unwrap(), Some(&parent));
        let speed = hint("Process", "outer_wall_speed");
        assert!(speed.contains("\n\nparameter name: outer_wall_speed[0]\n\nDefault: 120mm/s"), "{speed}");
        assert!(hint("Process", "wall_loops").ends_with("Default: 2\nRange: [0, 1000]"));
        assert!(hint("Process", "spiral_mode").ends_with("parameter name: spiral_mode\n\nDefault: false"));
        assert!(hint("Process", "seam_position").ends_with("parameter name: seam_position"));
        assert!(hint("Process", "filename_format").contains("Default: "));
    }
}
