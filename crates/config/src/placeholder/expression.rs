use super::*;

impl Parser<'_> {
    pub(super) fn boolean(&self, x: &Expr) -> Result<bool> {
        if self.skip {
            return Ok(false);
        }
        self.ready(x)?;
        if let V::Bool(b) = x.v { Ok(b) } else { Err(self.err(x.pos, "Not a boolean expression")) }
    }
    pub(super) fn ready(&self, x: &Expr) -> Result<()> {
        if let V::String(s) = &x.v
            && self.owner.tags.iter().any(|t| s.contains(t))
        {
            return Err(self.err(x.pos, DEFERRED));
        }
        Ok(())
    }
    pub(super) fn number(&self, x: &Expr, msg: &str) -> Result<f64> {
        if self.skip {
            return Ok(0.);
        }
        self.ready(x)?;
        x.num().ok_or_else(|| self.err(x.pos, msg))
    }
    pub(super) fn expr(&mut self, min: u8) -> Result<Expr> {
        let mut x = self.atom()?;
        loop {
            self.ws();
            let Some((op, prec)) = [
                ("or", 1),
                ("||", 1),
                ("and", 2),
                ("&&", 2),
                ("==", 3),
                ("!=", 3),
                ("=~", 3),
                ("!~", 3),
                ("<=", 4),
                (">=", 4),
                ("<", 4),
                (">", 4),
                ("+", 5),
                ("-", 5),
                ("*", 6),
                ("/", 6),
                ("%", 6),
            ]
            .into_iter()
            .find(|(op, p)| *p >= min && self.take(op)) else {
                break;
            };
            if matches!(op, "=~" | "!~") {
                let (pattern, pos) = self.pattern()?;
                if !self.skip {
                    self.ready(&x)?;
                    let V::String(s) = &x.v else {
                        return Err(self.err(x.pos, "Left hand side of a regex match must be a string."));
                    };
                    x.v = V::Bool(
                        self.regex(&pattern, pos, true)?.is_match(s).map_err(|e| self.err(pos, &e.to_string()))?
                            ^ (op == "!~"),
                    );
                }
            } else {
                let y = self.expr(prec + 1)?;
                if !self.skip {
                    x.v = self.binary(&x, op, &y)?
                }
            }
        }
        if min == 0 && self.take("?") {
            let selected = self.boolean(&x)?;
            let outer = self.skip;
            self.skip = outer || !selected;
            let yes = self.expr(0)?;
            self.expect(":")?;
            self.skip = outer || selected;
            let no = self.expr(0)?;
            self.skip = outer;
            x = if selected { yes } else { no };
        }
        Ok(x)
    }
    fn binary(&self, x: &Expr, op: &str, y: &Expr) -> Result<V> {
        let string = matches!(x.v, V::String(_)) || matches!(y.v, V::String(_));
        if op == "+" && string {
            let tag = |x: &Expr| matches!(&x.v,V::String(s) if self.owner.tags.contains(s));
            if tag(x) && (!matches!(y.v, V::String(_)) || tag(y)) {
                return Err(self.err(x.pos, DEFERRED));
            }
            if tag(y) && !matches!(x.v, V::String(_)) {
                return Err(self.err(y.pos, DEFERRED));
            }
            return Ok(V::String(x.text() + &y.text()));
        }
        self.ready(x)?;
        self.ready(y)?;
        if matches!(op, "and" | "or" | "&&" | "||") {
            let (V::Bool(a), V::Bool(b)) = (&x.v, &y.v) else {
                return Err(self.err(x.pos, "Cannot apply logical operation to non-boolean operands."));
            };
            return Ok(V::Bool(if matches!(op, "and" | "&&") { *a && *b } else { *a || *b }));
        }
        if matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=") {
            let (eq, lt, gt) = if let (Some(a), Some(b)) = (x.num(), y.num()) {
                ((a - b).abs() < 1e-8, a < b, a > b)
            } else if string {
                let a = x.text();
                let b = y.text();
                (a == b, a < b, a > b)
            } else if let (V::Bool(a), V::Bool(b)) = (&x.v, &y.v)
                && matches!(op, "==" | "!=")
            {
                (a == b, false, false)
            } else {
                return Err(self.err(x.pos, "Cannot compare the types."));
            };
            return Ok(V::Bool(match op {
                "==" => eq,
                "!=" => !eq,
                "<" => lt,
                ">" => gt,
                "<=" => !gt,
                _ => !lt,
            }));
        }
        let msg = match op {
            "+" => "Cannot add non-numeric types.",
            "-" => "Cannot subtract non-numeric types.",
            "*" => "Cannot multiply with non-numeric type.",
            _ => "Cannot divide a non-numeric type.",
        };
        let a = self.number(x, msg)?;
        let b = self.number(y, if matches!(op, "/" | "%") { "Cannot divide with a non-numeric type." } else { msg })?;
        if b == 0. && matches!(op, "/" | "%") {
            return Err(self.err(y.pos, "Division by zero"));
        }
        Ok(if let (V::Int(a), V::Int(b)) = (&x.v, &y.v) {
            V::Int(match op {
                "+" => a.wrapping_add(*b),
                "-" => a.wrapping_sub(*b),
                "*" => a.wrapping_mul(*b),
                "/" => a.wrapping_div(*b),
                _ => a.wrapping_rem(*b),
            })
        } else {
            V::Float(match op {
                "+" => a + b,
                "-" => a - b,
                "*" => a * b,
                "/" => a / b,
                _ => a % b,
            })
        })
    }
    pub(super) fn atom(&mut self) -> Result<Expr> {
        let before = self.i;
        self.ws();
        let pos = self.i;
        let v = if self.take("(") {
            let x = self.expr(0)?;
            self.expect(")")?;
            x.v
        } else if self.take("-") {
            let x = self.atom()?;
            if self.skip {
                return Ok(Expr { v: V::Int(0), pos: usize::MAX });
            }
            if let V::Int(i) = x.v {
                V::Int(i.wrapping_neg())
            } else {
                V::Float(-self.number(&x, "Cannot apply unary minus operator.")?)
            }
        } else if self.take("+") {
            self.atom()?.v
        } else if self.take("!") || self.take("not") {
            let x = self.atom()?;
            if self.skip {
                V::Bool(false)
            } else {
                self.ready(&x)?;
                let V::Bool(b) = x.v else { return Err(self.err(x.pos, "Cannot apply a not operator.")) };
                V::Bool(!b)
            }
        } else if self.take("true") {
            V::Bool(true)
        } else if self.take("false") {
            V::Bool(false)
        } else if self.take("\"") {
            V::String(self.quoted('"')?)
        } else if self.rest().starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            while self.rest().starts_with(|c: char| c.is_ascii_digit()) {
                self.i += 1
            }
            if self.rest().starts_with('.') {
                self.i += 1;
                while self.rest().starts_with(|c: char| c.is_ascii_digit()) {
                    self.i += 1
                }
            }
            if self.rest().starts_with(['e', 'E']) {
                self.i += 1;
                if self.rest().starts_with(['-', '+']) {
                    self.i += 1
                }
                while self.rest().starts_with(|c: char| c.is_ascii_digit()) {
                    self.i += 1
                }
            }
            let s = &self.s[pos..self.i];
            if let Ok(i) = s.parse() {
                V::Int(i)
            } else {
                V::Float(s.parse().map_err(|_| self.syntax("Expecting an expression."))?)
            }
        } else {
            let key = self.name();
            if key.is_empty() {
                return Err(if !self.rest().starts_with(|c: char| c.is_ascii()) && !self.rest().is_empty() {
                    self.err(pos,"Non-ASCII7 characters are only allowed inside text blocks and string literals, not inside code blocks.")
                } else {
                    self.error(before, ". Expecting an expression.")
                });
            }
            if matches!(
                key,
                "min"
                    | "max"
                    | "round"
                    | "int"
                    | "floor"
                    | "ceil"
                    | "digits"
                    | "zdigits"
                    | "size"
                    | "empty"
                    | "is_nil"
                    | "one_of"
                    | "regex_replace"
                    | "random"
                    | "interpolate_table"
                    | "filament_change"
            ) {
                return self.function(key, pos);
            }
            let index = if self.take("[") { Some(self.index()?) } else { None };
            self.read(key, pos, index, "")?
        };
        Ok(Expr { v, pos })
    }
    pub(super) fn quoted(&mut self, end: char) -> Result<String> {
        let mut out = String::new();
        while let Some(c) = self.rest().chars().next() {
            self.i += c.len_utf8();
            if c == end {
                return Ok(out);
            }
            if c != '\\' {
                out.push(c);
                continue;
            }
            let Some(esc) = self.rest().chars().next() else { break };
            if end == '/' {
                out.push(c);
                out.push(esc)
            } else {
                out.push(match esc {
                    'n' => '\n',
                    'r' => '\r',
                    '"' | '\\' => esc,
                    _ if self.skip => esc,
                    _ => return Err(self.err(self.i - 1, "Invalid escape sequence")),
                })
            }
            self.i += esc.len_utf8();
        }
        Err(self.syntax("Expecting tag literal-char"))
    }
}
