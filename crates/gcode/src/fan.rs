//! GCode/FanMover.cpp. A queue of timed moves allows fan changes to be
//! inserted before the extrusion that needs the new fan speed.
use crate::{Axis::*, EPSILON, GCodeLine, GCodeReader, GCodeWriter};
use orca_config::{
    cxx::{atoi, stream_f64},
    enums::GCodeFlavor::{self, *},
};
use orca_toolpath::ExtrusionRole;
use std::{collections::VecDeque, fmt::Write};

#[derive(Clone)]
struct Entry {
    raw: String,
    time: f32,
    fan: i16,
    kick: bool,
    start: [f32; 4],
    delta: [f32; 4],
    role: ExtrusionRole,
}
impl Entry {
    fn new(raw: String, time: f32, fan: i16, kick: bool) -> Self {
        Self { raw, time, fan, kick, start: [0.; 4], delta: [0.; 4], role: ExtrusionRole::None }
    }
    fn split(&mut self, at: f32, relative: bool, high: bool) -> Self {
        let f = at / self.time;
        let mut before = self.clone();
        before.time *= f;
        self.time *= 1. - f;
        let digits = 3 + usize::from(high && !self.role.is_support());
        for (i, axis) in ['X', 'Y', 'Z', 'E'].into_iter().enumerate() {
            if self.delta[i] == 0. {
                continue;
            }
            before.delta[i] *= f;
            self.delta[i] *= 1. - f;
            if i == 3 && relative {
                replace(&mut before.raw, axis, before.delta[i], digits + 2);
                replace(&mut self.raw, axis, self.delta[i], digits + 2);
            } else {
                self.start[i] += before.delta[i];
                replace(&mut before.raw, axis, self.start[i], if i == 3 { digits + 2 } else { digits });
            }
        }
        before
    }
}
fn replace(line: &mut String, axis: char, v: f32, digits: usize) {
    let pos = line.find(&format!(" {axis}")).map_or(1, |i| i + 2);
    let end = line
        .as_bytes()
        .iter()
        .enumerate()
        .skip(pos + 1)
        .find(|(_, b)| matches!(b, b' ' | b';'))
        .map_or(line.len(), |(i, _)| i);
    if line.is_char_boundary(pos) {
        line.replace_range(pos..end, &format!("{v:.digits$}"));
    }
}
fn fan_speed(line: &str, flavor: GCodeFlavor) -> i16 {
    let axis = |a| line.split_once(&format!(" {a}")).map(|(_, s)| stream_f64(s).value as f32);
    if line.starts_with("M106") {
        if matches!(flavor, Mach3 | Machinekit) {
            return axis('P').unwrap_or_default() as i16;
        }
        if axis('P').is_some_and(|v| v != 1.) {
            return -1;
        }
        axis('S').unwrap_or_default() as i16
    } else if line.starts_with("M127") || line.starts_with("M107") {
        0
    } else if matches!(flavor, MakerWare | Sailfish) && line.starts_with("M126") {
        axis('T').unwrap_or_default() as i16
    } else {
        -1
    }
}

pub struct FanMover<'a> {
    writer: &'a GCodeWriter,
    reader: GCodeReader,
    delay: f32,
    relative: bool,
    overhangs: bool,
    kick: f32,
    role: ExtrusionRole,
    speed: f64,
    custom: bool,
    front: i16,
    back: i16,
    remaining: Entry,
    buffer: VecDeque<Entry>,
    duration: f64,
}
impl<'a> FanMover<'a> {
    pub fn new(writer: &'a GCodeWriter, delay: f32, relative: bool, overhangs: bool, kick: f32) -> Self {
        Self {
            writer,
            reader: GCodeReader::new(writer.config()),
            delay: if delay > 0. { delay.max(0.01) } else { 0. },
            relative,
            overhangs,
            kick,
            role: ExtrusionRole::Custom,
            speed: 1000. / 60.,
            custom: false,
            front: 0,
            back: 0,
            remaining: Entry::new(String::new(), -1., 0, false),
            buffer: VecDeque::new(),
            duration: 0.,
        }
    }
    pub fn process_gcode(&mut self, gcode: &str, flush: bool) -> String {
        let mut out = String::with_capacity(gcode.len());
        self.duration = self.buffer.iter().map(|e| f64::from(e.time)).sum();
        let mut reader = self.reader.clone();
        reader.parse_buffer(gcode, |r, l| self.process_line(r, l, &mut out));
        self.reader = reader;
        if flush {
            while !self.buffer.is_empty() {
                let e = self.remove(0);
                writeln!(out, "{}", e.raw).unwrap();
                if e.fan >= 0 {
                    self.front = e.fan;
                }
            }
        }
        out
    }
    fn remove(&mut self, i: usize) -> Entry {
        let e = self.buffer.remove(i).unwrap();
        self.duration -= f64::from(e.time);
        e
    }
    fn remove_slow(&mut self, min: i16, mut time: f32) {
        let mut i = 0;
        while i < self.buffer.len() && time > 0. {
            let e = &self.buffer[i];
            time -= e.time;
            if e.fan >= 0 && e.fan < min {
                self.remove(i);
            } else {
                i += 1;
            }
        }
    }
    fn insert(&mut self, i: usize, at: f32, e: Entry) {
        let item = &mut self.buffer[i];
        if f64::from(at) > f64::from(item.time) * 0.9 {
            self.buffer.insert(i + 1, e);
        } else if f64::from(at) < f64::from(item.time) * 0.1 || !item.raw.starts_with("G1 ") {
            self.buffer.insert(i, e);
        } else {
            let before = item.split(at, self.relative, self.writer.config().high_precision_gcode);
            self.buffer.insert(i, before);
            self.buffer.insert(i + 1, e);
        }
    }
    fn print_split(&mut self, at: f32, cmd: &str, out: &mut String) {
        let mut e = self.remove(0);
        let cmd = cmd.strip_suffix('\n').unwrap_or(cmd);
        if f64::from(at) > f64::from(e.time) * 0.9 {
            writeln!(out, "{}\n{cmd}", e.raw).unwrap();
            return;
        }
        if f64::from(at) >= f64::from(e.time) * 0.1 && e.raw.starts_with("G1 ") {
            let before = e.split(at, self.relative, self.writer.config().high_precision_gcode);
            writeln!(out, "{}", before.raw).unwrap();
        }
        writeln!(out, "{cmd}\n{}", e.raw).unwrap();
    }
    fn advance(&mut self, raw: &str, fan: i16, out: &mut String) {
        let kick = self.kick > 0. && fan > self.front;
        self.remove_slow(fan, (self.duration + 1.) as f32);
        if kick {
            self.remove_slow(255, self.kick);
        }
        let full = self.writer.set_fan(100);
        if self.buffer.front().is_some_and(|e| self.duration - f64::from(e.time) * 0.1 > f64::from(self.delay)) {
            self.print_split((self.duration - f64::from(self.delay)) as f32, if kick { &full } else { raw }, out);
        } else if kick {
            out.push_str(&full);
        } else {
            writeln!(out, "{raw}").unwrap();
        }
        if kick {
            let mut time = self.kick * f32::from(fan - self.front) / 100.;
            for i in 0..self.buffer.len() {
                if time <= 0. {
                    break;
                }
                let duration = self.buffer[i].time;
                time -= duration;
                if time < 0. {
                    self.insert(i, duration + time, Entry::new(raw.into(), 0., fan, true));
                    break;
                }
            }
            if time > 0. {
                self.remaining = Entry::new(raw.into(), time, fan, true);
            }
        }
        self.front = fan;
    }
    fn process_line(&mut self, r: &GCodeReader, l: &GCodeLine<'_>, out: &mut String) {
        let mut flush = false;
        let cmd = l.cmd();
        let raw = l.raw.as_ref();
        let mut time = 0.;
        let mut fan = -1;
        if cmd.len() > 1 {
            if l.has(F) {
                self.speed = f64::from(l.value(F) / 60.);
            }
            match cmd.as_bytes()[0].to_ascii_uppercase() {
                b'G' if matches!(atoi(&cmd[1..]), 0 | 1) => {
                    let [x, y, z] = [X, Y, Z].map(|a| f64::from(l.dist(r, a)));
                    let d = x * x + y * y + z * z;
                    if d > 0. {
                        time = d.sqrt() / self.speed;
                    }
                }
                b'M' => {
                    fan = fan_speed(raw, self.writer.config().gcode_flavor);
                    if fan >= 0 {
                        fan = (100. * f64::from(fan) / 255.) as i16;
                        self.remaining.time = -1.;
                        if self.custom {
                            flush = true;
                        } else {
                            if self.back < fan {
                                if self.delay > 0. && (!self.overhangs || self.role == ExtrusionRole::OverhangPerimeter)
                                {
                                    time = -1.;
                                    self.advance(raw, fan, out);
                                } else if self.kick > 0. && self.back < fan - 10 {
                                    time = -1.;
                                    self.buffer.push_back(Entry::new(self.writer.set_fan(100), 0., fan, true));
                                    self.remaining = Entry::new(
                                        raw.into(),
                                        self.kick * f32::from(fan - self.back) / 100.,
                                        fan,
                                        true,
                                    );
                                }
                            }
                            self.back = fan;
                        }
                    }
                }
                _ => (),
            }
        } else if raw.starts_with(';') {
            if raw.len() > 10
                && let Some(role) = raw.strip_prefix(";TYPE:")
            {
                self.role = ExtrusionRole::from_name(role);
            }
            if raw.starts_with(";_FAN_MOVER_SKIP_") {
                self.custom = raw.starts_with(";_FAN_MOVER_SKIP_START");
                time = -1.;
            }
            if raw.len() > 16 && raw.starts_with("; custom gcode") {
                self.custom = !raw.starts_with("; custom gcode end");
            }
        }
        if time < 0. {
            return;
        }
        let mut e = Entry::new(raw.into(), time as f32, fan, false);
        e.role = self.role;
        for (i, a) in [X, Y, Z, E].into_iter().enumerate() {
            if l.has(a) {
                e.start[i] = r.position[i];
                e.delta[i] = if a == E && self.relative { l.value(E) } else { l.dist(r, a) };
            }
        }
        self.duration += f64::from(e.time);
        self.buffer.push_back(e);
        if self.remaining.time > 0. && time > 0. {
            self.remaining.time = (f64::from(self.remaining.time) - time) as f32;
            if self.remaining.time < 0. {
                let at = (time + f64::from(self.remaining.time)) as f32;
                self.insert(
                    self.buffer.len() - 1,
                    at,
                    Entry::new(self.remaining.raw.clone(), 0., self.remaining.fan, true),
                );
            }
        }
        while self
            .buffer
            .front()
            .is_some_and(|e| flush || self.duration - f64::from(e.time) > f64::from(self.delay) - EPSILON)
        {
            let e = self.remove(0);
            if e.fan < 0 || e.fan != self.front || e.kick {
                if e.kick && e.fan < self.front {
                    out.push_str(&self.writer.set_fan(e.fan as u32));
                } else {
                    writeln!(out, "{}", e.raw).unwrap();
                }
                if e.fan >= 0 {
                    self.front = e.fan;
                }
            }
        }
    }
}
