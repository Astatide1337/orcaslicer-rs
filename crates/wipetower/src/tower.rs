//! Non-Bambu tower planning and layer emission, GCode/WipeTower2.cpp.
use super::*;
#[path = "gaps.rs"]
mod gaps;
pub type LayerPlan = (f32, Vec<(usize, f32)>);
#[derive(Default)]
pub struct Tower {
    pub layers: Vec<Vec<ToolChangeResult>>,
    pub used: Vec<f32>,
    pub count: usize,
    pub depth: f32,
    pub brim: f32,
    pub rib_width: f32,
    pub rib_length: f32,
    pub rib_offset: [f32; 2],
    pub depths: Vec<(f32, f32)>,
    pub bounds: [[f64; 2]; 2],
    pub width: f32,
    pub height: f32,
    pub final_purge: Option<ToolChangeResult>,
    pub history: Vec<(f32, Vec<f32>)>,
}
pub fn sparse(row: &[ToolChangeResult]) -> bool {
    row.len() == 1 && row[0].initial_tool == row[0].new_tool
}
pub fn compact_z(layers: &[Vec<ToolChangeResult>], mut z: f32) -> Vec<f32> {
    layers
        .iter()
        .map(|row| {
            if !row.is_empty() && !sparse(row) {
                z += row[0].layer_height;
            }
            z
        })
        .collect()
}
pub fn combine(heights: &mut [f32], sparse: &[bool], caps: &[f32], first: usize) -> Vec<bool> {
    let mut away = vec![false; heights.len()];
    let mut pending = 0.;
    for i in 0..heights.len() {
        if !sparse[i] || i <= first {
            pending = 0.;
            continue;
        }
        let merged = pending + heights[i];
        if i + 1 < heights.len() && sparse[i + 1] && merged + heights[i + 1] <= caps[i + 1] + EPSILON as f32 {
            away[i] = true;
            pending = merged;
        } else {
            heights[i] = merged;
            pending = 0.;
        }
    }
    away
}
fn merge(mut a: ToolChangeResult, b: ToolChangeResult) -> ToolChangeResult {
    if a.end != b.start {
        writeln!(a.gcode, "G1 X{:.3} Y{:.3} F7200", b.start[0], b.start[1]).unwrap();
    }
    a.gcode.push_str(&b.gcode);
    a.extrusions.extend(b.extrusions);
    a.end = b.end;
    a.wipe_path = b.wipe_path;
    a.new_tool = b.new_tool;
    a.contact |= b.contact;
    a
}

struct Change {
    ram: f32,
    lead: f32,
    old: usize,
    new: usize,
    total: f32,
    volume: f32,
    depth: f32,
}
struct Layer {
    z: f32,
    height: f32,
    changes: Vec<Change>,
    depth: f32,
    away: bool,
    finish_after: Option<usize>,
    next_soluble: bool,
}
impl Layer {
    // Several thin print layers can share one tower layer. WipeTower2::tool_change
    // looks up purge volume and occupied depth by the first arrival at this tool.
    fn arrival<'a>(&'a self, change: &'a Change) -> &'a Change {
        self.changes.iter().find(|x| x.new == change.new).unwrap_or(change)
    }

    fn sum(&self) -> f32 {
        self.changes.iter().map(|x| x.depth).sum()
    }
}
struct Planner<'a> {
    c: &'a DynamicConfig,
    plate: usize,
    scale: Scale,
    pw: f32,
    extra: f32,
    spacing: f32,
    area: f32,
    first_speed: f32,
    infill: f32,
    perimeter: f32,
    travel: f32,
    skip: bool,
    flavor: GCodeFlavor,
    rot: Rotation,
    bed: Polygon,
    emitting: bool,
    last_temp: i32,
    previous: f32,
    forward: bool,
    tool: usize,
    height: f32,
    current_height: f32,
    out: Tower,
}
fn float(c: &DynamicConfig, key: &str, i: usize) -> f32 {
    match option(c, key) {
        Some(Value::Floats(v)) => at(&v, i, 0.) as f32,
        _ => 0.,
    }
}
fn cross_section(h: f32, width: f32) -> f32 {
    h * (width - h * (1. - std::f32::consts::PI / 4.))
}
impl<'a> Planner<'a> {
    fn exchange(&self, tool: usize) -> Exchange<'a> {
        let notes = self.c.string("printer_notes").unwrap_or_default().to_ascii_uppercase();
        Exchange {
            c: self.c,
            tool,
            single: flag(self.c, "single_extruder_multi_material"),
            enabled: flag(self.c, "enable_filament_ramming"),
            mk4: notes.contains("PRINTER_MODEL_MK4") && notes.contains("MMU"),
            flavor: self.flavor,
            sync: if self.flavor == GCodeFlavor::Klipper { "M400\n" } else { "G4 S0\n" },
            pw: self.pw,
            travel: self.travel,
            ram_depth: 0.,
            lead: 0.,
        }
    }
    fn prepare(&self, old: usize, new: usize, volume: f32, h: f32, first: bool) -> Change {
        let e = self.exchange(old);
        let (line, step, speeds, time, active) = e.ramming();
        let width = self.rot.width - 3. * self.pw;
        let rows = (time * speeds.iter().sum::<f32>() / cross_section(h, line)).max(0.) / width;
        let ram = if active {
            (rows as i32 + 1) as f32 * (line * step) * (number(self.c, "wipe_tower_extra_spacing") / 100.) as f32
        } else {
            0.
        };
        let lead =
            if active && (e.single || !use_gap_wall(self.c)) { -(width * (rows - rows.trunc()) - width) } else { 0. };
        let depth = ram + self.depth(h, volume - lead * h * (self.pw * self.extra - h * EDGE), first);
        Change { old, new, volume, total: volume, depth, ram, lead }
    }
    fn entry(&self, x: &Change, traversed: f32, first: bool) -> Pos {
        let mut y = self.pw / 2. + traversed;
        if x.ram > 0. && !flag(self.c, "single_extruder_multi_material") && use_gap_wall(self.c) {
            y += x.ram + (if first { self.extra } else { self.spacing }) * self.pw
                - (self.pw + self.pw * self.extra) / 2.;
        }
        [self.pw / 2., y]
    }
    fn depth(&self, h: f32, vol: f32, first: bool) -> f32 {
        let length = (vol / cross_section(h, self.pw)).max(0.) / self.extra;
        ((length / (self.rot.width - 3. * self.pw)) as i32 + 1) as f32
            * self.pw
            * if first { self.extra } else { self.spacing }
    }
    fn plan(&mut self, layers: &mut [Layer]) {
        self.rot.depth = 0.;
        for l in &mut *layers {
            l.depth = 0.;
        }
        for i in (0..layers.len()).rev() {
            let d = layers[i].depth.max(layers[i].sum());
            layers[i].depth = d;
            if d > self.rot.depth - self.pw {
                self.rot.depth = d + self.pw;
            }
            for prior in &mut layers[..i] {
                if prior.depth - d < 2. * self.pw {
                    prior.depth = d
                }
            }
        }
    }
    fn writer(&self, l: &Layer, start: Pos, finish: bool) -> Writer {
        let h = l.height;
        let max = float(self.c, "filament_max_volumetric_speed", self.tool);
        let origin = self.rot.apply(start);
        let mut w = Writer {
            acceleration: Acceleration::default(),
            rot: self.rot,
            pos: start,
            feed: 0.,
            flow: cross_section(h, self.pw) / self.area,
            area: self.area,
            speed_limit: if max == 0. { f32::MAX } else { max / self.area },
            used: 0.,
            result: ToolChangeResult {
                gcode: format!(";HEIGHT:{}\n;TYPE:Prime tower\n", fmt(h)),
                print_z: l.z,
                layer_height: h,
                start: origin,
                change_start: origin,
                initial_tool: self.tool,
                new_tool: self.tool,
                finish_first: finish,
                unretract_on_arrival: finish,
                combined_away: l.away,
                nozzle: NozzleChange { extruder_change: true, ..Default::default() },
                ..Default::default()
            },
        };
        w.width(self.pw);
        w
    }
    fn change(&mut self, l: &Layer, index: usize, change: &Change, traversed: f32) -> ToolChangeResult {
        let pw = self.pw;
        let mut w = self.writer(l, self.entry(change, traversed, index == 0), false);
        let flavor = self.flavor;
        let marlin = matches!(flavor, GCodeFlavor::MarlinLegacy | GCodeFlavor::MarlinFirmware);
        let sync = if flavor == GCodeFlavor::Klipper { "M400\n" } else { "G4 S0\n" };
        let flush = if flavor == GCodeFlavor::Klipper { "" } else { sync };
        let material = |i| {
            self.c.strings("filament_type").and_then(|v| v.get(i).or_else(|| v.first())).map_or("PLA", String::as_str)
        };
        writeln!(w.result.gcode,";--------------------\n; CP TOOLCHANGE START\n; toolchange #{}\n; material : {} -> {}\n;--------------------\n; WIPE_TOWER_START",self.out.count+1,material(self.tool),material(change.new)).unwrap();
        if marlin {
            w.result.gcode.push_str("M220 B\n")
        }
        w.result.gcode.push_str("M220 S100\n");
        let dy = if index == 0 { self.extra } else { self.spacing } * pw;
        let left = pw / 2.;
        let right = left + (self.rot.width - pw);
        let top = left + (change.depth + traversed - 0.5 * pw);
        let mut exchange = self.exchange(self.tool);
        let gap = use_gap_wall(self.c);
        let boundary = gap && !exchange.single;
        if boundary {
            exchange.ram_depth = l.changes.iter().find(|x| x.old == self.tool).map_or(0., |x| x.ram)
        }
        let ram = exchange.ramming().4;
        if ram && !boundary && index > 1 && self.tool == change.old {
            let (line, step, _, _, _) = exchange.ramming();
            let spacing = (number(self.c, "wipe_tower_extra_spacing") / 100.) as f32;
            let end = traversed + change.ram - (line * step * spacing / spacing - pw) / 2.;
            if end > self.previous + pw + 0.5 * pw {
                exchange.lead = change.lead
            }
        }
        exchange.current(&mut w, 750);
        let temp = |tool| match option(
            self.c,
            if index == 0 { "nozzle_temperature_initial_layer" } else { "nozzle_temperature" },
        ) {
            Some(Value::Ints(v)) => at(&v, tool, 0),
            _ => 0,
        };
        if index == 0 {
            self.last_temp = -1
        }
        let forward = exchange.unload(
            &mut w,
            [left, right, left + traversed],
            dy,
            self.extra,
            [temp(self.tool), temp(change.new)],
            &mut self.last_temp,
        );
        w.result.unretract_on_arrival = ram;
        self.out.used[self.tool] += w.used;
        w.used = 0.;
        w.result.gcode.push_str("[restore_layer_z_before_toolchange]\n[change_filament_gcode]\n");
        if exchange.mk4 {
            writeln!(w.result.gcode, "{sync}M591 R").unwrap()
        }
        let interface = flag(self.c, "enable_tower_interface_features");
        w.result.contact = interface;
        let mut boost = at(self.c.ints("filament_tower_interface_print_temp").unwrap_or_default(), change.new, 0);
        if boost == -1 {
            boost = at(self.c.ints("nozzle_temperature_range_high").unwrap_or_default(), change.new, 0)
        }
        let base = temp(change.new);
        let adjust = interface && boost > 0 && boost != base;
        let cool = flag(self.c, "enable_tower_interface_cooldown_during_tower");
        if wait_for_temp(self.c) {
            let temperature = |key| match option(self.c, key) {
                Some(Value::Ints(v)) => at(&v, change.new, 0),
                _ => 0,
            };
            let normal = temperature("nozzle_temperature");
            let target = if interface && boost > 0 {
                boost
            } else if index == 0 || normal == 0 {
                temperature("nozzle_temperature_initial_layer")
            } else {
                normal
            };
            if target > 0 {
                if let Some(stop) = self.park(l, index, w.pos) {
                    w.feedrate(self.travel);
                    writeln!(w.result.gcode, "G1 X{} Y{}_GCODE_WIPE_TOWER_NEVER_SKIP_TAG", fmt(stop[0]), fmt(stop[1]))
                        .unwrap();
                }
                writeln!(w.result.gcode, "{sync}M109 S{target} ;_WAIT_FOR_TEMP_ON_WIPE_TOWER").unwrap();
            }
        }
        w.feedrate(self.travel);
        let pos = self.rot.apply(w.pos);
        writeln!(w.result.gcode, "G1 X{} Y{}_GCODE_WIPE_TOWER_NEVER_SKIP_TAG", fmt(pos[0]), fmt(pos[1])).unwrap();
        w.result.gcode.push_str("[deretraction_from_wipe_tower_generator]\n");
        w.result.gcode.push_str(flush);
        self.tool = change.new;
        w.result.new_tool = self.tool;
        let max = float(self.c, "filament_max_volumetric_speed", self.tool);
        w.speed_limit = if max == 0. { f32::MAX } else { max / self.area };
        self.exchange(self.tool).load(&mut w, left, right);
        w.movement([w.pos[0], w.pos[1] - pw], 0., false);
        let mut volume = change.volume;
        if interface {
            if adjust && !wait_for_temp(self.c) {
                writeln!(w.result.gcode, "{sync}M109 S{boost}").unwrap()
            }
            if adjust && cool {
                writeln!(w.result.gcode, "{flush}M104 S{base}").unwrap()
            }
            let dist = float(self.c, "filament_tower_interface_pre_extrusion_dist", self.tool);
            let length = float(self.c, "filament_tower_interface_pre_extrusion_length", self.tool);
            if dist > 0. && length > 0. {
                let used = w.used;
                w.explicit([(w.pos[0] + dist).clamp(left, right), w.pos[1]], length, 600., true, true);
                w.used = used;
            }
            let extra = float(self.c, "filament_tower_interface_purge_volume", self.tool);
            if extra > 0. {
                let diameter = at(self.c.floats("filament_diameter").unwrap_or_default(), self.tool, 1.75);
                volume += extra * (FRAC_PI_4 * diameter.powi(2)) as f32;
            }
        }
        let speed = if index == 0 || (self.skip && self.out.count <= 1) { self.first_speed } else { self.infill };
        w.flow *= self.extra;
        let wipe = Wipe { forward, pw, height: l.height, extra: self.extra, dy, speed, tower_width: self.rot.width };
        self.forward = wipe.rows(
            &mut w,
            left,
            right,
            top,
            if ram && !boundary { volume } else { f32::MAX },
            (gap && !interface).then_some((self.c, self.tool)),
        );
        if l.changes.last().unwrap().new != self.tool {
            self.forward = !self.forward;
        }
        if adjust && !cool {
            writeln!(w.result.gcode, "{flush}M104 S{base}").unwrap()
        }
        w.result.gcode.push_str("; WIPE_TOWER_END\n");
        exchange.current(&mut w, 550);
        if marlin {
            w.result.gcode.push_str("M220 R\n")
        }
        w.feedrate(self.travel);
        w.result.gcode.push_str(flush);
        w.result.gcode.push_str("G92 E0\n; CP TOOLCHANGE END\n;------------------\n\n\n");
        self.out.count += 1;
        self.out.used[self.tool] += w.used;
        w.result.end = self.rot.apply(w.pos);
        w.result
    }
    fn finish(&mut self, l: &Layer, index: usize) -> ToolChangeResult {
        let p = self.pw;
        let first = index == 0 || (self.out.count <= 1 && self.skip);
        let mut feed = if first { self.first_speed } else { self.infill };
        if flag(self.c, "enable_tower_interface_features") && self.previous > 0.001 {
            feed = feed.min(1200.)
        }
        let width = self.rot.width;
        let span = l.depth - l.sum() - p;
        let bottom = l.depth - span;
        let top = bottom + span;
        let x = p + (width - 2. * p);
        let mut w = self.writer(l, [if self.forward { x } else { p }, top], true);
        if top - bottom > p - 0.001 {
            let right = p + (x - p);
            let upper = bottom + (top - bottom);
            let corners = [[p, bottom], [right, bottom], [right, upper], [p, upper]];
            let i = if self.forward { 2 } else { 3 };
            w.movement([corners[i][0], w.pos[1]], 0., false);
            w.movement(corners[i], 0., false);
            for j in 1..=4 {
                w.movement(corners[(i + j) % 4], feed, true)
            }
        }
        if w.pos[0] as f64 > p as f64 + EPSILON {
            w.movement([p, w.pos[1]], 0., false)
        }
        if w.pos[1] as f64 > bottom as f64 + EPSILON {
            w.movement([w.pos[0], bottom], 0., false)
        }
        let dy = top - bottom - p;
        let mut left = p + 2. * p;
        let mut right = x - 2. * p;
        if dy > p {
            w.movement([left, bottom], 0., false);
            writeln!(w.result.gcode, ";--------------------\n; CP EMPTY GRID START\n; layer #{}", index + 1).unwrap();
            if first || l.next_soluble {
                if first {
                    left -= p;
                    right += p;
                }
                let mut y = bottom + p;
                let n = (dy / (p * if first { 1. } else { 1.5 })) as i32;
                let spacing = (dy - p) / (n - 1) as f32;
                for j in 0..n {
                    w.movement([w.pos[0], y], feed, true);
                    w.movement([if j % 2 == 0 { right } else { left }, y], 0., true);
                    y += spacing;
                }
                w.movement([w.pos[0], top], 0., true);
            } else {
                w.movement([left, top], feed, true);
                let n = 1 + ((right - left) / number(self.c, "wipe_tower_bridging") as f32) as i32;
                let dx = (right - left) / n as f32;
                for i in 1..=n {
                    let x = left + dx * i as f32;
                    w.movement([x, w.pos[1]], 0., false);
                    w.movement([x, if i % 2 == 1 { bottom } else { top }], 0., true);
                }
            }
            w.result.gcode.push_str("; CP EMPTY GRID END\n;------------------\n\n\n\n\n\n\n");
        }
        let spacing = p - l.height * EDGE;
        let speed = if first { self.first_speed } else { self.perimeter };
        let scale = self.scale;
        let depth = l.depth + p;
        let point = |x: f32, y: f32| {
            if self.wall_kind() == WipeTowerWallType::Rib {
                Point::new_scale(scale, x as f64, y as f64)
            } else {
                Point::new(scale.scaled_f32(x), scale.scaled_f32(y))
            }
        };
        let mut poly = if self.wall_kind() == WipeTowerWallType::Cone {
            self.cone(l, &mut w, speed, first, spacing)
        } else {
            let mut poly = Polygon::new(vec![point(0., 0.), point(width, 0.), point(width, depth), point(0., depth)]);
            if self.wall_kind() == WipeTowerWallType::Rib {
                poly = self.out.rib(poly, l.z, self.scale, self.rot, self.height);
            }
            if flag(self.c, "wipe_tower_fillet_wall")
                && (self.wall_kind() == WipeTowerWallType::Rib || self.rot.shift as f64 <= EPSILON)
            {
                if self.wall_kind() == WipeTowerWallType::Rib {
                    poly = gaps::rounded(poly, scale)
                }
                let body = Polygon::new(
                    [[0., 0.], [width, 0.], [width, depth], [0., depth]]
                        .map(|[x, y]| Point::new(scale.scaled_f32(x), scale.scaled_f32(y)))
                        .to_vec(),
                );
                poly = union(&vec![poly, body]).remove(0);
            }
            let mut skip = vec![];
            if self.emitting && use_gap_wall(self.c) {
                let mut traversed = 0.;
                for change in &l.changes {
                    skip.push(self.entry(change, traversed, index == 0));
                    traversed += change.depth;
                }
            }
            let (poly, paths) = gaps::paths(poly, &skip, width, 2.5 * p, scale);
            if self.wall_kind() == WipeTowerWallType::Rib && index == 0 {
                let min = BoundingBox::from_points(&poly.points, false).min;
                self.out.rib_offset = [-scale.unscaled_f32(min.x), -scale.unscaled_f32(min.y)];
            }
            w.trace_wall(&paths, speed, self.c, self.tool, scale);
            poly
        };
        let closest = |poly: &Polygon, pos: Pos| {
            let origin = Point::new_scale(scale, pos[0] as f64, pos[1] as f64);
            poly.points.iter().enumerate().min_by_key(|(_, q)| (**q - origin).norm_squared() as i64).unwrap().0
        };
        let unscale_double = |p: Point| [scale.unscaled(p.x) as f32, scale.unscaled(p.y) as f32];
        if first {
            w.result.gcode.push_str("; WIPE_TOWER_BRIM_START\n");
            let brim = number(self.c, "prime_tower_brim_width") as f32;
            let brim = if brim < 0. { auto_brim(self.height) } else { brim };
            let loops = ((brim + spacing / 2.) / spacing) as usize;
            for _ in 0..loops {
                poly = offset_polygon(&poly, scale.scale(spacing as f64) as f32, Join::MITER).remove(0);
                let i = closest(&poly, w.pos);
                w.movement(unscale_double(poly.points[i]), 0., false);
                for j in 1..=poly.points.len() {
                    w.movement(unscale_double(poly.points[(i + j) % poly.points.len()]), 0., true);
                }
            }
            w.result.gcode.push_str("; WIPE_TOWER_BRIM_END\n");
            self.out.brim = loops as f32 * spacing;
            let bb = BoundingBox::from_points(&poly.points, false);
            self.out.bounds = [bb.min, bb.max].map(|p| [scale.unscaled(p.x), scale.unscaled(p.y)]);
        }
        let i = closest(&poly, w.pos);
        let prev = poly.points[(i + poly.points.len() - 1) % poly.points.len()];
        w.result.end = self.rot.apply(w.pos);
        w.result.wipe_path = vec![w.result.end, self.rot.apply(unscale_double(prev))];
        if (!self.skip || l.sum() > 0.001 || first) && !l.away {
            self.out.used[self.tool] += w.used;
            self.current_height += l.height;
        }
        w.result
    }
}
/// Type2 layer generation, including soluble interfaces and stabilizing walls.
pub fn generate(c: &DynamicConfig, scale: Scale, input: &[LayerPlan]) -> Result<Tower, &'static str> {
    generate_inner(c, scale, input, None)
}
fn generate_inner(
    c: &DynamicConfig,
    scale: Scale,
    input: &[LayerPlan],
    whole: Option<(&TowerRequest<'_>, &Priming)>,
) -> Result<Tower, &'static str> {
    let initial = whole.map_or(0, |(r, _)| r.first);
    let column = extruder(c, initial);
    let arriving = whole.map_or(0, |(r, _)| *r.filaments.last().unwrap());
    if resolve_type(c) != WipeTowerType::Type2 {
        return Err("unsupported tower or tool exchange mode");
    }
    let n = whole.map_or_else(|| wipe_volumes(c).len(), |(_, p)| p.used.len());
    if n == 0 {
        return Err("empty wipe matrix");
    }
    let out = Tower { used: vec![0.; n], rib_width: number(c, "wipe_tower_rib_width") as f32, ..Default::default() };
    let width = number(c, "prime_tower_width") as f32;
    let pw = float(c, "nozzle_diameter", n - 1) * 1.25;
    let extra = number(c, "wipe_tower_extra_flow");
    let area = (FRAC_PI_4 * at(c.floats("filament_diameter").unwrap_or_default(), 0, 1.75).powi(2)) as f32;
    let max = number(c, "wipe_tower_max_purge_speed") as f32 * 60.;
    let speed = |k, default| {
        let v = float(c, k, column);
        (if v == 0. { default } else { v }) * 60.
    };
    let normal = !smooth(c) && !flag(c, "enable_wrapping_detection");
    let skip = normal && flag(c, "wipe_tower_no_sparse_layers");
    let mut p = Planner {
        c,
        scale,
        pw,
        area,
        extra: (extra / 100.) as f32,
        spacing: (number(c, "wipe_tower_extra_spacing") / 100. * extra / 100.) as f32,
        first_speed: speed("initial_layer_speed", 30.),
        infill: speed("sparse_infill_speed", 80.).min(max),
        perimeter: speed("inner_wall_speed", 80.).min(max),
        travel: float(c, "travel_speed", column) * 60.,
        skip,
        flavor: choice(c, "gcode_flavor", GCodeFlavor::MarlinLegacy),
        rot: Rotation { width, ..Default::default() },
        emitting: false,
        last_temp: -1,
        previous: 0.,
        bed: match option(c, "printable_area") {
            Some(Value::Points(points)) => {
                Polygon::new(points.iter().map(|p| Point::new_scale(scale, p[0], p[1])).collect())
            }
            _ => Polygon::default(),
        },
        forward: whole.is_none_or(|(_, p)| p.forward),
        plate: whole.map_or(0, |(r, _)| r.plate),
        tool: arriving,
        height: 0.,
        current_height: 0.,
        out,
    };
    if width <= 3. * pw || pw <= 0. || p.spacing <= 0. || extra <= 0. || number(c, "wipe_tower_bridging") <= 0. {
        return Err("invalid tower dimensions");
    }
    let dedicated = c.int("wipe_tower_filament").unwrap_or(0);
    let property = |key, i| matches!(option(c,key),Some(Value::Bools(v)) if at(&v,i,0)!=0);
    let soluble = |i: usize| if dedicated > 0 { i + 1 != dedicated as usize } else { property("filament_soluble", i) };
    let wall = |i| !soluble(i) && (dedicated > 0 || !property("filament_is_support", i));
    let mut layers: Vec<Layer> = vec![];
    let mut tool = arriving;
    let mut caps = vec![];
    for (i, (h, row)) in input.iter().enumerate() {
        if *h <= 0. || cross_section(*h, pw) <= 0. {
            return Err("invalid layer height");
        }
        p.height = whole.map_or(p.height + h, |(r, _)| r.layers[i].z);
        let nozzle = extruder(c, tool);
        let cap = float(c, "max_layer_height", nozzle);
        caps.push(if cap > 0. { cap } else { 0.75 * float(c, "nozzle_diameter", nozzle) });
        let mut changes = vec![];
        for &(new, volume) in row {
            if new >= n {
                return Err("unknown tool");
            }
            if new != tool {
                changes.push(p.prepare(tool, new, volume, *h, i == 0));
                tool = new;
            }
        }
        let finish_after = changes
            .iter()
            .position(|x| wall(x.new))
            .or_else(|| (dedicated == 0 && changes.first().is_some_and(|x| !wall(x.old))).then_some(0));
        if let Some(prev) = layers.last_mut() {
            prev.next_soluble = changes.iter().any(|x| soluble(x.new) || soluble(x.old))
        }
        layers.push(Layer {
            finish_after,
            next_soluble: false,
            z: p.height,
            height: *h,
            changes,
            depth: 0.,
            away: false,
        });
    }
    if !layers.is_empty() {
        if normal && !skip && flag(c, "wipe_tower_sparse_layers_combination") {
            let mut heights = layers.iter().map(|l| l.height).collect::<Vec<_>>();
            let sparse = layers.iter().map(|l| l.changes.is_empty()).collect::<Vec<_>>();
            let away = combine(&mut heights, &sparse, &caps, 0);
            for (i, l) in layers.iter_mut().enumerate() {
                l.height = heights[i];
                l.away = away[i];
            }
        }
        p.plan(&mut layers);
        for _ in 0..5 {
            p.out.count = 0;
            p.previous = 0.;
            for (i, l) in layers.iter_mut().enumerate() {
                let mut traversed = 0.;
                if !l.changes.is_empty() && l.finish_after.is_none() {
                    p.finish(l, i);
                }
                for j in 0..l.changes.len() {
                    let change = &l.changes[j];
                    let arrival = l.arrival(change);
                    p.change(l, i, arrival, traversed);
                    traversed += arrival.depth;
                    let min = float(c, "filament_minimal_purge_on_wipe_tower", change.new);
                    if l.finish_after == Some(j) || change.volume < min {
                        let saved = if l.finish_after == Some(j) {
                            p.finish(l, i).extrusion_length()
                                * l.height
                                * (pw - l.height * (1. - std::f32::consts::PI / 4.))
                        } else {
                            0.
                        };
                        let x = &mut l.changes[j];
                        x.volume = min.max(x.total - saved);
                        x.depth = x.ram
                            + p.depth(
                                l.height,
                                x.volume - x.lead * l.height * (pw * p.extra - l.height * EDGE),
                                i == 0,
                            );
                    }
                }
                p.previous = l.sum();
            }
            p.plan(&mut layers);
        }
        if p.wall_kind() == WipeTowerWallType::Rib {
            let max = layers.iter().map(|l| l.depth).fold(0f32, f32::max);
            if max as f64 > EPSILON {
                p.rot.width = ((max * width).sqrt() / pw).ceil() * pw;
                for (i, l) in layers.iter_mut().enumerate() {
                    for x in &mut l.changes {
                        *x = p.prepare(x.old, x.new, x.volume, l.height, i == 0);
                    }
                }
                p.plan(&mut layers);
            }
            let min = limit_depth(p.height);
            if p.rot.depth as f64 + EPSILON < min as f64 {
                p.out.rib_length = min * std::f32::consts::SQRT_2;
            }
        }
        let width = p.rot.width;
        p.current_height = 0.;
        p.out.depth = p.rot.depth;
        let diag = (p.rot.depth * p.rot.depth + width * width).sqrt();
        p.out.rib_length = diag.max(p.out.rib_length.max(diag) + number(c, "wipe_tower_extra_rib_length") as f32);
        p.out.rib_width = p.out.rib_width.min(p.rot.depth.min(width) / 2.);
        p.out.used.fill(0.);
        p.emitting = true;
        p.last_temp = -1;
        p.out.history.push((0., p.out.used.clone()));
        p.out.count = 0;
        p.tool = layers.iter().flat_map(|l| &l.changes).next().map_or(arriving, |x| x.old);
        for (i, l) in layers.iter().enumerate() {
            if i > 0 {
                p.previous = layers[i - 1].sum()
            }
            p.rot.angle += 180.;
            if l.depth < p.rot.depth - pw {
                p.rot.shift = (p.rot.depth - l.depth - pw) / 2.;
            }
            let mut row = vec![];
            let mut traversed = 0.;
            let mut finish = l.finish_after.is_none().then(|| p.finish(l, i));
            for (j, x) in l.changes.iter().enumerate() {
                let x = l.arrival(x);
                let change = p.change(l, i, x, traversed);
                traversed += x.depth;
                if let Some(before) = finish.take() {
                    let mut merged = merge(before, change);
                    merged.force_travel = true;
                    row.push(merged);
                } else if l.finish_after == Some(j) {
                    row.push(merge(change, p.finish(l, i)))
                } else {
                    row.push(change)
                }
            }
            row.extend(finish);
            p.out.layers.push(row);
            p.out.history.push((l.z, p.out.used.clone()));
        }
    }
    p.out.width = p.rot.width;
    p.out.height = p.height;
    if let Some((r, prime)) = whole {
        if layers.is_empty() {
            p.out.used.clone_from(&prime.used);
            p.out.count = prime.changes.len();
            p.out.bounds = [[-0., -0.], [width as f64, 0.]];
        }
        if r.reaches_top || flag(c, "single_extruder_multi_material") {
            let z = if r.reaches_top && !layers.is_empty() {
                r.top + r.layer_height
            } else if r.reaches_top {
                r.prime_height as f64
            } else {
                r.top
            };
            let h = if r.reaches_top && layers.is_empty() { r.prime_height } else { r.layer_height as f32 };
            if layers.len() == 1 {
                p.out.count = 0;
            }
            p.out.final_purge = Some(p.unload_last(&layers, z as f32, h));
        }
    }
    p.out.depths.push((0., p.out.depth));
    for l in layers {
        if l.depth < p.out.depths.last().unwrap().1 - 0.001 {
            p.out.depths.push((l.z, l.depth));
        }
    }
    if p.out.depths.last().unwrap().0 < p.height - 0.001 {
        p.out.depths.push((p.height, 0.))
    }
    Ok(p.out)
}
impl Planner<'_> {
    fn wall_kind(&self) -> WipeTowerWallType {
        choice(self.c, "wipe_tower_wall_type", WipeTowerWallType::Rectangle)
    }
    fn cone(&self, l: &Layer, w: &mut Writer, speed: f32, first: bool, spacing: f32) -> Polygon {
        let width = self.rot.width;
        let depth = l.depth + self.pw;
        let angle = number(self.c, "wipe_tower_cone_angle") as f32;
        let (_, scale) = cone_base(width as f64, self.height as f64, self.rot.depth as f64, angle as f64);
        let z = if self.skip { self.current_height + l.height } else { l.z };
        let radius = (std::f32::consts::PI * (angle / 2.) / 180.).tan() as f64 * (self.height as f64 - z as f64);
        let mut pts = vec![[width, depth]];
        let alpha = (0.5 * depth as f64 / radius).asin();
        if !alpha.is_nan() && radius > 0.5 * depth as f64 + 0.01 {
            let mut a = alpha;
            while a < PI - alpha + 0.001 {
                pts.push([
                    (width as f64 / 2. + radius * a.cos() / scale) as f32,
                    (depth as f64 / 2. + radius * a.sin()) as f32,
                ]);
                a += (PI - 2. * alpha) / 40.;
            }
        }
        let upper = pts.len();
        pts.push([0., depth]);
        pts.push([0., 0.]);
        for i in (1..upper).rev() {
            pts.push([pts[i][0], depth - pts[i][1]])
        }
        pts.push([width, 0.]);
        let start = [0, upper, upper + 1, pts.len() - 1]
            .into_iter()
            .min_by(|&i, &j| {
                let sq = |i: usize| (pts[i][0] - w.pos[0]).powi(2) + (pts[i][1] - w.pos[1]).powi(2);
                sq(i).total_cmp(&sq(j))
            })
            .unwrap();
        let s = self.scale;
        let poly = Polygon::new(pts.iter().map(|p| Point::new_scale(s, p[0] as f64, p[1] as f64)).collect());
        let lines = if first && upper > 1 && width > 2. * spacing && self.rot.depth > 2. * spacing {
            let rect = Polygon::new([upper + 1, pts.len() - 1, 0, upper].map(|i| poly.points[i]).to_vec());
            cone_fill(s, &poly, &rect, spacing)
        } else {
            vec![]
        };
        let center = [width / 2., depth / 2.];
        w.movement(pts[start], 0., false);
        for j in 1..=pts.len() {
            let i = (start + j) % pts.len();
            w.movement(pts[i], speed, true);
            if !lines.is_empty() && (i == upper - 1 || i == pts.len() - 2) {
                let sign =
                    if (pts[i][1] - center[1]) as f64 * (s.unscaled(lines[0].points[0].y) - center[1] as f64) < 0. {
                        1.
                    } else {
                        -1.
                    };
                let transform = |p: Point| {
                    [
                        center[0] - sign * (s.unscaled(p.x) as f32 - center[0]),
                        center[1] - sign * (s.unscaled(p.y) as f32 - center[1]),
                    ]
                };
                for line in &lines {
                    w.movement(transform(line.points[0]), 0., false);
                    for &pt in &line.points {
                        w.movement(transform(pt), 0., true)
                    }
                }
                w.movement(pts[i], 0., false)
            }
        }
        poly
    }
}

impl Planner<'_> {
    /// Park next to the current layer for a temperature wait, keeping the nozzle on the bed.
    fn park(&self, l: &Layer, index: usize, pos: Pos) -> Option<Pos> {
        let width = self.rot.width;
        let depth = l.depth + self.pw;
        let (mut low, mut high) = (0f32, width);
        let s = self.scale;
        match self.wall_kind() {
            WipeTowerWallType::Rib => {
                let body = Polygon::new(
                    [[0., 0.], [width, 0.], [width, depth], [0., depth]]
                        .map(|[x, y]| Point::new_scale(s, x as f64, y as f64))
                        .to_vec(),
                );
                let bounds =
                    BoundingBox::from_points(&self.out.rib(body, l.z, self.scale, self.rot, self.height).points, false);
                low = low.min(s.unscaled_f32(bounds.min.x));
                high = high.max(s.unscaled_f32(bounds.max.x));
            }
            WipeTowerWallType::Cone => {
                let angle = number(self.c, "wipe_tower_cone_angle") as f32;
                let (_, factor) = cone_base(width as f64, self.height as f64, self.rot.depth as f64, angle as f64);
                let z = if self.skip { self.current_height + l.height } else { l.z };
                let r = (std::f32::consts::PI * (angle / 2.) / 180.).tan() as f64 * (self.height as f64 - z as f64);
                let d = depth as f64;
                if r > 0.5 * d + 0.01 {
                    let bulge = ((r * r - 0.25 * d * d).sqrt() / factor) as f32;
                    low = low.min(width / 2. - bulge);
                    high = high.max(width / 2. + bulge);
                }
            }
            _ => {}
        }
        if index == 0 {
            let brim = number(self.c, "prime_tower_brim_width") as f32;
            let brim = if brim < 0. { auto_brim(self.height) } else { brim };
            low -= brim;
            high += brim;
        }
        let left = pos[0] < width / 2.;
        let (near, limit, far) =
            if left { (low - 2., low - 0.5, high + 2.) } else { (high + 2., high + 0.5, low - 2.) };
        let angle = number(self.c, "wipe_tower_rotation_angle") as f32;
        let (sin, cos) = (std::f32::consts::PI * angle / 180.).sin_cos();
        let on_bed = |x| {
            let [a, b] = self.rot.apply([x, pos[1]]);
            let a = a + self.out.rib_offset[0];
            let b = b + self.out.rib_offset[1];
            let x = cos * a - sin * b + float(self.c, "wipe_tower_x", self.plate);
            let y = sin * a + cos * b + float(self.c, "wipe_tower_y", self.plate);
            self.bed.contains(Point::new_scale(s, x as f64, y as f64), true)
        };
        let x = if on_bed(near) {
            near
        } else if on_bed(limit) {
            let (mut on, mut off) = (limit, near);
            for _ in 0..8 {
                let mid = 0.5 * (on + off);
                if on_bed(mid) { on = mid } else { off = mid }
            }
            on
        } else if on_bed(far) {
            far
        } else {
            return None;
        };
        Some(self.rot.apply([x, pos[1]]))
    }
}

#[path = "bambu.rs"]
mod bambu;
pub use bambu::*;

fn cone_fill(scale: Scale, poly: &Polygon, rect: &Polygon, spacing: f32) -> Vec<Polyline> {
    use orca_fill::{Fill, FillParams, SurfaceFillOrder, SweepLayer};
    let delta = (-0.5 * spacing as f64 / scale.factor()) as f32;
    let contour = offset_ex(std::slice::from_ref(poly), delta, Join::MITER);
    let clip = offset_polygon(rect, delta, Join::MITER);
    let (Some(outer), Some(inner)) = (contour.first(), clip.first()) else { return vec![] };
    let areas = diff_ex(outer, inner);
    if areas.len() != 2 {
        return vec![];
    }
    let bottom = if areas[0].contour.points[0].y < areas[1].contour.points[0].y { &areas[0] } else { &areas[1] };
    let mut fill = Fill { spacing: spacing as f64, overlap: 0., loop_clipping: 0, scale };
    let params = FillParams {
        density: 1.,
        anchor_length: 1000.,
        anchor_length_max: 1000.,
        dont_sort: false,
        multiline: 1,
        order: SurfaceFillOrder::Default,
        dont_adjust: true,
        smooth_factor: 0.,
        resolution: 0.0125,
    };
    let sweep = SweepLayer {
        pattern: orca_config::enums::InfillPattern::MonotonicLine,
        angle: std::f32::consts::FRAC_PI_4,
        layer: 0,
        z: 0.,
        bounds: bottom.extents(),
        lattice_angles: [0.; 2],
        overhang_angle: 0.,
        link_max_length: 0,
        horizontal_move: 0.,
        symmetry_axis: None,
    };
    let mut lines = fill.rectilinear(bottom, params, sweep);
    if !lines.is_empty() && lines[0].points[0].x > lines.last().unwrap().points.last().unwrap().x {
        lines.reverse();
        for line in &mut lines {
            line.points.reverse()
        }
    }
    lines
}

impl Tower {
    fn rib(&self, body: Polygon, z: f32, s: Scale, rot: Rotation, height: f32) -> Polygon {
        let width = s.scaled_f32(self.rib_width) / 2;
        let point = |x: f32, y: f32| Point::new_scale(s, x as f64, y as f64);
        let (a, b) = (rot.width, rot.depth);
        let first = Line::new(point(0., 0.), point(a, b));
        let second = Line::new(point(a, 0.), point(0., b));
        let extra = (self.rib_length - (first.length() * s.factor()) as f32).max(0.) / 2.;
        let extension = s.scaled_f32((height - z).abs() / height * extra) as f32;
        let offset = Point::new(0, s.scaled_f32(rot.shift));
        let rectangle = |mut line: Line| {
            line.extend(extension as f64);
            let a = line.a - offset;
            let b = line.b - offset;
            let len = line.length();
            let dx = -((b.y - a.y) as f64 / len) * width as f64;
            let dy = (b.x - a.x) as f64 / len * width as f64;
            let shift = |p: Point, sign: f64| {
                Point::new((p.x as f64 + sign * dx).round() as i64, (p.y as f64 + sign * dy).round() as i64)
            };
            Polygon::new(vec![shift(a, 1.), shift(a, -1.), shift(b, -1.), shift(b, 1.)])
        };
        union(&vec![rectangle(first), rectangle(second), body]).remove(0)
    }
}

impl Writer {
    fn trace_wall(&mut self, paths: &[Vec<Point>], speed: f32, c: &DynamicConfig, tool: usize, scale: Scale) {
        let unscale = |p: Point| [scale.unscaled_f32(p.x), scale.unscaled_f32(p.y)];
        let segments =
            paths.iter().flat_map(|path| path.windows(2)).map(|s| (unscale(s[0]), unscale(s[1]))).collect::<Vec<_>>();
        if let Some((i, _)) = segments.iter().enumerate().min_by(|(_, a), (_, b)| {
            let sq = |q: Pos| (q[0] - self.pos[0]).powi(2) + (q[1] - self.pos[1]).powi(2);
            sq(a.0).total_cmp(&sq(b.0))
        }) {
            self.movement(segments[i].0, 0., false);
            for &(a, b) in segments[i..].iter().chain(&segments[..i]) {
                if distance(a, self.pos) as f64 > EPSILON {
                    let retract = float(c, "retraction_length", tool);
                    let rate = float(c, "retraction_speed", tool) * 60.;
                    self.load(-retract, rate);
                    self.movement(a, 600., false);
                    self.load(retract, rate);
                }
                self.movement(b, speed, true)
            }
        }
    }
}

impl Planner<'_> {
    fn unload_last(&mut self, layers: &[Layer], z: f32, height: f32) -> ToolChangeResult {
        let l = Layer { z, height, changes: vec![], away: false, depth: 0., next_soluble: false, finish_after: None };
        let half = self.pw / 2.;
        let mut w = self.writer(&l, [half, half], false);
        let mut e = self.exchange(self.tool);
        let marlin = matches!(self.flavor, GCodeFlavor::MarlinLegacy | GCodeFlavor::MarlinFirmware);
        w.result.gcode.push_str(";--------------------\n; CP TOOLCHANGE START\n");
        if marlin {
            w.result.gcode.push_str("M220 B\n");
        }
        w.result.gcode.push_str("M220 S100\n");
        e.current(&mut w, 750);
        let (line, step, _, _, ram) = e.ramming();
        w.result.unretract_on_arrival = ram;
        if let Some(last) = layers.last() {
            w.result.contact = flag(self.c, "enable_tower_interface_features") && last.sum() > 0.001;
            let mut depth = 0.;
            for x in &last.changes {
                if x.old == self.tool {
                    if !e.single && use_gap_wall(self.c) {
                        e.ram_depth = x.ram;
                    } else if ram && layers.len() > 2 {
                        let spacing = (number(self.c, "wipe_tower_extra_spacing") / 100.) as f32;
                        if depth + x.ram - (line * step * spacing / spacing - self.pw) / 2.
                            > self.previous + self.pw + half
                        {
                            e.lead = x.lead;
                        }
                    }
                    break;
                }
                depth += x.depth;
            }
        }
        let temp = match option(self.c, "nozzle_temperature") {
            Some(Value::Ints(v)) => at(&v, self.tool, 0),
            _ => 0,
        };
        let dy = if layers.len() == 1 { self.extra } else { self.spacing } * self.pw;
        e.unload(
            &mut w,
            [half, half + (self.rot.width - self.pw), half],
            dy,
            self.extra,
            [temp; 2],
            &mut self.last_temp,
        );
        e.current(&mut w, 550);
        if marlin {
            w.result.gcode.push_str("M220 R\n");
        }
        w.feedrate(self.travel);
        if self.flavor != GCodeFlavor::Klipper {
            w.result.gcode.push_str(e.sync);
        }
        w.result.gcode.push_str("G92 E0\n; CP TOOLCHANGE END\n;------------------\n\n\n");
        self.out.used[self.tool] += w.used;
        w.result.end = self.rot.apply(w.pos);
        w.result
    }
}

pub(crate) fn type_two(r: &TowerRequest<'_>) -> Result<TowerData, &'static str> {
    let c = r.config;
    let n = c.strings("filament_colour").map_or_else(|| wipe_volumes(c).len(), <[String]>::len);
    let raw = c.floats("flush_volumes_matrix").unwrap_or_default();
    if n == 0 || raw.len() < n * n || r.filaments.is_empty() {
        return Err("missing purge matrix or tools");
    }
    let matrix = raw[..n * n]
        .chunks_exact(n)
        .map(|row| {
            row.iter()
                .map(|&v| {
                    if v > 0. && (!flag(c, "purge_in_prime_tower") || !flag(c, "single_extruder_multi_material")) {
                        number(c, "prime_volume") as f32
                    } else {
                        v as f32
                    }
                })
                .collect()
        })
        .collect::<Vec<_>>();
    let prime = prime_matrix(c, r.prime_height, r.filaments, r.first, &matrix)?;
    let input = r
        .layers
        .iter()
        .map(|l| (l.height, l.changes.iter().filter(|x| x.old != x.new).map(|x| (x.new, x.wipe)).collect()))
        .collect::<Vec<_>>();
    let t = generate_inner(c, r.scale, &input, Some((r, &prime)))?;
    Ok(TowerData {
        priming: prime.changes,
        layers: t.layers,
        used: t.used,
        changes: t.count,
        width: t.width,
        height: t.height,
        depth: t.depth,
        brim: t.brim,
        rib_width: t.rib_width,
        rib_length: t.rib_length,
        rib_offset: t.rib_offset,
        bounds: t.bounds,
        depths: t.depths,
        final_purge: t.final_purge,
        ..Default::default()
    })
}

pub(crate) fn rounded_section(poly: Polygon, s: Scale) -> Polygon {
    gaps::rounded(poly, s)
}
