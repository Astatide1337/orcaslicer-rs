//! Command builders from slic3r/GUI/DeviceManager.cpp and DeviceCore/DevFan.cpp.

use serde_json::{Value, json};

use crate::{MachineStatus, PrintParams};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionMode {
    Lan,
    Cloud,
}

pub trait Transport {
    type Error;

    fn publish(
        &mut self,
        mode: ConnectionMode,
        device_id: &str,
        json: &str,
        qos: i32,
        flags: i32,
    ) -> Result<(), Self::Error>;

    fn start_print(&mut self, mode: ConnectionMode, params: &PrintParams) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum DispatchError<E> {
    ResumeRequiresPrinter,
    Transport(E),
}

pub struct Device {
    pub id: String,
    pub mode: ConnectionMode,
    pub status: MachineStatus,
}

impl Device {
    pub fn send<T: Transport>(
        &self,
        transport: &mut T,
        sequence: &mut i32,
        command: Command,
    ) -> Result<(), DispatchError<T::Error>> {
        if matches!(command, Command::Resume) && self.status.job_state > 1 {
            return Err(DispatchError::ResumeRequiresPrinter);
        }
        let (payload, qos) = command.message(*sequence);
        *sequence = sequence.wrapping_add(1);
        transport.publish(self.mode, &self.id, &payload.to_string(), qos, 0).map_err(DispatchError::Transport)
    }
}

pub enum Command {
    Pause,
    Resume,
    Stop,
    Cancel { job_id: String },
    SkipObjects(Vec<i32>),
    StopBuzzer,
    SetNozzle { extruder_index: i32, target_temp: i32 },
    RefreshNozzle,
    SetChamber(i32),
    PrintSpeed(i32),
    CameraRecord(bool),
    CameraTimelapse(bool),
    CameraResolution(String),
    GetVersion,
    GetAccessCode,
}

impl Command {
    pub fn message(self, sequence: i32) -> (Value, i32) {
        let sequence = sequence.to_string();
        let (command, mut fields) = match self {
            Self::Pause => ("pause", json!({"param":""})),
            Self::Resume => ("resume", json!({"param":""})),
            Self::Stop => ("stop", json!({"param":""})),
            Self::Cancel { job_id } => ("stop", json!({"param":"", "job_id":job_id})),
            Self::SkipObjects(ids) => ("skip_objects", json!({"obj_list":ids})),
            Self::StopBuzzer => ("buzzer_ctrl", json!({"mode":0})),
            Self::SetNozzle { extruder_index, target_temp } => {
                ("set_nozzle_temp", json!({"extruder_index":extruder_index, "target_temp":target_temp}))
            }
            Self::RefreshNozzle => ("refresh_nozzle", json!({})),
            Self::SetChamber(temp) => ("set_ctt", json!({"ctt_val":temp})),
            Self::PrintSpeed(level) => {
                return (
                    json!({"print":{"command":"print_speed","sequence_id":sequence,"param":level.to_string()}}),
                    0,
                );
            }
            Self::CameraRecord(enabled) => return camera("ipcam_record_set", enabled, sequence),
            Self::CameraTimelapse(enabled) => return camera("ipcam_timelapse", enabled, sequence),
            Self::CameraResolution(resolution) => {
                return (
                    json!({"camera":{"command":"ipcam_resolution_set","sequence_id":sequence,"resolution":resolution}}),
                    0,
                );
            }
            Self::GetVersion => return (json!({"info":{"command":"get_version","sequence_id":sequence}}), 1),
            Self::GetAccessCode => return (json!({"system":{"command":"get_access_code","sequence_id":sequence}}), 0),
        };
        fields["command"] = json!(command);
        fields["sequence_id"] = json!(sequence);
        (json!({"print":fields}), 1)
    }
}

fn camera(command: &str, enabled: bool, sequence: String) -> (Value, i32) {
    let control = if enabled { "enable" } else { "disable" };
    (json!({"camera":{"command":command,"control":control,"sequence_id":sequence}}), 0)
}
