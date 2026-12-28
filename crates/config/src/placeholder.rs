//! Custom G-code and filename expansion (libslic3r/PlaceholderParser.cpp).
//! Parse and evaluate together. Suppressed arms still consume their syntax.
use crate::{ConfigOption, DynamicConfig, Value as V, cxx::ostream_f64};
use fancy_regex::Regex;
use std::collections::HashSet;
mod expression;
mod functions;
mod random;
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
    tags: HashSet<String>,
}

impl Default for PlaceholderParser {
    fn default() -> Self {
        let mut p = Self {
            config: DynamicConfig::default(),
            external: DynamicConfig::default(),
            check_inactive_branches: false,
            tags: HashSet::new(),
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
        let mut p = Parser {
            owner: self,
            s: text,
            i: 0,
            extruder,
            overrides,
            outputs,
            context,
            local: DynamicConfig::default(),
            inactive: HashSet::new(),
            skip: false,
            check: self.check_inactive_branches,
        };
        p.ws();
        p.text(false)
    }
    pub fn evaluate_boolean_expression(&self, text: &str, overrides: Option<&DynamicConfig>) -> Result<bool> {
        let mut p = Parser {
            owner: self,
            s: text,
            i: 0,
            extruder: 0,
            overrides,
            outputs: None,
            context: None,
            local: DynamicConfig::default(),
            inactive: HashSet::new(),
            skip: false,
            check: false,
        };
        let x = p.expr(0)?;
        let b = p.boolean(&x)?;
        p.ws();
        if !p.rest().is_empty() {
            return Err(p.syntax("Unknown syntax error"));
        }
        Ok(b)
    }
}

struct Parser<'a> {
    owner: &'a PlaceholderParser,
    s: &'a str,
    i: usize,
    extruder: usize,
    overrides: Option<&'a DynamicConfig>,
    outputs: Option<&'a mut DynamicConfig>,
    context: Option<&'a mut Context>,
    local: DynamicConfig,
    inactive: HashSet<String>,
    skip: bool,
    check: bool,
}

#[derive(Clone)]
struct Expr {
    v: V,
    pos: usize,
}
impl Expr {
    fn text(&self) -> String {
        match &self.v {
            V::String(s) => s.clone(),
            V::Int(i) => i.to_string(),
            V::Float(f) => ostream_f64(*f),
            V::Bool(b) => b.to_string(),
            _ => String::new(),
        }
    }
    fn num(&self) -> Option<f64> {
        match self.v {
            V::Int(i) => Some(i.into()),
            V::Float(f) => Some(f),
            _ => None,
        }
    }
}
const VECTOR: &str = "Referencing a vector variable when scalar is expected";
const EMPTY: &str = "Indexing an empty vector variable";
const NIL: &str = "Trying to reference an undefined (nil) element of vector of optional values";
const DEFERRED: &str = "This value is known only after the G-code is generated. It can be printed, but not used in a calculation or a comparison.";
fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}
impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }
    fn ws(&mut self) {
        self.i = self.s.len() - self.rest().trim_start_matches(|c: char| c.is_ascii_whitespace()).len()
    }
    fn take(&mut self, t: &str) -> bool {
        self.ws();
        if self.rest().starts_with(t) && !(t.ends_with(ident) && self.rest()[t.len()..].starts_with(ident)) {
            self.i += t.len();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, t: &str) -> Result<()> {
        if self.take(t) { Ok(()) } else { Err(self.syntax("Expecting tag literal-char")) }
    }
    fn name(&mut self) -> &'a str {
        self.ws();
        let start = self.i;
        if !self.rest().starts_with(|c: char| c.is_ascii_digit()) {
            self.i += self.rest().bytes().take_while(|&b| ident(b as char)).count();
        }
        &self.s[start..self.i]
    }
    fn error(&self, i: usize, reason: &str) -> String {
        let before = &self.s[..i];
        let n = before.matches('\n').count() + 1;
        let a = before.rsplit('\n').next().unwrap();
        let b = self.s[i..].split('\n').next().unwrap();
        format!("Parsing error at line {n}{reason}\n{a}{b}\n{}^\n", " ".repeat(a.len()))
    }
    fn err(&self, i: usize, msg: &str) -> String {
        self.error(i, &format!(": {msg}"))
    }
    fn syntax(&self, msg: &str) -> String {
        self.error(self.i, &format!(". {msg}"))
    }
    fn text(&mut self, nested: bool) -> Result<String> {
        let mut out = String::new();
        while !self.rest().is_empty() {
            let n = self.rest().find(['{', '[']).unwrap_or(self.rest().len());
            if !self.skip {
                out.push_str(&self.rest()[..n])
            }
            self.i += n;
            if self.rest().is_empty() {
                break;
            }
            let start = self.i;
            self.i += 1;
            if self.s.as_bytes()[start] == b'[' {
                out += &self.legacy()?;
                continue;
            }
            self.ws();
            if nested && self.boundary() {
                return Ok(out);
            }
            if self.rest().starts_with(['}', '*', '/', '%', '[']) || self.rest().is_empty() || self.boundary() {
                self.i = start;
                return Err(self.syntax("Unknown syntax error"));
            }
            out += &self.code(false)?;
            self.expect("}")?;
        }
        if nested {
            return Err(self.syntax("Expecting tag literal-char"));
        }
        Ok(out)
    }
    fn boundary(&mut self) -> bool {
        let i = self.i;
        let yes = self.take("else") || self.take("elsif") || self.take("endif");
        self.i = i;
        yes
    }
    fn code(&mut self, nested: bool) -> Result<String> {
        let mut out = String::new();
        loop {
            self.ws();
            if self.rest().is_empty() || self.rest().starts_with(['}', '[']) || self.boundary() {
                break;
            }
            if self.take(";") {
                continue;
            }
            if self.take("if") {
                out += &self.branch()?;
                continue;
            }
            let start = self.i;
            let scope = if self.take("local") {
                Some(false)
            } else if self.take("global") {
                Some(true)
            } else {
                None
            };
            self.ws();
            let pos = self.i;
            let key = self.name();
            if scope.is_some() && key.is_empty() {
                return Err(self.syntax("Expecting an identifier."));
            }
            let mut index = None;
            if !key.is_empty() && self.take("[") {
                if !self.skip && self.find(key).is_none() {
                    return Err(self.err(pos, "Not a variable name"));
                }
                index = Some(self.index()?);
            }
            self.ws();
            // Spirit tries assignment first, including the first '=' of '=='.
            if scope.is_some() || (!key.is_empty() && !matches!(key, "true" | "false") && self.rest().starts_with('='))
            {
                self.expect("=")?;
                if self.rest().trim_start().starts_with(['=', '~', '}']) {
                    return Err(self.syntax("Expecting tag alternative"));
                }
                self.assign(key, pos, scope, index)?;
            } else {
                self.i = start;
                let x = self.expr(0)?;
                if !self.skip {
                    out += &x.text()
                }
            }
            if !self.take(";") && !(if nested { self.boundary() } else { self.rest().starts_with('}') }) {
                return Err(self.syntax("Expecting tag alternative"));
            }
        }
        Ok(out)
    }
    fn branch(&mut self) -> Result<String> {
        let outer = self.skip;
        let mut taken = false;
        let mut last = false;
        let mut result = String::new();
        loop {
            let yes = if last {
                true
            } else {
                self.ws();
                if self.rest().starts_with('}') {
                    return Err(self.syntax("Expecting tag expect_operator"));
                }
                let x = self.expr(0)?;
                self.boolean(&x)?
            };
            self.skip = outer || taken || !yes;
            let body = if self.take("}") {
                self.text(true)?
            } else {
                if !last && !self.take("then") {
                    return Err(self.syntax("Expecting tag alternative"));
                }
                self.code(true)?
            };
            if !self.skip {
                result = body;
                taken = true
            }
            self.skip = outer;
            if self.take("endif") {
                break;
            }
            if !last && self.take("elsif") {
                continue;
            }
            if !last && self.take("else") {
                last = true;
                continue;
            }
            return Err(self.syntax("Expecting tag distinct"));
        }
        Ok(result)
    }
}
