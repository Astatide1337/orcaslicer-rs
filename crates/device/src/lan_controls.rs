//! LAN packets and reports from DeviceManager.cpp and DeviceCore/DevFan.cpp.
use crate::Command;
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub enum LanControl {
    FanStep { index: i32, step: i32, legacy: bool },
    AirDuct { mode: i32, submode: i32 },
    AmsRead { startup: bool, insertion: bool, remaining: bool },
    AmsRefill(bool),
    AmsType(i32),
    AmsAirPrint(bool),
    ExtrusionStart { tray: i32, filament: ExtrusionFilament },
    ExtrusionSave { tray: i32, k: f32, filament: Option<ExtrusionFilament> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtrusionFilament {
    pub nozzle: i32,
    pub bed: i32,
    pub speed: f32,
}

impl LanControl {
    pub(crate) fn message(self, sequence: i32) -> (Value, i32) {
        let (command, mut fields) = match self {
            Self::FanStep { index, step, legacy } => {
                let speed = if legacy { step * 255 / 10 } else { step * 10 };
                return Command::Fan { index, speed, legacy }.message(sequence);
            }
            Self::AirDuct { mode, submode } => ("set_airduct", json!({"modeId": mode, "submode": submode})),
            Self::AmsRead { startup, insertion, remaining } => (
                "ams_user_setting",
                json!({"ams_id": -1, "startup_read_option": startup, "tray_read_option": insertion,
                       "calibrate_remain_flag": remaining}),
            ),
            Self::AmsType(id) => {
                return (
                    json!({"upgrade":{"command":"mc_for_ams_firmware_upgrade",
                "sequence_id":sequence.to_string(), "src_id":1, "id":id}}),
                    0,
                );
            }
            Self::AmsRefill(value) => ("print_option", json!({"auto_switch_filament": value})),
            Self::AmsAirPrint(value) => ("print_option", json!({"air_print_detect": value})),
            Self::ExtrusionStart { tray, filament } => ("extrusion_cali", extrusion_fields(tray, Some(filament))),
            Self::ExtrusionSave { tray, k, filament } => {
                let mut fields = extrusion_fields(tray, filament);
                fields["k_value"] = json!(k);
                fields["n_coef"] = json!(1.4_f32);
                ("extrusion_cali_set", fields)
            }
        };
        fields["command"] = json!(command);
        fields["sequence_id"] = json!(sequence.to_string());
        (json!({"print": fields}), 0)
    }
}

fn extrusion_fields(tray: i32, filament: Option<ExtrusionFilament>) -> Value {
    let mut fields = json!({"tray_id": tray});
    if let Some(f) = filament.filter(|f| f.bed >= 0 && f.nozzle >= 0 && f.speed >= 0.) {
        fields["nozzle_temp"] = json!(f.nozzle);
        fields["bed_temp"] = json!(f.bed);
        fields["max_volumetric_speed"] = json!(f.speed);
    }
    fields
}

#[derive(Clone, Debug, Default)]
pub struct LanControlsStatus {
    pub modern: bool,
    pub duct: Value,
    pub cooling_filter: bool,
    pub aux_fan: Option<bool>,
    pub chamber_fan: Option<bool>,
    pub insertion: Option<bool>,
    pub startup: Option<bool>,
    pub remaining: Option<bool>,
    pub refill: Option<bool>,
    pub air_print: Option<bool>,
    pub supports_remaining: Option<bool>,
    pub supports_refill: Option<bool>,
    pub print_type: String,
    pub ams_firmware: Value,
    pub external_filament: bool,
    firmware_until: i64,
    read_until: i64,
    refill_until: i64,
}

fn hex(value: &Value) -> Option<u64> {
    u64::from_str_radix(value.as_str()?.trim_start_matches("0x"), 16).ok()
}

impl LanControlsStatus {
    pub(crate) fn apply(&mut self, print: &Value, now: i64) {
        if let Some(firmware) = print["upgrade_state"].get("mc_for_ams_firmware")
            && now >= self.firmware_until
        {
            self.ams_firmware.clone_from(firmware);
        }
        if let Some(switch) = print["hw_switch_state"].as_i64() {
            self.external_filament = switch != 0;
        }
        let extruder = &print["device"]["extruder"];
        if let Some(info) = extruder["info"]
            .as_array()
            .and_then(|rows| {
                rows.iter().find(|row| {
                    row["id"].as_i64() == extruder["state"].as_i64().map(|bits| (bits >> 4) & 15) || rows.len() == 1
                })
            })
            .and_then(|row| row["info"].as_i64())
        {
            self.external_filament = info & 2 != 0;
        }
        self.modern = ["cfg", "fun", "aux", "stat"].iter().all(|key| print.get(key).is_some());
        if let Some(cfg) = hex(&print["cfg"]).filter(|_| self.modern) {
            if now >= self.read_until {
                self.insertion = Some(cfg & 1 != 0);
                self.startup = Some(cfg & 2 != 0);
                self.remaining = Some(cfg & (1 << 17) != 0);
            }
            if now >= self.refill_until {
                self.refill = Some(cfg & (1 << 18) != 0);
            }
        } else if now >= self.read_until {
            for (value, key) in [
                (&mut self.insertion, "insert_flag"),
                (&mut self.startup, "power_on_flag"),
                (&mut self.remaining, "calibrate_remain_flag"),
            ] {
                *value = print["ams"][key].as_bool().or(*value);
            }
        }
        if let Some(flags) = print["home_flag"].as_i64() {
            self.air_print = (flags & (1 << 29) != 0 && self.ams_firmware["current_run_firmware_id"] != 1)
                .then_some(flags & (1 << 28) != 0);
            if !self.modern && now >= self.read_until {
                self.remaining = Some(flags & (1 << 7) != 0);
            }
            if !self.modern && now >= self.refill_until {
                self.refill = Some(flags & (1 << 10) != 0);
            }
        }
        if let Some(fun) = hex(&print["fun"]) {
            self.cooling_filter = fun & (1 << 46) != 0;
        }
        if let Some(duct) = print["device"].get("airduct") {
            self.duct.clone_from(duct);
        }
        for (value, key) in [
            (&mut self.aux_fan, "support_aux_fan"),
            (&mut self.chamber_fan, "support_chamber_fan"),
            (&mut self.supports_remaining, "support_update_remain"),
            (&mut self.supports_refill, "support_filament_backup"),
        ] {
            *value = print[key].as_bool().or(*value);
        }
        if let Some(kind) = print["print_type"].as_str() {
            self.print_type = kind.into();
        }
    }

    pub fn sent(&mut self, action: &LanControl, now: i64) {
        match *action {
            LanControl::AmsRead { startup, insertion, remaining } => {
                self.startup = Some(startup);
                self.insertion = Some(insertion);
                self.remaining = Some(remaining);
                self.read_until = now + 4;
            }
            LanControl::AmsRefill(value) => {
                self.refill = Some(value);
                self.refill_until = now + 4;
            }
            LanControl::AmsAirPrint(value) => self.air_print = Some(value),
            LanControl::AmsType(_) => {
                self.ams_firmware["status"] = json!("SWITCHING");
                self.firmware_until = now + 3;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ams_settings_retain_recent_changes_across_status_reports() {
        let mut status = LanControlsStatus::default();
        let report = json!({"cfg":"40201", "fun":"400000000000", "aux":"0", "stat":"0",
                            "home_flag": 1_u64 << 29, "support_aux_fan":true});
        status.apply(&report, 100);
        assert!(status.modern && status.cooling_filter);
        assert_eq!(status.insertion, Some(true));
        assert_eq!(status.startup, Some(false));
        assert_eq!(status.refill, Some(true));
        assert_eq!(status.air_print, Some(false));
        status.sent(&LanControl::AmsRead { startup: true, insertion: false, remaining: true }, 100);
        status.sent(&LanControl::AmsRefill(false), 100);
        status.apply(&report, 102);
        assert_eq!(
            (status.insertion, status.startup, status.remaining, status.refill),
            (Some(false), Some(true), Some(true), Some(false))
        );
        status.apply(&report, 104);
        assert_eq!(
            (status.insertion, status.startup, status.remaining, status.refill),
            (Some(true), Some(false), Some(false), Some(true))
        );
    }

    #[test]
    fn legacy_ams_flags_and_external_filament() {
        let mut status = LanControlsStatus::default();
        status.apply(
            &json!({"ams":{"power_on_flag":true}, "home_flag": (1 << 7) | (1 << 10),
                            "hw_switch_state":1}),
            100,
        );
        assert!(!status.modern);
        assert!(status.external_filament);
        assert_eq!((status.startup, status.remaining, status.refill), (Some(true), Some(true), Some(true)));
    }
}
