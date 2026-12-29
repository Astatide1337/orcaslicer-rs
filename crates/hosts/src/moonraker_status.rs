//! Status cache and push_status messages from Utils/MoonrakerPrinterAgent.cpp.
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct MoonrakerStatus {
    cache: Value,
    pub objects: BTreeSet<String>,
    pub storage: bool,
    last_state: String,
}

impl MoonrakerStatus {
    pub fn update(&mut self, updates: &Value) {
        let Some(updates) = updates.as_object() else { return };
        for (object, fields) in updates {
            if let Some(fields) = fields.as_object() {
                let target = &mut self.cache[object];
                if !target.is_object() {
                    *target = json!({});
                }
                for (key, value) in fields {
                    target[key] = value.clone();
                }
            } else {
                self.cache[object] = fields.clone();
            }
        }
    }

    /// Returns whether to consider reporting, bypass throttling, and reconnect.
    pub(crate) fn notification(&mut self, message: &Value) -> (bool, bool, bool) {
        let mut changed = false;
        let mut critical = false;
        if message["result"]["status"].is_object() {
            self.update(&message["result"]["status"]);
            changed = true;
            critical = true;
        }
        match message["method"].as_str() {
            Some("notify_status_update") if message["params"][0].is_object() => {
                self.update(&message["params"][0]);
                changed = true;
            }
            Some("notify_klippy_ready") => {
                self.update(&json!({"print_stats":{"state":"standby"}}));
                return (true, true, false);
            }
            Some("notify_klippy_shutdown" | "notify_klippy_disconnected") => {
                self.update(&json!({"print_stats":{"state":"error"}}));
                return (true, true, message["method"] == "notify_klippy_disconnected");
            }
            _ => {}
        }
        let state = self.cache["print_stats"]["state"].as_str().unwrap_or_default();
        if changed && !critical && !state.is_empty() && state != self.last_state {
            self.last_state = state.to_owned();
            critical = true;
        }
        (changed, critical, false)
    }

    pub fn report(&self, timestamp: u64) -> Value {
        let stats = &self.cache["print_stats"];
        let state = stats["state"].as_str().unwrap_or_default();
        let gcode = match state.to_ascii_lowercase().as_str() {
            "printing" => "RUNNING",
            "paused" => "PAUSE",
            "complete" => "FINISH",
            "error" | "cancelled" => "FAILED",
            _ => "IDLE",
        };
        let stage = match state {
            "printing" => 1,
            "paused" => 2,
            "complete" => 3,
            "error" => 4,
            _ => 0,
        };
        let axes = self.cache["toolhead"]["homed_axes"].as_str().unwrap_or_default();
        let home = (i32::from(self.storage) << 8)
            | i32::from(axes.contains('X'))
            | (i32::from(axes.contains('Y')) << 1)
            | (i32::from(axes.contains('Z')) << 2);
        let mut print = json!({
            "command":"push_status", "msg":0, "support_mqtt_alive":true,
            "gcode_state":gcode, "mc_print_stage":stage, "mc_print_error_code":0, "print_error":0,
            "sdcard":self.storage, "home_flag": home,
            "nozzle_temp_range":[100,370], "bed_temp_range":[0,120], "support_send_to_sd":true,
            "support_bed_leveling": i32::from(self.objects.contains("probe") || self.objects.contains("bed_mesh")),
        });
        let extruder = self.cache.get("extruder").filter(|v| v.is_object()).or_else(|| {
            self.cache
                .as_object()?
                .iter()
                .find_map(|(key, value)| (key.starts_with("extruder") && value.is_object()).then_some(value))
        });
        for (object, actual, target) in [
            (extruder, "nozzle_temper", "nozzle_target_temper"),
            (self.cache.get("heater_bed"), "bed_temper", "bed_target_temper"),
        ] {
            if let Some(object) = object {
                for (field, output) in [("temperature", actual), ("target", target)] {
                    if let Some(number) = object[field].as_f64() {
                        print[output] = json!(f64::from(number as f32));
                    }
                }
            }
        }
        let fan = &self.cache["fan"];
        if let Some(speed) = fan["speed"]
            .as_f64()
            .map(|n| if n <= 1. { n * 255. } else { n })
            .or_else(|| fan["power"].as_f64().map(|n| n * 255.))
        {
            print["fan_gear"] = json!(((speed + 0.5) as i32).clamp(0, 255));
        }
        if let Some(filename) = stats.get("filename") {
            print["gcode_file"] = filename.clone();
            if filename.is_string() {
                print["subtask_name"] = filename.clone();
            }
        }
        if let Some(progress) = self.cache["virtual_sdcard"]["progress"].as_f64().filter(|p| *p >= 0.) {
            print["mc_percent"] = json!(((progress * 100. + 0.5) as i32).clamp(0, 100));
        }
        if let (Some(total), Some(elapsed)) = (stats["total_duration"].as_f64(), stats["print_duration"].as_f64())
            && total > 0.
            && elapsed >= 0.
        {
            print["mc_remaining_time"] = json!((((total - elapsed) / 60.) as i32).max(0));
        }
        json!({"print":print,"t_utc":timestamp})
    }
}
