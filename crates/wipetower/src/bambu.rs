//! WipeTower.cpp, Bambu block planning and generation.
use super::*;
#[path = "categories.rs"]
mod categories;
use categories::{Layout, category};
use orca_config::enums::ArcFittingMode;
#[path = "arc.rs"]
mod arc;

/// Height followed by (new tool, wipe volume, purge volume).
pub type BambuLayer = (f32, Vec<(usize, f32, f32)>);
#[derive(Default)]
pub struct BambuTower {
    pub result: Tower,
    pub width: f32,
    pub walls: Vec<(f32, Vec<Vec<Point>>)>,
}
struct Block<'a> {
    c: &'a DynamicConfig,
    whole: bool,
    moves: bool,
    solid: bool,
    grid: bool,
    multi: bool,
    boxes: Vec<(f32, f32)>,
    bridge_end: f32,
    contact: bool,
    bed: Option<[f64; 2]>,
    x: f32,
    travel: f32,
    scale: Scale,
    width: f32,
    pw: f32,
    area: f32,
    max: f32,
    speed: f32,
    plan: Spacing<'a>,
    spacing: f32,
    forward: bool,
    tool: usize,
    index: usize,
    first: usize,
    z: f32,
    h: f32,
    depth: f32,
    shift: f32,
    previous_fill: f32,
    height: f32,
    rib: bool,
    separate_wall: bool,
    first_depth: f32,
    last_nozzle: NozzleChange,
    skip: Vec<Pos>,
    brim: f32,
    /// Per extruder: its printable height, and the last layer with a change from or to it.
    limits: Vec<(f64, Option<usize>)>,
    out: BambuTower,
}
fn merge_result(mut a: ToolChangeResult, b: ToolChangeResult, speed: f32) -> ToolChangeResult {
    if distance(a.end, b.start) > EPSILON as f32 && (!b.tool_change || b.start != b.change_start) {
        writeln!(a.gcode, "G1 X{:.3} Y{:.3} F{speed:.6}", b.start[0], b.start[1]).unwrap()
    }
    a.gcode.push_str(&b.gcode);
    a.extrusions.extend(b.extrusions);
    a.end = b.end;
    a.wipe_path = b.wipe_path;
    a.new_tool = b.new_tool;
    a.contact |= b.contact;
    if a.nozzle.gcode.is_empty() && !b.nozzle.gcode.is_empty() {
        a.nozzle = b.nozzle
    }
    if !a.tool_change && b.tool_change {
        a.tool_change = true;
        a.change_start = b.change_start
    }
    a.purge_volume += b.purge_volume;
    a
}
/// `calc_block_infill_gap` and `set_toolchange`: how far lines are apart and how much depth a change needs.
pub(crate) struct Spacing<'a> {
    c: &'a DynamicConfig,
    /// The settings on each layer, if filaments move to other nozzles.
    layers: &'a [&'a DynamicConfig],
    pw: f32,
    /// The width of the lines that empty a nozzle before another one is used.
    nc: f32,
    area: f32,
    /// For each filament, from one line to the next while it purges and while it empties its nozzle.
    wipe: Vec<f32>,
    ram: Vec<f32>,
}
/// A change on a layer.
struct Room {
    ram: f32,
    ram_lines: usize,
    wipe: f32,
}
impl<'a> Spacing<'a> {
    /// The settings on a layer.
    fn on(&self, layer: usize) -> &'a DynamicConfig {
        self.layers.get(layer).copied().unwrap_or(self.c)
    }
    fn ram_length(&self, layer: usize, h: f32, old: usize, new: usize) -> f64 {
        let c = self.on(layer);
        let same = head(c, old) == head(c, new);
        let key = if same { "filament_change_length_nc" } else { "filament_change_length" };
        float(self.c, key, old) as f64 / (cross_section(h, self.nc) / self.area) as f64
    }
    /// The depth and the length of the lines that empty the nozzle.
    fn ram(&self, layer: usize, width: f32, h: f32, old: usize, new: usize) -> (f32, f32) {
        let c = self.on(layer);
        if nozzle(c, old) == nozzle(c, new) {
            return (0., 0.);
        }
        let length = self.ram_length(layer, h, old, new);
        let count = (length / (width - (self.nc + self.pw)) as f64).ceil() as f32;
        (count * self.ram[old], length as f32)
    }
    fn wipe(&self, width: f32, h: f32, new: usize, v: f32) -> f32 {
        (v / cross_section(h, self.pw) / (width - 2. * self.pw)).ceil() * self.wipe[new]
    }
    /// The depth of the two parts, before all is stretched.
    fn parts(&self, layer: usize, width: f32, h: f32, old: usize, new: usize, v: f32) -> (f32, f32) {
        let ram = self.ram(layer, width, h, old, new).0;
        (ram, (self.wipe(width, h, new, v) + ram) - ram)
    }
}
impl Block<'_> {
    fn room(&self, h: f32, old: usize, new: usize, v: f32) -> Room {
        let (width, spacing, nc, pw) = (self.width, self.spacing, self.plan.nc, self.pw);
        let (ram, len) = self.plan.ram(self.index, width, h, old, new);
        let wipe = self.plan.wipe(width, h, new, v);
        // The first layer expands to whole lines, then the writer rounds again.
        let (wipe, len) = if self.index == 0 {
            let len = ((ram * spacing + 0.001) / nc).trunc() * (width - (nc + pw));
            (((wipe + ram - ram) * spacing + ram * spacing) - ram * spacing, len)
        } else {
            ((wipe + ram) * spacing - ram * spacing, len)
        };
        let offset = pw + (nc - pw) / 2.;
        Room { ram: ram * spacing, ram_lines: (len / (width - 2. * offset)).ceil() as usize, wipe }
    }
    /// Empties the nozzle before a change to another one. Returns the depth that this took.
    fn change_nozzle(&mut self, new: usize, bottom: f32, room: &Room, solid: bool) -> f32 {
        // Above the height that an extruder reaches it no longer does so.
        if nozzle(self.c, self.tool) != nozzle(self.c, new) && self.finishes(self.tool) {
            self.last_nozzle = self.ram(new, bottom, room.ram, room.ram_lines, solid);
            return room.ram;
        }
        self.last_nozzle.gcode.clear();
        self.last_nozzle.positions = None;
        0.
    }
    /// `is_valid_last_layer`: whether `tool` may print the wall and the fill of this layer. On the last layer that
    /// an extruder has part in, it may not above its printable height, which many printers leave at 0.
    pub(crate) fn finishes(&self, tool: usize) -> bool {
        let limit = usize::try_from(head(self.c, tool)).ok().and_then(|h| self.limits.get(h));
        limit.is_none_or(|(height, last)| *last != Some(self.index) || f64::from(self.z) <= *height)
    }
    fn bridge(&self, y: f32) -> bool {
        self.h < 0.2 && self.index > 1 && y > self.previous_fill && y < self.bridge_end
    }
    fn set_flow(&self, w: &mut Writer, h: f32) {
        w.flow = cross_section(h, self.pw) / self.area;
        writeln!(w.result.gcode, "; LAYER_HEIGHT: {h:.6}").unwrap()
    }
    fn writer(&self, pos: Pos, change: bool) -> Writer {
        let h = self.h;
        let pw = self.pw;
        let rot = Rotation { width: self.width, depth: self.out.result.depth, shift: self.shift, angle: 0. };
        let start = rot.apply(pos);
        let limit = float(self.c, "filament_max_volumetric_speed", self.tool);
        Writer {
            acceleration: if self.whole {
                acceleration(self.c, self.tool, self.index == 0)
            } else {
                Acceleration::default()
            },
            rot,
            pos,
            feed: 0.,
            flow: cross_section(h, pw) / self.area,
            area: self.area,
            speed_limit: if limit == 0. { f32::MAX } else { limit / self.area },
            used: 0.,
            result: ToolChangeResult {
                print_z: self.z,
                layer_height: h,
                start,
                change_start: if change { start } else { [0.; 2] },
                gcode: format!("; LAYER_HEIGHT: {h:.6}\n; FEATURE: Prime tower\n; LINE_WIDTH: {pw:.6}\n"),
                initial_tool: self.tool,
                new_tool: self.tool,
                finish_first: !change,
                tool_change: change,
                unretract_on_arrival: true,
                nozzle: self.last_nozzle.clone(),
                ..Default::default()
            },
        }
    }
    /// The temperature to cool down to before a change, or 0 without one.
    fn cooled(&self, key: &str, tool: usize) -> i32 {
        let target = at(self.c.ints(key).unwrap_or_default(), tool, 0);
        if target == i32::MAX { 0 } else { target }
    }
    fn temperature(&self, w: &mut Writer, tool: usize, temp: i32) {
        w.result.gcode.push_str("M400\nM104");
        if let Some(id) = self.c.ints("physical_extruder_map").unwrap_or(&[0]).get(head(self.c, tool) as usize) {
            write!(w.result.gcode, " T{id}").unwrap()
        }
        writeln!(w.result.gcode, " S{temp} N0").unwrap()
    }
    /// Printers that change hotends learn which one comes next, if filaments move between them.
    fn hotend(&self, new: usize) -> String {
        let id = nozzle(self.c, new);
        if self.moves && id >= 0 { format!(" H{id}") } else { String::new() }
    }
    fn ram(&mut self, new: usize, bottom: f32, depth: f32, lines: usize, solid: bool) -> NozzleChange {
        let old = self.tool;
        let a = nozzle(self.c, old);
        let b = nozzle(self.c, new);
        let nc = self.plan.nc;
        let h = self.h;
        let offset = self.pw + (nc - self.pw) / 2.;
        let right_x = offset + (self.width - 2. * offset);
        let start = [offset, bottom + (nc - self.pw) / 2.];
        let mut w = self.writer(start, false);
        w.result.gcode = format!(
            "; LAYER_HEIGHT: {h:.6}\n; FEATURE: Prime tower\n; LINE_WIDTH: {nc:.6}\n; NOZZLE_CHANGE_START OF{old} NF{new} ON{a} NN{b}\n"
        );
        let extruder_change = head(self.c, old) != head(self.c, new);
        if !extruder_change {
            writeln!(w.result.gcode, "M632 S{new}{} M N", self.hotend(new)).unwrap();
            let target = self.cooled("filament_pre_cooling_temperature_nc", old);
            if flag(self.c, "enable_pre_heating") && target != 0 {
                self.temperature(&mut w, old, target);
                w.result.gcode.push_str("M106 S255\n");
            }
            w.result.gcode.push_str("M633\n")
        }
        let rate = float(
            self.c,
            if extruder_change { "filament_ramming_volumetric_speed" } else { "filament_ramming_volumetric_speed_nc" },
            old,
        );
        if rate > 0. {
            w.speed_limit = rate / self.area
        }
        let flow = cross_section(h, nc) / self.area;
        let mut speed = 60. * w.speed_limit / flow;
        let mut lines = lines;
        if solid && lines > 0 {
            speed = speed.min(2400.);
            lines = (EPSILON as f32 + (depth + (nc - self.pw) / 2.) / nc).floor() as usize;
        }
        if extruder_change && flag(self.c, "enable_pre_heating") {
            let target = self.cooled("filament_pre_cooling_temperature", old);
            let rate = float(self.c, "hotend_cooling_rate", extruder(self.c, old));
            if target > 0 && rate > 0. {
                let time = |key| (at(self.c.ints(key).unwrap_or_default(), old, 0) - target).max(0) as f32 / rate;
                let first = time("nozzle_temperature_initial_layer");
                let t =
                    if self.index == self.first && first > EPSILON as f32 { first } else { time("nozzle_temperature") };
                if t > EPSILON as f32 {
                    speed = speed.min(lines as f32 * (right_x - offset) / t * 60.);
                }
            }
        }
        let dy = if solid || self.index == self.first { nc } else { self.spacing * self.plan.ram[old] };
        let mut path = vec![];
        for i in 0..lines {
            let bridge = self.bridge(w.pos[1]);
            let f = if bridge {
                w.flow = cross_section(0.2, nc) / self.area;
                w.result.gcode.push_str("; LAYER_HEIGHT: 0.200000\n");
                speed.min(60. * w.speed_limit / w.flow)
            } else {
                w.flow = flow;
                speed
            };
            let right = i % 2 == 0;
            w.movement([if right { right_x } else { offset }, w.pos[1]], f, true);
            if bridge {
                writeln!(w.result.gcode, "; LAYER_HEIGHT: {h:.6}").unwrap()
            }
            if i + 1 == lines || w.pos[1] + dy - (start[1] + depth) + offset > EPSILON as f32 {
                let end = w.rot.apply(w.pos);
                path = vec![end, [if right { 0. } else { self.width }, end[1]]];
                break;
            }
            w.flow = flow;
            w.movement([w.pos[0], w.pos[1] + dy], speed, true);
        }
        if lines > 0 {
            if !extruder_change {
                writeln!(w.result.gcode, "M632 S{new}{} M N", self.hotend(new)).unwrap();
            }
            let time = reverse_time(self.c, old, new);
            if time > EPSILON as f32 {
                path.clear();
                let mut forward = w.pos[0] < self.width / 2.;
                let mut speed = speed * 2.;
                let mut remaining = time * speed / 60.;
                let span = right_x - offset - 2. * self.pw;
                let real = lines as f32 * span;
                if real < remaining {
                    speed *= real / remaining;
                }
                w.movement([w.pos[0], w.pos[1] + dy / 2.], 0., false);
                for i in 0..lines {
                    remaining -= span;
                    let trim = (-remaining).max(0.);
                    let x = if forward { right_x - self.pw - trim } else { offset + self.pw + trim };
                    w.movement([x, w.pos[1]], speed, false);
                    if remaining < EPSILON as f32 || i + 1 == lines {
                        break;
                    }
                    w.movement([x, w.pos[1] - dy], 0., false);
                    forward = !forward;
                }
            }
            if !extruder_change {
                w.result.gcode.push_str("M633\n");
            }
        }
        writeln!(w.result.gcode, "; NOZZLE_CHANGE_END OF{old} NF{new} ON{a} NN{b}").unwrap();
        NozzleChange {
            gcode: w.result.gcode,
            positions: Some([w.rot.apply(start), w.rot.apply(w.pos), start]),
            wipe_path: path,
            extruder_change,
        }
    }
    fn pre_extrusion(&self, x: f32) -> f32 {
        let dist = float(self.c, "filament_tower_interface_pre_extrusion_dist", self.tool);
        let x = if x < self.width / 2. { x - dist } else { x + dist };
        let offset = (-self.x - self.out.result.rib_offset[0]) as f64;
        self.bed.map_or(x, |[lo, hi]| (x as f64).clamp(lo + offset, hi + offset) as f32)
    }
    fn change(&mut self, new: usize, volume: f32, purge: f32, bottom: f32, depth: f32) -> ToolChangeResult {
        let old = self.tool;
        self.tool = new;
        let p = self.pw;
        let first = self.index == self.first;
        let span = self.width - 2. * p;
        let right = p + span;
        let length = if self.index == 0 { depth / p * span } else { volume / cross_section(self.h, p) };
        let from_top = self.index % 2 == 1;
        self.forward = (self.index + 3) % 4 >= 2;
        let y = bottom + if from_top { (length / span).trunc() * (self.spacing * self.plan.wipe[new]) } else { 0. };
        let mut x = if self.forward { p } else { right };
        if self.contact && flag(self.c, "enable_tower_interface_features")
            || flag(self.c, "has_filament_switcher")
                && self.c.strings("filament_type").and_then(|v| v.get(new).or(v.first())).is_some_and(|m| m == "PETG")
        {
            x = self.pre_extrusion(x);
        }
        let mut w = self.writer([x, y], true);
        w.result.contact = self.contact;
        w.result.initial_tool = old;
        w.result.purge_volume = purge;
        self.out.result.count += 1;
        let mat = self
            .c
            .strings("filament_type")
            .and_then(|v| v.get(new).or_else(|| v.first()))
            .map_or("PLA", String::as_str);
        writeln!(w.result.gcode,";--------------------\n; CP TOOLCHANGE START\n; toolchange #{}\n; material : {mat} -> {mat}\n;--------------------",self.out.result.count).unwrap();
        let klipper = choice(self.c, "gcode_flavor", GCodeFlavor::MarlinLegacy) == GCodeFlavor::Klipper;
        let marlin = matches!(
            choice(self.c, "gcode_flavor", GCodeFlavor::MarlinLegacy),
            GCodeFlavor::MarlinLegacy | GCodeFlavor::MarlinFirmware
        );
        if marlin {
            w.result.gcode.push_str("M220 B\n")
        }
        w.result.gcode.push_str("M220 S100\n; WIPE_TOWER_START\n[filament_end_gcode]\n[restore_layer_z_before_toolchange]\n[change_filament_gcode]\n[filament_start_gcode]\n");
        if !klipper {
            w.result.gcode.push_str("G4 S0\n")
        }
        writeln!(w.result.gcode, "; CP_TOOLCHANGE_WIPE CT{} FL{}", u8::from(self.contact), u8::from(first)).unwrap();
        if !self.last_nozzle.gcode.is_empty() {
            writeln!(w.result.gcode, "; LINE_WIDTH: {p:.6}").unwrap()
        }
        if first {
            let ratio = if self.whole && flag(self.c, "set_other_flow_ratios") {
                number(self.c, "first_layer_flow_ratio") as f32
            } else {
                1.
            };
            w.flow *= ratio;
            writeln!(w.result.gcode, "; LINE_WIDTH: {:.6}", p * ratio).unwrap()
        }
        let speed = if self.contact {
            1200.
        } else if first {
            self.speed
        } else {
            self.max
        };
        let dy = if first || self.contact { p } else { self.spacing * self.plan.wipe[new] };
        let mut left = if self.contact { f32::MAX } else { length };
        let speeds = [0.33 * speed, 0.375 * speed, 0.458 * speed, 0.875 * speed, speed.min(0.875 * speed + 50.)];
        for j in 0.. {
            let bridge = self.bridge(w.pos[1]);
            if bridge {
                self.set_flow(&mut w, 0.2)
            }
            if j == 0 && !self.contact && flag(self.c, "prime_tower_skip_points") {
                let length = span.min(3.) * if self.forward { 1. } else { -1. };
                let retract = float(self.c, "retraction_length", new);
                let rate = float(self.c, "retraction_speed", new) * 60.;
                w.movement([w.pos[0] + length, w.pos[1]], speeds[0], true);
                w.load(-retract, rate);
                w.movement([w.pos[0] - 1.5 * length, w.pos[1]], 600., false);
                if flag(self.c, "prime_tower_flat_ironing") {
                    w.movement([w.pos[0] + 0.5 * length, w.pos[1]], 240., false);
                    let end = [w.pos[0] + length, w.pos[1]];
                    w.spiral(float(self.c, "filament_tower_ironing_area", new), p);
                    w.movement(end, speeds[0], false)
                } else {
                    w.movement([w.pos[0] + 1.5 * length, w.pos[1]], 240., false)
                }
                w.load(retract, rate);
            }
            if j == 0 && !first && !self.contact && float(self.c, "filament_cooling_before_tower", new) > EPSILON as f32
            {
                let temp = at(self.c.ints("nozzle_temperature").unwrap_or_default(), new, 200);
                self.temperature(&mut w, new, temp)
            }

            w.movement([if self.forward { right } else { p }, w.pos[1]], speeds[j.min(4)], true);
            if bridge {
                self.set_flow(&mut w, self.h)
            }
            if (!from_top && w.pos[1] + dy - EPSILON as f32 > bottom + depth - p)
                || (from_top && w.pos[1] - dy + (EPSILON as f32) < bottom)
            {
                break;
            }
            left -= right - p;
            if left < 0.001 {
                break;
            }
            w.movement([w.pos[0], if from_top { w.pos[1] - dy } else { w.pos[1] + dy }], 0., true);
            self.forward = !self.forward;
        }
        w.result.end = w.rot.apply(w.pos);
        w.result.wipe_path = vec![w.result.end, w.rot.apply([if self.forward { 0. } else { self.width }, w.pos[1]])];
        if first {
            writeln!(w.result.gcode, "; LINE_WIDTH: {p:.6}").unwrap()
        }
        w.result.gcode.push_str("; WIPE_TOWER_END\n");
        if marlin {
            w.result.gcode.push_str("M220 R\n")
        }
        w.feedrate(self.travel);
        if !klipper {
            w.result.gcode.push_str("G4 S0\n")
        }
        w.result.gcode.push_str("G92 E0\n; CP TOOLCHANGE END\n;------------------\n\n\n");
        w.result
    }
    fn finish(&mut self, bottom: f32, wall: bool, fill: bool, standalone: bool) -> ToolChangeResult {
        let p = self.pw;
        let right = p + (self.width - 2. * p);
        let top = if standalone {
            bottom + (self.depth - bottom)
        } else if wall {
            bottom + (if self.multi { self.out.result.depth } else { self.depth } - 2. * p)
        } else {
            bottom + (p + self.depth - bottom - p)
        };
        let (bottom, top) = self.boxes.first().copied().unwrap_or((bottom, top));
        let start = [if self.forward { right } else { p }, top];
        if wall && !standalone {
            self.last_nozzle.gcode.clear();
            self.last_nozzle.positions = None;
        }
        let mut w = self.writer(start, false);
        let first = self.index == self.first;
        let speed = if first { self.speed } else { self.max.min(60. * w.speed_limit / w.flow) };
        w.result.gcode.push_str("; WIPE_TOWER_START\n");
        // `finish_rect_wipe_path`: where the nozzle and its next wipe are after each rectangle or grid.
        let mut wipes = vec![];
        if fill {
            for (idx, (bottom, top)) in
                std::iter::once((bottom, top)).chain(self.boxes.iter().skip(1).copied()).enumerate()
            {
                if idx > 0 {
                    w.movement([start[0], top], 0., false);
                }
                let corners = [[p, bottom], [right, bottom], [right, top], [p, top]];
                let k = if self.forward { 2 } else { 3 };
                if top - bottom > p - 0.001 {
                    for j in 1..=4 {
                        let bridge = (k + j) % 4 == 1 && self.bridge(bottom);
                        if bridge {
                            self.set_flow(&mut w, 0.2)
                        }
                        w.movement(corners[(k + j) % 4], speed, true);
                        if bridge {
                            self.set_flow(&mut w, self.h)
                        }
                    }
                    wipes.push([w.pos, corners[(k + 1) % 4]]);
                } else if top - bottom > 0.001 {
                    if self.bridge(bottom) {
                        self.set_flow(&mut w, 0.2)
                    }
                    w.movement(corners[if self.forward { 1 } else { 0 }], 0., false);
                    w.movement(corners[if self.forward { 0 } else { 1 }], 0., true);
                    if self.bridge(bottom) {
                        self.set_flow(&mut w, self.h)
                    }
                    wipes.push([w.pos, corners[usize::from(self.forward)]]);
                }
                let dy = top - bottom - p;
                if self.grid && dy > p {
                    let left = p + 2. * p;
                    let r = right - 2. * p;
                    w.movement([left, bottom], 0., false);
                    writeln!(
                        w.result.gcode,
                        ";--------------------\n; CP EMPTY GRID START\n; layer #{}",
                        self.index + 2
                    )
                    .unwrap();
                    if first || self.solid {
                        let edge = if first { p } else { 0. };
                        let mut y = bottom + p;
                        let n = (dy / if first { p } else { 1.5 * p }) as i32;
                        let spacing = (dy - p) / (n - 1) as f32;
                        for j in 0..n {
                            w.movement([w.pos[0], y], speed, true);
                            w.movement([if j % 2 == 0 { r + edge } else { left - edge }, y], 0., true);
                            y += spacing;
                        }
                        w.movement([w.pos[0], top], 0., true);
                    } else {
                        w.movement([left, top], speed, true);
                        let n = 1 + ((r - left) / 10.) as i32;
                        let dx = (r - left) / n as f32;
                        for j in 1..=n {
                            let x = left + dx * j as f32;
                            w.movement([x, w.pos[1]], 0., false);
                            w.movement([x, if j % 2 == 1 { bottom } else { top }], 0., true);
                        }
                        wipes = vec![[w.pos, [left + dx * n as f32, if n % 2 == 1 { top } else { bottom }]]];
                    }
                    w.result.gcode.push_str("; CP EMPTY GRID END\n;------------------\n\n\n\n\n\n\n");
                }
            }
        }
        let mut need_target = !wall;
        if wall {
            let s = self.scale;
            let spacing = self.spacing * p;
            let extent = if self.multi {
                self.out.result.depth
            } else if standalone {
                self.depth
            } else {
                self.depth + p
            };
            let up =
                ((((extent - p) as f64 - EPSILON) as f32 / spacing).ceil() * spacing + p).min(self.out.result.depth);
            let lower = ((((-p) as f64 + EPSILON) as f32 / spacing).floor() * spacing + p).max(-self.shift);
            let mut poly = Polygon::new(
                [[0., lower], [self.width, lower], [self.width, up], [0., up]]
                    .map(|[x, y]| Point::new(s.scaled_f32(x), s.scaled_f32(y)))
                    .to_vec(),
            );
            let body = poly.clone();
            if self.rib {
                // generate_rib_polygon uses Point::new_scale (double scaling),
                // while its fillet mask uses scaled(Vec2f).
                let rect = Polygon::new(
                    [[0., lower], [self.width, lower], [self.width, up], [0., up]]
                        .map(|[x, y]| Point::new_scale(s, x as f64, y as f64))
                        .to_vec(),
                );
                poly = self.out.result.rib(rect, self.z, s, w.rot, self.height);
            }
            if flag(self.c, "wipe_tower_fillet_wall") && (self.rib || self.shift as f64 <= EPSILON) {
                if self.rib {
                    poly = gaps::rounded(poly, s)
                }
                poly = union(&vec![poly, body]).remove(0)
            }
            let perimeter = standalone || !self.separate_wall;
            let (mut poly, mut lines) =
                if perimeter { gaps::paths(poly, &self.skip, self.width, 2.5 * p, s) } else { (poly, vec![]) };
            let mut paths = vec![];
            let width = self.brim;
            let step = p - self.h * EDGE;
            let mut loops = ((width + step / 2.) / step) as usize;
            if !first {
                loops = if self.depth == self.first_depth {
                    (loops.min((3. / step) as usize) + self.first).saturating_sub(self.index)
                } else {
                    0
                }
            }
            if standalone {
                loops = 0
            }
            need_target = !perimeter && loops == 0;
            if first && loops > 0 {
                self.out.result.brim = loops as f32 * step + step / 2.
            }
            let xy = |p: Point| [s.unscaled_f32(p.x), s.unscaled_f32(p.y)];
            for j in usize::from(!perimeter)..=loops {
                if j > 0 {
                    poly = offset_polygon(&poly, s.scaled_f32(step) as f32, Join::MITER).remove(0)
                }
                let mut path = poly.points.clone();
                path.push(path[0]);
                if j == 0 {
                    for pt in &mut path {
                        pt.y += s.scaled_f32(self.shift)
                    }
                }
                paths.push(path);
                if j > 0 {
                    let mut pts = poly.points.clone();
                    pts.push(pts[0]);
                    lines = vec![pts]
                }
                let arcs = choice(self.c, "enable_arc_fitting", ArcFittingMode::Disabled) == ArcFittingMode::Enabled;
                for points in &mut lines {
                    let mut line = Polyline::new(std::mem::take(points));
                    if j > 0 {
                        line.simplify(s.scale(0.001))
                    }
                    if !arcs {
                        line.simplify(s.scale(0.1));
                    }
                    *points = line.points;
                }
                if arcs {
                    w.fitted_wall(&mut lines, speed, self.c, self.tool, s);
                }
                if self.index == 0 && j == 0 {
                    // get_extents merges line bounds, ignoring later zero-area boxes.
                    let mut boxes = lines.iter().map(|points| BoundingBox::from_points(points, false));
                    let mut extent = boxes.next().unwrap_or_default();
                    for bbox in boxes {
                        extent.merge_box(bbox)
                    }
                    let min = extent.min;
                    self.out.result.rib_offset = [-s.unscaled_f32(min.x), -s.unscaled_f32(min.y)]
                }
                if !arcs {
                    w.trace_wall(&lines, speed, self.c, self.tool, s);
                }
                if j == loops {
                    let origin = Point::new(s.scaled_f32(w.pos[0]), s.scaled_f32(w.pos[1]));
                    let pts = &poly.points;
                    let k = (0..pts.len()).min_by_key(|&i| (pts[i] - origin).norm_squared() as i64).unwrap();
                    let mut left = float(self.c, "wipe_distance", self.tool) as f64;
                    for i in 0..=pts.len() {
                        if left < EPSILON {
                            break;
                        }
                        let idx = (k + pts.len() - i) % pts.len();
                        w.result.wipe_path.push(w.rot.apply(xy(pts[idx])));
                        if i != 0 {
                            left -= (pts[idx] - pts[(idx + 1) % pts.len()]).norm_squared().sqrt() * s.factor()
                        }
                    }
                }
            }
            if let Some((_, previous)) = self.out.walls.last_mut().filter(|(z, _)| *z == self.z) {
                previous.extend(paths)
            } else {
                self.out.walls.push((self.z, paths));
            }
        }
        w.result.gcode.push_str("; WIPE_TOWER_END\n");
        w.result.end = w.rot.apply(w.pos);
        if need_target {
            let step = self.spacing * p;
            let corner = [0., ((((-p) as f64 + EPSILON) as f32 / step).floor() * step + p).max(-self.shift)];
            let target = match wipes[..] {
                [[pos, target]] if pos == w.pos => target,
                _ => corner,
            };
            w.result.wipe_path = vec![w.result.end, w.rot.apply(target)];
        }
        w.result
    }
}
fn reverse_time(c: &DynamicConfig, old: usize, new: usize) -> f32 {
    let ec = head(c, old) != head(c, new);
    let key = if ec { "filament_ramming_travel_time" } else { "filament_ramming_travel_time_nc" };
    if float(c, if ec { "filament_change_length" } else { "filament_change_length_nc" }, old) > EPSILON as f32 {
        float(c, key, old)
    } else {
        0.
    }
}
fn nozzle(c: &DynamicConfig, id: usize) -> i32 {
    c.ints("filament_nozzle_map").and_then(|v| v.get(id)).map_or_else(|| head(c, id), |x| x - 1)
}
fn head(c: &DynamicConfig, tool: usize) -> i32 {
    at(c.ints("filament_map").unwrap_or_default(), tool, 1) - 1
}
/// Generate Type1 layers without the print-level settings and final unload.
pub fn generate_bambu(c: &DynamicConfig, scale: Scale, input: &[BambuLayer]) -> Result<BambuTower, &'static str> {
    generate_inner(c, scale, input, None)
}
fn generate_inner(
    c: &DynamicConfig,
    scale: Scale,
    input: &[BambuLayer],
    request: Option<&TowerRequest<'_>>,
) -> Result<BambuTower, &'static str> {
    let initial = request.map_or(0, |r| r.first);
    let column = extruder(c, initial);
    let diam = c.floats("filament_diameter").unwrap_or_default();
    let n = c.strings("filament_colour").map_or(diam.len(), <[String]>::len);
    let width = number(c, "prime_tower_width") as f32;
    let diameter = float(c, "nozzle_diameter", n.saturating_sub(1));
    let pw = diameter * 1.25;
    let area = (FRAC_PI_4 * at(diam, 0, 1.75).powi(2)) as f32;
    let max = number(c, "wipe_tower_max_purge_speed") as f32 * 60.;
    let first_speed = float(c, "initial_layer_speed", column);
    let speed = max.min(if first_speed == 0. { 1800. } else { first_speed * 60. });
    let gap = pw + ((number(c, "prime_tower_infill_gap") as f32 / 100.) - 1.) * pw;
    let result = Tower { used: vec![0.; n], rib_width: number(c, "wipe_tower_rib_width") as f32, ..Default::default() };
    let mut out = BambuTower { result, width, walls: vec![] };
    if input.is_empty() {
        if let Some(r) = request {
            out.result.height = r.top as f32;
            if r.reaches_top {
                let result = ToolChangeResult {
                    initial_tool: initial,
                    new_tool: initial,
                    tool_change: true,
                    unretract_on_arrival: true,
                    nozzle: NozzleChange { extruder_change: true, ..Default::default() },
                    gcode: format!("; LAYER_HEIGHT: 0.000000\n; FEATURE: Prime tower\n; LINE_WIDTH: {pw:.6}\n"),
                    ..Default::default()
                };
                final_purge(c, &mut out.result, result, float(c, "travel_speed", column) * 60.);
            }
        }
        return Ok(out);
    }
    if n == 0 || width <= 2. * pw || pw <= 0. || gap <= 0. {
        return Err("invalid tower dimensions or filament count");
    }
    let rib = choice(c, "wipe_tower_wall_type", WipeTowerWallType::Rectangle) == WipeTowerWallType::Rib;
    let nc = nozzle_change_width(diameter);
    let layers = request.map_or(&[][..], |r| r.layer_configs);
    let mut plan = Spacing { c, layers, pw, nc, area, wipe: vec![gap; n], ram: vec![gap; n] };
    // Preliminary depths use the unexpanded spacings and two full nozzle-change widths.
    let mut depth = BTreeMap::<i32, f32>::new();
    // The categories that empty a nozzle, and whether they go back over it.
    let mut rams = BTreeMap::<i32, bool>::new();
    let mut old = initial;
    for (i, (h, row)) in input.iter().enumerate() {
        let c = plan.on(i);
        let mut here = BTreeMap::<i32, f32>::new();
        for &(new, v, _) in row {
            *here.entry(category(c, new)).or_default() += (v / cross_section(*h, pw) / (width - 2. * pw)).ceil() * pw;
            if nozzle(c, old) != nozzle(c, new) {
                *rams.entry(category(c, old)).or_default() |= reverse_time(c, old, new) > EPSILON as f32;
                let count = (plan.ram_length(i, *h, old, new) / (width - 2. * nc) as f64).ceil() as f32;
                *here.entry(category(c, old)).or_default() += count * nc;
            }
            old = new;
        }
        for (category, d) in here {
            let deepest = depth.entry(category).or_default();
            *deepest = deepest.max(d);
        }
    }
    let preliminary = depth.values().fold(0f32, |a, b| a + b);
    let height =
        request.map_or_else(|| input.iter().fold(0f32, |total, l| total + l.0), |r| r.layers.last().unwrap().z);
    let ratio = if rib { 1. } else { (limit_depth(height) / preliminary).max(1.) };
    for f in 0..n {
        let Some(reverse) = rams.get(&category(c, f)) else { continue };
        plan.ram[f] = nc + if *reverse { pw.max(gap - pw) } else { gap - pw };
        // Far lines of both kinds are aligned.
        if plan.ram[f] * ratio >= 2. * nc {
            plan.wipe[f] = plan.ram[f];
        }
    }
    let categories = (0..n).any(|id| category(c, id) != category(c, 0));
    let layout = |w| Layout::new(&plan, input, initial, w);
    let width = if rib {
        let mut old = initial;
        let max_depth = input
            .iter()
            .enumerate()
            .map(|(i, (h, row))| {
                let mut depth = 0.;
                for &(new, v, _) in row {
                    let (ram, wipe) = plan.parts(i, width, *h, old, new, v);
                    depth += ram;
                    depth += wipe;
                    old = new;
                }
                depth
            })
            .fold(0f32, f32::max);
        let max_depth = if categories { layout(width).depth() } else { max_depth };
        (((max_depth + pw) * width).sqrt() / pw).ceil() * pw
    } else {
        width
    };
    let wrap = flag(c, "enable_wrapping_detection");
    let normal = !smooth(c) && !wrap;
    let idle = if wrap {
        10.
    } else if smooth(c) {
        limit_depth(height)
    } else {
        0.
    };
    let width = if rib && preliminary == 0. && !normal { idle } else { width };
    out.width = width;
    let mut depths = vec![];
    let mut freq = vec![0; n];
    let mut tool = initial;
    for (i, (h, row)) in input.iter().enumerate() {
        if *h <= 0. {
            return Err("invalid layer height");
        }
        let mut used = vec![false; n];
        used[tool] = true;
        let mut d = 0.;
        for &(new, v, _) in row {
            if new >= n || v < 0. {
                return Err("invalid filament change");
            }
            used[new] = true;
            let (ram, wipe) = plan.parts(i, width, *h, tool, new, v);
            d += ram;
            d += wipe;
            tool = new;
        }
        for (f, u) in freq.iter_mut().zip(used) {
            *f += usize::from(u)
        }
        depths.push(d);
    }
    let wall = (0..n).min_by_key(|&i| std::cmp::Reverse(freq[i])).unwrap();
    let mut d = 0_f32;
    for depth in depths.iter_mut().rev() {
        d = d.max(*depth);
        *depth = d
    }
    if flag(c, "prime_tower_enable_framework") {
        depths.fill(d)
    }
    let mut layout = categories.then(|| layout(width));
    if let Some(l) = &layout {
        d = l.depth();
        for (i, v) in depths.iter_mut().enumerate() {
            *v = l.bands.iter().map(|a| a.depth[i]).fold(0., |x, y| x + y);
        }
    }
    let spacing = if !rib && d > 0. { (limit_depth(height) / d).max(1.) } else { 1. };
    let multi = layout.as_ref().is_some_and(|l| l.bands.len() > 1);
    let total = if multi {
        layout.as_ref().unwrap().bands.iter().map(|a| a.depth[0] * spacing).fold(0., |x, y| x + y) + pw
    } else if d > 0. {
        d * spacing + pw
    } else {
        idle
    };
    out.result.depth = total;
    let diag = (total * total + width * width).sqrt();
    let min_length = if rib && (if d > 0. { d } else { idle }) < limit_depth(height) {
        limit_depth(height) * std::f32::consts::SQRT_2
    } else {
        0.
    };
    out.result.rib_length = diag.max(diag.max(min_length) + number(c, "wipe_tower_extra_rib_length") as f32);
    out.result.rib_width = out.result.rib_width.min(total.min(width) / 2.);
    let sparse = input.iter().map(|l| l.1.is_empty()).collect::<Vec<_>>();

    let skip = normal && flag(c, "wipe_tower_no_sparse_layers");
    let first = if skip { sparse.iter().position(|&v| !v).unwrap_or(input.len()) } else { 0 };
    let mut heights = input.iter().map(|l| l.0).collect::<Vec<_>>();
    let away = if normal && !skip && flag(c, "wipe_tower_sparse_layers_combination") {
        let mut tool = initial;
        let caps = input
            .iter()
            .enumerate()
            .map(|(i, (_, row))| {
                let idx = head(plan.on(i), tool) as usize;
                let cap = float(c, "max_layer_height", idx);
                if let Some(t) = row.last() {
                    tool = t.0
                }
                if cap > 0. { cap } else { 0.75 * float(c, "nozzle_diameter", idx) }
            })
            .collect::<Vec<_>>();
        combine(&mut heights, &sparse, &caps, first)
    } else {
        vec![false; input.len()]
    };
    let mut limits: Vec<_> =
        c.floats("extruder_printable_height").unwrap_or_default().iter().map(|h| (*h, None)).collect();
    let mut tool = initial;
    for (i, (_, row)) in input.iter().enumerate() {
        for &(new, ..) in row {
            for id in [tool, new] {
                if let Some(limit) = usize::try_from(head(plan.on(i), id)).ok().and_then(|h| limits.get_mut(h)) {
                    limit.1 = Some(i);
                }
            }
            tool = new;
        }
    }
    let mut b = Block {
        c,
        scale,
        width,
        pw,
        area,
        max,
        speed,
        plan,
        spacing,
        forward: true,
        tool: initial,
        whole: request.is_some(),
        moves: !layers.is_empty(),
        solid: false,
        grid: true,
        multi,
        boxes: vec![],
        bridge_end: total - pw,
        contact: false,
        bed: request.and_then(|r| {
            let mut pts = r.shared_bed.iter().flat_map(|poly| &poly.points).map(|q| q.x);
            let first = pts.next()?;
            Some(pts.fold([first, first], |[lo, hi], x| [lo.min(x), hi.max(x)]).map(|x| scale.unscaled(x)))
        }),
        x: float(c, "wipe_tower_x", request.map_or(0, |r| r.plate)),
        travel: float(c, "travel_speed", column) * 60.,
        index: 0,
        first,
        z: 0.,
        h: 0.,
        depth: 0.,
        shift: 0.,
        previous_fill: 0.,
        height,
        rib,
        separate_wall: smooth(c) || (wrap && request.map_or(n, |r| r.filaments.len()) <= 1),
        first_depth: if normal { d * spacing } else { total },
        last_nozzle: NozzleChange { extruder_change: true, ..Default::default() },
        skip: vec![],
        brim: {
            let v = number(c, "prime_tower_brim_width") as f32;
            if v < 0. { auto_brim(height) } else { v }
        },
        limits,
        out,
    };
    if let Some(l) = &mut layout {
        let mut z = 0.;
        let tops: Vec<f32> = (0..input.len())
            .map(|i| {
                z = request.map_or(z + input[i].0, |r| r.layers[i].z);
                z
            })
            .collect();
        l.prepare(&mut b, input, &tops);
        (b.index, b.z) = (0, 0.);
        b.c = c;
        // update_all_layer_depth multiplies the plan depth once per block.
        for _ in 1..l.bands.len() {
            for d in &mut depths {
                *d *= spacing;
            }
        }
        if normal {
            b.first_depth = depths[0] * spacing;
        }
    }
    // ToolOrdering propagates nonzero partitions down to the first layer.
    // Above the last change, timelapse and wrapping keep the wall only.
    let grids = if !normal && request.is_some_and(|r| !r.reaches_top) {
        input.iter().rposition(|(_, row)| !row.is_empty()).map_or(0, |i| i + 1)
    } else {
        input.len()
    };
    for (i, ((h, row), depth)) in input.iter().zip(depths).enumerate() {
        b.grid = i < grids;
        b.z = request.map_or(b.z + h, |r| r.layers[i].z);
        b.h = heights[i];
        b.index = i;
        b.c = b.plan.on(i);
        let soluble = |tool: usize| match c.int("wipe_tower_filament").unwrap_or_default() {
            0 => matches!(option(c,"filament_soluble"),Some(Value::Bools(v)) if at(&v,tool,0)!=0),
            id => id as usize != tool + 1,
        };
        b.solid = input.get(i + 1).is_some_and(|(_, next)| {
            !next.is_empty() && (soluble(row.last().map_or(b.tool, |x| x.0)) || next.iter().any(|x| soluble(x.0)))
        });
        let block_depth = depth * spacing;
        b.depth = if normal { block_depth } else { total };
        if b.depth < pw {
            continue;
        }
        if !multi && b.depth < total - pw {
            let dy = spacing * pw;
            b.shift = ((total - b.depth) / 2. / dy).round() * dy
        }
        b.skip.clear();
        if let Some(l) = &mut layout {
            b.skip = std::mem::take(&mut l.gaps[i]);
        } else if flag(c, "prime_tower_skip_points") {
            let mut y = pw;
            let mut old = b.tool;
            for &(new, v, _) in row {
                let (nd, _) = b.plan.ram(i, width, *h, old, new);
                if b.finishes(old) {
                    y += nd * spacing;
                }
                let dy = (b.plan.wipe(width, *h, new, v) + nd) * spacing - nd * spacing;
                let gap = b.plan.wipe[new];
                old = new;
                let x = if matches!(i % 4, 1 | 2) { width } else { 0. };
                b.skip.push([x, if i % 2 == 1 { y + dy - spacing * gap } else { y }]);
                y += dy;
            }
        }
        let standalone = if b.separate_wall {
            let mut start = pw;
            let mut old = b.tool;
            for &(new, v, _) in row {
                start += (b.plan.ram(i, width, *h, old, new).0 + b.plan.wipe(width, *h, new, v)) * spacing;
                old = new;
            }
            Some(b.finish(start, true, false, true))
        } else {
            None
        };
        if let Some(l) = &mut layout {
            l.emit(&mut b, row, standalone, away[i]);
            continue;
        }
        if row.is_empty() {
            b.previous_fill = pw;
            let mut t = b.finish(pw, true, true, false);
            t.combined_away = away[i];
            b.out.result.layers.push(standalone.into_iter().chain([t]).collect());
            continue;
        }
        let mut after = None;
        let stays = b.finishes(b.tool);
        let selected = if (stays && b.tool == wall) || row.iter().any(|r| r.0 == wall) {
            wall
        } else if stays {
            b.tool
        } else {
            row[0].0
        };
        let mut perimeter = (selected == b.tool).then(|| b.finish(pw, true, false, false));
        let mut changes = vec![];
        let mut bottom = pw;
        for (j, &(new, v, purge)) in row.iter().enumerate() {
            let room = b.room(*h, b.tool, new, v);
            bottom += b.change_nozzle(new, bottom, &room, false);
            let dy = room.wipe;
            let change = b.change(new, v, purge, bottom, dy);
            changes.push(change);
            bottom += dy;
            if j + 1 < row.len() {
                b.forward = !b.forward
            }
            if new == selected {
                after = Some(j);
                perimeter = Some(b.finish(pw, true, false, false))
            }
        }
        b.depth = block_depth;
        if bottom + (EPSILON as f32) < b.depth && b.finishes(b.tool) {
            let fill = b.finish(bottom, false, true, false);
            b.previous_fill = bottom;
            let last = changes.pop().unwrap();
            changes.push(merge_result(last, fill, max))
        } else {
            b.previous_fill = total
        }
        let k = after.unwrap_or(0);
        let t = std::mem::take(&mut changes[k]);
        let p = perimeter.unwrap();
        changes[k] = if !p.gcode.lines().any(|l| !l.is_empty() && !l.starts_with(';')) {
            t
        } else if after.is_some() {
            merge_result(t, p, max)
        } else {
            merge_result(p, t, max)
        };
        if let Some(t) = standalone {
            changes.insert(0, t)
        }
        b.out.result.layers.push(changes);
    }
    b.out.result.height = height;
    if let Some(r) = request.filter(|r| r.reaches_top) {
        if b.depth >= pw {
            b.z = (r.top + r.layer_height) as f32;
            b.h = r.layer_height as f32;
        }
        let mut result = b.writer([0.; 2], true).result;
        result.start = [0.; 2];
        result.change_start = [0.; 2];
        final_purge(c, &mut b.out.result, result, b.travel);
    }
    Ok(b.out)
}
fn final_purge(c: &DynamicConfig, out: &mut Tower, mut result: ToolChangeResult, travel: f32) {
    // WipeTower::tool_change(-1) never sets the writer start. Zero the
    // indeterminate coordinates but keep its explicit FLT_MAX end sentinel.
    result.end = [f32::MAX; 2];
    let g = &mut result.gcode;
    writeln!(g, ";--------------------\n; CP TOOLCHANGE START\n; toolchange #{}", out.count + 1).unwrap();
    let flavor = choice(c, "gcode_flavor", GCodeFlavor::MarlinLegacy);
    if matches!(flavor, GCodeFlavor::MarlinLegacy | GCodeFlavor::MarlinFirmware) {
        g.push_str("M220 B\nM220 S100\nM220 R\n");
    } else {
        g.push_str("M220 S100\n");
    }
    if travel != 0. {
        writeln!(g, "G1 F{}", (travel + 0.5).floor() as i32).unwrap();
    }
    if flavor != GCodeFlavor::Klipper {
        g.push_str("G4 S0\n");
    }
    g.push_str("G92 E0\n; CP TOOLCHANGE END\n;------------------\n\n\n");
    out.final_purge = Some(result);
}
fn acceleration(c: &DynamicConfig, tool: usize, first: bool) -> Acceleration {
    let col = extruder(c, tool);
    let value = |key| match option(c, key) {
        Some(Value::Floats(v)) => v.get(col).copied().unwrap_or(0.),
        _ => 0.,
    };
    let max = float(c, "machine_max_acceleration_extruding", 0) as u32;
    let clamp = |v: f64| (v.round() as u32).min(if max == 0 { u32::MAX } else { max });
    let travel = value("travel_acceleration");
    let travel = if first {
        match option(c, "initial_layer_travel_acceleration") {
            Some(Value::FloatsOrPercents(v)) => v.get(col).map_or(0., |x| x.abs_value(travel)),
            _ => 0.,
        }
    } else {
        travel
    };
    Acceleration {
        normal: clamp(value(if first { "initial_layer_acceleration" } else { "default_acceleration" })),
        travel: clamp(travel),
        last: 0,
        flavor: Some(choice(c, "gcode_flavor", GCodeFlavor::MarlinLegacy)),
        decel: flag(c, "accel_to_decel_enable").then(|| number(c, "accel_to_decel_factor") as f32 as f64),
    }
}
pub(crate) fn type_one(r: &TowerRequest<'_>) -> Result<TowerData, &'static str> {
    let c = r.config;
    let n = c
        .strings("filament_colour")
        .map_or_else(|| c.floats("filament_diameter").map_or(0, <[f64]>::len), <[String]>::len);
    if r.first >= n || r.layers.iter().flat_map(|l| &l.changes).any(|x| x.old != x.new && (x.old >= n || x.new >= n)) {
        return Err("unknown tower filament");
    }
    let heads = c.floats("nozzle_diameter").unwrap_or_default();
    if heads.iter().any(|d| Some(d) != heads.first()) {
        return Err("mixed nozzle diameters");
    }
    let configs = if r.layer_configs.is_empty() { std::slice::from_ref(&r.config) } else { r.layer_configs };
    // The print can supply a fixed assignment through filament_nozzle_map.
    // A per-layer allocation cannot be recovered from the extruder map.
    let multiple = c.ints("extruder_max_nozzle_count").unwrap_or_default().iter().any(|&n| n > 1 && n != i32::MAX);
    if multiple && c.ints("filament_nozzle_map").is_none_or(|map| r.filaments.iter().any(|&i| i >= map.len())) {
        return Err("missing static nozzle assignment");
    }
    let mut groups = BTreeMap::new();
    for (c, &id) in configs.iter().flat_map(|c| r.filaments.iter().map(move |id| (*c, id))) {
        let group = nozzle(c, id);
        let extruder = head(c, id);
        if id >= n
            || group < 0
            || extruder < 0
            || extruder as usize >= heads.len().max(1)
            || groups.insert(group, extruder).is_some_and(|prev| prev != extruder)
        {
            return Err("invalid static nozzle grouping");
        }
    }
    let input = r
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let c = r.layer_configs.get(i).copied().unwrap_or(c);
            (
                l.height,
                l.changes
                    .iter()
                    .filter(|x| x.old != x.new)
                    .map(|x| {
                        let v = if head(c, x.old) == head(c, x.new) && nozzle(c, x.old) != nozzle(c, x.new) {
                            x.wipe_nozzle_change
                        } else {
                            x.wipe
                        };
                        (x.new, v, x.purge)
                    })
                    .collect(),
            )
        })
        .collect::<Vec<_>>();
    let b = generate_inner(c, r.scale, &input, Some(r))?;
    let t = b.result;
    let bounds = b.walls.first().map_or([[0.; 2]; 2], |(_, paths)| {
        let points = paths.iter().flatten().copied().collect::<Vec<_>>();
        let bb = BoundingBox::from_points(&points, false);
        [bb.min, bb.max].map(|p| [r.scale.unscaled(p.x), r.scale.unscaled(p.y)])
    });
    Ok(TowerData {
        layers: t.layers,
        used: t.used,
        changes: t.count,
        width: b.width,
        height: t.height,
        depth: t.depth,
        brim: t.brim,
        rib_width: t.rib_width,
        rib_length: t.rib_length,
        rib_offset: t.rib_offset,
        bounds,
        walls: b.walls,
        final_purge: t.final_purge,
        ..Default::default()
    })
}
