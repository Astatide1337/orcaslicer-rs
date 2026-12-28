//! `boost::regex_replace` with its Perl style replacement text.
use fancy_regex::{Captures, Regex};

#[derive(Clone, Copy, PartialEq)]
enum Case {
    Copy,
    Lower,
    Upper,
    NextLower,
    NextUpper,
}
struct Formatter<'a> {
    text: &'a [u8],
    format: &'a [u8],
    groups: &'a Captures<'a, str>,
    /// Where the search for this match began.
    from: usize,
    i: usize,
    case: Case,
    /// The case to go back to after one character.
    restore: Case,
    out: Vec<u8>,
}

pub(super) fn replace_all(regex: &Regex, text: &str, format: &str) -> Result<String, fancy_regex::Error> {
    let mut out = Vec::with_capacity(text.len());
    let mut from = 0;
    // An empty match may not follow at the end of an empty match.
    let mut start = 0;
    while start <= text.len()
        && let Some(groups) = regex.captures_from_pos(text, start)?
    {
        let whole = groups.get(0).expect("the whole match");
        out.extend(&text.as_bytes()[from..whole.start()]);
        let mut formatter = Formatter {
            text: text.as_bytes(),
            format: format.as_bytes(),
            groups: &groups,
            from,
            i: 0,
            case: Case::Copy,
            restore: Case::Copy,
            out,
        };
        formatter.run();
        out = formatter.out;
        from = whole.end();
        start = from;
        if whole.start() == whole.end() {
            start += text[from..].chars().next().map_or(1, char::len_utf8)
        }
    }
    out.extend(&text.as_bytes()[from..]);
    Ok(String::from_utf8_lossy(&out).into_owned())
}

impl Formatter<'_> {
    fn peek(&self) -> Option<u8> {
        self.format.get(self.i).copied()
    }
    fn put(&mut self, b: u8) {
        self.out.push(match self.case {
            Case::Copy => b,
            Case::Lower | Case::NextLower => b.to_ascii_lowercase(),
            Case::Upper | Case::NextUpper => b.to_ascii_uppercase(),
        });
        if matches!(self.case, Case::NextLower | Case::NextUpper) {
            self.case = self.restore
        }
    }
    fn put_range(&mut self, from: usize, to: usize) {
        for i in from..to {
            self.put(self.text[i])
        }
    }
    fn put_group(&mut self, n: usize) {
        if let Some(m) = self.groups.get(n) {
            self.put_range(m.start(), m.end())
        }
    }
    fn put_prefix(&mut self) {
        self.put_range(self.from, self.groups.get(0).map_or(self.from, |m| m.start()))
    }
    fn put_suffix(&mut self) {
        self.put_range(self.groups.get(0).map_or(self.text.len(), |m| m.end()), self.text.len())
    }
    fn put_last_group(&mut self) {
        self.put_group((self.groups.len() - 1).max(1))
    }
    fn number(&mut self, max_digits: usize, radix: u32) -> Option<usize> {
        let digits =
            self.format[self.i..].iter().take(max_digits).take_while(|&&b| (b as char).is_digit(radix)).count();
        let s = std::str::from_utf8(&self.format[self.i..self.i + digits]).ok()?;
        let n = i32::from_str_radix(s, radix).ok()?;
        self.i += digits;
        Some(n as usize)
    }
    fn run(&mut self) {
        while let Some(b) = self.peek() {
            self.i += 1;
            match b {
                b'\\' => self.escape(),
                b'$' => self.variable(),
                _ => self.put(b),
            }
        }
    }
    fn variable(&mut self) {
        let Some(b) = self.peek() else { return self.put(b'$') };
        let start = self.i;
        self.i += 1;
        match b {
            b'&' => return self.put_group(0),
            b'`' => return self.put_prefix(),
            b'\'' => return self.put_suffix(),
            b'$' => return self.put(b'$'),
            b'+' => {
                if self.peek() == Some(b'{')
                    && let Some(len) = self.format[self.i..].iter().position(|&b| b == b'}')
                {
                    let name = String::from_utf8_lossy(&self.format[self.i + 1..self.i + len]).into_owned();
                    self.i += len + 1;
                    if let Some(m) = self.groups.name(&name) {
                        self.put_range(m.start(), m.end())
                    }
                    return;
                }
                return self.put_last_group();
            }
            _ => {}
        }
        let brace = b == b'{';
        self.i = start + usize::from(brace);
        let n = self.number(usize::MAX, 10);
        if let Some(n) = n
            && (!brace || self.peek() == Some(b'}'))
        {
            self.i += usize::from(brace);
            return self.put_group(n);
        }
        if n.is_none() && self.verb(brace) {
            return;
        }
        self.i = start;
        self.put(b'$')
    }
    /// The long names of Perl's variables.
    fn verb(&mut self, brace: bool) -> bool {
        self.i += usize::from(brace && self.peek() == Some(b'^'));
        const VERBS: [&str; 6] = ["MATCH", "PREMATCH", "POSTMATCH", "LAST_PAREN_MATCH", "LAST_SUBMATCH_RESULT", "^N"];
        let Some(verb) = VERBS.iter().find(|v| self.format[self.i..].starts_with(v.as_bytes())) else { return false };
        let end = self.i + verb.len();
        if brace && self.format.get(end) != Some(&b'}') {
            return false;
        }
        self.i = end + usize::from(brace);
        match *verb {
            "MATCH" => self.put_group(0),
            "PREMATCH" => self.put_prefix(),
            "POSTMATCH" => self.put_suffix(),
            "LAST_PAREN_MATCH" => self.put_last_group(),
            _ => {
                if let Some(m) = self.groups.iter().skip(1).flatten().max_by_key(|m| m.end()) {
                    self.put_range(m.start(), m.end())
                }
            }
        }
        true
    }
    fn escape(&mut self) {
        let Some(b) = self.peek() else { return self.put(b'\\') };
        self.i += 1;
        match b {
            b'a' => self.put(7),
            b'f' => self.put(12),
            b'n' => self.put(b'\n'),
            b'r' => self.put(b'\r'),
            b't' => self.put(b'\t'),
            b'v' => self.put(11),
            b'e' => self.put(27),
            b'c' => match self.peek() {
                Some(c) => {
                    self.i += 1;
                    self.put(c % 32)
                }
                None => self.put(b'c'),
            },
            b'x' if self.peek() == Some(b'{') => {
                let start = self.i;
                self.i += 1;
                match self.number(usize::MAX, 16) {
                    None => {
                        self.put(b'x');
                        self.put(b'{')
                    }
                    Some(n) if self.peek() == Some(b'}') => {
                        self.i += 1;
                        self.put(n as u8)
                    }
                    Some(_) => {
                        self.i = start;
                        self.put(b'x')
                    }
                }
            }
            b'x' => match self.number(2, 16) {
                Some(n) => self.put(n as u8),
                None => self.put(b'x'),
            },
            b'l' | b'u' => {
                self.restore = self.case;
                self.case = if b == b'l' { Case::NextLower } else { Case::NextUpper }
            }
            b'L' => self.case = Case::Lower,
            b'U' => self.case = Case::Upper,
            b'E' => self.case = Case::Copy,
            b'1'..=b'9' => self.put_group((b - b'0').into()),
            b'0' => {
                self.i -= 1;
                let n = self.number(4, 8).unwrap_or(0);
                self.put(n as u8)
            }
            _ => self.put(b),
        }
    }
}
