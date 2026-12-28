//! Looking up, reading, declaring and assigning variables.
use super::{Parser, Result, value::*};
use crate::{
    ConfigOption, FloatOrPercent, Value as V, cxx::ostream_f64, keys::FILAMENT_EXTRUDER_OVERRIDE_KEYS, option::get_at,
};

/// A variable named in the text. `name` is empty in a branch that is not taken.
#[derive(Clone, Copy)]
pub(super) struct Reference<'a> {
    pub name: &'a str,
    pub index: Option<usize>,
    pub pos: usize,
}
/// The right hand side of an assignment to a vector.
pub(super) enum Vector {
    List(Vec<Expr>),
    Repeat(Expr, Expr),
}

const VECTOR: &str = "Referencing a vector variable when scalar is expected";
const EMPTY: &str = "Indexing an empty vector variable";
const NIL: &str = "Trying to reference an undefined (nil) element of vector of optional values";
const NIL_SCALAR: &str = "Trying to reference an undefined (nil) optional variable";
const NOT_NUMERIC: &str = "Right side is not a numeric expression";
const NOT_BOOLEAN: &str = "Right side is not a boolean expression";
const VECTOR_TO_SCALAR: &str = "Cannot assign a vector value to a scalar variable.";

impl<'a> Parser<'a> {
    /// The settings and variables given by the caller, which are read-only.
    fn system(&self, k: &str) -> Option<&ConfigOption> {
        self.overrides
            .and_then(|c| c.get(k))
            .or_else(|| self.config.get(k))
            .or_else(|| self.external.and_then(|c| c.get(k)))
    }
    pub(super) fn find(&self, k: &str) -> Option<&ConfigOption> {
        self.system(k)
            .or_else(|| self.outputs.as_ref()?.get(k))
            .or_else(|| self.context.as_ref()?.globals.get(k))
            .or_else(|| self.local.get(k))
    }
    /// A variable the expressions may write.
    fn writable(&mut self, x: Reference) -> Result<&mut ConfigOption> {
        if self.system(x.name).is_some() {
            return self.fail(x.pos, "Cannot modify a read-only variable");
        }
        Ok(if self.outputs.as_ref().is_some_and(|c| c.has(x.name)) {
            self.outputs.as_mut().and_then(|c| c.get_mut(x.name))
        } else if self.context.as_ref().is_some_and(|c| c.globals.has(x.name)) {
            self.context.as_mut().and_then(|c| c.globals.get_mut(x.name))
        } else {
            self.local.get_mut(x.name)
        }
        .expect("the name was resolved while parsing"))
    }
    fn declared(&self, x: Reference) -> &ConfigOption {
        self.find(x.name).expect("the name was resolved while parsing")
    }

    /// Checks that the name exists.
    pub(super) fn resolve(&self, name: &'a str, pos: usize) -> Result<Reference<'a>> {
        let known = || self.find(name).is_some();
        if !self.skipping() {
            if !known() {
                return self.fail(pos, "Not a variable name");
            }
            return Ok(Reference { name, index: None, pos });
        }
        if self.check_inactive
            && !known()
            && !self.inactive.contains(name)
            && !self.context.as_ref().is_some_and(|c| c.inactive.contains(name))
        {
            return self.fail(pos, "Not a variable name (in an inactive branch)");
        }
        Ok(Reference { name: "", index: None, pos })
    }
    /// `name[i]`. The index of a scalar is ignored.
    pub(super) fn indexed(&self, x: Reference<'a>, index: i32) -> Reference<'a> {
        let index = (!x.name.is_empty() && self.declared(x).is_vector()).then_some(index.max(0) as usize);
        Reference { index, ..x }
    }
    pub(super) fn is_whole_vector(&self, x: Reference) -> bool {
        !x.name.is_empty() && x.index.is_none() && self.declared(x).is_vector()
    }

    pub(super) fn mark_deferred(&self, mut x: Expr) -> Expr {
        if let Val::Text(s) = &x.v {
            x.deferred = match self.tags.iter().find(|&t| s.contains('@') && s.contains(t)) {
                Some(tag) if s == tag => Deferred::Value,
                Some(_) => Deferred::Within,
                None => Deferred::No,
            }
        }
        x
    }
    pub(super) fn read(&self, x: Reference) -> Result<Expr> {
        if self.skipping() {
            return Ok(Expr::new(Val::Empty, x.pos));
        }
        let o = self.declared(x);
        let v = if let Some(len) = o.len() {
            if len == 0 {
                return self.fail(x.pos, EMPTY);
            }
            match x.index {
                Some(i) => {
                    let i = if i < len { i } else { 0 };
                    if o.is_nil_at(i) {
                        return self.fail(x.pos, NIL);
                    }
                    self.element(o, x, i)?
                }
                None if matches!(o.value, V::Floats(_) | V::FloatsOrPercents(_)) => {
                    let i = self.position_in(x.name);
                    self.element(o, x, if i < len { i } else { 0 })?
                }
                None => return self.fail(x.pos, VECTOR),
            }
        } else {
            if o.is_nil() {
                return self.fail(x.pos, NIL_SCALAR);
            }
            match &o.value {
                V::Float(f) | V::Percent(f) => Val::Float(*f),
                V::FloatOrPercent(v) => Val::Float(self.absolute(x.name, *v, None, x.pos)?),
                V::Int(i) => Val::Int(*i),
                V::Bool(b) => Val::Bool(*b),
                V::String(s) => Val::Text(s.clone()),
                V::Point(_) | V::Enum(_) => Val::Text(o.serialize().map_err(|e| e.to_string())?),
                _ => return self.fail(x.pos, "Unsupported scalar variable type"),
            }
        };
        Ok(self.mark_deferred(Expr::new(v, x.pos)))
    }
    fn element(&self, o: &ConfigOption, x: Reference, i: usize) -> Result<Val> {
        Ok(match &o.value {
            V::Floats(v) | V::Percents(v) => Val::Float(v[i]),
            V::FloatsOrPercents(v) => Val::Float(self.absolute(x.name, v[i], Some(i), x.pos)?),
            V::Ints(v) | V::Enums(v) => Val::Int(v[i]),
            V::Bools(v) => Val::Bool(v[i] != 0),
            V::Strings(v) => Val::Text(v[i].clone()),
            V::Points(v) => Val::Text(format!("[{}, {}]", ostream_f64(v[i][0]), ostream_f64(v[i][1]))),
            _ => return self.fail(x.pos, "Unsupported vector variable type"),
        })
    }
    /// The element a vector of numbers stands for when no index is given: that of
    /// the filament, or of the nozzle the filament is mapped to.
    fn position_in(&self, key: &str) -> usize {
        if FILAMENT_EXTRUDER_OVERRIDE_KEYS.iter().any(|k| k.strip_prefix("filament_") == Some(key)) {
            return self.extruder;
        }
        self.external
            .and_then(|c| c.ints("filament_map"))
            .and_then(|v| v.get(self.extruder))
            .filter(|&&n| n > 0)
            .map_or(self.extruder, |n| (*n - 1) as usize)
    }
    /// Percentages are resolved against the setting they refer to. A vector's
    /// element `i` refers to the same element there, while a scalar passes over
    /// vectors on its way up.
    fn absolute(&self, key: &str, f: FloatOrPercent, i: Option<usize>, pos: usize) -> Result<f64> {
        if key.ends_with("line_width") {
            return self.line_width(key, f);
        }
        if !f.percent {
            return Ok(f.value);
        }
        let fail = || self.error(pos, "FloatOrPercent variable failed to resolve the \"ratio_over\" dependencies");
        let mut value = f.value * 0.01;
        let mut key = key;
        loop {
            key = crate::defs::PRINT_CONFIG.get(key).ok_or_else(fail)?.ratio_over;
            let parent = match (&self.system(key).ok_or_else(fail)?.value, i) {
                (V::Float(v), _) => return Ok(value * v),
                (V::FloatOrPercent(v), _) if key.ends_with("line_width") => {
                    return Ok(value * self.line_width(key, *v)?);
                }
                (V::FloatOrPercent(v), _) => *v,
                (V::Floats(v), Some(i)) if !v.is_empty() => return Ok(value * get_at(v, i)),
                (V::FloatsOrPercents(v), Some(i)) if !v.is_empty() => *get_at(v, i),
                _ => continue,
            };
            if !parent.percent {
                return Ok(value * parent.value);
            }
            // The order of these operations shows in the last digit.
            value = if i.is_some() && self.system(key).is_some_and(ConfigOption::is_vector) {
                value * (parent.value * 0.01)
            } else {
                value * parent.value * 0.01
            }
        }
    }
    /// `Flow::extrusion_width`. A width of zero stands for a default.
    fn line_width(&self, key: &str, f: FloatOrPercent) -> Result<f64> {
        let missing = |k: &str| format!("Failed to calculate line width of {key}. Cannot get value of \"{k}\".");
        let nozzle = match self.system("nozzle_diameter").map(|o| &o.value) {
            Some(V::Floats(d)) if !d.is_empty() => *get_at(d, self.extruder) as f32,
            _ => return Err(missing("nozzle_diameter")),
        };
        let width = |k: &str| match self.system(k).map(|o| &o.value) {
            Some(V::FloatOrPercent(v)) => Ok(*v),
            _ => Err(missing(k)),
        };
        if key == "bridge_line_width" {
            let v = f.abs_value(nozzle.into());
            const SOLID: &str = "internal_solid_infill_line_width";
            return if v > 0. { Ok(v) } else { self.line_width(SOLID, width(SOLID)?) };
        }
        let f = if f.value == 0. { width("line_width")? } else { f };
        if f.percent || f.value != 0. {
            return Ok(f.abs_value(nozzle.into()));
        }
        Ok(match key {
            "top_surface_line_width" | "support_line_width" => nozzle,
            "line_width"
            | "initial_layer_line_width"
            | "inner_wall_line_width"
            | "outer_wall_line_width"
            | "sparse_infill_line_width"
            | "internal_solid_infill_line_width" => 1.125 * nozzle,
            _ => return Err("opt_key_to_flow_role: invalid argument".into()),
        }
        .into())
    }

    pub(super) fn is_nil(&self, x: Reference) -> Result<Expr> {
        if self.skipping() {
            return Ok(Expr::new(Val::Empty, x.pos));
        }
        let o = self.declared(x);
        let nil = match (o.len(), x.index) {
            (None, _) => o.is_nil(),
            (_, None) => return self.fail(x.pos, VECTOR),
            (Some(0), _) => return self.fail(x.pos, EMPTY),
            (Some(n), Some(i)) => o.is_nil_at(if i < n { i } else { 0 }),
        };
        Ok(Expr::new(Val::Bool(nil), x.pos))
    }
    pub(super) fn size(&self, x: Reference, function: &str) -> Result<Expr> {
        if self.skipping() {
            return Ok(Expr::new(Val::Empty, x.pos));
        }
        let Some(n) = self.declared(x).len().filter(|_| x.index.is_none()) else {
            return self.fail(x.pos, &format!("parameter of {function}() is not a vector variable"));
        };
        Ok(Expr::new(if function == "size" { Val::Int(n as i32) } else { Val::Bool(n == 0) }, x.pos))
    }

    /// The name of a `local` or `global` statement. Tells whether it exists already.
    pub(super) fn declare(&mut self, name: &str, pos: usize, global: bool) -> Result<bool> {
        if self.skipping() {
            if self.check_inactive {
                match &mut self.context {
                    Some(c) if global => c.inactive.insert(name.into()),
                    _ => self.inactive.insert(name.into()),
                };
            }
            return Ok(false);
        }
        if self.system(name).is_some() {
            return self.fail(pos, "Symbol is already defined in read-only system dictionary");
        }
        if self.outputs.as_ref().is_some_and(|c| c.has(name)) {
            return self.fail(pos, "Symbol is already defined as system output variable");
        }
        let known = self.context.as_ref().is_some_and(|c| c.globals.has(name));
        if !global {
            if known {
                return self.fail(pos, "Variable name already defined in global scope");
            }
            return Ok(self.local.has(name));
        }
        if self.context.is_none() {
            return self.fail(pos, "Global variables are not available in this context");
        }
        if self.local.has(name) {
            return self.fail(pos, "Variable name already defined in local scope");
        }
        Ok(known)
    }
    pub(super) fn store(&mut self, name: &str, value: V, global: bool) {
        match &mut self.context {
            Some(c) if global => c.globals.insert(name, value),
            _ => self.local.insert(name, value),
        }
    }

    /// `x = value` for a scalar or an element of a vector.
    pub(super) fn assign_scalar(&mut self, x: Reference, value: &Expr) -> Result<()> {
        if self.skipping() {
            return Ok(());
        }
        self.writable(x)?;
        let o = self.declared(x);
        if let Some(n) = o.len() {
            let Some(i) = x.index else {
                return self.fail(x.pos, "Referencing an output vector variable when scalar is expected");
            };
            if n == 0 {
                return self.fail(x.pos, EMPTY);
            }
            if i >= n {
                return self.fail(x.pos, "Index out of range");
            }
            let v = self.cast(&o.value, value, "Unsupported output vector variable type", x.pos)?;
            return self.writable(x)?.set_at(&v.into(), i, 0).map_err(|e| e.to_string());
        }
        let v = self.cast(&o.value, value, "Unsupported output scalar variable type", x.pos)?;
        self.writable(x)?.value = v;
        Ok(())
    }
    /// Turns the value into the scalar type of `to`.
    fn cast(&self, to: &V, x: &Expr, unsupported: &str, pos: usize) -> Result<V> {
        let number = || self.numeric(x, NOT_NUMERIC);
        Ok(match to {
            V::Int(_) | V::Ints(_) => V::Int(truncate(number()?)),
            V::Float(_) | V::Floats(_) => V::Float(number()?),
            V::Percent(_) | V::Percents(_) => V::Percent(number()?),
            V::String(_) | V::Strings(_) => V::String(x.text()),
            V::Bool(_) | V::Bools(_) => match x.v {
                Val::Bool(b) => V::Bool(b),
                _ => return self.fail(x.pos, NOT_BOOLEAN),
            },
            _ => return self.fail(pos, unsupported),
        })
    }
    pub(super) fn assign_vector(&mut self, x: Reference, vector: &Vector) -> Result<()> {
        if self.skipping() {
            return Ok(());
        }
        self.writable(x)?;
        let o = self.declared(x);
        if !o.is_vector() {
            return match vector {
                Vector::List(items) if items.len() == 1 => self.assign_scalar(x, &items[0]),
                Vector::List(_) => self.fail(x.pos, VECTOR_TO_SCALAR),
                Vector::Repeat(_, value) => self.fail(value.pos, VECTOR_TO_SCALAR),
            };
        }
        if let Some(v) = self.filled(&o.value, vector)? {
            self.writable(x)?.value = v
        }
        Ok(())
    }
    /// A vector of the type of `like`. Other types cannot be filled.
    fn filled(&self, like: &V, vector: &Vector) -> Result<Option<V>> {
        let one;
        let (items, count) = match vector {
            Vector::List(items) => (&items[..], 1),
            Vector::Repeat(count, value) => {
                one = [value.clone()];
                (&one[..], self.count(count)?)
            }
        };
        fn all<T: Clone>(items: &[Expr], count: usize, f: impl Fn(&Expr) -> Result<T>) -> Result<Vec<T>> {
            // Every type is checked before the count matters.
            let values = items.iter().map(f).collect::<Result<Vec<T>>>()?;
            Ok(std::iter::repeat_n(values, count).flatten().collect())
        }
        Ok(Some(match like {
            V::Floats(_) => V::Floats(all(items, count, |x| self.numeric(x, NOT_NUMERIC))?),
            V::Ints(_) => V::Ints(all(items, count, |x| Ok(truncate(self.numeric(x, NOT_NUMERIC)?)))?),
            V::Strings(_) => V::Strings(all(items, count, |x| Ok(x.text()))?),
            V::Bools(_) => V::Bools(all(items, count, |x| match x.v {
                Val::Bool(b) => Ok(b.into()),
                _ => self.reject(x, NOT_BOOLEAN),
            })?),
            _ => return Ok(None),
        }))
    }
    fn count(&self, x: &Expr) -> Result<usize> {
        match x.v {
            Val::Int(n) if n < 0 => self.reject(x, "Negative number of elements specified."),
            Val::Int(n) => Ok(n as usize),
            _ => self.reject(x, "Expected number of elements to fill a vector with."),
        }
    }
    /// The value of a new vector. Its type follows from the items.
    pub(super) fn new_vector(&self, vector: &Vector, pos: usize) -> Result<V> {
        let items = match vector {
            Vector::List(items) => &items[..],
            Vector::Repeat(_, value) => std::slice::from_ref(value),
        };
        let any = |f: fn(&Val) -> bool| items.iter().any(|x| f(&x.v));
        let like = if items.is_empty() {
            return self.fail(
                pos,
                "Cannot create vector variable from an empty initializer list, because its type cannot be deduced.",
            );
        } else if any(|v| matches!(v, Val::Text(_))) {
            V::Strings(vec![])
        } else if any(|v| matches!(v, Val::Bool(_))) {
            if any(|v| matches!(v, Val::Int(_) | Val::Float(_))) {
                return self.fail(items[0].pos, "Right side is not valid: Mixing numeric and boolean types.");
            }
            V::Bools(vec![])
        } else if any(|v| matches!(v, Val::Float(_))) {
            V::Floats(vec![])
        } else {
            V::Ints(vec![])
        };
        Ok(self.filled(&like, vector)?.expect("a type that can be filled"))
    }
    /// The contents of `from` for the existing vector `x`.
    pub(super) fn copy_vector(&mut self, x: Reference, from: Reference) -> Result<()> {
        if self.skipping() {
            return Ok(());
        }
        self.writable(x)?;
        let (to, o) = (self.declared(x), self.declared(from));
        if from.index.is_some() || !o.is_vector() {
            return self.fail(x.pos, "Cannot assign scalar to a vector");
        }
        self.not_nil(o, from.pos)?;
        if to.option_type() != o.option_type() {
            let kind = match to.value {
                V::Floats(_) => "a float",
                V::Ints(_) => "an int",
                V::Strings(_) => "a string",
                V::Bools(_) => "a bool",
                _ => return self.fail(x.pos, "Left hand side / right hand side vectors are not compatible."),
            };
            return self.fail(x.pos, &format!("Left hand side is {kind} vector, while the right hand side is not."));
        }
        let value = o.value.clone();
        self.writable(x)?.value = value;
        Ok(())
    }
    /// A new variable's copy of the vector `from`, or none if that is no vector.
    pub(super) fn duplicate(&self, from: Reference) -> Result<Option<V>> {
        if !self.is_whole_vector(from) {
            return Ok(None);
        }
        let o = self.declared(from);
        self.not_nil(o, from.pos)?;
        Ok(Some(match &o.value {
            V::Ints(_) | V::Floats(_) | V::Bools(_) | V::Strings(_) => o.value.clone(),
            V::Percents(v) => V::Floats(v.clone()),
            _ => return self.fail(from.pos, "Duplicating this type of vector variable is not supported"),
        }))
    }
    fn not_nil(&self, o: &ConfigOption, pos: usize) -> Result<()> {
        if o.nullable && o.is_nil() {
            return self.fail(
                pos,
                "Some elements of the right hand side vector variable of optional values are undefined (nil)",
            );
        }
        Ok(())
    }

    /// `[name]` or `[name_index]`
    pub(super) fn legacy(&self, name: &str, pos: usize) -> Result<String> {
        if self.skipping() && !self.check_inactive {
            return Ok(String::new());
        }
        let mut i = self.extruder;
        let mut found = self.system(name);
        if found.is_none()
            && let Some((key, suffix)) = name.rsplit_once('_')
        {
            found = self.system(key);
            if let Some(o) = found {
                if !o.is_vector() {
                    return self.fail(pos, "Trying to index a scalar variable");
                }
                let digits = suffix.bytes().take_while(u8::is_ascii_digit).count();
                if digits < suffix.len() {
                    // Upstream takes the number in front of the wrong character for a position.
                    let n = suffix[..digits].parse().unwrap_or(0);
                    return self.fail((pos + 1 + n).min(self.s.len()), "Invalid vector index");
                }
                // Too large for strtol means the first element either way.
                i = if suffix.is_empty() { 0 } else { suffix.parse().unwrap_or(usize::MAX) }
            }
        }
        let Some(o) = found else { return self.fail(pos, self.missing()) };
        if self.skipping() {
            return Ok(String::new());
        }
        if o.is_vector() {
            return self.legacy_element(o, i, pos);
        }
        if o.is_nil() {
            return self.fail(pos, NIL_SCALAR);
        }
        o.serialize().map_err(|e| e.to_string())
    }
    /// `[name[index]]`
    pub(super) fn legacy_indexed(&self, name: &str, index: &str, pos: usize) -> Result<String> {
        if self.skipping() && !self.check_inactive {
            return Ok(String::new());
        }
        let Some(o) = self.system(name).or_else(|| self.system(name.strip_suffix('_')?)) else {
            return self.fail(pos, self.missing());
        };
        if !o.is_vector() {
            return self.fail(pos, "Trying to index a scalar variable");
        }
        let Some(index) = self.system(index) else { return self.fail(pos, self.missing()) };
        let V::Int(i) = index.value else { return self.fail(pos, "Indexing variable has to be integer") };
        if self.skipping() {
            return Ok(String::new());
        }
        if i < 0 && o.len() != Some(0) {
            return self.fail(pos, "Negative vector index");
        }
        self.legacy_element(o, i.max(0) as usize, pos)
    }
    fn legacy_element(&self, o: &ConfigOption, i: usize, pos: usize) -> Result<String> {
        let len = o.len().unwrap_or(0);
        if len == 0 {
            return self.fail(pos, EMPTY);
        }
        let i = if i < len { i } else { 0 };
        if o.is_nil_at(i) {
            return self.fail(pos, NIL);
        }
        Ok(o.serialize_items().map_err(|e| e.to_string())?.swap_remove(i))
    }
    fn missing(&self) -> &'static str {
        if self.skipping() { "Variable does not exist (in an inactive branch)" } else { "Variable does not exist" }
    }
}
