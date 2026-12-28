//! Perl grammar from basic_regex_parser.hpp. Nodes refer to arena indices so
//! dropping a compiled expression never walks a recursive tree.
use super::{Error, Node::*, Regex, Set, error, line, word};
type Result<T> = std::result::Result<T, Error>;
const OPEN: &str = r"Unmatched marking parenthesis ( or \(.";
const CLOSE: &str = "Found a closing ) with no corresponding opening parenthesis.";
const EXT: &str = "Invalid or unterminated Perl (?...) sequence.";
const CLASS: &str = "Invalid character class name, collating name, or character range.";
const SHORT_CLASS: &str = "Character class declaration starting with [ terminated prematurely - either no ] was found or the set had no content.";
const SHORT_SET: &str = "Character set declaration starting with [ terminated prematurely - either no ] was found or the set had no content.";
const REPEAT: &str = "Invalid preceding regular expression prior to repetition operator.";
#[derive(Clone, Copy)]
struct Flags {
    icase: bool,
    multi: bool,
    dot: bool,
    space: bool,
}
struct Parser<'a> {
    p: &'a [u8],
    i: usize,
    re: Regex,
    flags: Flags,
    depth: usize,
    forward: Vec<(usize, Vec<u8>)>,
    pairs: Vec<[u8; 2]>,
}
impl Regex {
    pub fn compile(p: &[u8], icase: bool) -> Result<Self> {
        // Boost allows 400 nested subexpressions. Unoptimized parser
        // frames at that depth exceed the default Rust test thread stack.
        if p.iter().filter(|&&c| c == b'(').take(33).count() > 32 {
            return std::thread::scope(|scope| {
                std::thread::Builder::new()
                    .stack_size(16 * 1024 * 1024)
                    .spawn_scoped(scope, || Self::parse(p, icase))
                    .map_err(|_| error(12, "Out of memory."))?
                    .join()
                    .unwrap()
            });
        }
        Self::parse(p, icase)
    }
    fn parse(p: &[u8], icase: bool) -> Result<Self> {
        let mut parser = Parser {
            p,
            i: 0,
            re: Self {
                groups: vec![0],
                len: p.len(),
                nodes: vec![],
                names: super::Names::new(),
                contains: None,
                recursive: false,
            },
            depth: 0,
            forward: vec![],
            pairs: vec![],
            flags: Flags { icase, multi: true, dot: true, space: false },
        };
        let root = parser.expr(false)?;
        for (id, name) in &parser.forward {
            if let Some(ns) = parser.re.names.get(name) {
                parser.re.nodes[*id] = Call(ns[0])
            }
        }
        if parser.i != p.len() {
            return Err(parser.err(8, parser.i, CLOSE));
        }
        for node in &parser.re.nodes {
            match node {
                Ref(n, _) if *n >= parser.re.groups.len() => {
                    return Err(parser.err(6, p.len(), "Found a backreference to a non-existant sub-expression."));
                }
                Call(n) if *n >= parser.re.groups.len() => {
                    return Err(error(
                        2,
                        "Encountered a forward reference to a recursive sub-expression that does not exist.",
                    ));
                }
                _ => (),
            }
        }
        let mut re = parser.re;
        re.groups[0] = root;
        re.recursive = re.nodes.iter().any(|node| matches!(node, Call(_)));
        // Reject a subroutine that can re-enter itself before consuming input.
        for (n, &group) in re.groups.iter().enumerate() {
            let mut pending = vec![group];
            while let Some(id) = pending.pop() {
                match &re.nodes[id] {
                    Save(_, x) | Atomic(x) | Repeat(x, ..) | Look(x, ..) => pending.push(*x),
                    Seq(v) => pending.extend(v.first()),
                    Alt(v) => pending.extend(v),
                    Call(i) if *i == n => return Err(error(2, "Encountered an infinite recursion.")),
                    _ => (),
                }
            }
        }
        if !icase
            && let Some(lit) = p.strip_prefix(b".*").and_then(|x| x.strip_suffix(b".*"))
            && !lit.is_empty()
            && lit.iter().all(|&b| word(b) || b == b' ')
        {
            re.contains = Some(lit.to_vec())
        }
        Ok(re)
    }
}
impl Parser<'_> {
    fn err(&self, code: u8, pos: usize, msg: &str) -> Error {
        let mut e = error(code, msg);
        e.position = pos;
        let start = pos.saturating_sub(10);
        let end = (pos + 10).min(self.p.len());
        e.message.extend(b"  The error occurred while parsing the regular expression");
        if start != 0 || end != self.p.len() {
            e.message.extend(b" fragment")
        }
        e.message.extend(b": '");
        e.message.extend(&self.p[start..pos]);
        e.message.extend(b">>>HERE>>>");
        e.message.extend(&self.p[pos..end]);
        e.message.extend(b"'.");
        if let Some(n) = e.message.iter().position(|&b| b == 0) {
            e.message.truncate(n)
        }
        e
    }
    fn push(&mut self, node: super::Node) -> usize {
        self.re.nodes.push(node);
        self.re.nodes.len() - 1
    }
    fn peek(&self) -> Option<u8> {
        self.p.get(self.i).copied()
    }
    fn take(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.i += 1;
        Some(b)
    }
    fn eat(&mut self, b: u8) -> bool {
        if self.peek() == Some(b) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn number(&mut self, base: u32, max: usize) -> Option<usize> {
        let a = self.i;
        let mut n = 0usize;
        while self.i - a < max
            && let Some(d) = self.peek().and_then(|b| (b as char).to_digit(base))
        {
            self.i += 1;
            n = n.saturating_mul(base as usize).saturating_add(d as usize)
        }
        (self.i > a).then_some(n)
    }
    fn skip(&mut self) {
        if self.flags.space {
            loop {
                while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
                    self.i += 1
                }
                if !self.eat(b'#') {
                    break;
                }
                while self.peek().is_some_and(|b| !line(b)) {
                    self.i += 1
                }
            }
        }
    }
    fn expr(&mut self, reset: bool) -> Result<usize> {
        self.depth += 1;
        if self.depth > 400 {
            return Err(self.err(18, self.i, "Exceeded nested brace limit."));
        }
        let mut branches = vec![];
        let base = self.re.groups.len();
        let mut saved = vec![];
        loop {
            let mut seq = vec![];
            loop {
                self.skip();
                if matches!(self.peek(), None | Some(b')' | b'|')) {
                    break;
                }
                let a = self.i;
                let b = self.take().unwrap();
                let mut id = match b {
                    b'{' => {
                        self.i = a;
                        if self.quantifier()?.is_some() {
                            return Err(self.invalid_repeat());
                        }
                        self.i += 1;
                        self.literal(b)
                    }

                    b'(' => self.group(a)?,
                    b'[' => self.class(a)?,
                    b'.' => {
                        let mut set = Set::default();
                        for c in 0..=255 {
                            if self.flags.dot || !line(c) {
                                set.add(c)
                            }
                        }
                        self.push(Byte(set))
                    }
                    b'^' | b'$' => self.push(Anchor(if self.flags.multi {
                        b
                    } else if b == b'^' {
                        b'A'
                    } else {
                        b'z'
                    })),
                    b'\\' if self.eat(b'Q') => {
                        while self.i < self.p.len() && !self.p[self.i..].starts_with(b"\\E") {
                            let c = self.take().unwrap();
                            if c == b'\\' && self.i == self.p.len() {
                                return Err(self.err(5, self.i, r"Unterminated \Q...\E sequence."));
                            }
                            seq.push(self.literal(c))
                        }
                        self.i = (self.i + 2).min(self.p.len());
                        let Some(x) = seq.pop() else { continue };
                        x
                    }
                    b'\\' => self.escape(a)?,
                    b'*' | b'+' | b'?' => {
                        return Err(if a == 0 {
                            self.err(
                                13,
                                0,
                                &format!("The repeat operator \"{}\" cannot start a regular expression.", b as char),
                            )
                        } else {
                            self.invalid_repeat()
                        });
                    }
                    _ => self.literal(b),
                };
                self.skip();
                while self.p[self.i..].starts_with(b"(?#") {
                    self.i += 3;
                    if self.until(b')').is_none() {
                        self.i = self.p.len()
                    }
                    self.skip()
                }
                if let Some((min, max)) = self.quantifier()? {
                    if matches!(self.re.nodes[id], Anchor(_)) {
                        return Err(self.invalid_repeat());
                    }
                    self.skip();
                    let lazy = self.eat(b'?');
                    id = self.push(Repeat(id, min, max, lazy));
                    if self.eat(b'+') {
                        id = self.push(Atomic(id));
                        while self.p[self.i..].starts_with(b"(?#") {
                            let start = self.i;
                            self.i += 3;
                            self.until(b')').ok_or_else(|| self.err(20, start, EXT))?;
                            self.skip()
                        }
                        let pos = self.i;
                        if matches!(self.peek(), Some(b'*' | b'+' | b'?' | b'{')) {
                            return Err(self.err(13, pos, REPEAT));
                        }
                    }
                }
                seq.push(id);
            }
            branches.push(if seq.len() == 1 { seq[0] } else { self.push(Seq(seq)) });
            if reset {
                if self.re.groups.len() > base + saved.len() {
                    saved.extend_from_slice(&self.re.groups[base + saved.len()..])
                }
                self.re.groups.truncate(base);
            }
            if !self.eat(b'|') {
                break;
            }
        }
        self.re.groups.extend(saved);
        self.depth -= 1;
        Ok(if branches.len() == 1 { branches[0] } else { self.push(Alt(branches)) })
    }
    fn invalid_repeat(&mut self) -> Error {
        self.eat(b'?');
        self.eat(b'+');
        self.err(13, self.i, REPEAT)
    }
    fn spaces(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
            self.i += 1
        }
    }
    fn quantifier(&mut self) -> Result<Option<(usize, usize)>> {
        if self.eat(b'*') {
            return Ok(Some((0, usize::MAX)));
        }
        if self.eat(b'+') {
            return Ok(Some((1, usize::MAX)));
        }
        if self.eat(b'?') {
            return Ok(Some((0, 1)));
        }
        let a = self.i;
        if !self.eat(b'{') {
            return Ok(None);
        }
        self.spaces();
        if let Some(min) = self.number(10, 20) {
            self.spaces();
            let comma = self.eat(b',');
            self.spaces();
            let pos = self.i;
            let max = if comma { self.number(10, 20).unwrap_or(usize::MAX) } else { min };
            self.spaces();
            if self.eat(b'}') {
                if max < min {
                    return Err(self.err(10, pos, "Invalid content of repeat range."));
                }
                return Ok(Some((min, max)));
            }
        }
        self.i = a;
        Ok(None)
    }
    fn until(&mut self, end: u8) -> Option<Vec<u8>> {
        let a = self.i;
        let n = self.p[a..].iter().position(|&b| b == end)?;
        self.i += n + 1;
        Some(self.p[a..a + n].to_vec())
    }
    fn group(&mut self, a: usize) -> Result<usize> {
        let old = self.flags;
        let mut capture = true;
        let mut look = None;
        let mut behind = false;
        let mut atomic = false;
        let mut cond = None;
        let mut test = None;
        let mut reset = false;
        if self.eat(b'*') {
            let name = self.until(b')').ok_or_else(|| self.err(20, a, EXT))?;
            return Ok(self.push(Verb(match name.as_slice() {
                b"FAIL" | b"F" => b'F',
                b"ACCEPT" => b'A',
                b"PRUNE" => b'P',
                b"COMMIT" => b'C',
                b"THEN" => b'T',
                b"SKIP" => b'S',
                _ => return Err(self.err(20, a, EXT)),
            })));
        }
        if self.eat(b'?') {
            capture = false;
            match self.take() {
                Some(b':') => (),
                Some(b'|') => reset = true,
                Some(b'>') => atomic = true,
                Some(b'#') => {
                    self.until(b')').ok_or_else(|| self.err(20, a, EXT))?;
                    return Ok(self.push(Seq(vec![])));
                }
                Some(b'=' | b'!') => look = Some(self.p[self.i - 1] == b'='),
                Some(b'<') if matches!(self.peek(), Some(b'=' | b'!')) => {
                    behind = true;
                    look = Some(self.take() == Some(b'='))
                }
                Some(c @ (b'<' | b'\'')) => {
                    let name = self.until(if c == b'<' { b'>' } else { c }).ok_or_else(|| self.err(20, a, EXT))?;
                    self.re.names.entry(name).or_default().push(self.re.groups.len());
                    capture = true
                }
                Some(b'(') => {
                    if self.peek() == Some(b'?') {
                        if ![b"?=".as_slice(), b"?!", b"?<=", b"?<!"].iter().any(|x| self.p[self.i..].starts_with(x)) {
                            return Err(self.err(20, a + 2, EXT));
                        }
                        test = Some(self.group(a + 2)?);
                        cond = Some(0)
                    } else {
                        let name = self.until(b')').ok_or_else(|| self.err(20, a + 2, EXT))?;
                        let name = match name.as_slice() {
                            [b'<', inner @ .., b'>'] | [39, inner @ .., 39] => inner,
                            other => other,
                        };
                        cond = Some(match name {
                            b"R" => usize::MAX,
                            b"DEFINE" => usize::MAX - 1,
                            _ => std::str::from_utf8(name)
                                .ok()
                                .and_then(|x| x.parse().ok())
                                .or_else(|| self.re.names.get(name).map(|ids| ids[0]))
                                .unwrap_or(usize::MAX - 1),
                        });
                    }
                    if self.peek().is_none() {
                        return Err(self.err(20, a + 2, EXT));
                    }
                    if self.quantifier()?.is_some() {
                        return Err(self.err(
                            13,
                            a + 2,
                            "A repetition operator cannot be applied to a zero-width assertion.",
                        ));
                    }
                }
                Some(b'R') if self.eat(b')') => return Ok(self.push(Call(0))),
                Some(b'&') => {
                    let name = self.until(b')').ok_or_else(|| self.err(20, a, EXT))?;
                    let id = self.push(Call(usize::MAX));
                    self.forward.push((id, name));
                    return Ok(id);
                }
                Some(sign @ (b'-' | b'+')) if self.peek().is_some_and(|b| b.is_ascii_digit()) => {
                    let n = self.number(10, 20).unwrap();
                    let count = self.re.groups.len();
                    let idx = if sign == b'-' { count.saturating_sub(n) } else { count.saturating_add(n) - 1 };
                    if n == 0 && sign == b'-' {
                        return Err(self.err(20, a, EXT));
                    }
                    if n == 0 || idx == 0 || !self.eat(b')') {
                        return Err(self.err(20, a, "An invalid or unterminated recursive sub-expression."));
                    }
                    return Ok(self.push(Call(idx)));
                }
                Some(b'+') => return Err(self.err(20, a, "An invalid or unterminated recursive sub-expression.")),
                Some(b'0'..=b'9') => {
                    self.i -= 1;
                    let n = self.number(10, 20).unwrap();
                    if !self.eat(b')') {
                        return Err(self.err(
                            20,
                            a,
                            "The recursive sub-expression refers to an invalid marking group, or is unterminated.",
                        ));
                    }
                    return Ok(self.push(Call(n)));
                }
                Some(b'i' | b'm' | b's' | b'x' | b'-') => {
                    self.i -= 1;
                    let mut on = true;
                    loop {
                        match self.take() {
                            Some(b'i') => self.flags.icase = on,
                            Some(b'm') => self.flags.multi = on,
                            Some(b's') => self.flags.dot = on,
                            Some(b'x') => self.flags.space = on,
                            Some(b'-') => on = false,
                            Some(b':') => break,
                            Some(b')') => return Ok(self.push(Seq(vec![]))),
                            None => return Err(self.err(8, a, OPEN)),
                            _ => return Err(self.err(20, a, EXT)),
                        }
                    }
                }
                _ => return Err(self.err(20, a, EXT)),
            }
        }
        let n = self.re.groups.len();
        if capture {
            self.re.groups.push(0)
        }
        let start = self.i;
        let body = self.expr(reset)?;
        if !self.eat(b')') {
            return Err(self.err(8, self.i, OPEN));
        }
        self.flags = old;
        if capture {
            let id = self.push(Save(n, body));
            self.re.groups[n] = id;
            return Ok(id);
        }
        if atomic && start + 1 == self.i {
            return Err(self.err(20, a, "Invalid or empty zero width assertion."));
        }
        if atomic {
            return Ok(self.push(Atomic(body)));
        }
        if let Some(positive) = look {
            if positive && start + 1 == self.i {
                return Err(self.err(20, a, "Invalid or empty zero width assertion."));
            }
            let width = if behind {
                self.width(body)
                    .ok_or_else(|| error(2, "Invalid lookbehind assertion encountered in the regular expression."))?
            } else {
                0
            };
            return Ok(self.push(Look(body, positive, width)));
        }
        let assertion = test;
        if let Some(test) = cond {
            let (yes, no) = match &self.re.nodes[body] {
                Alt(v) if v.len() == 2 => (v[0], v[1]),
                Alt(_) => {
                    return Err(self.err(
                        2,
                        a + 2,
                        "More than one alternation operator | was encountered inside a conditional expression.",
                    ));
                }
                _ => (body, self.push(Seq(vec![]))),
            };
            return Ok(self.push(if let Some(t) = assertion { Test(t, yes, no) } else { Cond(test, yes, no) }));
        }
        Ok(body)
    }
    fn width(&self, id: usize) -> Option<usize> {
        match &self.re.nodes[id] {
            Byte(_) => Some(1),
            Anchor(_) | Look(..) => Some(0),
            Save(_, x) | Atomic(x) => self.width(*x),
            Seq(v) => v.iter().try_fold(0usize, |a, &i| a.checked_add(self.width(i)?)),
            Alt(v) => {
                let n = self.width(v[0])?;
                v[1..].iter().all(|&i| self.width(i) == Some(n)).then_some(n)
            }
            Repeat(x, m, n, _) if m == n => self.width(*x)?.checked_mul(*m),
            _ => None,
        }
    }
    fn add(&self, set: &mut Set, c: u8) {
        set.add(c);
        if self.flags.icase {
            set.add(c.to_ascii_uppercase());
            set.add(c.to_ascii_lowercase())
        }
    }
    fn literal(&mut self, c: u8) -> usize {
        let mut set = Set::default();
        self.add(&mut set, c);
        self.push(Byte(set))
    }
    fn escape(&mut self, a: usize) -> Result<usize> {
        let c = self.take().ok_or_else(|| self.err(5, self.i, "Incomplete escape sequence found."))?;
        Ok(match c {
            b'A' | b'Z' | b'z' | b'G' | b'K' | b'b' | b'B' | b'<' | b'>' => self.push(Anchor(c)),
            b'`' => self.push(Anchor(b'A')),
            b'\'' => self.push(Anchor(b'z')),
            b'R' => self.push(Newline),
            b'X' => self.push(Grapheme),
            b'C' => self.push(Byte(Set([u64::MAX; 4]))),
            b'1'..=b'9' => self.push(Ref((c - b'0') as usize, self.flags.icase)),
            b'g' | b'k' => {
                let end = match self.peek() {
                    Some(b'<') => Some(b'>'),
                    Some(b'{') => Some(b'}'),
                    Some(b'\'') => Some(b'\''),
                    _ => None,
                };
                if end.is_some() {
                    self.i += 1
                }
                if self.peek().is_none() {
                    return Err(self.err(5, self.i, r"Incomplete \g escape found."));
                }
                let relative = self.eat(b'-');
                if self.peek().is_none() {
                    return Err(self.err(5, self.i, r"Incomplete \g escape found."));
                }
                let bad = "Invalid back reference: specified capturing group does not exist.";
                if let Some(n) = self.number(10, 20) {
                    let n = if relative { self.re.groups.len().saturating_sub(n) } else { n };
                    if n == 0 {
                        return Err(self.err(6, self.i - 1, bad));
                    }
                    if end.is_some() && self.peek().is_none() {
                        return Err(self.err(5, self.i, r"Incomplete \g escape found."));
                    }
                    if let Some(end) = end
                        && !self.eat(end)
                    {
                        return Err(self.err(6, self.i, bad));
                    }
                    self.push(Ref(n, self.flags.icase))
                } else if let Some(end) = end {
                    let name = self.until(end).ok_or_else(|| self.err(6, self.p.len(), bad))?;
                    if !self.re.names.contains_key(&name) {
                        return Err(self.err(6, self.i - 1, bad));
                    }
                    self.push(Named(name, self.flags.icase))
                } else if relative {
                    self.push(Ref(usize::MAX, self.flags.icase))
                } else {
                    return Err(self.err(6, self.i, bad));
                }
            }
            _ => {
                let mut set = Set::default();
                if let Some(b) = self.escaped_byte(c, a, &mut set)? {
                    self.add(&mut set, b)
                }
                self.push(Byte(set))
            }
        })
    }
    fn escaped_byte(&mut self, c: u8, a: usize, set: &mut Set) -> Result<Option<u8>> {
        Ok(Some(match c {
            b'1'..=b'9' => return Err(self.err(5, a, "Invalid octal escape sequence.")),
            b'N' => {
                let bad = "Invalid or unterminated escape sequence.";
                if !self.eat(b'{') {
                    return Err(self.err(5, a, bad));
                }
                let name = self.until(b'}').ok_or_else(|| self.err(5, a, bad))?;
                if multi_collating(&name) {
                    return Err(self.err(5, a, bad));
                }
                collating(&name).ok_or_else(|| self.err(3, a, "Invalid collation character."))?
            }
            b'a' => 7,
            b'b' => 8,
            b'e' => 27,
            b'f' => 12,
            b'n' => 10,
            b'r' => 13,
            b't' => 9,
            b'c' => self.take().ok_or_else(|| self.err(5, a, "ASCII escape sequence terminated prematurely."))? % 32,
            b'0' => {
                let n = self.number(8, 3).unwrap_or(0);
                if n > 127 {
                    return Err(self.err(5, a, "Octal escape sequence is invalid."));
                }
                n as u8
            }
            b'x' => {
                if self.peek().is_none() {
                    return Err(self.err(5, a, "Hexadecimal escape sequence terminated prematurely."));
                }
                let brace = self.eat(b'{');
                let n = self.number(16, if brace { 20 } else { 2 });
                if brace && self.peek().is_none() && n.is_none() {
                    return Err(self.err(5, a, "Missing } in hexadecimal escape sequence."));
                }
                if brace && (n.is_none_or(|v| v > 127) || !self.eat(b'}')) {
                    return Err(self.err(10, a, "Hexadecimal escape sequence was invalid."));
                }
                n.ok_or_else(|| self.err(5, a, "Escape sequence did not encode a valid character."))?
                    .try_into()
                    .map_err(|_| self.err(10, a, "Hexadecimal escape sequence was invalid."))?
            }
            b'l' | b'L' | b'u' | b'U' | b'd' | b'D' | b'w' | b'W' | b's' | b'S' | b'h' | b'H' | b'v' | b'V' | b'p'
            | b'P' => {
                let name = if matches!(c, b'p' | b'P') {
                    if self.eat(b'{') {
                        self.until(b'}').ok_or_else(|| {
                            self.err(5, self.p.len(), "Closing } missing from property escape sequence.")
                        })?
                    } else {
                        vec![self.take().ok_or_else(|| self.err(5, self.i, "Incomplete property escape found."))?]
                    }
                } else {
                    vec![c.to_ascii_lowercase()]
                };
                if !self.property(set, &name, c.is_ascii_uppercase()) {
                    return Err(self.err(
                        4,
                        self.i,
                        "Escape sequence was neither a valid property nor a valid character class name.",
                    ));
                }
                return Ok(None);
            }
            _ => c,
        }))
    }
    fn property(&self, set: &mut Set, name: &[u8], neg: bool) -> bool {
        let name = name.to_ascii_lowercase();
        for b in 0u8..=255 {
            let yes = match name.as_slice() {
                b"d" | b"digit" => b.is_ascii_digit(),
                b"w" | b"word" => word(b),
                b"s" | b"space" => b.is_ascii_whitespace() || b == 11,
                b"h" => matches!(b, 9 | 32),
                b"blank" => matches!(b, 9 | 11 | 32),
                b"v" => matches!(b, 10..=13),
                b"alpha" => b.is_ascii_alphabetic(),
                b"alnum" => b.is_ascii_alphanumeric(),
                b"lower" | b"l" => b.is_ascii_lowercase() || self.flags.icase && b.is_ascii_uppercase(),
                b"upper" | b"u" => b.is_ascii_uppercase() || self.flags.icase && b.is_ascii_lowercase(),
                b"xdigit" => b.is_ascii_hexdigit(),
                b"cntrl" => b.is_ascii_control(),
                b"graph" => b.is_ascii_graphic(),
                b"punct" => b.is_ascii_punctuation(),
                b"print" => b.is_ascii_graphic() || b == 32,
                b"unicode" => false,
                _ => return false,
            };
            if yes != neg {
                set.add(b)
            }
        }
        true
    }
    fn member(&mut self, set: &mut Set) -> Result<Option<u8>> {
        let a = self.i;
        let c = self.take().ok_or_else(|| self.err(7, self.i, "Unmatched [ or [^ in character class declaration."))?;
        if c == b'\\' {
            let esc = self.take().ok_or_else(|| self.err(5, self.i, "Escape sequence terminated prematurely."))?;
            return self.escaped_byte(esc, a, set);
        }
        if c == b'['
            && let Some(mark @ (b':' | b'.' | b'=')) = self.peek()
        {
            self.i += 1;
            let pos = self.i;
            let Some(n) = self.p[pos..].windows(2).position(|w| w == [mark, b']']) else {
                return Err(if mark == b'.' {
                    self.err(3, pos, "Invalid collation character.")
                } else {
                    self.err(7, self.p.len(), SHORT_CLASS)
                });
            };
            let name = &self.p[pos..pos + n];
            self.i = pos + n + 2;
            if mark == b':' {
                let neg = name.starts_with(b"^");
                if !self.property(set, &name[usize::from(neg)..], neg) {
                    return Err(self.err(4, pos, CLASS));
                }
                return Ok(None);
            }
            if mark == b'=' && self.i == self.p.len() {
                return Err(self.err(8, self.i, if self.depth > 1 { OPEN } else { CLOSE }));
            }
            if let Some(b) = collating(name) {
                if mark == b'=' {
                    set.add(b.to_ascii_uppercase());
                    set.add(b.to_ascii_lowercase())
                }
                return Ok(Some(b));
            }
            if multi_collating(name) {
                self.pairs.push([name[0], name[1]]);
                return Ok(None);
            }
            return Err(self.err(3, pos, "Invalid collation character."));
        }
        Ok(Some(c))
    }
    fn class(&mut self, _a: usize) -> Result<usize> {
        for (suffix, c) in [(b"[:<:]]", b'<'), (b"[:>:]]", b'>')] {
            if self.p[self.i..].starts_with(suffix) {
                self.i += suffix.len();
                return Ok(self.push(Anchor(c)));
            }
        }

        if self.peek().is_none() {
            return Err(self.err(7, self.i, SHORT_SET));
        }
        let neg = self.eat(b'^');
        let first = self.i;
        let mut set = Set::default();
        let mut bad = false;
        if self.peek().is_none() {
            return Err(self.err(8, self.i, if self.depth > 1 { OPEN } else { CLOSE }));
        }
        loop {
            let before = self.pairs.len();
            let start = self.i;
            if self.p[start..] == *b"[" {
                return Err(self.err(7, start + 1, SHORT_CLASS));
            }
            let member = self.member(&mut set)?;
            if member.is_none() && self.peek().is_none() && before == self.pairs.len() {
                return Err(self.err(8, self.i, if self.depth > 1 { OPEN } else { CLOSE }));
            }
            let low_pair = self.pairs.len() > before;
            if let Some(lo) = member.or_else(|| low_pair.then(|| self.pairs[before][0])) {
                if self.peek() == Some(b'-') && self.p.get(self.i + 1).is_some_and(|&b| b != b']') {
                    self.i += 1;
                    let before = self.pairs.len();
                    if self.p[self.i..] == *b"[" {
                        return Err(self.err(3, self.i + 1, "Invalid collation character."));
                    }
                    if start != first && self.peek() == Some(b'-') {
                        return Err(self.err(11, self.i + 1, "Invalid range end in character class"));
                    }
                    let hi = self
                        .member(&mut set)?
                        .or_else(|| self.pairs.get(before).map(|p| p[0]))
                        .ok_or_else(|| self.err(4, (self.i + 1).min(self.p.len()), CLASS))?;
                    bad |= lo > hi;
                    for b in u16::from(lo) + u16::from(low_pair)..=u16::from(hi) {
                        self.add(&mut set, b as u8)
                    }
                    if self.peek().is_none() {
                        return Err(self.err(8, self.i, if self.depth > 1 { OPEN } else { CLOSE }));
                    }
                } else if !low_pair {
                    self.add(&mut set, lo)
                }
            }
            if self.peek() == Some(b'-') && self.p.get(self.i + 1).is_some_and(|&b| b != b']') {
                return Err(self.err(11, self.i + 1, "Invalid range end in character class"));
            }
            if self.eat(b']') {
                break;
            }
        }
        if bad {
            return Err(self.err(4, self.i, CLASS));
        }
        if !self.pairs.is_empty() {
            let pairs = std::mem::take(&mut self.pairs);
            return Ok(self.push(Collate(set, pairs, neg)));
        }
        if neg {
            set.invert()
        }
        Ok(self.push(Byte(set)))
    }
}

// POSIX names in byte order (regex_traits_defaults.hpp).
fn collating(name: &[u8]) -> Option<u8> {
    if let [b] = name {
        return Some(*b);
    }
    const NAMES: &str = "NUL SOH STX ETX EOT ENQ ACK alert backspace tab newline vertical-tab form-feed carriage-return SO SI DLE DC1 DC2 DC3 DC4 NAK SYN ETB CAN EM SUB ESC IS4 IS3 IS2 IS1 space exclamation-mark quotation-mark number-sign dollar-sign percent-sign ampersand apostrophe left-parenthesis right-parenthesis asterisk plus-sign comma hyphen period slash zero one two three four five six seven eight nine colon semicolon less-than-sign equals-sign greater-than-sign question-mark commercial-at A B C D E F G H I J K L M N O P Q R S T U V W X Y Z left-square-bracket backslash right-square-bracket circumflex underscore grave-accent a b c d e f g h i j k l m n o p q r s t u v w x y z left-curly-bracket vertical-line right-curly-bracket tilde DEL";
    NAMES.split_ascii_whitespace().position(|x| x.as_bytes() == name).map(|n| n as u8)
}

fn multi_collating(name: &[u8]) -> bool {
    matches!(
        name,
        b"ae"
            | b"Ae"
            | b"AE"
            | b"ch"
            | b"Ch"
            | b"CH"
            | b"ll"
            | b"Ll"
            | b"LL"
            | b"ss"
            | b"Ss"
            | b"SS"
            | b"nj"
            | b"Nj"
            | b"NJ"
            | b"dz"
            | b"Dz"
            | b"DZ"
            | b"lj"
            | b"Lj"
            | b"LJ"
    )
}
