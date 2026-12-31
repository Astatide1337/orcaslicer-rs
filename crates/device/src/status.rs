//! Headless device push-status fields from GUI/DeviceManager.cpp and DeviceCore.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::{
    AmsInventory, Calibration, NozzleRackState, PrinterConfig, RackFlushData, Storage, UpgradeState,
    decoder::PushDecoder,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct HmsItem {
    pub level: u32,
    pub long_code: String,
}

impl HmsItem {
    pub fn parse(attr: u32, code: u32) -> Self {
        let level = code >> 16;
        let level = if level < 5 { level } else { 0 };
        Self { level, long_code: format!("{:06X}00000{level:X}{:04X}", attr >> 8, code & 0xffff) }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FirmwareModule {
    pub product_name: String,
    pub serial_number: String,
    pub hardware_version: String,
    pub software_version: String,
    pub available_version: String,
    pub flags: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NozzleReading {
    pub id: i32,
    pub diameter: f32,
    pub nozzle_type: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct MachineStatus {
    /// A status push can arrive before the printer reports its print state.
    #[serde(skip)]
    pub received_status: bool,
    #[serde(skip)]
    decoder: PushDecoder,
    #[serde(skip)]
    pub axis: crate::AxisState,
    pub progress: i32,
    pub remaining_seconds: i32,
    pub stage: i32,
    pub mc_print_error_code: i32,
    pub print_error: i32,
    pub error_snapshot: String,
    pub print_state: String,
    pub job_state: i32,
    pub bed: [f32; 2],
    pub chamber: [f32; 2],
    pub nozzle: [f32; 2],
    pub fans: [i32; 4],
    #[serde(skip)]
    pub lan_controls: crate::lan_controls::LanControlsStatus,
    pub chamber_light_on: bool,
    pub hms: Vec<HmsItem>,
    pub firmware: BTreeMap<String, FirmwareModule>,
    pub upgrade: UpgradeState,
    #[serde(skip)]
    pub print_options: crate::PrintOptions,
    #[serde(skip)]
    pub skipped_objects: Vec<i32>,
    #[serde(skip)]
    pub print_plate: Option<i32>,
    pub lan_mode: bool,
    pub firmware_refresh_requested: bool,
    pub camera: BTreeMap<String, Value>,
    pub camera_state: crate::CameraState,
    pub ams: Value,
    pub ams_inventory: AmsInventory,
    pub legacy_ams_lite: bool,
    pub has_filament_track_switch: bool,
    pub checks_track_switch: bool,
    pub track_switch: crate::TrackSwitch,
    pub supports_remote_dry: bool,
    pub supports_filament_edit_during_print: bool,
    #[serde(skip)]
    external_change_assist: [bool; 2],
    pub external_trays: Value,
    pub nozzles: Vec<NozzleReading>,
    pub nozzle_holder: Value,
    pub nozzle_rack: NozzleRackState,
    pub rack_mapping: crate::RackMapping,
    pub storage: Storage,
    /// AMS and slot of each filament of the running print, 0xFFFF without one.
    #[serde(skip)]
    pub job_mapping: Vec<u16>,
    #[serde(skip)]
    pub readiness: crate::Readiness,
    pub extruders: Value,
    pub filament_backup: Vec<(i32, Vec<u32>)>,
    pub calibration: Calibration,
    pub supports_modern_calibration: bool,
    pub supports_nozzle_rack: bool,
    pub job: BTreeMap<String, Value>,
    /// Answers to our commands, until the window takes them.
    #[serde(skip)]
    pub replies: Vec<crate::Reply>,
}

impl MachineStatus {
    /// Formats the active print error using the UI's four-digit groups.
    pub fn print_error_code(&self) -> String {
        if self.print_error < 0 {
            return String::new();
        }
        let code = self.print_error as u32;
        format!("{:04X}-{:04X}", code >> 16, code & 0xffff)
    }

    pub fn needs_snapshot(&self) -> bool {
        self.decoder.needs_snapshot()
    }

    pub fn backup_slots_except(&self, current: (i32, i32)) -> Vec<(i32, i32)> {
        let slots = self.ams_inventory.tray_slots();
        self.filament_backup
            .iter()
            .flat_map(|(_, groups)| groups)
            .flat_map(|mask| crate::backup_tray_ids(*mask))
            .filter_map(|tray| slots.get(&tray).copied())
            .filter(|slot| *slot != current)
            .collect()
    }

    /// The spool holder beside the printer: 255 for the right or only extruder, 254 for the left one.
    pub fn external_tray(&self, ams: i32) -> Option<&Value> {
        match self.external_trays.as_array() {
            Some(list) => list.iter().find(|tray| tray["id"].as_str().and_then(decimal_prefix) == Some(ams)),
            None => Some(&self.external_trays).filter(|tray| tray.is_object() && ams == 255),
        }
    }

    /// `get_filament_id`: what is in a slot, or nothing when the printer does not know.
    pub fn filament_at(&self, ams: i32, slot: i32) -> String {
        if matches!(ams, 254 | 255) {
            return self.external_tray(ams).map_or(String::new(), |tray| string(tray, "tray_info_idx"));
        }
        let station = self.ams_inventory.stations.get(&ams.to_string());
        station.and_then(|s| s.trays.get(&slot.to_string())).map_or(String::new(), |tray| tray.filament_id.clone())
    }

    /// `any_loaded_filament_is_stringing_prone`
    pub fn prints_stringing_filament(&self) -> bool {
        let nozzle = |id| self.readiness.nozzles.iter().find(|n| n.id == id);
        let diameters: Vec<f32> =
            self.readiness.extruders.iter().filter_map(|e| nozzle(e.nozzle)).map(|n| n.diameter).collect();
        self.job_mapping.iter().filter(|slot| **slot != 0xFFFF).any(|slot| {
            let id = self.filament_at(i32::from(slot >> 8), i32::from(slot & 0xFF));
            diameters.iter().any(|d| *d > 0. && crate::is_stringing_prone_filament(&id, *d))
        })
    }

    /// `GetCurrentExtder`, the extruder the printer uses now.
    pub fn current_extruder(&self) -> i32 {
        int(&self.extruders["state"]).map_or(0, |bits| (bits >> 4) & 15)
    }

    /// The temperature of that extruder, or nothing when the printer reports extruders and none of them is in use.
    pub fn current_nozzle(&self) -> Option<f32> {
        let known = self.extruders["info"]
            .as_array()
            .is_none_or(|all| all.iter().any(|row| int(&row["id"]) == Some(self.current_extruder())));
        known.then_some(self.nozzle[0])
    }

    /// `GetTotalExtderCount`
    pub fn extruder_count(&self) -> i32 {
        int(&self.extruders["state"]).map_or(1, |bits| bits & 15)
    }
    /// `DevExtderSwitchState`: 2 while the printer changes its extruder, 3 when that failed.
    pub fn switch_state(&self) -> i32 {
        int(&self.extruders["state"]).map_or(0, |bits| (bits >> 12) & 7)
    }

    pub fn configure(&mut self, config: &PrinterConfig, firmware: &str) {
        self.decoder.configure(config.settings_for_firmware(firmware));
    }

    pub fn apply(&mut self, source: &str) -> Result<(), serde_json::Error> {
        self.apply_at(source, crate::camera::now_seconds())
    }

    pub fn apply_at(&mut self, source: &str, now: i64) -> Result<(), serde_json::Error> {
        self.apply_at_with_rack_flush(source, now, None)
    }

    pub fn apply_at_with_rack_flush(
        &mut self,
        source: &str,
        now: i64,
        flush: Option<&RackFlushData<'_>>,
    ) -> Result<(), serde_json::Error> {
        let Some(message) = self.decoder.restore(serde_json::from_str(source)?) else {
            return Ok(());
        };
        let info = &message["info"];
        if info["command"] == "get_capabilities" {
            self.print_options.apply_capabilities(&info["capabilities"]["flags"]);
        }
        if info["command"] == "get_version" {
            self.firmware.clear();
            for module in info["module"].as_array().into_iter().flatten() {
                if let Some(name) = module["name"].as_str() {
                    let available = if module.get("visible").is_some() && module.get("new_ver").is_some() {
                        string(module, "new_ver")
                    } else {
                        string(module, "sw_new_ver")
                    };
                    self.firmware.entry(name.to_owned()).or_insert_with(|| FirmwareModule {
                        product_name: string(module, "product_name"),
                        serial_number: string(module, "sn"),
                        hardware_version: string(module, "hw_ver"),
                        software_version: string(module, "sw_ver"),
                        available_version: available,
                        flags: int(&module["flag"]).unwrap_or_default(),
                    });
                }
            }
        }
        self.replies.extend(crate::errors::replies(&message));
        let print = &message["print"];
        if print["command"] == "push_status" {
            self.camera_state.apply(print, now);
            self.push_status(print);
            self.lan_controls.apply(print, now);
            self.print_options.apply(print, now, false);
            if let Some(mapping) = print["mapping"].as_array() {
                self.job_mapping = mapping.iter().map(|v| v.as_u64().unwrap_or(0xFFFF) as u16).collect();
            }
        }
        let xcam = &message["xcam"];
        if xcam["command"] == "xcam_control_set" {
            self.print_options.apply(xcam, now, true);
        }
        if let Some(flush) = flush {
            self.rack_mapping.apply_with_flush(print, flush);
        } else {
            self.rack_mapping.apply(print);
        }
        self.camera_state.apply_reply(&message["camera"], now);
        self.calibration.apply(print, self.supports_modern_calibration.then_some(&self.ams_inventory));
        Ok(())
    }

    pub fn supports_external_change_assist(&self) -> bool {
        self.external_change_assist.contains(&true)
    }

    fn push_status(&mut self, print: &Value) {
        self.received_status = true;
        self.axis.apply(print);
        if let Some(ids) = print["s_obj"].as_array() {
            self.skipped_objects = ids.iter().filter_map(int).collect();
        }
        if let Some(plate) = int(&print["plate_idx"]).or_else(|| print["plate_idx"].as_str().and_then(decimal_prefix)) {
            self.print_plate = Some(plate);
        }
        if let Some(flags) = print["fun"].as_str().filter(|flags| !flags.is_empty()) {
            let bits = u64::from_str_radix(flags.trim_start_matches("0x"), 16).unwrap_or_default();
            self.supports_modern_calibration = bits & (1 << 40) != 0;
            self.external_change_assist[0] = bits & (1 << 48) != 0;
            self.supports_nozzle_rack = bits & (1 << 60) != 0;
        }
        if let Some(flags) = print["fun2"].as_str().filter(|flags| !flags.is_empty()) {
            self.checks_track_switch = flags
                .as_bytes()
                .iter()
                .rev()
                .nth(4)
                .and_then(|digit| char::from(*digit).to_digit(16))
                .is_some_and(|digit| digit & 8 != 0);
            self.supports_remote_dry = flags
                .as_bytes()
                .iter()
                .rev()
                .nth(1)
                .and_then(|digit| char::from(*digit).to_digit(16))
                .is_some_and(|digit| digit & 2 != 0);
        }
        if let Some(flags) = int(&print["flag3"]) {
            self.supports_filament_edit_during_print = flags & (1 << 3) != 0;
            self.external_change_assist[1] = flags & (1 << 16) != 0;
        }
        self.track_switch.installed = self.has_filament_track_switch;
        self.track_switch.apply(print);
        self.has_filament_track_switch = self.track_switch.installed;
        self.storage.apply(print);
        self.readiness.apply(print);
        self.firmware_refresh_requested = self.upgrade.apply(print, self.lan_mode);
        self.nozzle_rack.apply(print);
        if let Some(value) = int(&print["mc_percent"]).or_else(|| print["mc_percent"].as_str().and_then(progress)) {
            self.progress = value;
        }
        if let Some(value) = int(&print["mc_print_stage"])
            .or_else(|| print["mc_print_stage"].as_str().map(|s| decimal_prefix(s).unwrap_or(0)))
        {
            self.stage = value;
        }
        if let Some(value) =
            int(&print["mc_remaining_time"]).or_else(|| print["mc_remaining_time"].as_str().and_then(decimal_prefix))
        {
            self.remaining_seconds = value.wrapping_mul(60);
        }
        if let Some(value) = int(&print["mc_print_error_code"]) {
            self.mc_print_error_code = value;
        }
        if let Some(value) = int(&print["print_error"]) {
            self.print_error = value;
        }
        if self.print_error <= 0 {
            self.error_snapshot.clear();
        } else if let Some(id) = print["err2"]["img_id"].as_str() {
            id.clone_into(&mut self.error_snapshot);
        }
        if let Some(value) = print["gcode_state"].as_str() {
            value.clone_into(&mut self.print_state);
        }
        if let Some(value) = int(&print["job_attr"]) {
            self.job_state = (value >> 4) & 15;
        }
        temperatures(print, &mut self.bed, ["bed_temper", "bed_target_temper"]);
        temperatures(print, &mut self.chamber, ["chamber_temper", "ctt"]);
        temperatures(print, &mut self.nozzle, ["nozzle_temper", "nozzle_target_temper"]);
        let device = &print["device"];
        if let Some(bits) = int(&device["bed_temp"]) {
            self.bed = unpack_temperatures(bits);
        }
        if let Some(bits) = int(&device["ctc"]["info"]["temp"]) {
            self.chamber = unpack_temperatures(bits);
        }
        if let Some(extruders) = device.get("extruder") {
            self.extruders.clone_from(extruders);
            self.filament_backup = extruders["info"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    let id = int(&row["id"])?;
                    let backup = row["filam_bak"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|id| id.as_i64().map(|id| id as u32).or_else(|| id.as_u64().map(|id| id as u32)))
                        .collect();
                    Some((id, backup))
                })
                .collect();
            if let Some(extruder) = int(&extruders["state"])
                .map(|bits| (bits >> 4) & 15)
                .and_then(|active| extruders["info"].as_array()?.iter().find(|ext| int(&ext["id"]) == Some(active)))
                && let Some(bits) = int(&extruder["temp"])
            {
                self.nozzle = unpack_temperatures(bits);
            }
        }
        if let (Some(diameter), Some(kind)) = (print.get("nozzle_diameter"), print["nozzle_type"].as_str()) {
            let diameter = if diameter.is_f64() {
                diameter.as_f64().unwrap_or_default() as f32
            } else {
                diameter.as_str().map_or(0.0, crate::calibration::float)
            };
            self.nozzles.retain(|nozzle| nozzle.id != 0);
            self.nozzles.push(NozzleReading {
                id: 0,
                diameter: (diameter * 10.0).round() / 10.0,
                nozzle_type: kind.into(),
            });
        }
        if let Some(nozzles) = device.get("nozzle") {
            self.nozzles = nozzles["info"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    Some(NozzleReading {
                        id: int(&row["id"])? & 15,
                        diameter: row["diameter"].as_f64()? as f32,
                        nozzle_type: row["type"].as_str()?.into(),
                    })
                })
                .collect();
        }
        if let Some(holder) = device.get("holder") {
            self.nozzle_holder.clone_from(holder);
        }
        if let Some(bits) = int(&print["fan_gear"]) {
            for (i, speed) in self.fans[..3].iter_mut().enumerate() {
                *speed = (bits >> (8 * i)) & 255;
            }
        } else {
            for (i, key) in ["cooling_fan_speed", "big_fan1_speed", "big_fan2_speed"].iter().enumerate() {
                self.fans[i] = print[*key]
                    .as_str()
                    .and_then(decimal_prefix)
                    .map_or(0, |speed| ((speed as f32 / 1.5).floor() * 25.5).round() as i32);
            }
        }
        if let Some(speed) = print["heatbreak_fan_speed"].as_str().and_then(decimal_prefix) {
            self.fans[3] = speed;
        }
        for report in print["lights_report"].as_array().into_iter().flatten() {
            match report["node"].as_str() {
                Some("chamber_light") => {
                    let Some(mode) = report["mode"].as_str() else { break };
                    self.chamber_light_on = matches!(mode, "on" | "flashing");
                }
                Some(_) => {}
                None => break,
            }
        }
        if let Some(hms) = print.get("hms") {
            self.hms = hms
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| Some(HmsItem::parse(int(&item["attr"])? as u32, int(&item["code"])? as u32)))
                .collect();
        }
        if let Some(camera) = print["ipcam"].as_object() {
            self.camera.extend(camera.iter().map(|(key, value)| (key.clone(), value.clone())));
        }
        if let Some(ams) = print.get("ams") {
            self.ams.clone_from(ams);
            self.ams_inventory.apply_report(
                ams,
                self.legacy_ams_lite,
                self.has_filament_track_switch,
                self.supports_remote_dry,
                false,
            );
        }
        if let Some(trays) = print.get("vir_slot").filter(|value| value.is_array()).or_else(|| print.get("vt_tray")) {
            self.external_trays.clone_from(trays);
        }
        for key in [
            "project_id",
            "profile_id",
            "subtask_id",
            "job_id",
            "gcode_file",
            "subtask_name",
            "layer_num",
            "total_layer_num",
            "ams_status",
        ] {
            if let Some(value) = print.get(key) {
                self.job.insert(key.into(), value.clone());
            }
        }
    }
}

#[test]
fn both_firmware_flags_enable_external_spool_changes() {
    for (fun, flag3, supported) in [("1000000000000", 0, true), ("0", 1 << 16, true), ("0", 0, false)] {
        let mut status = MachineStatus::default();
        status
            .apply(&serde_json::json!({"print":{"command":"push_status","fun":fun,"flag3":flag3}}).to_string())
            .unwrap();
        assert_eq!(status.supports_external_change_assist(), supported);
    }
}

fn unpack_temperatures(bits: i32) -> [f32; 2] {
    [(bits & 65535) as f32, ((bits >> 16) & 65535) as f32]
}

fn string(message: &Value, field: &str) -> String {
    message[field].as_str().unwrap_or_default().into()
}

fn temperatures(print: &Value, target: &mut [f32; 2], names: [&str; 2]) {
    for (value, name) in target.iter_mut().zip(names) {
        if let Some(number) = print[name].as_f64() {
            *value = number as f32;
        }
    }
}

pub(crate) fn int(value: &Value) -> Option<i32> {
    value.as_i64().map(|n| n as i32).or_else(|| value.as_u64().map(|n| n as i32))
}

fn progress(input: &str) -> Option<i32> {
    if input.starts_with('+') { None } else { input.parse().ok() }
}

pub(crate) fn decimal_prefix(input: &str) -> Option<i32> {
    let input = input.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let digits = input.trim_start_matches(['+', '-']).bytes().take_while(u8::is_ascii_digit).count();
    let sign = usize::from(input.starts_with(['+', '-']));
    input.get(..digits + sign)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_fields_do_not_stop_a_new_status_from_clearing_a_stale_error_image() {
        let mut state = MachineStatus::default();
        state.apply(r#"{"print":{"command":"push_status","print_error":3,"err2":{"img_id":"first"}}}"#).unwrap();
        assert_eq!(state.error_snapshot, "first");
        state.apply(r#"{"print":{"command":"push_status","print_error":0,"hms":[null,{"attr":[],"code":{}},{"attr":117571840,"code":131073}],"lights_report":[{}],"fan_gear":"broken"}}"#).unwrap();
        assert!(state.error_snapshot.is_empty());
        assert_eq!(state.hms.len(), 1);
        assert_eq!(state.hms[0].level, 2);
        assert!(state.apply("{").is_err());
        state.apply(r#"{"print":{"command":"push_status","mc_percent":"76"}}"#).unwrap();
        assert_eq!(state.progress, 76);
    }
}
