//! Option values: port of the `ConfigOption` class family in `Config.hpp`.

#![allow(clippy::clone_on_copy)] // The vector macros expand for Copy and non-Copy elements.

use crate::cxx::{getline_split, ostream_f64, scan_numbers, stream_f64, stream_i32, trim};
use crate::error::ConfigError;
use crate::escape;

pub type Vec2d = [f64; 2];
pub type Vec3d = [f64; 3];

/// Upstream's `EPSILON`, used for approximate comparison of option values.
const EPSILON: f64 = 1e-4;

pub(crate) fn is_approx(a: f64, b: f64) -> bool {
    (a - b).abs() < EPSILON
}

/// Type of an option (`ConfigOptionType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OptionType {
    None,
    Float,
    Floats,
    Int,
    Ints,
    String,
    Strings,
    Percent,
    Percents,
    FloatOrPercent,
    FloatsOrPercents,
    Point,
    Points,
    Point3,
    Bool,
    Bools,
    Enum,
    Enums,
    PointsGroups,
    IntsGroups,
}

impl OptionType {
    pub fn is_vector(self) -> bool {
        use OptionType::*;
        matches!(
            self,
            Floats | Ints | Strings | Percents | FloatsOrPercents | Points | Bools | Enums | PointsGroups | IntsGroups
        )
    }

    /// Type of one element of a vector type, when a scalar type for it exists.
    pub fn scalar(self) -> Option<Self> {
        use OptionType::*;
        Some(match self {
            Floats => Float,
            Ints => Int,
            Strings => String,
            Percents => Percent,
            FloatsOrPercents => FloatOrPercent,
            Points => Point,
            Bools => Bool,
            Enums => Enum,
            _ => return Option::None,
        })
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FloatOrPercent {
    pub value: f64,
    pub percent: bool,
}

impl FloatOrPercent {
    pub const fn new(value: f64, percent: bool) -> Self {
        Self { value, percent }
    }

    pub fn abs_value(self, ratio_over: f64) -> f64 {
        if self.percent { ratio_over * self.value / 100.0 } else { self.value }
    }
}

/// Values are compared approximately, as upstream does.
impl PartialEq for FloatOrPercent {
    fn eq(&self, o: &Self) -> bool {
        is_approx(self.value, o.value) && self.percent == o.percent
    }
}

/// Names of an enumeration in upstream's `std::map` order (sorted by name).
#[derive(Debug, PartialEq, Eq)]
pub struct EnumMap {
    pub entries: &'static [(&'static str, i32)],
}

impl EnumMap {
    pub fn value(&self, name: &str) -> Option<i32> {
        self.entries.binary_search_by(|(n, _)| (*n).cmp(name)).ok().map(|i| self.entries[i].1)
    }

    /// First name, in sorted order, that has this value.
    pub fn name(&self, value: i32) -> Option<&'static str> {
        self.entries.iter().find(|(_, v)| *v == value).map(|(n, _)| *n)
    }
}

/// An element of a vector option.
pub trait Element: Clone {
    fn is_nil(&self) -> bool {
        false
    }
    /// C++ `==` on the element type.
    fn same(&self, other: &Self) -> bool;
}

/// Marks a missing value in a nullable list of integers or enums.
pub const NIL_INT: i32 = i32::MAX;
/// Marks a missing value in a nullable list of booleans.
pub const NIL_BOOL: u8 = u8::MAX;

impl Element for f64 {
    fn is_nil(&self) -> bool {
        self.is_nan()
    }
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}
impl Element for FloatOrPercent {
    fn is_nil(&self) -> bool {
        self.value.is_nan()
    }
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}
impl Element for i32 {
    fn is_nil(&self) -> bool {
        *self == NIL_INT
    }
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}
impl Element for u8 {
    fn is_nil(&self) -> bool {
        *self == NIL_BOOL
    }
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}
impl Element for String {
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}
impl Element for Vec2d {
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}
impl Element for Vec<Vec2d> {
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}
impl Element for Vec<i32> {
    fn same(&self, o: &Self) -> bool {
        self == o
    }
}

/// The value of an option.
///
/// Missing entries of nullable lists use upstream's in-band markers: NaN,
/// [`NIL_INT`] and [`NIL_BOOL`].
#[derive(Debug, Clone)]
pub enum Value {
    Float(f64),
    Floats(Vec<f64>),
    Int(i32),
    Ints(Vec<i32>),
    String(String),
    Strings(Vec<String>),
    Percent(f64),
    Percents(Vec<f64>),
    FloatOrPercent(FloatOrPercent),
    FloatsOrPercents(Vec<FloatOrPercent>),
    Point(Vec2d),
    Points(Vec<Vec2d>),
    Point3(Vec3d),
    Bool(bool),
    Bools(Vec<u8>),
    Enum(i32),
    Enums(Vec<i32>),
    PointsGroups(Vec<Vec<Vec2d>>),
    IntsGroups(Vec<Vec<i32>>),
}

/// How a list of booleans treats a word it does not know
/// (`DeserializationSubstitution`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoolSubstitution {
    Disabled,
    DefaultsToFalse,
    DefaultsToTrue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deserialized {
    Loaded,
    Substituted,
    Failed,
}

/// An option value with the properties of its definition that affect it.
#[derive(Debug, Clone)]
pub struct ConfigOption {
    pub value: Value,
    pub nullable: bool,
    pub enum_map: Option<&'static EnumMap>,
}

/// Runs `$body` with `$v` bound to the vector of any vector option.
macro_rules! each_vector {
    ($value:expr, $v:ident => $body:expr, _ => $other:expr) => {
        match $value {
            Value::Floats($v) | Value::Percents($v) => $body,
            Value::Ints($v) | Value::Enums($v) => $body,
            Value::Strings($v) => $body,
            Value::FloatsOrPercents($v) => $body,
            Value::Points($v) => $body,
            Value::Bools($v) => $body,
            Value::PointsGroups($v) => $body,
            Value::IntsGroups($v) => $body,
            _ => $other,
        }
    };
}

/// Runs `$body` with the vectors of two options of the same vector type.
macro_rules! both_vectors {
    ($a:expr, $b:expr, $x:ident, $y:ident => $body:expr, _ => $other:expr) => {
        match ($a, $b) {
            (Value::Floats($x), Value::Floats($y)) => $body,
            (Value::Percents($x), Value::Percents($y)) => $body,
            (Value::Ints($x), Value::Ints($y)) => $body,
            (Value::Enums($x), Value::Enums($y)) => $body,
            (Value::Strings($x), Value::Strings($y)) => $body,
            (Value::FloatsOrPercents($x), Value::FloatsOrPercents($y)) => $body,
            (Value::Points($x), Value::Points($y)) => $body,
            (Value::Bools($x), Value::Bools($y)) => $body,
            (Value::PointsGroups($x), Value::PointsGroups($y)) => $body,
            (Value::IntsGroups($x), Value::IntsGroups($y)) => $body,
            _ => $other,
        }
    };
}

fn same_all<T: Element>(a: &[T], b: &[T]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y))
}

/// `get_at`: the element, or the first one when the index is out of range.
pub fn get_at<T>(v: &[T], i: usize) -> &T {
    v.get(i).unwrap_or(&v[0])
}

fn grow_from_front<T: Clone>(v: &mut Vec<T>, n: usize) {
    let first = v[0].clone();
    v.resize(n, first);
}

fn point_text(p: &Vec2d) -> String {
    format!("{}x{}", ostream_f64(p[0]), ostream_f64(p[1]))
}

fn parse_points(s: &str) -> Vec<Vec2d> {
    getline_split(s, ',')
        .map(|item| {
            let mut coords = getline_split(item, 'x').map(|c| stream_f64(c).value);
            [coords.next().unwrap_or(0.0), coords.next().unwrap_or(0.0)]
        })
        .collect()
}

/// `ConfigHelpers::looks_like_enum_value`
fn looks_like_enum_value(s: &str) -> bool {
    let s = trim(s);
    s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// `ConfigHelpers::enum_looks_like_true_value`
pub(crate) fn looks_like_true(s: &str) -> bool {
    let s = trim(s);
    s.eq_ignore_ascii_case("enabled") || s.eq_ignore_ascii_case("on")
}

impl From<Value> for ConfigOption {
    fn from(value: Value) -> Self {
        Self { value, nullable: false, enum_map: None }
    }
}

impl ConfigOption {
    pub fn option_type(&self) -> OptionType {
        match &self.value {
            Value::Float(_) => OptionType::Float,
            Value::Floats(_) => OptionType::Floats,
            Value::Int(_) => OptionType::Int,
            Value::Ints(_) => OptionType::Ints,
            Value::String(_) => OptionType::String,
            Value::Strings(_) => OptionType::Strings,
            Value::Percent(_) => OptionType::Percent,
            Value::Percents(_) => OptionType::Percents,
            Value::FloatOrPercent(_) => OptionType::FloatOrPercent,
            Value::FloatsOrPercents(_) => OptionType::FloatsOrPercents,
            Value::Point(_) => OptionType::Point,
            Value::Points(_) => OptionType::Points,
            Value::Point3(_) => OptionType::Point3,
            Value::Bool(_) => OptionType::Bool,
            Value::Bools(_) => OptionType::Bools,
            Value::Enum(_) => OptionType::Enum,
            Value::Enums(_) => OptionType::Enums,
            Value::PointsGroups(_) => OptionType::PointsGroups,
            Value::IntsGroups(_) => OptionType::IntsGroups,
        }
    }

    pub fn is_vector(&self) -> bool {
        self.option_type().is_vector()
    }

    /// Number of elements of a vector option.
    pub fn len(&self) -> Option<usize> {
        each_vector!(&self.value, v => Some(v.len()), _ => None)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == Some(0)
    }

    /// Integer value of an int or enum option (`getInt`).
    pub fn get_int(&self) -> Result<i32, ConfigError> {
        match self.value {
            Value::Int(v) | Value::Enum(v) => Ok(v),
            _ => Err(ConfigError::BadType("Calling ConfigOption::getInt on a non-int ConfigOption".into())),
        }
    }

    fn mismatch(&self, what: &str) -> ConfigError {
        ConfigError::Configuration(format!("{what}: Assigning an incompatible type"))
    }

    /// `set(const ConfigOption*)`: copies the value of an option of the same type.
    pub fn set(&mut self, rhs: &ConfigOption) -> Result<(), ConfigError> {
        if self.option_type() != rhs.option_type() {
            let name = if self.is_vector() { "ConfigOptionVector" } else { "ConfigOptionSingle" };
            return Err(self.mismatch(name));
        }
        self.value = rhs.value.clone();
        if self.enum_map.is_none() {
            self.enum_map = rhs.enum_map;
        }
        Ok(())
    }

    /// Wraps a scalar as a one-element vector of the matching vector type.
    fn as_vector_value(&self) -> Option<Value> {
        Some(match &self.value {
            Value::Float(v) => Value::Floats(vec![*v]),
            Value::Int(v) => Value::Ints(vec![*v]),
            Value::String(v) => Value::Strings(vec![v.clone()]),
            Value::Percent(v) => Value::Percents(vec![*v]),
            Value::FloatOrPercent(v) => Value::FloatsOrPercents(vec![*v]),
            Value::Point(v) => Value::Points(vec![*v]),
            Value::Bool(v) => Value::Bools(vec![u8::from(*v)]),
            Value::Enum(v) => Value::Enums(vec![*v]),
            Value::Point3(_) => return None,
            v => v.clone(),
        })
    }

    /// `set_at(rhs, i, j)`: element `i` becomes element `j` of a vector, or the
    /// value of a scalar.
    ///
    /// The destination grows even when the assignment then fails, as upstream.
    pub fn set_at(&mut self, rhs: &ConfigOption, i: usize, j: usize) -> Result<(), ConfigError> {
        let err = self.mismatch("ConfigOptionVector::set_at()");
        if self.len().is_some_and(|n| n > 0 && n <= i) {
            self.resize(i + 1, None)?;
        }
        let rhs = rhs.as_vector_value().ok_or_else(|| self.mismatch("ConfigOptionVector::set_at()"))?;
        both_vectors!(&mut self.value, &rhs, a, b => {
            if b.is_empty() {
                return Err(ConfigError::Configuration(
                    "ConfigOptionVector::set_at(): Assigning from an empty vector".into(),
                ));
            }
            if a.is_empty() {
                a.push(b[0].clone());
            }
            if a.len() <= i {
                grow_from_front(a, i + 1);
            }
            a[i] = get_at(b, j).clone();
            Ok(())
        }, _ => Err(err))
    }

    /// `append(rhs)`
    pub fn append(&mut self, rhs: &ConfigOption) -> Result<(), ConfigError> {
        let err = self.mismatch("ConfigOptionVector::append()");
        let rhs = rhs.as_vector_value().ok_or_else(|| self.mismatch("ConfigOptionVector::append()"))?;
        both_vectors!(&mut self.value, &rhs, a, b => {
            if b.is_empty() {
                return Err(ConfigError::Configuration(
                    "ConfigOptionVector::append(): append an empty vector".into(),
                ));
            }
            a.extend_from_slice(b);
            Ok(())
        }, _ => Err(err))
    }

    /// `set(vector<ConfigOption*>)`: the first value of every source option.
    pub fn set_from_fronts(&mut self, sources: &[&ConfigOption]) -> Result<(), ConfigError> {
        self.clear();
        for s in sources {
            let s = s.as_vector_value().ok_or_else(|| self.mismatch("ConfigOptionVector::set()"))?;
            let err = self.mismatch("ConfigOptionVector::set()");
            both_vectors!(&mut self.value, &s, a, b => match b.first() {
                Some(v) => a.push(v.clone()),
                None => return Err(ConfigError::Configuration(
                    "ConfigOptionVector::set(): Assigning from an empty vector".into(),
                )),
            }, _ => return Err(err));
        }
        Ok(())
    }

    /// `set(rhs, start, len)`: a range of another vector.
    ///
    /// The destination takes its new length even when the assignment then
    /// fails, as upstream.
    pub fn set_range(&mut self, rhs: &ConfigOption, start: usize, len: usize) -> Result<(), ConfigError> {
        let err = self.mismatch("ConfigOptionVector::set_with()");
        if !self.is_empty() {
            self.resize(len, None)?;
        }
        both_vectors!(&mut self.value, &rhs.value, a, b => {
            if b.len() < start + len {
                return Err(ConfigError::Configuration(
                    "ConfigOptionVector::set_with(): Assigning from an vector with invalid size".into(),
                ));
            }
            *a = b[start..start + len].to_vec();
            Ok(())
        }, _ => Err(err))
    }

    /// `set_with_restore`: takes `rhs`, then puts back the groups of `stride`
    /// values named by `restore_index` (-1 keeps the value from `rhs`).
    pub fn set_with_restore(
        &mut self,
        rhs: &ConfigOption,
        restore_index: &[i32],
        stride: usize,
    ) -> Result<(), ConfigError> {
        let err = self.mismatch("ConfigOptionVector::set_with_restore()");
        both_vectors!(&mut self.value, &rhs.value, a, b => {
            if b.len() != restore_index.len() * stride {
                *a = b.clone();
                return Err(ConfigError::Configuration(
                    "ConfigOptionVector::set_with_restore(): Assigning from an vector with invalid restore_index size".into(),
                ));
            }
            let backup = std::mem::replace(a, b.clone());
            for (i, r) in restore_index.iter().enumerate() {
                if let Ok(r) = usize::try_from(*r) {
                    for j in 0..stride {
                        // Upstream reads past the end when the index is too large.
                        if let Some(v) = backup.get(r * stride + j) {
                            a[i * stride + j] = v.clone();
                        }
                    }
                }
            }
            Ok(())
        }, _ => Err(err))
    }

    /// `set_only_diff`: copies the groups named by `diff_index` from `rhs`.
    pub fn set_only_diff(
        &mut self,
        rhs: &ConfigOption,
        diff_index: &[i32],
        stride: usize,
        keep_nil: bool,
    ) -> Result<(), ConfigError> {
        let err = self.mismatch("ConfigOptionVector::set_only_diff()");
        both_vectors!(&mut self.value, &rhs.value, a, b => {
            if a.len() != diff_index.len() * stride {
                return Err(ConfigError::Configuration(
                    "ConfigOptionVector::set_only_diff(): Assigning from an vector with invalid diff_index size".into(),
                ));
            }
            for (i, d) in diff_index.iter().enumerate() {
                let Ok(d) = usize::try_from(*d) else { continue };
                if !keep_nil && (b.is_empty() || get_at(b, d * stride).is_nil()) {
                    continue;
                }
                for j in 0..stride {
                    if let Some(v) = b.get(d * stride + j) {
                        a[i * stride + j] = v.clone();
                    }
                }
            }
            Ok(())
        }, _ => Err(err))
    }

    /// `set_to_index`: rebuilds the vector from groups of `rhs`.
    pub fn set_to_index(&mut self, rhs: &ConfigOption, dest_index: &[i32], stride: usize) -> Result<(), ConfigError> {
        let err = self.mismatch("ConfigOptionVector::set_to_index()");
        both_vectors!(&mut self.value, &rhs.value, a, b => {
            let Some(first) = b.first() else {
                return Err(ConfigError::Configuration(
                    "ConfigOptionVector::set_to_index(): Assigning from an empty vector".into(),
                ));
            };
            a.resize(dest_index.len() * stride, first.clone());
            for (i, d) in dest_index.iter().enumerate() {
                let Ok(d) = usize::try_from(*d) else { continue };
                for j in 0..stride {
                    if let Some(v) = b.get(d * stride + j)
                        && !b[d * stride].is_nil()
                    {
                        a[i * stride + j] = v.clone();
                    }
                }
            }
            Ok(())
        }, _ => Err(err))
    }

    /// `set_at_to_nil`: only nullable types have a nil value.
    pub fn set_at_to_nil(&mut self, i: usize) {
        match &mut self.value {
            Value::Floats(v) | Value::Percents(v) => v[i] = f64::NAN,
            Value::Ints(v) | Value::Enums(v) => v[i] = NIL_INT,
            Value::Bools(v) => v[i] = NIL_BOOL,
            Value::FloatsOrPercents(v) => v[i] = FloatOrPercent::new(f64::NAN, false),
            _ => {}
        }
    }

    /// `set_with_nil`: takes `rhs` and marks groups equal to `inherits` as nil.
    pub fn set_with_nil(
        &mut self,
        rhs: &ConfigOption,
        inherits: &ConfigOption,
        stride: usize,
    ) -> Result<(), ConfigError> {
        let err = self.mismatch("ConfigOptionVector::set_with_nil()");
        if self.option_type() != rhs.option_type() {
            return Err(err);
        }
        if stride == 0 {
            return Err(ConfigError::Configuration("ConfigOptionVector::set_with_nil(): invalid stride".into()));
        }
        let equal_groups: Vec<std::ops::Range<usize>> = both_vectors!(&rhs.value, &inherits.value, r, h => {
            let overlap = r.len().min(h.len());
            (0..overlap)
                .step_by(stride)
                .map(|i| i..(i + stride).min(overlap))
                .filter(|g| g.clone().all(|k| h[k].same(&r[k])))
                .collect()
        }, _ => return Err(err));
        self.value = rhs.value.clone();
        for i in equal_groups.into_iter().flatten() {
            self.set_at_to_nil(i);
        }
        Ok(())
    }

    /// `resize`: grows with copies of the first value, or of the default's first
    /// value when the vector is empty.
    pub fn resize(&mut self, n: usize, default: Option<&ConfigOption>) -> Result<(), ConfigError> {
        if self.is_empty() && n > 0 {
            let default = default.and_then(ConfigOption::as_vector_value).ok_or_else(|| {
                ConfigError::Configuration("ConfigOptionVector::resize(): No default value provided.".into())
            })?;
            return both_vectors!(&mut self.value, &default, a, b => match b.first() {
                Some(v) => {
                    a.resize(n, v.clone());
                    Ok(())
                }
                None => Err(ConfigError::Configuration(
                    "ConfigOptionVector::resize(): No default value provided.".into(),
                )),
            }, _ => Err(ConfigError::Configuration(
                "ConfigOptionVector::resize(): Extending with an incompatible type.".into(),
            )));
        }
        each_vector!(&mut self.value, v => {
            if n <= v.len() {
                v.truncate(n);
            } else {
                grow_from_front(v, n);
            }
        }, _ => {});
        Ok(())
    }

    pub fn clear(&mut self) {
        each_vector!(&mut self.value, v => v.clear(), _ => {});
    }

    /// All values are nil. True for an empty list of a type that has nil.
    pub fn is_nil(&self) -> bool {
        match &self.value {
            Value::Floats(v) | Value::Percents(v) => v.iter().all(Element::is_nil),
            Value::Ints(v) | Value::Enums(v) => v.iter().all(Element::is_nil),
            Value::Bools(v) => v.iter().all(Element::is_nil),
            Value::FloatsOrPercents(v) => v.iter().all(Element::is_nil),
            _ => false,
        }
    }

    /// `is_nil(idx)`
    pub fn is_nil_at(&self, i: usize) -> bool {
        match &self.value {
            Value::Floats(v) | Value::Percents(v) => v.is_empty() || get_at(v, i).is_nil(),
            Value::Ints(v) | Value::Enums(v) => v.is_empty() || get_at(v, i).is_nil(),
            Value::Bools(v) => v.is_empty() || get_at(v, i).is_nil(),
            Value::FloatsOrPercents(v) => v.is_empty() || get_at(v, i).is_nil(),
            _ => false,
        }
    }

    /// `operator==(const ConfigOption&)`. Upstream throws for different types.
    pub fn equals(&self, rhs: &ConfigOption) -> Result<bool, ConfigError> {
        if self.option_type() != rhs.option_type() {
            return Err(ConfigError::Configuration("ConfigOption: Comparing incompatible types".into()));
        }
        let nullable_eq = |a: &[f64], b: &[f64]| {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.is_nan() && y.is_nan()) || is_approx(*x, *y))
        };
        Ok(match (&self.value, &rhs.value) {
            (Value::Float(a), Value::Float(b)) | (Value::Percent(a), Value::Percent(b)) => is_approx(*a, *b),
            (Value::FloatOrPercent(a), Value::FloatOrPercent(b)) => a == b,
            (Value::Int(a), Value::Int(b)) | (Value::Enum(a), Value::Enum(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::String(a), Value::String(b)) => a == b,
            (Value::Point(a), Value::Point(b)) => a == b,
            (Value::Point3(a), Value::Point3(b)) => a == b,
            (Value::Floats(a), Value::Floats(b)) | (Value::Percents(a), Value::Percents(b)) if self.nullable => {
                nullable_eq(a, b)
            }
            (Value::FloatsOrPercents(a), Value::FloatsOrPercents(b)) if self.nullable => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.value.is_nan() && y.value.is_nan()) || x == y)
            }
            (a, b) => both_vectors!(a, b, x, y => same_all(x, y), _ => false),
        })
    }

    /// `overriden_by`: whether applying `rhs` would change this option.
    pub fn overridden_by(&self, rhs: &ConfigOption) -> Result<bool, ConfigError> {
        if !self.is_vector() {
            return self.equals(rhs).map(|e| !e);
        }
        if self.nullable {
            return Err(ConfigError::Configuration("Cannot override a nullable ConfigOption.".into()));
        }
        both_vectors!(&self.value, &rhs.value, a, b => Ok(if rhs.nullable {
            b.iter().enumerate().any(|(i, v)| !v.is_nil() && a.get(i).is_none_or(|x| !x.same(v)))
        } else {
            !same_all(a, b)
        }), _ => Err(ConfigError::Configuration(
            "ConfigOptionVector.overriden_by() applied to different types.".into(),
        )))
    }

    /// `apply_override`: applies the non-nil values of `rhs`; other slots take
    /// the value named by `default_index` (0-based).
    pub fn apply_override(&mut self, rhs: &ConfigOption, default_index: &[i32]) -> Result<bool, ConfigError> {
        if !self.is_vector() {
            // Upstream assigns through the base class here, which reports the
            // change but copies nothing. Only vectors are ever overridden.
            return Ok(!self.equals(rhs)?);
        }
        if self.nullable {
            return Err(ConfigError::Configuration("Cannot override a nullable ConfigOption.".into()));
        }
        both_vectors!(&mut self.value, &rhs.value, a, b => {
            if !rhs.nullable {
                if same_all(a, b) {
                    return Ok(false);
                }
                *a = b.clone();
                return Ok(true);
            }
            if a.is_empty() || b.is_empty() {
                return Ok(false);
            }
            let old = a.clone();
            let mut modified = false;
            *a = b
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    if !v.is_nil() {
                        modified = true;
                        return v.clone();
                    }
                    default_index
                        .get(i)
                        .and_then(|d| usize::try_from(*d).ok())
                        .and_then(|d| old.get(d))
                        .unwrap_or(&old[i.min(old.len() - 1)])
                        .clone()
                })
                .collect();
            Ok(modified)
        }, _ => Err(ConfigError::Configuration(
            "ConfigOptionVector.apply_override() applied to different types.".into(),
        )))
    }

    fn enum_text(&self, v: i32) -> &'static str {
        self.enum_map.and_then(|m| m.name(v)).unwrap_or("")
    }

    /// `vserialize`: every element as text.
    pub fn serialize_items(&self) -> Result<Vec<String>, ConfigError> {
        let nil = || {
            if self.nullable {
                Ok("nil".to_string())
            } else {
                Err(ConfigError::Configuration("Serializing NaN".into()))
            }
        };
        let float = |v: f64, suffix: &str| {
            if v.is_nan() {
                nil()
            } else if v.is_finite() {
                Ok(ostream_f64(v) + suffix)
            } else {
                Err(ConfigError::Configuration("Serializing invalid number".into()))
            }
        };
        match &self.value {
            Value::Floats(v) => v.iter().map(|v| float(*v, "")).collect(),
            Value::Percents(v) => v.iter().map(|v| float(*v, "%")).collect(),
            Value::FloatsOrPercents(v) => v.iter().map(|v| float(v.value, if v.percent { "%" } else { "" })).collect(),
            Value::Ints(v) => v.iter().map(|v| if v.is_nil() { nil() } else { Ok(v.to_string()) }).collect(),
            Value::Enums(v) => {
                v.iter().map(|v| if v.is_nil() { nil() } else { Ok(self.enum_text(*v).to_string()) }).collect()
            }
            Value::Bools(v) => v
                .iter()
                .map(|v| if v.is_nil() { nil() } else { Ok(if *v != 0 { "1" } else { "0" }.to_string()) })
                .collect(),
            Value::Strings(v) => Ok(v.clone()),
            Value::Points(v) => Ok(v.iter().map(point_text).collect()),
            Value::PointsGroups(v) => {
                Ok(v.iter().map(|g| g.iter().map(point_text).collect::<Vec<_>>().join(",")).collect())
            }
            Value::IntsGroups(v) => {
                Ok(v.iter().map(|g| g.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")).collect())
            }
            _ => Ok(vec![self.serialize()?]),
        }
    }

    /// `serialize`: the text form used in G-code and INI files.
    pub fn serialize(&self) -> Result<String, ConfigError> {
        let coords = |v: &[f64]| v.iter().map(|c| ostream_f64(*c)).collect::<Vec<_>>().join(",");
        Ok(match &self.value {
            Value::Float(v) => ostream_f64(*v),
            Value::Int(v) => v.to_string(),
            Value::String(v) => escape::escape_string(v),
            Value::Percent(v) => ostream_f64(*v) + "%",
            Value::FloatOrPercent(v) => ostream_f64(v.value) + if v.percent { "%" } else { "" },
            Value::Point(v) => coords(v),
            Value::Point3(v) => coords(v),
            Value::Bool(v) => if *v { "1" } else { "0" }.into(),
            Value::Enum(v) => self.enum_text(*v).into(),
            Value::Strings(v) => escape::escape_strings(v),
            Value::PointsGroups(_) | Value::IntsGroups(_) => self.serialize_items()?.join("#"),
            _ => self.serialize_items()?.join(","),
        })
    }

    /// `deserialize`: `Ok(false)` rejects the text, `Err` is upstream's
    /// exception for "nil" in an option that has no nil.
    pub fn deserialize(&mut self, s: &str, append: bool) -> Result<bool, ConfigError> {
        self.deserialize_with(s, append, BoolSubstitution::Disabled).map(|r| r == Deserialized::Loaded)
    }

    pub fn deserialize_with(
        &mut self,
        s: &str,
        append: bool,
        substitution: BoolSubstitution,
    ) -> Result<Deserialized, ConfigError> {
        let nullable = self.nullable;
        let is_nil = |item: &str| {
            if item != "nil" {
                Ok(false)
            } else if nullable {
                Ok(true)
            } else {
                Err(ConfigError::Configuration("Deserializing nil into a non-nullable object".into()))
            }
        };
        if !append && !matches!(self.value, Value::Points(_)) {
            self.clear();
        }
        let enum_map = self.enum_map;
        let ok = match &mut self.value {
            Value::Float(v) | Value::Percent(v) => {
                let e = stream_f64(s);
                if e.ok {
                    *v = e.value;
                }
                e.ok
            }
            Value::FloatOrPercent(v) => {
                let e = stream_f64(s);
                if e.ok {
                    *v = FloatOrPercent::new(e.value, s.contains('%'));
                }
                e.ok
            }
            Value::Int(v) => {
                let e = stream_i32(s);
                if e.ok {
                    *v = e.value;
                }
                e.ok
            }
            Value::String(v) => match escape::unescape_string(s) {
                Some(t) => {
                    *v = t;
                    true
                }
                None => false,
            },
            Value::Bool(v) => match getline_split(s, ',').next().map(trim) {
                Some("1") => {
                    *v = true;
                    true
                }
                Some("0") => {
                    *v = false;
                    true
                }
                _ => false,
            },
            Value::Enum(v) => match enum_map.and_then(|m| m.value(s)) {
                Some(n) => {
                    *v = n;
                    true
                }
                None => false,
            },
            Value::Point(v) => match scan_numbers::<2>(s, b',').or_else(|| scan_numbers::<2>(s, b'x')) {
                Some(p) => {
                    *v = p;
                    true
                }
                None => false,
            },
            Value::Point3(v) => match scan_numbers::<3>(s, b',').or_else(|| scan_numbers::<3>(s, b'x')) {
                Some(p) => {
                    *v = p;
                    true
                }
                None => false,
            },
            Value::Floats(v) | Value::Percents(v) => {
                if s.is_empty() {
                    v.push(0.0);
                }
                for item in getline_split(s, ',').map(trim) {
                    v.push(if is_nil(item)? { f64::NAN } else { stream_f64(item).value });
                }
                true
            }
            Value::FloatsOrPercents(v) => {
                for item in getline_split(s, ',').map(trim) {
                    v.push(if is_nil(item)? {
                        FloatOrPercent::new(f64::NAN, false)
                    } else {
                        FloatOrPercent::new(stream_f64(item).value, item.contains('%'))
                    });
                }
                true
            }
            Value::Ints(v) => {
                for item in getline_split(s, ',').map(trim) {
                    v.push(if is_nil(item)? { NIL_INT } else { stream_i32(item).value });
                }
                true
            }
            Value::Enums(v) => {
                for item in getline_split(s, ',').map(trim) {
                    if is_nil(item)? {
                        v.push(NIL_INT);
                    } else if let Some(n) = enum_map.and_then(|m| m.value(item)) {
                        v.push(n);
                    } else {
                        return Ok(Deserialized::Failed);
                    }
                }
                true
            }
            Value::Bools(v) => {
                let mut substituted = false;
                for item in getline_split(s, ',').map(trim) {
                    v.push(if is_nil(item)? {
                        NIL_BOOL
                    } else if item == "1" {
                        1
                    } else if item == "0" {
                        0
                    } else if substitution != BoolSubstitution::Disabled && looks_like_enum_value(item) {
                        substituted = true;
                        u8::from(looks_like_true(item) || substitution == BoolSubstitution::DefaultsToTrue)
                    } else {
                        return Ok(Deserialized::Failed);
                    });
                }
                if substituted {
                    return Ok(Deserialized::Substituted);
                }
                true
            }
            Value::Strings(v) => escape::unescape_strings(s, v),
            Value::Points(v) => {
                if s.contains(['|', ';']) || s.contains("..") {
                    return Ok(Deserialized::Failed);
                }
                if !append {
                    v.clear();
                }
                v.extend(parse_points(s));
                true
            }
            Value::PointsGroups(v) => {
                v.extend(getline_split(s, '#').map(parse_points));
                true
            }
            Value::IntsGroups(v) => {
                v.extend(
                    getline_split(s, '#')
                        .map(|g| getline_split(g, ',').map(|i| stream_i32(i).value).collect::<Vec<_>>()),
                );
                true
            }
        };
        Ok(if ok { Deserialized::Loaded } else { Deserialized::Failed })
    }
}

impl ConfigOption {
    /// Config.hpp replaces a slice using absolute restore indices and pads rhs in place.
    pub fn set_with_restore_2(
        &mut self,
        rhs: &mut Self,
        indices: &[i32],
        start: usize,
        len: usize,
        skip_error: bool,
    ) -> Result<(), ConfigError> {
        let err = self.mismatch("ConfigOptionVector::set_with_restore_2()");
        both_vectors!(&mut self.value, &mut rhs.value, a, b => {
            if start > a.len() {
                return Err(ConfigError::Configuration("ConfigOptionVector::set_with_restore_2(): invalid size found".into()));
            }
            let backup = a.clone();
            a.drain(start..start.saturating_add(len).min(a.len()));
            if b.len() != indices.len() {
                if !skip_error || b.is_empty() {
                    return Err(ConfigError::Configuration(
                        "ConfigOptionVector::set_with_restore_2(): Assigning from an vector with invalid restore_index size".into(),
                    ));
                }
                b.resize(indices.len(), b[0].clone());
            }
            let restored = indices.iter().zip(b.iter()).map(|(&i, v)| backup.get(i as usize).unwrap_or(v).clone());
            a.splice(start..start, restored);
            Ok(())
        }, _ => Err(err))
    }
}
