//! Values of expressions and what operators do with them (`struct expr`).
use super::{Parser, Result, replacement::replace_all};
use crate::cxx::ostream_f64;
use fancy_regex::Regex;
use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Val {
    /// Inside a branch that is not taken, or a function without a result.
    Empty,
    Bool(bool),
    Int(i32),
    Float(f64),
    Text(String),
}
use Val::*;

impl Val {
    pub fn inverted(self) -> Self {
        if let Bool(b) = self { Bool(!b) } else { self }
    }
}

/// A string that holds the tag of a value known only after slicing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Deferred {
    No,
    Value,
    Within,
}

/// Upstream gives some results no source range. An error reported on one of them
/// ends in this exception of std::string.
pub(super) const NOWHERE: usize = usize::MAX;

#[derive(Clone, Debug)]
pub(super) struct Expr {
    pub v: Val,
    pub deferred: Deferred,
    /// Where the expression starts, or [`NOWHERE`].
    pub pos: usize,
}

const DEFERRED: &str = "This value is known only after the G-code is generated. It can be printed, but not used in a calculation or a comparison.";

/// The x86 conversion, which gives the smallest integer for what does not fit.
pub(super) fn truncate(v: f64) -> i32 {
    if v > -2147483649. && v < 2147483648. { v as i32 } else { i32::MIN }
}

impl Expr {
    pub fn new(v: Val, pos: usize) -> Self {
        Self { v, deferred: Deferred::No, pos }
    }
    pub fn at(self, pos: usize) -> Self {
        Self { pos, ..self }
    }
    pub fn is_empty(&self) -> bool {
        self.v == Empty
    }
    pub fn text(&self) -> String {
        match &self.v {
            Empty => String::new(),
            Text(s) => s.clone(),
            Int(i) => i.to_string(),
            Float(f) => ostream_f64(*f),
            Bool(b) => b.to_string(),
        }
    }
    pub fn number(&self) -> Option<f64> {
        match self.v {
            Int(i) => Some(i.into()),
            Float(f) => Some(f),
            _ => None,
        }
    }
    /// The value of a new variable.
    pub fn into_option(self) -> Option<crate::Value> {
        Some(match self.v {
            Empty => return None,
            Bool(b) => crate::Value::Bool(b),
            Int(i) => crate::Value::Int(i),
            Float(f) => crate::Value::Float(f),
            Text(s) => crate::Value::String(s),
        })
    }
    fn is_float(&self) -> bool {
        matches!(self.v, Float(_))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Op {
    Or,
    And,
    Equal,
    NotEqual,
    Less,
    Greater,
    LessEqual,
    GreaterEqual,
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Rounding {
    Truncate,
    Nearest,
    Down,
    Up,
}

impl Parser<'_> {
    /// Fails with `message`, unless the value is deferred, which then is the reason.
    pub(super) fn reject<T>(&self, x: &Expr, message: &str) -> Result<T> {
        self.fail(x.pos, if x.deferred == Deferred::No { message } else { DEFERRED })
    }
    pub(super) fn ready(&self, x: &Expr) -> Result<()> {
        if x.deferred == Deferred::No { Ok(()) } else { self.reject(x, DEFERRED) }
    }
    pub(super) fn numeric(&self, x: &Expr, message: &str) -> Result<f64> {
        match x.number() {
            Some(v) => Ok(v),
            None => self.reject(x, message),
        }
    }

    /// Stores the result in `x`, which keeps its position.
    pub(super) fn binary(&self, x: &mut Expr, op: Op, y: &Expr) -> Result<()> {
        if x.is_empty() {
            return Ok(());
        }
        x.v = match op {
            Op::Add => return self.add(x, y),
            Op::Or | Op::And => {
                self.ready(x)?;
                self.ready(y)?;
                match (&x.v, &y.v) {
                    (Bool(a), Bool(b)) => Bool(if op == Op::Or { *a || *b } else { *a && *b }),
                    _ => return self.fail(x.pos, "Cannot apply logical operation to non-boolean operands."),
                }
            }
            Op::Equal | Op::NotEqual | Op::Less | Op::Greater | Op::LessEqual | Op::GreaterEqual => {
                Bool(self.compare(x, op, y)?)
            }
            Op::Subtract => {
                self.arithmetic(x, y, ["Cannot subtract non-numeric types."; 2], i32::wrapping_sub, |a, b| a - b)?
            }
            Op::Multiply => {
                self.arithmetic(x, y, ["Cannot multiply with non-numeric type."; 2], i32::wrapping_mul, |a, b| a * b)?
            }
            Op::Divide | Op::Remainder => {
                let messages = ["Cannot divide a non-numeric type.", "Cannot divide with a non-numeric type."];
                self.numeric(x, messages[0])?;
                if self.numeric(y, messages[1])? == 0. {
                    return self.reject(y, "Division by zero");
                }
                if op == Op::Divide {
                    self.arithmetic(x, y, messages, i32::wrapping_div, |a, b| a / b)?
                } else {
                    self.arithmetic(x, y, messages, i32::wrapping_rem, |a, b| a % b)?
                }
            }
        };
        x.deferred = Deferred::No;
        Ok(())
    }
    fn arithmetic(
        &self,
        x: &Expr,
        y: &Expr,
        messages: [&str; 2],
        ints: impl Fn(i32, i32) -> i32,
        floats: impl Fn(f64, f64) -> f64,
    ) -> Result<Val> {
        let (a, b) = (self.numeric(x, messages[0])?, self.numeric(y, messages[1])?);
        Ok(match (&x.v, &y.v) {
            (Int(a), Int(b)) => Int(ints(*a, *b)),
            _ => Float(floats(a, b)),
        })
    }
    fn add(&self, x: &mut Expr, y: &Expr) -> Result<()> {
        let text = |x: &Expr| matches!(x.v, Text(_));
        // A deferred value next to a number or to another one is meant as a sum.
        if x.deferred == Deferred::Value && (!text(y) || y.deferred == Deferred::Value) {
            self.ready(x)?
        }
        if y.deferred == Deferred::Value && !text(x) {
            self.ready(y)?
        }
        if text(x) || text(y) {
            x.v = Text(x.text() + &y.text());
            if x.deferred != Deferred::No || y.deferred != Deferred::No {
                x.deferred = Deferred::Within
            }
        } else {
            x.v = self.arithmetic(x, y, ["Cannot add non-numeric types."; 2], i32::wrapping_add, |a, b| a + b)?
        }
        Ok(())
    }
    fn compare(&self, x: &Expr, op: Op, y: &Expr) -> Result<bool> {
        self.ready(x)?;
        self.ready(y)?;
        let equality = matches!(op, Op::Equal | Op::NotEqual);
        // NaN is neither less, equal nor greater.
        let order = match (&x.v, &y.v) {
            (Int(a), Int(b)) => Some(a.cmp(b)),
            (Bool(a), Bool(b)) if equality => Some(a.cmp(b)),
            (Text(_), _) | (_, Text(_)) => Some(x.text().cmp(&y.text())),
            _ => match (x.number(), y.number()) {
                (Some(a), Some(b)) if equality => ((a - b).abs() < 1e-8).then_some(Ordering::Equal),
                (Some(a), Some(b)) => a.partial_cmp(&b),
                _ => return self.fail(x.pos, "Cannot compare the types."),
            },
        };
        Ok(match op {
            Op::Equal => order == Some(Ordering::Equal),
            Op::NotEqual => order != Some(Ordering::Equal),
            Op::Less => order == Some(Ordering::Less),
            Op::Greater => order == Some(Ordering::Greater),
            Op::LessEqual => order != Some(Ordering::Greater),
            _ => order != Some(Ordering::Less),
        })
    }

    pub(super) fn negate(&self, x: Expr, pos: usize) -> Result<Expr> {
        Ok(match x.v {
            Empty => Expr::new(Empty, NOWHERE),
            Int(i) => Expr::new(Int(i.wrapping_neg()), pos),
            Float(f) => Expr::new(Float(-f), pos),
            _ => return self.reject(&x, "Cannot apply unary minus operator."),
        })
    }
    pub(super) fn not(&self, x: Expr, pos: usize) -> Result<Expr> {
        Ok(match x.v {
            Empty => Expr::new(Empty, NOWHERE),
            Bool(b) => Expr::new(Bool(!b), pos),
            _ => return self.reject(&x, "Cannot apply a not operator."),
        })
    }
    pub(super) fn round(&self, x: Expr, how: Rounding, pos: usize) -> Result<Expr> {
        let message = match (&x.v, how) {
            (Int(i), _) => return Ok(Expr::new(Int(*i), pos)),
            (Float(f), _) => {
                let v = match how {
                    Rounding::Truncate => *f,
                    Rounding::Nearest => f.round(),
                    Rounding::Down => f.floor(),
                    Rounding::Up => f.ceil(),
                };
                return Ok(Expr::new(Int(truncate(v)), pos));
            }
            // Upstream's floor() and ceil() fail even in a branch that is not taken.
            (Empty, Rounding::Truncate | Rounding::Nearest) => return Ok(Expr::new(Empty, NOWHERE)),
            (_, Rounding::Truncate) => "Cannot convert to integer.",
            (_, Rounding::Nearest) => "Cannot round a non-numeric value.",
            (_, Rounding::Down) => "Cannot floor a non-numeric value.",
            (_, Rounding::Up) => "Cannot ceil a non-numeric value.",
        };
        self.reject(&x, message)
    }
    /// `min` or `max`. The result takes the place of `x`.
    pub(super) fn extreme(&self, x: Expr, y: &Expr, max: bool) -> Result<Expr> {
        if x.is_empty() {
            return Ok(x);
        }
        let (a, b) = (self.numeric(&x, "Not a numeric type.")?, self.numeric(y, "Not a numeric type.")?);
        // std::min and std::max return the first of equal or unordered values.
        let second = if max { a < b } else { b < a };
        let v = if x.is_float() || y.is_float() {
            Float(if second { b } else { a })
        } else if second {
            y.v.clone()
        } else {
            x.v
        };
        Ok(Expr::new(v, x.pos))
    }
    pub(super) fn random(&mut self, x: Expr, y: &Expr) -> Result<Expr> {
        if self.skipping() {
            return Ok(x);
        }
        if self.context.is_none() {
            return self.fail(x.pos, "Random number generator not available in this context.");
        }
        if x.is_empty() {
            return Ok(x);
        }
        let (a, b) = (self.numeric(&x, "Not a numeric type.")?, self.numeric(y, "Not a numeric type.")?);
        // Upstream's generator recurses until the stack overflows.
        if a > b && !x.is_float() && !y.is_float() {
            return self.fail(x.pos, "The range of random numbers is empty.");
        }
        let rng = &mut self.context.as_mut().expect("checked above").rng;
        Ok(Expr::new(
            match (&x.v, &y.v) {
                (Int(a), Int(b)) => Int(rng.integer(*a, *b)),
                _ => Float(rng.real(a, b)),
            },
            x.pos,
        ))
    }
    pub(super) fn digits(&self, x: Expr, width: &Expr, decimals: &Expr, zeros: bool) -> Result<Expr> {
        if x.is_empty() {
            return Ok(x);
        }
        let value = self.numeric(&x, "Not a numeric type.")?;
        let Int(width) = width.v else { return self.reject(width, "digits: second parameter must be integer") };
        let width = width.clamp(0, 64) as usize;
        let text = match decimals.v {
            Empty => {
                let n = if let Int(i) = x.v { i } else { truncate(value.round()) };
                if zeros { format!("{n:0width$}") } else { format!("{n:width$}") }
            }
            Int(n) => {
                let n = n.clamp(0, 64) as usize;
                if zeros { format!("{value:0width$.n$}") } else { format!("{value:width$.n$}") }
            }
            _ => return self.reject(decimals, "digits: third parameter must be integer"),
        };
        Ok(Expr::new(Text(text), x.pos))
    }

    pub(super) fn regex(&self, pattern: &str, pos: usize, whole: bool) -> Result<Regex> {
        let anchored = if whole { format!(r"\A(?:{pattern})\z") } else { pattern.into() };
        fancy_regex::RegexBuilder::new(&anchored).dot_matches_new_line(true).build().or_else(|e| {
            use fancy_regex::{Error::ParseError, ParseError::{InvalidClass, UnclosedOpenParen}};
            let reason = match &e {
                ParseError(_, InvalidClass) => "Character set declaration starting with [ terminated prematurely - either no ] was found or the set had no content.",
                ParseError(_, UnclosedOpenParen) => r"Unmatched marking parenthesis ( or \(.",
                _ => return self.fail(pos, &format!("Regular expression compilation failed: {e}")),
            };
            self.fail(pos, &format!("Regular expression compilation failed: {reason}  The error occurred while parsing the regular expression: '{pattern}>>>HERE>>>'."))
        })
    }
    fn is_match(&self, regex: &Regex, s: &str, pos: usize) -> Result<bool> {
        regex.is_match(s).or_else(|e| self.fail(pos, &e.to_string()))
    }
    pub(super) fn matches(&self, x: &Expr, (pattern, pos): (&str, usize)) -> Result<Val> {
        self.ready(x)?;
        let Text(s) = &x.v else { return self.reject(x, "Left hand side of a regex match must be a string.") };
        Ok(Bool(self.is_match(&self.regex(pattern, pos, true)?, s, pos)?))
    }
    pub(super) fn replace(&self, x: Expr, (pattern, pos): (&str, usize), with: &Expr) -> Result<Expr> {
        if x.is_empty() {
            return Ok(x);
        }
        self.ready(&x)?;
        let Text(s) = &x.v else { return self.reject(&x, "regex_replace() first parameter must be a string.") };
        let regex = self.regex(pattern, pos, false)?;
        let replaced = replace_all(&regex, s, &with.text()).or_else(|e| self.fail(pos, &e.to_string()))?;
        Ok(self.mark_deferred(Expr::new(Text(replaced), x.pos)))
    }
    /// One pattern of `one_of`: a string, a string holding a regular expression, or a `/literal/`.
    pub(super) fn one_of(&self, x: &Expr, pattern: Pattern, found: &mut Val) -> Result<()> {
        if x.is_empty() {
            *found = Empty
        }
        if *found != Bool(false) {
            return Ok(());
        }
        const SUBJECT: &str = "one_of(): First parameter (the string to match against) has to be a string value";
        *found = match pattern {
            Pattern::Literal(pattern, pos) => {
                if !matches!(x.v, Text(_)) {
                    return self.reject(x, SUBJECT);
                }
                self.matches(x, (pattern, pos))?
            }
            Pattern::Value(y, regex) => {
                self.ready(x)?;
                self.ready(&y)?;
                let Text(s) = &x.v else { return self.reject(x, SUBJECT) };
                let Text(p) = &y.v else { return self.reject(x, "one_of(): Pattern has to be a string value") };
                Bool(if regex {
                    let Ok(regex) = self.regex(p, y.pos, true) else {
                        return self.reject(&y, "Regular expression compilation failed");
                    };
                    self.is_match(&regex, s, y.pos)?
                } else {
                    s == p
                })
            }
        };
        Ok(())
    }
    /// Linear interpolation in a table of x, its position, and y.
    pub(super) fn interpolate(&self, at: &Expr, table: &[(f64, usize, f64)]) -> Result<Expr> {
        let Some(x) = at.number() else { return Ok(Expr::new(Empty, NOWHERE)) };
        let mut result = None;
        for pair in table.windows(2) {
            let ((x0, pos, y0), (x1, _, y1)) = (pair[0], pair[1]);
            if x0 > x1 {
                return self.fail(pos, "X coordinates of the table must be increasing");
            }
            if result.is_none() && x >= x0 && x <= x1 {
                result = Some(if x == x0 {
                    y0
                } else if x == x1 {
                    y1
                } else if (x0 - x1).abs() < 1e-4 {
                    0.5 * (y0 + y1)
                } else {
                    let t = (x - x0) / (x1 - x0);
                    (1. - t) * y0 + t * y1
                })
            }
        }
        let y = result
            .or_else(|| table.first().filter(|t| x > t.0 - 1e-4 && x < t.0).map(|t| t.2))
            .or_else(|| table.last().filter(|t| x > t.0 && x < t.0 + 1e-4).map(|t| t.2));
        match y {
            Some(y) => Ok(Expr::new(Float(y), NOWHERE)),
            None => self.reject(at, "Interpolation value is outside the table range"),
        }
    }
}

pub(super) enum Pattern<'a> {
    Literal(&'a str, usize),
    /// The flag marks a string that holds a regular expression.
    Value(Expr, bool),
}
