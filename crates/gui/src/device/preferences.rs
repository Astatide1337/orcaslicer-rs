//! AMSSetting.cpp. The three RFID/remaining switches are sent as one setting.
use super::*;
use orca_device::{MachineStatus, PrinterConfig, lan_controls::LanControl};

pub(super) struct Preferences {
    open: bool,
    remaining: bool,
    refill: bool,
    lite: bool,
    confirm_type: Option<i32>,
}
impl Preferences {
    pub(super) fn new(root: &Path, model: &str) -> Self {
        let config = PrinterConfig::read(root, model);
        let supported = |key: &str| config.as_ref().is_ok_and(|c| c.base()["print"][key] == true);
        Self {
            open: false,
            remaining: supported("support_update_remain"),
            refill: supported("support_filament_backup"),
            lite: config.as_ref().is_ok_and(|c| c.base()["use_ams_type"] == "f1"),
            confirm_type: None,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, cat: &Language, s: &MachineStatus, cmd: &mut Option<Command>) {
        if s.ams_inventory.stations.is_empty() && s.lan_controls.ams_firmware["firmware"].is_null() {
            self.open = false;
            return;
        }
        if ui.button(cat.tr("AMS Settings")).clicked() {
            self.open = true;
        }
        if !self.open {
            return;
        }
        let settings = &s.lan_controls;
        let firmware = &settings.ams_firmware;
        let switching = firmware["status"] == "SWITCHING";
        let can_switch = !switching
            && !settings.external_filament
            && !s.upgrade.is_upgrading()
            && matches!(s.print_state.as_str(), "IDLE" | "FINISH" | "FAILED");
        Window::new(cat.tr("AMS Settings")).collapsible(false).open(&mut self.open).show(ui.ctx(), |ui| {
            if let Some(types) = firmware["firmware"].as_array() {
                ui.label(cat.tr("AMS Type"));
                if switching {
                    ui.label(cat.tr("Switching"));
                } else {
                    ui.add_enabled_ui(can_switch, |ui| {
                        for kind in types {
                            if let (Some(id), Some(name)) = (kind["id"].as_i64(), kind["name"].as_str())
                                && ui.selectable_label(firmware["current_firmware_id"] == id, name).clicked()
                                && firmware["current_firmware_id"] != id
                            {
                                self.confirm_type = Some(id as i32);
                            }
                        }
                    });
                    if settings.external_filament {
                        ui.label(cat.tr("Please unload all filament before switching."));
                    }
                }
            }
            if switching {
                return;
            }
            if let Some(id) = self.confirm_type {
                ui.label(cat.tr("AMS type switching needs firmware update, taking about 30s. Switch now?"));
                ui.horizontal(|ui| {
                    if ui.add_enabled(can_switch, Button::new(cat.tr("Confirm"))).clicked() {
                        *cmd = Some(Command::LanControl(LanControl::AmsType(id)));
                        self.confirm_type = None;
                    }
                    if ui.button(cat.tr("Cancel")).clicked() {
                        self.confirm_type = None;
                    }
                });
                return;
            }
            let new_lite =
                s.firmware.get("ams_f1/0").is_some_and(|module| module.software_version.as_str() >= "00.00.07.89");
            let mut insertion = new_lite || settings.insertion.unwrap_or_default();
            let mut startup = settings.startup.unwrap_or_default();
            let mut remaining = settings.remaining.unwrap_or_default();
            let mut changed = settings.insertion.is_some()
                && !new_lite
                && !(firmware["current_firmware_id"] == 0 || firmware["firmware"].is_null() && self.lite)
                && crate::controls::tick(ui, &mut insertion, cat.tr("Insertion update")).changed();
            changed |= crate::controls::tick(ui, &mut startup, cat.tr("Update on startup")).changed();
            if settings.supports_remaining.unwrap_or(self.remaining) {
                changed |= crate::controls::tick(ui, &mut remaining, cat.tr("Update remaining capacity")).changed();
            }
            if changed {
                *cmd = Some(Command::LanControl(LanControl::AmsRead { startup, insertion, remaining }));
            }
            if settings.supports_refill.unwrap_or(self.refill) {
                let mut refill = settings.refill.unwrap_or_default();
                if crate::controls::tick(ui, &mut refill, cat.tr("AMS filament backup")).changed() {
                    *cmd = Some(Command::LanControl(LanControl::AmsRefill(refill)));
                }
            }
            if let Some(mut detect) = settings.air_print
                && crate::controls::tick(ui, &mut detect, cat.tr("Air Printing Detection")).changed()
            {
                *cmd = Some(Command::LanControl(LanControl::AmsAirPrint(detect)));
            }
        });
    }
}
