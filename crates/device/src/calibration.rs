//! Calibration result fields from GUI/DeviceCore/DevCalib.cpp.

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum NozzleFlow {
    Standard,
    HighFlow,
    TpuHighFlow,
    E3dHighFlow,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PressureAdvance {
    pub extruder_id: i32,
    pub nozzle_flow: NozzleFlow,
    pub tray_id: i32,
    pub ams_id: i32,
    pub slot_id: i32,
    pub cali_idx: i32,
    pub nozzle_pos: i32,
    pub nozzle_diameter: f32,
    pub nozzle_sn: String,
    pub filament_id: String,
    pub setting_id: String,
    pub name: String,
    pub k_value: f32,
    pub n_coef: f32,
    pub confidence: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FlowRatio {
    pub tray_id: i32,
    pub nozzle_diameter: f32,
    pub filament_id: String,
    pub setting_id: String,
    pub flow_ratio: f32,
    pub confidence: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum HistoryStatus {
    #[default]
    Idle,
    Requested,
    Waiting,
    Finished,
}

impl HistoryStatus {
    fn is_idle(&self) -> bool {
        *self == Self::Idle
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Calibration {
    pub pa_result: Vec<PressureAdvance>,
    pub pa_finished: bool,
    pub flow_result: Vec<FlowRatio>,
    pub flow_finished: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pa_history: Vec<PressureAdvance>,
    #[serde(skip_serializing_if = "HistoryStatus::is_idle")]
    pub pa_history_status: HistoryStatus,
}

impl Calibration {
    pub fn reset_pa_history(&mut self) {
        self.pa_history.clear();
        self.pa_history_status = HistoryStatus::Idle;
    }

    pub(crate) fn request_pa_history(&mut self) {
        self.pa_history.clear();
        self.pa_history_status = HistoryStatus::Requested;
    }

    pub(crate) fn apply(&mut self, report: &Value, modern: Option<&crate::AmsInventory>) {
        match report["command"].as_str() {
            Some("extrusion_cali_get_result") => {
                self.pa_finished =
                    !(report["result"] == "fail" && report.get("reason").is_some() && report.get("err_code").is_some());
                let rows = report["filaments"].as_array();
                self.pa_result = rows
                    .and_then(|items| {
                        items
                            .iter()
                            .map(|item| {
                                let mut row = pressure(item, report.get("nozzle_diameter"))?;
                                if let Some(inventory) = modern
                                    && item.get("tray_id").is_some()
                                {
                                    row.tray_id = inventory.tray_index(row.ams_id, row.slot_id).unwrap_or(-1);
                                }
                                Some(row)
                            })
                            .collect::<Option<Vec<_>>>()
                    })
                    .unwrap_or_default();
                self.pa_result.retain(|row| row.k_value >= 0.0 && row.k_value <= 10.0);
            }
            Some("extrusion_cali_get") if self.pa_history_status == HistoryStatus::Requested => {
                self.pa_history_status = if report["result"] == "fail" && report.get("reason").is_some() {
                    HistoryStatus::Waiting
                } else {
                    HistoryStatus::Finished
                };
                self.pa_history = report["filaments"]
                    .as_array()
                    .and_then(|items| items.iter().map(|item| pressure(item, report.get("nozzle_diameter"))).collect())
                    .unwrap_or_default();
                self.pa_history.retain(|row| row.k_value >= 0.0 && row.k_value <= 10.0);
            }
            Some("flowrate_get_result") => {
                self.flow_finished = true;
                self.flow_result = report["filaments"]
                    .as_array()
                    .and_then(|items| items.iter().map(flow).collect::<Option<Vec<_>>>())
                    .unwrap_or_default();
            }
            _ => {}
        }
    }
}

fn string(item: &Value, key: &str, fallback: &str) -> Option<String> {
    match item.get(key) {
        Some(value) => value.as_str().map(str::to_owned),
        None => Some(fallback.to_owned()),
    }
}

fn integer(item: &Value, key: &str, fallback: i32) -> Option<i32> {
    let Some(value) = item.get(key) else { return Some(fallback) };
    value
        .as_i64()
        .map(|n| n as i32)
        .or_else(|| value.as_u64().map(|n| n as i32))
        .or_else(|| value.as_f64().map(|n| n as i32))
}

pub(crate) fn float(input: &str) -> f32 {
    let bytes = input.as_bytes();
    let mut end = usize::from(bytes.first() == Some(&b'-'));
    let integer_start = end;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    let mut has_digits = end > integer_start;
    if bytes.get(end) == Some(&b'.') {
        end += 1;
        let decimal_start = end;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        has_digits |= end > decimal_start;
    }
    if !has_digits {
        return 0.0;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        let exponent_start = exponent;
        while bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
            exponent += 1;
        }
        if exponent > exponent_start {
            end = exponent;
        }
    }
    input[..end].parse().unwrap_or(0.0)
}

fn flexible(field: Option<&Value>, fallback: f32) -> f32 {
    match field {
        Some(Value::String(value)) => float(value),
        Some(Value::Number(value)) if value.is_f64() => value.as_f64().map_or(fallback, |n| n as f32),
        Some(Value::Number(value)) if value.is_i64() => value.as_i64().map_or(fallback, |n| n as i32 as f32),
        Some(Value::Number(value)) => value.as_u64().map_or(fallback, |n| n as i32 as f32),
        _ => fallback,
    }
}

fn pressure(row: &Value, diameter: Option<&Value>) -> Option<PressureAdvance> {
    if !row.is_object() {
        return None;
    }
    let nozzle = string(row, "nozzle_id", "HS00-0.4")?;
    let nozzle_flow = match nozzle.as_bytes().get(1).filter(|_| nozzle.len() >= 8) {
        Some(b'H') => NozzleFlow::HighFlow,
        Some(b'U') => NozzleFlow::TpuHighFlow,
        Some(b'B') => NozzleFlow::E3dHighFlow,
        _ => NozzleFlow::Standard,
    };
    Some(PressureAdvance {
        extruder_id: integer(row, "extruder_id", 0)?,
        nozzle_flow,
        tray_id: integer(row, "tray_id", 0)?,
        ams_id: integer(row, "ams_id", 0)?,
        slot_id: integer(row, "slot_id", 0)?,
        cali_idx: integer(row, "cali_idx", -1)?,
        nozzle_pos: integer(row, "nozzle_pos", -1)?,
        nozzle_diameter: flexible(row.get("nozzle_diameter").or(diameter), 0.4),
        nozzle_sn: string(row, "nozzle_sn", "")?,
        filament_id: string(row, "filament_id", "")?,
        setting_id: string(row, "setting_id", "")?,
        name: string(row, "name", "")?,
        k_value: flexible(row.get("k_value"), 0.0),
        n_coef: flexible(row.get("n_coef"), 0.0),
        confidence: integer(row, "confidence", 0)?,
    })
}

fn flow(row: &Value) -> Option<FlowRatio> {
    if !row.is_object() {
        return None;
    }
    Some(FlowRatio {
        tray_id: integer(row, "tray_id", 0)?,
        nozzle_diameter: float(&string(row, "nozzle_diameter", "")?),
        filament_id: string(row, "filament_id", "")?,
        setting_id: string(row, "setting_id", "")?,
        flow_ratio: float(&string(row, "flow_ratio", "")?),
        confidence: integer(row, "confidence", 0)?,
    })
}
