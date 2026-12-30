//! Printer settings reported by DeviceManager.cpp and DevPrintOptions.cpp.
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintOption {
    Ai,
    Spaghetti,
    Pileup,
    Clumping,
    AirPrinting,
    FirstLayer,
    PlateMarker,
    Recovery,
    Sound,
    Tangle,
    Cache,
    Door,
    PlateAlign,
    ForeignObject,
    Displacement,
    Purify,
    SmartBlob,
    Snapshot,
    /// Shown among the safety options; 2 while the heating for maintenance makes it unavailable.
    IdleHeating,
}

impl PrintOption {
    pub const ALL: [Self; 19] = [
        Self::Ai,
        Self::Spaghetti,
        Self::Pileup,
        Self::Clumping,
        Self::AirPrinting,
        Self::FirstLayer,
        Self::PlateMarker,
        Self::Recovery,
        Self::Sound,
        Self::Tangle,
        Self::Cache,
        Self::Door,
        Self::PlateAlign,
        Self::ForeignObject,
        Self::Displacement,
        Self::Purify,
        Self::SmartBlob,
        Self::Snapshot,
        Self::IdleHeating,
    ];

    pub fn has_sensitivity(self) -> bool {
        (self as usize) <= Self::AirPrinting as usize
    }

    pub(crate) fn message(self, sequence: String, value: u8, sensitivity: Option<Sensitivity>) -> (Value, i32) {
        let on = value != 0;
        let module = match self {
            Self::Ai => "printing_monitor",
            Self::Spaghetti => "spaghetti_detector",
            Self::Pileup => "pileup_detector",
            Self::Clumping => "clump_detector",
            Self::AirPrinting => "airprint_detector",
            Self::FirstLayer => "first_layer_inspector",
            Self::PlateMarker => "buildplate_marker_detector",
            Self::PlateAlign => "plate_offset_switch",
            Self::ForeignObject => "fod_check",
            Self::Displacement => "model_movement_check",
            Self::Recovery => return print(sequence, json!({"option":u8::from(on),"auto_recovery":on})),
            Self::Sound => return print(sequence, json!({"sound_enable":on})),
            Self::Tangle => return print(sequence, json!({"filament_tangle_detect":on})),
            Self::Purify => return print(sequence, json!({"air_purification":value})),
            Self::SmartBlob => return print(sequence, json!({"nozzle_blob_detect_v2":value})),
            Self::IdleHeating => {
                return (
                    json!({"print":{"command":"set_against_continued_heating_mode","sequence_id":sequence,"enable":on}}),
                    0,
                );
            }
            Self::Door => {
                return (json!({"system":{"command":"set_door_stat","sequence_id":sequence,"config":value}}), 0);
            }
            Self::Cache => {
                return (json!({"system":{"command":"print_cache_set","sequence_id":sequence,"config":on}}), 0);
            }
            Self::Snapshot => {
                return (
                    json!({"camera":{"command":"ipcam_cap_pic_set","sequence_id":sequence,
                "control":if on {"enable"} else {"disable"}}}),
                    0,
                );
            }
        };
        let mut fields = json!({"command":"xcam_control_set","sequence_id":sequence,"module_name":module,
            "control":on,"enable":on,"print_halt":true});
        if let Some(level) = sensitivity {
            fields["halt_print_sensitivity"] = json!(level.name());
        }
        (json!({"xcam":fields}), 0)
    }
}

fn print(sequence: String, mut fields: Value) -> (Value, i32) {
    fields["command"] = json!("print_option");
    fields["sequence_id"] = json!(sequence);
    (json!({"print":fields}), 0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sensitivity {
    #[default]
    Low,
    Medium,
    High,
    Never,
}
impl Sensitivity {
    pub const ALL: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::Never];

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Never => "never_halt",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PrintOptions {
    support: [bool; 19],
    values: [u8; 19],
    sensitivity: [Sensitivity; 5],
    changed_at: [Option<i64>; 19],
    refined_ai: bool,
    /// The plate marker tells the type of the plate and not only its position.
    pub detects_plate_type: bool,
    pub exhaust_fan: bool,
    pub supports_skip: bool,
    pub supports_task_media: bool,
}

impl PrintOptions {
    pub fn visible(&self, option: PrintOption, model: &Value) -> bool {
        use PrintOption::*;
        let configured = |key: &str| model["print"][key].as_bool().unwrap_or_default();
        match option {
            Ai => configured("support_ai_monitoring") && !self.refined_ai,
            FirstLayer => configured("support_first_layer_inspect"),
            Cache => configured("support_save_remote_print_file_to_storage"),
            Door => self.support[option as usize] && model["support_safety_options"] != true,
            IdleHeating => false,
            _ => self.support[option as usize],
        }
    }

    /// Whether the printer has the Safety Options dialog, and whether it can stop idle heating.
    pub fn safety(&self, model: &Value) -> Option<bool> {
        (self.support[PrintOption::Door as usize] && model["support_safety_options"] == true)
            .then_some(self.support[PrintOption::IdleHeating as usize])
    }

    /// StatusPanel::update: the printer has the Print Options dialog.
    pub fn has_dialog(&self, model: &Value) -> bool {
        use PrintOption::*;
        let configured = |key: &str| model["print"][key] == true;
        configured("support_ai_monitoring")
            || configured("support_first_layer_inspect")
            || self.support[PlateMarker as usize]
            || self.support[Recovery as usize]
    }

    pub fn value(&self, option: PrintOption) -> u8 {
        self.values[option as usize]
    }

    pub fn sensitivity(&self, option: PrintOption) -> Option<Sensitivity> {
        self.sensitivity.get(option as usize).copied()
    }

    pub fn record_change(&mut self, option: PrintOption, value: u8, sensitivity: Option<Sensitivity>, now: i64) {
        self.values[option as usize] = if option == PrintOption::Snapshot { u8::from(value != 0) + 1 } else { value };
        if let Some((target, level)) = self.sensitivity.get_mut(option as usize).zip(sensitivity) {
            *target = level;
        }
        self.changed_at[option as usize] = Some(now);
    }

    pub(crate) fn apply_capabilities(&mut self, report: &Value) {
        use PrintOption::*;
        for (option, key) in [
            (PlateMarker, "support_build_plate_marker_detect"),
            (Recovery, "support_auto_recovery_step_loss"),
            (Sound, "support_prompt_sound"),
            (Tangle, "support_filament_tangle_detect"),
        ] {
            if let Some(supported) = report[key].as_bool() {
                self.support[option as usize] = supported;
            }
        }
        if let Some(kind) = report["support_build_plate_marker_detect_type"].as_i64() {
            self.detects_plate_type = kind == 2;
        }
    }

    pub(crate) fn apply(&mut self, report: &Value, now: i64, reply: bool) {
        use PrintOption::*;
        let flags = |key: &str| report[key].as_str().filter(|s| !s.is_empty());
        let allow = |option: PrintOption| {
            let wait = match option {
                Snapshot => 6,
                _ => 3,
            };
            self.changed_at[option as usize].is_none_or(|time| now.saturating_sub(time) > wait)
        };
        let mut set = |option, value| {
            if allow(option) {
                self.values[option as usize] = value;
            }
        };
        let mut set_level = |option, level| {
            if allow(option)
                && let Some(level) = level
            {
                self.sensitivity[option as usize] = level;
            }
        };
        if reply {
            let Some(on) = report["control"].as_bool().or_else(|| report["enable"].as_bool()) else { return };
            match report["module_name"].as_str() {
                Some("printing_monitor" | "spaghetti_detector") => {
                    set(Ai, on.into());
                    set_level(
                        Ai,
                        level(report).or_else(|| (report["print_halt"] == true).then_some(Sensitivity::Medium)),
                    );
                }
                Some("first_layer_inspector") => set(FirstLayer, on.into()),
                Some("buildplate_marker_detector") => set(PlateMarker, on.into()),
                _ => {}
            }
            return;
        }
        if let Some(on) = report["option"].as_i64().map(|v| v & 1 != 0) {
            set(Recovery, on.into());
        }
        if let Some(on) = report["auto_recovery"].as_bool() {
            set(Recovery, on.into());
        }
        if let Some(cfg) = flags("cfg") {
            for (option, start, count) in [
                (FirstLayer, 12, 1),
                (Ai, 15, 1),
                (Recovery, 16, 1),
                (Cache, 19, 1),
                (Door, 20, 2),
                (Sound, 22, 1),
                (Tangle, 23, 1),
                (IdleHeating, 32, 2),
                (Purify, 36, 2),
                (Snapshot, 38, 2),
                (SmartBlob, 43, 2),
            ] {
                set(option, bits(cfg, start, count));
            }
            set_level(
                Ai,
                Some(
                    [Sensitivity::Never, Sensitivity::Low, Sensitivity::Medium, Sensitivity::High]
                        [bits(cfg, 13, 2) as usize],
                ),
            );
            if allow(Snapshot) {
                self.support[Snapshot as usize] = matches!(bits(cfg, 38, 2), 1 | 2);
            }
        }
        let xcam = &report["xcam"];
        if xcam.is_object() {
            if let Some(cfg) = xcam["cfg"].as_i64() {
                self.refined_ai = true;
                for (option, start) in [(Spaghetti, 7), (Pileup, 10), (Clumping, 13), (AirPrinting, 16)] {
                    set(option, ((cfg >> start) & 1) as u8);
                    set_level(
                        option,
                        Sensitivity::ALL
                            .get(((cfg >> (start + 1)) & 3) as usize)
                            .copied()
                            .filter(|s| *s != Sensitivity::Never),
                    );
                }
                for (option, start) in [(PlateAlign, 20), (ForeignObject, 21), (Displacement, 22)] {
                    set(option, ((cfg >> start) & 1) as u8);
                }
            } else if let Some(on) = xcam["printing_monitor"].as_bool().or_else(|| xcam["spaghetti_detector"].as_bool())
            {
                set(Ai, on.into());
                if xcam["printing_monitor"].is_null() && xcam["print_halt"] == true {
                    set_level(Ai, Some(Sensitivity::Medium));
                }
            }
            set_level(Ai, level(xcam));
            if let Some(on) = xcam["first_layer_inspector"].as_bool() {
                set(FirstLayer, on.into());
            }
            if allow(PlateMarker) {
                self.support[PlateMarker as usize] = xcam["buildplate_marker_detector"].is_boolean();
                if let Some(on) = xcam["buildplate_marker_detector"].as_bool() {
                    set(PlateMarker, on.into());
                }
            }
        }
        if let Some(home) = report["home_flag"].as_i64() {
            set(Sound, ((home >> 17) & 1) as u8);
            set(Tangle, ((home >> 20) & 1) as u8);
            self.support[Sound as usize] = home & (1 << 18) != 0;
            self.support[Tangle as usize] = home & (1 << 19) != 0;
            if let Some(cfg) = flags("cfg") {
                set(Sound, bits(cfg, 22, 1));
                set(Tangle, bits(cfg, 23, 1));
            }
        }
        self.apply_capabilities(report);
        if let Some(fun) = flags("fun") {
            for (option, bit) in [
                (Sound, 8),
                (Tangle, 9),
                (Door, 12),
                (Spaghetti, 42),
                (Pileup, 43),
                (Clumping, 44),
                (AirPrinting, 45),
                (IdleHeating, 62),
            ] {
                self.support[option as usize] = bits(fun, bit, 1) != 0;
            }
            self.supports_skip = bits(fun, 49, 1) != 0;
            self.supports_task_media = bits(fun, 31, 1) != 0;
        }
        if let Some(fun) = flags("fun2") {
            for (option, bit) in
                [(PlateAlign, 2), (Purify, 4), (ForeignObject, 13), (Displacement, 14), (SmartBlob, 15)]
            {
                self.support[option as usize] = bits(fun, bit, 1) != 0;
            }
        }
        if let Some(parts) = report["device"]["airduct"]["parts"].as_array() {
            self.exhaust_fan = parts.iter().any(|part| part["id"] == 3);
        }
    }
}

fn level(value: &Value) -> Option<Sensitivity> {
    Sensitivity::ALL.into_iter().find(|s| value["halt_print_sensitivity"] == s.name())
}

fn bits(hex: &str, start: usize, count: usize) -> u8 {
    (0..count)
        .map(|offset| {
            let bit = start + offset;
            let digit = hex.bytes().rev().nth(bit / 4).and_then(|b| char::from(b).to_digit(16)).unwrap_or_default();
            (((digit >> (bit % 4)) & 1) as u8) << offset
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safety_controls_follow_model_and_firmware_flags() {
        use PrintOption::*;
        let mut options = PrintOptions::default();
        let model = json!({"support_safety_options": true});
        for (flags, expected) in
            [("4000000000000000", None), ("4000000000001000", Some(true)), ("1000", Some(false)), ("0", None)]
        {
            options.apply(&json!({"fun":flags}), 100, false);
            assert_eq!(options.safety(&model), expected);
            assert_eq!(options.safety(&Value::Null), None);
            assert_eq!(options.visible(Door, &Value::Null), expected.is_some());
            assert!(!options.visible(Door, &model));
            assert!(!options.visible(IdleHeating, &model));
        }
        for state in 0..=3 {
            options.apply(&json!({"cfg":format!("{state:x}ffffffff")}), 101, false);
            assert_eq!(options.value(IdleHeating), state);
        }
    }

    #[test]
    fn print_options_keep_local_selection_until_firmware_reports_catch_up() {
        use PrintOption::*;
        let mut options = PrintOptions::default();
        options.apply(&json!({"fun2":"8004","cfg":"90000000000","xcam":{"cfg":1<<20}}), 100, false);
        assert!(options.visible(PlateAlign, &Value::Null));
        assert!(options.visible(SmartBlob, &Value::Null));
        assert_eq!(options.value(PlateAlign), 1);
        options.record_change(PlateAlign, 0, None, 100);
        options.apply(&json!({"xcam":{"cfg":1<<20}}), 103, false);
        assert_eq!(options.value(PlateAlign), 0);
        options.apply(&json!({"xcam":{"cfg":1<<20}}), 104, false);
        assert_eq!(options.value(PlateAlign), 1);
        assert_eq!(
            PlateAlign.message("8".into(), 0, None).0,
            json!({"xcam":{"command":"xcam_control_set","sequence_id":"8","module_name":"plate_offset_switch",
            "control":false,"enable":false,"print_halt":true}})
        );
    }
}
