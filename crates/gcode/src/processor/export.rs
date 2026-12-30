use super::*;
use crate::{GCodeError, GCodeWriter};
use std::{borrow::Cow, fmt::Write, fs, path::Path};

#[derive(Default)]
pub struct ExportValues {
    pub tower_cost: f64,
    pub tower_filament: f64,
}

pub fn time_dhms(mut t: f32) -> String {
    let d = (t / 86400.) as i32;
    t -= d as f32 * 86400.;
    let h = (t / 3600.) as i32;
    t -= h as f32 * 3600.;
    let m = (t / 60.) as i32;
    t -= m as f32 * 60.;
    let s = t as i32;
    if d > 0 {
        format!("{d}d {h}h {m}m {s}s")
    } else if h > 0 {
        format!("{h}h {m}m {s}s")
    } else if m > 0 {
        format!("{m}m {s}s")
    } else if t > 1. {
        format!("{s}s")
    } else {
        format!("{t:.6}s")
    }
}
pub fn short_time(t: f32) -> String {
    let mut s = t as i32;
    if s >= 3600 && s % 60 >= 30 {
        s += 60;
    }
    let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
    if d > 0 {
        format!("{d}d{h}h{m}m")
    } else if h > 0 {
        format!("{h}h{m}m")
    } else if m > 0 {
        format!("{m}m{}s", s % 60)
    } else if t > 0. && t < 1. {
        "<1s".into()
    } else {
        format!("{s}s")
    }
}
fn minutes(t: f32) -> i32 {
    ((t + 0.5) / 60.) as i32
}
struct Progress {
    index: usize,
    last: (i32, i32),
    stop: i32,
    main: char,
    remaining: char,
    pause: char,
}
impl Progress {
    fn new(m: &TimeMachine, i: usize) -> Self {
        let (main, remaining, pause) = if i == 0 { ('P', 'R', 'C') } else { ('Q', 'S', 'D') };
        let total = minutes(m.time as f32);
        Self { index: 0, last: (0, total), stop: total, main, remaining, pause }
    }
    fn line(&self, (percent, time): (i32, i32)) -> String {
        format!("M73 {}{percent} {}{time}\n", self.main, self.remaining)
    }
    fn update(&mut self, m: &TimeMachine, id: u32, out: &mut Output<'_>) {
        let cache = &m.cache;
        while self.index < cache.len() && cache[self.index].0 < id {
            self.index += 1;
        }
        let Some(&(line, _, elapsed)) = cache.get(self.index) else { return };
        if line != id {
            return;
        }
        let next = ((100. * elapsed) as f64 / m.time, (m.time - elapsed as f64) as f32);
        let state = (next.0 as i32, minutes(next.1));
        if self.last != state {
            out.append(self.line(state), false);
            self.last = state;
        }
        let stop = m.stops.partition_point(|x| x.1 <= elapsed);
        let Some(&(_, end)) = m.stops.get(stop) else { return };
        let time = minutes(end - elapsed);
        if self.stop == time {
            return;
        }
        let fraction = |t: f32| format!("{:.2}", (end - t) / 60.);
        let last = cache.get(self.index + 1).is_none_or(|&(_, _, t)| {
            m.stops.partition_point(|x| x.1 <= t) != stop
                || (fraction(elapsed).parse::<f64>().unwrap() > 0. && fraction(t).parse::<f64>().unwrap() == 0.)
        });
        if time > 0 || last {
            let value = if time == 0 && stop + 1 != m.stops.len() { fraction(elapsed) } else { time.to_string() };
            out.append(format!("M73 {}{value}\n", self.pause), false);
            self.stop = time;
        }
    }
}
struct Output<'a> {
    lines: Vec<(Cow<'a, str>, [f32; 2])>,
    ids: Vec<u32>,
    times: [f32; 2],
}
impl<'a> Output<'a> {
    fn append(&mut self, text: impl Into<Cow<'a, str>>, map: bool) {
        let line = text.into();
        if !line.is_empty() {
            self.lines.push((line, self.times));
            if map {
                *self.ids.last_mut().unwrap() = self.lines.len() as u32;
            }
        }
    }
    fn preheat(&mut self, cmd: &str, layer: u32, c: &PrintConfig, xl: bool, stealth: bool) {
        // Unlike this parser, the program takes no plus sign. It warms up the last filament for one that is missing,
        // and reads memory before the temperatures for a negative one (see the decisions), which heats nothing here.
        let Some(tool) = cmd[1..].parse::<usize>().ok().filter(|_| !cmd.starts_with("T+")) else { return };
        let tool = tool.min(c.filament_diameter.len() - 1);
        let physical = c.physical_extruder_map.get(tool).copied().unwrap_or(tool as i32);
        let first = *get_at(&c.nozzle_temperature_initial_layer, tool);
        let normal = *get_at(&c.nozzle_temperature, tool);
        let temp = if layer > 1 && normal != 0 { normal } else { first };
        let steps = c.preheat_steps.max(1);
        let step = c.preheat_time as f32 / steps as f32;
        let mut last = 0.;
        let mut offset = 0;
        for n in 1..=steps {
            let threshold = self.times[0] - n as f32 * step;
            let start = self.lines.len().saturating_sub(offset);
            let mut j = start;
            while j > 0 {
                let (line, t) = &mut self.lines[j - 1];
                let token = command(line);
                if t[0] < self.times[0] - 1.1 * (c.preheat_time as f32).max(120.) {
                    return;
                }
                if token == cmd
                    || ["G28", "G29", "PRINT_START", "START_PRINT"].iter().any(|s| token.eq_ignore_ascii_case(s))
                {
                    return;
                }
                if t[0] <= threshold {
                    break;
                }
                if token == "M104"
                    && line.contains("cooldown")
                    && GCodeLine::parse(line).has_value('T').is_some_and(|v| v as i32 == physical)
                {
                    *line = Cow::Borrowed("; removed M104\n");
                }
                j -= 1;
            }
            if j == 0 {
                return;
            }
            let times = self.lines[j - 1].1;
            if j == start || times[0] == last {
                continue;
            }
            last = times[0];
            let sec = (self.times[0] - last).round() as i32;
            let text = if xl {
                let mut line = format!("M104.1 T{tool} P{sec}");
                if stealth {
                    write!(line, " Q{}", (self.times[1] - times[1]).round() as i32).unwrap();
                }
                format!("{line} S{temp}\n")
            } else {
                GCodeWriter::temperature(
                    temp as u32,
                    c.gcode_flavor,
                    false,
                    physical,
                    &format!("preheat T{physical} time: {sec}s"),
                )
            };
            offset = self.lines.len() - j + 1;
            self.lines.insert(j, (Cow::Owned(text), times));
            for id in self.ids.iter_mut().rev().take(offset - 1) {
                *id += 1;
            }
        }
    }
}
fn command(line: &str) -> &str {
    line.trim_start_matches([' ', '\t']).split([' ', '\t', ';', '\n', '\r']).next().unwrap_or_default()
}
struct Replacements {
    filament: Vec<(&'static str, String)>,
    inline: Vec<(&'static str, String)>,
}
impl Replacements {
    fn new(p: &GCodeProcessor, values: &ExportValues) -> Self {
        let s = &p.result.filament.usage;
        let n = s.diameters.len();
        let mut mm = vec![0.; n];
        let mut cm = mm.clone();
        let mut grams = mm.clone();
        let mut costs = mm.clone();
        for (&i, &vol) in &s.total {
            let r = 0.5 * s.diameters[i] as f64;
            mm[i] = vol / (PI * (r * r));
            cm[i] = vol * 0.001;
            grams[i] = cm[i] * s.densities[i] as f64;
            costs[i] = grams[i] * s.costs[i] as f64 * 0.001;
        }
        let g = grams.iter().sum::<f64>();
        let cost = costs.iter().sum::<f64>();
        let length = mm.iter().sum::<f64>() / 1000.;
        let format = |values: &[f64]| values.iter().map(|v| format!(" {v:.2}")).collect::<Vec<_>>().join(",");
        let filament = vec![
            ("; filament used [mm] =", format(&mm)),
            ("; filament used [g] =", format(&grams)),
            ("; total filament used [g] =", format(&[g])),
            ("; filament used [cm3] =", format(&cm)),
            ("; filament cost =", format(&costs)),
            ("; total filament cost =", format(&[cost])),
        ];
        let t = s.time.max(0.);
        let sec = t as i32;
        let inline = vec![
            ("@PRINT_TIME_TOTAL_SEC@", format!("{t:.2}")),
            ("@PRINT_TIME_DAY@", (sec / 86400).to_string()),
            ("@PRINT_TIME_HOUR@", (sec / 3600 % 24).to_string()),
            ("@PRINT_TIME_MINUTE@", (sec / 60 % 60).to_string()),
            ("@PRINT_TIME_SEC@", (sec % 60).to_string()),
            ("@USED_FILAMENT_LENGTH@", format!("{length:.2}")),
            ("@NORMAL_PRINT_TIME@", short_time(t as f32)),
            ("@SILENT_PRINT_TIME@", short_time(p.machines[1].time as f32)),
            ("@TOTAL_WEIGHT@", format!("{g:.2}")),
            ("@TOTAL_COST@", format!("{:.2}", cost + p.config.time_cost * t / 3600.)),
            ("@TOTAL_WIPE_TOWER_COST@", format!("{:.2}", values.tower_cost)),
            ("@TOTAL_WIPE_TOWER_FILAMENT@", format!("{:.2}", values.tower_filament)),
        ];
        Self { filament, inline }
    }
    fn apply<'a>(&self, line: &'a str) -> Cow<'a, str> {
        if line.starts_with("; ")
            && let Some((k, v)) = self.filament.iter().find(|(k, _)| line.starts_with(k))
        {
            return Cow::Owned(format!("{k}{v}\n"));
        }
        let mut text = Cow::Borrowed(line);
        if line.contains('@') {
            for (k, v) in &self.inline {
                if text.contains(k) {
                    text = Cow::Owned(text.replace(k, v));
                }
            }
        }
        text
    }
}
impl GCodeProcessor {
    pub fn finalize_export(mut self, input: &str, values: &ExportValues) -> (ProcessorResult, String) {
        self.finish();
        let replacements = Replacements::new(&self, values);
        let mut out = Output { lines: Vec::with_capacity(self.status.line as usize), ids: vec![0], times: [0.; 2] };
        let machines = &self.machines;
        let mut progress = [Progress::new(&machines[0], 0), Progress::new(&machines[1], 1)];
        let mut id = 0u32;
        let mut index = 0;
        let mut layer = 0;
        let xl = self.config.printer_notes.contains("PRINTER_VENDOR_PRUSA3D")
            && self.config.printer_notes.contains("PRINTER_MODEL_XL");
        let trace = self.config.ooze_prevention
            && self.config.preheat_time > 0.
            && (xl || (!self.config.single_extruder_multi_material && self.config.filament_diameter.len() > 1));
        let mut rest = input;
        while !rest.is_empty() {
            let mut n = rest.find(['\r', '\n']).map_or(rest.len(), |i| i + 1);
            if rest[..n].ends_with('\r') && rest[n..].starts_with('\n') {
                n += 1;
            }
            let (line, next) = rest.split_at(n);
            rest = next;
            out.ids.push(0);
            let cmd = command(line);
            let movement = matches!(cmd, "G0" | "G1" | "G2" | "G3");
            let arc = matches!(cmd, "G2" | "G3");
            if movement || cmd == "G28" {
                let cache = &machines[0].cache;
                while index < cache.len() && cache[index].0 < id + 1 {
                    index += 1;
                }
                if index < cache.len() && cache[index].0 == id + 1 {
                    if arc {
                        while index < cache.len() && cache[index].1 > 0 {
                            index += 1;
                            id += 1;
                        }
                    }
                    if index < cache.len() && cache[index].0 == id + 1 {
                        out.times[0] = cache[index].2;
                        if let Some(v) = machines[1].cache.get(index) {
                            out.times[1] = v.2;
                        }
                    }
                }
            }
            if line.trim_end_matches(['\r', '\n']) == if self.bbl { "; CHANGE_LAYER" } else { ";LAYER_CHANGE" } {
                layer += 1;
            }
            let key = line.strip_suffix('\n').and_then(|s| s.get(1..)).unwrap_or_default();
            match key {
                "_GP_FIRST_LINE_M73_PLACEHOLDER" | "_GP_LAST_LINE_M73_PLACEHOLDER" => {
                    let first = key.starts_with("_GP_FIRST");
                    if !self.config.disable_m73 {
                        for (m, p) in machines.iter().zip(&mut progress).filter(|(m, _)| m.enabled) {
                            out.append(p.line(if first { (0, minutes(m.time as f32)) } else { (100, 0) }), true);
                            if first && let Some(stop) = m.stops.first() {
                                p.stop = minutes(stop.1);
                                out.append(format!("M73 {}{}\n", p.pause, p.stop), true);
                            }
                        }
                    }
                }
                "_GP_ESTIMATED_PRINTING_TIME_PLACEHOLDER" => {
                    for first in [false, true] {
                        for (i, m) in machines.iter().enumerate().filter(|(_, m)| m.enabled) {
                            let mode = if i == 0 { "normal" } else { "silent" };
                            let t = time_dhms(m.time as f32);
                            let text = if first {
                                format!(
                                    "; estimated first layer printing time ({mode} mode) = {}\n",
                                    time_dhms(m.first_layer_time)
                                )
                            } else if self.bbl {
                                format!(
                                    "; model printing time: {}; total estimated time: {t}\n",
                                    time_dhms((m.time - m.prepare_time as f64) as f32)
                                )
                            } else {
                                format!("; estimated printing time ({mode} mode) = {t}\n")
                            };
                            out.append(text, true);
                        }
                    }
                }
                "_GP_TOTAL_LAYER_NUMBER_PLACEHOLDER" => {
                    out.append(format!("; total layer number: {}\n", self.status.layer), true)
                }
                _ => {
                    if trace && cmd.starts_with('T') {
                        if !cmd.starts_with("T+")
                            && let Ok(id) = cmd[1..].parse::<i32>()
                            && id != -1
                            && (id < 0 || id as usize >= self.config.filament_diameter.len())
                        {
                            let text = format!(
                                "The G-code post-processor encountered an invalid tool change, maybe from custom G-code:\n> {line}Generated M104 lines may be incorrect."
                            );
                            // GCodeProcessor logs every occurrence. The print's
                            // notification callback coalesces identical warnings.
                            self.result.postprocess_warnings.push(text);
                        }
                        out.preheat(cmd, layer, &self.config, xl, !machines[1].cache.is_empty());
                    }
                    out.append(replacements.apply(line), true);
                    if movement && !self.config.disable_m73 {
                        for (m, p) in machines.iter().zip(&mut progress).filter(|(m, _)| m.enabled) {
                            p.update(m, id, &mut out);
                        }
                    }
                    if movement || cmd == "G28" {
                        id += 1;
                    }
                }
            }
        }
        let mut text = String::with_capacity(input.len());
        for (line, _) in out.lines {
            self.result.lines_ends.extend(line.match_indices('\n').map(|(i, _)| text.len() + i + 1));
            text.push_str(&line);
        }
        let mut cursor = 1;
        for v in &mut self.result.moves {
            cursor = cursor.max(v.gcode_id as usize).min(out.ids.len());
            if cursor == v.gcode_id as usize && cursor < out.ids.len() {
                v.gcode_id = out.ids[cursor];
            }
        }
        if self.config.enable_pre_heating {
            self.inject_heaters(input, &out.ids, &mut text);
        }
        (self.result, text)
    }
    pub fn finalize_file(self, path: &Path, values: &ExportValues) -> Result<ProcessorResult, GCodeError> {
        let input = fs::read_to_string(path).map_err(|e| GCodeError(e.to_string()))?;
        let (mut r, text) = self.finalize_export(&input, values);
        let mut name = path.as_os_str().to_owned();
        name.push(".postprocess");
        let tmp = Path::new(&name);
        let mut file = fs::File::create_new(tmp).map_err(|e| GCodeError(e.to_string()))?;
        if let Err(e) = std::io::Write::write_all(&mut file, text.as_bytes()).and_then(|_| fs::rename(tmp, path)) {
            let _ = fs::remove_file(tmp);
            return Err(GCodeError(e.to_string()));
        }
        r.filename = path.to_owned();
        Ok(r)
    }
}

#[test]
fn a_negative_tool_heats_nothing() {
    let config = PrintConfig { preheat_time: 20., preheat_steps: 1, ..Default::default() };
    let run = |cmd: &str| {
        let lines = vec![(Cow::Borrowed("G1 X1\n"), [5.; 2]), (Cow::Borrowed("G1 X2\n"), [50.; 2])];
        let mut out = Output { lines, ids: vec![], times: [60.; 2] };
        out.preheat(cmd, 2, &config, false, false);
        out.lines.len()
    };
    assert_eq!(["T0", "T9", "T-1", "T-2", "T+0"].map(run), [3, 3, 2, 2, 2]);
}
