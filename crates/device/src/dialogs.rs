//! Decisions from AMSDryControl.cpp, PartSkipDialog.cpp and UpgradePanel.cpp.
use std::collections::{BTreeMap, BTreeSet};

use crate::{AmsStation, Command, UpgradeState, status::FirmwareModule};

impl AmsStation {
    pub fn supports_drying(&self, remote: bool) -> bool {
        remote && self.exists && matches!(self.kind, 3 | 4)
    }

    pub fn drying_limits(&self) -> (&'static str, i32, i32) {
        if self.kind == 3 { ("AMS2", 45, 65) } else { ("AMS-S", 45, 85) }
    }

    pub fn drying_idle(&self) -> bool {
        self.drying.substatus.is_none() || matches!(self.drying.status, None | Some(0 | 3))
    }

    pub fn drying_blocker_text(&self) -> String {
        let mut formatted = String::new();
        for reason in self.drying_blockers() {
            let (title, description) = drying_error(reason);
            formatted.push_str(&format!("*{title}\n"));
            if !description.is_empty() {
                formatted.push_str(&format!("  {description}"));
                if reason != 3 {
                    formatted.push('\n');
                }
            }
        }
        formatted
    }

    pub fn drying_blockers(&self) -> Vec<i32> {
        let reasons = self.drying.cannot_dry.as_deref().unwrap_or_default();
        if matches!(reasons, [] | [6]) {
            return vec![];
        }
        let mut ordered: Vec<_> = [6, 2, 3, 10].into_iter().find(|code| reasons.contains(code)).into_iter().collect();
        if reasons.contains(&1) {
            ordered.push(1);
        }
        ordered.extend(reasons.iter().copied().filter(|code| matches!(code, 4 | 5 | 7 | 8)));
        if ordered.is_empty() {
            ordered.push(0);
        }
        ordered
    }
}

pub fn drying_error(code: i32) -> (&'static str, &'static str) {
    match code {
        1 => (
            "Insufficient power",
            "Too many AMS drying simultaneously. Please plug in the power or stop other drying processes before starting.",
        ),
        2 => ("AMS is busy", "AMS is calibrating | reading RFID | loading/unloading material, please wait."),
        3 => ("Filament in AMS outlet", "The high drying temperature may cause AMS blockage, please unload first."),
        4 => ("Initiating AMS drying", ""),
        5 => ("Not supported in 2D mode", ""),
        6 => ("Task in progress", "The AMS might be in use during Task."),
        7 => ("Upgrading", "Firmware update in progress, please wait..."),
        8 => ("Insufficient power", "Please plug in the power and then use the drying function."),
        10 => (
            "Filament in AMS outlet",
            "The high drying temperature may cause AMS blockage. Please unload the filament manually before proceeding.",
        ),
        _ => ("System is busy", "Initiating other drying processes, please wait a few seconds..."),
    }
}

pub fn skip_objects(
    parts: &BTreeMap<i32, String>,
    selected: &BTreeSet<i32>,
    skipped: &[i32],
    labeled: bool,
) -> Result<Command, &'static str> {
    let ids: Vec<_> = selected.iter().copied().filter(|id| parts.contains_key(id) && !skipped.contains(id)).collect();
    if ids.is_empty() {
        return Err("Nothing selected");
    }
    if parts.len()
        + skipped.iter().copied().collect::<BTreeSet<_>>().iter().filter(|id| !parts.contains_key(id)).count()
        > 64
    {
        return Err("Over 64 objects in single plate");
    }
    if !labeled {
        return Err("The current print job cannot be skipped");
    }
    if parts.keys().all(|id| selected.contains(id) || skipped.contains(id)) {
        Ok(Command::Stop)
    } else {
        Ok(Command::SkipObjects(ids))
    }
}

impl UpgradeState {
    pub fn panel_status(&self) -> Option<&'static str> {
        match self.display {
            2 => Some("Updating"),
            3 if self.status == "UPGRADE_FAIL" => Some("Update failed"),
            3 => Some("Update successful"),
            _ => None,
        }
    }

    pub fn printer_version(&self, module: Option<&FirmwareModule>) -> String {
        if self.is_upgrading() {
            return "-".into();
        }
        let update = self.versions.get("ota").filter(|(current, new)| current != new);
        let old = self.new_version_state == 1 && self.versions.is_empty() && !self.ota_version.is_empty();
        if let Some((current, new)) = update {
            let flags = module.map_or(0, |module| module.flags);
            return format!("{}->{}", beta(current, flags), beta(new, flags >> 2));
        }
        let Some(module) = module else { return "-".into() };
        if old {
            return format!(
                "{}->{}",
                beta(&module.software_version, module.flags),
                beta(&self.ota_version, module.flags >> 2)
            );
        }
        format!(
            "{}(Latest version){}",
            module.software_version,
            if module.flags & 3 == 2 { " (Beta version)" } else { "" }
        )
    }
}

fn beta(version: &str, flag: i32) -> String {
    if flag & 3 == 2 { format!("{version}(Beta version)") } else { version.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drying_status_and_blocker_priority() {
        let mut station = AmsStation { kind: 3, exists: true, ..Default::default() };
        assert!(station.supports_drying(true));
        assert!(!station.supports_drying(false));
        assert_eq!(station.drying_limits(), ("AMS2", 45, 65));
        station.drying.status = Some(3);
        station.drying.substatus = Some(1);
        assert!(station.drying_idle());
        station.drying.status = Some(5);
        assert!(!station.drying_idle());
        station.drying.cannot_dry = Some(vec![2, 8, 6, 1, 10]);
        assert_eq!(station.drying_blockers(), [6, 1, 8]);
        station.drying.cannot_dry = Some(vec![6]);
        assert!(station.drying_blockers().is_empty());
    }

    #[test]
    fn skip_limit_and_stop_include_already_skipped_objects() {
        let parts = (1..=64).map(|i| (i, i.to_string())).collect();
        let selected = BTreeSet::from([63, 2]);
        let (message, qos) = skip_objects(&parts, &selected, &[2], true).unwrap().message(10);
        assert_eq!(message["print"]["obj_list"], serde_json::json!([63]));
        assert_eq!(qos, 1);
        assert!(matches!(skip_objects(&parts, &selected, &[65], true), Err("Over 64 objects in single plate")));
        assert!(matches!(
            skip_objects(&parts, &BTreeSet::from([64]), &(1..64).collect::<Vec<_>>(), true),
            Ok(Command::Stop)
        ));
        assert!(matches!(skip_objects(&parts, &selected, &[], false), Err("The current print job cannot be skipped")));
    }

    #[test]
    fn firmware_version_and_progress_follow_display_state() {
        let module = FirmwareModule { software_version: "01.02".into(), flags: 10, ..Default::default() };
        let mut state = UpgradeState::default();
        state.apply(&serde_json::json!({"upgrade_state":{"status":"FLASHING","progress":"27","dis_state":2}}), true);
        assert_eq!(state.printer_version(Some(&module)), "-");
        assert_eq!(state.panel_status(), Some("Updating"));
        assert_eq!(state.progress_percent(), 27);
        state.apply(&serde_json::json!({"upgrade_state":{"status":"UPGRADE_FAIL","dis_state":3}}), true);
        assert_eq!(state.panel_status(), Some("Update failed"));
        assert_eq!(state.printer_version(Some(&module)), "01.02(Latest version) (Beta version)");
    }
}
