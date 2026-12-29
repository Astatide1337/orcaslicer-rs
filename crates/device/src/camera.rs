//! Media reports and local setting holds from GUI/DeviceManager.cpp.

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize)]
pub struct CameraState {
    pub present: bool,
    pub recording: bool,
    pub timelapse: bool,
    pub resolution: String,
    pub resolutions: Vec<String>,
    pub local_liveview: u8,
    pub remote_liveview: u8,
    pub local_file: u8,
    pub remote_file: u8,
    pub model_download: bool,
    pub virtual_camera: bool,
    pub rtsp_url: String,
    pub stream_url: String,
    pub tutk_state: String,
    pub timelapse_storage: Option<(i32, bool, i32)>,
    recording_hold_start: Option<i64>,
    timelapse_hold: u8,
    resolution_hold: u8,
}

impl CameraState {
    /// Apply the optimistic setting before publishing so reports already in
    /// flight cannot revert the UI while the printer applies a command.
    pub(crate) fn note_command(&mut self, command: &crate::Command, now: i64) {
        match command {
            crate::Command::CameraRecord(value) => {
                self.recording = *value;
                self.recording_hold_start = Some(now);
            }
            crate::Command::CameraTimelapse(value) => {
                self.timelapse = *value;
                self.timelapse_hold = 3;
            }
            crate::Command::CameraResolution(value) => {
                self.resolution.clone_from(value);
                self.resolution_hold = 3;
                self.recording_hold_start = Some(now);
            }
            crate::Command::CheckTimelapseStorage { .. } => self.timelapse_storage = None,
            _ => {}
        }
    }

    pub(crate) fn apply_reply(&mut self, camera: &Value, now: i64) {
        let setting = match camera["control"].as_str() {
            Some("enable") => Some(true),
            Some("disable") => Some(false),
            _ => None,
        };
        match camera["command"].as_str() {
            Some("ipcam_timelapse") => {
                if self.timelapse_hold > 0 {
                    self.timelapse_hold -= 1;
                } else if let Some(setting) = setting {
                    self.timelapse = setting;
                }
            }
            Some("ipcam_record_set") if self.recording_hold_start.is_none_or(|start| now.saturating_sub(start) > 3) => {
                if let Some(setting) = setting {
                    self.recording = setting;
                }
            }
            Some("ipcam_resolution_set") => {
                if self.resolution_hold > 0 {
                    self.resolution_hold -= 1;
                } else if let Some(value) = camera["resolution"].as_str() {
                    value.clone_into(&mut self.resolution);
                }
            }
            Some("ipcam_get_media_info") if camera["sub_command"] == "is_timelapse_storage_enough" => {
                let result = camera["result"].as_i64().unwrap_or(-1) as i32;
                let enough = camera["is_enough"].as_bool().unwrap_or(true);
                let count = camera["file_count"].as_i64().unwrap_or_default() as i32;
                self.timelapse_storage = Some((result, enough, count));
            }
            _ => {}
        }
    }

    pub(crate) fn apply(&mut self, report: &Value, now: i64) {
        let Some(camera) = report.get("ipcam").filter(|value| value.is_object()) else { return };
        if let Some(value) = camera["ipcam_record"].as_str()
            && self.recording_hold_start.is_none_or(|start| now.saturating_sub(start) > 3)
        {
            self.recording = value == "enable";
        }
        if let Some(value) = camera["timelapse"].as_str() {
            if self.timelapse_hold == 0 {
                self.timelapse = value == "enable";
            } else {
                self.timelapse_hold -= 1;
            }
        }
        if let Some(value) = camera["ipcam_dev"].as_str() {
            self.present = value == "1";
            if !self.present {
                self.stream_url.clear();
            }
        }
        if let Some(value) = camera["resolution"].as_str() {
            if self.resolution_hold == 0 {
                value.clone_into(&mut self.resolution);
            } else {
                self.resolution_hold -= 1;
            }
        }
        if let Some(values) = camera["resolution_supported"].as_array()
            && let Some(list) = values.iter().map(|value| value.as_str().map(str::to_owned)).collect()
        {
            self.resolutions = list;
        }
        let mode = |value: &Value, options: &[&str]| {
            value.as_str().and_then(|value| options.iter().position(|option| *option == value)).unwrap_or_default()
                as u8
        };
        let remote = ["none", "tutk", "agora", "tutk_agaro"];
        if let Some(liveview) = camera.get("liveview") {
            self.local_liveview = mode(&liveview["local"], &["none", "disabled", "local", "rtsps", "rtsp"]);
            self.remote_liveview = mode(&liveview["remote"], &remote);
        }
        if let Some(file) = camera.get("file") {
            self.local_file = mode(&file["local"], &["none", "local"]);
            self.remote_file = mode(&file["remote"], &remote);
            self.model_download = file["model_download"] == "enabled";
        }
        self.virtual_camera = camera["virtual_camera"] == "enabled";
        if let Some(url) = camera["rtsp_url"].as_str() {
            url.clone_into(&mut self.rtsp_url);
            self.local_liveview = match url {
                "" => 0,
                "disable" => 1,
                value if value.starts_with("rtsps") => 3,
                _ => 4,
            };
        }
        if let Some(url) = camera["stream_url"].as_str() {
            url.clone_into(&mut self.stream_url);
        }
        if let Some(state) = camera["tutk_server"].as_str() {
            state.clone_into(&mut self.tutk_state);
        }
    }
}

pub(crate) fn now_seconds() -> i64 {
    std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |duration| duration.as_secs() as i64)
}
