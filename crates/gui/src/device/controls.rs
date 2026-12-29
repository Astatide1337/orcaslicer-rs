//! StatusPanel controls, firmware and the read-only LIST_INFO media channel.
use super::*;
use orca_device::{LightEffect, MachineStatus, PrinterConfig};
use serde_json::{Value, json};

const SPEEDS: [&str; 4] = ["Silent", "Standard", "Sport", "Ludicrous"];
const MIN_EXTRUDE: f32 = 170.;
#[derive(Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Status,
    Assistant,
    Hardware,
    History,
    Media,
}
#[derive(Default)]
pub(super) struct Controls {
    pub page: Page,
    capabilities: Value,
    target: [Option<i32>; 3],
    fans: [Option<i32>; 3],
    history: Vec<(String, String, i32)>,
    media: Media,
    confirm: bool,
}
impl Controls {
    pub fn new(root: &Path, model: &str) -> Self {
        let capabilities = PrinterConfig::read(root, model).map(|c| c.base()["print"].clone()).unwrap_or_default();
        Self { capabilities, ..Default::default() }
    }
    pub fn observe(&mut self, s: &MachineStatus) {
        let Some(name) = s.job.get("subtask_name").and_then(Value::as_str) else { return };
        if matches!(s.print_state.as_str(), "RUNNING" | "PREPARE" | "PAUSE" | "FINISH" | "FAILED") {
            if let Some((last, state, progress)) = self.history.last_mut()
                && last == name
                && (!matches!(state.as_str(), "FINISH" | "FAILED") || state == &s.print_state)
            {
                state.clone_from(&s.print_state);
                *progress = s.progress;
            } else {
                self.history.push((name.to_owned(), s.print_state.clone(), s.progress));
            }
        }
    }
    pub fn reply(&mut self, packet: &str) -> Result<(), String> {
        self.media.receive(serde_json::from_str(packet).map_err(|e| format!("{e}"))?)
    }
    pub fn details(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        s: &MachineStatus,
        agent: &mut Option<Box<dyn LanAgent>>,
    ) -> Result<Option<Command>, String> {
        let mut command = None;
        match self.page {
            Page::History => {
                ui.heading(cat.tr("Print History"));
                ui.weak("This session");
                Grid::new("history").striped(true).show(ui, |ui| {
                    for (name, state, progress) in self.history.iter().rev() {
                        ui.label(name);
                        ui.label(state);
                        ui.label(format!("{progress}%"));
                        ui.end_row();
                    }
                });
            }
            Page::Media => {
                if let Some(agent) = agent {
                    self.media.show(ui, cat, agent.as_mut())?;
                }
            }
            Page::Hardware => {
                ui.heading(cat.tr("Firmware"));
                if ui.button(cat.tr("Refresh")).clicked() {
                    command = Some(Command::GetVersion);
                }
                for (key, module) in &s.firmware {
                    ui.label(format!(
                        "{}  {}  {}  {}",
                        key, module.product_name, module.software_version, module.available_version
                    ));
                }
                if s.upgrade.is_upgrading() {
                    ui.add(ProgressBar::new(s.upgrade.progress_percent() as f32 / 100.).show_percentage());
                }
                if s.upgrade.error != 0 {
                    ui.label(s.upgrade.error_message());
                }
                ui.separator();
                ui.heading(cat.tr("Hotends Info"));
                for n in &s.nozzles {
                    ui.label(format!("{}   {} mm   {}", n.id, n.diameter, n.nozzle_type));
                }
                if s.supports_nozzle_rack {
                    ui.heading(cat.tr("Induction Hotend Rack"));
                    let rack = &s.nozzle_rack;
                    if rack.reading_count > 0 {
                        ui.label(format!("{} {}/{}", cat.tr("Reading "), rack.reading_index, rack.reading_count));
                    }
                    let ready = rack.status == 0
                        && !s.nozzles.is_empty()
                        && !s.upgrade.is_upgrading()
                        && rack.reading_count == 0
                        && matches!(s.print_state.as_str(), "IDLE" | "FINISH" | "FAILED");
                    if ui.add_enabled(ready, Button::new(cat.tr("Read All"))).clicked() {
                        self.confirm = true;
                    }
                    self.confirm &= ready;
                    if self.confirm {
                        ui.label(cat.tr(
                            "The toolhead and hotend rack may move. Please keep your hands away from the chamber.",
                        ));
                        if ui.button(cat.tr("OK")).clicked() {
                            command = Some(Command::ReadRack);
                            self.confirm = false;
                        }
                        if ui.button(cat.tr("Cancel")).clicked() {
                            self.confirm = false;
                        }
                    }
                    for (group, pos) in &s.rack_mapping.positions {
                        ui.label(format!("{group} → {pos}"));
                    }
                    ui.label(&s.rack_mapping.reason);
                }
                ui.separator();
                ui.heading(cat.tr("Current AMS humidity"));
                Grid::new("humidity").show(ui, |ui| {
                    for key in ["AMS", "Humidity", "Temperature", "Left Time"] {
                        ui.strong(cat.tr(key));
                    }
                    ui.end_row();
                    for (id, u) in &s.ams_inventory.stations {
                        ui.label(id);
                        ui.label(
                            u.humidity_percent
                                .filter(|h| *h >= 0)
                                .map(|h| format!("{h}%"))
                                .unwrap_or_else(|| "–".into()),
                        );
                        ui.label(u.temperature.map(|t| format!("{t:.1} °C")).unwrap_or_else(|| "–".into()));
                        ui.label(
                            u.dry_minutes
                                .filter(|m| *m > 0)
                                .map(|m| format!("{m} min"))
                                .unwrap_or_else(|| cat.tr("Idle").to_string()),
                        );
                        ui.end_row();
                    }
                });
            }
            _ => {}
        }
        Ok(command)
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        s: &MachineStatus,
        idle: bool,
        cmd: &mut Option<Command>,
        bed: bool,
    ) -> Option<i32> {
        let mut bed_target = None;
        let caps = &self.capabilities;
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if ui.button(cat.tr("Light")).clicked() {
                    *cmd = Some(Command::ChamberLed {
                        secondary: false,
                        effect: if s.chamber_light_on { LightEffect::Off } else { LightEffect::On },
                    });
                }
                ui.label(cat.tr("Speed"));
                for (i, name) in SPEEDS.iter().enumerate() {
                    let label = if i == 1 { cat.context("Mode", name) } else { cat.tr(name) };
                    if ui.add_enabled(s.print_state == "RUNNING", Button::new(label)).clicked() {
                        *cmd = Some(Command::PrintSpeed(i as i32 + 1));
                    }
                }
            });
            Grid::new("control").show(ui, |ui| {
                for (i, (label, reading, key, limit)) in [
                    ("Nozzle", s.nozzle, "nozzle_temp_range", 300),
                    ("Bed", s.bed, "bed_temp_range", 120),
                    ("Chamber", s.chamber, "chamber_temp_range", 60),
                ]
                .into_iter()
                .enumerate()
                {
                    if i == 2 && caps["support_chamber_temp_edit"] != true || i == 1 && !bed {
                        continue;
                    }
                    let max = caps[key][1].as_i64().unwrap_or(limit).clamp(0, i32::MAX as i64) as i32;
                    let mut value = self.target[i].unwrap_or(reading[1] as i32);
                    ui.label(cat.tr(label));
                    if ui.add(Slider::new(&mut value, 0..=max).suffix(" °C")).changed() {
                        self.target[i] = Some(value);
                    }
                    if ui.add_enabled(self.target[i].is_some(), Button::new(cat.tr("Set"))).clicked() {
                        match i {
                            0 => *cmd = Some(Command::SetNozzle { extruder_index: 0, target_temp: value }),
                            1 => bed_target = Some(value),
                            _ => *cmd = Some(Command::SetChamber(value)),
                        }
                        self.target[i] = None;
                    }
                    ui.end_row();
                }
                for (i, label) in ["Part cooling fan", "Auxiliary part cooling fan", "Chamber fan"].iter().enumerate() {
                    if i == 1 && caps["support_aux_fan"] != true || i == 2 && caps["support_chamber_fan"] != true {
                        continue;
                    }
                    ui.label(cat.tr(label));
                    let mut percent = self.fans[i].unwrap_or((s.fans[i] * 100 + 127) / 255);
                    if ui.add(Slider::new(&mut percent, 0..=100).suffix("%")).changed() {
                        self.fans[i] = Some(percent);
                    }
                    if ui.add_enabled(self.fans[i].is_some(), Button::new(cat.tr("Set"))).clicked() {
                        *cmd = Some(Command::Fan { index: i as i32 + 1, speed: percent * 255 / 100, legacy: false });
                        self.fans[i] = None;
                    }
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                ui.label(cat.tr("Extruder"));
                for length in [-10, 10] {
                    if ui
                        .add_enabled(idle && s.nozzle[0] >= MIN_EXTRUDE, Button::new(format!("{length:+} mm")))
                        .on_disabled_hover_text(
                            cat.tr("Please heat the nozzle to above 170℃ before loading or unloading filament."),
                        )
                        .clicked()
                    {
                        *cmd = Some(Command::Extrude { index: 0, length });
                    }
                }
            });
        });
        bed_target
    }
}

#[derive(Default)]
struct Media {
    sequence: u32,
    selected: usize,
    pending: Option<(u32, usize)>,
    files: Vec<(i64, String, u64)>,
}
impl Media {
    fn receive(&mut self, root: Value) -> Result<(), String> {
        let Some((seq, kind)) = self.pending else { return Ok(()) };
        if root["sequence"] != seq {
            return Ok(());
        }
        self.pending = None;
        if kind != self.selected {
            return Ok(());
        }
        if root["result"] != 0 {
            return Err(format!("LIST_INFO {}", root["result"]));
        }
        let rows = root["reply"]["file_lists"].as_array().ok_or("Missing file list")?;
        let mut files = Vec::new();
        for f in rows {
            if kind > 0 && f["path"].as_str().unwrap_or_default().is_empty() {
                return Err("Unexpected file type".into());
            }
            files.push((
                f["time"].as_i64().unwrap_or_default(),
                f["name"].as_str().ok_or("Missing file name")?.to_owned(),
                f["size"].as_u64().ok_or("Missing size")?,
            ));
        }
        files.sort_by_key(|row| std::cmp::Reverse(row.0));
        self.files = files;
        Ok(())
    }
    fn show(&mut self, ui: &mut Ui, cat: &Language, agent: &mut dyn LanAgent) -> Result<(), String> {
        let mut request = false;
        ui.horizontal(|ui| {
            for (i, label) in ["Timelapse", "Video", "Model"].iter().enumerate() {
                request |= ui.selectable_value(&mut self.selected, i, cat.tr(label)).clicked();
            }
            request |= ui.button(cat.tr("Refresh")).clicked();
        });
        if request {
            let seq = self.sequence;
            self.sequence = seq.wrapping_add(1);
            self.files.clear();
            self.pending = None;
            let kind = ["timelapse", "video", "model"][self.selected];
            agent.media(
                &json!({"cmdtype":1,"sequence":seq,"req":{"type":kind,"api_version":2,"notify":"DETAIL"}}).to_string(),
            )?;
            self.pending = Some((seq, self.selected));
        }
        if self.pending.is_some() {
            ui.spinner();
        }
        for (_, name, size) in &self.files {
            ui.label(format!("{name}   {size} B"));
        }
        Ok(())
    }
}
pub(super) fn can_send(s: &MachineStatus) -> bool {
    s.nozzle_rack.allow_print(s.supports_nozzle_rack)
        && !s.upgrade.force_upgrade
        && !s.upgrade.consistency_request
        && !s.upgrade.is_upgrading()
        && s.rack_mapping.pending.is_none()
        && s.rack_mapping.errno == 0
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list_reply_and_preflight() {
        let mut media = Media { pending: Some((3, 0)), ..Default::default() };
        media.receive(json!({"sequence":2,"result":0})).unwrap();
        assert!(media.pending.is_some());
        media.receive(json!({"sequence":3,"result":0,"reply":{"file_lists":[{"time":3,"size":9,"name":"old"},{"time":4,"size":11,"name":"new"}]}})).unwrap();
        assert_eq!(media.files[0].1, "new");
        let mut s = MachineStatus::default();
        assert!(can_send(&s));
        s.supports_nozzle_rack = true;
        s.nozzle_rack.reading_count = 1;
        assert!(!can_send(&s));
        s.nozzle_rack.reading_count = 0;
        s.upgrade.force_upgrade = true;
        assert!(!can_send(&s));
    }
}
