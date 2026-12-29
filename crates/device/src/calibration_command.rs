//! Calibration commands from GUI/DeviceManager.cpp.

use serde_json::{Value, json};

use crate::{
    NozzleFlow, PressureAdvance,
    command::{nozzle_diameter, nozzle_id},
};

pub struct CalibrationFilament {
    pub tray_id: i32,
    pub extruder_id: i32,
    pub ams_id: i32,
    pub slot_id: i32,
    pub bed_temp: i32,
    pub nozzle_temp: i32,
    pub diameter: f32,
    pub flow: NozzleFlow,
    pub filament_id: String,
    pub setting_id: String,
    pub max_volumetric_speed: f32,
    pub flow_ratio: f32,
}

pub enum CalibrationCommand {
    StartPressureAdvance { filaments: Vec<CalibrationFilament>, mode: i32 },
    StartFlowRatio(Vec<CalibrationFilament>),
    SetPressureAdvance { values: Vec<PressureAdvance>, automatic: bool },
    DeletePressureAdvance(PressureAdvance),
    SelectPressureAdvance(PressureAdvance),
    PressureAdvanceResult(f32),
    FlowRatioResult(f32),
}

impl CalibrationCommand {
    pub(crate) fn has_required_rows(&self) -> bool {
        match self {
            Self::StartPressureAdvance { filaments, .. } | Self::StartFlowRatio(filaments) => !filaments.is_empty(),
            Self::SetPressureAdvance { values, .. } => !values.is_empty(),
            _ => true,
        }
    }

    pub(crate) fn message(self, sequence: String) -> (Value, i32) {
        let (name, mut fields) = match self {
            Self::StartPressureAdvance { filaments, mode } => ("extrusion_cali", start_fields(&filaments, Some(mode))),
            Self::StartFlowRatio(filaments) => ("flowrate_cali", start_fields(&filaments, None)),
            Self::SetPressureAdvance { values, automatic } => {
                let rows: Vec<_> = values
                    .iter()
                    .map(|value| {
                        let mut row = index_fields(value);
                        row["tray_id"] = json!(value.tray_id);
                        row["extruder_id"] = json!(value.extruder_id);
                        row["ams_id"] = json!(value.ams_id);
                        row["slot_id"] = json!(value.slot_id);
                        row["nozzle_id"] = json!(nozzle_id(value.nozzle_flow, value.nozzle_diameter));
                        row["setting_id"] = json!(value.setting_id);
                        row["name"] = json!(value.name);
                        row["k_value"] = json!(format!("{:.6}", value.k_value));
                        row["n_coef"] = json!(if automatic { format!("{:.6}", value.n_coef) } else { "0.0".into() });
                        if value.cali_idx < 0 {
                            row.as_object_mut().expect("row object").remove("cali_idx");
                        }
                        row
                    })
                    .collect();
                (
                    "extrusion_cali_set",
                    json!({"filaments":rows,
                    "nozzle_diameter": values.first().map_or("0", |value| nozzle_diameter(value.nozzle_diameter))}),
                )
            }
            Self::DeletePressureAdvance(value) => {
                let mut row = index_fields(&value);
                row["extruder_id"] = json!(value.extruder_id);
                row["nozzle_id"] = json!(nozzle_id(value.nozzle_flow, value.nozzle_diameter));
                ("extrusion_cali_del", row)
            }
            Self::SelectPressureAdvance(value) => {
                let mut row = index_fields(&value);
                row["tray_id"] = json!(value.tray_id);
                row["ams_id"] = json!(value.ams_id);
                row["slot_id"] = json!(value.slot_id);
                ("extrusion_cali_sel", row)
            }
            Self::PressureAdvanceResult(diameter) => {
                ("extrusion_cali_get_result", json!({"nozzle_diameter":nozzle_diameter(diameter)}))
            }
            Self::FlowRatioResult(diameter) => {
                ("flowrate_get_result", json!({"nozzle_diameter":nozzle_diameter(diameter)}))
            }
        };
        fields["command"] = json!(name);
        fields["sequence_id"] = json!(sequence);
        (json!({"print":fields}), 0)
    }
}

fn index_fields(value: &PressureAdvance) -> Value {
    let mut row = json!({"filament_id":value.filament_id,"cali_idx":value.cali_idx,
        "nozzle_diameter":nozzle_diameter(value.nozzle_diameter)});
    if value.nozzle_pos >= 0 {
        row["nozzle_pos"] = json!(value.nozzle_pos);
        row["nozzle_sn"] = json!(value.nozzle_sn);
    }
    row
}

fn start_fields(filaments: &[CalibrationFilament], pa_mode: Option<i32>) -> Value {
    let rows: Vec<_> = filaments
        .iter()
        .map(|fila| {
            let mut item = json!({"tray_id":fila.tray_id,"extruder_id":fila.extruder_id,"ams_id":fila.ams_id,
            "slot_id":fila.slot_id,"bed_temp":fila.bed_temp,"nozzle_temp":fila.nozzle_temp,
            "filament_id":fila.filament_id,"setting_id":fila.setting_id,
            "max_volumetric_speed":format!("{:.6}",fila.max_volumetric_speed)});
            if pa_mode.is_some() {
                item["nozzle_id"] = json!(nozzle_id(fila.flow, fila.diameter));
                item["nozzle_diameter"] = json!(nozzle_diameter(fila.diameter));
            } else {
                item["def_flow_ratio"] = json!(format!("{:.6}", fila.flow_ratio));
            }
            item
        })
        .collect();
    let mut fields =
        json!({"filaments":rows,"nozzle_diameter":filaments.first().map_or("0",|fila| nozzle_diameter(fila.diameter))});
    if let Some(mode) = pa_mode {
        fields["mode"] = json!(mode);
    } else if let Some(first) = filaments.first() {
        fields["tray_id"] = json!(first.tray_id);
    }
    fields
}
