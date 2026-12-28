//! GCodeProcessor::PreCoolingInjector. Usage intervals use line numbers after
//! the first export pass. Time lookups use cumulative, single-precision seconds.
use super::*;
use std::{collections::BTreeMap, fmt::Write};
type Tool = (i32, i32);
const EMPTY: Tool = (-1, -1);
#[derive(Clone, Copy)]
struct Usage {
    start: u32,
    post: u32,
    end: u32,
    first: Tool,
    last: Tool,
    ignore: bool,
}
impl Usage {
    fn new(start: u32, first: Tool) -> Self {
        Self { start, post: start, end: start, first, last: first, ignore: false }
    }
}
fn param(s: &str, key: &str) -> Option<i32> {
    let tail = s.split_once(key)?.1.trim_start();
    tail[..tail.bytes().take_while(u8::is_ascii_digit).count()].parse().ok()
}
/// A number as streams read it, and the text after it.
fn integer(s: &str) -> Option<(i32, &str)> {
    let s = s.trim_start();
    let sign = usize::from(s.starts_with(['+', '-']));
    let end = sign + s[sign..].bytes().take_while(u8::is_ascii_digit).count();
    Some((s[..end].parse().ok()?, &s[end..]))
}
struct Pass<'a> {
    c: &'a PrintConfig,
    group: &'a NozzleGroup,
    moves: &'a [MoveVertex],
    time: Vec<f32>,
    skip: Vec<(u32, u32)>,
    ops: BTreeMap<u32, String>,
}
impl Pass<'_> {
    /// The nozzle of a filament that a change does not name is the one of this layer.
    fn tool(&self, f: i32, h: Option<i32>, layer: usize) -> Tool {
        let layers = &self.group.layers;
        let row = layers.get(layer).or(layers.first()).unwrap_or(&self.group.first);
        (f, h.or_else(|| row.get(f as usize).map(|&n| n as i32)).unwrap_or(-1))
    }
    fn extruder(&self, n: i32) -> Option<usize> {
        self.group.extruders.get(&(n as usize)).copied()
    }
    fn build(&mut self, input: &str, ids: &[u32]) {
        let (mut start, mut end) = (u32::MAX, u32::MAX);
        let mut changes: Vec<Usage> = Vec::new();
        let mut explicit = vec![Usage::new(0, EMPTY)];
        let mut layer = 0;
        for (line, &id) in input.lines().zip(&ids[1..]) {
            match line {
                "; MACHINE_START_GCODE_END" => start = id,
                "; MACHINE_END_GCODE_START" => end = id,
                // Counted from one, unlike the layers of the groups.
                "; CHANGE_LAYER" | ";LAYER_CHANGE" => layer += 1,
                "; SKIPPABLE_START" => self.skip.push((id, 0)),
                "; SKIPPABLE_END" => {
                    if let Some(s) = self.skip.last_mut() {
                        s.1 = id;
                    }
                }
                _ => {}
            }
            let s = line.trim_start();
            let text = if s.starts_with("M1020") {
                s.split_once('S').map(|v| v.1)
            } else {
                s.strip_prefix('T').or_else(|| s.strip_prefix(";VT"))
            };
            let f = text.and_then(integer);
            if let Some((f, rest)) = f.filter(|&(x, _)| (0..255).contains(&x) && id >= start && id <= end) {
                let nozzle = rest.split_once('H').map(|(_, v)| integer(v).map_or(0, |v| v.0)).filter(|&n| n != -1);
                if let Some(v) = changes.last_mut() {
                    v.post = id;
                    v.end = id;
                }
                changes.push(Usage::new(id, self.tool(f, nozzle, layer)));
            } else if s.starts_with("; NOZZLE_CHANGE_START") {
                explicit.last_mut().unwrap().post = id;
            } else if s.starts_with("; NOZZLE_CHANGE_END") {
                let v = explicit.last_mut().unwrap();
                v.last = (param(s, "OF").unwrap_or(-1), param(s, "ON").unwrap_or(-1));
                v.end = id;
                explicit.push(Usage::new(id, (param(s, "NF").unwrap_or(-1), param(s, "NN").unwrap_or(-1))));
            } else if s.starts_with("; CP_TOOLCHANGE_WIPE") {
                explicit.last_mut().unwrap().ignore =
                    param(s, "CT").unwrap_or(0) != 0 || param(s, "FL").unwrap_or(0) != 0;
            }
        }
        if let Some(v) = changes.last_mut() {
            v.post = end;
            v.end = end;
        }
        let simple = explicit.len() == 1;
        let uses = if simple {
            changes
        } else {
            let first = changes.first().map_or(0, |v| v.first.0);
            explicit[0].first = (first, self.group.first.get(first as usize).map_or(-1, |&n| n as i32));
            explicit[0].start = start;
            let v = explicit.last_mut().unwrap();
            v.post = end;
            v.end = end;
            v.last = changes.last().map_or((0, -1), |v| v.last);
            explicit
        };
        let mut by_tool = BTreeMap::<i32, Vec<Usage>>::new();
        for v in uses {
            let e = self.extruder(v.first.1).map_or(if simple { 0 } else { -1 }, |n| n as i32);
            by_tool.entry(e).or_default().push(v);
        }
        let mut gaps = vec![];
        for (e, mut list) in by_tool {
            list.insert(0, Usage::new(start, EMPTY));
            list.push(Usage::new(end, EMPTY));
            for pair in list.windows(2) {
                gaps.push((e, pair[0], pair[1]));
            }
        }
        orca_clipper2::libstdcxx_sort::sort_by(&mut gaps, |a, b| (a.1.end, a.2.start).cmp(&(b.1.end, b.2.start)));
        let mut sorted = BTreeMap::<i32, Vec<_>>::new();
        for (e, a, b) in gaps {
            sorted.entry(e).or_default().push((a, b));
        }
        for list in sorted.values() {
            for (i, &(a, b)) in list.iter().enumerate() {
                self.inject(a, b, i + 1 < list.len(), simple || b.ignore);
            }
        }
    }
    fn inject(&mut self, a: Usage, b: Usage, heat: bool, ignore: bool) {
        let lower = |id| self.moves.partition_point(|v| v.gcode_id < id);
        let lo = lower(a.end);
        let Some(hi) = lower(b.start).checked_sub(1) else { return };
        let partial = lower(a.post);
        if lo >= hi || partial >= self.moves.len() || lo == 0 {
            return;
        }
        let gap = self.time[hi] - self.time[lo - 1];
        let post = self.time[lo - 1] - if partial == 0 { 0. } else { self.time[partial - 1] };
        let c = self.c;
        let (old, n) = a.last;
        let (new, next) = b.first;
        let e = self.extruder(if n < 0 { next } else { n }).unwrap_or(0);
        let rate = |v: &[f64]| v.get(e).or(v.first()).copied().unwrap_or(1.) as f32;
        let cool = rate(&c.hotend_cooling_rate);
        let warm = rate(&c.hotend_heating_rate);
        let temp = |id: i32, default: i32| {
            if id < 0 {
                return default;
            }
            let t = *get_at(&c.nozzle_temperature, id as usize);
            if t == 0 { *get_at(&c.nozzle_temperature_initial_layer, id as usize) } else { t }
        };
        let mut current = temp(old, 140) as f32;
        let print = temp(new, 0);
        let mut target = if !ignore && new >= 0 {
            (print as f64 - *get_at(&c.filament_preheat_temperature_delta, new as usize)) as i32
        } else {
            print
        };
        if self.group.switcher && heat && c.extruder_type.windows(2).any(|p| p[0] != p[1]) {
            target = target.min(
                print
                    - if c.nozzle_diameter.first().copied().unwrap_or(0.4) as f32 as f64 >= 0.6 - EPSILON {
                        40
                    } else {
                        20
                    },
            );
        }
        let mut emit = |id: u32, t: i32, heating: bool, comment: &str| {
            let out = self.ops.entry(id).or_default();
            if heating {
                write!(out, "M632 S{new}").unwrap();
                if self.group.dynamic {
                    write!(out, " H{next}").unwrap();
                }
                if *get_at(&c.extruder_max_nozzle_count, e) > 1 {
                    out.push_str(" N R");
                }
                out.push_str(" W\n");
            }
            out.push_str("M400\nM104");
            if self.group.hotend_as_extruder {
                write!(out, " I{}", if heating || old < 0 { new } else { old }).unwrap();
            } else {
                write!(out, " T{}", c.physical_extruder_map.get(e).copied().unwrap_or(e as i32)).unwrap();
            }
            writeln!(out, " S{t} N0 ;Multi extruder pre {comment}").unwrap();
            if heating {
                out.push_str("M633\n");
            }
        };
        let pre = c.filament_pre_cooling_temperature.get(old as usize).copied().unwrap_or(0) as f32;
        if pre > 0. && pre < current {
            if gap + post < 0. {
                return;
            }
            current = (current - current.min((current - pre).min(post * cool))).max(25.);
            emit(a.post, current as i32, false, "cooling in post extrusion");
        } else if gap < 0. {
            return;
        }
        if !heat {
            if (target as f32) < current {
                emit(a.end, target.max(25), false, "cooling");
            }
            return;
        }
        let mid = ((current * warm + target as f32 * cool - gap * cool * warm) / (cool + warm)).max(25.);
        let t = self.time[hi] - (target as f32 - mid) / warm;
        let count = self.time[lo..=hi].partition_point(|&v| v <= t);
        if count == 0 {
            return;
        }
        let mut i = lo + count - 1;
        while i > lo {
            let id = self.moves[i].gcode_id;
            let k = self.skip.partition_point(|&(a, _)| a <= id);
            if k == 0 || id > self.skip[k - 1].1 {
                break;
            }
            let n = self.moves[lo..i].partition_point(|v| v.gcode_id < self.skip[k - 1].0);
            if n == 0 {
                break;
            }
            i = lo + n - 1;
        }
        let delta = (((self.time[i] - self.time[lo]) * cool) as i32).min(current as i32);
        if delta != 0 {
            emit(a.end, (current as i32 - delta).max(25), false, "cooling");
            emit(self.moves[i].gcode_id, target, true, "heating");
        }
    }
}
impl GCodeProcessor {
    pub(super) fn inject_heaters(&mut self, input: &str, ids: &[u32], text: &mut String) {
        let Some(group) = &self.result.nozzle_group else { return };
        let moves = &self.result.moves;
        let mut sum = 0.;
        let time = moves
            .iter()
            .map(|v| {
                sum += v.time[0];
                sum
            })
            .collect();
        let mut pass = Pass { c: &self.config, group, moves, time, skip: vec![], ops: BTreeMap::new() };
        pass.build(input, ids);
        let ops = pass.ops;
        if ops.is_empty() {
            return;
        }
        let old = std::mem::take(text);
        for (i, line) in old.split_inclusive('\n').enumerate() {
            text.push_str(line);
            if let Some(s) = ops.get(&(i as u32 + 1)) {
                text.push_str(s);
            }
        }
        self.result.lines_ends = text.match_indices('\n').map(|(i, _)| i + 1).collect();
        let mut it = ops.iter().peekable();
        let mut offset = 0;
        for v in &mut self.result.moves {
            while it.peek().is_some_and(|&(&id, _)| id < v.gcode_id) {
                offset += it.next().unwrap().1.lines().count() as u32;
            }
            v.gcode_id += offset;
        }
    }
}
