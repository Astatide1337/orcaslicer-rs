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
