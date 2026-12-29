//! AMS inventory reconciliation from GUI/DeviceCore/DevFilaSystem.cpp.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize)]
pub struct AmsInventory {
    pub station_bits: u64,
    pub tray_bits: u64,
    pub stations: BTreeMap<String, AmsStation>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AmsStation {
    pub kind: u8,
    pub extruders: [bool; 2],
    pub exists: bool,
    pub name: String,
    pub temperature: Option<f32>,
    pub humidity_level: Option<i32>,
    pub humidity_percent: Option<i32>,
    pub dry_minutes: Option<i32>,
    pub trays: BTreeMap<String, AmsTray>,
}

#[derive(Clone, Debug, Serialize)]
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
    pub color_type: i32,
    pub remaining: i32,
    pub k: f32,
    pub n: f32,
    pub calibration_index: Option<i32>,
}

fn hex(value: &Value) -> Option<u64> {
    let text = value.as_str()?.trim().trim_start_matches("0x").trim_start_matches("0X");
    u64::from_str_radix(text, 16).ok()
}

fn flag(bits: u64, position: i64) -> bool {
    (0..64).contains(&position) && bits & (1 << position) != 0
}

fn integer(value: &Value) -> Option<i32> {
    value.as_i64().and_then(|n| i32::try_from(n).ok())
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
        indices.into_iter().find_map(|(index, pair)| (pair == (station, slot)).then_some(index))
    }

    /// Updates only inventories included in this status. Absent station or tray
    /// lists preserve the previous objects. Present arrays reconcile membership.
    pub fn apply(&mut self, ams: &Value, legacy_lite: bool, has_track_switch: bool) {
        let Some(stations) = ams["ams"].as_array() else { return };
        if let Some(bits) = hex(&ams["ams_exist_bits"]) {
            self.station_bits = bits;
        }
        if let Some(bits) = hex(&ams["tray_exist_bits"]) {
            self.tray_bits = bits;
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
            let both = extruder == 14 && info.is_some_and(|bits| (bits >> 24) & 15 <= 1);
            let mut station = self.stations.remove(id).or_else(|| previous.remove(id)).unwrap_or_default();
            station.kind = kind;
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
                station.temperature = value.parse::<f32>().ok().filter(|v| v.is_finite());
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
}

impl AmsTray {
    fn update(report: &Value, previous: Option<&Self>, exists: bool) -> Self {
        let (filament_id, material) = match (report["tray_info_idx"].as_str(), report["tray_type"].as_str()) {
            (Some(id), Some(kind)) => (
                id.into(),
                match (id, kind) {
                    ("GFS00", _) | (_, "Sup.PLA" | "Support W") => "PLA-S",
                    ("GFS01", _) | (_, "Sup.PA" | "Support G") => "PA-S",
                    (_, "Sup.ABS") => "ABS-S",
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
            color_type: integer(&report["ctype"]).unwrap_or(0),
            remaining: integer(&report["remain"]).unwrap_or(-1),
            k: number("k").or_else(|| previous.map(|tray| tray.k)).unwrap_or_default(),
            n: number("n").or_else(|| previous.map(|tray| tray.n)).unwrap_or_default(),
            calibration_index: integer(&report["cali_idx"])
                .or_else(|| previous.and_then(|tray| tray.calibration_index)),
        }
    }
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
