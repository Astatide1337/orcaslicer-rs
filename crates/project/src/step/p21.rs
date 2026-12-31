//! Bounded ISO 10303-21 DATA reader. Entity references stay as IDs until
//! transfer, so cycles and forward references do not recurse through the graph.
use super::{MANY, Result, bad};
use std::collections::BTreeMap;
pub struct Exchange {
    pub entities: BTreeMap<u64, Entity>,
}
pub struct Entity {
    pub records: Vec<Record>,
}
pub struct Record {
    pub name: String,
    pub params: Vec<Value>,
}
pub enum Value {
    Ref(u64),
    Real(f64),
    Str(String),
    Enum(String),
    List(Vec<Value>),
    Other,
}
struct Parser<'a> {
    s: &'a str,
    left: usize,
}
impl<'a> Parser<'a> {
    fn skip(&mut self) -> Result<()> {
        loop {
            self.s = self.s.trim_start();
            if !self.s.starts_with("/*") {
                return Ok(());
            }
            self.s = self.s[2..].split_once("*/").ok_or_else(bad)?.1;
        }
    }
    fn take(&mut self, c: char) -> Result<bool> {
        self.skip()?;
        if let Some(t) = self.s.strip_prefix(c) {
            self.s = t;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn need(&mut self, c: char) -> Result<()> {
        if self.take(c)? { Ok(()) } else { Err(bad()) }
    }
    fn word(&mut self) -> Result<&'a str> {
        self.skip()?;
        let n = self.s.bytes().take_while(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(b)).count();
        if n == 0 {
            return Err(bad());
        }
        let (a, b) = self.s.split_at(n);
        self.s = b;
        Ok(a)
    }
    fn string(&mut self) -> Result<String> {
        let mut out = String::new();
        loop {
            let (part, rest) = self.s.split_once('\'').ok_or_else(bad)?;
            out.push_str(part);
            if let Some(t) = rest.strip_prefix('\'') {
                self.s = t;
                out.push('\'');
            } else {
                self.s = rest;
                break;
            }
        }
        let mut rest = out.as_str();
        let mut decoded = String::new();
        while let Some((prefix, tail)) = rest.split_once("\\X2\\") {
            decoded.push_str(prefix);
            let (hex, t) = tail.split_once("\\X0\\").ok_or_else(bad)?;
            if !hex.is_ascii() || hex.len() % 4 != 0 {
                return Err(bad());
            }
            let units = (0..hex.len())
                .step_by(4)
                .map(|i| u16::from_str_radix(&hex[i..i + 4], 16).map_err(|_| bad()))
                .collect::<Result<Vec<_>>>()?;
            decoded.push_str(&String::from_utf16(&units).map_err(|_| bad())?);
            rest = t;
        }
        decoded.push_str(rest);
        Ok(decoded)
    }
    fn list(&mut self, depth: usize) -> Result<Vec<Value>> {
        if depth > 48 {
            return Err(bad());
        }
        self.need('(')?;
        let mut values = vec![];
        if self.take(')')? {
            return Ok(values);
        }
        loop {
            self.left = self.left.checked_sub(1).ok_or_else(bad)?;
            self.skip()?;
            let v = if self.take('#')? {
                Value::Ref(self.word()?.parse().map_err(|_| bad())?)
            } else if self.take('$')? || self.take('*')? {
                Value::Other
            } else if self.take('\'')? {
                Value::Str(self.string()?)
            } else if self.s.starts_with('(') {
                Value::List(self.list(depth + 1)?)
            } else {
                let w = self.word()?;
                if w.starts_with('.') && w.ends_with('.') && w.len() > 2 {
                    Value::Enum(w[1..w.len() - 1].to_ascii_uppercase())
                } else if w.as_bytes()[0].is_ascii_alphabetic() {
                    self.list(depth + 1)?;
                    Value::Other
                } else {
                    let n: f64 = w.parse().map_err(|_| bad())?;
                    if !n.is_finite() {
                        return Err(bad());
                    }
                    Value::Real(n)
                }
            };
            values.push(v);
            if self.take(')')? {
                return Ok(values);
            }
            self.need(',')?;
        }
    }
}
pub fn parse(data: &[u8]) -> Result<Exchange> {
    let input = std::str::from_utf8(data).map_err(|_| bad())?;
    let (_, s) = input.split_once("DATA;").ok_or_else(bad)?;
    let mut p = Parser { s, left: 10 * MANY };
    let mut entities = BTreeMap::new();
    while p.take('#')? {
        if entities.len() >= MANY {
            return Err(bad());
        }
        let id = p.word()?.parse().map_err(|_| bad())?;
        p.need('=')?;
        let complex = p.take('(')?;
        let mut records = vec![];
        loop {
            if records.len() >= 64 {
                return Err(bad());
            }
            records.push(Record { name: p.word()?.to_ascii_uppercase(), params: p.list(0)? });
            if !complex || p.take(')')? {
                break;
            }
        }
        p.need(';')?;
        if entities.insert(id, Entity { records }).is_some() {
            return Err(bad());
        }
    }
    if !p.s.starts_with("ENDSEC;") {
        return Err(bad());
    }
    Ok(Exchange { entities })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strings_and_invalid_records() {
        let x = parse(br"DATA; /* entity */ #1=PRODUCT('it''s \X2\00E9\X0\',#3); ENDSEC;").unwrap();
        assert!(matches!(&x.entities[&1].records[0].params[0], Value::Str(s) if s=="it's é"));
        assert!(parse(b"DATA;#2=A(); #2=B();ENDSEC;").is_err());
        assert!(parse(format!("DATA;#2=A({}1{}); ENDSEC;", "(".repeat(1000), ")".repeat(1000)).as_bytes()).is_err());
    }
}
