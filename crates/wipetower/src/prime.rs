//! GCode/WipeTower2.cpp, front-of-bed priming.
use super::*;
use orca_config::{cxx::ostream_f64, enums::GCodeFlavor};
use std::fmt::Write;
type Pos = [f32; 2];
#[derive(Default, Debug)]
pub struct Extrusion {
    pub pos: Pos,
    pub width: f32,
    pub tool: usize,
}
#[derive(Debug, Default, Clone)]
pub struct NozzleChange {
    pub gcode: String,
    pub positions: Option<[Pos; 3]>,
    pub wipe_path: Vec<Pos>,
    pub extruder_change: bool,
}
#[derive(Debug, Default)]
pub struct ToolChangeResult {
    pub print_z: f32,
    pub layer_height: f32,
    pub gcode: String,
    pub extrusions: Vec<Extrusion>,
    pub start: Pos,
    pub end: Pos,
    pub elapsed: f32,
    pub priming: bool,
    pub tool_change: bool,
    pub change_start: Pos,
    pub wipe_path: Vec<Pos>,
    pub purge_volume: f32,
    pub initial_tool: usize,
    pub new_tool: usize,
    pub finish_first: bool,
    pub contact: bool,
    pub nozzle: NozzleChange,
    pub combined_away: bool,
    pub force_travel: bool,
    pub unretract_on_arrival: bool,
}
fn distance([x, y]: Pos, [a, b]: Pos) -> f32 {
    let dx = x - a;
    let dy = y - b;
    (dx * dx + dy * dy).sqrt()
}
impl ToolChangeResult {
    pub fn extrusion_length(&self) -> f32 {
        self.extrusions
            .windows(2)
            .filter(|w| w[1].width > 0.)
            .map(|w| distance(w[0].pos, w[1].pos))
            .fold(0., |a, b| a + b)
    }
}
#[derive(Default)]
pub struct Priming {
    pub depth: f32,
    pub brim: f32,
    pub rib_width: f32,
    pub rib_length: f32,
    pub changes: Vec<ToolChangeResult>,
    forward: bool,
    pub used: Vec<f32>,
}
fn fmt(x: f32) -> String {
    ostream_f64(x as f64)
}
#[derive(Clone, Copy, Default)]
struct Rotation {
    width: f32,
    depth: f32,
    angle: f32,
    shift: f32,
}
impl Rotation {
    fn apply(self, [mut x, mut y]: Pos) -> Pos {
        if self.width == 0. && self.depth == 0. {
            return [x, y];
        }
        x -= self.width / 2.;
        y += self.shift - self.depth / 2.;
        let a = (self.angle * (PI / 180.) as f32) as f64;
        let (s, c) = a.sin_cos();
        [(x as f64 * c - y as f64 * s) as f32 + self.width / 2., (x as f64 * s + y as f64 * c) as f32 + self.depth / 2.]
    }
}
#[derive(Default)]
struct Acceleration {
    normal: u32,
    travel: u32,
    last: u32,
    flavor: Option<GCodeFlavor>,
    decel: Option<f64>,
}
impl Acceleration {
    fn emit(&mut self, g: &mut String, travel: bool) {
        let a = if travel { self.travel } else { self.normal };
        if a == 0 || a == self.last {
            return;
        }
        self.last = a;
        match self.flavor {
            Some(GCodeFlavor::Repetier) => writeln!(g, "M201 X{a} Y{a}\nM202 X{a} Y{a}"),
            Some(GCodeFlavor::RepRapFirmware | GCodeFlavor::MarlinFirmware) => writeln!(g, "M204 P{a}"),
            Some(GCodeFlavor::Klipper) if self.decel.is_some() => {
                let f = self.decel.unwrap();
                writeln!(
                    g,
                    "SET_VELOCITY_LIMIT ACCEL={a} ACCEL_TO_DECEL={} MINIMUM_CRUISE_RATIO={}",
                    ostream_f64(a as f64 * f / 100.),
                    ostream_f64(1. - f / 100.)
                )
            }
            _ => writeln!(g, "M204 S{a}"),
        }
        .unwrap()
    }
}
struct Writer {
    acceleration: Acceleration,
    rot: Rotation,
    result: ToolChangeResult,
    pos: Pos,
    feed: f32,
    flow: f32,
    area: f32,
    speed_limit: f32,
    used: f32,
}
impl Writer {
    fn width(&mut self, w: f32) {
        writeln!(self.result.gcode, ";WIDTH:{}", fmt(w)).unwrap();
    }
    fn feedrate(&mut self, f: f32) {
        if f != self.feed {
            self.feed = f;
            writeln!(self.result.gcode, "G1 F{}", (f + 0.5).floor() as i32).unwrap();
        }
    }
    fn movement(&mut self, to: Pos, f: f32, extrude: bool) {
        let len = distance(to, self.pos);
        let e = if extrude { len * self.flow } else { 0. };
        self.explicit(to, e, f, true, true)
    }
    fn explicit(&mut self, to: Pos, e: f32, mut f: f32, preview: bool, limit: bool) {
        let len = distance(to, self.pos);
        if self.pos == to && e == 0. && (f == 0. || f == self.feed) {
            return;
        }
        if preview {
            self.used += e;
        }
        let origin = self.rot.apply(self.pos);
        let rotated = self.rot.apply(to);
        let r = &mut self.result;
        if preview && e > 0. && len > 0. {
            let width = e * self.area / (len * r.layer_height) + r.layer_height * EDGE;
            if r.extrusions.last().is_none_or(|x| x.pos != origin) {
                r.extrusions.push(Extrusion { pos: origin, width: 0., tool: r.new_tool })
            }
            r.extrusions.push(Extrusion { pos: rotated, width, tool: r.new_tool });
        }
        let s = &mut r.gcode;
        self.acceleration.emit(s, e == 0.);
        let begin = s.len();
        s.push_str("G1");
        for (i, axis) in ['X', 'Y'].into_iter().enumerate() {
            if (rotated[i] - origin[i]).abs() > EPSILON as f32 {
                write!(s, " {axis}{:.3}", rotated[i]).unwrap()
            }
        }
        if e != 0. {
            write!(s, " E{e:.4}").unwrap()
        }
        if f != 0. && f != self.feed {
            if limit {
                let speed = e / (len / f * 60.);
                f /= 1f32.max(speed / self.speed_limit);
            }
            write!(s, " F{}", (f + 0.5).floor() as i32).unwrap();
            self.feed = f;
        }
        if s.len() == begin + 2 {
            s.truncate(begin)
        } else {
            s.push('\n')
        }
        self.pos = to;
        r.elapsed += (if len == 0. { e.abs() } else { len }) / self.feed * 60.;
    }
}
pub(crate) fn flag(c: &DynamicConfig, k: &str) -> bool {
    matches!(option(c, k), Some(Value::Bool(true)))
}
pub fn use_gap_wall(c: &DynamicConfig) -> bool {
    flag(c, "prime_tower_skip_points")
        && choice(c, "wipe_tower_wall_type", WipeTowerWallType::Rectangle) != WipeTowerWallType::Cone
}
pub fn wait_for_temp(c: &DynamicConfig) -> bool {
    flag(c, "wait_for_temp_on_wipe_tower") && !flag(c, "single_extruder_multi_material")
}
fn bed_start(points: &[[f64; 2]], pw: f32, count: usize) -> (Pos, f32) {
    let limits = |i: usize| points.iter().map(|p| p[i]).fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
    let (x0, x1) = limits(0);
    let (y0, y1) = limits(1);
    let width = (x1 - x0) as f32;
    let section = (0.9 * width / count as f32).min(60.);
    let mut start = [0.02 * width, 0.01 + pw / 2.];
    if points.len() == 4 {
        start[0] += points[0][0] as f32;
        start[1] += points[0][1] as f32;
    } else if points.iter().all(|p| {
        ((p[0] - (x0 + x1) / 2.).powi(2) + (p[1] - (y0 + y1) / 2.).powi(2) - (width as f64 / 2.).powi(2)).abs()
            <= (width as f64 / 10.).powi(2)
    }) {
        let half = count as f32 * section / 2.;
        start = [-half, -((width / 2.).powi(2) - (1.05 * half).powi(2)).max(0.).sqrt()];
    }
    (start, section)
}

struct Wipe {
    pw: f32,
    height: f32,
    extra: f32,
    dy: f32,
    speed: f32,
    tower_width: f32,
    forward: bool,
}
impl Wipe {
    fn rows(
        &self,
        w: &mut Writer,
        left: f32,
        right: f32,
        top: f32,
        volume: f32,
        iron: Option<(&DynamicConfig, usize)>,
    ) -> bool {
        let Self { pw, height, extra, dy, speed: target, tower_width, mut forward } = *self;
        let line = pw * extra;
        {
            w.result.gcode.push_str("; CP TOOLCHANGE WIPE\n");
            w.width(line);
        }
        let mut remaining = (volume / (height * (pw - height * (1. - std::f32::consts::PI / 4.)))).max(0.) / extra;
        let mut speed = 0.33 * target;
        if (if forward { right - w.pos[0] } else { w.pos[0] - left }) < 2.5 * line {
            w.movement([if forward { right - line } else { left + line }, w.pos[1] + dy], 0., false);
            forward = !forward;
        }
        for i in 0.. {
            if i != 0 {
                speed = if speed < 0.34 * target {
                    0.375 * target
                } else if (speed as f64) < 0.377 * target as f64 {
                    0.458 * target
                } else if speed < 0.46 * target {
                    0.875 * target
                } else {
                    target.min(speed + 50.)
                };
            }
            let x = w.pos[0];
            if i == 0
                && forward
                && x - left < 2.5 * line
                && let Some((c, tool)) = iron
            {
                let float = |c: &DynamicConfig, key: &str, i| at(c.floats(key).unwrap_or_default(), i, 0.) as f32;
                let length = (right - w.pos[0]).clamp(0., 3.);
                let retract = float(c, "retraction_length", tool);
                let rate = float(c, "retraction_speed", tool) * 60.;
                let area = float(c, "filament_tower_ironing_area", tool);
                w.movement([w.pos[0] + length, w.pos[1]], speed, true);
                w.load(-retract, rate);
                w.movement([w.pos[0] - 1.5 * length, w.pos[1]], 600., false);
                w.movement([w.pos[0] + 0.5 * length, w.pos[1]], 240., false);
                let end = [w.pos[0] + length, w.pos[1]];
                w.spiral(area, pw);
                w.movement(end, speed, false);
                w.load(retract, rate);
            }
            let dest = if forward {
                right - if i % 4 == 0 { 0. } else { 1.5 * line }
            } else {
                left + if i % 4 == 1 { 0. } else { 1.5 * line }
            };
            w.movement([dest, w.pos[1]], speed, true);
            if w.pos[1] + EPSILON as f32 > top - 0.5 * line {
                break;
            }
            remaining -= (x - dest).abs();
            if remaining < 0.001 {
                w.movement([if forward { left + 1.5 * line } else { right - 1.5 * line }, w.pos[1]], 7200., false);
                break;
            }
            let dx = match i % 4 {
                0 => -1.,
                1 => 1.,
                _ => 0.,
            };
            w.movement([dest + dx * 1.5 * line, w.pos[1] + dy], 0., true);
            forward = !forward;
        }
        let [x, y] = w.pos;
        w.result.wipe_path = vec![w.pos, [x, y - dy], [if forward { 0. } else { tower_width }, y - dy]];
        for p in &mut w.result.wipe_path {
            *p = w.rot.apply(*p)
        }
        w.width(pw);
        forward
    }
}

/// Front-edge priming. Empty tools need no priming.
pub fn prime(c: &DynamicConfig, height: f32, tools: &[usize]) -> Result<Priming, &'static str> {
    prime_matrix(c, height, tools, tools.first().copied().unwrap_or(0), &wipe_volumes(c))
}
fn extruder(c: &DynamicConfig, tool: usize) -> usize {
    c.ints("filament_map").and_then(|v| v.get(tool)).copied().unwrap_or(1).max(1) as usize - 1
}
fn prime_matrix(
    c: &DynamicConfig,
    height: f32,
    tools: &[usize],
    first: usize,
    matrix: &[Vec<f32>],
) -> Result<Priming, &'static str> {
    let column = extruder(c, first);
    let n = matrix.len();
    let mut output =
        Priming { rib_width: number(c, "wipe_tower_rib_width") as f32, used: vec![0.; n], ..Default::default() };
    if tools.is_empty() {
        return Ok(output);
    }
    if tools.iter().any(|&x| x >= n) {
        return Err("tool outside purge matrix");
    }
    let floats = |k, i| match option(c, k) {
        Some(Value::Floats(v)) => at(&v, i, 0.),
        _ => 0.,
    };
    let flavor = choice(c, "gcode_flavor", GCodeFlavor::MarlinLegacy);
    let marlin = matches!(flavor, GCodeFlavor::MarlinLegacy | GCodeFlavor::MarlinFirmware);
    let klipper = flavor == GCodeFlavor::Klipper;
    let sync = if klipper { "M400\n" } else { "G4 S0\n" };
    let flush = if klipper { "" } else { sync };
    let single = flag(c, "single_extruder_multi_material");
    let travel = floats("travel_speed", column) as f32 * 60.;
    let sparse = flag(c, "wipe_tower_no_sparse_layers") && !smooth(c) && !flag(c, "enable_wrapping_detection");
    let speed = |k, default| {
        let v = floats(k, column) as f32;
        if v == 0. { default } else { v }
    };
    let first = speed("initial_layer_speed", 30.);
    let infill = speed("sparse_infill_speed", 80.);
    let purge = number(c, "wipe_tower_max_purge_speed") as f32;
    let pw = floats("nozzle_diameter", n - 1) as f32 * 1.25;
    let area = (FRAC_PI_4 * floats("filament_diameter", 0).powi(2)) as f32;
    let extra = (number(c, "wipe_tower_extra_flow") / 100.) as f32;
    let dy = (number(c, "wipe_tower_extra_spacing") / 100. * number(c, "wipe_tower_extra_flow") / 100.) as f32 * pw;
    if height <= 0. || dy <= 0. || extra <= 0. || area <= 0. {
        return Err("invalid priming dimensions");
    }
    let flow = height * (pw - height * (1. - std::f32::consts::PI / 4.)) / area * extra;
    let Some(Value::Points(points)) = option(c, "printable_area") else { return Err("missing bed") };
    if points.is_empty() {
        return Err("empty bed");
    }
    let ([mut left, y], section) = bed_start(&points, pw, tools.len());
    let mut right = left + section;
    let temp = |i| at(c.ints("nozzle_temperature_initial_layer").unwrap_or_default(), i, 0);
    let mut last_temp = -1;
    let mut start = [0., 0.];
    let mut old = tools[0];
    for (i, &tool) in tools.iter().enumerate() {
        let notes = c.string("printer_notes").unwrap_or_default().to_ascii_uppercase();
        let mk4 = notes.contains("PRINTER_MODEL_MK4") && notes.contains("MMU");
        let exchange = Exchange {
            ram_depth: 0.,
            lead: 0.,
            c,
            tool,
            single,
            enabled: flag(c, "enable_filament_ramming"),
            flavor,
            mk4,
            sync,
            pw,
            travel,
        };
        let max = floats("filament_max_volumetric_speed", tool) as f32;
        let mut w = Writer {
            acceleration: Acceleration::default(),
            rot: Rotation::default(),
            result: ToolChangeResult {
                print_z: height,
                layer_height: height,
                priming: true,
                finish_first: true,
                start,
                change_start: start,
                initial_tool: old,
                new_tool: tool,
                unretract_on_arrival: true,
                nozzle: NozzleChange { extruder_change: true, ..Default::default() },
                ..Default::default()
            },
            pos: start,
            feed: 0.,
            flow,
            area,
            speed_limit: if max == 0. { f32::MAX } else { max / area },
            used: 0.,
        };
        w.result.gcode = format!(";HEIGHT:{}\n;TYPE:Prime tower\n", fmt(height));
        w.width(pw);
        if i == 0 {
            w.result.gcode.push_str(";--------------------\n; CP PRIMING START\n;--------------------\n");
            if marlin {
                w.result.gcode.push_str("M220 B\n")
            }
            w.result.gcode.push_str("M220 S100\n");
            w.movement([left, y], 7200., false);
            exchange.current(&mut w, 750);
        }
        w.result.gcode.push_str("[restore_layer_z_before_toolchange]\n[change_filament_gcode]\n");
        if mk4 {
            writeln!(w.result.gcode, "{sync}M591 R").unwrap();
        }
        w.feedrate(travel);
        writeln!(w.result.gcode, "G1 X{} Y{}_GCODE_WIPE_TOWER_NEVER_SKIP_TAG", fmt(w.pos[0]), fmt(w.pos[1])).unwrap();
        if wait_for_temp(c) && temp(tool) > 0 {
            writeln!(w.result.gcode, "{sync}M109 S{} ;_WAIT_FOR_TEMP_ON_WIPE_TOWER", temp(tool)).unwrap();
        }
        w.result.gcode.push_str("[deretraction_from_wipe_tower_generator]\n");
        w.result.gcode.push_str(flush);
        exchange.load(&mut w, left, right);
        let speed = if sparse && i <= 1 { first * 60. } else { (infill * 60.).min(purge * 60.) };
        let wipe =
            Wipe { forward: true, pw, height, extra, dy, speed, tower_width: number(c, "prime_tower_width") as f32 };
        let volume = if i + 1 < tools.len() {
            20.
        } else if i == 0 {
            0.
        } else {
            matrix[old][tool]
        };
        output.forward = wipe.rows(&mut w, left, right, y + 100., volume, None);
        if let Some(&next) = tools.get(i + 1) {
            let bottom = y + (w.pos[1] - y + pw);
            exchange.unload(&mut w, [left, right, bottom], dy, extra, [temp(tool), temp(next)], &mut last_temp);
            left += section;
            right += section;
            w.movement([left, y], 7200., false);
        } else {
            exchange.current(&mut w, 550);
            if marlin {
                w.result.gcode.push_str("M220 R\n")
            }
            w.feedrate(travel);
            w.result.gcode.push_str(flush);
            w.result.gcode.push_str("G92 E0\n; CP PRIMING END\n;------------------\n\n\n");
        }
        output.used[tool] += w.used;
        w.result.end = w.pos;
        start = w.pos;
        old = tool;
        output.changes.push(w.result);
    }
    Ok(output)
}
impl Writer {
    fn spiral(&mut self, area: f32, pw: f32) {
        let mut max = self.pos.map(|x| x + pw);
        let mut min = self.pos.map(|x| x - pw);
        for _ in 0..(area.sqrt() / pw / 2.).ceil() as usize {
            self.movement([max[0], self.pos[1]], 600., false);
            self.movement(max, 600., false);
            self.movement([min[0], max[1]], 600., false);
            self.movement(min, 600., false);
            max = max.map(|x| x + pw);
            min = min.map(|x| x - pw);
        }
    }
    fn load(&mut self, e: f32, f: f32) {
        if e == 0. && (f == 0. || f == self.feed) {
            return;
        }
        let s = &mut self.result.gcode;
        s.push_str("G1");
        if e != 0. {
            write!(s, " E{e:.4}").unwrap()
        }
        if f != 0. && f != self.feed {
            write!(s, " F{}", (f + 0.5).floor() as i32).unwrap();
            self.feed = f
        }
        s.push('\n')
    }
    fn load_x(&mut self, target: f32, e: f32, speed: f32, max: f32) {
        let time = (e / speed).abs();
        let mut dx = (target - self.pos[0]).abs();
        let mut vx = dx / time;
        if vx > max {
            dx = max * time;
            vx = max
        }
        let x = self.pos[0] + if target > self.pos[0] { dx } else { -dx };
        self.explicit([x, self.pos[1]], e, vx * 60., false, false)
    }
    fn wait(&mut self, delay: f32, klipper: bool) {
        if delay != 0. {
            if klipper {
                writeln!(self.result.gcode, "G4 P{}", (delay * 1000.).round() as i32).unwrap()
            } else {
                writeln!(self.result.gcode, "G4 S{delay:.3}").unwrap()
            }
        }
    }
}
#[derive(Clone, Copy)]
struct Exchange<'a> {
    c: &'a DynamicConfig,
    tool: usize,
    single: bool,
    enabled: bool,
    mk4: bool,
    flavor: GCodeFlavor,
    sync: &'static str,
    ram_depth: f32,
    lead: f32,
    pw: f32,
    travel: f32,
}
impl Exchange<'_> {
    fn value(&self, key: &str) -> f32 {
        match option(self.c, key) {
            Some(Value::Floats(xs)) => at(&xs, self.tool, 0.) as f32,
            Some(Value::Float(x)) => x as f32,
            _ => 0.,
        }
    }
    fn current(&self, w: &mut Writer, amps: i32) {
        if self.single && flag(self.c, "high_current_on_filament_swap") && self.flavor != GCodeFlavor::Klipper {
            let cmd = if matches!(self.flavor, GCodeFlavor::RepRapFirmware | GCodeFlavor::RepRapSprinter) {
                "M906"
            } else {
                "M907"
            };
            writeln!(w.result.gcode, "{cmd} E{amps}").unwrap()
        }
    }
    fn disable_advance(&self, w: &mut Writer) {
        match self.flavor {
            GCodeFlavor::RepRapFirmware | GCodeFlavor::RepRapSprinter => {
                writeln!(w.result.gcode, "M572 D{} S0", self.tool).unwrap()
            }
            GCodeFlavor::Klipper => w.result.gcode.push_str("SET_PRESSURE_ADVANCE ADVANCE=0\n"),
            _ => w.result.gcode.push_str("M900 K0\n"),
        }
    }
    fn load(&self, w: &mut Writer, left: f32, right: f32) {
        let park = self.value("parking_pos_retraction");
        let extra = self.value("extra_loading_move");
        if !(self.single && self.enabled && (park != 0. || extra != 0.)) {
            return;
        }
        let xl = left + self.pw * 0.75;
        let xr = right - self.pw * 0.75;
        let old = w.pos[0];
        let turn = if old - xl < xr - old { xr } else { xl };
        let e = park + extra;
        w.result.gcode.push_str("; CP TOOLCHANGE LOAD\n");
        w.load(0.2 * e, 60. * self.value("filament_loading_speed_start"));
        let speed = self.value("filament_loading_speed");
        w.load_x(turn, 0.7 * e, speed, 50.);
        w.load_x(old, 0.1 * e, 0.1 * speed, 50.);
        w.movement([old, w.pos[1]], 0., false);
        self.current(w, 550)
    }
    fn ramming(&self) -> (f32, f32, Vec<f32>, f32, bool) {
        let pw = self.pw;
        if self.single {
            let Some(Value::Strings(rows)) = option(self.c, "filament_ramming_parameters") else {
                return (pw, 1., vec![], 0., false);
            };
            let mut parts = floats(rows.get(self.tool).or_else(|| rows.first()).map_or("", String::as_str));
            (
                pw * (parts.next().unwrap_or(1.) / 100.),
                parts.next().unwrap_or(1.) / 100.,
                parts.collect::<Vec<_>>(),
                0.25,
                self.enabled,
            )
        } else {
            let flow = self.value("filament_multitool_ramming_flow");
            let volume = self.value("filament_multitool_ramming_volume");
            let active =
                matches!(option(self.c,"filament_multitool_ramming"),Some(Value::Bools(v)) if at(&v,self.tool,0)!=0);
            (pw * 2., 1., vec![flow], if flow > 0. { volume / flow } else { 0. }, active && volume > 0. && flow > 0.)
        }
    }
    fn unload(&self, w: &mut Writer, bounds: [f32; 3], dy: f32, extra: f32, temps: [i32; 2], last: &mut i32) -> bool {
        let [left, right, bottom] = bounds;
        let pw = self.pw;
        let xl = left + pw;
        let xr = right - pw;
        let sync = self.sync;
        let klipper = self.flavor == GCodeFlavor::Klipper;
        let spacing = (number(self.c, "wipe_tower_extra_spacing") / 100.) as f32;
        let (width, step, speeds, dt, ram) = self.ramming();
        let pitch = width * step * spacing;
        let start = [xl, bottom + pitch / 2.];
        w.result.gcode.push_str("; CP TOOLCHANGE UNLOAD\n");
        w.width(width);
        if ram {
            if !self.single && use_gap_wall(self.c) {
                w.movement([xl, w.pos[1]], 0., false)
            }
            w.movement(start, 0., false);
            if !self.mk4 {
                self.disable_advance(w)
            } else {
                writeln!(w.result.gcode, "{sync}M104 S{}", temps[0] - 20).unwrap();
            }
        } else {
            w.pos = start
        }
        if self.lead != 0. {
            w.movement([xl + self.lead - pw, w.pos[1]], 0., true)
        }
        if self.mk4 {
            writeln!(w.result.gcode, "{sync}M591 S0").unwrap();
            w.wait(1.5, klipper);
        }
        let mut forward = true;
        if ram {
            let mut remaining = xr - xl;
            if self.lead != 0. {
                remaining -= self.lead - pw;
            }
            let h = w.result.layer_height;
            for &speed in &speeds {
                let length = (speed * dt / (h * (width - h * (1. - std::f32::consts::PI / 4.)))).max(0.);
                let e = speed * dt / w.area;
                let mut done = 0.;
                while length > 0. && remaining > 0. {
                    let dist = (length - done).min(remaining);
                    let time = dist / length * dt;
                    let x = w.pos[0] + if forward { dist } else { -dist };
                    w.explicit(w.pos, 0., dist / (time / 60.), true, false);
                    w.explicit([x, w.pos[1]], e * (dist / length), 0., true, false);
                    remaining -= dist;
                    if remaining < 0.001 {
                        w.movement([w.pos[0], w.pos[1] + pitch], 7200., false);
                        forward = !forward;
                        remaining = xr - xl;
                    }
                    done += dist;
                    if done > length - 0.001 {
                        break;
                    }
                }
            }
        }
        if self.ram_depth > 0. {
            let h = w.result.layer_height;
            let last_y = start[1] + ((self.ram_depth / pitch).round().max(1.) - 1.) * pitch;
            let section = h * (width - h * (1. - std::f32::consts::PI / 4.));
            let e_per_mm = 1. / ((1. / section) * w.area);
            let feed = speeds.last().map_or(3000., |v| 60. * (*v / section));
            loop {
                let x = if forward { xr } else { xl };
                let dist = (x - w.pos[0]).abs();
                if dist > 0.001 {
                    w.explicit(w.pos, 0., feed, true, false);
                    w.explicit([x, w.pos[1]], e_per_mm * dist, 0., true, false);
                }
                if w.pos[1] + 0.5 * pitch > last_y {
                    break;
                }
                w.movement([w.pos[0], w.pos[1] + pitch], 7200., false);
                forward = !forward;
            }
        }
        let end = w.pos;
        w.width(pw);
        if self.enabled {
            w.result.gcode.push_str("; Ramming start\n")
        }
        let tube = self.value("cooling_tube_length");
        let retract = self.value("cooling_tube_retraction");
        let unloading = self.value("filament_unloading_speed");
        if self.enabled && self.single && (retract != 0. || tube != 0.) {
            w.result.gcode.push_str("; Retract(unload)\n");
            let e = retract + tube / 2. - 15.;
            w.load(-15., self.value("filament_unloading_speed_start") * 60.);
            for (part, speed) in [(0.7, 1.), (0.2, 0.5), (0.1, 0.3)] {
                w.load(-part * e, speed * unloading * 60.)
            }
        }
        let moves = match option(self.c, "filament_cooling_moves") {
            Some(Value::Ints(v)) => at(&v, self.tool, 0),
            _ => 0,
        };
        let cooling = self.single && self.enabled && moves > 0 && tube != 0.;
        let change = self.single && temps[1] != 0 && (temps[1] != *last || self.mk4);
        if change {
            *last = temps[1];
            if !self.mk4 || !cooling {
                writeln!(w.result.gcode, "{sync}M104 S{}", temps[1]).unwrap();
            }
        }
        if cooling {
            w.result.gcode.push_str("; Cooling\n");
            let initial = self.value("filament_cooling_initial_speed");
            let inc = (self.value("filament_cooling_final_speed") - initial) / (2. * moves as f32 - 1.);
            if self.mk4 {
                self.disable_advance(w)
            }
            w.movement([w.pos[0], w.pos[1] + pitch], 0., false);
            let old = w.pos[0];
            let turn = if xr - old > old - xl { xr } else { xl };
            let stamp = self.value("filament_stamping_distance");
            let amount = stamp + tube / 2.;
            let speed = self.value("filament_stamping_loading_speed");
            for i in 0..moves {
                if i > 0 && stamp != 0. {
                    let x = (old + if turn > old { 20. } else { -20. }).clamp(xl, xr);
                    let center = w.pos[0];
                    if amount > 5. {
                        w.load_x(x, amount - 5., speed, 200.);
                        w.load_x(center, 5., speed, self.travel / 60.);
                        w.movement([center, w.pos[1]], 0., false);
                    } else {
                        let max = (x - center).abs();
                        let travel = self.travel / 60. * (amount / speed).abs();
                        let n = (travel / (2. * max) + 1.) as usize;
                        let ratio = (2 * n) as f32 * max / travel;
                        let target = center + if x > center { max / ratio } else { -max / ratio };
                        for _ in 0..n {
                            for p in [target, center] {
                                w.explicit([p, w.pos[1]], amount / (2. * n as f32), self.travel, false, false);
                            }
                        }
                    }
                    w.load(-amount, unloading * 60.);
                }
                if i == moves - 1 && change && self.mk4 {
                    writeln!(w.result.gcode, "{sync}M104 S{}", temps[1]).unwrap();
                }
                let speed = initial + inc * 2. * i as f32;
                w.load_x(turn, tube, speed, 50.);
                w.load_x(old, -tube, speed + inc, 50.);
            }
        }
        if self.enabled && self.single {
            w.result.gcode.push_str("; Cooling park\n");
            w.wait(self.value("filament_toolchange_delay"), klipper);
            let e = -tube / 2. + self.value("parking_pos_retraction") - retract;
            if e != 0. {
                w.load(-e, 2000.)
            }
        }
        if self.enabled {
            w.result.gcode.push_str("; Ramming end\n")
        }
        if self.ram_depth > 0. {
            w.movement([xl, bottom + (self.ram_depth + dy - (pw + pw * extra) / 2.) + pw], 2400., false);
            forward = true;
        } else if ram {
            w.movement([end[0], end[1] + (pitch / spacing - pw) / 2. + pw], 2400., false)
        } else {
            w.pos = [end[0], bottom + (dy - (pw + pw * extra) / 2.) + pw]
        }
        w.result.gcode.push_str(sync);
        forward
    }
}

#[path = "tower.rs"]
mod tower;
pub use tower::*;

/// The numbers at the start of `text`, as a C++ stream reads them: a number ends at the first character that
/// cannot belong to it, with or without a blank between them.
fn floats(mut text: &str) -> impl Iterator<Item = f32> + '_ {
    std::iter::from_fn(move || {
        text = text.trim_ascii_start();
        let (mut dot, mut exponent, mut digits) = (false, false, false);
        let mut last = ' ';
        let end = text.find(|c: char| {
            let goes_on = match c {
                '0'..='9' => {
                    digits = true;
                    true
                }
                '+' | '-' => matches!(last, ' ' | 'e' | 'E'),
                '.' => !std::mem::replace(&mut dot, true) && !exponent,
                'e' | 'E' => digits && !std::mem::replace(&mut exponent, true),
                _ => false,
            };
            last = c;
            !goes_on
        });
        let (number, rest) = text.split_at(end.unwrap_or(text.len()));
        text = rest;
        number.parse().ok()
    })
    .fuse()
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_end_where_a_stream_stops() {
        let read = |text| super::floats(text).collect::<Vec<_>>();
        assert_eq!(read("120 100 6.6 10.0| 0.05 6.6"), [120., 100., 6.6, 10.]);
        assert_eq!(read(" -1e1 2.5.5x 3"), [-10., 2.5, 0.5]);
        assert!(read("|1").is_empty());
    }
}
