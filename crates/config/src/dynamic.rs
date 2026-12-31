//! A configuration with any subset of the defined options
//! (`DynamicConfig` and `DynamicPrintConfig`).

use crate::cxx::ostream_f64;
use crate::defs::{ConfigDef, OptionDef, PRINT_CONFIG};
use crate::enums::{ConfigEnum, GCodeThumbnailsFormat};
use crate::error::ConfigError;
use crate::legacy::handle_legacy;
use crate::option::{
    BoolSubstitution, ConfigOption, Deserialized, FloatOrPercent, OptionType, Value, get_at, is_approx, looks_like_true,
};
use crate::{cxx, thumbnails, variants};
use std::collections::BTreeMap;
use std::sync::Arc;

/// What to do with a value this version does not know
/// (`ForwardCompatibilitySubstitutionRule`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubstitutionRule {
    /// Report an error.
    Disable,
    /// Use the default and record it.
    Enable,
    /// Use the default silently.
    EnableSilent,
    /// Record substitutions in user profiles only.
    EnableSystemSilent,
    /// Silent in user profiles, an error in system profiles.
    EnableSilentDisableSystem,
}

/// A value that was replaced because this version does not know it.
#[derive(Debug, Clone)]
pub struct Substitution {
    pub def: &'static OptionDef,
    pub old_value: String,
    pub new_value: ConfigOption,
}

/// Collects substitutions and ignored options while loading.
#[derive(Debug, Clone)]
pub struct SubstitutionContext {
    pub rule: SubstitutionRule,
    pub substitutions: Vec<Substitution>,
    pub unrecognized_keys: Vec<String>,
}

impl SubstitutionContext {
    pub fn new(rule: SubstitutionRule) -> Self {
        Self { rule, substitutions: vec![], unrecognized_keys: vec![] }
    }
}

/// Options by name, in name order. Copies share the options until one of them changes: a vendor has thousands of
/// presets, and each differs from its parent in a few options.
#[derive(Debug, Clone)]
pub struct DynamicConfig {
    def: &'static ConfigDef,
    options: BTreeMap<Arc<str>, Arc<ConfigOption>>,
}

impl Default for DynamicConfig {
    fn default() -> Self {
        Self::new(&PRINT_CONFIG)
    }
}

impl DynamicConfig {
    pub fn new(def: &'static ConfigDef) -> Self {
        Self { def, options: BTreeMap::new() }
    }

    pub fn def(&self) -> &'static ConfigDef {
        self.def
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &ConfigOption)> {
        self.options.iter().map(|(k, v)| (&**k, &**v))
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.options.keys().map(|k| &**k)
    }

    pub fn len(&self) -> usize {
        self.options.len()
    }

    pub fn is_empty(&self) -> bool {
        self.options.is_empty()
    }

    pub fn has(&self, key: &str) -> bool {
        self.options.contains_key(key)
    }

    pub fn get(&self, key: &str) -> Option<&ConfigOption> {
        self.options.get(key).map(|o| &**o)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut ConfigOption> {
        self.options.get_mut(key).map(Arc::make_mut)
    }

    /// `option(key, create = true)`: `None` when the option is not defined.
    pub fn get_or_create(&mut self, key: &str) -> Option<&mut ConfigOption> {
        if !self.options.contains_key(key) {
            let option = self.def.get(key)?.default_option();
            self.options.insert(key.into(), Arc::new(option));
        }
        self.options.get_mut(key).map(Arc::make_mut)
    }

    /// `set_key_value`: stores an option without looking at its definition.
    pub fn insert(&mut self, key: &str, option: impl Into<ConfigOption>) {
        let mut option = option.into();
        // Without the names of its values an enumeration could not be written to a file.
        if option.enum_map.is_none() && matches!(option.value, Value::Enum(_) | Value::Enums(_)) {
            option.enum_map = self.def.get(key).and_then(|def| def.default_option().enum_map);
        }
        self.options.insert(key.into(), Arc::new(option));
    }

    pub fn remove(&mut self, key: &str) -> Option<ConfigOption> {
        self.options.remove(key).map(Arc::unwrap_or_clone)
    }

    /// Replaces the value of a defined option, creating it when needed.
    pub fn set(&mut self, key: &str, value: Value) -> Result<(), ConfigError> {
        let option = self.get_or_create(key).ok_or_else(|| ConfigError::UnknownOption(key.into()))?;
        let value = match (option.option_type(), value) {
            (OptionType::Float, Value::Int(value)) => Value::Float(f64::from(value)),
            (OptionType::FloatOrPercent, Value::Int(value)) => {
                Value::FloatOrPercent(FloatOrPercent { value: f64::from(value), percent: false })
            }
            (OptionType::FloatOrPercent, Value::Float(value)) => {
                Value::FloatOrPercent(FloatOrPercent { value, percent: false })
            }
            (OptionType::String, Value::Int(value)) => Value::String(value.to_string()),
            (OptionType::String, Value::Float(value)) => Value::String(ostream_f64(value)),
            (_, value) => value,
        };
        let value = ConfigOption::from(value);
        if option.option_type() != value.option_type() {
            return Err(ConfigError::BadType(format!("Invalid value type for option {key}")));
        }
        option.set(&value)
    }

    pub fn string(&self, key: &str) -> Option<&str> {
        match &self.get(key)?.value {
            Value::String(v) => Some(v),
            _ => None,
        }
    }

    pub fn strings(&self, key: &str) -> Option<&[String]> {
        match &self.get(key)?.value {
            Value::Strings(v) => Some(v),
            _ => None,
        }
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        match self.get(key)?.value {
            Value::Bool(v) => Some(v),
            _ => None,
        }
    }

    pub fn int(&self, key: &str) -> Option<i32> {
        self.get(key)?.get_int().ok()
    }

    pub fn float(&self, key: &str) -> Option<f64> {
        match self.get(key)?.value {
            Value::Float(v) => Some(v),
            _ => None,
        }
    }

    pub fn floats(&self, key: &str) -> Option<&[f64]> {
        match &self.get(key)?.value {
            Value::Floats(v) => Some(v),
            _ => None,
        }
    }

    pub fn ints(&self, key: &str) -> Option<&[i32]> {
        match &self.get(key)?.value {
            Value::Ints(v) => Some(v),
            _ => None,
        }
    }

    pub fn enumeration<E: ConfigEnum>(&self, key: &str) -> Option<E> {
        match self.get(key)?.value {
            Value::Enum(v) => E::from_i32(v),
            _ => None,
        }
    }

    /// `apply(other, ignore_nonexistent)`
    pub fn apply(&mut self, other: &DynamicConfig, ignore_nonexistent: bool) -> Result<(), ConfigError> {
        self.apply_only(other, other.keys(), ignore_nonexistent)
    }

    /// `apply_only`: a key may be `name#index` to copy one element of a list.
    pub fn apply_only<'a>(
        &mut self,
        other: &DynamicConfig,
        keys: impl IntoIterator<Item = &'a str>,
        ignore_nonexistent: bool,
    ) -> Result<(), ConfigError> {
        for key in keys {
            if let Some(mine) = self.get_or_create(key) {
                if let Some(theirs) = other.get(key) {
                    mine.set(theirs)?;
                }
                continue;
            }
            if let Some((name, index)) = key.split_once('#') {
                let theirs = other.get(name);
                if theirs.is_some() {
                    self.get_or_create(name);
                }
                if let Some(mine) = self.get_mut(name).filter(|o| o.is_vector()) {
                    match theirs {
                        Some(t) if t.is_empty() => mine.set(t)?,
                        Some(t) => {
                            if mine.is_empty() {
                                mine.resize(1, Some(t))?;
                            }
                            let index = usize::try_from(cxx::atoi(index)).unwrap_or(0);
                            mine.set_at(t, index, index)?;
                        }
                        None => {}
                    }
                    continue;
                }
            }
            if !ignore_nonexistent {
                return Err(ConfigError::UnknownOption(key.into()));
            }
        }
        Ok(())
    }

    /// `operator+=`: takes every option of `other`.
    pub fn merge(&mut self, other: &DynamicConfig) {
        for (k, v) in &other.options {
            self.options.insert(k.clone(), v.clone());
        }
    }

    fn compare(&self, other: &DynamicConfig, equal: bool) -> Vec<String> {
        self.iter()
            .filter(|(k, v)| other.get(k).is_some_and(|o| v.equals(o).unwrap_or(false) == equal))
            .map(|(k, _)| k.to_string())
            .collect()
    }

    /// Options present in both configurations with different values.
    pub fn diff(&self, other: &DynamicConfig) -> Vec<String> {
        self.compare(other, false)
    }

    /// Options present in both configurations with equal values.
    pub fn equal(&self, other: &DynamicConfig) -> Vec<String> {
        self.compare(other, true)
    }

    /// `null_nullables`: every nullable list becomes a single nil.
    pub fn null_nullables(&mut self) -> Result<(), ConfigError> {
        for option in self.options.values_mut().filter(|o| o.nullable) {
            Arc::make_mut(option).deserialize("nil", false)?;
        }
        Ok(())
    }

    /// `remove_nil_options`; returns how many were removed.
    pub fn remove_nil_options(&mut self) -> usize {
        let before = self.options.len();
        self.options.retain(|_, o| !o.is_nil());
        before - self.options.len()
    }

    /// `set_deserialize`: sets an option from text, converting old names and
    /// values. Unknown and obsolete options are recorded and skipped.
    pub fn set_deserialize(
        &mut self,
        key: &str,
        value: &str,
        context: &mut SubstitutionContext,
    ) -> Result<(), ConfigError> {
        if self.try_set_deserialize(key, value, context)? {
            Ok(())
        } else {
            Err(ConfigError::BadValue(format!("Invalid value provided for parameter {key}: {value}")))
        }
    }

    /// `set_deserialize_nothrow`: `Ok(false)` when the text is not a valid value.
    pub fn try_set_deserialize(
        &mut self,
        key: &str,
        value: &str,
        context: &mut SubstitutionContext,
    ) -> Result<bool, ConfigError> {
        // Command-line options are never converted.
        if self.def.has(key) && !PRINT_CONFIG.has(key) {
            return self.set_deserialize_raw(key, value, context);
        }
        match handle_legacy(key, value) {
            Some((key, value)) => self.set_deserialize_raw(&key, &value, context),
            None => {
                if !context.unrecognized_keys.iter().any(|k| k == key) {
                    context.unrecognized_keys.push(key.to_string());
                }
                Ok(true)
            }
        }
    }

    fn set_deserialize_raw(
        &mut self,
        key: &str,
        value: &str,
        context: &mut SubstitutionContext,
    ) -> Result<bool, ConfigError> {
        let def = self.def.resolve(key).ok_or_else(|| ConfigError::UnknownOption(key.into()))?;
        if !def.shortcut.is_empty() {
            for shortcut in def.shortcut {
                if !self.set_deserialize_raw(shortcut, value, context)? {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        let substitute = context.rule != SubstitutionRule::Disable;
        let option = self.get_or_create(def.key).expect("the key comes from a definition");
        let result = if def.option_type == OptionType::Bools && substitute {
            let default = match def.default_option().value {
                Value::Bools(v) if v == [1] => BoolSubstitution::DefaultsToTrue,
                _ => BoolSubstitution::DefaultsToFalse,
            };
            option.deserialize_with(value, false, default)?
        } else if option.deserialize(value, false)? {
            Deserialized::Loaded
        } else if !substitute {
            Deserialized::Failed
        } else {
            match def.option_type {
                OptionType::Bool => option.value = Value::Bool(looks_like_true(value)),
                OptionType::Enum | OptionType::Enums => option.value = def.default_option().value,
                _ => return Ok(false),
            }
            Deserialized::Substituted
        };
        if result == Deserialized::Substituted
            && matches!(context.rule, SubstitutionRule::Enable | SubstitutionRule::EnableSystemSilent)
        {
            let new_value = option.clone();
            context.substitutions.push(Substitution { def, old_value: value.to_string(), new_value });
        }
        Ok(result != Deserialized::Failed)
    }

    /// `handle_legacy_composite`: conversions that need the whole file.
    pub fn handle_legacy_composite(&mut self) -> Result<(), ConfigError> {
        if let Some(text) = self.string("thumbnails") {
            let ext = self
                .enumeration::<GCodeThumbnailsFormat>("thumbnails_format")
                .and_then(|f| self.def.get("thumbnails_format")?.enum_values.get(f.to_i32() as usize).copied())
                .unwrap_or("");
            let (list, errors) = thumbnails::parse_list(text, ext);
            if errors.any() {
                return Err(ConfigError::BadValue(format!(
                    "\nInvalid value provided for parameter thumbnails: {text}{}",
                    errors.message()
                )));
            }
            if !list.is_empty() {
                let text = list
                    .iter()
                    .map(|(f, s)| {
                        let ext = GCodeThumbnailsFormat::MAP.name(f.to_i32()).unwrap_or("");
                        format!("{}x{}/{ext}", ostream_f64(s[0]), ostream_f64(s[1]))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                self.insert("thumbnails", Value::String(text));
            }
        }
        if let Some(matrix) = self.floats("wiping_volumes_matrix")
            && !self.has("wiping_volumes_use_custom_matrix")
        {
            // The default matrix has zeros on the diagonal and 140 elsewhere.
            let n = ((matrix.len() as f64).sqrt() + 0.5) as usize;
            let custom = matrix.iter().enumerate().any(|(j, v)| j / n != j % n && !is_approx(*v, 140.0));
            self.insert("wiping_volumes_use_custom_matrix", Value::Bool(custom));
        }
        variants::normalize_filament_values(self)
    }

    /// `get_abs_value`: the value in absolute units, resolving percentages
    /// through the options they refer to.
    pub fn abs_value(&self, key: &str) -> Result<f64, ConfigError> {
        let option = self.get(key).ok_or_else(|| {
            ConfigError::Configuration(format!("You can't define an option that need {key} without defining it!"))
        })?;
        let value = match option.value {
            Value::Float(v) => return Ok(v),
            Value::Int(v) => return Ok(f64::from(v)),
            Value::Bool(v) => return Ok(f64::from(u8::from(v))),
            Value::FloatOrPercent(v) if v.value == 0.0 && key.ends_with("_line_width") => {
                return self.abs_value("line_width");
            }
            Value::FloatOrPercent(v) if !v.percent => return Ok(v.value),
            Value::FloatOrPercent(v) => v,
            Value::Percent(v) => FloatOrPercent::new(v, true),
            _ => return Err(ConfigError::BadType(format!("{key} has no absolute value"))),
        };
        let def = self.def.get(key).ok_or_else(|| ConfigError::NoDefinition(key.into()))?;
        let over = if def.ratio_over.is_empty() { 1.0 } else { self.abs_value(def.ratio_over)? };
        Ok(value.abs_value(over))
    }

    /// `get_abs_value_at`: one element of a list in absolute units.
    pub fn abs_value_at(&self, key: &str, index: usize) -> Result<f64, ConfigError> {
        let bad = || ConfigError::BadType(format!("{key} has no absolute value"));
        match &self.get(key).ok_or_else(bad)?.value {
            Value::Floats(v) if !v.is_empty() => Ok(*get_at(v, index)),
            Value::FloatsOrPercents(v) if !v.is_empty() => {
                let def = self.def.get(key).ok_or_else(|| ConfigError::NoDefinition(key.into()))?;
                if def.ratio_over.is_empty() {
                    return Ok(0.0);
                }
                let over = self.floats(def.ratio_over).filter(|v| !v.is_empty()).ok_or_else(bad)?;
                Ok(get_at(v, index).abs_value(*get_at(over, index)))
            }
            _ => Err(bad()),
        }
    }
}

#[test]
fn inserted_enumerations_keep_the_names_of_their_values() {
    let mut config = DynamicConfig::default();
    config.insert("host_type", Value::Enum(2));
    assert_eq!(config.get("host_type").unwrap().serialize().unwrap(), "octoprint");
}
