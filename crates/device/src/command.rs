//! Command builders from slic3r/GUI/DeviceManager.cpp and DeviceCore/DevFan.cpp.

use serde_json::{Value, json};

use crate::{MachineStatus, NozzleFlow, PrintParams};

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
    CalibrationRequiresFilament,
    Transport(E),
}

pub struct Device {
    pub id: String,
    pub mode: ConnectionMode,
    pub status: MachineStatus,
}

impl Device {
    pub fn start_print<T: Transport>(
        &self,
        transport: &mut T,
        mut params: PrintParams,
    ) -> Result<(), DispatchError<T::Error>> {
        params.dev_id.clone_from(&self.id);
        transport.start_print(self.mode, &params).map_err(DispatchError::Transport)
    }

    /// Both chamber LED nodes receive the same request on the original.
    pub fn set_chamber_light<T: Transport>(
        &self,
        transport: &mut T,
        sequence: &mut i32,
        effect: LightEffect,
    ) -> Result<(), DispatchError<T::Error>> {
        let first = self.send(transport, sequence, Command::ChamberLed { secondary: false, effect });
        let second = self.send(transport, sequence, Command::ChamberLed { secondary: true, effect });
        first.and(second)
    }

    pub fn request_pa_history<T: Transport>(
        &mut self,
        transport: &mut T,
        sequence: &mut i32,
        query: PaHistoryQuery,
    ) -> Result<(), DispatchError<T::Error>> {
        self.status.calibration.request_pa_history();
        self.send(transport, sequence, Command::PaHistory(query))
    }

    pub fn send_with_camera_state<T: Transport>(
        &mut self,
        transport: &mut T,
        sequence: &mut i32,
        command: Command,
        now: i64,
    ) -> Result<(), DispatchError<T::Error>> {
        self.status.camera_state.note_command(&command, now);
        self.send(transport, sequence, command)
    }

    pub fn set_print_option<T: Transport>(
        &mut self,
        transport: &mut T,
        sequence: &mut i32,
        option: crate::PrintOption,
        value: u8,
        sensitivity: Option<crate::Sensitivity>,
    ) -> Result<(), DispatchError<T::Error>> {
        self.send(transport, sequence, Command::SetPrintOption(option, value, sensitivity))?;
        self.status.print_options.record_change(option, value, sensitivity, crate::camera::now_seconds());
        Ok(())
    }

    pub fn send<T: Transport>(
        &self,
        transport: &mut T,
        sequence: &mut i32,
        command: Command,
    ) -> Result<(), DispatchError<T::Error>> {
        if matches!(command, Command::Resume) && self.status.job_state > 1 {
            return Err(DispatchError::ResumeRequiresPrinter);
        }
        if let Command::Calibration(calibration) = &command
            && !calibration.has_required_rows()
        {
            return Err(DispatchError::CalibrationRequiresFilament);
        }
        let (payload, qos) = command.message(*sequence);
        *sequence = sequence.wrapping_add(1);
        transport.publish(self.mode, &self.id, &payload.to_string(), qos, 0).map_err(DispatchError::Transport)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightEffect {
    On,
    Off,
    Flashing,
}

impl LightEffect {
    fn protocol_name(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::Flashing => "flashing",
        }
    }
}

pub struct AmsFilamentSettings {
    pub ams_id: i32,
    pub slot_id: i32,
    pub filament_id: String,
    pub setting_id: String,
    pub color: String,
    pub material: String,
    pub nozzle_temp_min: i32,
    pub nozzle_temp_max: i32,
    pub colors: Vec<String>,
    pub color_type: i32,
}

pub struct PaHistoryQuery {
    pub filament_id: String,
    pub nozzle_diameter: f32,
    pub extruder_id: Option<i32>,
    pub nozzle_flow: Option<NozzleFlow>,
    pub rack_nozzle: Option<(u32, String)>,
}

pub struct AmsDryingRequest {
    pub filament: String,
    pub temperature: i32,
    pub hours: i32,
    pub rotate_tray: bool,
    pub cooling_temp: i32,
    pub close_power_conflict: bool,
}

pub enum Command {
    Calibration(crate::CalibrationCommand),
    ResetAms,
    ChangeAmsFilament {
        load: bool,
        ams_id: i32,
        slot_id: i32,
        temps: [i32; 2],
    },
    AmsDrying {
        ams_id: i32,
        request: Option<AmsDryingRequest>,
    },
    PaHistory(PaHistoryQuery),
    SetAmsFilament(AmsFilamentSettings),
    StopAmsDrying,
    Pause,
    Resume,
    Stop,
    Cancel {
        job_id: String,
    },
    SkipObjects(Vec<i32>),
    SetPrintOption(crate::PrintOption, u8, Option<crate::Sensitivity>),
    StopBuzzer,
    SetNozzle {
        extruder_index: i32,
        target_temp: i32,
    },
    RefreshNozzle,
    ReadRack,
    /// `DevCtrl::command_select_extruder`: 0 is the right nozzle, 1 the left one.
    SelectExtruder(i32),
    Extrude {
        index: i32,
        length: i32,
    },
    SetChamber(i32),
    PrintSpeed(i32),
    LanControl(crate::lan_controls::LanControl),
    Fan {
        index: i32,
        speed: i32,
        legacy: bool,
    },
    ChamberLed {
        secondary: bool,
        effect: LightEffect,
    },
    RequestSnapshot,
    ClearPrintError {
        subtask_id: String,
        code: i32,
    },
    /// The error dialog was closed here, so the printer can close its own.
    CloseErrorDialog(i32),
    /// `action` is `resume`, `ignore` or `stop`.
    AnswerError {
        action: &'static str,
        code: i32,
        job_id: String,
    },
    IgnoreIdleError(i32),
    /// `resume`, `reset`, `pause`, `done` or `abort`.
    AmsControl(&'static str),
    DisablePurification,
    /// Repeats a command the printer refused.
    Proceed(Value),
    DontRemind(Value),
    CameraRecord(bool),
    CameraTimelapse(bool),
    CameraResolution(String),
    CheckTimelapseStorage {
        storage: String,
        total_layers: i32,
    },
    DeleteOldestTimelapse {
        storage: String,
        total_layers: i32,
    },
    ConfirmUpgrade,
    ConfirmFirmwareConsistency,
    StartFirmwareUpgrade {
        url: String,
        module: String,
        version: String,
    },
    GetVersion,
    GetAccessCode,
}

impl Command {
    /// Both need the refused command. A reply without its parts offers nothing to repeat.
    pub fn proceed(action: Value) -> Option<Self> {
        crate::errors::proceed(action).map(Self::Proceed)
    }
    pub fn dont_remind(action: &Value) -> Option<Self> {
        crate::errors::silence(action).map(Self::DontRemind)
    }
    pub fn message(self, sequence_number: i32) -> (Value, i32) {
        let sequence = sequence_number.to_string();
        let (command, mut fields) = match self {
            Self::SetPrintOption(option, value, sensitivity) => return option.message(sequence, value, sensitivity),
            Self::Calibration(command) => return command.message(sequence),
            Self::ChangeAmsFilament { load, ams_id, slot_id, temps } => {
                let tray = if ams_id < 16 { ams_id.wrapping_mul(4).wrapping_add(slot_id) } else { 0 };
                let ams_id = if ams_id == 254 { 255 } else { ams_id };
                let target = if !load {
                    255
                } else if tray == 0 {
                    ams_id
                } else {
                    tray
                };
                let slot_id = if load { slot_id } else { 255 };
                return (
                    json!({"print":{"command":"ams_change_filament","sequence_id":sequence,
                    "curr_temp":temps[0],"tar_temp":temps[1],"ams_id":ams_id,"target":target,"slot_id":slot_id}}),
                    0,
                );
            }
            Self::ResetAms => return (json!({"print":{"command":"ams_reset","sequence_id":sequence}}), 0),
            Self::AmsDrying { ams_id, request } => {
                let mut fields = json!({"command":"ams_filament_drying","sequence_id":sequence,
                    "ams_id":ams_id,"mode":0,"filament":"","temp":0,"duration":0,"humidity":0,
                    "rotate_tray":false,"cooling_temp":0,"close_power_conflict":false});
                if let Some(request) = request {
                    fields["mode"] = json!(1);
                    fields["filament"] = json!(request.filament);
                    fields["temp"] = json!(request.temperature);
                    fields["duration"] = json!(request.hours);
                    fields["rotate_tray"] = json!(request.rotate_tray);
                    fields["cooling_temp"] = json!(request.cooling_temp);
                    fields["close_power_conflict"] = json!(request.close_power_conflict);
                }
                return (json!({"print":fields}), 0);
            }
            Self::PaHistory(query) => {
                let diameter = nozzle_diameter(query.nozzle_diameter);
                let mut print = json!({"command":"extrusion_cali_get","sequence_id":sequence,
                    "filament_id":query.filament_id,"nozzle_diameter":diameter});
                if let Some(extruder_id) = query.extruder_id {
                    print["extruder_id"] = json!(extruder_id);
                }
                if let Some(nozzle_flow) = query.nozzle_flow {
                    print["nozzle_id"] = json!(nozzle_id(nozzle_flow, query.nozzle_diameter));
                }
                if let Some((position, serial)) = query.rack_nozzle {
                    print["nozzle_pos"] = json!(position);
                    print["nozzle_sn"] = json!(serial);
                }
                return (json!({"print":print}), 0);
            }
            Self::SetAmsFilament(settings) => {
                let tray_id = if matches!(settings.ams_id, 254 | 255) { 254 } else { settings.slot_id };
                let mut print = json!({
                    "command":"ams_filament_setting","sequence_id":sequence,
                    "ams_id":settings.ams_id,"slot_id":settings.slot_id,"tray_id":tray_id,
                    "tray_info_idx":settings.filament_id,"setting_id":settings.setting_id,
                    "tray_color":settings.color,"tray_type":settings.material,
                    "nozzle_temp_min":settings.nozzle_temp_min,"nozzle_temp_max":settings.nozzle_temp_max,
                });
                if !settings.colors.is_empty() {
                    print["cols"] = json!(settings.colors);
                    print["ctype"] = json!(settings.color_type);
                }
                return (json!({"print":print}), 0);
            }
            Self::StopAmsDrying => {
                return (json!({"print":{"command":"auto_stop_ams_dry","sequence_id":sequence}}), 0);
            }
            Self::Pause => ("pause", json!({"param":""})),
            Self::Resume => ("resume", json!({"param":""})),
            Self::Stop => ("stop", json!({"param":""})),
            Self::Cancel { job_id } => ("stop", json!({"param":"", "job_id":job_id})),
            Self::SkipObjects(ids) => ("skip_objects", json!({"obj_list":ids})),
            Self::AnswerError { action, code, job_id } => {
                (action, json!({"err":code.to_string(),"param":"reserve","job_id":job_id}))
            }
            Self::IgnoreIdleError(code) => ("idle_ignore", json!({"err":code.to_string(),"type":0})),
            Self::DisablePurification => ("close_air_filt", json!({})),
            Self::AmsControl(param) => {
                return (json!({"print":{"command":"ams_control","sequence_id":sequence,"param":param}}), 0);
            }
            Self::CloseErrorDialog(code) => {
                return (
                    json!({"system":{"command":"uiop","sequence_id":sequence,"name":"print_error","action":"close",
                        "source":1,"type":"dialog","err":format!("{:08X}", code as u32)}}),
                    0,
                );
            }
            Self::Proceed(mut print) => {
                print["sequence_id"] = json!(sequence);
                return (json!({"print":print}), 0);
            }
            Self::DontRemind(mut print) => {
                print["sequence_id"] = json!(sequence);
                return (json!({"print":print}), 1);
            }
            Self::StopBuzzer => ("buzzer_ctrl", json!({"mode":0})),
            Self::SetNozzle { extruder_index, target_temp } => {
                ("set_nozzle_temp", json!({"extruder_index":extruder_index, "target_temp":target_temp}))
            }
            Self::ReadRack => ("holder_nozzle_refresh", json!({"id":255})),
            Self::Extrude { index, length } => {
                ("set_extrusion_length", json!({"extruder_index":index,"length":length}))
            }
            Self::RefreshNozzle => ("refresh_nozzle", json!({})),
            Self::SelectExtruder(id) => ("select_extruder", json!({"extruder_index":id})),
            Self::SetChamber(temp) => ("set_ctt", json!({"ctt_val":temp})),
            Self::PrintSpeed(level) => {
                return (
                    json!({"print":{"command":"print_speed","sequence_id":sequence,"param":level.to_string()}}),
                    0,
                );
            }
            Self::CheckTimelapseStorage { storage, total_layers } => {
                return (
                    json!({"camera":{"command":"ipcam_get_media_info","sequence_id":sequence,
                    "sub_command":"is_timelapse_storage_enough","storage":storage,"total_layer":total_layers}}),
                    0,
                );
            }
            Self::DeleteOldestTimelapse { storage, total_layers } => {
                return (
                    json!({"camera":{"command":"ipcam_delete_oldest_timelapse","sequence_id":sequence,
                    "storage":storage,"total_layer":total_layers}}),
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
            Self::LanControl(action) => return action.message(sequence_number),
            Self::Fan { index, speed, legacy: true } => {
                return (
                    json!({"print":{"command":"gcode_line","sequence_id":sequence,"param":format!("M106 P{index} S{speed} \n")}}),
                    0,
                );
            }
            Self::Fan { index, speed, legacy: false } => {
                return (
                    json!({"print":{"command":"set_fan","sequence_id":sequence,"fan_index":index,"speed":speed}}),
                    0,
                );
            }
            Self::ChamberLed { secondary, effect } => {
                let node = if secondary { "chamber_light2" } else { "chamber_light" };
                return (
                    json!({"system":{"command":"ledctrl","sequence_id":sequence,"led_node":node,
                        "led_mode":effect.protocol_name(),"led_on_time":500,"led_off_time":500,"loop_times":1,"interval_time":1000}}),
                    0,
                );
            }
            Self::RequestSnapshot => {
                return (
                    json!({"pushing":{"command":"pushall","sequence_id":sequence,"version":1,"push_target":1}}),
                    0,
                );
            }
            Self::ClearPrintError { subtask_id, code } => {
                return (
                    json!({"print":{"command":"clean_print_error","sequence_id":sequence,"subtask_id":subtask_id,"print_error":code}}),
                    0,
                );
            }
            Self::ConfirmUpgrade => return upgrade("upgrade_confirm", sequence, json!({})),
            Self::ConfirmFirmwareConsistency => return upgrade("consistency_confirm", sequence, json!({})),
            Self::StartFirmwareUpgrade { url, module, version } => {
                return upgrade("start", sequence, json!({"url":url,"module":module,"version":version}));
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

// DeviceCore/DevUpgradeCtrl.cpp uses the default QoS and identifies the slicer as source 1.
fn upgrade(command: &str, sequence: String, mut fields: Value) -> (Value, i32) {
    fields["command"] = json!(command);
    fields["sequence_id"] = json!(sequence);
    fields["src_id"] = json!(1);
    (json!({"upgrade": fields}), 0)
}

pub(crate) fn nozzle_diameter(diameter: f32) -> &'static str {
    [(0.2, "0.2"), (0.4, "0.4"), (0.6, "0.6"), (0.8, "0.8")]
        .into_iter()
        .find_map(|(specific, name)| ((f64::from(diameter) - specific).abs() < f64::from(0.001_f32)).then_some(name))
        .unwrap_or("0")
}

pub(crate) fn nozzle_id(flow: NozzleFlow, diameter: f32) -> String {
    let code = match flow {
        NozzleFlow::Standard => 'S',
        NozzleFlow::E3dHighFlow => 'B',
        NozzleFlow::HighFlow | NozzleFlow::TpuHighFlow => 'H',
    };
    format!("H{code}00-{}", nozzle_diameter(diameter))
}
