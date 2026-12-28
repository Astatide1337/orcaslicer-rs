//! GCode/PressureEqualizer.cpp. Keep one layer pending so its final moves
//! can be slowed down for the first extrusion on the next layer.
use crate::{GCodeError, emit_axis};
use orca_config::{cxx::atoi, static_config::PrintConfig};
use orca_toolpath::ExtrusionRole as Role;

const SET: &str = ";_EXTRUDE_SET_SPEED";
const END: &str = ";_EXTRUDE_END";
const OUTER: usize = Role::ExternalPerimeter as usize;
const IRON: usize = Role::Ironing as usize;
type Pos = [f32; 5];
fn mix(a: Pos, b: Pos, t: f32) -> Pos {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[derive(Default)]
struct Line {
    raw: String,
    a: Pos,
    b: Pos,
    provided: [bool; 5],
    role: usize,
    adjustable: bool,
    rate: f32,
    rates: [f32; 2],
    slopes: [f32; 2],
    modified: bool,
}
impl Line {
    fn extruding(&self) -> bool {
        self.a[..2] != self.b[..2] && self.b[3] > self.a[3]
    }
    fn xy2(&self) -> f32 {
        let x = self.b[0] - self.a[0];
        let y = self.b[1] - self.a[1];
        x * x + y * y
    }
    fn xyz2(&self) -> f32 {
        let z = self.b[2] - self.a[2];
        self.xy2() + z * z
    }
    fn restricted(&self, external: bool) -> bool {
        !self.adjustable
            || self.role == Role::BridgeInfill as usize
            || self.role == IRON
            || external && self.role != OUTER && self.role != Role::OverhangPerimeter as usize
    }
}
pub struct PressureEqualizer {
    relative: bool,
    high: bool,
    external: bool,
    segment: f32,
    slope: f32,
    areas: Vec<f32>,
    pos: Pos,
    tool: i32,
    role: usize,
    open: bool,
    pending: bool,
    lines: Vec<Line>,
}
impl PressureEqualizer {
    pub fn new(c: &PrintConfig) -> Self {
        Self {
            relative: c.use_relative_e_distances,
            high: c.high_precision_gcode,
            external: c.extrusion_rate_smoothing_external_perimeter_only,
            segment: c.max_volumetric_extrusion_rate_slope_segment_length as f32,
            slope: c.max_volumetric_extrusion_rate_slope as f32 * 60. * 60.,
            areas: c.filament_diameter.iter().map(|&d| (0.25 * std::f64::consts::PI * d * d) as f32).collect(),
            pos: [0.; 5],
            tool: 0,
            role: 0,
            open: false,
            pending: false,
            lines: Vec::new(),
        }
    }
    pub fn process_layer(&mut self, input: Option<&str>) -> Result<Option<String>, GCodeError> {
        let n = self.lines.len();
        if let Some(input) = input {
            for raw in input.split_terminator('\n') {
                self.parse(raw)?;
            }
            self.adjust();
        }
        if !std::mem::replace(&mut self.pending, input.is_some()) {
            return Ok(None);
        }
        let mut out = Output::default();
        for (idx, line) in self.lines.drain(..n).enumerate() {
            if !line.modified {
                if !line.raw.is_empty() {
                    out.previous = out.text.len();
                }
                out.text.push_str(&line.raw);
                out.text.push('\n');
                continue;
            }
            let support = (Role::SupportMaterial as usize..=Role::SupportTransition as usize).contains(&line.role);
            let mut emitter = Emitter {
                out: &mut out,
                line: &line,
                idx,
                relative: self.relative,
                digits: 3 + usize::from(self.high && !support),
                comment: line.raw.find(';').map(|i| &line.raw[i..]),
                start: line.a,
            };
            emitter.write(self.segment);
        }
        Ok(Some(out.text))
    }
    fn parse(&mut self, raw: &str) -> Result<(), GCodeError> {
        if let Some(role) = raw.strip_prefix(";_EXTRUSION_ROLE:") {
            self.role = atoi(role) as usize;
            return Ok(());
        }
        let mut line = Line { raw: raw.to_owned(), a: self.pos, role: self.role, ..Default::default() };
        if raw.contains(SET) {
            self.open = true;
        } else if raw.contains(END) {
            self.open = false;
        }
        let code = raw.split([';', '\r', '\0']).next().unwrap_or("");
        let mut words = code.split_ascii_whitespace();
        if !code.starts_with([' ', '\t'])
            && let Some(cmd) = words.next()
            && cmd.len() > 1
        {
            let kind = cmd.as_bytes()[0].to_ascii_uppercase();
            if kind == b'T'
                && let Ok(tool) = cmd[1..].parse()
            {
                self.tool = tool;
            }
            if kind == b'G'
                && let Ok(g @ (0 | 1 | 92)) = cmd[1..].parse::<u32>()
            {
                line.adjustable = g != 92 && self.open;
                for word in words {
                    let Some(pos) = word.bytes().position(|b| b"XYZEF".contains(&b.to_ascii_uppercase())) else {
                        continue;
                    };
                    let word = &word[pos..];
                    let Some(i) = b"XYZEF".iter().position(|&a| a == word.as_bytes()[0].to_ascii_uppercase()) else {
                        continue;
                    };
                    if g == 92 && i == 4 {
                        continue;
                    }
                    let mut v = if g == 92 && word.len() == 1 {
                        0.
                    } else {
                        word[1..]
                            .parse::<f32>()
                            .ok()
                            .filter(|_| !word[1..].starts_with('+'))
                            .ok_or_else(|| GCodeError("PressureEqualizer: Error parsing a float".into()))?
                    };
                    if g != 92 && i == 3 && self.relative {
                        v += line.a[i];
                    }
                    self.pos[i] = v;
                    line.provided[i] = g != 92;
                }
                line.b = self.pos;
                let de = line.b[3] - line.a[3];
                if g != 92 && de > 0. && line.a[..3] != line.b[..3] {
                    // The original reads in front of its list for the "T-1" of templates and finds zero there.
                    let area = match usize::try_from(self.tool) {
                        Ok(tool) => self.areas.get(tool).ok_or_else(|| GCodeError("Unknown filament".into()))?,
                        Err(_) => &0.,
                    };
                    line.rate = area * line.b[4] * (de * de / line.xyz2()).sqrt();
                    line.rates = [line.rate; 2];
                }
            }
        }
        line.b = self.pos;
        self.lines.push(line);
        Ok(())
    }
    fn adjust(&mut self) {
        let mut begin = None;
        let mut last = 0;
        let mut gap = 0.;
        for i in 0..self.lines.len() {
            if self.lines[i].extruding() {
                if gap > 3. {
                    if let Some(start) = begin {
                        self.adjust_run(start, last);
                    }
                    begin = None;
                }
                begin.get_or_insert(i);
                last = i;
                gap = 0.;
            } else {
                gap += f64::from(self.lines[i].xy2().sqrt());
            }
        }
        if let Some(start) = begin {
            self.adjust_run(start, last);
        }
    }
    fn adjust_run(&mut self, begin: usize, last: usize) {
        for end in begin + 2..last {
            if !self.lines[end].extruding() {
                continue;
            }
            let first = begin.max(end.saturating_sub(128));
            let Some(offset) = self.lines[first..=end].iter().position(Line::extruding) else {
                continue;
            };
            let first = first + offset;
            self.pass((first..=end).rev(), 1);
            self.pass(first..=end, 0);
        }
    }
    // Each pass seeds just one role in the upstream per-role array.
    fn pass(&mut self, mut indices: impl Iterator<Item = usize>, side: usize) {
        let mut prev = indices.next().unwrap();
        let role = self.lines[prev].role;
        if role == 0 || role == IRON || self.slope == 0. {
            return;
        }
        let mut rate = self.lines[prev].rates[1 - side];
        for i in indices {
            if !self.lines[i].extruding() {
                continue;
            }
            let previous = &self.lines[prev];
            prev = i;
            if previous.role == IRON {
                continue;
            }
            let neighbor = previous.rates[1 - side];
            let line = &mut self.lines[i];
            let saved = rate;
            if line.restricted(self.external) {
                rate = line.rates[side];
            } else if line.role == role {
                rate = rate.min(neighbor);
            }
            if line.rates[side] > rate {
                line.rates[side] = rate;
                line.slopes[side] = self.slope;
                line.modified = true;
            } else if line.role == role {
                rate = line.rates[side];
            }
            if line.adjustable {
                let other = (rate * rate + 2. * line.rate * line.xyz2().sqrt() * self.slope / line.b[4]).sqrt();
                if other < line.rates[1 - side] {
                    line.rates[1 - side] = other;
                    line.slopes[side] = self.slope;
                    line.modified = true;
                }
            }
            if line.role != IRON {
                rate = line.rates[1 - side];
            } else {
                rate = saved;
            }
        }
    }
}
#[derive(Default)]
struct Output {
    text: String,
    previous: usize,
}
struct Emitter<'a> {
    out: &'a mut Output,
    line: &'a Line,
    idx: usize,
    relative: bool,
    digits: usize,
    comment: Option<&'a str>,
    start: Pos,
}
impl Emitter<'_> {
    fn emit(&mut self, end: Pos, speed: f32, all: bool) {
        let out = &mut self.out.text;
        let prev = &out[self.out.previous..];
        if self.idx > 0
            && prev.starts_with("G1 F")
            && prev.find(SET).is_some_and(|i| prev[i + SET.len()..].starts_with([';', '\n', '\r']))
        {
            out.truncate(self.out.previous);
        } else {
            out.push_str(END);
            out.push('\n');
        }
        out.push_str("G1");
        emit_axis(out, 'F', (f64::from(speed.max(60.)) / 60.).round() * 60., 3);
        out.push_str(SET);
        if self.line.role == OUTER {
            out.push_str(";_EXTERNAL_PERIMETER");
        }
        out.push('\n');
        self.out.previous = out.len();
        out.push_str("G1");
        for (i, a) in ['X', 'Y', 'Z'].into_iter().enumerate() {
            if all || self.line.provided[i] {
                emit_axis(out, a, end[i].into(), self.digits);
            }
        }
        let e = if self.relative { end[3] - self.start[3] } else { end[3] };
        emit_axis(out, 'E', e.into(), self.digits + 2);
        if let Some(s) = self.comment.take() {
            out.push_str(s);
        }
        out.push('\n');
        self.start = end;
    }
    fn write(&mut self, segment: f32) {
        let l = self.line;
        let len = l.xyz2().sqrt();
        let [r0, r1] = l.rates;
        let rate = l.rate;
        let mut n = (len / segment).ceil() as usize;
        if n == 1 || (r1 - r0).abs().max((rate - r0).abs()).max((rate - r1).abs()).round() < 10. {
            self.emit(l.b, l.b[4] * (0.5 * (r0 + r1) / rate).max(0.05), false);
            return;
        }
        let f0 = r0 * l.b[4] / rate;
        let f1 = r1 * l.b[4] / rate;
        if rate > r0 && rate > r1 && self.double_slope(segment, len, f0, f1) {
            return;
        }
        let up = r0 < r1;
        let avg = 0.5 * (f0 + f1);
        let time = (r0 - r1).abs() / l.slopes[usize::from(!up)];
        let mut a = l.a;
        let mut b = l.b;
        if time < len / avg {
            let ramp = time * avg;
            let steady = len - ramp;
            if steady >= 0.5 * segment {
                n = (ramp / segment).ceil() as usize;
                if up {
                    b = mix(a, b, ramp / len);
                } else {
                    a = mix(a, b, steady / len);
                    self.emit(a, f0, true);
                }
            }
        }
        for i in 1..n {
            self.emit(mix(a, b, i as f32 / n as f32), f0 + (f1 - f0) * (i as f32 - 0.5) / n as f32, true);
        }
        self.emit(l.b, f1, true);
    }
    fn double_slope(&mut self, segment: f32, len: f32, f0: f32, f1: f32) -> bool {
        let l = self.line;
        let [a, b] = l.rates.map(f64::from);
        let [sp, sn] = l.slopes.map(f64::from);
        let r = f64::from(l.rate);
        let len = f64::from(len);
        let seg = f64::from(segment);
        let feed = f64::from(l.b[4]);
        let orig = len * r / feed;
        let max = orig - orig * seg / len;
        let mut peak = r;
        if (r * r - a * a) / 2. / sp + (r * r - b * b) / 2. / sn > max {
            peak = ((2. * max * sp * sn + sn * (a * a) + sp * (b * b)) / (sp + sn)).sqrt();
            if peak <= a || peak <= b {
                return false;
            }
        }
        if (peak - a).abs().min((peak - b).abs()).round() < 10. {
            return false;
        }
        let target = feed * peak / r;
        let acc = (peak - a) / sp * (target + f64::from(f0)) / 2.;
        let dec = (peak - b) / sn * (target + f64::from(f1)) / 2.;
        let top = mix(l.a, l.b, (acc / len) as f32);
        let n = (acc / seg).ceil() as usize;
        for i in 1..=n {
            let f = f64::from(f0) + (target - f64::from(f0)) * f64::from(i as f32 - 0.5) / f64::from(n as f32);
            self.emit(mix(l.a, top, i as f32 / n as f32), f as f32, true);
        }
        let down = mix(l.a, l.b, ((len - dec) / len) as f32);
        let f = target as f32;
        self.emit(down, f, true);
        let n = (dec / seg).ceil() as usize;
        for i in 1..=n {
            self.emit(mix(down, l.b, i as f32 / n as f32), f + (f1 - f) * (i as f32 - 0.5) / n as f32, true);
        }
        self.emit(l.b, f1, true);
        true
    }
}
