//! GCodeWriter.cpp
use super::{EPSILON, Extruders, emit_axis, kinematics::MachineKinematics, quantize};
use orca_config::{
    cxx::format_g,
    enums::GCodeFlavor::{self, *},
    static_config::PrintConfig,
};
use std::{
    f64::consts::{PI, TAU},
    fmt::Write,
};

pub struct GCodeWriter {
    last_accel: [u32; 2],
    last_jerk: f64,
    pending: f64,
    lift_type: LiftType,
    pub first_layer: bool,
    pub position_clear: bool,
    pub force_normal_lift: bool,
    pub first_layer_test: Option<Box<dyn Fn([f64; 3]) -> bool + Send + Sync>>,
    pub scale: orca_geometry::Scale,
    pub tools: Extruders,
    pub kinematics: MachineKinematics,
    pub position: [f64; 3],
    pub offset: [f64; 2],
    pub lifted: f64,
    pub current_speed: f64,
    pub bbl: bool,
    pub full_gcode_comment: bool,
    pub force_standard_precision: bool,
    pub start_label: String,
    pub end_label: String,
    ids: Vec<usize>,
    current: Option<usize>,
    /// The filament in each extruder.
    loaded: std::collections::BTreeMap<usize, usize>,
    bed: (i32, bool),
}

fn comment(out: &mut String, s: &str) {
    if !s.is_empty() {
        out.push_str(" ; ");
        out.push_str(s);
    }
}

impl GCodeWriter {
    pub fn new(config: PrintConfig, mut ids: Vec<usize>) -> Self {
        ids.sort_unstable();
        Self {
            last_accel: [0; 2],
            last_jerk: 0.,
            pending: 0.,
            lift_type: LiftType::Normal,
            first_layer: true,
            position_clear: false,
            force_normal_lift: false,
            first_layer_test: None,
            scale: Default::default(),
            tools: Extruders::new(config, ids.last().map_or(0, |i| i + 1)),
            kinematics: Default::default(),
            position: [0.; 3],
            offset: [0.; 2],
            lifted: 0.,
            current_speed: 3600.,
            bbl: false,
            full_gcode_comment: true,
            force_standard_precision: false,
            start_label: String::new(),
            end_label: String::new(),
            ids,
            current: None,
            loaded: Default::default(),
            bed: (0, true),
        }
    }
    fn note<'a>(&self, s: &'a str) -> &'a str {
        if self.full_gcode_comment { s } else { "" }
    }
    pub fn config(&self) -> &PrintConfig {
        &self.tools.config
    }
    fn flavor(&self) -> GCodeFlavor {
        self.config().gcode_flavor
    }
    pub fn high_precision(&self) -> bool {
        self.config().high_precision_gcode && !self.force_standard_precision
    }
    pub fn multiple(&self) -> bool {
        self.ids.last().is_some_and(|&i| i > 0)
    }
    pub fn filament(&self) -> Option<usize> {
        self.current
    }
    fn active(&self) -> usize {
        self.current.expect("select a filament before extrusion")
    }
    pub fn get_extruder_retracted_length(&self, i: usize) -> f64 {
        if self.ids.binary_search(&i).is_ok() { self.tools.retracted_length(i) } else { 0. }
    }
    pub fn preamble(&mut self) -> String {
        if self.flavor() == MakerWare {
            return String::new();
        }
        let mut out = String::from("G90\nG21\n");
        if matches!(
            self.flavor(),
            RepRapSprinter | RepRapFirmware | MarlinLegacy | MarlinFirmware | Teacup | Repetier | Smoothie | Klipper
        ) {
            out.push_str(if self.config().use_relative_e_distances {
                "M83 ; use relative distances for extrusion\n"
            } else {
                "M82 ; use absolute distances for extrusion\n"
            });
            out += &self.reset_e(true);
        }
        out
    }
    pub fn postamble(&self) -> &'static str {
        if self.flavor() == Machinekit { "M2 ; end of program\n" } else { "" }
    }
    pub fn reset_e(&mut self, force: bool) -> String {
        if matches!(self.flavor(), Mach3 | MakerWare | Sailfish) {
            return String::new();
        }
        if let Some(i) = self.current {
            if !force && self.tools.e(i).abs() < 1e-6 {
                return String::new();
            }
            self.tools.reset_e(i);
        }
        if self.config().use_relative_e_distances {
            String::new()
        } else {
            format!("G92 E0{}\n", self.note(" ; reset extrusion distance"))
        }
    }
    pub fn toolchange_prefix(&self) -> &'static str {
        if self.config().manual_filament_change {
            return "; MANUAL_TOOL_CHANGE T";
        }
        match self.flavor() {
            MakerWare => "M135 T",
            Sailfish => "M108 T",
            _ => "T",
        }
    }
    pub fn need_toolchange(&self, i: usize) -> bool {
        self.current != Some(i)
    }
    pub fn init_extruder(&mut self, i: usize) {
        if self.current.is_none()
            && let Some(i) = self.known(i)
        {
            self.load(i);
        }
    }
    /// The filament itself, or else the next one of the print. Objects that print one after another only announce the
    /// filaments of their settings, so components of a mixed filament can be missing. The original then goes on with
    /// the data of the next filament, and changes the filament again each time.
    fn known(&self, i: usize) -> Option<usize> {
        self.ids.get(self.ids.partition_point(|id| *id < i)).copied()
    }
    fn load(&mut self, i: usize) {
        self.current = Some(i);
        self.loaded.insert(self.tools.extruder_id(i), i);
    }
    pub fn loaded(&self, extruder: usize) -> Option<usize> {
        self.loaded.get(&extruder).copied()
    }
    pub fn set_extruder(&mut self, i: usize) -> String {
        if self.need_toolchange(i) { self.toolchange(i, self.tools.extruder_id(i) as i32) } else { String::new() }
    }
    pub fn toolchange(&mut self, i: usize, nozzle: i32) -> String {
        let known = self.known(i).expect("a filament of the print, or one below them");
        self.load(known);
        if !self.multiple() && (self.bbl || self.config().filament_diameter.len() <= 1) {
            return String::new();
        }
        let code = if self.bbl && !self.config().manual_filament_change {
            format!("M1020 S{i} H{nozzle}")
        } else {
            format!("{}{i}", self.toolchange_prefix())
        };
        format!("{code}{}\n{}", self.note(" ; change extruder"), self.reset_e(true))
    }
    pub fn add_object_change_labels(&mut self, out: &mut String) {
        self.add_object_end_label(out);
        out.push_str(&self.start_label);
        self.start_label.clear();
    }
    pub fn add_object_end_label(&mut self, out: &mut String) {
        if !self.end_label.is_empty() {
            out.push_str(&std::mem::take(&mut self.end_label));
            // The extruder position stays right when the printer skips the object.
            if !self.config().use_relative_e_distances {
                out.push_str(&self.reset_e(true));
            }
        }
    }
    pub fn set_speed(&mut self, out: &mut String, f: f64, text: &str, marker: &str) {
        self.current_speed = f;
        out.push_str("G1");
        emit_axis(out, 'F', f, 3);
        comment(out, self.note(text));
        out.push_str(marker);
        out.push('\n');
    }
    fn plate(&self) -> [f64; 3] {
        let [x, y, z] = self.position;
        [x - self.offset[0], y - self.offset[1], z]
    }
    fn axes(&self, out: &mut String, z: bool, high: bool) {
        let p = self.kinematics.to_machine(self.plate());
        let digits = 3 + usize::from(high);
        emit_axis(out, 'X', p[0], digits);
        emit_axis(out, 'Y', p[1], digits);
        if z || self.kinematics.must_emit_all_axes() {
            emit_axis(out, 'Z', p[2], digits);
        }
    }
    fn finish(&mut self, out: &mut String, de: Option<f64>, text: &str) {
        if let Some(de) = de {
            let i = self.active();
            let high = self.high_precision();
            self.tools.extrude(i, de);
            emit_axis(out, 'E', self.tools.e_to_emit(i, high, 0.), 5 + usize::from(high));
        }
        comment(out, self.note(text));
        out.push('\n');
    }
    /// None corresponds to force_no_extrusion.
    pub fn extrude_to_xy(&mut self, out: &mut String, p: [f64; 2], de: Option<f64>, text: &str) {
        self.position[..2].copy_from_slice(&p);
        out.push_str("G1");
        self.axes(out, false, self.high_precision());
        self.finish(out, de.filter(|v| v.abs() > f64::EPSILON), text);
    }
    pub fn extrude_to_xyz(&mut self, out: &mut String, p: [f64; 3], de: Option<f64>, text: &str) {
        let high = self.high_precision();
        let digits = 3 + usize::from(high);
        let z = quantize(p[2], digits) != quantize(self.position[2], digits);
        self.position = p;
        self.lifted = 0.;
        out.push_str("G1");
        self.axes(out, z, high);
        self.finish(out, de, text);
    }
    pub fn extrude_arc_to_xy(
        &mut self,
        out: &mut String,
        p: [f64; 2],
        ij: [f64; 2],
        de: Option<f64>,
        ccw: bool,
        text: &str,
    ) {
        if self.kinematics.supports_arc_moves() {
            self.position[..2].copy_from_slice(&p);
            out.push_str(if ccw { "G3" } else { "G2" });
            let d = 3 + usize::from(self.high_precision());
            let [x, y, _] = self.plate();
            for (a, v) in [('X', x), ('Y', y), ('I', ij[0]), ('J', ij[1])] {
                emit_axis(out, a, v, d);
            }
            self.finish(out, de, text);
            return;
        }
        // Split before updating E so the segments account for the extrusion just once.
        let [x, y, _] = self.position;
        let (cx, cy) = (x + ij[0], y + ij[1]);
        let r = ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt();
        if r < EPSILON {
            return self.extrude_to_xy(out, p, de, text);
        }
        let a0 = (y - cy).atan2(x - cx);
        let mut sweep = (p[1] - cy).atan2(p[0] - cx) - a0;
        if ccw {
            while sweep <= 0. {
                sweep += TAU;
            }
        } else {
            while sweep >= 0. {
                sweep -= TAU;
            }
        }
        let step = if r <= 0.005 { PI } else { 2. * (1. - 0.005 / r).acos() };
        let n = ((sweep.abs() / step.max(EPSILON)).ceil() as usize).max(2);
        for i in 1..=n {
            let a = a0 + sweep * (i as f64 / n as f64);
            let q = if i == n { p } else { [cx + r * a.cos(), cy + r * a.sin()] };
            self.extrude_to_xy(out, q, de.map(|v| v / n as f64), if i == n { text } else { "" });
        }
    }
    fn prime_move(&mut self, extra: f64, speed: i32, text: &str) -> String {
        let mut out = String::from("G1");
        let high = self.high_precision();
        let e = self.tools.e_to_emit(self.active(), high, extra);
        emit_axis(&mut out, 'E', e, 5 + usize::from(high));
        emit_axis(&mut out, 'F', speed as f64 * 60., 3);
        comment(&mut out, self.note(text));
        out.push('\n');
        out
    }
    pub fn retract(&mut self, before_wipe: bool, length: f64, toolchange: bool) -> String {
        let i = self.active();
        let t = &self.tools;
        let factor = if before_wipe { t.retract_before_wipe(i) } else { 1. };
        let (len, extra, text) = if toolchange {
            (t.retract_length_toolchange(i), t.retract_restart_extra_toolchange(i), "retract for toolchange")
        } else {
            (t.retraction_length(i), t.retract_restart_extra(i), "retract")
        };
        let firmware = self.config().use_firmware_retraction;
        let length = if firmware {
            1.
        } else if length > EPSILON {
            length
        } else {
            factor * len
        };
        let mut out = String::new();
        if self.tools.retract(i, length, factor * extra).abs() >= 1e-6 {
            if firmware {
                out.push_str(if self.flavor() == Machinekit { "G22 ; retract\n" } else { "G10 ; retract\n" });
            } else {
                out = self.prime_move(0., self.tools.retract_speed(i), text);
            }
        }
        if self.flavor() == MakerWare {
            out.push_str("M103 ; extruder off\n");
        }
        out
    }
    pub fn unretract(&mut self, extra: f32) -> String {
        let mut out = String::new();
        let i = self.active();
        if self.flavor() == MakerWare {
            out.push_str("M101 ; extruder on\n");
        }
        if self.tools.unretract(i).abs() >= 1e-6 {
            if self.config().use_firmware_retraction {
                out.push_str(if self.flavor() == Machinekit { "G23 ; unretract\n" } else { "G11 ; unretract\n" });
                out += &self.reset_e(false);
            } else {
                out += &self.prime_move(extra.into(), self.tools.deretract_speed(i), " ; unretract");
            }
        }
        out
    }
    pub fn set_pressure_advance(&self, pa: f64, tool: i32) -> String {
        if pa < 0. {
            return String::new();
        }
        let v = format_g(pa, 4);
        let code = match self.flavor() {
            _ if self.bbl => format!("M900 K{v} L1000 M10 "),
            Klipper => {
                let mut s = format!("SET_PRESSURE_ADVANCE ADVANCE={v}");
                if tool >= 0 {
                    s.push_str(" EXTRUDER=extruder");
                    if tool > 0 {
                        write!(s, "{tool}").unwrap();
                    }
                }
                s.push(' ');
                s
            }
            RepRapFirmware => format!("M572 D{} S{v}", tool.max(0)),
            Repetier => format!("M233 X{v} Y{v} "),
            MarlinFirmware if tool >= 0 => format!("M900 K{v} T{tool}"),
            _ => format!("M900 K{v}"),
        };
        format!("{code}; Override pressure advance value\n")
    }
    pub fn update_progress(&self, num: u32, total: u32, allow_100: bool) -> String {
        if !matches!(self.flavor(), MakerWare | Sailfish) || self.config().disable_m73 {
            return String::new();
        }
        let p = (100. * num as f64 / total as f64 + 0.5).floor() as u32;
        format!("M73 P{}{}\n", if allow_100 { p } else { p.min(99) }, self.note(" ; update progress"))
    }
    pub fn set_fan(&self, speed: u32) -> String {
        self.fan(self.flavor(), speed, self.config().part_cooling_fan_min_pwm.max(0) as u32)
    }
    pub fn fan(&self, flavor: GCodeFlavor, speed: u32, min_pwm: u32) -> String {
        let maker = matches!(flavor, MakerWare | Sailfish);
        if speed == 0 {
            return format!("{}{}\n", if maker { "M127" } else { "M106 S0" }, self.note(" ; disable fan"));
        }
        let note = self.note(" ; enable fan");
        if maker {
            return format!("M126{note}\n");
        }
        let axis = if matches!(flavor, Mach3 | Machinekit) { 'P' } else { 'S' };
        let pwm = (255.5 * speed.max(min_pwm) as f64 / 100.) as u32;
        format!("M106 {axis}{pwm}{note}\n")
    }
    pub fn set_additional_fan(&self, speed: u32) -> String {
        let note = self.note(if speed == 0 { " ; disable additional fan " } else { " ; enable additional fan " });
        format!("M106 P2 S{}{note}\n", (255. * speed as f64 / 100.) as i32)
    }
    pub fn set_exhaust_fan(&self, speed: i32) -> String {
        let note = self.note(if speed == 0 { " ; disable exhaust fan " } else { " ; enable exhaust fan " });
        format!("M106 P3 S{}{note}\n", (speed as f64 / 100. * 255.) as i32)
    }
    pub fn set_temperature(&self, temp: u32, wait: bool, tool: i32) -> String {
        let c = self.config();
        let tool = if !self.multiple() || c.single_extruder_multi_material {
            -1
        } else if c.is_imex {
            c.physical_extruder_map.get(tool as usize).copied().unwrap_or(tool)
        } else {
            tool
        };
        Self::temperature(temp, self.flavor(), wait, tool, "")
    }
    pub fn temperature(temp: u32, flavor: GCodeFlavor, wait: bool, tool: i32, text: &str) -> String {
        if wait && matches!(flavor, MakerWare | Sailfish) {
            return String::new();
        }
        let separate = matches!(flavor, Teacup | RepRapFirmware);
        let code = if wait && !separate {
            "M109"
        } else if flavor == RepRapFirmware {
            "G10"
        } else {
            "M104"
        };
        let axis = if matches!(flavor, Mach3 | Machinekit) { 'P' } else { 'S' };
        let mut out = format!("{code} {axis}{temp}");
        if tool != -1 {
            write!(out, " {}{tool}", if flavor == RepRapFirmware { 'P' } else { 'T' }).unwrap();
        }
        comment(
            &mut out,
            if !text.is_empty() {
                text
            } else if code == "M109" {
                "set nozzle temperature and wait for it to be reached"
            } else {
                "set nozzle temperature"
            },
        );
        out.push('\n');
        if separate && wait {
            out.push_str("M116 ; wait for temperature to be reached\n");
        }
        out
    }
    pub fn set_bed_temperature(&mut self, temp: i32, wait: bool) -> String {
        if self.bed.0 == temp && (!wait || self.bed.1) {
            return String::new();
        }
        self.bed = (temp, wait);
        if wait {
            format!("M190 S{temp} ; set bed temperature and wait for it to be reached\n")
        } else {
            format!("M140 S{temp} ; set bed temperature\n")
        }
    }
    pub fn set_chamber_temperature(&self, temp: i32, wait: bool) -> String {
        if !wait {
            return format!("M141 S{temp};set chamber_temperature\n");
        }
        let code = format!("M191 S{temp} ;set chamber_temperature and wait for it to be reached\n");
        if self.config().auxiliary_fan { format!("M106 P2 S255 \n{code}M106 P2 S0 \n") } else { code }
    }
}
mod limits;
mod travel;
pub use travel::LiftType;
