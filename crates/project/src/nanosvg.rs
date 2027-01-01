//! nanosvg.h, with which the original reads drawings: Copyright (c) 2013-14 Mikko Mononen, zlib licence.
//! The arithmetic and the handling of broken files follow it step by step. Of the colours only black is told apart.
use std::f32::consts::PI;

pub type P = [f32; 2];
type Matrix = [f32; 6];
/// Least x and y, then the greatest.
type Bounds = [f32; 4];

const IDENTITY: Matrix = [1., 0., 0., 1., 0., 0.];
/// `NSVG_KAPPA90`
const KAPPA: f32 = 0.552_284_8;
/// `NSVG_MAX_ATTR`, how deep groups can be nested
const DEEP: usize = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Paint {
    #[default]
    None,
    Color,
    LinearGradient,
    RadialGradient,
    /// A gradient that is looked up at the end.
    Named,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LineJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LineCap {
    #[default]
    Butt,
    Round,
    Square,
}

/// A start, then three points for every cubic curve.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub points: Vec<P>,
    pub closed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub id: String,
    pub visible: bool,
    pub opacity: f32,
    pub fill: Paint,
    /// The id that is asked for, also when there is no such gradient.
    pub fill_gradient: String,
    /// Filled with fully transparent black, which a model import takes for not filled.
    pub clear: bool,
    pub even_odd: bool,
    pub stroke: Paint,
    pub stroke_gradient: String,
    pub stroke_width: f32,
    pub join: LineJoin,
    pub cap: LineCap,
    pub miter_limit: f32,
    pub dashes: Vec<f32>,
    pub dash_offset: f32,
    pub paths: Vec<Path>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Image {
    pub size: P,
    pub shapes: Vec<Shape>,
}

#[derive(Clone)]
struct Attr {
    /// What a shape gets, with lengths of its own coordinates.
    style: Shape,
    matrix: Matrix,
    font_size: f32,
    black: bool,
    fill_opacity: f32,
}

#[derive(Default)]
struct Gradient {
    id: Vec<u8>,
    other: Vec<u8>,
    radial: bool,
    stops: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Min,
    Mid,
    Max,
}

struct Parser {
    attrs: Vec<Attr>,
    points: Vec<P>,
    paths: Vec<Path>,
    image: Image,
    gradients: Vec<Gradient>,
    origin: P,
    view: P,
    align: [Align; 2],
    /// Whether one scale is used for both directions, the smaller (false) or the larger one.
    slice: Option<bool>,
    dpi: f32,
    defs: bool,
}

/// Reads a drawing, `nsvgParse`. `unit` is what its numbers mean, such as "px" or "mm". Anything can be read.
pub fn parse(data: &[u8], unit: &str, dpi: f32) -> Image {
    let style = Shape {
        visible: true,
        opacity: 1.,
        fill: Paint::Color,
        stroke_width: 1.,
        miter_limit: 4.,
        ..Default::default()
    };
    let mut p = Parser {
        attrs: vec![Attr { style, matrix: IDENTITY, font_size: 0., black: true, fill_opacity: 1. }],
        points: vec![],
        paths: vec![],
        image: Image::default(),
        gradients: vec![],
        origin: [0.; 2],
        view: [0.; 2],
        align: [Align::Min; 2],
        slice: None,
        dpi,
        defs: false,
    };
    let data = &data[..data.iter().position(|c| *c == 0).unwrap_or(data.len())];
    let (mut start, mut tag) = (0, false);
    for (i, c) in data.iter().enumerate() {
        match (c, tag) {
            (b'<', false) => tag = true,
            (b'>', true) => {
                p.element(&data[start..i]);
                tag = false;
            }
            _ => continue,
        }
        start = i + 1;
    }
    p.paint();
    p.scale_to_view(unit);
    p.image
}

fn space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn trim(s: &[u8], also: impl Fn(u8) -> bool) -> &[u8] {
    &s[s.iter().position(|c| !space(*c) && !also(*c)).unwrap_or(s.len())..]
}

/// What is before the first of some characters, and the rest from there.
fn until(s: &[u8], stop: impl Fn(u8) -> bool) -> (&[u8], &[u8]) {
    s.split_at(s.iter().position(|c| stop(*c)).unwrap_or(s.len()))
}

/// At most 63 bytes, as names are kept.
fn name(s: &[u8]) -> Vec<u8> {
    s[..s.len().min(63)].to_vec()
}

fn string(s: &[u8]) -> String {
    String::from_utf8_lossy(s).into_owned()
}

fn has(s: &[u8], what: &str) -> bool {
    s.windows(what.len()).any(|w| w == what.as_bytes())
}

/// `strtoll`: the digits at the start, and how many they are.
fn digits(s: &[u8]) -> (i64, usize) {
    let n = s.iter().take_while(|c| c.is_ascii_digit()).count();
    let value = s[..n].iter().fold(0i64, |v, c| v.saturating_mul(10).saturating_add(i64::from(c - b'0')));
    (value, n)
}

/// `nsvg__atof`
fn float(s: &[u8]) -> f64 {
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let mut i = usize::from(matches!(at(0), b'+' | b'-'));
    let sign = if at(0) == b'-' { -1. } else { 1. };
    let (whole, n) = digits(&s[i..]);
    i += n;
    let (mut value, mut found) = (whole as f64, n > 0);
    if at(i) == b'.' {
        i += 1;
        let (part, n) = digits(&s[i..]);
        if n > 0 {
            value += part as f64 / 10f64.powf(n as f64);
            i += n;
            found = true;
        }
    }
    if !found {
        return 0.;
    }
    if matches!(at(i), b'e' | b'E') {
        let rest = trim(&s[i + 1..], |_| false);
        let signed = usize::from(matches!(rest.first(), Some(b'+' | b'-')));
        let (power, n) = digits(&rest[signed..]);
        if n > 0 {
            let power = if rest[0] == b'-' { -(power as f64) } else { power as f64 };
            value *= 10f64.powf(power);
        }
    }
    value * sign
}

/// `nsvg__parseNumber`: the number at the start, and the rest.
fn number(s: &[u8]) -> (&[u8], &[u8]) {
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let skip = |i: usize| i + s[i.min(s.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut i = skip(usize::from(matches!(at(0), b'+' | b'-')));
    if at(i) == b'.' {
        i = skip(i + 1);
    }
    // "em" and "ex" are units.
    if matches!(at(i), b'e' | b'E') && !matches!(at(i + 1), b'm' | b'x') {
        i += 1;
        i = skip(i + usize::from(matches!(at(i), b'+' | b'-')));
    }
    (&s[..i.min(63)], &s[i..])
}

fn starts_number(c: u8) -> bool {
    matches!(c, b'-' | b'+' | b'.') || c.is_ascii_digit()
}

/// `nsvg__getNextPathItem`: a number or a letter, empty at the end.
fn item(s: &[u8]) -> (&[u8], &[u8]) {
    let s = trim(s, |c| c == b',');
    match s.first() {
        Some(c) if starts_number(*c) => number(s),
        Some(_) => s.split_at(1),
        None => (s, s),
    }
}

fn is_coordinate(s: &[u8]) -> bool {
    let s = if matches!(s.first(), Some(b'-' | b'+')) { &s[1..] } else { s };
    s.first().is_some_and(|c| c.is_ascii_digit() || *c == b'.')
}

/// `nsvg__xformMultiply`
fn multiply(t: Matrix, s: Matrix) -> Matrix {
    [
        t[0] * s[0] + t[1] * s[2],
        t[0] * s[1] + t[1] * s[3],
        t[2] * s[0] + t[3] * s[2],
        t[2] * s[1] + t[3] * s[3],
        t[4] * s[0] + t[5] * s[2] + s[4],
        t[4] * s[1] + t[5] * s[3] + s[5],
    ]
}

fn turn(t: Matrix, [x, y]: P) -> P {
    [x * t[0] + y * t[2], x * t[1] + y * t[3]]
}

fn place(t: Matrix, p: P) -> P {
    let [x, y] = [p[0] * t[0] + p[1] * t[2], p[0] * t[1] + p[1] * t[3]];
    [x + t[4], y + t[5]]
}

/// `nsvg__parseTransform`
fn transform(mut s: &[u8]) -> Matrix {
    let mut out = IDENTITY;
    let moved = |x, y| [1., 0., 0., 1., x, y];
    let radians = |a: f32| a / 180. * PI;
    // What a broken matrix leaves behind is used again.
    let mut last = [0.; 6];
    while !s.is_empty() {
        let kinds: [(&[u8], usize); 6] =
            [(b"matrix", 6), (b"translate", 2), (b"scale", 2), (b"rotate", 3), (b"skewX", 1), (b"skewY", 1)];
        let Some((kind, room)) = kinds.into_iter().find(|(k, _)| s.starts_with(k)) else {
            s = &s[1..];
            continue;
        };
        let (before, rest) = until(s, |c| c == b'(');
        let (inside, end) = until(rest, |c| c == b')');
        let (mut a, mut n, mut length) = ([0.; 6], 0, if end.is_empty() { 1 } else { before.len() + inside.len() });
        let mut rest = if end.is_empty() { &[][..] } else { inside };
        while let Some(c) = rest.first() {
            if !starts_number(*c) {
                rest = &rest[1..];
                continue;
            }
            if n == room {
                length = 0;
                break;
            }
            let (text, after) = number(rest);
            a[n] = float(text) as f32;
            n += 1;
            rest = after;
        }
        last = match kind {
            b"matrix" if n == 6 => a,
            b"matrix" => last,
            b"translate" => moved(a[0], a[1]),
            b"scale" => [a[0], 0., 0., if n == 1 { a[0] } else { a[1] }, 0., 0.],
            b"skewX" => [1., 0., radians(a[0]).tan(), 1., 0., 0.],
            b"skewY" => [1., radians(a[0]).tan(), 0., 1., 0., 0.],
            _ => {
                let (sin, cos) = (radians(a[0]).sin(), radians(a[0]).cos());
                let turned = [cos, sin, -sin, cos, 0., 0.];
                if n > 1 {
                    multiply(multiply(multiply(IDENTITY, moved(-a[1], -a[2])), turned), moved(a[1], a[2]))
                } else {
                    multiply(IDENTITY, turned)
                }
            }
        };
        if length == 0 {
            s = &s[1..];
            continue;
        }
        s = &s[length..];
        out = multiply(last, out);
    }
    out
}

/// `nsvg__curveBounds`
fn bounds([a, b, c, d]: [P; 4]) -> Bounds {
    let mut out = [less(a[0], d[0]), less(a[1], d[1]), more(a[0], d[0]), more(a[1], d[1])];
    let inside = |p: P| p[0] >= out[0] && p[0] <= out[2] && p[1] >= out[1] && p[1] <= out[3];
    if inside(b) && inside(c) {
        return out;
    }
    const SMALL: f64 = 1e-12;
    for i in 0..2 {
        let [p, q, r, s] = [a, b, c, d].map(|v| f64::from(v[i]));
        let (x, y, z) = (-3. * p + 9. * q - 9. * r + 3. * s, 6. * p - 12. * q + 6. * r, 3. * q - 3. * p);
        let under = y * y - 4. * z * x;
        let roots = if x.abs() < SMALL {
            [if y.abs() > SMALL { -z / y } else { 0. }, 0.]
        } else if under > SMALL {
            [(-y + under.sqrt()) / (2. * x), (-y - under.sqrt()) / (2. * x)]
        } else {
            [0.; 2]
        };
        for t in roots.into_iter().filter(|t| *t > SMALL && *t < 1. - SMALL) {
            let u = 1. - t;
            let v = (u * u * u * p + 3. * u * u * t * q + 3. * u * t * t * r + t * t * t * s) as f32;
            (out[i], out[i + 2]) = (less(out[i], v), more(out[i + 2], v));
        }
    }
    out
}

fn less(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

fn more(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// `nsvg__vecang`
fn angle(u: P, v: P) -> f32 {
    let long = |[x, y]: P| (x * x + y * y).sqrt();
    let ratio = ((u[0] * v[0] + u[1] * v[1]) / (long(u) * long(v))).clamp(-1., 1.);
    (if u[0] * v[1] < u[1] * v[0] { -1. } else { 1. }) * ratio.acos()
}

/// `nsvg__parseColor`, whether it gives black
fn black(color: &[u8]) -> bool {
    let text = String::from_utf8_lossy(color);
    let text = text.trim_start_matches(' ');
    if let Some(hex) = text.strip_prefix('#') {
        let n = hex.bytes().take_while(u8::is_ascii_hexdigit).count();
        return n >= 3 && hex[..if n < 5 { 3 } else { n.min(6) }].bytes().all(|c| c == b'0');
    }
    let Some(parts) = text.strip_prefix("rgb(") else { return text == "black" };
    let parts: Vec<_> = parts.split(')').next().unwrap_or_default().split(',').collect();
    let zero = |part: &&str| {
        let part = part.trim().trim_start_matches('+');
        let (part, most) = part.strip_suffix('%').map_or((part, 0.), |p| (p, 0.5 / 2.55));
        part.parse().is_ok_and(|v: f32| v <= most)
    };
    parts.len() == 3 && parts.iter().all(zero)
}

impl Parser {
    fn attr(&mut self) -> &mut Attr {
        self.attrs.last_mut().expect("the first one stays")
    }

    /// `nsvg__actualLength`
    fn diagonal(&self) -> f32 {
        let [w, h] = self.view;
        (w * w + h * h).sqrt() / 2f32.sqrt()
    }

    /// `nsvg__parseCoordinate`
    fn length(&mut self, s: &[u8], origin: f32, whole: f32) -> f32 {
        let (text, unit) = number(s);
        self.pixels(float(text) as f32, unit, origin, whole)
    }

    /// `nsvg__convertToPixels`
    fn pixels(&mut self, v: f32, unit: &[u8], origin: f32, whole: f32) -> f32 {
        let (dpi, font) = (self.dpi, self.attr().font_size);
        match unit {
            [b'p', b't', ..] => v / 72. * dpi,
            [b'p', b'c', ..] => v / 6. * dpi,
            [b'm', b'm', ..] => v / 25.4 * dpi,
            [b'c', b'm', ..] => v / 2.54 * dpi,
            [b'i', b'n', ..] => v * dpi,
            [b'%', ..] => origin + v / 100. * whole,
            [b'e', b'm', ..] => v * font,
            [b'e', b'x', ..] => v * font * 0.52,
            _ => v,
        }
    }

    /// `nsvg__parseElement` with the callbacks
    fn element(&mut self, s: &[u8]) {
        let s = trim(s, |_| false);
        let (mut end, s) = s.strip_prefix(b"/").map_or((false, s), |s| (true, s));
        if matches!(s.first(), None | Some(b'?' | b'!')) {
            return;
        }
        let start = !end;
        let (tag, mut s) = until(s, space);
        let mut attrs: Vec<(&[u8], &[u8])> = vec![];
        s = s.get(1..).unwrap_or_default();
        while start && !s.is_empty() && attrs.len() < 127 {
            s = trim(s, |_| false);
            if s.first().is_none_or(|c| *c == b'/') {
                end = !s.is_empty();
                break;
            }
            let (key, rest) = until(s, |c| space(c) || c == b'=');
            let (_, rest) = until(rest.get(1..).unwrap_or_default(), |c| matches!(c, b'"' | b'\''));
            let Some(quote) = rest.first() else { break };
            let (value, rest) = until(&rest[1..], |c| c == *quote);
            attrs.push((key, value));
            s = rest.get(1..).unwrap_or_default();
        }
        if start {
            self.begin(tag, &attrs);
        }
        if end {
            match tag {
                b"g" => self.pop(),
                b"defs" => self.defs = false,
                _ => {}
            }
        }
    }

    fn push(&mut self) {
        if self.attrs.len() < DEEP {
            self.attrs.push(self.attrs[self.attrs.len() - 1].clone());
        }
    }

    fn pop(&mut self) {
        if self.attrs.len() > 1 {
            self.attrs.pop();
        }
    }

    fn begin(&mut self, tag: &[u8], attrs: &[(&[u8], &[u8])]) {
        match tag {
            b"linearGradient" | b"radialGradient" => self.gradient(attrs, tag[0] == b'r'),
            b"stop" => {
                for (key, value) in attrs {
                    self.set(key, value);
                }
                if let Some(g) = self.gradients.last_mut() {
                    g.stops = true;
                }
            }
            _ if self.defs => {}
            b"g" => {
                self.push();
                for (key, value) in attrs {
                    self.set(key, value);
                }
            }
            b"defs" => self.defs = true,
            b"svg" => self.svg(attrs),
            b"path" | b"rect" | b"circle" | b"ellipse" | b"line" | b"polyline" | b"polygon" => {
                self.push();
                match tag {
                    b"path" => self.path(attrs),
                    b"rect" => self.rect(attrs),
                    b"circle" | b"ellipse" => self.round(attrs, tag == b"circle"),
                    b"line" => self.line(attrs),
                    _ => self.poly(attrs, tag == b"polygon"),
                }
                self.pop();
            }
            _ => {}
        }
    }

    fn gradient(&mut self, attrs: &[(&[u8], &[u8])], radial: bool) {
        let mut g = Gradient { radial, ..Default::default() };
        for (key, value) in attrs {
            if *key == b"id" {
                g.id = name(value);
            } else if !self.set(key, value) && *key == b"xlink:href" {
                g.other = value.get(1..).unwrap_or_default().iter().take(62).copied().collect();
            }
        }
        self.gradients.push(g);
    }

    /// `nsvg__parseAttr`. False for a name that it does not know.
    fn set(&mut self, key: &[u8], value: &[u8]) -> bool {
        let whole = self.diagonal();
        let opacity = |v: &[u8]| (float(v) as f32).clamp(0., 1.);
        match key {
            b"style" => self.style(value),
            b"display" => self.attr().style.visible &= value != b"none",
            b"fill" | b"stroke" => {
                let (paint, gradient) = match value.strip_prefix(b"url(") {
                    Some(id) => {
                        let id = until(id.strip_prefix(b"#").unwrap_or(id), |c| c == b')').0;
                        (Paint::Named, Some(string(&name(id))))
                    }
                    None if value == b"none" => (Paint::None, None),
                    None => (Paint::Color, None),
                };
                if key == b"fill" && paint == Paint::Color {
                    self.attr().black = black(value);
                }
                let s = &mut self.attr().style;
                let (to, id) = match key {
                    b"fill" => (&mut s.fill, &mut s.fill_gradient),
                    _ => (&mut s.stroke, &mut s.stroke_gradient),
                };
                *to = paint;
                if let Some(gradient) = gradient {
                    *id = gradient;
                }
            }
            b"fill-opacity" => self.attr().fill_opacity = opacity(value),
            b"opacity" => self.attr().style.opacity = opacity(value),
            b"stroke-width" => self.attr().style.stroke_width = self.length(value, 0., whole),
            b"stroke-dasharray" => self.attr().style.dashes = self.dashes(value),
            b"stroke-dashoffset" => self.attr().style.dash_offset = self.length(value, 0., whole),
            b"stroke-linecap" => {
                self.attr().style.cap = match value {
                    b"round" => LineCap::Round,
                    b"square" => LineCap::Square,
                    _ => LineCap::Butt,
                }
            }
            b"stroke-linejoin" => {
                self.attr().style.join = match value {
                    b"round" => LineJoin::Round,
                    b"bevel" => LineJoin::Bevel,
                    _ => LineJoin::Miter,
                }
            }
            b"stroke-miterlimit" => self.attr().style.miter_limit = (float(value) as f32).max(0.),
            b"fill-rule" => self.attr().style.even_odd = value == b"evenodd",
            b"font-size" => self.attr().font_size = self.length(value, 0., whole),
            b"transform" => {
                let t = transform(value);
                let a = self.attr();
                a.matrix = multiply(t, a.matrix);
            }
            b"id" => self.attr().style.id = string(&name(value)),
            b"stroke-opacity" | b"stop-color" | b"stop-opacity" | b"offset" => {}
            _ => return false,
        }
        true
    }

    /// `nsvg__parseStyle`
    fn style(&mut self, s: &[u8]) {
        let mut rules = s.split(|c| *c == b';').peekable();
        while let Some(rule) = rules.next() {
            // A name without a value takes the ";" right behind it along.
            if rules.peek().is_some() && !rule.contains(&b':') && rule.last().is_some_and(|c| !space(*c)) {
                continue;
            }
            let rule = trim(rule, |_| false);
            let rule = &rule[..rule.iter().rposition(|c| !space(*c)).map_or(0, |i| i + 1)];
            let (key, value) = until(rule, |c| c == b':');
            let key = &key[..key.iter().rposition(|c| !space(*c)).map_or(0, |i| i + 1)];
            let value = trim(value, |c| c == b':');
            self.set(&key[..key.len().min(511)], &value[..value.len().min(511)]);
        }
    }

    /// `nsvg__parseStrokeDashArray`
    fn dashes(&mut self, mut s: &[u8]) -> Vec<f32> {
        let (mut out, whole) = (vec![], self.diagonal());
        if s.first() == Some(&b'n') {
            return out;
        }
        loop {
            s = trim(s, |c| c == b',');
            let (one, rest) = until(s, |c| space(c) || c == b',');
            if one.is_empty() {
                break;
            }
            if out.len() < 8 {
                out.push(self.length(&one[..one.len().min(63)], 0., whole).abs());
            }
            s = rest;
        }
        if out.iter().fold(0., |sum, d| sum + d) <= 1e-6 { vec![] } else { out }
    }

    fn svg(&mut self, attrs: &[(&[u8], &[u8])]) {
        for (key, value) in attrs {
            if self.set(key, value) {
                continue;
            }
            match *key {
                b"width" => self.image.size[0] = self.length(value, 0., 0.),
                b"height" => self.image.size[1] = self.length(value, 0., 0.),
                b"viewBox" => {
                    let mut s = *value;
                    for i in 0..4 {
                        let (text, rest) = number(s);
                        let v = float(text) as f32;
                        if i < 2 {
                            self.origin[i] = v
                        } else {
                            self.view[i - 2] = v
                        }
                        s = trim(rest, |c| matches!(c, b'%' | b','));
                        if i < 3 && s.is_empty() {
                            return;
                        }
                    }
                }
                b"preserveAspectRatio" if has(value, "none") => self.slice = None,
                b"preserveAspectRatio" => {
                    for (i, names) in [["xMin", "xMid", "xMax"], ["yMin", "yMid", "yMax"]].iter().enumerate() {
                        let kinds = [Align::Min, Align::Mid, Align::Max];
                        if let Some((_, kind)) = names.iter().zip(kinds).find(|(n, _)| has(value, n)) {
                            self.align[i] = kind;
                        }
                    }
                    self.slice = Some(has(value, "slice"));
                }
                _ => {}
            }
        }
    }

    fn move_to(&mut self, p: P) {
        match self.points.last_mut() {
            Some(last) => *last = p,
            None => self.points.push(p),
        }
    }

    fn line_to(&mut self, [x, y]: P) {
        if let Some(&[px, py]) = self.points.last() {
            let (dx, dy) = (x - px, y - py);
            self.points.extend([[px + dx / 3., py + dy / 3.], [x - dx / 3., y - dy / 3.], [x, y]]);
        }
    }

    fn cubic_to(&mut self, curve: [P; 3]) {
        if !self.points.is_empty() {
            self.points.extend(curve);
        }
    }

    /// `nsvg__addPath`
    fn add_path(&mut self, closed: bool) {
        if self.points.len() < 4 {
            return;
        }
        if closed {
            self.line_to(self.points[0]);
        }
        if self.points.len() % 3 == 1 {
            let t = self.attr().matrix;
            let points = self.points.iter().map(|p| place(t, *p)).collect();
            self.paths.push(Path { points, closed });
        }
    }

    /// `nsvg__addShape`
    fn add_shape(&mut self) {
        if self.paths.is_empty() {
            return;
        }
        let Attr { style, matrix: t, black, fill_opacity, .. } = self.attr().clone();
        let (x, y) = ((t[0] * t[0] + t[2] * t[2]).sqrt(), (t[1] * t[1] + t[3] * t[3]).sqrt());
        let scale = (x + y) * 0.5;
        self.image.shapes.push(Shape {
            stroke_width: style.stroke_width * scale,
            dash_offset: style.dash_offset * scale,
            clear: style.fill == Paint::Color && black && fill_opacity * 255. < 1.,
            dashes: style.dashes.iter().map(|d| d * scale).collect(),
            // The last path comes first.
            paths: std::mem::take(&mut self.paths).into_iter().rev().collect(),
            ..style
        });
    }

    fn path(&mut self, attrs: &[(&[u8], &[u8])]) {
        let mut d = None;
        for (key, value) in attrs {
            if *key == b"d" { d = Some(*value) } else { _ = self.set(key, value) }
        }
        if let Some(d) = d {
            self.commands(d);
        }
        self.add_shape();
    }

    /// `nsvg__parsePath`
    fn commands(&mut self, mut s: &[u8]) {
        self.points.clear();
        // The point, and the last control point for curves that go on smoothly
        let (mut at, mut ctl) = ([0.; 2], [0.; 2]);
        let (mut cmd, mut ready) = (0, false);
        let (mut args, mut n, mut wanted) = ([0.; 7], 0, 0);
        while !s.is_empty() {
            let flag = matches!(cmd, b'a' | b'A') && matches!(n, 3 | 4);
            let trimmed = trim(s, |c| c == b',');
            let (text, rest) =
                if flag && matches!(trimmed.first(), Some(b'0' | b'1')) { trimmed.split_at(1) } else { item(s) };
            s = rest;
            let Some(&first) = text.first() else { break };
            if cmd != 0 && is_coordinate(text) {
                if let Some(arg) = args.get_mut(n) {
                    *arg = float(text) as f32;
                    n += 1;
                }
                if n < wanted {
                    continue;
                }
                n = 0;
                self.command(&mut cmd, args, (&mut at, &mut ctl));
                ready = true;
            } else {
                cmd = first;
                if matches!(cmd, b'm' | b'M') {
                    self.add_path(false);
                    self.points.clear();
                    n = 0;
                } else if !ready {
                    cmd = 0;
                }
                if matches!(cmd, b'z' | b'Z') {
                    if let Some(start) = self.points.first() {
                        (at, ctl) = (*start, *start);
                        self.add_path(true);
                    }
                    self.points.clear();
                    self.move_to(at);
                    n = 0;
                }
                wanted = match cmd.to_ascii_lowercase() {
                    b'v' | b'h' => 1,
                    b'm' | b'l' | b't' => 2,
                    b'q' | b's' => 4,
                    b'c' => 6,
                    b'a' => 7,
                    b'z' => 0,
                    _ => {
                        cmd = 0;
                        0
                    }
                };
            }
        }
        self.add_path(false);
    }

    fn command(&mut self, cmd: &mut u8, a: [f32; 7], (at, ctl): (&mut P, &mut P)) {
        let from = if cmd.is_ascii_lowercase() { *at } else { [0.; 2] };
        let rel = cmd.is_ascii_lowercase();
        let point = |i: usize| if rel { [from[0] + a[i], from[1] + a[i + 1]] } else { [a[i], a[i + 1]] };
        // A quadratic curve as a cubic one
        let third = |p: P, c: P| [0, 1].map(|i| p[i] + 2. / 3. * (c[i] - p[i]));
        let smooth = [2. * at[0] - ctl[0], 2. * at[1] - ctl[1]];
        match cmd.to_ascii_lowercase() {
            b'm' => {
                *at = point(0);
                self.move_to(*at);
                // The next pairs are lines.
                *cmd -= 1;
            }
            b'l' => {
                *at = point(0);
                self.line_to(*at);
            }
            b'h' => {
                at[0] = if rel { at[0] + a[0] } else { a[0] };
                self.line_to(*at);
            }
            b'v' => {
                at[1] = if rel { at[1] + a[0] } else { a[0] };
                self.line_to(*at);
            }
            b'c' | b's' => {
                let (first, i) = if cmd.eq_ignore_ascii_case(&b'c') { (point(0), 2) } else { (smooth, 0) };
                let (second, end) = (point(i), point(i + 2));
                self.cubic_to([first, second, end]);
                (*at, *ctl) = (end, second);
                return;
            }
            b'q' | b't' => {
                let (c, end) = if cmd.eq_ignore_ascii_case(&b'q') { (point(0), point(2)) } else { (smooth, point(0)) };
                self.cubic_to([third(*at, c), third(end, c), end]);
                (*at, *ctl) = (end, c);
                return;
            }
            b'a' => {
                let end = point(5);
                self.arc(*at, end, a);
                *at = end;
            }
            // A number after "z"
            _ => return,
        }
        *ctl = *at;
    }

    /// `nsvg__pathArcTo`
    fn arc(&mut self, [x1, y1]: P, [x2, y2]: P, a: [f32; 7]) {
        let (mut rx, mut ry, tilt) = (a[0].abs(), a[1].abs(), a[2] / 180. * PI);
        let [large, sweep] = [a[3], a[4]].map(|f| f64::from(f.abs()) > 1e-6);
        let (dx, dy) = (x1 - x2, y1 - y2);
        if (dx * dx + dy * dy).sqrt() < 1e-6 || rx < 1e-6 || ry < 1e-6 {
            return self.line_to([x2, y2]);
        }
        let (sin, cos) = (tilt.sin(), tilt.cos());
        let (x, y) = (cos * dx / 2. + sin * dy / 2., -sin * dx / 2. + cos * dy / 2.);
        let d = x * x / (rx * rx) + y * y / (ry * ry);
        if d > 1. {
            let d = d.sqrt();
            (rx, ry) = (rx * d, ry * d);
        }
        let (rx2, ry2) = (rx * rx, ry * ry);
        let sa = rx2 * ry2 - rx2 * (y * y) - ry2 * (x * x);
        let sb = rx2 * (y * y) + ry2 * (x * x);
        let sa = if sa < 0. { 0. } else { sa };
        let mut s = if sb > 0. { (sa / sb).sqrt() } else { 0. };
        if large == sweep {
            s = -s;
        }
        let (cxp, cyp) = (s * rx * y / ry, s * -ry * x / rx);
        let cx = (x1 + x2) / 2. + cos * cxp - sin * cyp;
        let cy = (y1 + y2) / 2. + sin * cxp + cos * cyp;
        let u = [(x - cxp) / rx, (y - cyp) / ry];
        let v = [(-x - cxp) / rx, (-y - cyp) / ry];
        let start = angle([1., 0.], u);
        let mut by = angle(u, v);
        if !sweep && by > 0. {
            by -= 2. * PI;
        } else if sweep && by < 0. {
            by += 2. * PI;
        }
        let t = [cos, sin, -sin, cos, cx, cy];
        let parts = (by.abs() / (PI * 0.5) + 1.) as i32;
        let half = by / parts as f32 / 2.;
        let half = if half < 1e-3 && half > -1e-3 { half * 0.5 } else { (1. - half.cos()) / half.sin() };
        let kappa = (4. / 3. * half).abs();
        let kappa = if by < 0. { -kappa } else { kappa };
        let mut last = ([0.; 2], [0.; 2]);
        for i in 0..=parts {
            let a = start + by * (i as f32 / parts as f32);
            let (dx, dy) = (a.cos(), a.sin());
            let p = place(t, [dx * rx, dy * ry]);
            let along = turn(t, [-dy * rx * kappa, dx * ry * kappa]);
            if i > 0 {
                let (q, before) = last;
                self.cubic_to([[q[0] + before[0], q[1] + before[1]], [p[0] - along[0], p[1] - along[1]], p]);
            }
            last = (p, along);
        }
    }

    /// The numbers of a simple shape. They are across, along or, for a radius, neither.
    fn sizes<const N: usize>(&mut self, attrs: &[(&[u8], &[u8])], names: [(&str, char); N], unset: f32) -> [f32; N] {
        let mut out = [unset; N];
        for (key, value) in attrs {
            if self.set(key, value) {
                continue;
            }
            let Some(i) = names.iter().position(|(name, _)| name.as_bytes() == *key) else { continue };
            let ([x, y], [w, h], long) = (self.origin, self.view, self.diagonal());
            let (origin, whole) = match names[i].1 {
                'x' => (x, w),
                'y' => (y, h),
                'w' => (0., w),
                'h' => (0., h),
                _ => (0., long),
            };
            out[i] = self.length(value, origin, whole);
        }
        out
    }

    fn rect(&mut self, attrs: &[(&[u8], &[u8])]) {
        let names = [("x", 'x'), ("y", 'y'), ("width", 'w'), ("height", 'h'), ("rx", 'w'), ("ry", 'h')];
        let [x, y, w, h, rx, ry] = self.sizes(attrs, names, f32::NAN);
        let [x, y, w, h] = [x, y, w, h].map(|v| if v.is_nan() { 0. } else { v });
        let [mut rx, mut ry] = [rx, ry].map(|r| if r.is_nan() { -1. } else { r.abs() });
        if rx < 0. && ry > 0. {
            rx = ry;
        }
        if ry < 0. && rx > 0. {
            ry = rx;
        }
        rx = less(more(rx, 0.), w / 2.);
        ry = less(more(ry, 0.), h / 2.);
        if w == 0. || h == 0. {
            return;
        }
        self.points.clear();
        if rx < 0.00001 || ry < 0.0001 {
            self.move_to([x, y]);
            [[x + w, y], [x + w, y + h], [x, y + h]].into_iter().for_each(|p| self.line_to(p));
        } else {
            let (cx, cy) = (rx * (1. - KAPPA), ry * (1. - KAPPA));
            self.move_to([x + rx, y]);
            self.line_to([x + w - rx, y]);
            self.cubic_to([[x + w - cx, y], [x + w, y + cy], [x + w, y + ry]]);
            self.line_to([x + w, y + h - ry]);
            self.cubic_to([[x + w, y + h - cy], [x + w - cx, y + h], [x + w - rx, y + h]]);
            self.line_to([x + rx, y + h]);
            self.cubic_to([[x + cx, y + h], [x, y + h - cy], [x, y + h - ry]]);
            self.line_to([x, y + ry]);
            self.cubic_to([[x, y + cy], [x + cx, y], [x + rx, y]]);
        }
        self.add_path(true);
        self.add_shape();
    }

    fn round(&mut self, attrs: &[(&[u8], &[u8])], circle: bool) {
        let [cx, cy, rx, ry] = if circle {
            let [x, y, r] = self.sizes(attrs, [("cx", 'x'), ("cy", 'y'), ("r", 'd')], 0.);
            [x, y, r.abs(), r.abs()]
        } else {
            let [x, y, rx, ry] = self.sizes(attrs, [("cx", 'x'), ("cy", 'y'), ("rx", 'w'), ("ry", 'h')], 0.);
            [x, y, rx.abs(), ry.abs()]
        };
        if !(rx > 0. && ry > 0.) {
            return;
        }
        let (kx, ky) = (rx * KAPPA, ry * KAPPA);
        self.points.clear();
        self.move_to([cx + rx, cy]);
        self.cubic_to([[cx + rx, cy + ky], [cx + kx, cy + ry], [cx, cy + ry]]);
        self.cubic_to([[cx - kx, cy + ry], [cx - rx, cy + ky], [cx - rx, cy]]);
        self.cubic_to([[cx - rx, cy - ky], [cx - kx, cy - ry], [cx, cy - ry]]);
        self.cubic_to([[cx + kx, cy - ry], [cx + rx, cy - ky], [cx + rx, cy]]);
        self.add_path(true);
        self.add_shape();
    }

    fn line(&mut self, attrs: &[(&[u8], &[u8])]) {
        let [x1, y1, x2, y2] = self.sizes(attrs, [("x1", 'x'), ("y1", 'y'), ("x2", 'x'), ("y2", 'y')], 0.);
        self.points.clear();
        self.move_to([x1, y1]);
        self.line_to([x2, y2]);
        self.add_path(false);
        self.add_shape();
    }

    fn poly(&mut self, attrs: &[(&[u8], &[u8])], closed: bool) {
        self.points.clear();
        let mut started = false;
        for (key, value) in attrs {
            if self.set(key, value) || *key != b"points" {
                continue;
            }
            let (mut s, mut x) = (*value, None);
            while !s.is_empty() {
                let (text, rest) = item(s);
                s = rest;
                let v = float(text) as f32;
                let Some(x) = x.take() else {
                    x = Some(v);
                    continue;
                };
                if started {
                    self.line_to([x, v])
                } else {
                    self.move_to([x, v])
                }
                started = true;
            }
        }
        self.add_path(closed);
        self.add_shape();
    }

    /// `nsvg__createGradients`: what the names stand for. The last gradient with a name counts.
    fn paint(&mut self) {
        let all = std::mem::take(&mut self.gradients);
        let find = |id: &[u8]| all.iter().rfind(|g| !id.is_empty() && g.id == id);
        let paint = |id: &str| {
            let Some(g) = find(id.as_bytes()) else { return Paint::None };
            let mut from = Some(g);
            for _ in 0..=32 {
                match from {
                    // The stops may come from another gradient, the kind does not.
                    Some(other) if other.stops => {
                        return if g.radial { Paint::RadialGradient } else { Paint::LinearGradient };
                    }
                    Some(other) => from = find(&other.other),
                    None => break,
                }
            }
            Paint::None
        };
        for s in &mut self.image.shapes {
            if s.fill == Paint::Named {
                s.fill = paint(&s.fill_gradient);
            }
            if s.stroke == Paint::Named {
                s.stroke = paint(&s.stroke_gradient);
            }
        }
    }

    /// `nsvg__scaleToViewbox`
    fn scale_to_view(&mut self, unit: &str) {
        let curves =
            self.image.shapes.iter().flat_map(|s| &s.paths).flat_map(|p| {
                (0..p.points.len() - 1).step_by(3).map(|i| bounds(std::array::from_fn(|k| p.points[i + k])))
            });
        let all = curves
            .reduce(|a, b| [less(a[0], b[0]), less(a[1], b[1]), more(a[2], b[2]), more(a[3], b[3])])
            .unwrap_or_default();
        for i in 0..2 {
            if self.view[i] == 0. {
                if self.image.size[i] > 0. {
                    self.view[i] = self.image.size[i];
                } else {
                    self.origin[i] = all[i];
                    self.view[i] = all[i + 2] - all[i];
                }
            }
            if self.image.size[i] == 0. {
                self.image.size[i] = self.view[i];
            }
        }
        let (size, view) = (self.image.size, self.view);
        let mut by = self.origin.map(|v| -v);
        let mut scale = [0, 1].map(|i| if view[i] > 0. { size[i] / view[i] } else { 0. });
        let unit = 1. / self.pixels(1., unit.as_bytes(), 0., 1.);
        if let Some(slice) = self.slice {
            scale = [if slice { more(scale[0], scale[1]) } else { less(scale[0], scale[1]) }; 2];
            for i in 0..2 {
                let (content, room) = (view[i] * scale[i], size[i]);
                by[i] += match self.align[i] {
                    Align::Min => 0.,
                    Align::Mid => (room - content) * 0.5,
                    Align::Max => room - content,
                } / scale[i];
            }
        }
        let scale = scale.map(|s| s * unit);
        let middle = (scale[0] + scale[1]) / 2.;
        for s in &mut self.image.shapes {
            for p in s.paths.iter_mut().flat_map(|p| &mut p.points) {
                *p = [0, 1].map(|i| (p[i] + by[i]) * scale[i]);
            }
            s.stroke_width *= middle;
            s.dash_offset *= middle;
            s.dashes.iter_mut().for_each(|d| *d *= middle);
        }
    }
}
