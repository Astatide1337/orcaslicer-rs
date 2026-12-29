//! GCode/GCodeProcessor.cpp
mod validate;
pub use validate::{PrintCheck, PrintLimits};
mod arc;
mod exclusion;
pub use exclusion::{ExclusionHit, PositionState};
mod heater;
mod nozzle;
pub use nozzle::NozzleGroup;
mod export;
mod file;
pub use export::{ExportValues, short_time, time_dhms};
mod results;
pub use results::{MassLocator, ObjectMass, PreviewSettings, SettingsIds, SliceWarning, Sum};
mod tags;
pub use tags::CustomCode;
type SavedState = ([f64; 4], [f64; 4], bool, bool, f32, [bool; 3], [bool; 3]);
mod commands;
mod planner;
pub use planner::{SpeedMove, TimeBlock, TimeMachine};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoveType {
    #[default]
    Noop,
    Retract,
    Unretract,
    Seam,
    ToolChange,
    ColorChange,
    PausePrint,
    CustomGCode,
    Travel,
    Wipe,
    Extrude,
}
impl MoveType {
    fn has_speed(self) -> bool {
        matches!(self, Self::Travel | Self::Wipe | Self::Extrude)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkipType {
    Timelapse,
    HeadWrapDetect,
    Other,
    #[default]
    None,
}
#[derive(Clone, Copy, Debug)]
pub struct MoveVertex {
    pub gcode_id: u32,
    pub kind: MoveType,
    pub role: Role,
    pub tool: u8,
    pub color: u8,
    pub position: [f32; 3],
    pub delta_e: f32,
    pub feedrate: f32,
    pub actual_feedrate: f32,
    pub width: f32,
    pub height: f32,
    pub mm3_per_mm: f32,
    pub travel_dist: f32,
    pub fan_speed: f32,
    pub temperature: f32,
    pub pressure_advance: f32,
    pub acceleration: f32,
    pub jerk: f32,
    pub time: [f32; 2],
    pub layer_duration: f32,
    pub layer_id: u32,
    pub internal_only: bool,
    pub object_label_id: Option<i32>,
    pub print_z: f32,
}
#[derive(Default)]
pub struct ProcessorResult {
    pub settings: PreviewSettings,
    pub belt_z_origin: f32,
    pub position: PositionState,
    pub exclusion_checked: bool,
    pub exclusion_hit: Option<ExclusionHit>,
    pub nozzle_group: Option<NozzleGroup>,
    pub filename: std::path::PathBuf,
    pub lines_ends: Vec<usize>,
    pub plate_mass: ObjectMass,
    pub object_masses: Vec<ObjectMass>,
    pub body_masses: Vec<ObjectMass>,
    pub support_masses: Vec<ObjectMass>,
    pub warnings: Vec<SliceWarning>,
    /// Critical warnings sent to the CLI callback during final G-code processing.
    pub postprocess_warnings: Vec<String>,
    pub flush_changes: u32,
    pub seam_gap: f32,
    pub seam_scarf: f32,
    pub belt_tilt: f32,
    pub custom: Vec<CustomCode>,
    pub custom_times: [Vec<(MoveType, f32)>; 2],
    pub load_time: f32,
    pub unload_time: f32,
    pub change_time: f32,
    pub extruder_changes: u32,
    pub moves: Vec<MoveVertex>,
    pub skippable_time: [f32; 3],
    pub filament: Filaments,
    pub travel_moves: u32,
    pub initial_layer_time: f32,
    pub times: [f64; 2],
    pub prepare: [f32; 2],
}
mod material;
mod motion;
use crate::{AXES, Axis, EPSILON, GCodeLine};
pub use material::Filaments;
use motion::{ArcChord, Limits};
use orca_config::{
    enums::{GCodeFlavor::Klipper, WipeTowerType},
    option::get_at,
    static_config::PrintConfig,
};
use orca_toolpath::ExtrusionRole as Role;
use std::f64::consts::PI;

impl Default for MoveVertex {
    fn default() -> Self {
        Self {
            gcode_id: 0,
            kind: MoveType::Noop,
            role: Role::None,
            tool: 0,
            color: 0,
            position: [0.; 3],
            delta_e: 0.,
            feedrate: 0.,
            actual_feedrate: 0.,
            width: 0.,
            height: 0.,
            mm3_per_mm: 0.,
            travel_dist: 0.,
            fan_speed: 0.,
            temperature: 0.,
            pressure_advance: 0.,
            acceleration: 0.,
            jerk: 0.,
            time: [0.; 2],
            layer_duration: 0.,
            layer_id: 0,
            internal_only: false,
            object_label_id: None,
            print_z: 0.,
        }
    }
}
#[derive(Default)]
struct Position {
    known: [bool; 3],
    origin_known: [bool; 3],
    homing: bool,
    start: [f64; 4],
    end: [f64; 4],
    origin: [f64; 4],
    relative: bool,
    relative_e: bool,
    inches: bool,
}
impl Position {
    fn scale(&self) -> f32 {
        if self.inches { 25.4 } else { 1. }
    }
    fn absolute(&self, i: usize, x: f64) -> f64 {
        let base = if self.relative || (i == 3 && self.relative_e) { self.start[i] } else { self.origin[i] };
        base + x * self.scale() as f64
    }
    fn delta(&self) -> [f64; 4] {
        std::array::from_fn(|i| self.end[i] - self.start[i])
    }
}
#[derive(Default)]
struct Status {
    unknown_file: bool,
    file_offsets_by_filament: bool,
    homing_delay: bool,
    bed: i32,
    cached_rate: Option<f32>,
    saved: std::collections::HashMap<String, SavedState>,
    line: u32,
    g1: u32,
    layer: u32,
    last_z: f32,
    forced_height: f32,
    forced_width: f32,
    wiping: bool,
    flushing: bool,
    prepare: bool,
    skip: SkipType,
    previous_tool: usize,
    remaining: f32,
}
pub struct GCodeProcessor {
    exclusion: exclusion::Checker,
    pub mass_locator: Option<MassLocator>,
    pub plate_offset: [f64; 2],
    pub support_traditional_timelapse: bool,
    pub timelapse_warning: u8,
    belt: orca_geometry::Transformation,
    config: PrintConfig,
    pub result: ProcessorResult,
    pub machines: [TimeMachine; 2],
    limits: [Limits; 2],
    pos: Position,
    status: Status,
    current: MoveVertex,
    track: bool,
    tags: tags::Tags,
    bbl: bool,
}
impl GCodeProcessor {
    pub fn new(config: PrintConfig) -> Self {
        let bbl = config.printer_model.starts_with("Bambu Lab");
        Self::with_printer(config, bbl)
    }
    pub fn with_printer(config: PrintConfig, bbl: bool) -> Self {
        let mut result = ProcessorResult { settings: PreviewSettings::new(&config), ..Default::default() };
        result.moves.push(MoveVertex::default());
        let s = &mut result.filament.usage;
        for (i, &d) in config.filament_diameter.iter().enumerate() {
            s.diameters.push(d as f32);
            s.densities.push(*get_at(&config.filament_density, i) as f32);
            s.costs.push(*get_at(&config.filament_cost, i) as f32);
        }
        let track = !bbl
            && config.single_extruder_multi_material
            && s.diameters.len() > 1
            && config.enable_prime_tower
            && config.wipe_tower_type == WipeTowerType::Type2
            && config.enable_filament_ramming;
        let mut machines = [TimeMachine::default(), TimeMachine::default()];
        machines[0].enabled = true;
        for m in &mut machines {
            m.klipper = config.gcode_flavor == Klipper;
        }
        Self {
            exclusion: Default::default(),
            mass_locator: None,
            plate_offset: [0.; 2],
            support_traditional_timelapse: true,
            timelapse_warning: 0,
            belt: crate::kinematics::MachineFrameTransform::model_frame(&config),
            limits: std::array::from_fn(|i| Limits::new(&config, i)),
            tags: tags::Tags {
                colors: (0..config.filament_diameter.len()).map(|i| i as u8).collect(),
                temps: vec![0.; config.filament_diameter.len()],
                ..Default::default()
            },
            config,
            result,
            machines,
            pos: Position { origin_known: [true; 3], ..Default::default() },
            status: Status::default(),
            current: MoveVertex::default(),
            track,
            bbl,
        }
    }
    pub fn process_buffer(&mut self, text: &str) {
        for raw in text.lines() {
            self.process_line(raw);
        }
    }
    // Commands have uppercase and lowercase registrations. Axis parsing is
    // case sensitive, so normalize only the command token.
    fn parse_command(raw: &str) -> GCodeLine<'_> {
        let mut line = GCodeLine::parse(raw);
        let cmd = line.cmd();
        if cmd.as_bytes().first().is_some_and(u8::is_ascii_lowercase) && !cmd.bytes().any(|c| c.is_ascii_uppercase()) {
            let start = raw.len() - raw.trim_start_matches([' ', '\t']).len();
            let end = start + cmd.len();
            line.raw.to_mut()[start..end].make_ascii_uppercase();
        }
        line
    }
    fn process_line(&mut self, raw: &str) {
        self.status.line += 1;
        self.pos.start = self.pos.end;
        if let Some(comment) = raw.trim_start().strip_prefix(';') {
            if comment.starts_with(['V', 'v']) {
                self.command(&Self::parse_command(comment));
            } else {
                self.tag(comment);
            }
            return;
        }
        let line = Self::parse_command(raw);
        match line.cmd() {
            "G2" | "G3" => self.arc(&line, line.cmd() == "G2"),
            "G0" | "G1" => {
                let read = |a| {
                    line.has(a).then(|| {
                        if self.config.gcode_flavor == Klipper { line.precise_value(a) } else { line.value(a) as f64 }
                    })
                };
                self.linear(std::array::from_fn(|i| read(AXES[i])), read(Axis::F), None, None);
            }
            "G20" => self.pos.inches = true,
            "G21" => self.pos.inches = false,
            "G90" => self.pos.relative = false,
            "G91" => self.pos.relative = true,
            "M82" => self.pos.relative_e = false,
            "M83" => self.pos.relative_e = true,
            "G92" => {
                let mut any = false;
                for (i, &a) in AXES[..4].iter().enumerate() {
                    if line.has(a) {
                        any = true;
                        let v = (line.value(a) * self.pos.scale()) as f64;
                        if i == 3 {
                            self.pos.end[i] = v
                        } else {
                            self.pos.origin_known[i] = self.pos.known[i];
                            self.pos.origin[i] = self.pos.end[i] - v;
                            if i == 2 && self.result.belt_tilt != 0. {
                                self.result.belt_z_origin = self.pos.origin[i] as f32;
                            }
                        }
                    }
                }
                if !line.has(Axis::E) {
                    self.synchronize(0., MoveType::Noop);
                }
                if !any && !line.has_unknown_axis() {
                    self.pos.origin_known = self.pos.known;
                    self.pos.origin = self.pos.end;
                }
            }
            _ => self.command(&line),
        }
    }
    fn linear(&mut self, axes: [Option<f64>; 4], rate: Option<f64>, remaining: Option<u32>, arc: Option<ArcChord>) {
        self.status.g1 = self.status.g1.wrapping_add(1);
        let known = self.pos.known;
        for (i, x) in axes.into_iter().enumerate() {
            if let Some(x) = x {
                if remaining.is_none() && !self.pos.relative && i < 3 {
                    self.pos.known[i] = self.pos.origin_known[i];
                }
                self.pos.end[i] = self.pos.absolute(i, x);
            }
        }
        if let Some(f) = rate {
            self.current.feedrate = (f * (1f32 / 60.) as f64) as f32;
        }
        let d = self.pos.delta();
        let [x, y, z, e] = d;
        if d.iter().all(|v| *v as f32 == 0.) {
            return;
        }
        let kind = if self.status.wiping {
            MoveType::Wipe
        } else if e < 0. && x == 0. && y == 0. && z == 0. {
            MoveType::Retract
        } else if e > 0. && (x != 0. || y != 0.) {
            MoveType::Extrude
        } else if e > 0. && z == 0. {
            MoveType::Unretract
        } else {
            MoveType::Travel
        };
        let length = (x * x + y * y + z * z).sqrt() as f32;
        if self.result.exclusion_checked {
            self.check_motion(kind, known);
        }
        self.current.travel_dist = length;
        let id = self.current.tool as usize;
        let f = &mut self.result.filament;
        let diameter = f.usage.diameters[id];
        let r = 0.5 * diameter;
        let area = std::f32::consts::PI * (r * r);
        let volume = area as f64 * e;
        let accounted = if self.track {
            if !self.status.flushing && e != 0. {
                f.track(
                    volume,
                    id,
                    area as f64 * self.config.parking_pos_retraction as f32 as f64,
                    area as f64 * self.config.extra_loading_move as f32 as f64,
                )
            } else {
                0.
            }
        } else if kind == MoveType::Extrude {
            volume
        } else {
            0.
        };
        if accounted > 0. {
            f.increase(accounted, self.current.role);
        }
        if kind == MoveType::Extrude {
            let v = &mut self.current;
            v.mm3_per_mm = volume as f32 / length;
            if self.status.forced_height > 0. {
                v.height = self.status.forced_height;
            } else if remaining.is_none() && self.pos.end[2] > self.status.last_z as f64 + EPSILON {
                v.height = (self.pos.end[2] - self.status.last_z as f64) as f32;
            }
            if v.height == 0. {
                v.height = 0.2;
            }
            if self.pos.end[2] == 0. {
                self.pos.end[2] = v.height as f64;
            }
            if remaining.is_none() {
                self.status.last_z = self.pos.end[2] as f32;
            }
            if let Some(i) = self.tags.pending.take() {
                let pos = self.result.moves.last().unwrap().position;
                let mut m = self.result.moves.remove(i);
                m.position = pos;
                m.height = v.height;
                self.result.moves.push(m);
                self.result.custom.last_mut().unwrap().z = pos[2] as f64;
                for machine in &mut self.machines {
                    for b in &mut machine.blocks {
                        if b.move_id > i {
                            b.move_id -= 1;
                        }
                    }
                }
            }
            v.width = if self.status.forced_width > 0. {
                self.status.forced_width
            } else {
                let width = |r: f32| e * (PI * (r * r) as f64) as f32 as f64 / (length * v.height) as f64;
                match v.role {
                    Role::ExternalPerimeter => width(1.05 * r) as f32,
                    Role::BridgeInfill | Role::InternalBridgeInfill | Role::None => {
                        (diameter as f64 * (e / length as f64).sqrt()) as f32
                    }
                    _ => (width(r) + ((1. - 0.25 * PI) as f32 * v.height) as f64) as f32,
                }
            };
            if v.width == 0. {
                v.width = 0.4;
            }
            v.width = v.width.min(2f32.max(4. * v.height));
        } else if kind == MoveType::Unretract && self.status.flushing {
            let volume = volume as f32;
            let prev = self.status.remaining.min(volume);
            f.flush(self.status.previous_tool, prev);
            f.flush(id, volume - prev);
            self.status.remaining -= prev;
        }
        for (m, l) in self.machines.iter_mut().zip(&mut self.limits) {
            if !m.enabled {
                continue;
            }
            let b = TimeBlock {
                kind,
                skip: self.status.skip,
                move_id: self.result.moves.len(),
                line_id: self.status.g1,
                remaining: remaining.unwrap_or(0),
                layer_id: self.status.layer.max(1),
                distance: if length > 0. { ((x * x + y * y + z * z) as f32).sqrt() } else { e.abs() as f32 },
                prepare: self.status.prepare,
                ..Default::default()
            };
            l.enqueue(m, b, d, self.current.feedrate, arc);
        }
        let m = &self.machines[0];
        if if m.klipper { m.junction_flush <= 0. } else { m.blocks.len() > 256 } {
            self.calculate_time(64, 0., MoveType::Noop, false);
        }
        self.seam(kind);
        if kind == MoveType::Extrude {
            self.add_mass(id, volume as f32);
        }
        self.store(kind);
    }
    // GCodeProcessor.cpp apply_config(DynamicPrintConfig): opened files without
    // single-extruder multi-material use one offset per filament, zero-padded.
    // New exports instead map the filament through the physical extruder.
    fn preview_offset(&self) -> [f64; 2] {
        if self.status.file_offsets_by_filament {
            self.config.extruder_offset.get(self.current.tool as usize).copied().unwrap_or_default()
        } else {
            *get_at(&self.config.extruder_offset, self.extruder())
        }
    }
    fn store(&mut self, kind: MoveType) {
        let d = self.pos.delta();
        let offset = self.preview_offset();
        let v = &mut self.current;
        v.kind = kind;
        (v.acceleration, v.jerk) = self.limits[0].preview(kind, d);
        if kind != MoveType::Seam {
            v.gcode_id = self.status.line
                + u32::from(matches!(kind, MoveType::ColorChange | MoveType::PausePrint | MoveType::CustomGCode));
        }
        if kind == MoveType::Travel {
            self.result.travel_moves += 1;
            self.result.filament.usage.travel_distance += v.travel_dist;
        }
        let [x, y, z, _] = self.pos.end;
        let z = if self.status.prepare && self.result.belt_tilt == 0. {
            self.config.initial_layer_print_height.abs() as f32
        } else {
            (z - self.config.z_offset as f32 as f64) as f32
        };
        v.position = [
            (x + self.plate_offset[0]) as f32 + offset[0] as f32,
            (y + self.plate_offset[1]) as f32 + offset[1] as f32,
            z,
        ];
        v.delta_e = d[3] as f32;
        v.layer_duration = self.status.layer as f32;
        v.layer_id = self.status.layer.saturating_sub(1);
        self.result.moves.push(*v);
    }
    fn synchronize(&mut self, dt: f32, kind: MoveType) {
        self.calculate_time(0, dt, kind, false);
        for m in &mut self.machines {
            if m.klipper {
                m.junction_flush = if m.requested_accel_to_decel >= 0. { 2. } else { 1. };
                m.priming = true;
            }
        }
    }
    fn calculate_time(&mut self, keep: usize, dt: f32, kind: MoveType, finish: bool) {
        for (i, m) in self.machines.iter_mut().enumerate() {
            m.calculate_time(&mut self.result, i, keep, dt, kind, finish);
        }
        let moves = &mut self.result.moves;
        let speeds = &mut self.machines[0].speed_moves;
        // Virtual moves can reuse an earlier vertex after a partial planner flush.
        let mut last = None;
        speeds.retain(|v| {
            if v.move_id >= moves.len() || last.is_some_and(|i| v.move_id <= i) {
                return false;
            }
            if v.interpolated.is_none() {
                last = Some(v.move_id);
            }
            true
        });
        let extra = speeds.iter().filter(|v| v.interpolated.is_some()).count();
        if let Some(i) = &mut self.tags.pending {
            *i += speeds.iter().filter(|v| v.move_id < *i && v.interpolated.is_some()).count();
        }
        let mut read = moves.len();
        moves.resize(read + extra, MoveVertex::default());
        let mut write = moves.len();
        for v in speeds.drain(..).rev() {
            if let Some(mut m) = v.interpolated {
                m.internal_only = true;
                m.time = [0.; 2];
                write -= 1;
                moves[write] = m;
            } else {
                moves[v.move_id].actual_feedrate = v.feedrate;
                if let Some(next) = moves.get_mut(v.move_id + 1)
                    && next.kind == MoveType::Seam
                {
                    next.actual_feedrate = v.feedrate;
                }
                while read > v.move_id {
                    read -= 1;
                    write -= 1;
                    moves[write] = moves[read];
                }
            }
        }
        for m in &mut self.machines {
            for b in &mut m.blocks {
                b.move_id += extra;
            }
        }
    }
    pub fn finalize(mut self) -> ProcessorResult {
        self.finish();
        self.result
    }
    fn finish(&mut self) {
        self.result.position = self.current_position();
        for v in &mut self.result.moves {
            if v.kind == MoveType::Wipe {
                v.width = 0.05;
                v.height = 0.05;
            }
        }
        self.calculate_time(0, 0., MoveType::Noop, true);
        self.result.filament.finish(self.current.tool as usize, self.current.role);
        self.finish_results();
        self.result.initial_layer_time = self.machines[0].first_layer_time;
        for (i, m) in self.machines.iter().enumerate() {
            if !self.result.custom_times[i].is_empty() && m.custom_time != 0. {
                self.result.custom_times[i].push((MoveType::ColorChange, m.custom_time));
            }
            self.result.times[i] = m.time;
            self.result.prepare[i] = m.prepare_time;
        }
        self.result.filament.usage.time = self.result.times[0];
        self.result.filament.usage.prepare_time = self.result.prepare[0];
    }
}
pub mod scan;
