//! The grammar of the macro language, rule for rule as upstream wrote it with
//! Boost.Spirit, because its order of alternatives, its backtracking and what it
//! skips decide which texts are valid and what an error points at.
//!
//! A rule returns `None` when it does not apply, with the position unchanged
//! except where Spirit has skipped white space already. Once a rule has seen
//! enough to be sure (`>` in Spirit), what does not fit is an error.
use super::{Parser, Result, value::*, variables::*};

const KEYWORDS: [&str; 28] = [
    "and",
    "digits",
    "zdigits",
    "empty",
    "if",
    "int",
    "is_nil",
    "local",
    "else",
    "elsif",
    "endif",
    "false",
    "global",
    "interpolate_table",
    "min",
    "max",
    "random",
    "regex_replace",
    "filament_change",
    "repeat",
    "round",
    "floor",
    "ceil",
    "not",
    "one_of",
    "or",
    "size",
    "true",
];

// What the messages say was expected.
const ALTERNATIVE: &str = "Expecting tag alternative";
const CHARACTER: &str = "Expecting tag literal-char";
const EXPRESSION: &str = "Expecting an expression.";
const BOOLEAN: &str = "Expecting a boolean expression.";
const CONDITIONAL: &str = "Expecting a conditional expression.";
const REGEX: &str = "Expecting a regular expression.";
const IDENTIFIER: &str = "Expecting an identifier.";

type Parsed<T> = Result<Option<T>>;

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Where the statements of a branch end.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// `}`
    Brace,
    /// `elsif`, `else` or `endif`
    Branch,
    Endif,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }
    fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.i).copied()
    }

    // Terminals

    fn space(&mut self) -> Result<()> {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.i += 1
        }
        if self.peek().is_some_and(|b| !b.is_ascii()) {
            return self.fail(self.i, "Non-ASCII7 characters are only allowed inside text blocks and string literals, not inside code blocks.");
        }
        Ok(())
    }
    fn symbol(&mut self, symbol: &str) -> Result<bool> {
        self.space()?;
        let found = self.rest().starts_with(symbol);
        if found {
            self.i += symbol.len()
        }
        Ok(found)
    }
    fn expect(&mut self, symbol: &str) -> Result<()> {
        if self.symbol(symbol)? { Ok(()) } else { self.expected(CHARACTER) }
    }
    fn keyword(&mut self, word: &str) -> Result<bool> {
        let start = self.i;
        if self.symbol(word)? && !self.peek().is_some_and(is_word) {
            return Ok(true);
        }
        self.i = start;
        Ok(false)
    }
    fn identifier(&mut self) -> Parsed<(&'a str, usize)> {
        let before = self.i;
        self.space()?;
        let start = self.i;
        let len = self.rest().bytes().take_while(|&b| is_word(b)).count();
        let name = &self.rest()[..len];
        if name.is_empty() || name.as_bytes()[0].is_ascii_digit() || KEYWORDS.contains(&name) {
            self.i = before;
            return Ok(None);
        }
        self.i += len;
        Ok(Some((name, start)))
    }
    /// A string or regular expression with its delimiters.
    fn quoted(&mut self, delimiter: u8) -> Parsed<(&'a str, usize)> {
        self.space()?;
        let start = self.i;
        if self.peek() != Some(delimiter) {
            return Ok(None);
        }
        self.i += 1;
        loop {
            match self.peek() {
                None => return self.expected(CHARACTER),
                Some(b'\\') => {
                    self.i += 1;
                    if self.peek().is_none() {
                        return self.expected("Expecting tag char");
                    }
                    self.i += 1;
                    // Upstream takes a single byte here, whatever it belongs to.
                    if !self.s.is_char_boundary(self.i) {
                        return self.fail(self.i, "Invalid UTF-8 sequence");
                    }
                }
                Some(b) => {
                    self.i += 1;
                    if b == delimiter {
                        return Ok(Some((&self.s[start..self.i], start)));
                    }
                }
            }
            while !self.s.is_char_boundary(self.i) {
                self.i += 1
            }
        }
    }
    fn regular_expression(&mut self) -> Parsed<(&'a str, usize)> {
        Ok(self.quoted(b'/')?.map(|(s, pos)| (&s[1..s.len() - 1], pos)))
    }
    fn string_literal(&mut self) -> Parsed<Expr> {
        let start = self.i;
        let Some((quoted, pos)) = self.quoted(b'"')? else {
            self.i = start;
            return Ok(None);
        };
        if self.skipping() {
            return Ok(Some(Expr::new(Val::Empty, pos)));
        }
        let mut out = String::with_capacity(quoted.len());
        let mut chars = quoted[1..quoted.len() - 1].char_indices();
        while let Some((i, c)) = chars.next() {
            out.push(match c {
                '\\' => match chars.next() {
                    Some((_, 'r')) => '\r',
                    Some((_, 'n')) => '\n',
                    Some((_, c @ ('"' | '\\'))) => c,
                    _ => return self.fail(pos + 1 + i, "Invalid escape sequence"),
                },
                c => c,
            })
        }
        Ok(Some(Expr::new(Val::Text(out), pos)))
    }
    fn digits_here(&mut self) -> &'a str {
        let start = self.i;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.i += 1
        }
        &self.s[start..self.i]
    }
    /// A number with a point or an exponent, else an integer that fits.
    fn number(&mut self) -> Parsed<Val> {
        let start = self.i;
        let whole = self.digits_here();
        let mut float = false;
        if self.peek() == Some(b'.') {
            self.i += 1;
            let fraction = self.digits_here();
            if whole.is_empty() && fraction.is_empty() {
                self.i = start;
                return Ok(None);
            }
            float = true
        } else if whole.is_empty() {
            return Ok(None);
        }
        let mut end = self.i;
        let exponent = if let Some(b'e' | b'E') = self.peek() {
            float = true;
            self.i += 1;
            let at = self.i;
            if let Some(b'+' | b'-') = self.peek() {
                self.i += 1
            }
            self.digits_here();
            match self.s[at..self.i].parse::<i32>() {
                Ok(e) => {
                    end = self.i;
                    e
                }
                // What does not make a number is no exponent.
                Err(_) => 0,
            }
        } else {
            0
        };
        let mantissa = self.s[start..end].split(['e', 'E']).next().unwrap_or_default();
        // Beyond the range of a float an integer may still start here.
        if float && let Some(v) = scaled(mantissa, exponent) {
            self.i = end;
            return Ok(Some(Val::Float(v)));
        }
        self.i = start;
        Ok(match self.digits_here().parse() {
            Ok(i) => Some(Val::Int(i)),
            Err(_) => {
                self.i = start;
                None
            }
        })
    }

    // Text

    pub(super) fn whole_text(&mut self) -> Result<String> {
        self.space()?;
        let out = self.text_block()?;
        self.space()?;
        if self.i < self.s.len() {
            return self.expected("Unknown syntax error");
        }
        Ok(out)
    }
    pub(super) fn whole_condition(&mut self) -> Result<bool> {
        // Upstream reports no error for a text that does not even start an expression.
        let Some(x) = self.conditional()? else { return Ok(false) };
        let Val::Bool(b) = x.v else { return self.reject(&x, "Not a boolean expression") };
        self.space()?;
        if self.i < self.s.len() {
            return self.expected("Unknown syntax error");
        }
        Ok(b)
    }
    fn text_block(&mut self) -> Result<String> {
        let mut out = String::new();
        loop {
            let n = self.rest().find(['{', '[']).unwrap_or(self.rest().len());
            out.push_str(&self.rest()[..n]);
            self.i += n;
            let start = self.i;
            match self.peek() {
                None => return Ok(out),
                Some(b'[') => {
                    self.i += 1;
                    out += &self.legacy_variable()?;
                    self.expect("]")?
                }
                Some(_) => {
                    self.i += 1;
                    // `{else}` and the like are left to the `{if}` around this block.
                    let Some(s) = self.statements(End::Brace)? else {
                        self.i = start;
                        return Ok(out);
                    };
                    out += &s;
                    self.expect("}")?
                }
            }
        }
    }
    fn legacy_variable(&mut self) -> Result<String> {
        let Some((name, pos)) = self.identifier()? else {
            return self.expected("Expecting a legacy variable expansion format");
        };
        let after = self.i;
        if self.symbol("]")? {
            self.i = after;
            return self.legacy(name, pos);
        }
        self.i = after;
        self.expect("[")?;
        let Some((index, _)) = self.identifier()? else { return self.expected(IDENTIFIER) };
        self.expect("]")?;
        self.legacy_indexed(name, index, pos)
    }

    // Statements

    /// The statements up to `end`, or `None` if there are none.
    fn statements(&mut self, end: End) -> Parsed<String> {
        let mut out = String::new();
        let mut any = false;
        loop {
            if self.keyword("if")? {
                out += &self.if_else()?
            } else if let Some(s) = self.statement()? {
                out += &s;
                if !self.semicolons()? && !self.at(end)? {
                    return self.expected(ALTERNATIVE);
                }
            } else if !self.semicolons()? {
                return Ok(any.then_some(out));
            }
            any = true
        }
    }
    fn semicolons(&mut self) -> Result<bool> {
        let start = self.i;
        if !self.symbol(";")? {
            self.i = start;
            return Ok(false);
        }
        while self.symbol(";")? {}
        Ok(true)
    }
    fn at(&mut self, end: End) -> Result<bool> {
        let start = self.i;
        let found = match end {
            End::Brace => self.symbol("}")?,
            End::Branch => self.keyword("elsif")? || self.keyword("else")? || self.keyword("endif")?,
            End::Endif => self.keyword("endif")?,
        };
        self.i = start;
        Ok(found)
    }
    fn enter(&mut self, condition: bool) {
        if self.skipping() || !condition {
            self.suppressed += 1
        }
    }
    /// Whether the block that ends here was read for real.
    fn leave(&mut self) -> bool {
        let active = !self.skipping();
        if !active {
            self.suppressed -= 1
        }
        active
    }
    fn if_else(&mut self) -> Result<String> {
        let mut out = String::new();
        self.space()?;
        let Some(x) = self.conditional()? else { return self.expected("Expecting tag expect_operator") };
        let mut condition = self.condition(&x)?;
        let mut open = true;
        loop {
            self.enter(condition && open);
            let block = self.branch(false)?;
            if self.leave() && condition && open {
                out = block;
                open = false
            }
            if !self.keyword("elsif")? {
                break;
            }
            let Some(x) = self.conditional()? else { return self.expected(BOOLEAN) };
            condition = self.condition(&x)?;
        }
        if self.keyword("else")? {
            self.space()?;
            self.enter(open);
            let block = self.branch(true)?;
            if self.leave() && open {
                out = block
            }
        }
        if !self.keyword("endif")? {
            return self.expected("Expecting tag distinct");
        }
        Ok(out)
    }
    /// `} text {`, or `then` and statements. `else` needs no `then`.
    fn branch(&mut self, last: bool) -> Result<String> {
        let start = self.i;
        if self.symbol("}")? {
            let out = self.text_block()?;
            self.expect("{")?;
            return Ok(out);
        }
        self.i = start;
        if !last && !self.keyword("then")? {
            return self.expected(ALTERNATIVE);
        }
        Ok(self.statements(if last { End::Endif } else { End::Branch })?.unwrap_or_default())
    }
    fn condition(&self, x: &Expr) -> Result<bool> {
        match x.v {
            Val::Empty => Ok(false),
            Val::Bool(b) => Ok(b),
            _ => self.reject(x, "Not a boolean expression"),
        }
    }
    fn statement(&mut self) -> Parsed<String> {
        if self.assignment()? || self.declaration()? {
            return Ok(Some(String::new()));
        }
        Ok(self.conditional()?.map(|x| x.text()))
    }
    fn assignment(&mut self) -> Result<bool> {
        let start = self.i;
        let Some(to) = self.reference()? else { return Ok(false) };
        if !self.symbol("=")? {
            self.i = start;
            return Ok(false);
        }
        let after = self.i;
        if let Some(items) = self.initializer_list()? {
            self.assign_vector(to, &Vector::List(items))?;
            return Ok(true);
        }
        self.space()?;
        if self.is_whole_vector(to)
            && let Some(from) = self.reference()?
        {
            self.copy_vector(to, from)?;
            return Ok(true);
        }
        self.i = after;
        if let Some(x) = self.conditional()? {
            self.assign_scalar(to, &x)?;
            return Ok(true);
        }
        let Some(vector) = self.repeated()? else { return self.expected(ALTERNATIVE) };
        self.assign_vector(to, &vector)?;
        Ok(true)
    }
    fn declaration(&mut self) -> Result<bool> {
        let global = if self.keyword("local")? {
            false
        } else if self.keyword("global")? {
            true
        } else {
            return Ok(false);
        };
        let Some((name, pos)) = self.identifier()? else { return self.expected(IDENTIFIER) };
        let to = Reference { name, index: None, pos };
        let known = self.declare(name, pos, global)?;
        let vector = known && self.is_whole_vector(to);
        self.expect("=")?;
        let after = self.i;
        if let Some(items) = self.initializer_list()? {
            self.declare_vector(to, known, &Vector::List(items), global)?;
            return Ok(true);
        }
        self.space()?;
        if (!known || vector)
            && let Some(from) = self.reference()?
        {
            if known {
                self.copy_vector(to, from)?;
                return Ok(true);
            }
            if let Some(v) = self.duplicate(from)? {
                self.store(name, v, global);
                return Ok(true);
            }
        }
        self.i = after;
        if let Some(x) = self.conditional()? {
            if self.skipping() {
            } else if vector {
                return self.fail(x.pos, "Cannot assign a scalar value to a vector variable.");
            } else if known {
                self.assign_scalar(to, &x)?
            } else if let Some(v) = x.into_option() {
                self.store(name, v, global)
            }
            return Ok(true);
        }
        let Some(vector) = self.repeated()? else { return self.expected(ALTERNATIVE) };
        self.declare_vector(to, known, &vector, global)?;
        Ok(true)
    }
    fn declare_vector(&mut self, to: Reference, known: bool, vector: &Vector, global: bool) -> Result<()> {
        if self.skipping() {
            return Ok(());
        }
        if known {
            return self.assign_vector(to, vector);
        }
        let v = self.new_vector(vector, to.pos)?;
        self.store(to.name, v, global);
        Ok(())
    }
    /// `(x, y, ...)`
    fn initializer_list(&mut self) -> Parsed<Vec<Expr>> {
        let start = self.i;
        if !self.symbol("(")? {
            self.i = start;
            return Ok(None);
        }
        let mut items = vec![];
        if self.symbol(")")? {
            return Ok(Some(items));
        }
        let Some(first) = self.conditional()? else { return self.expected(ALTERNATIVE) };
        items.push(first);
        while self.symbol(",")? {
            items.push(self.conditional_expected()?)
        }
        self.expect(")")?;
        items.retain(|x| !x.is_empty());
        Ok(Some(items))
    }
    /// `repeat(count, x)`
    fn repeated(&mut self) -> Parsed<Vector> {
        if !self.keyword("repeat")? {
            return Ok(None);
        }
        self.expect("(")?;
        let Some(count) = self.additive()? else { return self.expected(EXPRESSION) };
        self.expect(",")?;
        let x = self.conditional_expected()?;
        self.expect(")")?;
        Ok(Some(Vector::Repeat(count, x)))
    }

    // Expressions

    fn conditional_expected(&mut self) -> Result<Expr> {
        match self.conditional()? {
            Some(x) => Ok(x),
            None => self.expected(CONDITIONAL),
        }
    }
    fn conditional(&mut self) -> Parsed<Expr> {
        let Some(mut x) = self.disjunction()? else { return Ok(None) };
        let end = self.i;
        if !self.symbol("?")? {
            self.i = end;
            return Ok(Some(x));
        }
        self.space()?;
        let condition = self.condition(&x)?;
        let yes = self.alternative(condition)?;
        self.expect(":")?;
        self.space()?;
        let no = self.alternative(!condition)?;
        if let Some(chosen) = yes.or(no) {
            x = chosen
        }
        Ok(Some(x))
    }
    /// One side of `? :`, if that is the one to take.
    fn alternative(&mut self, condition: bool) -> Parsed<Expr> {
        self.enter(condition);
        let x = self.conditional_expected()?;
        Ok((self.leave() && condition).then_some(x))
    }
    fn chain(
        &mut self,
        next: fn(&mut Self) -> Parsed<Expr>,
        operator: fn(&mut Self) -> Parsed<Op>,
        missing: &str,
    ) -> Parsed<Expr> {
        let Some(mut x) = next(self)? else { return Ok(None) };
        loop {
            let end = self.i;
            let Some(op) = operator(self)? else {
                self.i = end;
                return Ok(Some(x));
            };
            let Some(y) = next(self)? else { return self.expected(missing) };
            self.binary(&mut x, op, &y)?
        }
    }
    fn first(&mut self, operators: &[(&str, Op)]) -> Parsed<Op> {
        for &(symbol, op) in operators {
            if self.symbol(symbol)? {
                return Ok(Some(op));
            }
        }
        Ok(None)
    }
    fn disjunction(&mut self) -> Parsed<Expr> {
        self.chain(Self::conjunction, |p| Ok((p.keyword("or")? || p.symbol("||")?).then_some(Op::Or)), BOOLEAN)
    }
    fn conjunction(&mut self) -> Parsed<Expr> {
        self.chain(
            Self::equality,
            |p| Ok((p.keyword("and")? || p.symbol("&&")?).then_some(Op::And)),
            "Expecting tag bool expression",
        )
    }
    fn equality(&mut self) -> Parsed<Expr> {
        let Some(mut x) = self.relational()? else { return Ok(None) };
        loop {
            let end = self.i;
            if let Some(op) = self.first(&[("==", Op::Equal), ("!=", Op::NotEqual), ("<>", Op::NotEqual)])? {
                let Some(y) = self.relational()? else { return self.expected(EXPRESSION) };
                self.binary(&mut x, op, &y)?
            } else if self.symbol("=~")? || self.symbol("!~")? {
                let negated = self.s.as_bytes()[self.i - 2] == b'!';
                let Some(regex) = self.regular_expression()? else { return self.expected(REGEX) };
                if !x.is_empty() {
                    let v = self.matches(&x, regex)?;
                    x = Expr::new(if negated { v.inverted() } else { v }, x.pos)
                }
            } else {
                self.i = end;
                return Ok(Some(x));
            }
        }
    }
    fn relational(&mut self) -> Parsed<Expr> {
        self.chain(
            Self::additive,
            |p| p.first(&[("<=", Op::LessEqual), (">=", Op::GreaterEqual), ("<", Op::Less), (">", Op::Greater)]),
            EXPRESSION,
        )
    }
    fn additive(&mut self) -> Parsed<Expr> {
        self.chain(Self::multiplicative, |p| p.first(&[("+", Op::Add), ("-", Op::Subtract)]), EXPRESSION)
    }
    fn multiplicative(&mut self) -> Parsed<Expr> {
        self.chain(
            Self::unary,
            |p| p.first(&[("*", Op::Multiply), ("/", Op::Divide), ("%", Op::Remainder)]),
            EXPRESSION,
        )
    }

    fn unary_expected(&mut self) -> Result<Expr> {
        match self.unary()? {
            Some(x) => Ok(x),
            None => self.expected(EXPRESSION),
        }
    }
    fn unary(&mut self) -> Parsed<Expr> {
        let before = self.i;
        self.space()?;
        let start = self.i;
        if let Some(x) = self.reference()? {
            return self.read(x).map(Some);
        }
        let x = if self.symbol("(")? {
            let x = self.conditional_expected()?;
            self.expect(")")?;
            x.at(start)
        } else if self.symbol("-")? {
            let x = self.unary_expected()?;
            self.negate(x, start)?
        } else if self.symbol("+")? {
            self.unary_expected()?.at(start)
        } else if self.keyword("not")? || self.symbol("!")? {
            let x = self.unary_expected()?;
            self.space()?;
            return self.not(x, start).map(Some);
        } else if let Some(x) = self.function(start)? {
            return Ok(Some(x));
        } else if let Some(v) = self.number()? {
            Expr::new(if self.skipping() { Val::Empty } else { v }, start)
        } else if self.keyword("true")? || self.keyword("false")? {
            let v = Val::Bool(self.s.as_bytes()[self.i - 2] == b'u');
            Expr::new(if self.skipping() { Val::Empty } else { v }, start)
        } else {
            let x = self.string_literal()?;
            if x.is_none() {
                self.i = before
            }
            return Ok(x);
        };
        // iter_pos skips white space behind the expression.
        if self.s.as_bytes()[start] != b'-' {
            self.space()?
        }
        Ok(Some(x))
    }
    fn arguments(&mut self) -> Result<(Expr, Expr)> {
        let x = self.conditional_expected()?;
        self.expect(",")?;
        let y = self.conditional_expected()?;
        Ok((x, y))
    }
    fn function(&mut self, start: usize) -> Parsed<Expr> {
        let len = self.rest().bytes().take_while(|&b| is_word(b)).count();
        let name = &self.rest()[..len];
        if !matches!(
            name,
            "min"
                | "max"
                | "random"
                | "filament_change"
                | "digits"
                | "zdigits"
                | "regex_replace"
                | "int"
                | "round"
                | "ceil"
                | "floor"
                | "is_nil"
                | "one_of"
                | "empty"
                | "size"
                | "interpolate_table"
        ) {
            return Ok(None);
        }
        self.i += len;
        self.expect("(")?;
        let x = match name {
            "min" | "max" | "random" => {
                let (x, y) = self.arguments()?;
                self.expect(")")?;
                if name == "random" { self.random(x, &y)? } else { self.extreme(x, &y, name == "max")? }
            }
            "digits" | "zdigits" => {
                let (x, width) = self.arguments()?;
                let before = self.i;
                let mut decimals = Expr::new(Val::Empty, NOWHERE);
                if self.symbol(",")? {
                    decimals = self.conditional_expected()?;
                    self.expect(")")?
                } else if !self.symbol(")")? {
                    self.i = before;
                    return self.expected("Expecting a closing brace or an optional parameter.");
                }
                self.digits(x, &width, &decimals, name == "zdigits")?
            }
            "regex_replace" => {
                let x = self.conditional_expected()?;
                self.expect(",")?;
                let Some(regex) = self.regular_expression()? else { return self.expected(REGEX) };
                self.expect(",")?;
                let with = self.conditional_expected()?;
                self.expect(")")?;
                self.replace(x, regex, &with)?
            }
            "is_nil" | "empty" | "size" => {
                let Some(x) = self.reference()? else { return self.expected("Expecting tag variable reference") };
                self.expect(")")?;
                if name == "is_nil" { self.is_nil(x)? } else { self.size(x, name)? }
            }
            "one_of" => {
                let Some(x) = self.unary()? else { return self.expected("Expecting tag one_of") };
                let found = self.one_of_list(&x)?;
                self.expect(")")?;
                Expr::new(found, NOWHERE)
            }
            "interpolate_table" => {
                let Some(x) = self.unary()? else { return self.expected("Expecting tag interpolate_table_list") };
                self.expect(",")?;
                let table = self.interpolation_table(&x)?;
                let y = self.interpolate(&x, &table)?;
                self.expect(")")?;
                y
            }
            _ => {
                let x = self.conditional_expected()?;
                self.expect(")")?;
                if name == "filament_change" {
                    self.change_filament(&x)?;
                    Expr::new(Val::Empty, start)
                } else {
                    let how = match name {
                        "int" => Rounding::Truncate,
                        "round" => Rounding::Nearest,
                        "ceil" => Rounding::Up,
                        _ => Rounding::Down,
                    };
                    self.round(x, how, start)?
                }
            }
        };
        Ok(Some(x))
    }
    fn change_filament(&mut self, x: &Expr) -> Result<()> {
        if !x.is_empty() {
            self.ready(x)?;
            // Upstream reads an unrelated value for a string or a boolean.
            self.extruder = truncate(x.number().unwrap_or(0.)) as usize
        }
        Ok(())
    }
    fn one_of_list(&mut self, x: &Expr) -> Result<Val> {
        let mut found = Val::Bool(false);
        self.space()?;
        if !self.symbol(",")? {
            return Ok(found);
        }
        loop {
            let before = self.i;
            let pattern = if let Some(y) = self.unary()? {
                Pattern::Value(y, false)
            } else if self.symbol("~")? {
                Pattern::Value(self.unary_expected()?, true)
            } else if let Some((regex, pos)) = self.regular_expression()? {
                Pattern::Literal(regex, pos)
            } else {
                self.i = before;
                return Ok(found);
            };
            self.one_of(x, pattern, &mut found)?;
            self.symbol(",")?;
        }
    }
    fn interpolation_table(&mut self, x: &Expr) -> Result<Vec<(f64, usize, f64)>> {
        self.space()?;
        if !x.is_empty() {
            self.numeric(x, "Interpolation value must be a number.")?;
        }
        let mut table = vec![];
        while self.symbol("(")? {
            let a = self.unary_expected()?;
            self.expect(",")?;
            let b = self.unary_expected()?;
            self.expect(")")?;
            if !a.is_empty() {
                let v = self.numeric(&a, "X value of a table point must be a number.")?;
                table.push((v, a.pos, self.numeric(&b, "Y value of a table point must be a number.")?))
            }
            self.symbol(",")?;
        }
        Ok(table)
    }
    /// `name` or `name[index]`
    fn reference(&mut self) -> Parsed<Reference<'a>> {
        let Some((name, pos)) = self.identifier()? else { return Ok(None) };
        let x = self.resolve(name, pos)?;
        if !self.symbol("[")? {
            return Ok(Some(x));
        }
        let Some(index) = self.additive()? else { return self.expected(EXPRESSION) };
        let i = match index.v {
            Val::Empty => 0,
            Val::Int(i) => i,
            _ => return self.reject(&index, "Non-integer index is not allowed to address a vector variable."),
        };
        self.expect("]")?;
        self.space()?;
        Ok(Some(self.indexed(x, i)))
    }
}

/// The value of a decimal number, rounded the way Spirit does it: digits
/// gathered in 64 bits, then scaled by one power of ten.
fn scaled(mantissa: &str, exponent: i32) -> Option<f64> {
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut n = 0u64;
    let mut excess = 0;
    let mut used = 0;
    for (i, d) in whole.bytes().enumerate() {
        // Leading zeros count as no digit.
        if used == 17 {
            excess = (whole.len() - i) as i32;
            break;
        }
        n = n * 10 + u64::from(d - b'0');
        used += usize::from(n > 0)
    }
    let mut scale = excess;
    if excess == 0 {
        for d in fraction.bytes() {
            let Some(next) = n.checked_mul(10).and_then(|n| n.checked_add(u64::from(d - b'0'))) else { break };
            n = next;
            scale -= 1
        }
    }
    let e = exponent.saturating_add(scale);
    let ten = |e: i32| format!("1e{e}").parse::<f64>().expect("a number");
    Some(match e {
        309.. => return None,
        0.. => n as f64 * ten(e),
        -307..=-1 => n as f64 / ten(-e),
        _ => {
            let n = (n / 10 * 10) as f64 + (n % 10) as f64;
            let e = e + 307;
            if e < -307 {
                return None;
            }
            n / ten(307) / ten(-e)
        }
    })
}
