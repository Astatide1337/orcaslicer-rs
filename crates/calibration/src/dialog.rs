//! calib_dlg.cpp. The inequalities in the callbacks sometimes differ from the
//! text in their warning dialogs. Keep both as written.
use super::{
    Mode::{self, *},
    Params, Result,
};
use orca_config::{DynamicConfig, Value, enums::GCodeFlavor};
use orca_toolpath::Flow;

pub(crate) fn junction(c: &DynamicConfig) -> bool {
    c.enumeration::<GCodeFlavor>("gcode_flavor") == Some(GCodeFlavor::MarlinFirmware)
        && c.floats("machine_max_junction_deviation").and_then(|v| v.first()).is_some_and(|v| *v > 0.)
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            PressureTower | PressureLine | PressurePattern => "Pressure Advance Test",
            Temperature => "Nozzle temperature test",
            VolumetricSpeed => "Max volumetric speed test",
            Retraction => "Retraction",
            Vfa => "VFA test",
            Frequency => "Input shaping Frequency test",
            Damping => "Input shaping Damping test",
            Cornering => "Cornering test",
        }
    }
    pub fn defaults(self, c: &DynamicConfig, bowden: bool) -> Params {
        let (start, end, step) = match self {
            PressurePattern if bowden => (0., 1., 0.05),
            PressurePattern => (0., 0.08, 0.005),
            PressureTower | PressureLine if bowden => (0., 1., 0.02),
            PressureTower | PressureLine => (0., 0.1, 0.002),
            Temperature => (230., 190., 5.),
            VolumetricSpeed => (5., 20., 0.5),
            Retraction => (0., 2., 0.1),
            Vfa => (40., 200., 10.),
            Frequency => (0.15, 1., 0.1),
            Damping => (0., 0.4, 0.1),
            Cornering if junction(c) => (0., 0.25, 0.1),
            Cornering => (1., 15., 0.1),
        };
        let mut p = Params { start, end, step, ..Default::default() };
        p.print_numbers = matches!(self, PressureLine | PressurePattern);
        if matches!(self, Frequency | Damping) {
            p.shaper_type = shapers(c)[0].into();
        }
        if self == Frequency {
            p.frequency_x = [15., 110.];
        }
        if self == Damping {
            p.frequency_x[0] = 30.;
        }
        p.frequency_y = p.frequency_x;
        p
    }

    pub fn validate(self, c: &DynamicConfig, p: &Params) -> Result<()> {
        let (a, b, s) = (p.start, p.end, p.step);
        let valid_step = s > 0. && b >= a + s;
        let axes = [p.frequency_x, p.frequency_y];
        let message = match self {
            PressureTower | PressureLine | PressurePattern if !(a >= 0. && s >= 0.001 && valid_step) => {
                "Please input valid values:\nStart PA: >= 0.0\nEnd PA: > Start PA\nPA step: >= 0.001"
            }
            Temperature if !(a.fract() == 0. && b.fract() == 0. && a <= 500. && b >= 155. && b <= a - 5.) => {
                "Please input valid values:\nStart temp: <= 500\nEnd temp: >= 155\nStart temp >= End temp + 5"
            }
            VolumetricSpeed | Retraction if !(valid_step && if self == Retraction { a >= 0. } else { a > 0. }) => {
                "Please input valid values:\nstart > 0\nstep >= 0\nend > start + step"
            }
            Vfa if !(valid_step && a > 10.) => "Please input valid values:\nstart > 10\nstep >= 0\nend > start + step",
            Frequency if axes.iter().any(|&[x, y]| !(x >= 0. && y <= 500. && x < y)) => {
                "Please input valid values:\n(0 < FreqStart < FreqEnd < 500)"
            }
            Frequency if !(0. ..1.).contains(&a) => {
                "Please input a valid damping factor (0 < Damping/zeta factor <= 1)"
            }
            Damping if axes.iter().any(|f| !(0. ..=500.).contains(&f[0])) => {
                "Please input valid values:\n(0 < Freq < 500)"
            }
            Damping if !(a >= 0. && b <= 1. && a < b) => {
                "Please input a valid damping factor (0 <= DampingStart < DampingEnd <= 1)"
            }
            Cornering => {
                let (max, _) = cornering_limits(c);
                if a >= 0. && b <= max && a < b {
                    return Ok(());
                }
                return Err(format!("Please input valid values:\n(0 <= Cornering <= {max:.3})"));
            }
            _ => return Ok(()),
        };
        Err(message.into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Adjustment {
    None,
    ReducedHeight(f64),
    ConfirmLowerSpeed { height: f64, end: f64 },
    ConfirmClamping { limit: f64 },
}

/// VFA_Calibration_Dlg::on_start. Pass layer heights of compatible, non-default process profiles.
pub fn vfa_adjustment(c: &DynamicConfig, p: &Params, auto: bool, heights: &[f64]) -> Result<Adjustment> {
    Mode::Vfa.validate(c, p)?;
    let get = |key: &str| c.floats(key).and_then(|v| v.get(p.extruder).or(v.last())).copied().unwrap_or(0.);
    let nozzle = get("nozzle_diameter");
    let max = get("filament_max_volumetric_speed");
    if nozzle <= 0. || max <= 0. {
        return Ok(Adjustment::None);
    }
    let height = if p.nozzle_based_resize {
        nozzle / 2.
    } else {
        c.float("layer_height").filter(|h| *h > 0.).unwrap_or(nozzle / 2.)
    };
    let width = ["outer_wall_line_width", "line_width"]
        .into_iter()
        .find_map(|k| match c.get(k)?.value {
            Value::FloatOrPercent(v) if v.abs_value(nozzle) > 0. => Some(v.abs_value(nozzle)),
            _ => None,
        })
        .unwrap_or(nozzle);
    let speed = |h: f64| {
        Flow::new(width as f32, h as f32, nozzle as f32)
            .and_then(Flow::mm3_per_mm)
            .map(|area| max / area)
            .map_err(|e| e.to_string())
    };
    let limit = speed(height)?;
    if p.end <= limit {
        return Ok(Adjustment::None);
    }
    if auto && p.nozzle_based_resize {
        let (lo, hi) = (get("min_layer_height"), get("max_layer_height"));
        let mut values: Vec<_> =
            heights.iter().copied().filter(|&h| h > 0. && h >= lo - 1e-6 && (hi <= 0. || h <= hi + 1e-6)).collect();
        values.sort_by(f64::total_cmp);
        values.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        for &h in values.iter().rev() {
            if h <= height + 1e-6 && speed(h)? >= p.end {
                return Ok(Adjustment::ReducedHeight(h));
            }
        }
        if let Some(&h) = values.first() {
            let end = ((speed(h)? / p.step).floor() * p.step).max(p.start + p.step);
            return Ok(Adjustment::ConfirmLowerSpeed { height: h, end });
        }
    }
    Ok(Adjustment::ConfirmClamping { limit })
}

/// Temperature picker labels paired with on_filament_type_changed by index.
/// The upstream enum includes TPU_AMS after TPU, but the radio group omits
/// that label. Preserve the shifted mapping of its three final buttons.
pub const TEMPERATURE_RANGES: &[(&str, i32, i32)] = &[
    ("PLA", 230, 190),
    ("ABS/ASA", 270, 230),
    ("PETG", 250, 230),
    ("PCTG", 280, 240),
    ("TPU", 240, 210),
    ("PA-CF", 240, 210),
    ("PET-CF", 320, 280),
    ("Custom", 320, 280),
];

/// The focus handler rounds down after clamping. The displayed lower bound
/// really is different from the bound used by the control.
pub fn temperature_field(value: u32) -> (u32, Option<&'static str>) {
    let clamped = value.clamp(155, 500);
    (clamped / 5 * 5, (clamped != value).then_some("Supported range: 170℃ - 500℃"))
}

/// Tab.cpp input_shaper_types_for_flavor, omitting Disable as the dialog does.
pub fn shapers(c: &DynamicConfig) -> &'static [&'static str] {
    match c.enumeration::<GCodeFlavor>("gcode_flavor") {
        Some(GCodeFlavor::Klipper) => &["Default", "ZV", "MZV", "ZVD", "EI", "2HUMP_EI", "3HUMP_EI"],
        Some(GCodeFlavor::RepRapFirmware) => &["Default", "MZV", "ZVD", "ZVDD", "ZVDDD", "EI2", "EI3", "DAA"],
        Some(GCodeFlavor::MarlinFirmware) => &["ZV"],
        _ => &["Default"],
    }
}

/// Upper limit and layer-shift warning threshold, in mm for junction
/// deviation and mm/s for jerk.
pub fn cornering_limits(c: &DynamicConfig) -> (f64, f64) {
    if junction(c) { (0.3, 0.25) } else { (100., 20.) }
}

pub fn cornering_warning(c: &DynamicConfig, end: f64) -> Option<String> {
    let (_, threshold) = cornering_limits(c);
    (end > threshold).then(|| format!("NOTE: High values may cause Layer shift (>{threshold:.3})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::set;
    #[test]
    fn limits_and_firmware() {
        let mut c = DynamicConfig::full_print_config();
        for mode in [
            PressureLine,
            PressureTower,
            PressurePattern,
            Temperature,
            Retraction,
            VolumetricSpeed,
            Vfa,
            Frequency,
            Damping,
            Cornering,
        ] {
            mode.validate(&c, &mode.defaults(&c, false)).unwrap();
        }
        assert_eq!(temperature_field(157), (155, None));
        assert_eq!(temperature_field(501), (500, Some("Supported range: 170℃ - 500℃")));
        set(&mut c, &[("gcode_flavor", "marlin2"), ("machine_max_junction_deviation", "0.02")]).unwrap();
        assert_eq!(Frequency.defaults(&c, false).shaper_type, "ZV");
        let mut p = Cornering.defaults(&c, false);
        assert!(cornering_warning(&c, p.end).is_none());
        p.end = 0.3;
        Cornering.validate(&c, &p).unwrap();
        assert!(cornering_warning(&c, p.end).is_some());
        p.end = 0.31;
        assert!(Cornering.validate(&c, &p).is_err());
    }
}
