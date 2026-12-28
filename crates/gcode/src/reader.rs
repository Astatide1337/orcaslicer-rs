//! GCodeReader.cpp. Keep parsed doubles separate from the reader's float positions.
use orca_config::static_config::PrintConfig;
use std::{borrow::Cow, io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
    E,
    F,
    I,
    J,
    P,
}
pub const AXES: [Axis; 8] = [Axis::X, Axis::Y, Axis::Z, Axis::E, Axis::F, Axis::I, Axis::J, Axis::P];
const LETTERS: &[u8; 8] = b"XYZEFIJP";
fn words(raw: &str) -> impl Iterator<Item = &str> {
    raw.split(';').next().unwrap_or_default().split([' ', '\t']).filter(|s| !s.is_empty())
}
fn number(s: &str) -> Option<f64> {
    if s.starts_with('+') { None } else { s.parse().ok() }
}
#[derive(Clone)]
pub struct GCodeLine<'a> {
    pub raw: Cow<'a, str>,
    mask: u16,
    values: [f64; 8],
}
impl<'a> GCodeLine<'a> {
    pub fn parse(raw: &'a str) -> Self {
        let mut line = Self { raw: Cow::Borrowed(raw), mask: 0, values: [0.; 8] };
        for word in words(raw).skip(1) {
            let a = word.as_bytes()[0];
            if !a.is_ascii_uppercase() {
                continue;
            }
            if let Some(v) = number(&word[1..]) {
                if let Some(i) = LETTERS.iter().position(|&c| c == a) {
                    line.values[i] = v;
                    line.mask |= 1 << i;
                } else {
                    line.mask |= 1 << 8;
                }
            }
        }
        line
    }
    pub fn cmd(&self) -> &str {
        words(&self.raw).next().unwrap_or_default()
    }
    pub fn comment(&self) -> &str {
        self.raw.split_once(';').map_or("", |(_, s)| s)
    }
    pub fn has(&self, a: Axis) -> bool {
        self.mask & (1 << a as usize) != 0
    }
    pub fn has_unknown_axis(&self) -> bool {
        self.mask & 256 != 0
    }
    pub fn precise_value(&self, a: Axis) -> f64 {
        self.values[a as usize]
    }
    pub fn value(&self, a: Axis) -> f32 {
        self.precise_value(a) as f32
    }
    pub fn axis_pos(&self, a: char) -> Option<&str> {
        let w = words(&self.raw).skip(1).find(|w| w.starts_with(a))?;
        Some(&self.raw[w.as_ptr() as usize - self.raw.as_ptr() as usize..])
    }
    pub fn has_value(&self, a: char) -> Option<f32> {
        words(&self.raw)
            .skip(1)
            .filter_map(|w| w.strip_prefix(a))
            .find_map(|s| if s.is_empty() { Some(0.) } else { s.parse::<f64>().ok().map(|v| v as f32) })
    }
    pub fn new_value(&self, r: &GCodeReader, a: Axis) -> f32 {
        if self.has(a) { self.value(a) } else { r.position[a as usize] }
    }
    pub fn dist(&self, r: &GCodeReader, a: Axis) -> f32 {
        if self.has(a) { self.value(a) - r.position[a as usize] } else { 0. }
    }
    pub fn dist_xy(&self, r: &GCodeReader) -> f32 {
        let x = self.dist(r, Axis::X);
        let y = self.dist(r, Axis::Y);
        (x * x + y * y).sqrt()
    }
    fn motion(&self) -> bool {
        matches!(self.cmd(), "G1" | "G2" | "G3")
    }
    pub fn extruding(&self, r: &GCodeReader) -> bool {
        self.motion() && self.dist(r, Axis::E) > 0.
    }
    pub fn retracting(&self, r: &GCodeReader) -> bool {
        self.motion() && self.dist(r, Axis::E) < 0.
    }
    pub fn travel(&self) -> bool {
        self.motion() && !self.has(Axis::E)
    }
    pub fn set(&mut self, a: Axis, v: f32, digits: usize) {
        let letter = if a == Axis::P { 'E' } else { LETTERS[a as usize] as char };
        let key = format!(" {letter}");
        let value = format!("{v:.digits$}");
        let present = self.has(a);
        let raw = self.raw.to_mut();
        if present {
            // Upstream searches for literal spaces, even when the parser accepted tabs.
            let start = raw.find(&key).map_or(1, |i| i + 2);
            let end = raw
                .as_bytes()
                .iter()
                .enumerate()
                .skip(start + 1)
                .find(|(_, b)| **b == b' ')
                .map_or(raw.len(), |(i, _)| i);
            if raw.is_char_boundary(start) {
                raw.replace_range(start..end, &value);
            }
        } else {
            let pos = raw.find(' ').unwrap_or(raw.len());
            raw.insert_str(pos, &format!("{key}{value}"));
        }
        self.values[a as usize] = v.into();
        self.mask |= 1 << a as usize;
    }
}
#[derive(Clone)]
pub struct GCodeReader {
    pub position: [f32; 8],
    pub relative_e: bool,
    parsing: bool,
}
impl GCodeReader {
    pub fn new(c: &PrintConfig) -> Self {
        Self { position: [0.; 8], relative_e: c.use_relative_e_distances, parsing: true }
    }
    pub fn reset(&mut self) {
        self.position.fill(0.);
    }
    pub fn quit_parsing(&mut self) {
        self.parsing = false;
    }
    pub fn parse_line(&mut self, raw: &str, callback: impl FnOnce(&mut Self, &GCodeLine<'_>)) {
        let line = GCodeLine::parse(raw.split(['\r', '\n', '\0']).next().unwrap_or(""));
        if line.has(Axis::E) && self.relative_e {
            self.position[Axis::E as usize] = 0.;
        }
        callback(self, &line);
        if matches!(line.cmd(), "G0" | "G1" | "G2" | "G3" | "G92") {
            for a in AXES {
                if line.has(a) {
                    self.position[a as usize] = line.value(a);
                }
            }
        }
    }
    pub fn parse_buffer(&mut self, s: &str, mut callback: impl FnMut(&mut Self, &GCodeLine<'_>)) {
        self.parsing = true;
        let mut s = s.split('\0').next().unwrap_or_default();
        while self.parsing && !s.is_empty() {
            let n = s.find(['\r', '\n']).unwrap_or(s.len());
            self.parse_line(&s[..n], &mut callback);
            s = &s[n..];
            if let Some(t) = s.strip_prefix('\r') {
                s = t;
            }
            if let Some(t) = s.strip_prefix('\n') {
                s = t;
            }
        }
    }
    pub fn parse_file(
        &mut self,
        path: &Path,
        mut callback: impl FnMut(&mut Self, &GCodeLine<'_>),
    ) -> io::Result<Vec<usize>> {
        self.parse_file_raw(path, |r, s| {
            let mut s = s.trim_start_matches([' ', '\t']);
            if s.starts_with(['N', 'n']) {
                s = s[s.find([' ', '\t', ';']).unwrap_or(s.len())..].trim_start_matches([' ', '\t']);
            }
            r.parse_line(s, &mut callback);
        })
    }
    pub fn parse_file_raw(&mut self, path: &Path, mut callback: impl FnMut(&mut Self, &str)) -> io::Result<Vec<usize>> {
        let bytes = std::fs::read(path)?;
        let mut ends = Vec::new();
        let mut pos = 0;
        self.parsing = true;
        while self.parsing && pos < bytes.len() {
            let n = bytes[pos..].iter().position(|b| matches!(b, b'\r' | b'\n')).map_or(bytes.len(), |i| pos + i);
            callback(self, &String::from_utf8_lossy(&bytes[pos..n]));
            if !self.parsing {
                break;
            }
            pos = n;
            if bytes.get(pos) == Some(&b'\r') {
                pos += 1;
                if pos % 655360 == 0 {
                    continue;
                }
            }
            if bytes.get(pos) == Some(&b'\n') {
                pos += 1;
                ends.push(pos);
            }
        }
        Ok(ends)
    }
}
