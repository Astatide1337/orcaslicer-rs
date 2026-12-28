use super::*;
use crate::{FloatOrPercent, keys::FILAMENT_EXTRUDER_OVERRIDE_KEYS, option::get_at};

impl Parser<'_> {
    fn system(&self, k: &str) -> Option<&ConfigOption> {
        self.overrides
            .and_then(|c| c.get(k))
            .or_else(|| self.owner.config.get(k))
            .or_else(|| self.owner.external.get(k))
    }
    pub(super) fn find(&self, k: &str) -> Option<&ConfigOption> {
        self.system(k)
            .or_else(|| self.outputs.as_ref()?.get(k))
            .or_else(|| self.context.as_ref()?.globals.get(k))
            .or_else(|| self.local.get(k))
    }
    pub(super) fn index(&mut self) -> Result<usize> {
        let x = self.expr(5)?;
        self.expect("]")?;
        if self.skip {
            return Ok(0);
        }
        match x.v {
            V::Int(i) => Ok(i.max(0) as usize),
            _ => Err(self.err(x.pos, "Non-integer index is not allowed to address a vector variable.")),
        }
    }
    pub(super) fn legacy(&mut self) -> Result<String> {
        self.ws();
        let pos = self.i;
        let name = self.name();
        if name.is_empty() {
            return Err(self.syntax("Expecting a legacy variable expansion format"));
        }
        let other = if self.take("[") {
            let key = self.name();
            self.expect("]")?;
            Some(key)
        } else {
            None
        };
        self.expect("]")?;
        if self.skip && !self.check {
            return Ok(String::new());
        }
        let missing = || {
            self.err(
                pos,
                if self.skip { "Variable does not exist (in an inactive branch)" } else { "Variable does not exist" },
            )
        };
        let mut i = self.extruder;
        let opt = if let Some(key) = other {
            let v = self.system(name).or_else(|| self.system(name.strip_suffix('_')?)).ok_or_else(missing)?;
            if !v.is_vector() {
                return Err(self.err(pos, "Trying to index a scalar variable"));
            }
            let V::Int(n) = self.system(key).ok_or_else(missing)?.value else {
                return Err(self.err(pos, "Indexing variable has to be integer"));
            };
            if n < 0 && !self.skip {
                return Err(self.err(pos, "Negative vector index"));
            }
            i = n as usize;
            v
        } else if let Some(v) = self.system(name) {
            v
        } else if let Some((key, suffix)) = name.rsplit_once('_') {
            let v = self.system(key).ok_or_else(missing)?;
            if !v.is_vector() {
                return Err(self.err(pos, "Trying to index a scalar variable"));
            }
            i = if suffix.is_empty() {
                0
            } else {
                suffix.parse().map_err(|_| self.err(pos + 1, "Invalid vector index"))?
            };
            v
        } else {
            return Err(missing());
        };
        if self.skip {
            return Ok(String::new());
        }
        if let Some(len) = opt.len() {
            if len == 0 {
                return Err(self.err(pos, EMPTY));
            }
            if i >= len {
                i = 0
            }
            if opt.is_nil_at(i) {
                return Err(self.err(pos, NIL));
            }
            Ok(opt.serialize_items().map_err(|e| e.to_string())?[i].clone())
        } else {
            opt.serialize().map_err(|e| e.to_string())
        }
    }
    fn physical(&self, key: &str) -> usize {
        if FILAMENT_EXTRUDER_OVERRIDE_KEYS.contains(&format!("filament_{key}").as_str()) {
            return self.extruder;
        }
        self.owner
            .external
            .ints("filament_map")
            .and_then(|v| v.get(self.extruder))
            .filter(|&&n| n > 0)
            .map_or(self.extruder, |n| (*n - 1) as usize)
    }
    pub(super) fn read(&self, key: &str, pos: usize, index: Option<usize>, op: &str) -> Result<V> {
        let option = self.find(key);
        if self.skip {
            if self.check
                && option.is_none()
                && !self.inactive.contains(key)
                && !self.context.as_ref().is_some_and(|c| c.inactive.contains(key))
            {
                return Err(self.err(pos, "Not a variable name (in an inactive branch)"));
            }
            return Ok(V::Int(0));
        }
        let o = option.ok_or_else(|| self.err(pos, "Not a variable name"))?;
        if matches!(op, "size" | "empty") {
            let n = o
                .len()
                .filter(|_| index.is_none())
                .ok_or_else(|| self.err(pos, &format!("parameter of {op}() is not a vector variable")))?;
            return Ok(if op == "size" { V::Int(n as i32) } else { V::Bool(n == 0) });
        }
        let mut i = index.unwrap_or_else(|| self.physical(key));
        if let Some(n) = o.len() {
            if index.is_none() && (op == "is_nil" || !matches!(o.value, V::Floats(_) | V::FloatsOrPercents(_))) {
                return Err(self.err(pos, VECTOR));
            }
            if n == 0 {
                return Err(self.err(pos, EMPTY));
            }
            if i >= n {
                i = 0
            }
            if op == "is_nil" {
                return Ok(V::Bool(o.is_nil_at(i)));
            }
            if index.is_some() && o.is_nil_at(i) {
                return Err(self.err(pos, NIL));
            }
        } else if op == "is_nil" {
            return Ok(V::Bool(o.is_nil()));
        }
        Ok(match &o.value {
            V::FloatOrPercent(v) => V::Float(self.absolute(key, *v, i, pos)?),
            V::FloatsOrPercents(v) => V::Float(self.absolute(key, v[i], i, pos)?),
            V::Float(f) | V::Percent(f) => V::Float(*f),
            V::Floats(v) | V::Percents(v) => V::Float(v[i]),
            V::Ints(v) | V::Enums(v) => V::Int(v[i]),
            V::Bools(v) => V::Bool(v[i] != 0),
            V::Strings(v) => V::String(v[i].clone()),
            V::Points(v) => V::String(format!("[{}, {}]", ostream_f64(v[i][0]), ostream_f64(v[i][1]))),
            V::Point(_) | V::Enum(_) => V::String(o.serialize().map_err(|e| e.to_string())?),
            V::String(_) | V::Int(_) | V::Bool(_) => o.value.clone(),
            _ => {
                return Err(self.err(
                    pos,
                    if o.is_vector() { "Unsupported vector variable type" } else { "Unsupported scalar variable type" },
                ));
            }
        })
    }
    fn absolute(&self, key: &str, f: FloatOrPercent, i: usize, pos: usize) -> Result<f64> {
        let fail = || self.err(pos, "FloatOrPercent variable failed to resolve the \"ratio_over\" dependencies");
        if key.ends_with("line_width") {
            let Some(V::Floats(d)) = self.system("nozzle_diameter").map(|o| &o.value) else { return Err(fail()) };
            if d.is_empty() {
                return Err(fail());
            }
            let nozzle = *get_at(d, self.extruder) as f32;
            if f.value != 0. {
                return Ok(f.abs_value(nozzle.into()));
            }
            let fallback = if key == "bridge_line_width" { "internal_solid_infill_line_width" } else { "line_width" };
            if key != fallback
                && let Some(V::FloatOrPercent(parent)) = self.system(fallback).map(|o| &o.value)
                && (parent.value != 0. || key == "bridge_line_width")
            {
                return self.absolute(fallback, *parent, i, pos);
            }
            return Ok(if matches!(key, "support_line_width" | "top_surface_line_width") {
                nozzle
            } else {
                nozzle * 1.125
            } as f64);
        }
        if !f.percent {
            return Ok(f.value);
        }
        let mut k = key;
        let mut value = f.value * 0.01;
        for _ in 0..64 {
            k = crate::defs::PRINT_CONFIG.get(k).ok_or_else(fail)?.ratio_over;
            match &self.system(k).ok_or_else(fail)?.value {
                V::Float(n) => return Ok(value * n),
                V::Floats(v) if !v.is_empty() => return Ok(value * get_at(v, i)),
                V::FloatOrPercent(n) => {
                    if k.ends_with("line_width") {
                        return Ok(value * self.absolute(k, *n, i, pos)?);
                    }
                    value *= n.value;
                    if !n.percent {
                        return Ok(value);
                    }
                    value *= 0.01;
                }
                V::FloatsOrPercents(v) if !v.is_empty() => {
                    let n = get_at(v, i);
                    if !n.percent {
                        return Ok(value * n.value);
                    }
                    value *= n.value * 0.01
                }
                _ => return Err(fail()),
            }
        }
        Err(fail())
    }
}
impl Parser<'_> {
    pub(super) fn assign(&mut self, k: &str, pos: usize, scope: Option<bool>, index: Option<usize>) -> Result<()> {
        let global = self.context.as_ref().is_some_and(|c| c.globals.has(k));
        let output = self.outputs.as_ref().is_some_and(|c| c.has(k));
        if self.skip {
            if self.check {
                match scope {
                    Some(true) => {
                        if let Some(c) = &mut self.context {
                            c.inactive.insert(k.into());
                        }
                    }
                    Some(false) => {
                        self.inactive.insert(k.into());
                    }
                    None => {
                        self.read(k, pos, index, "")?;
                    }
                }
            }
        } else if let Some(g) = scope {
            if self.system(k).is_some() {
                return Err(self.err(pos, "Symbol is already defined in read-only system dictionary"));
            }
            if output {
                return Err(self.err(pos, "Symbol is already defined as system output variable"));
            }
            if g && self.context.is_none() {
                return Err(self.err(pos, "Global variables are not available in this context"));
            }
            if g && self.local.has(k) {
                return Err(self.err(pos, "Variable name already defined in local scope"));
            }
            if !g && global {
                return Err(self.err(pos, "Variable name already defined in global scope"));
            }
        } else if self.find(k).is_none() {
            return Err(self.err(pos, "Not a variable name"));
        }
        self.ws();
        let rhs = self.i;
        let old = self.find(k).cloned();
        let value = if self.take("(") {
            let mut items = Vec::new();
            if !self.take(")") {
                loop {
                    items.push(self.expr(0)?);
                    if !self.take(",") {
                        break;
                    }
                }
                self.expect(")")?
            }
            if self.skip {
                return Ok(());
            }
            if let Some(o) = &old
                && !o.is_vector()
                && let [single] = items.as_slice()
            {
                self.cast(&o.value, single)?
            } else {
                self.vector(old.as_ref(), &items, pos)?
            }
        } else if self.take("repeat") {
            self.expect("(")?;
            let n = self.expr(5)?;
            self.expect(",")?;
            let x = self.expr(0)?;
            self.expect(")")?;
            if self.skip {
                return Ok(());
            }
            let V::Int(count) = n.v else {
                return Err(self.err(n.pos, "Expected number of elements to fill a vector with."));
            };
            if count < 0 {
                return Err(self.err(n.pos, "Negative number of elements specified."));
            }
            let mut o = ConfigOption::from(self.vector(old.as_ref(), &[x], pos)?);
            o.resize(count as usize, None).map_err(|e| e.to_string())?;
            o.value
        } else {
            let src = self.name();
            self.ws();
            if !self.skip
                && index.is_none()
                && old.as_ref().is_none_or(ConfigOption::is_vector)
                && let Some(o) = self.find(src)
                && (old.is_some() || (o.is_vector() && !self.rest().starts_with('[')))
            {
                if !o.is_vector() || self.rest().starts_with('[') {
                    return Err(self.err(pos, "Cannot assign scalar to a vector"));
                }
                if o.nullable && o.is_nil() {
                    return Err(self.err(
                        rhs,
                        "Some elements of the right hand side vector variable of optional values are undefined (nil)",
                    ));
                }
                if let Some(target) = old {
                    if target.option_type() != o.option_type() {
                        let kind = match target.value {
                            V::Ints(_) => "an int",
                            V::Floats(_) => "a float",
                            V::Strings(_) => "a string",
                            V::Bools(_) => "a bool",
                            _ => {
                                return Err(
                                    self.err(pos, "Left hand side / right hand side vectors are not compatible.")
                                );
                            }
                        };
                        return Err(self
                            .err(pos, &format!("Left hand side is {kind} vector, while the right hand side is not.")));
                    }
                    o.value.clone()
                } else {
                    match &o.value {
                        V::Ints(_) | V::Floats(_) | V::Bools(_) | V::Strings(_) => o.value.clone(),
                        V::Percents(v) => V::Floats(v.clone()),
                        _ => return Err(self.err(rhs, "Duplicating this type of vector variable is not supported")),
                    }
                }
            } else {
                self.i = rhs;
                let x = self.expr(0)?;
                if self.skip {
                    return Ok(());
                }
                if let Some(mut o) = old {
                    if let Some(n) = o.len() {
                        let Some(i) = index else {
                            return Err(self.err(
                                if scope.is_some() { rhs } else { pos },
                                if scope.is_some() {
                                    "Cannot assign a scalar value to a vector variable."
                                } else {
                                    "Referencing an output vector variable when scalar is expected"
                                },
                            ));
                        };
                        if i >= n {
                            return Err(self.err(pos, if n == 0 { EMPTY } else { "Index out of range" }));
                        }
                        let val = self.cast(&o.value, &x)?;
                        o.set_at(&val.into(), i, 0).map_err(|e| e.to_string())?;
                        o.value
                    } else {
                        self.cast(&o.value, &x)?
                    }
                } else {
                    x.v
                }
            }
        };
        if self.system(k).is_some() {
            return Err(self.err(pos, "Cannot modify a read-only variable"));
        }
        if output {
            self.outputs.as_mut().unwrap().insert(k, value)
        } else if scope.unwrap_or(global) {
            self.context.as_mut().unwrap().globals.insert(k, value)
        } else {
            self.local.insert(k, value)
        }
        Ok(())
    }
    fn cast(&self, to: &V, x: &Expr) -> Result<V> {
        let num = || self.number(x, "Right side is not a numeric expression");
        Ok(match to {
            V::Int(_) | V::Ints(_) => V::Int(num()? as i32),
            V::Float(_) | V::Floats(_) => V::Float(num()?),
            V::String(_) | V::Strings(_) => V::String(x.text()),
            V::Bool(_) | V::Bools(_) => {
                if let V::Bool(b) = x.v {
                    V::Bool(b)
                } else {
                    return Err(self.err(x.pos, "Right side is not a boolean expression"));
                }
            }
            _ => return Err(self.err(x.pos, "Unsupported output scalar variable type")),
        })
    }
    fn vector(&self, old: Option<&ConfigOption>, items: &[Expr], pos: usize) -> Result<V> {
        let mut v = if let Some(o) = old {
            if !o.is_vector() {
                return Err(self.err(pos, "Cannot assign a vector value to a scalar variable."));
            }
            let mut o = o.clone();
            o.clear();
            o
        } else {
            if items.is_empty() {
                return Err(self.err(
                    pos,
                    "Cannot create vector variable from an empty initializer list, because its type cannot be deduced.",
                ));
            }
            let typ = if items.iter().any(|x| matches!(x.v, V::String(_))) {
                V::Strings(vec![])
            } else if items.iter().any(|x| matches!(x.v, V::Bool(_))) {
                if items.iter().any(|x| x.num().is_some()) {
                    return Err(self.err(items[0].pos, "Right side is not valid: Mixing numeric and boolean types."));
                }
                V::Bools(vec![])
            } else if items.iter().any(|x| matches!(x.v, V::Float(_))) {
                V::Floats(vec![])
            } else {
                V::Ints(vec![])
            };
            typ.into()
        };
        for (i, x) in items.iter().enumerate() {
            let val = self.cast(&v.value, x)?;
            v.set_at(&val.into(), i, 0).map_err(|e| e.to_string())?
        }
        Ok(v.value)
    }
}
