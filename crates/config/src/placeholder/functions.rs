use super::*;
impl Parser<'_> {
    pub(super) fn pattern(&mut self) -> Result<(String, usize)> {
        if !self.take("/") {
            return Err(self.syntax("Expecting a regular expression."));
        }
        let i = self.i - 1;
        Ok((self.quoted('/')?, i))
    }
    pub(super) fn regex(&self, pattern: &str, pos: usize, whole: bool) -> Result<Regex> {
        let p = if whole { format!(r"\A(?:{pattern})\z") } else { pattern.into() };
        fancy_regex::RegexBuilder::new(&p).dot_matches_new_line(true).build().map_err(|e| {
            use fancy_regex::{Error::ParseError, ParseError::{InvalidClass,UnclosedOpenParen}};
            let kind = if matches!(e,ParseError(_,InvalidClass)) {
                "Character set declaration starting with [ terminated prematurely - either no ] was found or the set had no content."
            } else if matches!(e,ParseError(_,UnclosedOpenParen)) {
                r"Unmatched marking parenthesis ( or \(."
            } else {
                return self.err(pos, &format!("Regular expression compilation failed: {e}"));
            };
            self.err(pos, &format!("Regular expression compilation failed: {kind}  The error occurred while parsing the regular expression: '{pattern}>>>HERE>>>'."))
        })
    }
    fn argument(&mut self) -> Result<Expr> {
        if self.rest().trim_start().starts_with([',', ')']) {
            return Err(self.syntax("Expecting a conditional expression."));
        }
        self.expr(0)
    }
    pub(super) fn function(&mut self, k: &str, pos: usize) -> Result<Expr> {
        self.expect("(")?;
        self.ws();
        let start = self.i;
        if matches!(k, "size" | "empty" | "is_nil") {
            let key = self.name();
            if key.is_empty() {
                return Err(self.syntax("Expecting tag variable reference"));
            }
            let i = if self.take("[") { Some(self.index()?) } else { None };
            self.expect(")")?;
            return Ok(Expr { v: self.read(key, start, i, k)?, pos: start });
        }
        if matches!(k, "one_of" | "interpolate_table") {
            let a = self.atom()?;
            let v = if k == "one_of" { V::Bool(self.one_of(&a)?) } else { V::Float(self.interpolate(&a)?) };
            self.expect(")")?;
            return Ok(Expr { v, pos });
        }
        let a = self.argument()?;
        let mut out = Expr { v: V::Int(0), pos: a.pos };
        if k == "regex_replace" {
            self.expect(",")?;
            let (p, i) = self.pattern()?;
            self.expect(",")?;
            let b = self.argument()?;
            self.expect(")")?;
            if !self.skip {
                self.ready(&a)?;
                let V::String(s) = &a.v else {
                    return Err(self.err(a.pos, "regex_replace() first parameter must be a string."));
                };
                out.v = V::String(
                    self.regex(&p, i, false)?
                        .try_replacen(s, 0, b.text().as_str())
                        .map_err(|e| self.err(i, &e.to_string()))?
                        .into_owned(),
                )
            }
        } else if matches!(k, "min" | "max" | "random" | "digits" | "zdigits") {
            self.expect(",")?;
            let b = self.argument()?;
            let digits = matches!(k, "digits" | "zdigits");
            let decimals = if digits && self.take(",") { Some(self.argument()?) } else { None };
            self.expect(")")?;
            if self.skip {
                return Ok(out);
            }
            let x = self.number(&a, "Not a numeric type.")?;
            if digits {
                let V::Int(w) = b.v else { return Err(self.err(b.pos, "digits: second parameter must be integer")) };
                let w = w.clamp(0, 64) as usize;
                let zero = k == "zdigits";
                out.v = V::String(if let Some(d) = decimals {
                    let V::Int(p) = d.v else { return Err(self.err(d.pos, "digits: third parameter must be integer")) };
                    let p = p.clamp(0, 64) as usize;
                    if zero { format!("{x:0w$.p$}") } else { format!("{x:w$.p$}") }
                } else {
                    let n = x.round() as i32;
                    if zero { format!("{n:0w$}") } else { format!("{n:w$}") }
                })
            } else {
                let y = self.number(&b, "Not a numeric type.")?;
                let ints = matches!(a.v, V::Int(_)) && matches!(b.v, V::Int(_));
                out.v = if k == "random" {
                    let Some(ctx) = &mut self.context else {
                        return Err(self.err(a.pos, "Random number generator not available in this context."));
                    };
                    if ints { V::Int(ctx.rng.integer(x as i32, y as i32)) } else { V::Float(ctx.rng.real(x, y)) }
                } else {
                    let n = if k == "min" { x.min(y) } else { x.max(y) };
                    if ints { V::Int(n as i32) } else { V::Float(n) }
                }
            }
        } else {
            self.expect(")")?;
            out.pos = pos;
            if self.skip {
                // Unlike round and int, upstream floor/ceil reject TYPE_EMPTY.
                // A skipped unary operator discards the operand's source range.
                if matches!(k, "floor" | "ceil") {
                    if a.pos == usize::MAX {
                        return Err("basic_string::_M_create".into());
                    }
                    return Err(self.err(a.pos, &format!("Cannot {k} a non-numeric value.")));
                }
                out.pos = usize::MAX;
                return Ok(out);
            }
            if k == "filament_change" {
                self.ready(&a)?;
                self.extruder = a.num().unwrap_or_default() as usize;
                out.v = V::String(String::new())
            } else {
                let x = self.number(
                    &a,
                    match k {
                        "int" => "Cannot convert to integer.",
                        "floor" => "Cannot floor a non-numeric value.",
                        "ceil" => "Cannot ceil a non-numeric value.",
                        _ => "Cannot round a non-numeric value.",
                    },
                )?;
                out.v = V::Int(match k {
                    "round" => x.round(),
                    "ceil" => x.ceil(),
                    "floor" => x.floor(),
                    _ => x,
                } as i32);
            }
        }
        Ok(out)
    }
    fn one_of(&mut self, a: &Expr) -> Result<bool> {
        let mut found = false;
        if self.take(",") {
            while !self.rest().trim_start().starts_with(')') {
                let literal = self.rest().trim_start().starts_with('/');
                let regex = literal || self.take("~");
                let b = if literal {
                    let (s, pos) = self.pattern()?;
                    Expr { v: V::String(s), pos }
                } else {
                    self.atom()?
                };
                if !self.skip && !found {
                    self.ready(a)?;
                    self.ready(&b)?;
                    let V::String(s) = &a.v else {
                        return Err(self.err(
                            a.pos,
                            "one_of(): First parameter (the string to match against) has to be a string value",
                        ));
                    };
                    let V::String(p) = &b.v else {
                        return Err(self.err(a.pos, "one_of(): Pattern has to be a string value"));
                    };
                    found = if regex {
                        self.regex(p, b.pos, true)
                            .map_err(|err| {
                                if literal { err } else { self.err(b.pos, "Regular expression compilation failed") }
                            })?
                            .is_match(s)
                            .map_err(|e| self.err(b.pos, &e.to_string()))?
                    } else {
                        s == p
                    };
                }
                self.take(",");
            }
        }
        Ok(found)
    }
    fn interpolate(&mut self, a: &Expr) -> Result<f64> {
        self.expect(",")?;
        let x = self.number(a, "Interpolation value must be a number.")?;
        let mut table = vec![];
        while self.take("(") {
            let u = self.atom()?;
            self.expect(",")?;
            let v = self.atom()?;
            self.expect(")")?;
            self.take(",");
            table.push((
                self.number(&u, "X value of a table point must be a number.")?,
                self.number(&v, "Y value of a table point must be a number.")?,
                u.pos,
            ))
        }
        if self.skip {
            return Ok(0.);
        }
        let mut result = None;
        for pair in table.windows(2) {
            let (u, v, p) = pair[0];
            let (w, z, _) = pair[1];
            if u > w {
                return Err(self.err(p, "X coordinates of the table must be increasing"));
            }
            if result.is_none() && x >= u && x <= w {
                result = Some(if x == u {
                    v
                } else if x == w {
                    z
                } else if (w - u).abs() < 1e-4 {
                    0.5 * (v + z)
                } else {
                    v + (z - v) * ((x - u) / (w - u))
                })
            }
        }
        if let Some(y) = result {
            return Ok(y);
        }
        if let Some(&(u, v, _)) = table.first()
            && x < u
            && x > u - 1e-4
        {
            return Ok(v);
        }
        if let Some(&(u, v, _)) = table.last()
            && x > u
            && x < u + 1e-4
        {
            return Ok(v);
        }
        Err(self.err(a.pos, "Interpolation value is outside the table range"))
    }
}
