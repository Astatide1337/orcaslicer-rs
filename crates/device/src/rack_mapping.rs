//! Rack protocol from DevMappingNozzle.cpp and its SelectMachine send gates.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Value, json};

use crate::{Device, DispatchError, NozzleFlow, Transport};

#[derive(Clone, Debug, PartialEq)]
pub struct LogicalNozzle {
    pub group: i32,
    pub extruder: i32,
    pub diameter: String,
    pub flow: NozzleFlow,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MappingFilament {
    pub id: u8,
    pub ams: u8,
    pub slot: u8,
    pub category: String,
    pub color: String,
    pub nozzles: Vec<LogicalNozzle>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhysicalNozzle {
    pub position: i32,
    pub diameter: String,
    pub flow: String,
    pub wear: f32,
    pub category: String,
    pub color: String,
}

#[derive(Clone, PartialEq)]
pub enum RackMappingRequest {
    Static {
        sequence: Vec<u8>,
        filaments: Vec<MappingFilament>,
        inventory: Vec<PhysicalNozzle>,
        calibration: i32,
        pa_value: i32,
    },
    Dynamic(Vec<LogicalNozzle>),
}

/// Slicing results and installed nozzles required to estimate material waste.
pub struct RackFlushData<'a> {
    pub changes: &'a [i32],
    pub groups: &'a BTreeMap<i32, Vec<LogicalNozzle>>,
    pub nozzles: &'a BTreeMap<i32, usize>,
    pub volume: &'a [Vec<Vec<f32>>],
    pub replacement: Option<i32>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RackMapping {
    pub pending: Option<String>,
    pub result: String,
    pub reason: String,
    pub errno: i32,
    pub detail: Value,
    pub kind: String,
    pub version: i32,
    pub positions: BTreeMap<i32, i32>,
    #[serde(skip)]
    pub raw_positions: Option<Vec<i32>>,
    #[serde(skip)]
    pub base_weight: Option<f32>,
    #[serde(skip)]
    pub current_weight: Option<f32>,
}

impl RackMapping {
    pub fn clear(&mut self) {
        let raw_positions = self.raw_positions.take().map(|_| Vec::new());
        *self = Self { raw_positions, ..Self::default() };
    }

    pub fn request(
        &mut self,
        sequence_id: i32,
        request: RackMappingRequest,
        replacement: Option<i32>,
    ) -> Option<Value> {
        self.clear();
        let id = sequence_id.to_string();
        let mut print = json!({"command":"get_auto_nozzle_mapping","sequence_id":id});
        match request {
            RackMappingRequest::Static { sequence, filaments, inventory, calibration, pa_value } => {
                if filaments.is_empty() || filaments.iter().any(|fila| fila.id >= 32) {
                    return None;
                }
                print["calibration"] = json!(calibration);
                print["extrude_cali_manual_mode"] = json!(pa_value);
                let mut order = vec![-1; sequence.iter().max().map_or(1, |id| usize::from(*id) + 2)];
                for (index, filament) in sequence.into_iter().enumerate() {
                    let place = &mut order[usize::from(filament) + 1];
                    if *place == -1 {
                        *place = index as i32;
                    }
                }
                print["filament_seq"] = json!(order);
                let mut ams = [0xffff; 33];
                let mut info = Vec::new();
                for filament in filaments {
                    ams[usize::from(filament.id) + 1] = (u32::from(filament.ams) << 8) | u32::from(filament.slot);
                    for nozzle in filament.nozzles {
                        info.push(
                            json!({"id":i32::from(filament.id)+1, "direction":if nozzle.extruder == 0 { 1 } else { 2 },
                            "group":nozzle.group,"nozzle_d":diameter(&nozzle.diameter),
                            "nozzle_v":if nozzle.flow == NozzleFlow::HighFlow { "High Flow" } else { "Standard" },
                            "cate":filament.category,"color":filament.color}),
                        );
                    }
                }
                print["ams_mapping"] = json!(ams.as_slice());
                print["fila_info"] = array_or_null(info);
                print["nozzle_info"] = array_or_null(
                    inventory
                        .into_iter()
                        .map(|nozzle| {
                            json!({
                                "pos":if nozzle.position == 0 { replacement.unwrap_or(0) } else { nozzle.position },
                                "nozzle_d":diameter(&nozzle.diameter),"nozzle_v":nozzle.flow,"wear":f64::from(nozzle.wear),
                                "cate":nozzle.category,"color":nozzle.color,
                            })
                        })
                        .collect(),
                );
            }
            RackMappingRequest::Dynamic(nozzles) => {
                let mut seen = BTreeSet::new();
                let mut groups = Vec::new();
                for nozzle in nozzles {
                    if !seen.insert(nozzle.group) {
                        continue;
                    }
                    let Ok(diameter) = nozzle.diameter.parse::<f32>() else { continue };
                    if !diameter.is_finite() {
                        continue;
                    }
                    let flow = match nozzle.flow {
                        NozzleFlow::Standard => "Standard",
                        NozzleFlow::HighFlow => "High Flow",
                        NozzleFlow::TpuHighFlow => "TPU Flow",
                        NozzleFlow::E3dHighFlow => continue,
                    };
                    groups
                        .push(json!({"id":nozzle.group,"ext":nozzle.extruder+1,"dia":f64::from(diameter),"vol":flow}));
                }
                print["group_info"] = array_or_null(groups);
                print["version"] = json!(1);
            }
        }
        self.pending = Some(id);
        Some(json!({"print":print}))
    }

    pub fn apply(&mut self, print: &Value) -> bool {
        if print["command"] != "get_auto_nozzle_mapping"
            || !self.pending.as_deref().is_some_and(|id| print["sequence_id"] == id)
        {
            return false;
        }
        self.clear();
        for (key, field) in [("result", &mut self.result), ("reason", &mut self.reason), ("type", &mut self.kind)] {
            if let Some(value) = print[key].as_str() {
                value.clone_into(field);
            }
        }
        self.errno = print["errno"].as_i64().unwrap_or_default() as i32;
        self.version = print["version"].as_i64().unwrap_or_default() as i32;
        self.detail = print["detail"].clone();
        if let Some(mapping) = print["mapping"].as_array() {
            self.positions = mapping
                .iter()
                .enumerate()
                .filter_map(|(index, value)| Some((i32::try_from(index).ok()?, i32::try_from(value.as_i64()?).ok()?)))
                .collect();
            self.raw_positions = mapping.iter().map(|value| i32::try_from(value.as_i64()?).ok()).collect();
        }
        true
    }

    pub fn apply_with_flush(&mut self, print: &Value, flush: &RackFlushData<'_>) -> bool {
        if !self.apply(print) {
            return false;
        }
        self.base_weight = self.flush_weight(flush);
        true
    }

    pub fn set_manual_position(&mut self, filament: i32, position: i32, flush: &RackFlushData<'_>) {
        let position = if position == 0 { flush.replacement.unwrap_or(0) } else { position };
        if *self.positions.entry(filament).or_default() != position {
            self.positions.insert(filament, position);
            self.current_weight = self.flush_weight(flush);
        }
        if let Ok(index) = usize::try_from(filament)
            && let Some(raw) = self.raw_positions.as_mut().and_then(|mapping| mapping.get_mut(index))
        {
            *raw = position;
        }
    }

    pub fn flush_weight(&self, data: &RackFlushData<'_>) -> Option<f32> {
        if data.changes.is_empty() {
            return None;
        }
        let mut total = 0.0f32;
        let mut last_in_nozzle = BTreeMap::new();
        for &fila in data.changes {
            let groups = data.groups.get(&fila).map(Vec::as_slice).unwrap_or_default();
            let positions = self.positions_for(fila, groups, data.replacement);
            let Some(&pos) = positions.first().filter(|&&pos| pos != -1) else { continue };
            let Some(&extruder) = data.nozzles.get(&pos) else { continue };
            if let Some(last) = last_in_nozzle.insert(pos, fila)
                && last != fila
                && let (Ok(last), Ok(fila)) = (usize::try_from(last), usize::try_from(fila))
                && let Some(value) =
                    data.volume.get(extruder).and_then(|row| row.get(last)).and_then(|row| row.get(fila))
            {
                total += value;
            }
        }
        Some((f64::from(total) * 1.26 * 0.001) as f32)
    }

    pub fn positions_for(&self, filament: i32, groups: &[LogicalNozzle], replacement: Option<i32>) -> Vec<i32> {
        let pos =
            |index| self.positions.get(&index).copied().map(|value| if Some(value) == replacement { 0 } else { value });
        match self.version {
            0 if self.positions.contains_key(&filament) => pos(filament).into_iter().collect(),
            0 => {
                let mut extruders = groups.iter().map(|group| group.extruder).filter(|extruder| *extruder >= 0);
                if extruders.next() == Some(0) && extruders.all(|extruder| extruder == 0) { vec![1] } else { vec![] }
            }
            1 => groups.iter().filter_map(|group| pos(group.group)).collect(),
            _ => vec![],
        }
    }
}

fn array_or_null(items: Vec<Value>) -> Value {
    if items.is_empty() { Value::Null } else { Value::Array(items) }
}

fn diameter(text: &str) -> String {
    text.parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .map_or_else(|| text.to_owned(), |value| format!("{value:.2}"))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrackSwitchIssue {
    SliceMismatch,
    InstallRequired,
    SetupRequired,
}

impl TrackSwitchIssue {
    pub fn message(self) -> &'static str {
        match self {
            Self::SliceMismatch => {
                "The Filament Track Switch installed on the printer does not match the slicing file. Please re-slice to avoid print quality issues."
            }
            Self::InstallRequired => "This print requires a Filament Track Switch. Please install it first.",
            Self::SetupRequired => "The Filament Track Switch has not been setup. Please setup it first.",
        }
    }
}

/// Reports the advisory independently of the blocking check, matching the
/// order of SelectMachineDialog::CheckErrorDynamicSwitchNozzle.
pub fn track_switch_issues(
    supports_check: bool,
    sliced_with_switch: bool,
    installed: bool,
    ready: bool,
    dynamic: bool,
) -> (Option<TrackSwitchIssue>, Option<TrackSwitchIssue>) {
    let advisory = (supports_check && sliced_with_switch != installed).then_some(TrackSwitchIssue::SliceMismatch);
    let blocker = if !dynamic {
        None
    } else if !installed {
        Some(TrackSwitchIssue::InstallRequired)
    } else if !ready {
        Some(TrackSwitchIssue::SetupRequired)
    } else {
        None
    };
    (advisory, blocker)
}

impl Device {
    pub fn request_rack_mapping<T: Transport>(
        &mut self,
        transport: &mut T,
        sequence: &mut i32,
        request: RackMappingRequest,
        replacement: Option<i32>,
    ) -> Result<bool, DispatchError<T::Error>> {
        let Some(payload) = self.status.rack_mapping.request(*sequence, request, replacement) else { return Ok(false) };
        *sequence = sequence.wrapping_add(1);
        transport.publish(self.mode, &self.id, &payload.to_string(), 0, 0).map_err(DispatchError::Transport)?;
        Ok(true)
    }
}
