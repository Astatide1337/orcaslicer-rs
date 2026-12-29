//! Storage readings from DevStorage.cpp and preflight checks from SelectMachine.cpp.

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Storage {
    pub has_sdcard: bool,
    pub internal_free_kb: Option<i32>,
    pub internal_total_kb: Option<i32>,
    pub external_free_kb: Option<i32>,
    pub external_total_kb: Option<i32>,
}

impl Storage {
    pub(crate) fn apply(&mut self, status: &Value) {
        match status.get("sdcard") {
            Some(Value::Bool(value)) => self.has_sdcard = *value,
            Some(_) => return,
            None => self.has_sdcard = false,
        }
        let camera = &status["device"]["cam"];
        for (field, target) in [
            ("tl_internal_free_kb", &mut self.internal_free_kb),
            ("tl_internal_total_kb", &mut self.internal_total_kb),
            ("tl_external_free_kb", &mut self.external_free_kb),
            ("tl_external_total_kb", &mut self.external_total_kb),
        ] {
            if let Some(value) = camera.get(field) {
                let Some(count) = value.as_i64().and_then(|n| i32::try_from(n).ok()) else { break };
                *target = Some(count);
            }
        }
    }

    pub fn timelapse_storage_low(&self, storage: &str) -> bool {
        let free = if storage == "internal" { self.internal_free_kb } else { self.external_free_kb };
        free.is_some_and(|count| (0..20_480).contains(&count))
    }

    pub fn timelapse_requires_sdcard(&self, visible: bool, enabled: bool, kit: bool, internal: bool) -> bool {
        visible && enabled && !self.has_sdcard && !kit && !internal
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct NozzleRackState {
    pub reading_count: u8,
    pub reading_index: u8,
    pub status: i32,
    pub position: i32,
    pub calibration_status: i32,
}

impl Default for NozzleRackState {
    fn default() -> Self {
        Self { reading_count: 0, reading_index: 0, status: -1, position: 0, calibration_status: -1 }
    }
}

impl NozzleRackState {
    pub(crate) fn apply(&mut self, status: &Value) {
        if let Some(bits) = status["device"]["nozzle"]["state"].as_i64() {
            self.reading_count = ((bits >> 4) & 15) as u8;
            self.reading_index = ((bits >> 8) & 15) as u8;
        }
        if let Some(holder) = status["device"].get("holder") {
            self.status = holder["stat"].as_i64().filter(|value| (-1..10).contains(value)).unwrap_or(-1) as i32;
            self.position = holder["pos"].as_i64().filter(|value| (0..4).contains(value)).unwrap_or(0) as i32;
            if let Some(value) = holder["info"].as_i64().and_then(|n| i32::try_from(n).ok()) {
                self.calibration_status = value;
            }
        }
    }

    pub fn allow_print(&self, rack_supported: bool) -> bool {
        !rack_supported || self.reading_count == 0
    }
}
