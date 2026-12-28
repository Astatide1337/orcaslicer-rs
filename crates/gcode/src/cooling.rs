//! GCode/CoolingBuffer.cpp
use crate::{EPSILON, GCodeWriter};
use orca_clipper2::libstdcxx_sort::sort_by;
use orca_config::{
    cxx::{atoi, stream_f64},
    option::get_at,
};
use std::{cmp::Ordering, f64::consts::TAU};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Move,
    End,
    Tool(usize),
    Request(usize, bool),
    Belt(bool),
    Resume,
    Dwell,
}
struct Line<'a> {
    raw: &'a str,
    offset: usize,
    kind: Kind,
    adjustable: bool,
    external: bool,
    wipe: bool,
    feed: bool,
    slowed: bool,
    length: f32,
    speed: f32,
    time: f32,
    max: f32,
}
impl Line<'_> {
    fn can_slow(&self) -> bool {
        self.adjustable && self.time < self.max
    }
    fn slow(&mut self, time: f32) {
        self.slowed = true;
        self.time = time;
        if time > 0. {
            self.speed = self.length / time;
        }
    }
}
struct Tool<'a> {
    lines: Vec<Line<'a>>,
    enabled: bool,
    target: f32,
    min: f32,
    skip_outer: bool,
    total: f32,
    maximum: f32,
    count: usize,
    begin: usize,
    end: usize,
}
impl Tool<'_> {
    fn elapsed(&self) -> f32 {
        self.lines.iter().fold(0., |s, l| s + l.time)
    }
    fn stretch(&self, speed: f32) -> f32 {
        self.lines[..self.count].iter().filter(|l| l.speed > speed).fold(0., |t, l| t + l.time * (l.speed / speed - 1.))
    }
    fn slow(&mut self, speed: f32) {
        self.total = 0.;
        for l in &mut self.lines[..self.count] {
            if l.speed > speed {
                l.time *= (l.speed / speed).max(1.);
                l.speed = speed;
                l.slowed = true;
            }
            self.total += l.time;
        }
    }
}
fn cmp(a: f32, b: f32) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}
fn solve(tools: &[&mut Tool<'_>], mut speed: f32, stretch: f32) -> f32 {
    for _ in 0..20 {
        let mut num = 0.;
        let mut den = f64::from(stretch);
        for t in tools {
            for l in &t.lines[..t.count] {
                if l.speed > speed {
                    num += f64::from(l.time) * f64::from(l.speed);
                    den += f64::from(l.time);
                }
            }
        }
        if den < 0. {
            return speed;
        }
        let next = (num / den) as f32;
        if f64::from(next) < f64::from(speed) + EPSILON
            || !tools.iter().any(|t| t.lines[..t.count].iter().any(|l| l.speed > speed && l.speed < next))
        {
            return next;
        }
        speed = next;
    }
    speed
}
fn stretch(tools: &mut [&mut Tool<'_>], mut extra: f32) {
    let mut sorted: Vec<_> = tools.iter_mut().map(|t| &mut **t).collect();
    let mut speed = 0f32;
    for t in &mut sorted {
        t.begin = 0;
        t.end = 0;
        if t.count > 0 {
            speed = speed.max(t.lines[0].speed);
        }
    }
    sort_by(&mut sorted, |a, b| cmp(b.min, a.min));
    loop {
        let mut next = 0f32;
        for t in &mut sorted {
            t.end = t.begin;
            while t.end < t.count && f64::from(t.lines[t.end].speed) > f64::from(speed) - EPSILON {
                t.end += 1;
            }
            if t.end < t.count {
                next = next.max(t.lines[t.end].speed);
            }
        }
        let mut i = 0;
        while i < sorted.len() {
            let group = &mut sorted[i..];
            let min = group[0].min;
            if min == 0. {
                let total = group
                    .iter()
                    .fold(0., |s, t| s + t.lines.iter().filter(|l| l.can_slow()).fold(0., |s, l| s + l.time));
                let factor = (total + extra) / total;
                for t in group {
                    for l in &mut t.lines {
                        if l.can_slow() {
                            l.slow(l.max.min(l.time * factor));
                        }
                    }
                    t.total = t.elapsed();
                }
                return;
            }
            let mut limit = next.max(min);
            let capacity = group.iter().fold(0., |s, t| s + t.stretch(limit));
            let done = capacity >= extra;
            if done {
                limit = solve(group, limit, extra);
            } else {
                extra -= capacity;
            }
            for t in group {
                t.slow(limit);
            }
            if done {
                return;
            }
            i += 1;
            while i < sorted.len() && f64::from(sorted[i].min) > f64::from(min) - EPSILON {
                i += 1;
            }
        }
        if next == 0. {
            break;
        }
        for t in &mut sorted {
            t.begin = t.end;
        }
        speed = next;
    }
}
fn slowdown(tools: &mut [Tool<'_>]) -> f32 {
    let mut elapsed = 0.;
    let mut active = Vec::new();
    for t in tools {
        t.total = t.elapsed();
        t.maximum = 0.;
        for l in &t.lines {
            if l.can_slow() && l.max == f32::MAX {
                t.maximum = f32::MAX;
                break;
            }
            t.maximum += if l.can_slow() { l.max } else { l.time };
        }
        if t.enabled && !t.lines.is_empty() {
            sort_by(&mut t.lines, |a, b| b.can_slow().cmp(&a.can_slow()).then_with(|| cmp(b.speed, a.speed)));
            t.count = t.lines.iter().take_while(|l| l.can_slow()).count();
            active.push(t);
        } else {
            elapsed += t.total;
        }
    }
    sort_by(&mut active, |a, b| cmp(a.target, b.target));
    for i in 0..active.len() {
        let group = &mut active[i..];
        let target = group[0].target * 1.001;
        let total = group.iter().fold(elapsed, |s, t| s + t.total);
        if total <= target {
            if group.iter().fold(elapsed, |s, t| s + t.maximum) > target {
                stretch(group, target - total);
            } else {
                for t in &mut *group {
                    for l in &mut t.lines {
                        if l.can_slow() {
                            l.slow(l.max);
                        }
                    }
                    t.total = t.elapsed();
                }
            }
        }
        elapsed += group[0].elapsed();
    }
    elapsed
}

// Circle.cpp uses a float dot product but a double cross product.
pub fn arc_length(start: [f32; 2], end: [f32; 2], center: [f32; 2], ccw: bool) -> f32 {
    let [x, y] = [center[0] - start[0], center[1] - start[1]];
    let [u, v] = [center[0] - end[0], center[1] - end[1]];
    let angle = if ((x - u) * (x - u) + (y - v) * (y - v)).sqrt() < 1e-6 {
        TAU as f32
    } else {
        let cross = f64::from(x) * f64::from(v) - f64::from(y) * f64::from(u);
        let a = cross.atan2(f64::from(x * u + y * v)) as f32;
        match (ccw, a < 0.) {
            (true, true) => (TAU + f64::from(a)) as f32,
            (true, false) => a,
            (false, true) => a.abs(),
            (false, false) => (TAU - f64::from(a)) as f32,
        }
    };
    (x * x + y * y).sqrt() * angle
}
pub struct CoolingBuffer<'a> {
    writer: &'a GCodeWriter,
    ids: Vec<usize>,
    pending: String,
    pos: [f32; 7],
    pub tool: usize,
    pub nozzle: usize,
    base: i32,
    aux: i32,
    current: i32,
    belt: bool,
}
impl<'a> CoolingBuffer<'a> {
    pub fn new(writer: &'a GCodeWriter, ids: Vec<usize>) -> Self {
        let mut result = Self {
            writer,
            ids,
            pending: String::new(),
            pos: [0.; 7],
            tool: 0,
            nozzle: 0,
            base: -1,
            aux: -1,
            current: -1,
            belt: false,
        };
        result.reset(writer.position);
        result
    }
    pub fn reset(&mut self, p: [f64; 3]) {
        self.pos = [0.; 7];
        self.pos[..3].copy_from_slice(&p.map(|x| x as f32));
        self.pos[4] = *get_at(&self.writer.config().travel_speed, self.nozzle) as f32;
        self.belt = false;
        self.base = -1;
        self.aux = -1;
        self.current = -1;
    }
    pub fn process_layer(&mut self, gcode: &str, layer: usize, flush: bool, columns: &[usize]) -> String {
        self.pending.push_str(gcode);
        if !flush {
            return String::new();
        }
        let input = std::mem::take(&mut self.pending);
        let mut tools = self.parse(&input);
        let time = slowdown(&mut tools);
        let mut lines: Vec<_> = tools.into_iter().flat_map(|t| t.lines).collect();
        lines.sort_unstable_by_key(|l| l.offset);
        self.render(&input, lines, layer, time, columns)
    }
    fn parse<'b>(&mut self, input: &'b str) -> Vec<Tool<'b>> {
        let c = self.writer.config();
        let mut tools: Vec<_> = self
            .ids
            .iter()
            .map(|&i| Tool {
                lines: Vec::new(),
                enabled: *get_at(&c.slow_down_for_layer_cooling, i) != 0,
                target: *get_at(&c.slow_down_layer_time, i) as f32,
                min: *get_at(&c.slow_down_min_speed, i) as f32,
                skip_outer: *get_at(&c.dont_slow_down_outer_wall, i) != 0,
                total: 0.,
                maximum: 0.,
                count: 0,
                begin: 0,
                end: 0,
            })
            .collect();
        if tools.is_empty() {
            return tools;
        }
        let mut id = self.tool;
        let mut active = None;
        let mut started = false;
        let mut offset = 0;
        for raw in input.split_inclusive('\n') {
            let s = raw.strip_suffix('\n').unwrap_or(raw);
            let mut l = Line {
                raw,
                offset,
                kind: Kind::Move,
                adjustable: false,
                external: false,
                wipe: false,
                feed: false,
                slowed: false,
                length: 0.,
                speed: 0.,
                time: 0.,
                max: 0.,
            };
            offset += raw.len();
            let index = |id| self.ids.iter().position(|&i| i == id).unwrap_or(0);
            let t = &mut tools[index(id)];
            if let Some((cmd, args)) = s.split_once(' ')
                && matches!(cmd, "G0" | "G1" | "G2" | "G3" | "G92")
            {
                let mut p = self.pos;
                for word in args.split([' ', '\t']).filter(|s| !s.is_empty()) {
                    if word.starts_with(';') {
                        break;
                    }
                    if let Some(i) = b"XYZEFIJ".iter().position(|&b| b == word.as_bytes()[0]) {
                        p[i] = stream_f64(&word[1..]).value as f32;
                        if i == 4 {
                            p[i] /= 60.;
                            l.feed = cmd != "G92";
                        } else if i >= 5 {
                            p[i] += self.pos[i - 5];
                        }
                    }
                }
                l.external = s.contains(";_EXTERNAL_PERIMETER");
                l.wipe = s.contains(";_WIPE");
                if s.contains(";_EXTRUDE_SET_SPEED") {
                    started = true;
                    if !(l.wipe || t.skip_outer && l.external) {
                        l.adjustable = true;
                        active = Some(t.lines.len());
                    }
                }
                if cmd != "G92" {
                    if c.use_relative_e_distances {
                        self.pos[3] = 0.;
                    }
                    let [x, y, z, e]: [f32; 4] = std::array::from_fn(|i| p[i] - self.pos[i]);
                    let xy = if matches!(cmd, "G2" | "G3") {
                        let d = arc_length([self.pos[0], self.pos[1]], [p[0], p[1]], [p[5], p[6]], cmd == "G3");
                        d * d
                    } else {
                        x * x + y * y
                    };
                    l.length = if xy + z * z > 0. { (xy + z * z).sqrt() } else { e.abs() };
                    l.speed = p[4];
                    if l.length > 0. {
                        l.time = l.length / l.speed;
                    }
                    l.max = if active.is_none() {
                        l.time
                    } else if t.min == 0. {
                        f32::MAX
                    } else {
                        l.time.max(l.length / t.min)
                    };
                    if cmd != "G0"
                        && let Some(sm) = active.and_then(|i| t.lines.get_mut(i))
                    {
                        sm.length += l.length;
                        sm.time += l.time;
                        if sm.max != f32::MAX {
                            if l.max == f32::MAX {
                                sm.max = f32::MAX;
                            } else {
                                sm.max += l.max;
                            }
                        }
                        self.pos = p;
                        continue;
                    }
                }
                self.pos = p;
            } else if s.starts_with(";_EXTRUDE_END") {
                active = None;
                l.kind = Kind::End;
            } else if let Some(v) = s.strip_prefix(self.writer.toolchange_prefix()) {
                let n = v.bytes().take_while(u8::is_ascii_digit).count();
                if n == 0 {
                    continue;
                }
                let new = v[..n].parse::<u32>().unwrap_or(0) as usize;
                if new == id || new > *self.ids.iter().max().unwrap() {
                    continue;
                }
                id = new;
                l.kind = Kind::Tool(id);
            } else if s.starts_with("G4 ") {
                l.kind = Kind::Dwell;
                // npos is unsigned, so the S branch is taken even for a P-only dwell.
                l.time = s.split_once('S').map_or(0., |(_, v)| stream_f64(v).value as f32);
                l.max = l.time;
            } else if let Some(kind) = marker(s) {
                l.kind = kind;
            } else {
                continue;
            }
            if !started {
                l.time = 0.;
                l.max = 0.;
            }
            tools[index(id)].lines.push(l);
        }
        tools
    }
    fn set_tool_fans(&mut self, out: &mut String, layer: usize, time: f32, columns: &[usize]) -> Fans {
        let c = self.writer.config();
        let i = self.tool;
        let col = columns.get(i).copied().unwrap_or(i);
        let min = *get_at(&c.fan_min_speed, col) as f32;
        let mut base = if *get_at(&c.reduce_fan_stop_start_freq, i) != 0 { min } else { 0. };
        let mut aux = *get_at(&c.additional_cooling_fan_speed, col);
        let close = *get_at(&c.close_fan_the_first_x_layers, i);
        let full = *get_at(&c.full_fan_speed_layer, i);
        let initial = *get_at(&c.initial_layer_fan_speed, i);
        let override_first = initial >= 0 && close <= 0;
        let mut fans = Fans::default();
        let layer = layer as i32;
        if override_first && layer == 0 {
            base = initial as f32;
            fans.speed.fill(initial);
        } else if layer >= close {
            let max = *get_at(&c.fan_max_speed, col) as f32;
            let slow = *get_at(&c.slow_down_layer_time, i) as f32;
            let cool = *get_at(&c.fan_cooling_layer_time, i) as f32;
            if time < slow {
                base = max;
            } else if time < cool {
                let t = f64::from((time - slow) / (cool - slow));
                base = ((t * f64::from(min) + (1. - t) * f64::from(max)).floor() + 0.5) as i32 as f32;
            }
            let mut overhang = *get_at(&c.overhang_fan_speed, i);
            if layer + 1 < full {
                let ramp = |v: f32| {
                    let value = if override_first && close == 0 && full > 1 {
                        initial as f32 + layer as f32 / (full - 1) as f32 * (v - initial as f32)
                    } else {
                        v * ((layer + 1 - close) as f32 / (full - close) as f32)
                    };
                    ((value + 0.5) as i32).clamp(0, 255)
                };
                base = ramp(base) as f32;
                overhang = ramp(overhang as f32);
            }
            fans.speed = [
                overhang,
                *get_at(&c.internal_bridge_fan_speed, i),
                *get_at(&c.support_material_interface_fan_speed, i),
                *get_at(&c.ironing_fan_speed, i),
            ];
            fans.control = fans.speed.map(|v| v >= 0);
            fans.control[0] = overhang as f32 > base;
            if fans.speed[1] < 0 {
                fans.speed[1] = overhang;
                fans.control[1] = fans.control[0];
            }
        } else {
            base = 0.;
            aux = 0;
        }
        if self.base as f32 != base || self.current as f32 != base {
            self.base = base as i32;
            self.current = self.base;
            out.push_str(&self.writer.set_fan(self.base as u32));
        }
        if aux != self.aux {
            self.aux = aux;
            if c.auxiliary_fan {
                out.push_str(&self.writer.set_additional_fan(aux as u32));
            }
        }
        fans
    }
    fn render(&mut self, input: &str, lines: Vec<Line<'_>>, layer: usize, time: f32, columns: &[usize]) -> String {
        let mut out = String::with_capacity(input.len());
        let mut pos = 0;
        let mut feed = 0;
        let mut fans = self.set_tool_fans(&mut out, layer, time, columns);
        let mut requested = [false; 4];
        let mut resume = false;
        let mut update = self.belt;
        for l in lines {
            out.push_str(&input[pos..l.offset]);
            pos = l.offset + l.raw.len();
            match l.kind {
                Kind::Tool(id) => {
                    self.tool = id;
                    fans = self.set_tool_fans(&mut out, layer, time, columns);
                    update |= self.belt;
                    out.push_str(l.raw);
                }
                Kind::Request(i, on) => {
                    if i == 2 && !on && !requested[i] {
                        out.push_str(l.raw);
                    } else {
                        if !on || fans.control[i] && !requested[i] {
                            update = true;
                        }
                        if fans.control[i] {
                            requested[i] = on;
                        }
                    }
                }
                Kind::Resume => {
                    if self.base != -1 && !resume && !requested.contains(&true) {
                        resume = true;
                        update = true;
                    }
                    if self.aux != -1 && self.writer.config().auxiliary_fan {
                        out.push_str(&self.writer.set_additional_fan(self.aux as u32));
                    }
                }
                Kind::Belt(active) => {
                    self.belt = active;
                    update = true;
                }
                Kind::End => (),
                Kind::Move if l.feed || l.external || l.adjustable || l.wipe => l.rewrite(&mut out, &mut feed),
                _ => out.push_str(l.raw),
            }
            if update {
                let speed = if self.belt {
                    resume = false;
                    0
                } else if let Some(i) = requested.iter().position(|&v| v) {
                    fans.speed[i]
                } else if resume && self.current != -1 {
                    out += &self.writer.set_fan(self.current as u32);
                    resume = false;
                    self.current
                } else {
                    self.base
                };
                if self.current != speed {
                    out += &self.writer.set_fan(speed as u32);
                    self.current = speed;
                }
                update = false;
            }
        }
        out.push_str(&input[pos..]);
        out
    }
}
#[derive(Default)]
struct Fans {
    speed: [i32; 4],
    control: [bool; 4],
}
fn marker(s: &str) -> Option<Kind> {
    let tag = s.strip_prefix(";_")?;
    for (i, name) in ["OVERHANG", "INTERNAL_BRIDGE", "SUPP_INTERFACE", "IRONING"].iter().enumerate() {
        if let Some(rest) = tag.strip_prefix(name) {
            if rest.starts_with("_FAN_START") {
                return Some(Kind::Request(i, true));
            }
            if rest.starts_with("_FAN_END") {
                return Some(Kind::Request(i, false));
            }
        }
    }
    if tag.starts_with("FORCE_RESUME_FAN_SPEED") {
        Some(Kind::Resume)
    } else if tag.starts_with("BELT_BAND_START") {
        Some(Kind::Belt(true))
    } else if tag.starts_with("BELT_BAND_END") {
        Some(Kind::Belt(false))
    } else {
        None
    }
}
impl Line<'_> {
    fn rewrite(&self, out: &mut String, feed: &mut i32) {
        let s = self.raw;
        let end = s.find(';').unwrap_or(s.len());
        let Some(at) = s.find(" F") else {
            out.push_str(s);
            return;
        };
        let pos = at + 2;
        let new = if self.slowed { (60. * f64::from(self.speed) + 0.5).floor() as i32 } else { atoi(&s[pos..]) };
        let tagged = self.adjustable || self.external || self.wipe;
        if new == *feed && (tagged || self.length == 0.) {
            return;
        }
        if new == *feed || self.slowed {
            if new == *feed {
                let prefix = s[..at].trim_end_matches([' ', '\t']);
                if !matches!(prefix, "G0" | "G1") {
                    out.push_str(prefix);
                }
            } else {
                out.push_str(&s[..pos]);
                out.push_str(&new.to_string());
                *feed = new;
            }
            let next = pos + s[pos..].find([' ', ';', '\n']).unwrap_or(s.len() - pos);
            if next < end {
                out.push_str(&s[next..end]);
            }
        } else {
            out.push_str(&s[..end]);
            *feed = new;
        }
        if tagged {
            let mut note = s[end..].replace(";_EXTRUDE_SET_SPEED", "");
            if self.external {
                note = note.replace(";_EXTERNAL_PERIMETER", "");
            }
            if self.wipe {
                note = note.replace(";_WIPE", "");
            }
            out.push_str(&note);
        } else {
            out.push_str(&s[end..]);
        }
    }
}
