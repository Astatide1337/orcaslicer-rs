//! Custom G-code and filename expansion (libslic3r/PlaceholderParser.cpp).
//!
//! Texts are evaluated while they are parsed. The branches that are not taken are
//! parsed too, with every value empty.
use crate::{DynamicConfig, Value as V};
use std::collections::{BTreeSet, HashSet};
mod grammar;
mod hooks;
pub use hooks::CUSTOM_GCODE_SPECIFIC_PLACEHOLDERS;
mod random;
pub use random::Generator as Mt19937;
mod value;
mod variables;

type Result<T> = std::result::Result<T, String>;

#[derive(Default)]
pub struct Context {
    pub globals: DynamicConfig,
    inactive: HashSet<String>,
    rng: random::Generator,
}

impl Context {
    pub fn seed(&mut self, seed: u32) {
        self.rng = random::Generator::new(seed);
    }
}

pub struct PlaceholderParser {
    pub config: DynamicConfig,
    pub external: DynamicConfig,
    pub check_inactive_branches: bool,
    tags: BTreeSet<String>,
}

impl Default for PlaceholderParser {
    fn default() -> Self {
        let mut p = Self {
            config: DynamicConfig::default(),
            external: DynamicConfig::default(),
            check_inactive_branches: false,
            tags: BTreeSet::new(),
        };
        p.config.insert("version", V::String(env!("CARGO_PKG_VERSION").into()));
        p.apply_env_variables();
        p.update_timestamp();
        p.update_user_name();
        p
    }
}

impl PlaceholderParser {
    pub fn apply_env_variables(&mut self) {
        for (key, value) in std::env::vars_os() {
            if let Some(key) = key.to_str().filter(|k| k.starts_with("SLIC3R_")) {
                self.config.insert(
                    key,
                    V::String(value.to_string_lossy().split_ascii_whitespace().next().unwrap_or_default().into()),
                );
            }
        }
    }
    pub fn update_user_name(&mut self) {
        let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "unknown".into());
        self.config.insert("user", V::String(user));
    }
    pub fn update_timestamp(&mut self) {
        use chrono::{Datelike, Timelike};
        let t = chrono::Local::now();
        self.config.insert("timestamp", V::String(t.format("%Y%m%d-%H%M%S").to_string()));
        for (k, n) in [
            ("year", t.year()),
            ("month", t.month() as i32),
            ("day", t.day() as i32),
            ("hour", t.hour() as i32),
            ("minute", t.minute() as i32),
            ("second", t.second() as i32),
        ] {
            self.config.insert(k, V::Int(n));
        }
    }
    pub fn config_diff<'a>(&self, other: &'a DynamicConfig) -> Vec<&'a str> {
        other
            .iter()
            .filter_map(|(k, v)| self.config.get(k).is_none_or(|o| o.equals(v) != Ok(true)).then_some(k))
            .collect()
    }
    pub fn apply_only(&mut self, other: &DynamicConfig, keys: &[&str]) {
        for &k in keys {
            if let Some(o) = other.get(k) {
                self.config.insert(k, o.clone());
            }
        }
    }

    pub fn set_deferred(&mut self, key: &str, tag: &str) {
        self.tags.insert(tag.into());
        self.config.insert(key, V::String(tag.into()));
    }
    pub fn apply_config(&mut self, config: &DynamicConfig) -> bool {
        let changed = !self.config_diff(config).is_empty();
        self.config.merge(config);
        changed
    }
    pub fn process(
        &self,
        text: &str,
        extruder: usize,
        overrides: Option<&DynamicConfig>,
        outputs: Option<&mut DynamicConfig>,
        context: Option<&mut Context>,
    ) -> Result<String> {
        Parser {
            external: Some(&self.external),
            outputs,
            context,
            extruder,
            check_inactive: self.check_inactive_branches,
            ..Parser::new(text, &self.config, overrides, &self.tags)
        }
        .whole_text()
    }
    /// Evaluates a condition, as used for the compatibility of presets.
    pub fn evaluate_boolean_expression(
        text: &str,
        config: &DynamicConfig,
        overrides: Option<&DynamicConfig>,
    ) -> Result<bool> {
        Parser::new(text, config, overrides, &BTreeSet::new()).whole_condition()
    }
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
    overrides: Option<&'a DynamicConfig>,
    config: &'a DynamicConfig,
    external: Option<&'a DynamicConfig>,
    outputs: Option<&'a mut DynamicConfig>,
    context: Option<&'a mut Context>,
    local: DynamicConfig,
    tags: &'a BTreeSet<String>,
    /// The current filament, called extruder upstream.
    extruder: usize,
    /// How many of the enclosing branches are not taken.
    suppressed: usize,
    check_inactive: bool,
    /// Variables declared in branches that are not taken.
    inactive: HashSet<String>,
}

impl<'a> Parser<'a> {
    fn new(
        s: &'a str,
        config: &'a DynamicConfig,
        overrides: Option<&'a DynamicConfig>,
        tags: &'a BTreeSet<String>,
    ) -> Self {
        Self {
            s,
            i: 0,
            overrides,
            config,
            external: None,
            outputs: None,
            context: None,
            local: DynamicConfig::default(),
            tags,
            extruder: 0,
            suppressed: 0,
            check_inactive: false,
            inactive: HashSet::new(),
        }
    }
    fn skipping(&self) -> bool {
        self.suppressed > 0
    }
    fn report(&self, i: usize, reason: &str) -> String {
        if i == value::NOWHERE {
            return "basic_string::_M_create".into();
        }
        let bytes = self.s.as_bytes();
        let line = bytes[..i].iter().filter(|&&b| b == b'\n').count() + 1;
        let start = bytes[..i].iter().rposition(|&b| b == b'\n').map_or(0, |n| n + 1);
        let end = bytes[i..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |n| i + n);
        format!("Parsing error at line {line}{reason}\n{}\n{}^\n", &self.s[start..end], " ".repeat(i - start))
    }
    /// An error about what the text means.
    fn error(&self, i: usize, message: &str) -> String {
        self.report(i, &format!(": {message}"))
    }
    fn fail<T>(&self, i: usize, message: &str) -> Result<T> {
        Err(self.error(i, message))
    }
    /// An error about what the text should have continued with.
    fn expected<T>(&self, message: &str) -> Result<T> {
        Err(self.report(self.i, &format!(". {message}")))
    }
}
