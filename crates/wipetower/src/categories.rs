//! WipeTower::generate_wipe_tower_blocks. A block has one material
//! compatibility category and carries its own infill and contact history.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Normal,
    Solid,
    Contact,
    Above,
}
pub(super) struct Band {
    pub category: i32,
    pub start: f32,
    pub depth: Vec<f32>,
    pub kind: Vec<Kind>,
    pub previous: f32,
}
pub(super) struct Layout {
    pub bands: Vec<Band>,
    pub wall: usize,
    active: Option<usize>,
    pub gaps: Vec<Vec<Pos>>,
}
pub(super) fn category(c: &DynamicConfig, id: usize) -> i32 {
    c.ints("filament_adhesiveness_category").and_then(|v| v.get(id)).copied().unwrap_or(0)
}
impl Layout {
    pub fn new(plan: &Spacing<'_>, input: &[BambuLayer], initial: usize, width: f32) -> Self {
        let (c, pw) = (plan.c, plan.pw);
        let n = input.len();
        let mut bands: Vec<Band> = vec![];
        let mut old = initial;
        let mut used = vec![];
        let mut tools = BTreeMap::new();
        let mut counts = BTreeMap::new();
        for (i, (h, row)) in input.iter().enumerate() {
            let mut ids = BTreeSet::from([old]);
            let mut current: Vec<(i32, f32)> = vec![];
            let c = plan.on(i);
            for &(id, v, _) in row {
                ids.insert(id);
                let mut add = |cat: i32, d: f32| match current.iter_mut().find(|x| x.0 == cat) {
                    Some(entry) => entry.1 += d,
                    None => current.push((cat, d)),
                };
                let (ram, wipe) = plan.parts(i, width, *h, old, id, v);
                if nozzle(c, old) != nozzle(c, id) {
                    add(category(c, old), ram);
                }
                add(category(c, id), wipe);
                old = id;
            }
            let cats = ids.iter().map(|&id| category(c, id)).collect::<BTreeSet<_>>();
            for cat in &cats {
                *counts.entry(*cat).or_insert(0) += 1;
            }
            for id in ids {
                *tools.entry(id).or_insert(0) += 1;
            }
            used.push(cats);
            // libstdc++ traverses the small unordered_map in reverse insertion order.
            for (cat, d) in current.into_iter().rev() {
                let k = bands.iter().position(|b| b.category == cat).unwrap_or_else(|| {
                    bands.push(Band {
                        category: cat,
                        start: 0.,
                        depth: vec![0.; n],
                        kind: vec![Kind::Normal; n],
                        previous: 0.,
                    });
                    bands.len() - 1
                });
                bands[k].depth[i] = d;
            }
        }
        let category_id = *counts.iter().min_by_key(|(_, n)| std::cmp::Reverse(**n)).unwrap().0;
        let wall = *tools
            .iter()
            .filter(|(id, _)| category(c, **id) == category_id)
            .min_by_key(|(_, n)| std::cmp::Reverse(**n))
            .unwrap()
            .0;
        for b in &mut bands {
            let raw = b.depth.clone();
            for i in (1..n).rev() {
                b.depth[i - 1] = b.depth[i - 1].max(b.depth[i]);
            }
            if flag(c, "prime_tower_enable_framework") {
                let d = b.depth[0];
                b.depth.fill(d);
            }
            let present = |i: usize| used[i].contains(&b.category);
            for (i, &actual) in raw.iter().enumerate() {
                if actual < b.depth[i] - pw && (i + 1..n.min(i + 5)).any(|j| present(i) != present(j)) {
                    b.kind[i] = Kind::Solid;
                }
                if i > 0 {
                    if present(i) != present(i - 1) {
                        b.kind[i] = Kind::Contact;
                    } else if b.kind[i - 1] == Kind::Contact {
                        b.kind[i] = Kind::Above;
                    }
                }
            }
        }
        Self { bands, wall, active: None, gaps: vec![vec![]; n] }
    }
    pub fn depth(&self) -> f32 {
        self.bands.iter().map(|b| b.depth[0]).fold(0., |a, b| a + b)
    }
    pub fn prepare(&mut self, b: &mut Block<'_>, input: &[BambuLayer], heights: &[f32]) {
        let p = b.pw;
        let mut start = p;
        for band in &mut self.bands {
            band.start = start;
            for d in &mut band.depth {
                *d *= b.spacing;
            }
            start += band.depth[0];
        }
        if !flag(b.c, "prime_tower_skip_points") {
            return;
        }
        let interface = flag(b.c, "enable_tower_interface_features");
        let mut old = b.tool;
        for (i, (h, row)) in input.iter().enumerate() {
            (b.index, b.z) = (i, heights[i]);
            b.c = b.plan.on(i);
            let mut y = self.bands.iter().map(|a| a.start).collect::<Vec<_>>();
            let x = if matches!(i % 4, 1 | 2) { b.width } else { 0. };
            let mut add = |at: f32, contact: bool| {
                self.gaps[i].push([x, at]);
                if contact && interface {
                    for j in i.saturating_sub(3)..=i {
                        self.gaps[j].push([x, at]);
                    }
                }
            };
            for &(id, v, _) in row {
                let band = |f| self.bands.iter().position(|a| a.category == category(b.c, f)).unwrap();
                let k = band(id);
                let room = b.room(*h, old, id, v);
                if nozzle(b.c, old) != nozzle(b.c, id) && b.finishes(old) {
                    y[band(old)] += room.ram;
                }
                old = id;
                let d = room.wipe;
                add(
                    if i % 2 == 1 { y[k] + d - b.spacing * b.plan.wipe[id] } else { y[k] },
                    self.bands[k].kind[i] == Kind::Contact,
                );
                y[k] += d;
            }
            for (a, at) in self.bands.iter().zip(y) {
                if interface && a.kind[i] == Kind::Contact && at == a.start && a.depth[i] > p + EPSILON as f32 {
                    let lines = ((a.depth[i] - p + 0.25 * p) / p) as i32;
                    add(if i % 2 == 1 { at + p * lines as f32 } else { at }, true);
                }
            }
        }
    }
}
impl Block<'_> {
    pub(super) fn dense_fill(&mut self, band: &Band, bottom: f32, current: usize) -> ToolChangeResult {
        let p = self.pw;
        let i = self.index;
        let kind = band.kind[i];
        let top = bottom + (band.start + band.depth[i] - bottom - p);
        let rows = ((top - bottom + 0.25 * p) / p + 1.) as usize;
        let right = p + (self.width - 2. * p);
        self.forward = matches!(i % 4, 0 | 3);
        let mut x = if self.forward { p } else { right };
        let y = if i % 2 == 1 { bottom + p * (rows - 1) as f32 } else { bottom };
        let contact = kind == Kind::Contact && flag(self.c, "enable_tower_interface_features");
        let pre = contact && (bottom - band.start).abs() < EPSILON as f32;
        let saved = self.tool;
        self.tool = current;
        if pre {
            x = self.pre_extrusion(x);
        }
        self.tool = saved;
        let mut w = self.writer([x, y], false);
        let speed = if matches!(kind, Kind::Contact | Kind::Above) {
            1200.
        } else if i == self.first {
            self.speed
        } else {
            self.max.min(60. * w.speed_limit / w.flow)
        };
        if i > 1 && band.kind[i - 1] == Kind::Normal && self.h < 0.2 {
            w.flow = cross_section(0.2, p) / self.area;
            w.result.layer_height = 0.2;
            w.result.gcode = format!("; LAYER_HEIGHT: 0.200000\n; FEATURE: Prime tower\n; LINE_WIDTH: {p:.6}\n");
        }
        writeln!(
            w.result.gcode,
            "; WIPE_TOWER_START\n;--------------------\n; CP EMPTY GRID START\n; layer #{}",
            i + 2
        )
        .unwrap();
        let temp = |key| match option(self.c, key) {
            Some(Value::Ints(v)) => at(&v, current, 0),
            _ => 0,
        };
        let normal = temp("nozzle_temperature");
        let heat = match temp("filament_tower_interface_print_temp") {
            -1 => temp("nozzle_temperature_range_high"),
            v => v,
        };
        if pre {
            if heat != normal {
                writeln!(
                    w.result.gcode,
                    "M109 T{} S{heat} N0",
                    at(self.c.ints("physical_extruder_map").unwrap_or_default(), head(self.c, current) as usize, 0)
                )
                .unwrap();
            }
            w.load(float(self.c, "filament_tower_interface_pre_extrusion_length", current) + 2., 100.);
        }
        for j in 0..rows {
            w.movement([if self.forward { right } else { p }, w.pos[1]], speed, true);
            if j + 1 == rows {
                w.result.wipe_path =
                    vec![w.rot.apply(w.pos), w.rot.apply([if self.forward { p } else { right }, w.pos[1]])];
                break;
            }
            self.forward = !self.forward;
            w.movement([w.pos[0], w.pos[1] + if i % 2 == 1 { -p } else { p }], speed, true);
        }
        if contact && normal != heat {
            self.temperature(&mut w, current, normal);
        }
        w.result.gcode.push_str("; CP EMPTY GRID END\n;------------------\n\n\n\n\n\n\n; WIPE_TOWER_END\n");
        w.result.end = w.rot.apply(w.pos);
        w.result.layer_height = self.h;
        w.result
    }
}
impl Layout {
    pub fn emit(
        &mut self,
        b: &mut Block<'_>,
        row: &[(usize, f32, f32)],
        standalone: Option<ToolChangeResult>,
        away: bool,
    ) {
        let i = b.index;
        let p = b.pw;
        let first = b.tool;
        if let Some(k) = self.active {
            b.previous_fill = self.bands[k].previous;
        } else {
            b.bridge_end = 0.;
        }
        let cat = |id| category(b.c, id);
        let selected = if row.is_empty() {
            first
        } else if (first == self.wall && b.finishes(first)) || row.iter().any(|x| x.0 == self.wall) {
            self.wall
        } else if cat(first) == cat(self.wall) && b.finishes(first) {
            first
        } else {
            row.iter().find(|x| cat(x.0) == cat(self.wall)).unwrap_or(&row[0]).0
        };
        let mut results = vec![];
        if row.is_empty() && self.bands.iter().all(|a| a.kind[i] == Kind::Normal) {
            for a in &mut self.bands {
                a.previous = a.start;
                let h = a.depth[i] - 2. * p;
                if b.multi && h > 0.001 {
                    b.boxes.push((a.start + p, a.start + p + h));
                }
            }
            results.push(b.finish(p, true, true, false));
            b.boxes.clear();
        } else {
            let mut perimeter = (selected == first).then(|| b.finish(p, true, false, false));
            let mut after = None;
            let mut bottoms = self.bands.iter().map(|a| a.start).collect::<Vec<_>>();
            let mut last = vec![None; self.bands.len()];
            let mut rammed = last.clone();
            for (j, &(id, v, purge)) in row.iter().enumerate() {
                let k = self.bands.iter().position(|a| a.category == cat(id)).unwrap();
                let a = &self.bands[k];
                let room = b.room(b.h, b.tool, id, v);
                let from = self.bands.iter().position(|a| a.category == cat(b.tool));
                if let Some(from) = from.filter(|_| nozzle(b.c, b.tool) != nozzle(b.c, id)) {
                    let a = &self.bands[from];
                    b.previous_fill = a.previous;
                    b.bridge_end = a.start + a.depth[0] - p;
                    let depth = b.change_nozzle(id, bottoms[from], &room, a.kind[i] == Kind::Contact);
                    bottoms[from] += depth;
                    if depth > 0. {
                        rammed[from] = Some(b.tool);
                    }
                } else {
                    b.change_nozzle(id, 0., &Room { ram_lines: 0, ..room }, false);
                }
                self.active = Some(k);
                b.contact = a.kind[i] == Kind::Contact;
                b.previous_fill = a.previous;
                b.bridge_end = a.start + a.depth[0] - p;
                results.push(b.change(id, v, purge, bottoms[k], room.wipe));
                bottoms[k] += room.wipe;
                last[k] = Some(id);
                if j + 1 < row.len() {
                    b.forward = !b.forward;
                }
                if id == selected && (j != 0 || selected != first) {
                    after = Some(j);
                    perimeter = Some(b.finish(p, true, false, false));
                }
            }
            let mut wall = perimeter.unwrap();
            let current = b.tool;
            let depth = b.depth;
            for (k, a) in self.bands.iter_mut().enumerate() {
                let bottom = bottoms[k];
                a.previous = a.start + a.depth[0];
                if bottom + EPSILON as f32 >= a.start + a.depth[i] - p {
                    continue;
                }
                let tool = last[k].or(rammed[k]).unwrap_or(if cat(first) == a.category { first } else { selected });
                if !b.finishes(tool) {
                    continue;
                }
                b.tool = tool;
                let mut fill = if a.kind[i] == Kind::Normal {
                    a.previous = bottom;
                    b.depth = a.start + a.depth[i] - p;
                    b.finish(bottom, false, true, false)
                } else {
                    b.dense_fill(a, bottom, current)
                };
                // `construct_block_tcr` leaves this out.
                fill.nozzle = NozzleChange { extruder_change: true, ..Default::default() };
                if let Some(item) = results.iter_mut().find(|x| x.new_tool == tool) {
                    *item = merge_result(std::mem::take(item), fill, b.max);
                } else if let Some(item) = results.iter_mut().find(|x| x.initial_tool == tool) {
                    *item = merge_result(fill, std::mem::take(item), b.max);
                } else {
                    wall = merge_result(wall, fill, b.max);
                }
            }
            b.depth = depth;
            b.tool = current;
            if results.is_empty() {
                results.push(wall);
            } else if wall.gcode.lines().any(|l| !l.is_empty() && !l.starts_with(';')) {
                let item = &mut results[after.unwrap_or(0)];
                let t = std::mem::take(item);
                *item = if after.is_some() { merge_result(t, wall, b.max) } else { merge_result(wall, t, b.max) };
            }
        }
        if let Some(t) = standalone {
            results.insert(0, t);
        }
        for t in &mut results {
            t.combined_away = away;
        }
        b.out.result.layers.push(results);
    }
}
