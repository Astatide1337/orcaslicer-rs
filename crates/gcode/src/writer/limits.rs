//! GCodeWriter.cpp, motion limits and input shaping.
use super::*;
use crate::GCodeError;
use orca_config::enums::PowerLossRecoveryMode;

fn cap(v: f64, max: f64) -> f64 {
    if max > 0. { v.min(max) } else { v }
}
impl GCodeWriter {
    pub fn supports_separate_travel_acceleration(flavor: GCodeFlavor) -> bool {
        matches!(flavor, Repetier | MarlinFirmware | RepRapFirmware)
    }
    fn limits_enabled(&self) -> bool {
        matches!(self.flavor(), MarlinLegacy | MarlinFirmware | Klipper | RepRapFirmware)
    }
    // Machine limits are normal/silent pairs. Before tool selection take the maximum normal value.
    fn limit(&self, v: &[f64]) -> f64 {
        if let Some(i) = self.current {
            v.get(2 * self.tools.extruder_id(i)).copied().unwrap_or(0.)
        } else {
            v.iter().step_by(2).copied().reduce(f64::max).unwrap_or(0.)
        }
    }
    fn acceleration(&self, a: u32, travel: bool) -> u32 {
        if !self.limits_enabled() || travel && !Self::supports_separate_travel_acceleration(self.flavor()) {
            return a;
        }
        let c = self.config();
        let v = if travel { &c.machine_max_acceleration_travel } else { &c.machine_max_acceleration_extruding };
        let limit = |i: usize| {
            let mut m = v[i].round();
            if self.flavor() == Klipper {
                for axis in [&c.machine_max_acceleration_x, &c.machine_max_acceleration_y] {
                    m = cap(m, axis.get(i).copied().unwrap_or_default().round());
                }
            }
            m
        };
        let m = if let Some(i) = self.current {
            let j = self.tools.extruder_id(i) * 2;
            if j < v.len() { limit(j) } else { 0. }
        } else {
            (0..v.len()).step_by(2).map(limit).fold(0., f64::max)
        };
        cap(a as f64, m) as u32
    }
    fn jerk(&self, v: f64) -> (f64, f64) {
        if !self.limits_enabled() {
            return (v, v);
        }
        (
            cap(v, self.limit(&self.config().machine_max_jerk_x).round()),
            cap(v, self.limit(&self.config().machine_max_jerk_y).round()),
        )
    }
    pub fn invalidate_acceleration(&mut self) {
        self.last_accel = [0; 2];
    }
    pub fn invalidate_jerk(&mut self) {
        self.last_jerk = 0.;
    }
    fn decel(&self, a: u32) -> String {
        let factor = self.config().accel_to_decel_factor;
        format!(
            " ACCEL_TO_DECEL={} MINIMUM_CRUISE_RATIO={}",
            format_g(a as f64 * factor / 100., 6),
            format_g(1. - factor / 100., 6)
        )
    }
    pub fn set_acceleration(&mut self, a: u32, travel: bool) -> String {
        let a = self.acceleration(a, travel);
        let separate = travel && Self::supports_separate_travel_acceleration(self.flavor());
        let last = &mut self.last_accel[usize::from(separate)];
        if a == 0 || *last == a {
            return String::new();
        }
        *last = a;
        let code = match self.flavor() {
            Repetier => format!("{} X{a} Y{a}", if separate { "M202" } else { "M201" }),
            RepRapFirmware | MarlinFirmware => format!("M204 {}{a}", if separate { 'T' } else { 'P' }),
            Klipper => {
                let mut s = format!("SET_VELOCITY_LIMIT ACCEL={a}");
                if self.config().accel_to_decel_enable {
                    s += &self.decel(a);
                    s.push_str(self.note(" ; adjust ACCEL_TO_DECEL"));
                }
                s
            }
            _ => format!("M204 S{a}"),
        };
        format!("{code}{}\n", self.note(" ; adjust acceleration"))
    }
    pub fn set_jerk_xy(&mut self, j: f64) -> String {
        if j < 0.01 || (j - self.last_jerk).abs() < EPSILON {
            return String::new();
        }
        self.last_jerk = j;
        let (x, y) = self.jerk(j);
        let mut code = match self.flavor() {
            Klipper => format!("SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY={}", format_g(x.min(y), 6)),
            Repetier => format!("M207 X{}", format_g(x.min(y), 6)),
            _ => format!("M205 X{} Y{}", format_g(x, 6), format_g(y, 6)),
        };
        if self.bbl {
            write!(
                code,
                " Z{} E{}",
                format_g(self.limit(&self.config().machine_max_jerk_z), 2),
                format_g(self.limit(&self.config().machine_max_jerk_e), 2)
            )
            .unwrap();
        }
        code.push_str(self.note(" ; adjust jerk"));
        code.push('\n');
        code
    }
    pub fn set_accel_and_jerk(&mut self, a: u32, j: f64) -> Result<String, GCodeError> {
        if self.flavor() != Klipper {
            return Err(GCodeError("set_accel_and_jerk() is only supported by Klipper".into()));
        }
        let a = self.acceleration(a, false);
        let (x, y) = self.jerk(j);
        let j = x.min(y);
        let mut s = String::new();
        if a != 0 && a != self.last_accel[0] {
            write!(s, " ACCEL={a}").unwrap();
            if self.config().accel_to_decel_enable {
                s += &self.decel(a);
            }
            self.last_accel[0] = a;
        }
        if j > 0.01 && (j - self.last_jerk).abs() >= EPSILON {
            write!(s, " SQUARE_CORNER_VELOCITY={}", format_g(j, 6)).unwrap();
            self.last_jerk = j;
        }
        Ok(if s.is_empty() {
            s
        } else {
            format!("SET_VELOCITY_LIMIT{s}{}\n", self.note(" ; adjust VELOCITY_LIMIT(accel/jerk)"))
        })
    }
    pub fn set_junction_deviation(&self, j: f64) -> String {
        let max = self.limit(&self.config().machine_max_junction_deviation);
        if self.flavor() == MarlinFirmware && max > 0. && j > 0. {
            format!("M205 J{:.3}{}\n", j.min(max), self.note(" ; Junction Deviation"))
        } else {
            String::new()
        }
    }
    pub fn enable_power_loss_recovery(&self, mode: PowerLossRecoveryMode) -> String {
        if mode == PowerLossRecoveryMode::PrinterConfiguration {
            return String::new();
        }
        let code = if self.bbl {
            "M1003"
        } else if self.flavor() == MarlinFirmware {
            "M413"
        } else {
            return String::new();
        };
        format!(
            "{code} S{}{}\n",
            u8::from(mode == PowerLossRecoveryMode::Enable),
            self.note(" ; set Power-loss Recovery")
        )
    }
    pub fn set_input_shaping(&self, axis: char, damp: f32, freq: f32, kind: &str) -> Result<String, GCodeError> {
        let disable = kind == "Disable";
        let (axis, damp, freq, kind) = if disable { ('A', 0., 0., "Default") } else { (axis, damp, freq, kind) };
        if freq < 0. || !(0. ..=1.).contains(&damp) || !"XYZA".contains(axis) {
            return Err(GCodeError(format!(
                "Invalid input shaping parameters: axis={axis}, freq={freq:.6}, damp={damp:.6}"
            )));
        }
        let mut p = String::new();
        let named = !kind.is_empty() && kind != "Default";
        let code = match self.flavor() {
            Klipper => {
                if named {
                    write!(p, " SHAPER_TYPE={kind}").unwrap();
                }
                let axes = if axis == 'A' { "XY".to_owned() } else { axis.to_string() };
                if freq > 0. || disable {
                    for a in axes.chars() {
                        write!(p, " SHAPER_FREQ_{a}={freq:.2}").unwrap();
                    }
                }
                if damp > 0. || disable {
                    for a in axes.chars() {
                        write!(p, " DAMPING_RATIO_{a}={damp:.3}").unwrap();
                    }
                }
                "SET_INPUT_SHAPER"
            }
            RepRapFirmware | MarlinFirmware => {
                let rrf = self.flavor() == RepRapFirmware;
                if rrf && named && kind != "DAA" {
                    write!(p, " P\"{kind}\"").unwrap();
                }
                if !rrf && axis != 'A' {
                    write!(p, " {axis}").unwrap();
                }
                if freq > 0. || disable {
                    write!(p, " F{freq:.2}").unwrap();
                }
                if damp > 0. || disable {
                    write!(p, " {}{damp:.3}", if rrf { 'S' } else { 'D' }).unwrap();
                }
                "M593"
            }
            MarlinLegacy => {
                return Err(GCodeError(
                    concat!(
                        "Input shaping is not supported by Marlin < 2.1.2.\n",
                        "Check your firmware version and update your G-code flavor to ´Marlin 2´."
                    )
                    .into(),
                ));
            }
            _ => {
                return Err(GCodeError(
                    "Input shaping is only supported by Klipper, RepRapFirmware and Marlin 2.".into(),
                ));
            }
        };
        Ok(if p.is_empty() { p } else { format!("{code}{p}{}\n", self.note(" ; Override input shaping")) })
    }
}
