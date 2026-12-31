//! What a printer tells about whether it can start a print, from DeviceManager.cpp parse_json and parse_new_info.
use serde::Serialize;
use serde_json::Value;

use crate::{NozzleFlow, inventory::hex, status::int};

/// The state of the printer's card, DevStorage::SdcardState.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum SdCard {
    #[default]
    Missing,
    Normal,
    Abnormal,
    ReadOnly,
}
impl SdCard {
    fn from_bits(bits: u64) -> Self {
        [Self::Missing, Self::Normal, Self::Abnormal, Self::ReadOnly][(bits & 3) as usize]
    }
}

/// A nozzle at an extruder or on the rack, DevNozzle.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Nozzle {
    pub id: i32,
    pub diameter: f32,
    /// None when the printer reports that it does not know.
    pub flow: Option<NozzleFlow>,
    /// The name in the settings, such as `hardened_steel`. Empty when unknown.
    pub material: &'static str,
    pub status: i32,
    #[serde(skip)]
    pub rack_material: String,
    #[serde(skip)]
    pub rack_color: String,
    #[serde(skip)]
    pub wear: f32,
}
impl Nozzle {
    /// `s_parse_nozzle_type`
    pub(crate) fn new(id: i32, diameter: f32, kind: &str, status: i32) -> Self {
        let mut nozzle = Self { id, diameter, flow: Some(NozzleFlow::Standard), status, ..Self::default() };
        const NAMES: [&str; 5] = ["hardened_steel", "stainless_steel", "tungsten_carbide", "brass", "E3D"];
        if let Some(name) = NAMES.iter().find(|n| **n == kind) {
            nozzle.material = name;
        } else if kind == "N/A" {
            nozzle.flow = None;
        } else if kind.len() >= 4 && kind != "undefine" && kind.is_ascii() {
            nozzle.flow = match &kind[1..2] {
                "H" | "E" => Some(NozzleFlow::HighFlow),
                "U" => Some(NozzleFlow::TpuHighFlow),
                "B" => Some(NozzleFlow::E3dHighFlow),
                _ => nozzle.flow,
            };
            nozzle.material = match &kind[2..4] {
                "00" => "stainless_steel",
                "01" => "hardened_steel",
                "05" => "tungsten_carbide",
                _ => "",
            };
        }
        nozzle
    }
    pub fn reliable(&self) -> bool {
        self.status & 1 == 0
    }
    pub fn abnormal(&self) -> bool {
        (self.status >> 1) & 3 == 1
    }
    pub fn unknown(&self) -> bool {
        (self.status >> 1) & 3 == 2
    }
    /// `Print::get_hrc_by_nozzle_type` with resources/info/nozzle_info.json
    pub fn hardness(&self) -> i32 {
        match self.material {
            "hardened_steel" | "E3D" => 55,
            "stainless_steel" => 20,
            "tungsten_carbide" => 85,
            "brass" => 2,
            _ => 0,
        }
    }
    /// `format_steel_name`
    pub fn steel(&self) -> &'static str {
        match self.material {
            "hardened_steel" => "Hardened Steel",
            "stainless_steel" => "Stainless Steel",
            "tungsten_carbide" => "Tungsten Carbide",
            _ => "Unknown",
        }
    }
}

/// An extruder of the printer with the filament in it, DevExtder.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Extruder {
    pub id: i32,
    /// The nozzle it has now.
    pub nozzle: i32,
    pub has_filament: bool,
    /// The station and slot of the filament in it.
    pub slot: Option<(i32, i32)>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Readiness {
    /// The printer sends the newer kind of report, `is_enable_np`.
    pub new_reports: bool,
    /// Both support and installation are required for the P1 upgrade exception.
    #[serde(skip)]
    pub upgraded: bool,
    reports_flow: bool,
    pub card: SdCard,
    /// 1 for printing, other values for the laser and the cutter.
    pub mode: i32,
    pub changing_filament: bool,
    /// What the printer does now, `stg_cur`.
    pub stage: i32,
    pub prints_from_memory: bool,
    pub timelapse_kit: bool,
    pub internal_timelapse: bool,
    pub tpu_at_left: Option<bool>,
    pub shares_pressure_advance: bool,
    /// From the settings of the printer model, the home flags and the newer report.
    flow_calibration: [Option<bool>; 3],
    many_colors: bool,
    newer_ams: bool,
    /// The cooling fan for the toolhead is known but not in place.
    pub fan_missing: bool,
    pub extruder_count: i32,
    pub extruders: Vec<Extruder>,
    pub nozzles: Vec<Nozzle>,
    pub rack: Vec<Nozzle>,
    #[serde(skip)]
    pub rack_replacement: Option<i32>,
}
impl Default for Readiness {
    fn default() -> Self {
        Self {
            new_reports: false,
            upgraded: false,
            reports_flow: false,
            card: SdCard::Missing,
            mode: 1,
            changing_filament: false,
            stage: 0,
            prints_from_memory: false,
            timelapse_kit: false,
            internal_timelapse: false,
            tpu_at_left: None,
            shares_pressure_advance: false,
            flow_calibration: [None; 3],
            many_colors: false,
            newer_ams: false,
            fan_missing: false,
            extruder_count: 1,
            extruders: vec![Extruder::default()],
            nozzles: vec![],
            rack: vec![],
            rack_replacement: None,
        }
    }
}

fn station(tray: i32) -> (i32, i32) {
    (if (0x80..=0x87).contains(&tray) { tray } else { tray >> 2 }, tray & 3)
}

impl Readiness {
    /// Whether the printer knows if its nozzles have a high flow.
    pub fn knows_flow(&self) -> bool {
        self.new_reports || self.reports_flow
    }

    /// `is_support_pa_calibration`
    pub fn calibrates_flow(&self, series: &str) -> bool {
        let [model, home, report] = self.flow_calibration;
        let known = model.unwrap_or(false);
        let reported = report.or(home.filter(|_| series != "series_n" || !known));
        reported.map_or(known, |on| on && series != "series_p1p")
    }

    /// `get_max_filament_color_count`, but at least 16. None when the firmware takes any number.
    pub fn color_limit(&self) -> Option<usize> {
        (!self.newer_ams && !self.new_reports).then_some(if self.many_colors { 32 } else { 16 })
    }

    pub(crate) fn apply(&mut self, print: &Value) {
        let device = &print["device"];
        match print.get("sdcard") {
            Some(Value::Bool(on)) => self.card = if *on { SdCard::Normal } else { SdCard::Missing },
            None => self.card = SdCard::Missing,
            _ => {}
        }
        if let Some(on) = print["support_flow_calibration"].as_bool() {
            self.flow_calibration[0] = Some(on);
        }
        if let Some(flags) = print["home_flag"].as_i64() {
            self.upgraded = (flags >> 26) & 3 == 3;
            self.card = SdCard::from_bits((flags >> 8) as u64);
            self.flow_calibration[1] = Some(flags & (1 << 16) != 0);
        }
        if let Some(flags) = int(&print["flag3"]) {
            self.newer_ams = flags & (1 << 9) != 0;
            self.many_colors = flags & (1 << 17) != 0;
        }
        if let Some(stage) = int(&print["stg_cur"]) {
            self.stage = stage;
        }
        if let Some(status) = int(&print["ams_status"]) {
            self.changing_filament = (status >> 8) & 255 == 1;
        }
        self.apply_older_nozzle(print);
        self.new_reports = ["cfg", "fun", "aux", "stat"].iter().all(|key| print.get(key).is_some());
        if self.new_reports {
            self.apply_newer(print, device);
        }
    }

    /// Reports that know only one extruder.
    fn apply_older_nozzle(&mut self, print: &Value) {
        if let (Some(diameter), Some(kind)) = (print.get("nozzle_diameter"), print.get("nozzle_type")) {
            let diameter = if diameter.is_f64() {
                diameter.as_f64().unwrap_or_default() as f32
            } else {
                diameter.as_str().map_or(0., crate::calibration::float)
            };
            let mut nozzle = Nozzle::new(0, (diameter * 10.).round() / 10., kind.as_str().unwrap_or_default(), 0);
            if let Some(flags) = int(&print["flag3"]) {
                self.reports_flow = true;
                nozzle.flow = Some(NozzleFlow::Standard);
                if (flags >> 10) & 7 == 1 {
                    (nozzle.flow, nozzle.material) = (Some(NozzleFlow::HighFlow), "E3D");
                }
            }
            self.nozzles.retain(|n| n.id != 0);
            self.nozzles.push(nozzle);
        }
        if self.extruder_count == 1
            && let Some(extruder) = self.extruders.first_mut()
        {
            if let Some(state) = int(&print["hw_switch_state"]) {
                extruder.has_filament = state != 0;
            }
            let tray = print["ams"]["tray_now"].as_str().filter(|text| !text.is_empty());
            if let Some(tray) = tray.map(|text| crate::status::decimal_prefix(text).unwrap_or(0)) {
                extruder.slot = match tray {
                    255 => None,
                    254 => Some((255, 0)),
                    _ => Some(station(tray)),
                };
            }
        }
    }

    fn apply_newer(&mut self, print: &Value, device: &Value) {
        if let Some(flags) = hex(&print["fun"]) {
            self.upgraded = flags & (1 << 14) != 0 && hex(&print["cfg"]).is_some_and(|v| v & (1 << 25) != 0);
            self.flow_calibration[2] = Some(flags & (1 << 7) != 0);
            self.internal_timelapse = flags & (1 << 28) != 0;
        }
        // This one may be longer than a number can be.
        if let Some(text) = print["fun2"].as_str().filter(|text| !text.is_empty())
            && let Some(flags) = text.get(text.len().saturating_sub(16)..).and_then(|t| hex(&t.into()))
        {
            self.prints_from_memory = flags & 1 != 0;
            self.shares_pressure_advance = flags & (1 << 3) != 0;
            self.tpu_at_left = Some(flags & (1 << 7) != 0);
        }
        if let Some(flags) = hex(&print["aux"]) {
            self.card = SdCard::from_bits(flags >> 12);
            self.timelapse_kit = flags & (1 << 26) != 0;
        }
        if let Some(mode) = int(&device["type"]) {
            self.mode = mode;
        }
        if let Some(tool) = device.get("ext_tool") {
            self.fan_missing = tool["type"] == "F000" && int(&tool["mount_3d"]) != Some(1);
        }
        if let Some(target) = int(&device["nozzle"]["tar_id"]) {
            self.rack_replacement = (target >= 16).then_some(target);
        }
        if let Some(list) = device["nozzle"]["info"].as_array() {
            (self.nozzles, self.rack) = (vec![], vec![]);
            for row in list {
                let Some(id) = int(&row["id"]) else { continue };
                let mut nozzle = Nozzle::new(
                    id & 15,
                    row["diameter"].as_f64().unwrap_or_default() as f32,
                    row["type"].as_str().unwrap_or_default(),
                    int(&row["stat"]).unwrap_or(0),
                );
                nozzle.rack_material = row["fila_id"].as_str().unwrap_or_default().to_owned();
                nozzle.rack_color = row["color_m"].as_str().unwrap_or_default().to_owned();
                nozzle.wear = row["wear"].as_f64().unwrap_or_default() as f32;
                let list = if (id >> 4) & 15 == 1 { &mut self.rack } else { &mut self.nozzles };
                list.retain(|n| n.id != nozzle.id);
                list.push(nozzle);
            }
        }
        if let Some(list) = device["extruder"]["info"].as_array() {
            self.extruder_count = int(&device["extruder"]["state"]).unwrap_or(0) & 15;
            self.extruders = list
                .iter()
                .map(|row| {
                    let get = |key| int(&row[key]).unwrap_or(0);
                    Extruder {
                        id: get("id"),
                        nozzle: get("hnow"),
                        has_filament: get("info") & 2 != 0,
                        slot: Some(((get("snow") >> 8) & 255, get("snow") & 255)),
                    }
                })
                .collect();
        }
    }
}

#[test]
fn upgrade_kit_needs_support_and_installation() {
    let mut status = Readiness::default();
    for mask in [3, 2, 1, 0] {
        status.apply(&serde_json::json!({"home_flag":mask << 26}));
        assert_eq!(status.upgraded, mask == 3);
        status.apply(&serde_json::json!({"fun":format!("{:x}",(mask & 2) << 13),
            "cfg":format!("{:x}",(mask & 1) << 25), "aux":"0", "stat":"0"}));
        assert_eq!(status.upgraded, mask == 3);
    }
}
