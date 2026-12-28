//! GCode/AdaptivePAProcessor.cpp
use crate::{AdaptivePAInterpolator, EPSILON, GCodeWriter};
use orca_config::{
    cxx::{atoi, stream_f64},
    option::get_at,
};
use std::{collections::HashMap, fmt::Write};

fn speed(s: &str) -> f64 {
    stream_f64(s).value / 60.
}
fn feedrate(line: &str) -> Option<f64> {
    if !matches!(line.as_bytes(), [b'G', b'0'..=b'3', b' ', ..]) {
        return None;
    }
    let (_, v) = line.split(';').next()?.split_once(" F")?;
    if !v.as_bytes().first()?.is_ascii_digit() {
        return None;
    }
    let value = speed(v);
    (value > 0.).then_some(value)
}

struct Change {
    index: usize,
    volume: f64,
    accel: f64,
    bridge: bool,
    overhang: bool,
}
impl Change {
    fn parse(s: &str) -> Option<Self> {
        let (_, rest) = s.split_once("; PA_CHANGE:T")?;
        let (tool, rest) = rest.split_once(" MM3MM:")?;
        let (v, rest) = rest.split_once(" ACCEL:")?;
        let (a, rest) = rest.split_once(" BR:")?;
        let (b, rest) = rest.split_once(" RC:")?;
        let (role, rest) = rest.split_once(" OV:")?;
        let over = &rest[..rest.bytes().take_while(u8::is_ascii_digit).count()];
        let (integer, fraction) = v.split_once('.')?;
        if !integer.bytes().all(|b| b.is_ascii_digit())
            || [tool, fraction, a, b, role, over].iter().any(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        Some(Self {
            index: tool.parse().ok()?,
            volume: v.parse().ok()?,
            accel: a.parse().ok()?,
            bridge: atoi(b) != 0,
            overhang: atoi(over) > 0,
        })
    }
}

#[derive(Default)]
pub struct AdaptivePAProcessor {
    models: HashMap<usize, AdaptivePAInterpolator>,
    last: Option<usize>,
    pub previous_pa: f64,
    current: f64,
    modal: f64,
}
impl AdaptivePAProcessor {
    fn lookahead(&mut self, lines: &[&str]) -> (f64, f64) {
        let mut modal = self.modal;
        let mut next = 0.;
        let mut max = 0.;
        let mut extruded = false;
        for (n, &s) in lines.iter().enumerate() {
            if !extruded && let Some(f) = feedrate(s) {
                modal = f;
            }
            if s.starts_with("G1 ") && s.contains('X') && s.contains('Y') {
                if !extruded && s.contains('E') {
                    extruded = true;
                    if max == 0. && modal > 0. {
                        max = modal;
                        next = modal;
                        self.current = modal;
                    }
                    continue;
                }
                if extruded && !s.contains('E') {
                    break;
                }
            }
            if s.contains("WIPE")
                || s.starts_with("; PA_CHANGE") && s.rsplit_once("RC:").is_some_and(|(_, r)| atoi(r) == 1)
            {
                break;
            }
            if let Some(v) = s.strip_prefix("G1 F") {
                let f = speed(v);
                if n == 0 {
                    self.current = f;
                }
                if max < f {
                    max = f;
                }
                if next < EPSILON {
                    next = f;
                }
            }
        }
        (next, if max > 0. { max } else { self.current })
    }
    pub fn process_layer(&mut self, w: &GCodeWriter, mut gcode: String) -> String {
        let c = w.config();
        let enabled = |i| *get_at(&c.adaptive_pressure_advance, i) != 0 && *get_at(&c.enable_pressure_advance, i) != 0;
        if !(0..c.adaptive_pressure_advance.len().max(c.enable_pressure_advance.len())).any(enabled)
            && !gcode.contains("; PA_CHANGE")
        {
            if !gcode.is_empty() && !gcode.ends_with('\n') {
                gcode.push('\n');
            }
            return gcode;
        }
        let mut out = String::with_capacity(gcode.len());
        let mut wipe = false;
        let lines: Vec<_> = gcode.split_terminator('\n').collect();
        for (n, &s) in lines.iter().enumerate() {
            if s.contains("WIPE_START") {
                wipe = true;
            }
            if !wipe && let Some(v) = s.strip_prefix("G1 F") {
                self.current = speed(v);
            }
            if let Some(f) = feedrate(s) {
                self.modal = f;
            }
            if s.contains("WIPE_END") {
                wipe = false;
            }
            if !s.starts_with("; PA_CHANGE") {
                writeln!(out, "{s}").unwrap();
                continue;
            }
            let Some(change) = Change::parse(s) else {
                continue;
            };
            let i = change.index;
            let (next, max) = self.lookahead(&lines[n + 1..]);
            let bridge = *get_at(&c.adaptive_pressure_advance_bridges, i);
            let override_bridge = change.bridge && bridge > EPSILON;
            let fallback =
                if *get_at(&c.enable_pressure_advance, i) != 0 { *get_at(&c.pressure_advance, i) } else { 0. };
            let mut predicted = fallback;
            let mut used = 0.;
            if !enabled(i) {
                if c.gcode_comments {
                    out.push_str("; APA: Tool doesnt have APA enabled\n");
                }
            } else {
                let model = self.models.entry(i).or_insert_with(|| {
                    let mut m = AdaptivePAInterpolator::default();
                    m.parse_and_set_data(get_at(&c.adaptive_pressure_advance_model, i).as_str());
                    m
                });
                if !model.initialized {
                    if c.gcode_comments {
                        out.push_str("; APA: Interpolator setup failed, using default pressure advance\n");
                    }
                } else {
                    used = if !change.overhang {
                        max.max(self.current)
                    } else if self.current == 0. || next == 0. {
                        self.current.max(next)
                    } else {
                        self.current.min(next)
                    };
                    predicted =
                        if override_bridge { bridge } else { model.interpolate(change.volume * used, change.accel) };
                    if predicted < 0. {
                        predicted = fallback;
                        if c.gcode_comments {
                            out.push_str("; APA: Interpolation failed, using fallback pressure advance value\n");
                        }
                    }
                }
            }
            if c.gcode_comments {
                writeln!(out, "{s}").unwrap();
                if override_bridge {
                    out.push_str("; APA Model Override (bridge)\n");
                }
                writeln!(out,"; APA Current Speed: {:.6}\n; APA Next Speed: {next:.6}\n; APA Max Next Speed: {max:.6}\n; APA Speed Used: {used:.6}",self.current).unwrap();
                writeln!(
                    out,
                    "; APA Flow rate: {:.6}\n; APA Prev PA: {:.6} New PA: {predicted:.6}",
                    change.volume * max,
                    self.previous_pa
                )
                .unwrap();
            }
            if self.last != Some(i) || (predicted - self.previous_pa).abs() > EPSILON {
                out += &w.set_pressure_advance(predicted, -1);
                self.previous_pa = predicted;
            }
            self.last = Some(i);
        }
        out
    }
    pub fn validate_model(model: &str) -> Result<(), String> {
        for (i, line) in model.split_terminator('\n').enumerate() {
            let text =
                line.split_terminator(',').map(|s| s.trim_matches([' ', '\t', '\r'])).collect::<Vec<_>>().join(",");
            if text.is_empty() {
                continue;
            }
            let error = |s: &str| format!("Line {}: {s}", i + 1);
            if !text.bytes().all(|b| b.is_ascii_digit() || b == b',' || b == b'.') {
                return Err(error("only numbers, commas and dots are allowed"));
            }
            if text.matches(',').count() != 2 {
                return Err(error("must contain exactly 3 comma-separated values (PA, flow, acceleration)"));
            }
            let mut fields = text.split_terminator(',');
            let mut read = |key: &str| {
                let v = stream_f64(fields.next().ok_or_else(|| error(&format!("missing {key} value")))?);
                v.ok.then_some(v.value).ok_or_else(|| error("invalid numeric value"))
            };
            let (pa, flow, accel) = (read("PA")?, read("flow")?, read("acceleration")?);
            if pa >= 2. {
                return Err(error("PA value must be less than 2"));
            }
            if flow <= pa {
                return Err(error("flow value must be greater than PA value"));
            }
            if accel <= flow {
                return Err(error("acceleration value must be greater than flow value"));
            }
        }
        Ok(())
    }
    pub fn has_measurements(model: &str) -> bool {
        model.split([',', '\n']).any(|s| {
            let v = stream_f64(s);
            v.ok && v.value != 0.
        })
    }
}
