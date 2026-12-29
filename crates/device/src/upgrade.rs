//! Firmware upgrade status updates from GUI/DeviceCore/DevUpgrade.cpp.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpgradeState {
    pub display: i32,
    #[serde(skip)]
    confirmation_hold: u8,
    pub status: String,
    pub progress: String,
    pub message: String,
    pub module: String,
    pub error: i32,
    pub new_version_state: i32,
    pub consistency_request: bool,
    pub force_upgrade: bool,
    pub ota_version: String,
    pub versions: BTreeMap<String, (String, String)>,
}

impl Default for UpgradeState {
    fn default() -> Self {
        Self {
            display: -1,
            confirmation_hold: 0,
            status: String::new(),
            progress: String::new(),
            message: String::new(),
            module: String::new(),
            error: 0,
            new_version_state: 0,
            consistency_request: false,
            force_upgrade: false,
            ota_version: String::new(),
            versions: BTreeMap::new(),
        }
    }
}

impl UpgradeState {
    pub fn progress_percent(&self) -> i32 {
        crate::status::decimal_prefix(&self.progress).unwrap_or_default()
    }

    pub fn error_message(&self) -> &'static str {
        match self.error {
            0 => "Update successful.",
            -1 => "Downloading failed.",
            -2 => "Verification failed.",
            _ => "Update failed.",
        }
    }

    pub fn is_upgrading(&self) -> bool {
        self.display == 2
    }

    pub fn has_available_upgrade(&self) -> bool {
        self.display == 1
    }

    /// UpgradePanel holds its optimistic display across three incoming reports.
    pub fn confirmation_sent(&mut self) {
        self.display = 2;
        self.confirmation_hold = 3;
    }

    /// Returns whether upstream would request a fresh firmware version report.
    pub(crate) fn apply(&mut self, print: &Value, lan: bool) -> bool {
        let mut refresh = false;
        if let Some(update) = print.get("upgrade_state") {
            for (key, target) in [
                ("status", &mut self.status),
                ("progress", &mut self.progress),
                ("message", &mut self.message),
                ("module", &mut self.module),
                ("ota_new_version_number", &mut self.ota_version),
            ] {
                if let Some(value) = update[key].as_str() {
                    value.clone_into(target);
                }
            }
            for (key, target) in [("err_code", &mut self.error), ("new_version_state", &mut self.new_version_state)] {
                if let Some(value) = update[key].as_i64().and_then(|value| i32::try_from(value).ok()) {
                    *target = value;
                }
            }
            for (key, target) in
                [("consistency_request", &mut self.consistency_request), ("force_upgrade", &mut self.force_upgrade)]
            {
                if let Some(value) = update[key].as_bool() {
                    *target = value;
                }
            }
            self.versions.clear();
            for item in update["new_ver_list"].as_array().into_iter().flatten() {
                let name = item["name"].as_str().unwrap_or_default();
                let current = item["cur_ver"].as_str().unwrap_or_default();
                let new = item["new_ver"].as_str().unwrap_or_default();
                if name == "ota" && self.ota_version.is_empty() {
                    new.clone_into(&mut self.ota_version);
                }
                self.versions.insert(name.into(), (current.into(), new.into()));
            }
            let display = update["dis_state"].as_i64().and_then(|value| i32::try_from(value).ok());
            refresh = display == Some(3) && self.display != 3;
            if self.confirmation_hold != 0 {
                self.confirmation_hold -= 1;
            } else if let Some(display) = display {
                if display != self.display {
                    self.display = if display == 1 && lan { 0 } else { display };
                }
            } else if update.get("dis_state").is_none() {
                self.display = match self.status.as_str() {
                    "DOWNLOADING" | "FLASHING" | "UPGRADE_REQUEST" | "PRE_FLASH_START" | "PRE_FLASH_SUCCESS" => 2,
                    "UPGRADE_SUCCESS" | "DOWNLOAD_FAIL" | "FLASH_FAIL" | "PRE_FLASH_FAIL" | "UPGRADE_FAIL" => 3,
                    _ => i32::from(self.new_version_state == 1),
                };
            }
        }
        if let Some(cfg) = print["cfg"].as_str().filter(|cfg| !cfg.is_empty()) {
            self.force_upgrade = u64::from_str_radix(cfg.trim_start_matches("0x"), 16).unwrap_or_default() & 4 != 0;
        }
        refresh
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::UpgradeState;

    #[test]
    fn updates_legacy_display_and_refreshes_when_explicit_upgrade_finishes() {
        let mut state = UpgradeState::default();
        assert!(!state.apply(
            &json!({
                "upgrade_state":{"status":"FLASHING","new_ver_list":[{"name":"ota","new_ver":"02.00.00.00"}]}
            }),
            false
        ));
        assert_eq!(state.display, 2);
        assert_eq!(state.ota_version, "02.00.00.00");
        assert!(state.apply(&json!({"upgrade_state":{"dis_state":3,"force_upgrade":false},"cfg":"4"}), true));
        assert!(state.force_upgrade);
        assert!(state.versions.is_empty());
        assert!(!state.apply(&json!({"upgrade_state":{"dis_state":1}}), true));
        assert_eq!(state.display, 0);
    }
}
