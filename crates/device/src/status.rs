//! Headless device push-status fields from GUI/DeviceManager.cpp and DeviceCore.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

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

#[derive(Clone, Debug, Default, Serialize)]
pub struct MachineStatus {
    pub progress: i32,
    pub remaining_seconds: i32,
    pub stage: i32,
    pub print_error: i32,
    pub error_snapshot: String,
    pub print_state: String,
    pub job_state: i32,
    pub bed: [f32; 2],
    pub chamber: [f32; 2],
    pub nozzle: [f32; 2],
    pub fans: [i32; 4],
    pub chamber_light_on: bool,
    pub hms: Vec<HmsItem>,
    pub firmware: BTreeMap<String, Value>,
    pub camera: BTreeMap<String, Value>,
    pub ams: Value,
    pub external_trays: Value,
    pub nozzles: Value,
    pub calibration_reply: Value,
    pub job: BTreeMap<String, Value>,
}

impl MachineStatus {
    /// Formats the active print error using the UI's four-digit groups.
    pub fn print_error_code(&self) -> String {
        let code = self.print_error as u32;
        format!("{:04X}-{:04X}", code >> 16, code & 0xffff)
    }

    pub fn apply(&mut self, source: &str) -> Result<(), serde_json::Error> {
        let message: Value = serde_json::from_str(source)?;
        let info = &message["info"];
        if info["command"] == "get_version" {
            self.firmware.clear();
            for module in info["module"].as_array().into_iter().flatten() {
                if let Some(name) = module["name"].as_str() {
                    self.firmware.entry(name.to_owned()).or_insert_with(|| module.clone());
                }
            }
        }
        let print = &message["print"];
        match print["command"].as_str() {
            Some("push_status") => self.push_status(print),
            Some("extrusion_cali_get_result" | "flowrate_get_result" | "extrusion_cali_get") => {
                self.calibration_reply = print.clone();
            }
            _ => {}
        }
        Ok(())
    }

    fn push_status(&mut self, print: &Value) {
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
            self.bed = [(bits & 65535) as f32, ((bits >> 16) & 65535) as f32];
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
        for (key, target) in
            [("ams", &mut self.ams), ("vt_tray", &mut self.external_trays), ("extruder", &mut self.nozzles)]
        {
            if let Some(field) = print.get(key) {
                target.clone_from(field);
            }
        }
        for key in
            ["project_id", "profile_id", "subtask_id", "gcode_file", "subtask_name", "layer_num", "total_layer_num"]
        {
            if let Some(value) = print.get(key) {
                self.job.insert(key.into(), value.clone());
            }
        }
    }
}

fn temperatures(print: &Value, target: &mut [f32; 2], names: [&str; 2]) {
    for (value, name) in target.iter_mut().zip(names) {
        if let Some(number) = print[name].as_f64() {
            *value = number as f32;
        }
    }
}

fn int(value: &Value) -> Option<i32> {
    value.as_i64().map(|n| n as i32).or_else(|| value.as_u64().map(|n| n as i32))
}

fn progress(input: &str) -> Option<i32> {
    if input.starts_with('+') { None } else { input.parse().ok() }
}

fn decimal_prefix(input: &str) -> Option<i32> {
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
