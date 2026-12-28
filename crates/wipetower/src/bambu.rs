//! WipeTower.cpp, Bambu block planning and generation.
use super::*;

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
    scale: Scale,
    width: f32,
    pw: f32,
    area: f32,
    max: f32,
    speed: f32,
    gap: f32,
    spacing: f32,
    forward: bool,
    tool: usize,
    index: usize,
    z: f32,
    h: f32,
    depth: f32,
    shift: f32,
    previous_fill: f32,
    height: f32,
    rib: bool,
    skip: Vec<Pos>,
    brim: f32,
    out: BambuTower,
}
fn merge_result(mut a: ToolChangeResult, b: ToolChangeResult, speed: f32) -> ToolChangeResult {
    if distance(a.end, b.start) > EPSILON as f32 && !b.tool_change {
        writeln!(a.gcode, "G1 X{:.3} Y{:.3} F{speed:.6}", b.start[0], b.start[1]).unwrap()
    }
    a.gcode.push_str(&b.gcode);
    a.extrusions.extend(b.extrusions);
    a.end = b.end;
    a.wipe_path = b.wipe_path;
    a.new_tool = b.new_tool;
    a.contact |= b.contact;
    if !a.tool_change && b.tool_change {
        a.tool_change = true;
        a.change_start = b.change_start
    }
    a.purge_volume += b.purge_volume;
    a
}
impl Block<'_> {
    fn bridge(&self, y: f32) -> bool {
        self.h < 0.2 && self.index > 1 && y > self.previous_fill && y < self.out.result.depth - self.pw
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
                nozzle: NozzleChange { extruder_change: true, ..Default::default() },
                ..Default::default()
            },
        }
    }
    fn change(&mut self, new: usize, volume: f32, purge: f32, bottom: f32, depth: f32) -> ToolChangeResult {
        let old = self.tool;
        self.tool = new;
        let p = self.pw;
        let first = self.index == 0;
        let span = self.width - 2. * p;
        let right = p + span;
        let length = if first { depth / p * span } else { volume / cross_section(self.h, p) };
        let from_top = self.index % 2 == 1;
        self.forward = (self.index + 3) % 4 >= 2;
        let y = bottom + if from_top { (length / span).trunc() * (self.spacing * self.gap) } else { 0. };
        let mut w = self.writer([if self.forward { p } else { right }, y], true);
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
        writeln!(w.result.gcode, "; CP_TOOLCHANGE_WIPE CT0 FL{}", u8::from(first)).unwrap();
        if first {
            writeln!(w.result.gcode, "; LINE_WIDTH: {p:.6}").unwrap()
        }
        let speed = if first { self.speed } else { self.max };
        let dy = if first { p } else { self.spacing * self.gap };
        let mut left = length;
        let speeds = [0.33 * speed, 0.375 * speed, 0.458 * speed, 0.875 * speed, speed.min(0.875 * speed + 50.)];
        for j in 0.. {
            let bridge = self.bridge(w.pos[1]);
            if bridge {
                self.set_flow(&mut w, 0.2)
            }
            if j == 0 && flag(self.c, "prime_tower_skip_points") {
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
            if j == 0 && !first && float(self.c, "filament_cooling_before_tower", new) > EPSILON as f32 {
                let temp = at(self.c.ints("nozzle_temperature").unwrap_or_default(), new, 200);
                writeln!(w.result.gcode, "M400\nM104 T0 S{temp} N0").unwrap()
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
        w.feedrate(float(self.c, "travel_speed", 0) * 60.);
        if !klipper {
            w.result.gcode.push_str("G4 S0\n")
        }
        w.result.gcode.push_str("G92 E0\n; CP TOOLCHANGE END\n;------------------\n\n\n");
        w.result
    }
    fn finish(&mut self, bottom: f32, wall: bool, fill: bool) -> ToolChangeResult {
        let p = self.pw;
        let right = p + (self.width - 2. * p);
        let top = if wall { bottom + (self.depth - 2. * p) } else { bottom + (p + self.depth - bottom - p) };
        let start = [if self.forward { right } else { p }, top];
        let mut w = self.writer(start, false);
        let first = self.index == 0;
        let speed = if first { self.speed } else { self.max.min(60. * w.speed_limit / w.flow) };
        w.result.gcode.push_str("; WIPE_TOWER_START\n");
        let mut target = [0., 0.];
        if fill {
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
                target = corners[(k + 1) % 4];
            } else if top - bottom > 0.001 {
                if self.bridge(bottom) {
                    self.set_flow(&mut w, 0.2)
                }
                w.movement(corners[if self.forward { 1 } else { 0 }], 0., false);
                w.movement(corners[if self.forward { 0 } else { 1 }], 0., true);
                if self.bridge(bottom) {
                    self.set_flow(&mut w, self.h)
                }
                target = corners[usize::from(self.forward)];
            }
            let dy = top - bottom - p;
            if dy > p {
                let left = p + 2. * p;
                let r = right - 2. * p;
                w.movement([left, bottom], 0., false);
                writeln!(w.result.gcode, ";--------------------\n; CP EMPTY GRID START\n; layer #{}", self.index + 2)
                    .unwrap();
                if first {
                    let mut y = bottom + p;
                    let n = (dy / p) as i32;
                    let spacing = (dy - p) / (n - 1) as f32;
                    for j in 0..n {
                        w.movement([w.pos[0], y], speed, true);
                        w.movement([if j % 2 == 0 { r + p } else { left - p }, y], 0., true);
                        y += spacing;
                    }
                    w.movement([w.pos[0], top], 0., true);
                    target = [0., 0.];
                } else {
                    w.movement([left, top], speed, true);
                    let n = 1 + ((r - left) / 10.) as i32;
                    let dx = (r - left) / n as f32;
                    for j in 1..=n {
                        let x = left + dx * j as f32;
                        w.movement([x, w.pos[1]], 0., false);
                        w.movement([x, if j % 2 == 1 { bottom } else { top }], 0., true);
                    }
                    target = [left + dx * n as f32, if n % 2 == 1 { top } else { bottom }];
                }
                w.result.gcode.push_str("; CP EMPTY GRID END\n;------------------\n\n\n\n\n\n\n");
            }
        }
        if wall {
            let s = self.scale;
            let spacing = self.spacing * p;
            let up = ((((self.depth + p - p) as f64 - EPSILON) as f32 / spacing).ceil() * spacing + p)
                .min(self.out.result.depth);
            let lower = ((((-p) as f64 + EPSILON) as f32 / spacing).floor() * spacing + p).max(-self.shift);
            let mut poly = Polygon::new(
                [[0., lower], [self.width, lower], [self.width, up], [0., up]]
                    .map(|[x, y]| Point::new(s.scaled_f32(x), s.scaled_f32(y)))
                    .to_vec(),
            );
            let body = poly.clone();
            if self.rib {
                poly = self.out.result.rib(poly, self.z, s, w.rot, self.height);
            }
            if flag(self.c, "wipe_tower_fillet_wall") && (self.rib || self.shift as f64 <= EPSILON) {
                if self.rib {
                    poly = gaps::rounded(poly, s)
                }
                poly = union(&vec![poly, body]).remove(0)
            }
            let (mut poly, mut lines) = gaps::paths(poly, &self.skip, self.width, 2.5 * p, s);
            let mut paths = vec![];
            let width = self.brim;
            let step = p - self.h * EDGE;
            let mut loops = ((width + step / 2.) / step) as usize;
            if !first {
                loops = if self.depth + p == self.out.result.depth {
                    loops.min((3. / step) as usize).saturating_sub(self.index)
                } else {
                    0
                }
            }
            if first && loops > 0 {
                self.out.result.brim = loops as f32 * step + step / 2.
            }
            let xy = |p: Point| [s.unscaled_f32(p.x), s.unscaled_f32(p.y)];
            for j in 0..=loops {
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
                for points in &mut lines {
                    let mut line = Polyline::new(std::mem::take(points));
                    if j > 0 {
                        line.simplify(s.scale(0.001))
                    }
                    line.simplify(s.scale(0.1));
                    *points = line.points;
                }
                if first && j == 0 {
                    // get_extents merges line bounds, ignoring later zero-area boxes.
                    let mut boxes = lines.iter().map(|points| BoundingBox::from_points(points, false));
                    let mut extent = boxes.next().unwrap_or_default();
                    for bbox in boxes {
                        extent.merge_box(bbox)
                    }
                    let min = extent.min;
                    self.out.result.rib_offset = [-s.unscaled_f32(min.x), -s.unscaled_f32(min.y)]
                }
                w.trace_wall(&lines, speed, self.c, self.tool, s);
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
        if !wall {
            w.result.wipe_path = vec![w.result.end, w.rot.apply(target)];
        }
        w.result
    }
}
/// Generate a Type1 tower with a single adhesion block and linear wall segments.
pub fn generate_bambu(c: &DynamicConfig, scale: Scale, input: &[BambuLayer]) -> Result<BambuTower, &'static str> {
    let diam = c.floats("filament_diameter").unwrap_or_default();
    let n = diam.len();
    let width = number(c, "prime_tower_width") as f32;
    let pw = float(c, "nozzle_diameter", 0) * 1.25;
    let area = (FRAC_PI_4 * at(diam, 0, 1.75).powi(2)) as f32;
    let max = number(c, "wipe_tower_max_purge_speed") as f32 * 60.;
    let speed = max.min(float(c, "initial_layer_speed", 0) * 60.);
    let gap = pw + ((number(c, "prime_tower_infill_gap") as f32 / 100.) - 1.) * pw;
    let result = Tower { used: vec![0.; n], rib_width: number(c, "wipe_tower_rib_width") as f32, ..Default::default() };
    let mut out = BambuTower { result, width, walls: vec![] };
    if input.is_empty() {
        return Ok(out);
    }
    if n == 0 || width <= 2. * pw || pw <= 0. || gap <= 0. {
        return Err("invalid tower dimensions or filament count");
    }
    let rib = choice(c, "wipe_tower_wall_type", WipeTowerWallType::Rectangle) == WipeTowerWallType::Rib;
    let width = if rib {
        let max_depth = input
            .iter()
            .map(|(h, row)| {
                row.iter().map(|&(_, v, _)| (v / cross_section(*h, pw) / (width - 2. * pw)).ceil() * gap).sum::<f32>()
            })
            .fold(0f32, f32::max);
        (((max_depth + pw) * width).sqrt() / pw).ceil() * pw
    } else {
        width
    };
    out.width = width;
    let raw = |v: f32, h: f32| (v / cross_section(h, pw) / (width - 2. * pw)).ceil() * gap;
    let mut depths = vec![];
    let mut freq = vec![0; n];
    let mut tool = 0;
    let mut height = 0.;
    for (h, row) in input {
        if *h <= 0. {
            return Err("invalid layer height");
        }
        height += h;
        let mut used = vec![false; n];
        used[tool] = true;
        let mut d = 0.;
        for &(new, v, _) in row {
            if new >= n || v < 0. {
                return Err("invalid filament change");
            }
            used[new] = true;
            tool = new;
            d += raw(v, *h);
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
    let spacing = if !rib && d > 0. { (limit_depth(height) / d).max(1.) } else { 1. };
    let total = if d > 0. { d * spacing + pw } else { 0. };
    out.result.depth = total;
    let diag = (total * total + width * width).sqrt();
    let min_length = if rib && d < limit_depth(height) { limit_depth(height) * std::f32::consts::SQRT_2 } else { 0. };
    out.result.rib_length = diag.max(diag.max(min_length) + number(c, "wipe_tower_extra_rib_length") as f32);
    out.result.rib_width = out.result.rib_width.min(total.min(width) / 2.);
    let mut b = Block {
        c,
        scale,
        width,
        pw,
        area,
        max,
        speed,
        gap,
        spacing,
        forward: true,
        tool: 0,
        index: 0,
        z: 0.,
        h: 0.,
        depth: 0.,
        shift: 0.,
        previous_fill: 0.,
        height,
        rib,
        skip: vec![],
        brim: {
            let v = number(c, "prime_tower_brim_width") as f32;
            if v < 0. { auto_brim(height) } else { v }
        },
        out,
    };
    for (i, ((h, row), depth)) in input.iter().zip(depths).enumerate() {
        b.z += h;
        b.h = *h;
        b.index = i;
        b.depth = depth * spacing;
        if b.depth < pw {
            continue;
        }
        if b.depth < total - pw {
            let dy = spacing * pw;
            b.shift = ((total - b.depth) / 2. / dy).round() * dy
        }
        b.skip.clear();
        if flag(c, "prime_tower_skip_points") {
            let mut y = pw;
            for &(_, v, _) in row {
                let dy = raw(v, *h) * spacing;
                let x = if matches!(i % 4, 1 | 2) { width } else { 0. };
                b.skip.push([x, if i % 2 == 1 { y + dy - spacing * gap } else { y }]);
                y += dy;
            }
        }
        if row.is_empty() {
            b.previous_fill = pw;
            let t = b.finish(pw, true, true);
            b.out.result.layers.push(vec![t]);
            continue;
        }
        let mut after = None;
        let selected = if row.iter().any(|r| r.0 == wall) { wall } else { b.tool };
        let mut perimeter = (selected == b.tool).then(|| b.finish(pw, true, false));
        let mut changes = vec![];
        let mut bottom = pw;
        for (j, &(new, v, purge)) in row.iter().enumerate() {
            let dy = raw(v, *h) * spacing;
            changes.push(b.change(new, v, purge, bottom, dy));
            bottom += dy;
            if j + 1 < row.len() {
                b.forward = !b.forward
            }
            if new == selected {
                after = Some(j);
                perimeter = Some(b.finish(pw, true, false))
            }
        }
        if bottom + (EPSILON as f32) < b.depth {
            let fill = b.finish(bottom, false, true);
            b.previous_fill = bottom;
            let last = changes.pop().unwrap();
            changes.push(merge_result(last, fill, max))
        } else {
            b.previous_fill = total
        }
        let k = after.unwrap_or(0);
        let t = std::mem::take(&mut changes[k]);
        let p = perimeter.unwrap();
        changes[k] = if after.is_some() { merge_result(t, p, max) } else { merge_result(p, t, max) };
        b.out.result.layers.push(changes);
    }
    Ok(b.out)
}
