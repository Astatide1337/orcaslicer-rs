//! Command-line options (`DynamicConfig::read_cli`, `ConfigDef::print_cli_help`).

use crate::cxx::{getline_split, trim};
use crate::defs::{ConfigDef, OptionDef};
use crate::dynamic::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use crate::error::ConfigError;
use crate::option::{OptionType, Value};
use crate::text::words;
use std::collections::{BTreeMap, BTreeSet};

/// What the command line held besides option values.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CliArguments {
    /// Arguments that are not options, usually file names.
    pub extra: Vec<String>,
    /// Options in the order of their first use.
    pub keys: Vec<&'static str>,
}

fn normalize_bools(value: &str) -> String {
    let mut out = String::new();
    for item in getline_split(value, ',') {
        let item = trim(item);
        let is = |names: &[&str]| names.iter().any(|n| item.eq_ignore_ascii_case(n));
        if !out.is_empty() {
            out.push(',');
        }
        out += match item {
            _ if is(&["1", "true", "yes", "on", "enabled"]) => "1",
            _ if is(&["0", "false", "no", "off", "disabled"]) => "0",
            _ => item,
        };
    }
    out
}

impl DynamicConfig {
    /// Reads the arguments after the program name. The error is the message
    /// for the user.
    pub fn read_cli(&mut self, args: &[String]) -> Result<CliArguments, String> {
        let mut names: BTreeMap<String, &'static OptionDef> = BTreeMap::new();
        for def in self.def().iter() {
            names.extend(def.cli_args().into_iter().map(|name| (name, def)));
        }
        let mut found = CliArguments::default();
        let mut parse_options = true;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if !parse_options || !arg.starts_with('-') {
                found.extra.push(arg.clone());
                continue;
            }
            // Finder may pass a process serial number.
            if cfg!(target_os = "macos") && arg.starts_with("-psn_") {
                continue;
            }
            if arg == "--" {
                parse_options = false;
                continue;
            }
            let token = arg.strip_prefix("--").unwrap_or(&arg[1..]);
            let (token, value) = token.split_once('=').unwrap_or((token, ""));
            let def = *names.get(token).ok_or_else(|| format!("Invalid option --{token}"))?;
            let is_bool = matches!(def.option_type, OptionType::Bool | OptionType::Bools);
            let value = if value.is_empty() && !is_bool {
                args.next().ok_or_else(|| format!("Need values for option --{token}"))?.as_str()
            } else {
                value
            };
            let existing = self.has(def.key);
            if !existing {
                found.keys.push(def.key);
            }
            if !self.set_from_cli(def, value, existing).unwrap_or(false) {
                return Err(format!("Invalid value for option --{token}"));
            }
        }
        Ok(found)
    }

    fn set_from_cli(&mut self, def: &'static OptionDef, value: &str, existing: bool) -> Result<bool, ConfigError> {
        let option = self.get_or_create(def.key).expect("the key comes from a definition");
        let is_vector = option.is_vector();
        if is_vector && !existing {
            option.clear();
        }
        match &mut option.value {
            Value::Bools(v) if value.is_empty() => v.push(1),
            Value::Bools(_) => return option.deserialize(&normalize_bools(value), true),
            Value::Bool(v) if value.is_empty() => *v = true,
            Value::Bool(_) => return option.deserialize(&normalize_bools(value), false),
            Value::String(v) => *v = value.to_string(),
            // Repeated lists are chained.
            _ if is_vector => return option.deserialize(value, true),
            _ => {
                let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
                return self.try_set_deserialize(def.key, value, &mut context);
            }
        }
        Ok(true)
    }
}

fn wrap(text: &str, width: usize) -> String {
    let mut out = String::new();
    // Bytes, as upstream counts; a word may be longer than the line.
    let mut left = width as u64;
    for (i, word) in words(text).enumerate() {
        let len = word.len() as u64;
        if i == 0 {
            left = left.wrapping_sub(len);
        } else if left < len + 1 {
            out.push('\n');
            left = (width as u64).wrapping_sub(len);
        } else {
            out.push(' ');
            left -= len + 1;
        }
        out += word;
    }
    out
}

impl ConfigDef {
    /// `print_cli_help`
    pub fn cli_help(&self, show_defaults: bool, filter: impl Fn(&OptionDef) -> bool) -> Result<String, ConfigError> {
        let categories: BTreeSet<&str> = self.iter().filter(|d| filter(d)).map(|d| d.category).collect();
        let mut out = String::new();
        for category in &categories {
            if !category.is_empty() {
                out += &format!("{category}:\n");
            } else if categories.len() > 1 {
                out += "Misc options:\n";
            }
            for def in self.iter().filter(|d| d.category == *category && filter(d)) {
                let args: Vec<String> = def
                    .cli_args()
                    .iter()
                    .map(|a| {
                        let dashes = if a.len() == 1 { "-" } else { "--" };
                        let space = if def.cli_params.is_empty() { "" } else { " " };
                        format!("{dashes}{a}{space}{}", def.cli_params)
                    })
                    .collect();
                if args.is_empty() {
                    continue;
                }
                let args = args.join(", ");
                out += &format!(" {args}{}", " ".repeat(20usize.saturating_sub(args.len())));
                let mut description = def.tooltip.to_string();
                if (show_defaults || def.key == "config_compatibility") && def.default.is_some() {
                    // The reference's defaults of enumeration lists do not know their names here.
                    let default = match def.option_type {
                        OptionType::Enums => String::new(),
                        _ => def.default_option().serialize()?,
                    };
                    let shown = match def.option_type {
                        OptionType::Bool => false,
                        OptionType::String => !default.is_empty(),
                        _ => true,
                    };
                    if shown {
                        let unit = match (def.sidetext, def.enum_values) {
                            ("", []) => String::new(),
                            ("", values) => values.join(", ") + "; ",
                            (unit, _) => format!("{unit}, "),
                        };
                        description += &format!(" ({unit}default: {default})");
                    }
                }
                let long = args.len() > 19;
                for (i, line) in wrap(&description, 80).split('\n').enumerate() {
                    if i == 0 && long {
                        out.push('\n');
                    }
                    if i > 0 || long {
                        out += &" ".repeat(21);
                    }
                    out += line;
                    out.push('\n');
                }
            }
        }
        Ok(out)
    }
}
