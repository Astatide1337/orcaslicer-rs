//! AMS inventory reconciliation from GUI/DeviceCore/DevFilaSystem.cpp.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize)]
pub struct AmsInventory {
    pub station_bits: u64,
    pub tray_bits: u64,
    pub read_done_bits: u64,
    pub reading_bits: u64,
    pub branded_bits: u64,
    pub calibration_state: i32,
    pub version: i32,
    pub change_steps: Vec<i32>,
    pub detect_on_insert: Option<bool>,
    pub detect_on_power_up: Option<bool>,
    pub detect_remaining: Option<bool>,
    pub external: Vec<(i32, AmsTray)>,
    pub stations: BTreeMap<String, AmsStation>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AmsStation {
    pub kind: u8,
    pub extruders: [bool; 2],
    pub extruder_id: i32,
    pub switch_input: Option<u8>,
    pub drying: AmsDrying,
    pub exists: bool,
    pub name: String,
    pub temperature: Option<f32>,
    pub humidity_level: Option<i32>,
    pub humidity_percent: Option<i32>,
    pub dry_minutes: Option<i32>,
    pub trays: BTreeMap<String, AmsTray>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AmsDrying {
    pub status: Option<u8>,
    pub fan: [Option<u8>; 2],
    pub substatus: Option<u8>,
    pub settings: Option<(String, i32, i32)>,
    pub cannot_dry: Option<Vec<i32>>,
}

impl AmsDrying {
    pub fn is_drying(&self) -> bool {
        matches!(self.status, Some(1 | 2 | 5 | 6))
    }

    fn apply(&mut self, report: &Value, info: Option<u64>) {
        if let Some(bits) = info {
            self.status = Some(((bits >> 4) & 15) as u8);
            self.fan = [Some(((bits >> 18) & 3) as u8), Some(((bits >> 20) & 3) as u8)];
            self.substatus = Some(((bits >> 22) & 3) as u8);
        }
        if let Some(settings) = report.get("dry_setting") {
            self.settings = Some((
                text(settings, "dry_filament"),
                integer(&settings["dry_temperature"]).unwrap_or(-1),
                integer(&settings["dry_duration"]).unwrap_or(-1),
            ));
        }
        if let Some(reasons) = report.get("dry_sf_reason") {
            self.cannot_dry =
                Some(reasons.as_array().and_then(|values| values.iter().map(integer).collect()).unwrap_or_default());
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AmsTray {
    pub exists: bool,
    pub placeholder: bool,
    pub color: String,
    pub material: String,
    pub filament_id: String,
    pub setting_id: String,
    pub uuid: String,
    pub tag_uid: String,
    pub colors: Vec<String>,
    pub sub_brand: String,
    pub weight: String,
    pub diameter: String,
    pub temperature: String,
    pub time: String,
    pub bed_temp_type: String,
    pub bed_temp: String,
    pub nozzle_temp_min: String,
    pub nozzle_temp_max: String,
    pub xcam_info: String,
    pub color_type: i32,
    pub remaining: i32,
    pub k: f32,
    pub n: f32,
    pub calibration_index: Option<i32>,
}

pub(crate) fn hex(value: &Value) -> Option<u64> {
    let text = value.as_str()?.trim().trim_start_matches("0x").trim_start_matches("0X");
    u64::from_str_radix(text, 16).ok()
}

fn flag(bits: u64, position: i64) -> bool {
    (0..64).contains(&position) && bits & (1 << position) != 0
}

fn integer(value: &Value) -> Option<i32> {
    value.as_f64().map(|value| value as i32)
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().into()
}

fn protocol_id(value: &str) -> i64 {
    value.parse::<i32>().map_or(0, i64::from)
}

impl AmsInventory {
    /// Reverse lookup used by newer auto-calibration results. Walk the map in
    /// ascending printer tray order, as in DevFilaSystem::GetTrayIndexMap.
    pub fn tray_index(&self, station: i32, slot: i32) -> Option<i32> {
        self.tray_slots().into_iter().find_map(|(index, pair)| (pair == (station, slot)).then_some(index))
    }

    pub(crate) fn tray_slots(&self) -> BTreeMap<i32, (i32, i32)> {
        let mut indices = BTreeMap::from([(254, (254, 0)), (255, (255, 0))]);
        for (id, ams) in &self.stations {
            let Ok(id) = id.parse::<i32>() else { continue };
            for slot_id in ams.trays.keys() {
                let Ok(slot_id) = slot_id.parse::<i32>() else { continue };
                let index = match ams.kind {
                    4 => id,
                    5 => 24i32.wrapping_add(slot_id),
                    _ => id.wrapping_mul(4).wrapping_add(slot_id),
                };
                indices.insert(index, (id, slot_id));
            }
        }
        indices
    }

    /// Updates only inventories included in this status. Absent station or tray
    /// lists preserve the previous objects. Present arrays reconcile membership.
    pub fn apply(&mut self, ams: &Value, legacy_lite: bool, has_track_switch: bool) {
        self.apply_report(ams, legacy_lite, has_track_switch, false, false);
    }

    pub fn apply_report(
        &mut self,
        ams: &Value,
        legacy_lite: bool,
        has_track_switch: bool,
        remote_dry: bool,
        key_fields_only: bool,
    ) {
        let Some(stations) = ams["ams"].as_array() else { return };
        if let Some(bits) = hex(&ams["ams_exist_bits"]) {
            self.station_bits = bits;
        }
        if let Some(bits) = hex(&ams["tray_exist_bits"]) {
            self.tray_bits = bits;
        }
        if let Some(state) = integer(&ams["cali_stat"]) {
            self.calibration_state = state;
        }
        if key_fields_only {
            return;
        }
        self.change_steps =
            ams["cfs"].as_array().and_then(|items| items.iter().map(integer).collect()).unwrap_or_default();
        for (key, field) in [
            ("tray_read_done_bits", &mut self.read_done_bits),
            ("tray_reading_bits", &mut self.reading_bits),
            ("tray_is_bbl_bits", &mut self.branded_bits),
        ] {
            if let Some(bits) = hex(&ams[key]) {
                *field = bits;
            }
        }
        if let Some(version) = integer(&ams["version"]) {
            self.version = version;
        }
        for (key, field) in [
            ("insert_flag", &mut self.detect_on_insert),
            ("power_on_flag", &mut self.detect_on_power_up),
            ("calibrate_remain_flag", &mut self.detect_remaining),
        ] {
            if let Some(flag) = ams[key].as_bool() {
                *field = Some(flag);
            }
        }
        let mut previous = std::mem::take(&mut self.stations);
        for report in stations {
            let Some(id) = report["id"].as_str() else { continue };
            let info = hex(&report["info"]);
            let kind = info.map_or(if legacy_lite { 2 } else { 1 }, |bits| (bits & 15) as u8);
            let extruder = info.map_or(0, |bits| (bits >> 8) & 15);
            if extruder == 14 && !has_track_switch {
                continue;
            }
            let switch_input =
                (extruder == 14).then(|| ((info.unwrap_or_default() >> 24) & 15) as u8).filter(|input| *input <= 1);
            let both = switch_input.is_some();
            let mut station = self.stations.remove(id).or_else(|| previous.remove(id)).unwrap_or_default();
            station.kind = kind;
            station.extruder_id = if extruder == 14 { 0 } else { extruder as i32 };
            station.switch_input = switch_input;
            if remote_dry {
                station.drying.apply(report, info);
            }
            station.extruders = [both || extruder == 0, both || extruder == 1];
            let index = protocol_id(id);
            if !id.is_empty() {
                let bit = match kind {
                    0..=3 => index,
                    5 => 12,
                    _ => 4 + index - 128,
                };
                station.exists = flag(self.station_bits, bit);
            }
            station.name = text(report, "display_name");
            if let Some(value) = report["temp"].as_str() {
                station.temperature = Some(crate::calibration::float(value));
            }
            for (key, target) in
                [("humidity", &mut station.humidity_level), ("humidity_raw", &mut station.humidity_percent)]
            {
                if let Some(value) = report[key].as_str() {
                    *target = Some(protocol_id(value) as i32);
                }
            }
            if let Some(value) = integer(&report["dry_time"]) {
                station.dry_minutes = Some(value);
            }
            if let Some(trays) = report["tray"].as_array() {
                let mut old_trays = std::mem::take(&mut station.trays);
                for report in trays {
                    let Some(tray_id) = report["id"].as_str() else { continue };
                    let old = station.trays.remove(tray_id).or_else(|| old_trays.remove(tray_id));
                    let offset = protocol_id(tray_id);
                    let bit = match kind {
                        0..=3 => index * 4 + offset,
                        5 => 24 + offset,
                        _ => 16 + index - 128,
                    };
                    let tray = AmsTray::update(report, old.as_ref(), flag(self.tray_bits, bit));
                    station.trays.insert(tray_id.into(), tray);
                }
            }
            self.stations.insert(id.into(), station);
        }
    }
    /// Reconcile the pull-mode protocol used by non-Bambu printer agents.
    pub fn apply_agent(&mut self, data: &Value) {
        if let Some(units) = data["units"].as_array() {
            let mut previous = std::mem::take(&mut self.stations);
            for unit in units {
                let Some(id) = unit["id"].as_str().filter(|id| !id.is_empty()) else { continue };
                let mut station = self.stations.remove(id).or_else(|| previous.remove(id)).unwrap_or_default();
                station.kind = match unit["type"].as_str() {
                    Some("ams_lite" | "ams-lite") => 2,
                    Some("n3f") => 3,
                    Some("n3s") => 4,
                    _ => 1,
                };
                station.extruder_id = integer(&unit["extruder"]).unwrap_or_default();
                station.exists = true;
                station.temperature = unit["temperature"].as_f64().map(|value| value as f32);
                station.humidity_percent = Some(integer(&unit["humidity_percent"]).unwrap_or(-1));
                station.dry_minutes = Some(integer(&unit["dry_time_min"]).unwrap_or_default());
                let mut previous = std::mem::take(&mut station.trays);
                for slot in unit["slots"].as_array().into_iter().flatten().filter(|slot| slot.is_object()) {
                    let id = integer(&slot["index"]).unwrap_or(-1).to_string();
                    let mut tray = station.trays.remove(&id).or_else(|| previous.remove(&id)).unwrap_or_default();
                    tray.update_agent(slot);
                    tray.k = slot["k"].as_f64().unwrap_or_default() as f32;
                    if let Some(value) = slot["diameter_mm"].as_f64() {
                        tray.diameter = format!("{value:.6}");
                    }
                    if let Some(value) = integer(&slot["weight_g"]) {
                        tray.weight = value.to_string();
                    }
                    tray.colors = slot["colors"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                    tray.color_type = i32::from(tray.colors.len() > 1);
                    station.trays.insert(id, tray);
                }
                self.stations.insert(id.into(), station);
            }
        }
        if let Some(external) = data["external"].as_array() {
            self.external = external
                .iter()
                .filter(|item| item.is_object())
                .map(|item| {
                    let id = if integer(&item["extruder"]).unwrap_or_default() == 0 { 255 } else { 254 };
                    let mut tray = AmsTray::default();
                    tray.update_agent(item);
                    (id, tray)
                })
                .collect();
        }
    }
}

impl AmsTray {
    fn update_agent(&mut self, report: &Value) {
        self.exists = report["loaded"].as_bool().unwrap_or_default();
        self.material = text(report, "material");
        self.filament_id = text(report, "preset_id");
        if let Some(color) = report["color"].as_str().filter(|color| !color.is_empty()) {
            color.clone_into(&mut self.color);
        }
        self.nozzle_temp_min = integer(&report["nozzle_temp_min"]).unwrap_or_default().to_string();
        self.nozzle_temp_max = integer(&report["nozzle_temp_max"]).unwrap_or_default().to_string();
        self.remaining = integer(&report["remain_percent"]).unwrap_or(-1);
    }

    fn update(report: &Value, previous: Option<&Self>, exists: bool) -> Self {
        let (filament_id, material) = match (report["tray_info_idx"].as_str(), report["tray_type"].as_str()) {
            (Some(id), Some(kind)) => (
                id.into(),
                match (id, kind) {
                    ("GFS00", _) => "PLA-S",
                    ("GFS01", _) => "PA-S",
                    (_, kind) => kind,
                }
                .into(),
            ),
            _ => (String::new(), String::new()),
        };
        let color = match report["tray_color"].as_str() {
            Some("") => previous.map_or_else(String::new, |tray| tray.color.clone()),
            Some(value) => value.into(),
            None => String::new(),
        };
        let number = |key| report[key].as_f64().map(|v| v as f32);
        Self {
            exists,
            placeholder: report.get("tray_slot_placeholder").is_some(),
            color,
            material,
            filament_id,
            setting_id: report["setting_id"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| previous.map(|tray| tray.setting_id.clone()))
                .unwrap_or_default(),
            uuid: report["tray_uuid"].as_str().unwrap_or("0").into(),
            tag_uid: report["tag_uid"].as_str().unwrap_or("0").into(),
            colors: report["cols"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            sub_brand: text(report, "tray_sub_brands"),
            weight: text(report, "tray_weight"),
            diameter: text(report, "tray_diameter"),
            temperature: text(report, "tray_temp"),
            time: text(report, "tray_time"),
            bed_temp_type: text(report, "bed_temp_type"),
            bed_temp: text(report, "bed_temp"),
            nozzle_temp_min: text(report, "nozzle_temp_min"),
            nozzle_temp_max: text(report, "nozzle_temp_max"),
            xcam_info: text(report, "xcam_info"),
            color_type: integer(&report["ctype"]).unwrap_or(0),
            remaining: integer(&report["remain"]).unwrap_or(-1),
            k: number("k").or_else(|| previous.map(|tray| tray.k)).unwrap_or_default(),
            n: number("n").or_else(|| previous.map(|tray| tray.n)).unwrap_or_default(),
            calibration_index: integer(&report["cali_idx"])
                .or_else(|| previous.and_then(|tray| tray.calibration_index)),
        }
    }
}

/// Translate one printer backup word to the set of composite tray indices.
pub fn backup_tray_ids(group: u32) -> impl Iterator<Item = i32> {
    (0..28).filter(move |bit| group & (1 << bit) != 0).map(|bit| if (16..24).contains(&bit) { bit + 112 } else { bit })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn restores_slots_and_reconciles_removed_modules_across_reports() {
        let mut inventory = AmsInventory::default();
        inventory.apply(
            &json!({
                "ams_exist_bits":"1001","tray_exist_bits":"3000001",
                "ams":[{"id":"0","tray":[{"id":"0","tray_slot_placeholder":true},{"id":"1"}]},
                       {"id":"6","info":"5","tray":[{"id":"0"},{"id":"1"}]},
                       {"id":"7","info":"e01","tray":[{"id":"0"}]}]
            }),
            false,
            false,
        );
        assert_eq!(inventory.stations.len(), 2);
        assert!(inventory.stations["0"].trays["0"].placeholder);
        assert!(inventory.stations["6"].trays["1"].exists);
        assert_eq!(inventory.tray_index(6, 1), Some(25));
        assert_eq!(inventory.tray_index(254, 0), Some(254));

        inventory.apply(
            &json!({"ams":[{"id":"0","tray":[{"id":"0","tray_color":"ffffffFF",
            "tray_info_idx":"GFS01","tray_type":"Support","k":0.025}]}]}),
            false,
            false,
        );
        assert_eq!(inventory.stations.len(), 1);
        let tray = &inventory.stations["0"].trays["0"];
        assert!(tray.exists);
        assert!(!tray.placeholder);
        assert_eq!(tray.material, "PA-S");
        assert_eq!(inventory.stations["0"].trays.len(), 1);

        inventory.apply(&json!({"ams":[{"id":"0"}]}), false, false);
        assert_eq!(inventory.stations["0"].trays["0"].k, 0.025);
        inventory.apply(&json!({"ams":[]}), false, false);
        assert!(inventory.stations.is_empty());
    }
}
