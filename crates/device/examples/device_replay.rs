use std::io::{self, BufRead};

use orca_device::{Command, ConnectionMode, Device, Discovery, LightEffect, MachineStatus, PrintParams, Transport};
use serde_json::{Value, json};

#[derive(Default)]
struct Probe(Vec<Value>);

impl Transport for Probe {
    type Error = std::convert::Infallible;

    fn publish(&mut self, _: ConnectionMode, _: &str, json: &str, qos: i32, flags: i32) -> Result<(), Self::Error> {
        self.0.push(json!([json, qos, flags]));
        Ok(())
    }

    fn start_print(&mut self, _: ConnectionMode, _: &PrintParams) -> Result<(), Self::Error> {
        Ok(())
    }
}

fn replay(input: Value) -> Value {
    if let Some(steps) = input["pa_history"].as_array() {
        use orca_device::{NozzleFlow, PaHistoryQuery};
        let mut device = Device { id: "mock".into(), mode: ConnectionMode::Lan, status: MachineStatus::default() };
        let mut probe = Probe::default();
        let mut sequence = input["sequence"].as_i64().unwrap_or_default() as i32;
        let mut results = Vec::new();
        for step in steps {
            if let Some(query) = step.get("query") {
                let flows =
                    [NozzleFlow::Standard, NozzleFlow::HighFlow, NozzleFlow::TpuHighFlow, NozzleFlow::E3dHighFlow];
                device
                    .request_pa_history(
                        &mut probe,
                        &mut sequence,
                        PaHistoryQuery {
                            nozzle_diameter: query["diameter"].as_f64().unwrap() as f32,
                            filament_id: query["filament"].as_str().unwrap().into(),
                            extruder_id: query["extruder"].as_i64().map(|value| value as i32),
                            nozzle_flow: query["flow"].as_u64().map(|value| flows[value as usize]),
                            rack_nozzle: query["position"]
                                .as_u64()
                                .map(|position| (position as u32, query["serial"].as_str().unwrap_or_default().into())),
                        },
                    )
                    .unwrap();
            } else if step.get("reset").is_some() {
                device.status.calibration.reset_pa_history();
            } else {
                let mut report = step.clone();
                report["command"] = json!("extrusion_cali_get");
                device.status.apply(&json!({"print":report}).to_string()).unwrap();
            }
            let calibration = &device.status.calibration;
            let rows: Vec<_> = calibration
                .pa_history
                .iter()
                .map(|row| {
                    let mut value = json!(row);
                    for (key, number) in
                        [("nozzle_diameter", row.nozzle_diameter), ("k_value", row.k_value), ("n_coef", row.n_coef)]
                    {
                        value[key] = json!(f64::from(number));
                    }
                    value
                })
                .collect();
            results.push(json!([calibration.pa_history_status, rows]));
        }
        return json!({"results":results,"commands":probe.0});
    }
    if let Some(steps) = input["upgrade"].as_array() {
        let mut device = MachineStatus::default();
        device.lan_mode = input["lan"].as_bool().unwrap_or_default();
        return Value::Array(steps.iter().map(|step| {
            let mut print = step.clone();
            print["command"] = json!("push_status");
            if let Some(holder) = step.get("holder") {
                print["device"]["holder"] = holder.clone();
            }
            device.apply(&json!({"print":print}).to_string()).unwrap();
            let state = &device.upgrade;
            let rack = &device.nozzle_rack;
            json!({"display":state.display,"status":state.status,"progress":state.progress,
                "message":state.message,"module":state.module,"ota":state.ota_version,
                "consistency":state.consistency_request,"force":state.force_upgrade,"versions":state.versions,
                "refresh":device.firmware_refresh_requested, "rack":[rack.status,rack.position,rack.calibration_status]})
        }).collect());
    }
    if let Some(check) = input.get("filament_check") {
        let blacklist = orca_device::FilamentBlacklist::read(std::path::Path::new("resources")).unwrap();
        let check = serde_json::from_value(check.clone()).unwrap();
        return json!(blacklist.check(&check, input["demote"].as_bool().unwrap_or_default()));
    }
    if let Some(params) = input.get("job_params") {
        return json!(serde_json::from_value::<PrintParams>(params.clone()).unwrap());
    }
    if let Some(steps) = input["preflight"].as_array() {
        let mut device = MachineStatus::default();
        return Value::Array(steps.iter().map(|step| {
            let mut status = step["status"].clone();
            status["command"] = json!("push_status");
            status["device"]["nozzle"]["state"] = json!(step["count"].as_i64().unwrap() << 4);
            device.apply(&json!({"print":status}).to_string()).unwrap();
            let flag = |key| step[key].as_bool().unwrap();
            json!({
                "card":device.storage.has_sdcard,
                "internal_low":device.storage.timelapse_storage_low("internal"),
                "external_low":device.storage.timelapse_storage_low("external"),
                "sdcard_block":device.storage.timelapse_requires_sdcard(flag("visible"), flag("enabled"), flag("kit"), flag("internal")),
                "rack_allows":device.nozzle_rack.allow_print(flag("supported")),
            })
        }).collect());
    }
    if let Some(catalog) = input.get("catalog") {
        let mut errors = orca_device::ErrorCatalog::default();
        errors.extend(&catalog.to_string()).unwrap();
        return Value::Array(
            input["queries"]
                .as_array()
                .unwrap()
                .iter()
                .map(|query| {
                    let locale = query[1].as_str().unwrap();
                    let code = query[2].as_str().unwrap();
                    let result = if query[0] == "hms" {
                        errors.hms(locale, code)
                    } else {
                        errors.print_error(locale, u32::from_str_radix(code, 16).unwrap() as i32)
                    };
                    json!(result.unwrap_or_default())
                })
                .collect(),
        );
    }
    let mut device = Device { id: "mock".into(), mode: ConnectionMode::Lan, status: MachineStatus::default() };
    let mut sequence = input["sequence"].as_i64().unwrap_or_default() as i32;
    let mut probe = Probe::default();
    if let (Some(model), Some(firmware)) = (input["model"].as_str(), input["firmware"].as_str()) {
        let path = std::path::Path::new("resources");
        device.status.configure(&orca_device::PrinterConfig::read(path, model).unwrap(), firmware);
    }
    let mut states = Vec::new();
    for message in input["messages"].as_array().unwrap() {
        device.status.apply(&message.to_string()).unwrap();
        let status = serde_json::to_value(&device.status).unwrap();
        states.push(json!({
            "progress":status["progress"], "bed":status["bed"], "fans":status["fans"],
            "chamber_light_on":status["chamber_light_on"], "hms":status["hms"], "job_state":status["job_state"],
            "stage":status["stage"], "remaining_seconds":status["remaining_seconds"],
            "print_error":status["print_error"], "mc_print_error_code":status["mc_print_error_code"],
            "error_snapshot":status["error_snapshot"], "error_text_code":device.status.print_error_code(),
            "calibration":status["calibration"],
        }));
    }
    for command in input["commands"].as_array().unwrap() {
        let int = |i: usize| command[i].as_i64().unwrap() as i32;
        if command[0] == "light" {
            let effect = if command[1].as_bool().unwrap() { LightEffect::Flashing } else { LightEffect::Off };
            device.set_chamber_light(&mut probe, &mut sequence, effect).unwrap();
            continue;
        }
        let command = match command[0].as_str().unwrap() {
            "pause" => Command::Pause,
            "resume" => Command::Resume,
            "stop" => Command::Stop,
            "cancel" => Command::Cancel { job_id: command[1].as_str().unwrap().into() },
            "skip" => Command::SkipObjects(serde_json::from_value(command[1].clone()).unwrap()),
            "buzzer" => Command::StopBuzzer,
            "nozzle" => Command::SetNozzle { extruder_index: int(1), target_temp: int(2) },
            "refresh" => Command::RefreshNozzle,
            "chamber" => Command::SetChamber(int(1)),
            "speed" => Command::PrintSpeed(int(1)),
            "record" => Command::CameraRecord(command[1].as_bool().unwrap()),
            "timelapse" => Command::CameraTimelapse(command[1].as_bool().unwrap()),
            "resolution" => Command::CameraResolution(command[1].as_str().unwrap().into()),
            "fan" => Command::Fan { index: int(1), speed: int(2), legacy: command[3].as_bool().unwrap() },
            "snapshot" => Command::RequestSnapshot,
            "clear_error" => Command::ClearPrintError { subtask_id: command[1].as_str().unwrap().into(), code: int(2) },
            "dry_stop" => Command::StopAmsDrying,
            "filament" => Command::SetAmsFilament(orca_device::AmsFilamentSettings {
                ams_id: int(1),
                slot_id: int(2),
                filament_id: command[3].as_str().unwrap().into(),
                setting_id: command[4].as_str().unwrap().into(),
                color: command[5].as_str().unwrap().into(),
                material: command[6].as_str().unwrap().into(),
                nozzle_temp_min: int(7),
                nozzle_temp_max: int(8),
                colors: serde_json::from_value(command[9].clone()).unwrap(),
                color_type: int(10),
            }),
            "upgrade_confirm" => Command::ConfirmUpgrade,
            "consistency_confirm" => Command::ConfirmFirmwareConsistency,
            "upgrade_start" => Command::StartFirmwareUpgrade {
                url: command[1].as_str().unwrap().into(),
                module: command[2].as_str().unwrap().into(),
                version: command[3].as_str().unwrap().into(),
            },
            "version" => Command::GetVersion,
            "access" => Command::GetAccessCode,
            other => panic!("Unknown command {other}"),
        };
        let _ = device.send(&mut probe, &mut sequence, command);
    }
    let mapping = &input["mapping"];
    let assignment = if mapping.is_object() {
        use orca_device::{Filament, MappingOptions, Tray, ams_filament_mapping};
        let sliced: Vec<Filament> = serde_json::from_value(mapping["sliced"].clone()).unwrap();
        let trays: Vec<Tray> = serde_json::from_value(mapping["trays"].clone()).unwrap();
        let options: MappingOptions = serde_json::from_value(mapping["options"].clone()).unwrap();
        let (code, assignments) = ams_filament_mapping(&sliced, &trays, options);
        // nlohmann stores float members as doubles for serialization.
        let mut values = serde_json::to_value(&assignments).unwrap();
        for (row, assignment) in values.as_array_mut().unwrap().iter_mut().zip(assignments) {
            row["distance"] = json!(f64::from(assignment.distance));
        }
        json!([code, values])
    } else {
        Value::Null
    };
    json!({"states":states, "commands":probe.0, "mapping":assignment, "discovery":Discovery::parse(&input["discovery"].to_string()).unwrap()})
}

fn main() -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        let input = serde_json::from_str(&line?).unwrap();
        println!("{}", replay(input));
    }
    Ok(())
}
