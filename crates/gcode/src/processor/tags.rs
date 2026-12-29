use super::*;

#[derive(Default)]
pub(super) struct Tags {
    pub rack: nozzle::Rack,
    pub seam: Option<[f32; 3]>,
    pub skippable: bool,
    pub skip_delays: bool,
    pub measure: bool,
    pub virtual_flush: bool,
    pub tower: bool,
    pub config: bool,
    pub pending: Option<usize>,
    pub counter: u8,
    pub default_color: usize,
    pub colors: Vec<u8>,
    pub temps: Vec<f32>,
    pub tool: Option<usize>,
    pub loaded: bool,
    pub last: std::collections::BTreeMap<usize, usize>,
    /// The tool of the last T command, also one that the file has no filament for.
    pub selected: Option<usize>,
    pub remaining: std::collections::BTreeMap<usize, f32>,
}
#[derive(Debug)]
pub struct CustomCode {
    pub z: f64,
    pub kind: MoveType,
    pub tool: usize,
    pub color: String,
}
impl GCodeProcessor {
    pub(super) fn tag(&mut self, text: &str) {
        let b = self.bbl;
        if self.status.unknown_file
            && ["WIDTH:", "HEIGHT:", " LINE_WIDTH: ", " LAYER_HEIGHT: "].iter().any(|key| text.starts_with(key))
        {
            return;
        }
        let tag = |a, bbl| if b { bbl } else { a };
        if let Some(name) = text.strip_prefix(tag("TYPE:", " FEATURE: ")) {
            self.result.filament.finish_role(self.current.tool as usize, self.current.role);
            self.current.role = Role::from_name(name);
            self.status.prepare = self.current.role == Role::Custom && self.status.g1 == 0;
        } else if text.starts_with(" start printing object") {
            self.current.object_label_id =
                text.split_once(':').and_then(|(_, s)| s.split_whitespace().next()?.parse().ok());
        } else if text.starts_with(" stop printing object") {
            self.current.object_label_id = None;
        } else if text.starts_with(" Z_HEIGHT:") || self.config.belt_printer && text.starts_with("Z:") {
            self.current.print_z =
                text.split_once(':').and_then(|(_, s)| s.split_whitespace().next()?.parse().ok()).unwrap_or(0.);
        } else if text.starts_with(tag("WIPE_START", " WIPE_START")) {
            self.status.wiping = true;
        } else if text.starts_with(tag("WIPE_END", " WIPE_END")) {
            self.status.wiping = false;
        } else if let Some(h) = text.strip_prefix(tag("HEIGHT:", " LAYER_HEIGHT: ")) {
            if let Ok(v) = h.parse() {
                self.status.forced_height = v;
            }
        } else if let Some(w) = text.strip_prefix(tag("WIDTH:", " LINE_WIDTH: ")) {
            if let Ok(v) = w.parse() {
                self.status.forced_width = v;
            }
        } else if text == tag("LAYER_CHANGE", " CHANGE_LAYER") {
            self.status.layer += 1;
        } else if text.starts_with(" CONFIG_BLOCK_START") {
            self.tags.config = true;
        } else if text.starts_with(" CONFIG_BLOCK_END") {
            self.tags.config = false;
        } else if !self.tags.config
            && let Some(a) = text.strip_prefix(" belt_slice_rotation_angle = ")
        {
            self.result.belt_tilt = a.trim().parse::<f32>().unwrap_or(0.).abs();
        } else if text.starts_with(" WIPE_TOWER_START") {
            self.tags.tower = true;
        } else if text.starts_with(" WIPE_TOWER_END") {
            self.tags.tower = false;
            self.result.filament.finish_tower(self.current.tool as usize);
        } else if text.starts_with(" SKIPPABLE_START") {
            self.tags.skippable = true;
        } else if text.starts_with(" SKIPPABLE_END") {
            self.tags.skippable = false;
            self.status.skip = SkipType::None;
        } else if self.tags.skippable
            && let Some(s) = text.strip_prefix(" SKIPTYPE: ")
        {
            self.status.skip = match s {
                "timelapse" => SkipType::Timelapse,
                "head_wrap_detect" => SkipType::HeadWrapDetect,
                _ => SkipType::Other,
            };
        } else if text.starts_with(" FLUSH_START") {
            self.status.flushing = true;
        } else if text.starts_with(" FLUSH_END") {
            self.status.flushing = false;
        } else if text.starts_with(" VFLUSH_START") {
            self.tags.virtual_flush = true;
        } else if text.starts_with(" VFLUSH_END") {
            self.tags.virtual_flush = false;
        } else if text == " MACHINE_END_GCODE_START" {
            self.tags.skip_delays = true;
        } else if text.starts_with(" EXTERNAL_PURGE") {
            if let Some(v) = text
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .find_map(|x| x.contains('.').then(|| x.parse::<f32>().ok()).flatten())
            {
                let i = self.current.tool as usize;
                let r = self.result.filament.usage.diameters[i] * 0.5;
                self.result.filament.flush(i, std::f32::consts::PI * (r * r) * v);
            }
        } else if self.config.manual_filament_change
            && let Some(t) = text.strip_prefix(" MANUAL_TOOL_CHANGE T")
        {
            self.process_tool(t, None);
        } else if text.starts_with(tag("COLOR_CHANGE", " COLOR_CHANGE")) {
            let mut parts = text.split(',').filter(|x| !x.is_empty()).skip(1);
            let id = if let Some(t) = parts.next().and_then(|x| x.strip_prefix('T')) {
                let Ok(v) = t.parse::<u8>() else { return };
                v as usize
            } else {
                0
            };
            let colors = ["#0B2C7A", "#1C8891", "#AAF200", "#F5CE0A", "#D16830", "#942616"];
            let color = if let Some(s) = parts.next() {
                if s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
                    s
                } else {
                    colors[0]
                }
            } else {
                let c = colors[self.tags.default_color];
                self.tags.default_color = (self.tags.default_color + 1) % 6;
                c
            };
            let n = self.tags.colors.len();
            if let Some(slot) = self.tags.colors.get_mut(id) {
                *slot = (n as u8).wrapping_add(self.tags.counter);
            }
            self.tags.counter = (self.tags.counter + 1) % 255;
            if id == self.current.tool as usize {
                self.current.color = self.tags.colors[id];
                self.custom(MoveType::ColorChange, color);
                self.result.filament.finish_color();
            }
        } else if text == tag("PAUSE_PRINT", " PAUSE_PRINTING") {
            self.custom(MoveType::PausePrint, "");
        } else if text == tag("CUSTOM_GCODE", " CUSTOM_GCODE") {
            self.custom(MoveType::CustomGCode, "");
        }
    }
    fn custom(&mut self, kind: MoveType, color: &str) {
        self.store(kind);
        self.tags.pending = Some(self.result.moves.len() - 1);
        self.result.custom.push(CustomCode {
            kind,
            z: self.pos.end[2],
            tool: self.current.tool as usize + 1,
            color: color.into(),
        });
        if kind != MoveType::CustomGCode {
            for m in &mut self.machines {
                if m.enabled {
                    m.stops.push((self.status.g1, 0.));
                }
            }
            self.synchronize(0., MoveType::Noop);
            for (i, m) in self.machines.iter_mut().enumerate() {
                if m.enabled && m.custom_time != 0. {
                    self.result.custom_times[i].push((kind, std::mem::take(&mut m.custom_time)));
                }
            }
        }
    }
    pub(super) fn seam(&mut self, kind: MoveType) {
        let mut point = self.result.moves.last().unwrap().position;
        let offset = self.preview_offset();
        point[0] -= offset[0] as f32;
        point[0] -= self.plate_offset[0] as f32;
        point[1] -= offset[1] as f32;
        point[1] -= self.plate_offset[1] as f32;
        if kind == MoveType::Extrude && self.current.role == Role::ExternalPerimeter {
            if self
                .tags
                .seam
                .is_none_or(|p| (self.config.spiral_mode || self.config.has_scarf_joint_seam) && point[2] > p[2])
            {
                self.tags.seam = Some(point);
            }
        } else if !(kind == MoveType::Extrude && self.current.role == Role::OverhangPerimeter)
            && let Some(p) = self.tags.seam.take()
        {
            let [x, y, z]: [f32; 3] = std::array::from_fn(|i| point[i] - p[i]);
            if x * x + (y * y + z * z) < 0.0625 {
                let saved = self.pos.end;
                for i in 0..3 {
                    let offset = if i == 2 { self.config.z_offset as f32 } else { 0. };
                    self.pos.end[i] = (0.5 * (point[i] + p[i]) + offset) as f64;
                }
                self.store(MoveType::Seam);
                for (i, &v) in saved[..3].iter().enumerate() {
                    self.pos.end[i] = v as f32 as f64;
                }
            }
        }
    }
    pub(super) fn extruder(&self) -> usize {
        (*get_at(&self.config.filament_map, self.current.tool as usize) - 1).max(0) as usize
    }
    pub(super) fn tool(&mut self, text: &str) {
        let Ok(id) = text[..text.bytes().take_while(u8::is_ascii_digit).count()].parse::<usize>() else { return };
        if self.status.unknown_file || id >= self.tags.colors.len() || id >= 255 || self.tags.tool == Some(id) {
            return;
        }
        let old = self.extruder();
        let prev = self.current.tool as usize;
        let first = self.tags.tool.is_none();
        if !first {
            self.tags.last.insert(old, prev);
            self.result.filament.finish_volumes(prev);
            self.tags.remaining.insert(old, *get_at(&self.config.nozzle_volume, old) as f32);
        }
        self.result.filament.recent_change = true;
        self.tags.tool = Some(id);
        self.current.tool = id as u8;
        let next = self.extruder();
        self.status.previous_tool = self.tags.last.get(&next).copied().unwrap_or(0);
        self.status.remaining = self.tags.remaining.get(&next).copied().unwrap_or(0.);
        let mut time = 0.;
        if self.tags.last.get(&next) != Some(&id) {
            if self.tags.last.contains_key(&next) {
                self.result.filament.usage.filament_changes += 1;
                if self.tags.loaded {
                    time = self.config.machine_unload_filament_time as f32;
                    self.result.unload_time += time;
                }
            }
            self.tags.loaded = true;
            let load = self.config.machine_load_filament_time as f32;
            time += load;
            self.result.load_time += load;
        }
        if !first && old != next {
            self.result.extruder_changes += 1;
            let t = self.config.machine_tool_change_time as f32;
            self.result.change_time += t;
            time += t;
        }
        self.store_tool_change(id, time);
    }
    pub(super) fn process_tool(&mut self, text: &str, nozzle: Option<f32>) {
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        if let Some(id) = text[..digits].parse().ok().filter(|&id| id < 255) {
            self.tags.selected = Some(id);
        }
        self.select_tool(text, nozzle);
    }
    /// The temperature of a filament, which it keeps until its tool is selected.
    pub(super) fn heat(&mut self, id: i32, temperature: f32) {
        if let Some(temp) = usize::try_from(id).ok().and_then(|id| self.tags.temps.get_mut(id)) {
            *temp = temperature;
            if id == i32::from(self.current.tool) {
                self.current.temperature = temperature;
            }
        }
    }
    pub(super) fn store_tool_change(&mut self, id: usize, time: f32) {
        self.current.color = self.tags.colors[id];
        self.current.temperature = self.tags.temps[id];
        self.store(MoveType::ToolChange);
        for m in &mut self.machines {
            if m.enabled {
                m.blocks.push(TimeBlock {
                    move_id: self.result.moves.len() - 1,
                    kind: MoveType::ToolChange,
                    skip: self.status.skip,
                    layer_id: self.status.layer.max(1),
                    line_id: self.status.g1,
                    prepare: self.status.prepare,
                    ..Default::default()
                });
            }
        }
        self.synchronize(time, MoveType::ToolChange);
    }
}
