//! Monitor.cpp and StatusPanel.cpp. LAN I/O belongs to the caller.
use super::*;
use orca_device::{Command, ConnectionMode, Device, Discovery, ErrorCatalog, PrintParams, Transport};
use std::sync::mpsc::{Receiver, TryRecvError};
mod mapping;

/// A connected local transport, its discovery identity and the incoming push stream.
/// The transport must enqueue commands without waiting for a printer response.
/// For start_print it must copy the supplied project before returning.
pub struct LanSession {
    printer: Discovery,
    reports: Receiver<String>,
    transport: Box<dyn Transport<Error = String> + Send>,
}
impl LanSession {
    pub fn new(
        printer: Discovery,
        reports: Receiver<String>,
        transport: impl Transport<Error = String> + Send + 'static,
    ) -> Result<Self, String> {
        if printer.connect_type != "lan" || printer.dev_id.is_empty() {
            return Err("Expected a LAN printer".into());
        }
        Ok(Self { printer, reports, transport: Box::new(transport) })
    }
}
impl Transport for LanSession {
    type Error = String;
    fn publish(&mut self, mode: ConnectionMode, id: &str, json: &str, qos: i32, flags: i32) -> Result<(), String> {
        self.transport.publish(mode, id, json, qos, flags)
    }
    fn start_print(&mut self, mode: ConnectionMode, p: &PrintParams) -> Result<(), String> {
        self.transport.start_print(mode, p)
    }
}
pub(super) struct Monitor {
    link: LanSession,
    device: Device,
    sequence: i32,
    live: bool,
    disconnected: bool,
    submitted: bool,
    hms: ErrorCatalog,
    assistant: bool,
    stop: bool,
    mapping: Option<mapping::Dialog>,
}
pub(super) fn report_trays(s: &orca_device::MachineStatus) -> Vec<orca_device::Tray> {
    mapping::trays(s)
}
impl Monitor {
    pub(super) fn sync_trays(&self) -> Vec<orca_device::Tray> {
        report_trays(&self.device.status)
    }
    pub fn new(link: LanSession, root: &Path) -> Self {
        let device = Device { id: link.printer.dev_id.clone(), mode: ConnectionMode::Lan, status: Default::default() };
        let hms = link
            .printer
            .dev_id
            .get(..3)
            .and_then(|prefix| ErrorCatalog::load(root, "en", prefix).ok())
            .unwrap_or_default();
        Self {
            link,
            device,
            sequence: 20000,
            live: false,
            disconnected: false,
            submitted: false,
            hms,
            assistant: false,
            stop: false,
            mapping: None,
        }
    }
    fn poll(&mut self) -> Result<(), String> {
        for _ in 0..64 {
            match self.link.reports.try_recv() {
                Ok(json) => {
                    self.device.status.apply(&json).map_err(|e| e.to_string())?;
                    self.live = !self.device.status.print_state.is_empty();
                    if matches!(self.device.status.print_state.as_str(), "RUNNING" | "PREPARE" | "PAUSE") {
                        self.submitted = false;
                    } else {
                        self.stop = false;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.disconnected = true;
                    self.live = false;
                    break;
                }
            }
        }
        Ok(())
    }
    fn send(&mut self, c: Command) -> Result<(), String> {
        if !self.live {
            return Err("Printer offline".into());
        }
        self.device.send(&mut self.link, &mut self.sequence, c).map_err(|e| format!("{e:?}"))
    }
    fn start(&mut self, params: PrintParams) -> Result<(), String> {
        if self.submitted
            || !self.live
            || !matches!(self.device.status.print_state.as_str(), "IDLE" | "FINISH" | "FAILED")
        {
            return Err("Printer is not ready".into());
        }
        self.device.start_print(&mut self.link, params).map_err(|e| format!("{e:?}"))?;
        self.submitted = true;
        Ok(())
    }
    fn show(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        job: Option<(&job::Output, &Editor)>,
        bundle: Option<&orca_presets::PresetBundle>,
    ) -> Result<(), String> {
        let s = &self.device.status;
        ui.horizontal(|ui| {
            ui.heading(&self.link.printer.dev_name);
            ui.weak(format!("LAN · {}", self.link.printer.dev_ip));
            ui.separator();
            ui.selectable_value(&mut self.assistant, false, cat.tr("Status"));
            ui.selectable_value(&mut self.assistant, true, cat.tr("Assistant(HMS)"));
        });
        ui.separator();
        if !self.live {
            ui.label(cat.tr(if self.disconnected { "Printer offline" } else { "Connecting…" }));
            self.mapping = None;
            return Ok(());
        }
        if self.assistant {
            if s.print_error > 0 {
                ui.strong(s.print_error_code());
                if let Some(text) = self.hms.print_error("en", s.print_error) {
                    ui.label(text);
                }
            }
            if s.hms.is_empty() && s.print_error <= 0 {
                ui.label(cat.tr("No errors"));
            }
            for item in &s.hms {
                ui.group(|ui| {
                    ui.strong(format!("HMS {} · {}", item.long_code, item.level));
                    if let Some(text) = self.hms.hms("en", &item.long_code) {
                        ui.label(text);
                    }
                });
            }
            return Ok(());
        }
        let mut cmd = None;
        let mut request = false;
        let paused = s.print_state == "PAUSE";
        let running = matches!(s.print_state.as_str(), "RUNNING" | "PREPARE" | "PAUSE");
        let idle = matches!(s.print_state.as_str(), "IDLE" | "FINISH" | "FAILED");
        ui.columns(2, |cols| {
            cols[0].group(|ui| {
                ui.set_width(ui.available_width());
                ui.heading(cat.tr("Camera"));
                ui.add_space(72.);
                ui.vertical_centered(|ui| ui.label("Camera streaming is unavailable without a video backend."));
                ui.add_space(72.);
            });
            cols[0].group(|ui| {
                ui.set_width(ui.available_width());
                ui.heading(&s.print_state);
                if let Some(name) = s.job.get("subtask_name").and_then(|v| v.as_str()) {
                    ui.label(name);
                }
                ui.add(ProgressBar::new(s.progress as f32 / 100.).show_percentage());
                ui.label(format!("{} min", s.remaining_seconds / 60));
                if let (Some(layer), Some(total)) = (s.job.get("layer_num"), s.job.get("total_layer_num")) {
                    ui.label(format!("{} {layer} / {total}", cat.tr("Layer")));
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.submitted && idle && job.is_some(), Button::new(cat.tr("Print"))).clicked()
                    {
                        request = true;
                    }
                    if ui
                        .add_enabled(
                            paused || s.print_state == "RUNNING",
                            Button::new(if paused { cat.tr("Resume") } else { cat.context("Verb", "Pause") }),
                        )
                        .clicked()
                    {
                        cmd = Some(if paused { Command::Resume } else { Command::Pause });
                    }
                    if self.submitted {
                        ui.label(cat.tr("Sent"));
                    }
                    if ui.add_enabled(running, Button::new(cat.tr("Stop"))).clicked() {
                        self.stop = true;
                    }
                });
            });
            cols[1].group(|ui| {
                ui.set_width(ui.available_width());
                ui.heading(cat.tr("Temperature"));
                Grid::new("temperatures").spacing([24., 12.]).show(ui, |ui| {
                    for (label, [actual, target]) in [("Nozzle", s.nozzle), ("Bed", s.bed), ("Chamber", s.chamber)] {
                        ui.label(cat.tr(label));
                        ui.strong(format!("{actual:.1} / {target:.0} °C"));
                        ui.end_row();
                    }
                });
                ui.separator();
                ui.heading(cat.tr("Fans"));
                for (label, value) in ["Part cooling fan", "Auxiliary part cooling fan", "Chamber fan", "Heatbreak fan"]
                    .into_iter()
                    .zip(s.fans)
                {
                    ui.label(cat.tr(label));
                    ui.add(
                        ProgressBar::new(value as f32 / if label == "Heatbreak fan" { 15. } else { 255. })
                            .show_percentage(),
                    );
                }
            });
            cols[1].group(|ui| {
                ui.set_width(ui.available_width());
                ui.heading("AMS");
                let trays = mapping::trays(s);
                if trays.is_empty() {
                    ui.weak(cat.tr("Not connected"));
                }
                for tray in trays {
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            Color32::from_rgb(tray.filament.rgba[0], tray.filament.rgba[1], tray.filament.rgba[2]),
                            "●",
                        );
                        ui.label(mapping::label(&tray));
                    });
                }
            });
        });
        if self.stop {
            let mut open = running;
            Window::new(cat.tr("Stop")).collapsible(false).open(&mut open).show(ui.ctx(), |ui| {
                ui.label(cat.tr("Are you sure you want to stop this print?"));
                ui.horizontal(|ui| {
                    if ui.button(cat.tr("Stop")).clicked() {
                        cmd = Some(Command::Stop);
                        self.stop = false;
                    }
                    if ui.button(cat.tr("Cancel")).clicked() {
                        self.stop = false;
                    }
                });
            });
            self.stop &= open;
        }
        if let Some(c) = cmd {
            self.send(c)?;
        }
        if !idle || job.is_none() {
            self.mapping = None;
        }
        if let Some((out, e)) = job {
            if request {
                self.mapping = Some(mapping::Dialog::new(e, bundle, &self.device.status));
            }
            if let Some(mut dialog) = self.mapping.take() {
                if !dialog.current(e, &self.device.status) {
                    return Err("Plate or AMS changed. Review the mapping again.".into());
                }
                let (open, print) = dialog.show(ui.ctx(), cat);
                if print {
                    self.start(dialog.params(&self.link.printer, out, e)?)?;
                } else if open {
                    self.mapping = Some(dialog);
                }
            }
        }
        Ok(())
    }
}
impl App {
    pub(super) fn device_page(&mut self, ui: &mut Ui) {
        let Some(monitor) = &mut self.monitor else {
            ui.heading(self.tr("Device"));
            ui.label("No LAN transport connected. The proprietary network plugin is not loaded.");
            self.printer_buttons(ui);
            return;
        };
        let compatible = self.settings.bundle.as_ref().is_some_and(|b| {
            b.vendors.values().flat_map(|v| v.models.values()).any(|model| {
                Some(model.name.as_str()) == self.editor.scene.config.string("printer_model")
                    && model.model_id == monitor.link.printer.dev_type
            })
        });
        let job = self
            .output
            .as_ref()
            .filter(|((revision, _), o)| {
                compatible
                    && self.editor.scene.calibration.is_none()
                    && *revision == self.editor.revision
                    && o.contains(self.editor.scene.current)
            })
            .map(|(_, out)| (out, &self.editor));
        ScrollArea::vertical().show(ui, |ui| {
            if let Err(e) = monitor.show(ui, &self.cat, job, self.settings.bundle.as_ref()) {
                self.message = e;
            }
        });
    }
    pub(super) fn poll_device(&mut self, ctx: &Context) {
        if let Some(monitor) = &mut self.monitor
            && !monitor.disconnected
        {
            if let Err(e) = monitor.poll() {
                self.message = e;
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}

#[cfg(test)]
mod tests;
