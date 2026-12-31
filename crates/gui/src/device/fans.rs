//! FanControl.cpp. Commands use the same ten increments as the printer popover.
use super::*;
use orca_device::{MachineStatus, lan_controls::LanControl};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Fans {
    warned: bool,
    pending: Option<LanControl>,
    speeds: std::collections::BTreeMap<i32, (i32, std::time::Instant)>,
}

const LABELS: [&str; 4] = ["Heatbreak fan", "Part cooling fan", "Auxiliary part cooling fan", "Chamber fan"];

impl Fans {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        s: &MachineStatus,
        caps: &Value,
        cmd: &mut Option<Command>,
    ) {
        let report = &s.lan_controls;
        let printing = matches!(s.print_state.as_str(), "RUNNING" | "PREPARE" | "PAUSE" | "SLICING");
        let duct = &report.duct;
        let mode_id = duct["modeCur"].as_i64().unwrap_or(-1);
        if let Some(modes) = duct["modeList"].as_array() {
            ui.horizontal_wrapped(|ui| {
                for mode in modes {
                    let id = mode["modeId"].as_i64().unwrap_or(-1);
                    let label = match id {
                        0 => "Cooling",
                        1 => "Heating",
                        3 => "Full Cooling",
                        255 => "Init",
                        _ => continue,
                    };
                    if ui.add_enabled(!printing && id != mode_id, Button::new(cat.tr(label))).clicked() {
                        *cmd = Some(Command::LanControl(LanControl::AirDuct { mode: id as i32, submode: -1 }));
                    }
                }
                if mode_id == 0 && report.cooling_filter {
                    let mut filtered = duct["subMode"] == 1;
                    if crate::controls::tick(ui, &mut filtered, cat.context("air_duct", "Filter")).changed() {
                        let change = LanControl::AirDuct { mode: 0, submode: i32::from(filtered) };
                        if printing {
                            self.pending = Some(change);
                        } else {
                            *cmd = Some(Command::LanControl(change));
                        }
                    }
                }
            });
            let mode = modes.iter().find(|mode| mode["modeId"] == mode_id);
            for part in duct["parts"].as_array().into_iter().flatten() {
                let Some(encoded) = part["id"].as_i64() else { continue };
                let id = ((encoded >> 4) & 255) as i32;
                if encoded & 15 != 0 {
                    continue;
                }
                let label = LABELS.get(id as usize).copied().unwrap_or(match id {
                    4 => "Heatbreak fan",
                    5 => "MC Board Fan",
                    6 => "Internal circulation fan",
                    10 => "Auxiliary part cooling fan",
                    _ => "Fan",
                });
                let has = |key: &str| {
                    mode.and_then(|m| m[key].as_array())
                        .is_some_and(|ids| ids.iter().any(|v| v.as_i64().is_some_and(|v| v >> 4 == i64::from(id))))
                };
                if mode_id >= 0 && (has("off") || !has("ctrl")) {
                    ui.label(format!("{} · {}", cat.tr(label), cat.tr(if has("off") { "Off" } else { "Auto" })));
                } else {
                    let step = (part["state"].as_i64().unwrap_or_default() & 255) as i32 / 10;
                    self.row(ui, cat, (id, label, step.clamp(0, 10)), (!report.modern, printing), cmd);
                }
            }
        } else {
            for (i, label) in LABELS.iter().skip(1).enumerate() {
                if i == 1 && !report.aux_fan.unwrap_or(caps["support_aux_fan"] == true)
                    || i == 2 && !report.chamber_fan.unwrap_or(caps["support_chamber_fan"] == true)
                {
                    continue;
                }
                let step = (s.fans[i].clamp(0, 255) * 10 + 127) / 255;
                self.row(ui, cat, (i as i32 + 1, label, step), (!report.modern, printing), cmd);
            }
        }
        if let Some(change) = self.pending.clone() {
            let mut open = true;
            Window::new(cat.tr("Warning")).collapsible(false).open(&mut open).show(ui.ctx(), |ui| {
                let warning = if matches!(change, LanControl::AirDuct { .. }) {
                    "Enabling filtration during printing may reduce cooling and affect print quality. Please choose carefully."
                } else {
                    "Changing fan speed during printing may affect print quality, please choose carefully."
                };
                ui.label(cat.tr(warning));
                if ui.button(cat.tr("Change Anyway")).clicked() {
                    self.record(change, cmd);
                    self.pending = None;
                }
                if ui.button(cat.tr("Cancel")).clicked() {
                    self.pending = None;
                }
            });
            if !open {
                self.pending = None;
            }
        }
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        (id, label, reported): (i32, &str, i32),
        (legacy, printing): (bool, bool),
        cmd: &mut Option<Command>,
    ) {
        let step = self.speeds.get(&id).filter(|(_, time)| time.elapsed().as_secs() < 2).map_or(reported, |v| v.0);
        ui.horizontal(|ui| {
            ui.label(cat.tr(label));
            let mut next = None;
            if ui.button(cat.tr(if step == 0 { "On" } else { "Off" })).clicked() {
                next = Some(if step == 0 { 10 } else { 0 });
            }
            if ui.add_enabled(step > 0, Button::new("−")).clicked() {
                next = Some(step - 1);
            }
            ui.monospace(format!("{}%", step * 10));
            if ui.add_enabled(step < 10, Button::new("+")).clicked() {
                next = Some(step + 1);
            }
            if let Some(step) = next {
                let change = LanControl::FanStep { index: id, step, legacy };
                if printing && !self.warned {
                    self.warned = true;
                    self.pending = Some(change);
                } else {
                    self.record(change, cmd);
                }
            }
        });
    }

    fn record(&mut self, change: LanControl, cmd: &mut Option<Command>) {
        if let LanControl::FanStep { index, step, .. } = change {
            self.speeds.insert(index, (step, std::time::Instant::now()));
        }
        *cmd = Some(Command::LanControl(change));
    }
}
