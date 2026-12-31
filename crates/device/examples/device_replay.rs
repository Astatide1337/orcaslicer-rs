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
    if let Some(data) = input.get("print_dialog") {
        use orca_device::{PrintOption as O, Sensitivity};
        let mut device = Device { id: "mock".into(), mode: ConnectionMode::Lan, status: MachineStatus::default() };
        device.status.apply_at(&json!({"print":data["report"]}).to_string(), 100).unwrap();
        let options = &device.status.print_options;
        let snapshot: Vec<_> = [
            O::PlateAlign,
            O::Purify,
            O::ForeignObject,
            O::Displacement,
            O::SmartBlob,
            O::Snapshot,
            O::FirstLayer,
            O::Ai,
            O::Recovery,
            O::Sound,
            O::Tangle,
            O::IdleHeating,
        ]
        .into_iter()
        .map(|opt| {
            let support = (opt as usize >= O::PlateAlign as usize) && options.visible(opt, &Value::Null);
            json!([options.value(opt), support, options.sensitivity(opt).map_or("", Sensitivity::name)])
        })
        .collect();
        let mut probe = Probe::default();
        let mut sequence = data["sequence"].as_i64().unwrap() as i32;
        for option in O::ALL {
            let value = if matches!(option, O::Door | O::SmartBlob | O::Purify) {
                data["mode"].as_u64().unwrap() as u8
            } else {
                u8::from(data["on"] == true)
            };
            let level = Sensitivity::ALL.into_iter().find(|s| option.has_sensitivity() && data["level"] == s.name());
            device.send(&mut probe, &mut sequence, Command::SetPrintOption(option, value, level)).unwrap();
        }
        return json!([snapshot, probe.0]);
    }
    if let Some(data) = input.get("skip_dialog") {
        let parts = (0..data["count"].as_i64().unwrap() as i32).map(|id| (id, id.to_string())).collect();
        let selected = serde_json::from_value(data["selected"].clone()).unwrap();
        let skipped: Vec<i32> = serde_json::from_value(data["skipped"].clone()).unwrap();
        return match orca_device::skip_objects(&parts, &selected, &skipped, data["labeled"] == true) {
            Ok(command) => {
                let (payload, qos) = command.message(data["sequence"].as_i64().unwrap() as i32);
                json!(["", [[payload.to_string(), qos, 0]]])
            }
            Err(reason) => json!([reason, []]),
        };
    }
    if let Some(data) = input.get("dry_dialog") {
        let mut ams =
            orca_device::AmsStation { kind: data["kind"].as_u64().unwrap() as u8, exists: true, ..Default::default() };
        ams.drying.status = Some(data["status"].as_u64().unwrap() as u8);
        ams.drying.substatus = Some(data["substatus"].as_u64().unwrap() as u8);
        ams.drying.cannot_dry = Some(serde_json::from_value(data["reasons"].clone()).unwrap());
        return json!([ams.supports_drying(data["remote"] == true), ams.drying_idle(), ams.drying_blocker_text()]);
    }

    if let Some(filaments) = input["calibration_commands"].as_array() {
        use orca_device::{CalibrationCommand, CalibrationFilament, NozzleFlow, PressureAdvance};
        let device = Device { id: "mock".into(), mode: ConnectionMode::Lan, status: MachineStatus::default() };
        let mut probe = Probe::default();
        let mut sequence = input["sequence"].as_i64().unwrap() as i32;
        let int = |value: &Value| value.as_i64().unwrap() as i32;
        let float = |value: &Value| value.as_f64().unwrap() as f32;
        let code = |value: &Value| {
            [NozzleFlow::Standard, NozzleFlow::HighFlow, NozzleFlow::TpuHighFlow, NozzleFlow::E3dHighFlow]
                [int(value) as usize]
        };
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let values = || {
            filaments
                .iter()
                .map(|fila| CalibrationFilament {
                    tray_id: int(&fila["tray"]),
                    extruder_id: int(&fila["extruder"]),
                    ams_id: int(&fila["ams"]),
                    slot_id: int(&fila["slot"]),
                    bed_temp: int(&fila["bed"]),
                    nozzle_temp: int(&fila["temp"]),
                    diameter: float(&fila["diameter"]),
                    flow: code(&fila["flow"]),
                    filament_id: text(&fila["filament"]),
                    setting_id: text(&fila["setting"]),
                    max_volumetric_speed: float(&fila["speed"]),
                    flow_ratio: float(&fila["ratio"]),
                })
                .collect()
        };
        let results: Vec<_> = filaments
            .iter()
            .map(|fila| PressureAdvance {
                extruder_id: int(&fila["extruder"]),
                nozzle_flow: code(&fila["flow"]),
                tray_id: int(&fila["tray"]),
                ams_id: int(&fila["ams"]),
                slot_id: int(&fila["slot"]),
                cali_idx: int(&fila["index"]),
                nozzle_pos: int(&fila["pos"]),
                nozzle_diameter: float(&fila["diameter"]),
                nozzle_sn: text(&fila["sn"]),
                filament_id: text(&fila["filament"]),
                setting_id: text(&fila["setting"]),
                name: text(&fila["name"]),
                k_value: float(&fila["k"]),
                n_coef: float(&fila["n"]),
                confidence: 0,
            })
            .collect();
        let mut send = |command| device.send(&mut probe, &mut sequence, Command::Calibration(command)).unwrap();
        send(CalibrationCommand::StartPressureAdvance { filaments: values(), mode: int(&input["mode"]) });
        send(CalibrationCommand::StartFlowRatio(values()));
        send(CalibrationCommand::SetPressureAdvance {
            values: results.clone(),
            automatic: input["auto"].as_bool().unwrap(),
        });
        for row in results {
            let diameter = row.nozzle_diameter;
            send(CalibrationCommand::DeletePressureAdvance(row.clone()));
            send(CalibrationCommand::SelectPressureAdvance(row));
            send(CalibrationCommand::PressureAdvanceResult(diameter));
            send(CalibrationCommand::FlowRatioResult(diameter));
        }
        return json!(probe.0);
    }
    if let Some(args) = input.get("axis_move") {
        let mut printer = Device { id: "mock".into(), mode: ConnectionMode::Lan, status: MachineStatus::default() };
        let mut transport = Probe::default();
        let mut sequence = args["sequence"].as_i64().unwrap() as i32;
        let mut steps = Vec::new();
        for report in args["reports"].as_array().unwrap() {
            let mut print = report.clone();
            print["command"] = json!("push_status");
            printer.status.apply(&json!({"print":print}).to_string()).unwrap();
            printer.home_axis(&mut transport, &mut sequence, args["printing"] == true).unwrap();
            let movement = &args["move"];
            let movement = orca_device::AxisMove {
                name: movement[0].as_str().unwrap(),
                unit: movement[1].as_f64().unwrap(),
                distance: movement[2].as_f64().unwrap(),
                speed: movement[3].as_i64().unwrap() as i32,
            };
            let sent = printer.move_axis(&mut transport, &mut sequence, args["core_xy"] == true, movement).unwrap();
            steps.push(json!({"home":printer.status.axis.at_home(),"sent_move":sent}));
        }
        let sent: Vec<_> = transport.0.into_iter().map(|row| row[0].clone()).collect();
        return json!({"steps":steps,"sent":sent});
    }
    if let Some(args) = input.get("filament_advisories") {
        let normal = args["normal"] == true;
        let mapped = serde_json::from_value::<Vec<Vec<Option<i32>>>>(args["mapped"].clone()).unwrap();
        let detect = serde_json::from_value::<Option<(bool, i32)>>(args["detect"].clone()).unwrap();
        let filaments = serde_json::from_value::<Vec<String>>(args["filaments"].clone()).unwrap();
        let diameters = serde_json::from_value::<Vec<f64>>(args["diameters"].clone()).unwrap();
        return json!([
            orca_device::warns_cross_extruder(normal, args["extruders"].as_u64().unwrap() as usize, &mapped),
            orca_device::warns_smart_blob_auto(normal, detect, &filaments, &diameters)
        ]);
    }
    if let Some(flags) = input["track_gate"].as_array() {
        let f = |i: usize| flags[i].as_bool().unwrap_or_default();
        let (advisory, blocker) = orca_device::track_switch_issues(f(0), f(1), f(2), f(3), f(4));
        let messages: Vec<_> = [advisory, blocker].into_iter().flatten().map(|issue| issue.message()).collect();
        return json!([blocker.is_none(), messages]);
    }
    if let Some(rack) = input.get("rack_mapping") {
        use orca_device::{LogicalNozzle, MappingFilament, NozzleFlow, PhysicalNozzle, RackMappingRequest};
        let int = |value: &Value| value.as_i64().unwrap() as i32;
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let groups = |value: &Value| {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|row| LogicalNozzle {
                    group: int(&row[0]),
                    extruder: int(&row[1]),
                    diameter: text(&row[2]),
                    flow: [NozzleFlow::Standard, NozzleFlow::HighFlow, NozzleFlow::TpuHighFlow][int(&row[3]) as usize],
                })
                .collect::<Vec<_>>()
        };
        let filaments = rack["filaments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|fila| MappingFilament {
                id: int(&fila["id"]) as u8,
                ams: int(&fila["ams"]) as u8,
                slot: int(&fila["slot"]) as u8,
                category: text(&fila["category"]),
                color: text(&fila["color"]),
                nozzles: groups(&fila["groups"]),
            })
            .collect::<Vec<_>>();
        let request = if rack["dynamic"] == true {
            RackMappingRequest::Dynamic(groups(&rack["groups"]))
        } else {
            RackMappingRequest::Static {
                sequence: rack["order"].as_array().unwrap().iter().map(|value| int(value) as u8).collect(),
                filaments: filaments.clone(),
                calibration: int(&rack["calibration"]),
                pa_value: int(&rack["pa"]),
                inventory: rack["inventory"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|nozzle| PhysicalNozzle {
                        position: int(&nozzle["position"]),
                        diameter: text(&nozzle["diameter"]),
                        flow: text(&nozzle["flow"]),
                        wear: nozzle["wear"].as_f64().unwrap() as f32,
                        category: text(&nozzle["category"]),
                        color: text(&nozzle["color"]),
                    })
                    .collect(),
            }
        };
        let mut machine = MachineStatus::default();
        let replacement = rack.get("replacement").map(int);
        let volume = serde_json::from_value::<Vec<Vec<Vec<f32>>>>(rack["volume"].clone()).ok();
        let changes = serde_json::from_value::<Vec<i32>>(rack["order"].clone()).unwrap();
        let groups = filaments.iter().map(|fila| (i32::from(fila.id), fila.nozzles.clone())).collect();
        let nozzles = rack["inventory"]
            .as_array()
            .unwrap()
            .iter()
            .map(|nozzle| {
                let pos = int(&nozzle["position"]);
                (pos, usize::from(pos != 1))
            })
            .collect();
        let commands =
            [machine.rack_mapping.request(int(&rack["sequence"]), request, replacement).unwrap().to_string()];
        let mut results = Vec::new();
        for reply in rack["replies"].as_array().unwrap() {
            if let Some(volume) = &volume {
                let flush = orca_device::RackFlushData {
                    changes: &changes,
                    groups: &groups,
                    nozzles: &nozzles,
                    volume,
                    replacement,
                };
                if let Some(edit) = reply.get("edit") {
                    machine.rack_mapping.set_manual_position(int(&edit[0]), int(&edit[1]), &flush);
                } else {
                    machine.apply_at_with_rack_flush(&json!({"print": reply}).to_string(), 0, Some(&flush)).unwrap();
                }
            } else {
                machine.apply(&json!({"print": reply}).to_string()).unwrap();
            }
            let state = &machine.rack_mapping;
            let mut snapshot = json!(state);
            if volume.is_some() {
                snapshot["raw_positions"] = json!(state.raw_positions);
                snapshot["weights_mg"] = json!([
                    (state.base_weight.unwrap_or(-1.0) * 1000.0).round() as i32,
                    (state.current_weight.unwrap_or(-1.0) * 1000.0).round() as i32,
                ]);
            }
            snapshot["effective"] = json!(
                filaments
                    .iter()
                    .map(|fila| { (fila.id, state.positions_for(i32::from(fila.id), &fila.nozzles, replacement)) })
                    .collect::<std::collections::BTreeMap<_, _>>()
            );
            results.push(snapshot);
        }
        return json!({"commands":commands,"results":results});
    }
    if let Some(steps) = input["camera_steps"].as_array() {
        let mut device = Device { id: "mock".into(), mode: ConnectionMode::Lan, status: MachineStatus::default() };
        let mut probe = Probe::default();
        let mut sequence = input["sequence"].as_i64().unwrap_or_default() as i32;
        let mut states = Vec::new();
        for step in steps {
            let now = step["time"].as_i64().unwrap();
            for (key, command) in [
                ("record", step["record"].as_bool().map(Command::CameraRecord)),
                ("timelapse", step["timelapse"].as_bool().map(Command::CameraTimelapse)),
                ("resolution", step["resolution"].as_str().map(|value| Command::CameraResolution(value.into()))),
                (
                    "check",
                    step["check"].as_array().map(|fields| Command::CheckTimelapseStorage {
                        storage: fields[0].as_str().unwrap().into(),
                        total_layers: fields[1].as_i64().unwrap() as i32,
                    }),
                ),
                (
                    "delete",
                    step["delete"].as_array().map(|fields| Command::DeleteOldestTimelapse {
                        storage: fields[0].as_str().unwrap().into(),
                        total_layers: fields[1].as_i64().unwrap() as i32,
                    }),
                ),
            ] {
                if step.get(key).is_some() {
                    device.send_with_camera_state(&mut probe, &mut sequence, command.unwrap(), now).unwrap();
                }
            }
            let mut report = step.clone();
            if report["print"].is_object() {
                report["print"]["command"] = json!("push_status");
            }
            device.status.apply_at(&report.to_string(), now).unwrap();
            states.push(json!(device.status.camera_state));
        }
        return json!({"states":states,"commands":probe.0});
    }
    if let Some(steps) = input["ams_reports"].as_array() {
        use orca_device::{AmsDryingRequest, AmsInventory, backup_tray_ids};
        let mut inventory = AmsInventory::default();
        let mut track_machine = MachineStatus::default();
        let enabled = |key| input[key].as_bool().unwrap_or_default();
        track_machine.has_filament_track_switch = enabled("track");
        let mut reports = Vec::new();
        for step in steps {
            let mut update = step.clone();
            update["command"] = json!("push_status");
            track_machine.apply(&json!({"print":update}).to_string()).unwrap();
            if let Some(agent) = step.get("agent") {
                inventory.apply_agent(agent);
            } else {
                inventory.apply_report(
                    &step["ams"],
                    enabled("lite"),
                    track_machine.has_filament_track_switch,
                    enabled("remote"),
                    step["key_only"].as_bool().unwrap_or_default(),
                );
            }
            let mut state = json!(inventory);
            for (id, station) in &inventory.stations {
                let projected = &mut state["stations"][id];
                projected["temperature"] = json!(station.temperature.map(f64::from));
                projected["dry_minutes"] = json!(station.dry_minutes.unwrap_or_default());
                projected["humidity_percent"] = json!(station.humidity_percent.filter(|value| *value != -1));
                projected["humidity_level"] = json!(station.humidity_level.filter(|value| *value != -1));
                projected["is_drying"] = json!(station.drying.is_drying());
                for (id, tray) in &station.trays {
                    projected["trays"][id]["k"] = json!(f64::from(tray.k));
                    projected["trays"][id]["n"] = json!(f64::from(tray.n));
                }
            }
            if enabled("observe_switch") {
                state["track"] = json!(track_machine.track_switch);
                state["track"]["ready"] = json!(track_machine.track_switch.ready(&inventory));
            }
            reports.push(state);
        }
        let mut sequence = input["sequence"].as_i64().unwrap_or_default() as i32;
        let mut commands = Vec::new();
        for fields in input["dry_controls"].as_array().unwrap() {
            let number = |i: usize| fields[i].as_i64().unwrap() as i32;
            let command = if fields.as_array().unwrap().is_empty() {
                Command::ResetAms
            } else {
                let request = (fields.as_array().unwrap().len() > 1).then(|| AmsDryingRequest {
                    filament: fields[1].as_str().unwrap().into(),
                    temperature: number(2),
                    hours: number(3),
                    rotate_tray: fields[4].as_bool().unwrap(),
                    cooling_temp: number(5),
                    close_power_conflict: fields[6].as_bool().unwrap(),
                });
                Command::AmsDrying { ams_id: number(0), request }
            };
            commands.push(command.message(sequence).0.to_string());
            sequence += 1;
        }
        let backup = input["backup"]
            .as_array()
            .unwrap()
            .iter()
            .map(|mask| {
                let mut ids: Vec<_> = backup_tray_ids(mask.as_u64().unwrap() as u32).collect();
                ids.sort_unstable();
                ids
            })
            .collect::<Vec<_>>();
        return json!({"reports":reports,"commands":commands,"backup":backup});
    }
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
            let mut result = json!({"display":state.display,"status":state.status,"progress":state.progress,
                "message":state.message,"module":state.module,"ota":state.ota_version,
                "consistency":state.consistency_request,"force":state.force_upgrade,"versions":state.versions,
                "refresh":device.firmware_refresh_requested, "rack":[rack.status,rack.position,rack.calibration_status]});
            if input["upgrade_metrics"] == true {
                result["metrics"] = json!([state.progress_percent(),state.error_message(),state.is_upgrading(),
                    state.has_available_upgrade()]);
            }
            result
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
        use orca_device::lan_controls::{ExtrusionFilament, LanControl};
        let toggle = |i: usize| command[i].as_bool().unwrap();
        let filament = || ExtrusionFilament { nozzle: int(2), bed: int(3), speed: command[4].as_f64().unwrap() as f32 };
        let command = match command[0].as_str().unwrap() {
            "fan_step" => Command::LanControl(LanControl::FanStep { index: int(1), step: int(2), legacy: toggle(3) }),
            "air_duct" => Command::LanControl(LanControl::AirDuct { mode: int(1), submode: int(2) }),
            "ams_read" => Command::LanControl(LanControl::AmsRead {
                startup: toggle(1),
                insertion: toggle(2),
                remaining: toggle(3),
            }),
            "ams_type" => Command::LanControl(LanControl::AmsType(int(1))),
            "ams_refill" => Command::LanControl(LanControl::AmsRefill(toggle(1))),
            "ams_air_print" => Command::LanControl(LanControl::AmsAirPrint(toggle(1))),
            "extrusion_start" => Command::LanControl(LanControl::ExtrusionStart { tray: int(1), filament: filament() }),
            "extrusion_stop" if toggle(1) => Command::Stop,
            "extrusion_stop" => continue,
            "extrusion_save" => Command::LanControl(LanControl::ExtrusionSave {
                tray: int(1),
                k: command[5].as_f64().unwrap() as f32,
                filament: Some(filament()),
            }),
            "pause" => Command::Pause,
            "resume" => Command::Resume,
            "stop" => Command::Stop,
            "cancel" => Command::Cancel { job_id: command[1].as_str().unwrap().into() },
            "skip" => Command::SkipObjects(serde_json::from_value(command[1].clone()).unwrap()),
            "buzzer" => Command::StopBuzzer,
            "nozzle" => Command::SetNozzle { extruder_index: int(1), target_temp: int(2) },
            "refresh" => Command::RefreshNozzle,
            "select_extruder" => Command::SelectExtruder(int(1)),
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
