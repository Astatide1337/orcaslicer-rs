//! Monitor.cpp and StatusPanel.cpp. The transport queues LAN I/O.
use super::*;
use orca_device::lan;
use orca_device::{Command, ConnectionMode, Device, Discovery, ErrorCatalog, PrintParams, Transport};
use serde_json::json;
use std::sync::mpsc::{Receiver, TryRecvError};
mod ams;
mod camera;
mod controls;
pub(crate) use camera::SECTION as CAMERA;
mod dialogs;
mod errors;
mod extrusion;
mod fans;
mod moonraker;
mod motion;
mod options;
mod picker;
pub(super) use picker::Bambu;
mod preferences;
pub(super) use moonraker::Moonraker;
mod wizard;
/// Optional printer-agent operations outside the MQTT command channel.
/// Queue work immediately. Deliver LIST_INFO replies on the session report stream.
pub trait LanAgent: Send {
    /// Nonblocking media tunnel replies and decoded JPEG/PNG camera frames.
    fn next_media(&mut self) -> Option<MediaPacket> {
        None
    }
    fn start_storage_print(&mut self, _params: &PrintParams) -> Result<(), String> {
        Err("Browsing file in storage is not supported in LAN Only Mode.".into())
    }
    fn media(&mut self, request: &str) -> Result<(), String>;
    fn set_bed(&mut self, temperature: i32, sequence: i32) -> Result<(), String>;
}
mod ams_position;
mod mapping;
mod media;
mod multi;
pub(crate) use ams::palette;
pub(crate) use mapping::slot_name;
pub(crate) use multi::Fleet;

/// A connected local transport, its discovery identity and the incoming push stream.
/// The transport must enqueue commands without waiting for a printer response.
/// For start_print it must copy the supplied project before returning.
pub struct LanSession {
    agent: Option<Box<dyn LanAgent>>,
    printer: Discovery,
    reports: Receiver<String>,
    transport: LanTransport,
}
enum LanTransport {
    Injected(Box<dyn Transport<Error = String> + Send>),
    Native(lan::Session),
}

impl LanSession {
    fn native(printer: lan::Printer, dir: PathBuf) -> Result<Self, String> {
        let identity = printer.identity();
        let (session, reports) = lan::Session::connect(printer, dir, lan::Ports::default())?;
        Ok(Self { agent: None, printer: identity, reports, transport: LanTransport::Native(session) })
    }

    fn transport(&mut self) -> &mut dyn Transport<Error = String> {
        match &mut self.transport {
            LanTransport::Injected(transport) => transport.as_mut(),
            LanTransport::Native(session) => session,
        }
    }

    pub fn with_agent(mut self, agent: impl LanAgent + 'static) -> Self {
        self.agent = Some(Box::new(agent));
        self
    }
    pub fn new(
        printer: Discovery,
        reports: Receiver<String>,
        transport: impl Transport<Error = String> + Send + 'static,
    ) -> Result<Self, String> {
        if printer.connect_type != "lan" || printer.dev_id.is_empty() {
            return Err("Expected a LAN printer".into());
        }
        Ok(Self { agent: None, printer, reports, transport: LanTransport::Injected(Box::new(transport)) })
    }
}
impl Transport for LanSession {
    type Error = String;
    fn publish(&mut self, mode: ConnectionMode, id: &str, json: &str, qos: i32, flags: i32) -> Result<(), String> {
        self.transport().publish(mode, id, json, qos, flags)
    }
    fn start_print(&mut self, mode: ConnectionMode, p: &PrintParams) -> Result<(), String> {
        self.transport().start_print(mode, p)
    }
}
pub(super) struct Monitor {
    link: LanSession,
    device: Device,
    sequence: i32,
    live: bool,
    disconnected: bool,
    submitted: bool,
    connection: String,
    network_notice: String,
    uploading_only: Option<String>,
    errors: errors::Errors,
    controls: controls::Controls,
    dialogs: dialogs::Dialogs,
    wizard: wizard::Wizard,
    preferences: preferences::Preferences,
    extrusion: extrusion::Extrusion,
    blacklist: orca_device::FilamentBlacklist,
    stop: bool,
    ams: ams::Panel,
    media: media::Media,
    camera: camera::Camera,
    motion: motion::Panel,
    mapping: Option<mapping::Dialog>,
    /// What the printer model can do, which depends on its firmware.
    model: Option<orca_device::PrinterConfig>,
    firmware: String,
    /// The folder with the resources.
    root: PathBuf,
}
pub(super) fn report_trays(s: &orca_device::MachineStatus) -> Vec<orca_device::Tray> {
    mapping::trays(s)
}
impl controls::Controls {
    pub fn tabs(&mut self, ui: &mut Ui, cat: &Language, files: bool) {
        for (page, name) in [
            (controls::Page::Status, "Status"),
            (controls::Page::Assistant, "Assistant(HMS)"),
            (controls::Page::Hardware, "Printer"),
            (controls::Page::History, "Print History"),
        ] {
            ui.selectable_value(&mut self.page, page, cat.tr(name));
        }
        if files {
            ui.selectable_value(&mut self.page, controls::Page::Media, cat.tr("Files"));
        }
        ui.selectable_value(&mut self.page, controls::Page::Firmware, cat.tr("Firmware"));
    }
}
impl Monitor {
    // Plater::check_printer_initialized skips extruders with an unknown nozzle type.
    fn missing_nozzle_flow(&self) -> bool {
        let r = &self.device.status.readiness;
        r.extruders
            .iter()
            .any(|e| r.nozzles.iter().any(|n| n.id == e.nozzle && !n.material.is_empty() && n.flow.is_none()))
    }
    // DevPrinterConfigUtil::is_printer_model_compatible
    fn accepts_model(&self, source: &str) -> bool {
        let target = &self.link.printer.dev_type;
        source.is_empty() || target.is_empty() || source == target || self.dialogs.accepts_model(source)
    }
    pub(super) fn sync_trays(&self) -> Vec<orca_device::Tray> {
        report_trays(&self.device.status)
    }
    pub fn new(link: LanSession, root: &Path) -> Self {
        let mut device = Device {
            id: link.printer.dev_id.clone(),
            mode: ConnectionMode::Lan,
            status: orca_device::MachineStatus::default(),
        };
        device.status.lan_mode = true;
        let model = orca_device::PrinterConfig::read(root, &link.printer.dev_type).ok();
        if let Some(model) = &model {
            device.status.configure(model, "");
        }
        Self {
            wizard: Default::default(),
            preferences: preferences::Preferences::new(root, &link.printer.dev_type),
            extrusion: Default::default(),
            dialogs: dialogs::Dialogs::new(root, &link.printer.dev_type),
            controls: controls::Controls::new(root, &link.printer.dev_type),
            blacklist: orca_device::FilamentBlacklist::read(root).unwrap_or_default(),
            link,
            device,
            sequence: 20000,
            live: false,
            disconnected: false,
            submitted: false,
            connection: String::new(),
            network_notice: String::new(),
            uploading_only: None,
            errors: Default::default(),
            stop: false,
            ams: Default::default(),
            media: Default::default(),
            camera: Default::default(),
            motion: Default::default(),
            mapping: None,
            model,
            firmware: String::new(),
            root: root.into(),
        }
    }
    fn poll(&mut self) -> Result<(), String> {
        if let LanTransport::Native(session) = &mut self.link.transport {
            for _ in 0..32 {
                match session.event() {
                    Some(lan::Event::Online) => {
                        self.connection.clear();
                        self.disconnected = false;
                    }
                    Some(lan::Event::Offline(message)) => {
                        self.connection = message;
                        self.live = false;
                        self.device.status.print_state.clear();
                        self.submitted = false;
                    }
                    Some(lan::Event::Notice(message)) => self.network_notice = message,
                    Some(lan::Event::TransferFinished(result)) => {
                        let uploaded = self.uploading_only.take();
                        self.network_notice = match result {
                            Ok(()) => uploaded.map_or_else(
                                || "Printer accepted the print request.".into(),
                                |filename| format!("File uploaded. {filename}"),
                            ),
                            Err(error) => {
                                self.submitted = false;
                                error
                            }
                        };
                    }
                    None => break,
                }
            }
        }

        if let Some(agent) = self.link.agent.as_mut() {
            for _ in 0..16 {
                let Some(packet) = agent.next_media() else { break };
                match packet {
                    MediaPacket::Frame(data) => self.media.frame = Some(data),
                    MediaPacket::Reply { header, body } => self.media.packet(header, &body)?,
                }
            }
        }
        for _ in 0..64 {
            match self.link.reports.try_recv() {
                Ok(json) => {
                    if json.contains("\"sequence\"")
                        && let Ok(value) = serde_json::from_str::<serde_json::Value>(&json)
                        && value.get("sequence").is_some()
                        && value.get("result").is_some()
                    {
                        self.media.receive(value)?;
                        continue;
                    }
                    self.device.status.apply(&json).map_err(|e| e.to_string())?;
                    self.adapt();
                    self.controls.observe(&self.device.status);
                    self.live = self.connection.is_empty() && !self.device.status.print_state.is_empty();
                    if self.dialogs.parts.as_mut().is_some_and(|parts| !parts.observe(&self.device.status)) {
                        self.dialogs.parts = None;
                    }
                    if self.live && self.device.status.firmware_refresh_requested {
                        self.device.status.firmware_refresh_requested = false;
                        self.send(Command::GetVersion)?;
                    }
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
    /// Reads the reports with the settings for the printer's firmware.
    fn adapt(&mut self) {
        let version = self.device.status.firmware.get("ota").map_or("", |m| &m.software_version);
        if version != self.firmware
            && let Some(model) = &self.model
        {
            self.firmware = version.into();
            self.device.status.configure(model, &self.firmware);
        }
    }
    fn send(&mut self, c: Command) -> Result<(), String> {
        if !self.live {
            return Err("Printer offline".into());
        }
        if let Command::ChamberLed { secondary: false, effect } = c {
            return self
                .device
                .set_chamber_light(&mut self.link, &mut self.sequence, effect)
                .map_err(|e| format!("{e:?}"));
        }
        if let Command::SetPrintOption(option, value, sensitivity) = c {
            return self
                .device
                .set_print_option(&mut self.link, &mut self.sequence, option, value, sensitivity)
                .map_err(|e| format!("{e:?}"));
        }
        let control = if let Command::LanControl(action) = &c { Some(action.clone()) } else { None };
        let confirming_upgrade = matches!(c, Command::ConfirmUpgrade);
        self.device.send(&mut self.link, &mut self.sequence, c).map_err(|e| format!("{e:?}"))?;
        if let Some(action) = control {
            self.device.status.lan_controls.sent(&action, chrono::Utc::now().timestamp());
            self.extrusion.sent(&action);
        }
        if confirming_upgrade {
            self.device.status.upgrade.confirmation_sent();
        }
        Ok(())
    }
    fn run_motion(&mut self, motion: motion::Motion, core_xy: bool) -> Result<(), String> {
        match motion {
            motion::Motion::Extrude { index, length } => return self.send(Command::Extrude { index, length }),
            motion::Motion::SelectExtruder(id) => {
                let sent = self.send(Command::SelectExtruder(id));
                if sent.is_err() {
                    self.motion.asked = None;
                }
                return sent;
            }
            motion::Motion::RetrySwitch => return self.send(Command::AmsControl("resume")),
            motion::Motion::QuitSwitch => return self.send(Command::AmsControl("abort")),
            motion::Motion::Home | motion::Motion::Move(..) => {}
        }
        if !self.live {
            return Err("Printer offline".into());
        }
        let printing = matches!(self.device.status.print_state.as_str(), "RUNNING" | "PREPARE" | "PAUSE" | "SLICING");
        match motion {
            motion::Motion::Home => self.device.home_axis(&mut self.link, &mut self.sequence, printing),
            motion::Motion::Move(name, distance) => {
                // XY moves at 3000 mm/min, Z and the extruder at 900.
                let speed = if matches!(name, "X" | "Y") { 3000 } else { 900 };
                let movement = orca_device::AxisMove { name, unit: 1., distance, speed };
                self.device.move_axis(&mut self.link, &mut self.sequence, core_xy, movement).map(|_| ())
            }
            _ => Ok(()),
        }
        .map_err(|e| format!("{e:?}"))
    }
    fn start(&mut self, params: PrintParams) -> Result<(), String> {
        if self.submitted
            || !controls::can_send(&self.device.status)
            || !self.live
            || !matches!(self.device.status.print_state.as_str(), "IDLE" | "FINISH" | "FAILED")
        {
            return Err("Printer is not ready".into());
        }
        let parts = dialogs::Parts::load(&params);
        self.device.start_print(&mut self.link, params).map_err(|e| format!("{e:?}"))?;
        self.dialogs.parts = parts;
        self.dialogs.skip = false;
        self.submitted = true;
        Ok(())
    }
    fn show(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        job: Option<(&job::Output, &Editor)>,
        bundle: Option<&orca_presets::PresetBundle>,
        settings: &mut serde_json::Value,
    ) -> Result<(), String> {
        let native = matches!(self.link.transport, LanTransport::Native(_));
        let s = &self.device.status;
        let page_was_firmware = self.controls.page == controls::Page::Firmware;
        ui.horizontal(|ui| {
            ui.heading(&self.link.printer.dev_name);
            ui.weak(format!("LAN · {}", self.link.printer.dev_ip));
            ui.separator();
            self.controls.tabs(ui, cat, self.link.agent.is_some());
            picker::button(ui, cat);
        });
        ui.separator();
        if !self.network_notice.is_empty() {
            ui.horizontal(|ui| {
                ui.label(&self.network_notice);
                if ui.button(cat.tr("Clear")).clicked() {
                    self.network_notice.clear();
                }
            });
        }
        let mut transferring = false;
        if let LanTransport::Native(session) = &self.link.transport
            && let Some((sent, total, canceled)) = session.progress()
        {
            transferring = true;
            ui.horizontal(|ui| {
                let text = if sent < total {
                    format!("Uploading {sent} / {total} bytes")
                } else if self.uploading_only.is_some() {
                    "Finishing upload…".into()
                } else {
                    "Waiting for printer confirmation…".into()
                };
                ui.add(ProgressBar::new(sent as f32 / total.max(1) as f32).desired_width(360.).text(text));
                if ui.add_enabled(!canceled && sent < total, Button::new(cat.tr("Cancel"))).clicked() {
                    session.cancel();
                }
            });
        }
        if !self.live {
            if self.connection.is_empty() {
                ui.label(cat.tr(if self.disconnected { "Printer offline" } else { "Connecting…" }));
            } else {
                ui.label(&self.connection);
            }
            self.mapping = None;
            return Ok(());
        }
        self.errors.observe(s);
        if self.controls.page == controls::Page::Firmware {
            let command = self.dialogs.firmware(ui, cat, s, &self.link.printer.dev_id);
            if let Some(c) = command.or_else(|| (!page_was_firmware).then_some(Command::GetVersion)) {
                self.send(c)?;
            }
            return Ok(());
        }
        if self.controls.page == controls::Page::Media {
            let idle = !self.submitted
                && controls::can_send(s)
                && matches!(s.print_state.as_str(), "IDLE" | "FINISH" | "FAILED");
            if let Some(agent) = self.link.agent.as_mut() {
                self.submitted |= self.media.show(ui, cat, agent.as_mut(), &self.link.printer, idle)?;
            }
            return Ok(());
        }
        if !matches!(self.controls.page, controls::Page::Status | controls::Page::Assistant) {
            if let Some(c) = self.controls.details(ui, cat, s)? {
                self.send(c)?;
            }
            return Ok(());
        }
        if self.controls.page == controls::Page::Assistant {
            if s.print_error > 0 {
                ui.strong(s.print_error_code());
                if let Some(text) = self.errors.catalog.print_error(&self.errors.locale, s.print_error) {
                    ui.label(text);
                }
            }
            if s.hms.is_empty() && s.print_error <= 0 {
                ui.label(cat.tr("No errors"));
            }
            for item in &s.hms {
                ui.group(|ui| {
                    ui.strong(format!("HMS {} · {}", item.long_code, item.level));
                    if let Some(text) = self.errors.catalog.hms(&self.errors.locale, &item.long_code) {
                        ui.label(text);
                    }
                });
            }
            return Ok(());
        }
        let mut cmd = None;
        let mut request = false;
        let mut bed = None;
        let mut motion = None;
        let core_xy = self.model.as_ref().is_none_or(|model| model.base()["printer_arch"] != "i3");
        let paused = s.print_state == "PAUSE";
        let running = matches!(s.print_state.as_str(), "RUNNING" | "PREPARE" | "PAUSE");
        let idle = matches!(s.print_state.as_str(), "IDLE" | "FINISH" | "FAILED");
        ui.columns(2, |cols| {
            cols[0].group(|ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.heading(cat.tr("Camera"));
                    self.camera.menu(ui, cat, s, self.controls.capabilities(), &mut settings[CAMERA], &mut cmd);
                });
                match self.camera.frame(&settings[CAMERA]) {
                    None => self.media.printer(ui, cat),
                    Some(frame) => self.media.custom(ui, cat, frame),
                }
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
                if !self.errors.task.is_empty() {
                    let text = RichText::new(&self.errors.task).color(Color32::from_rgb(214, 58, 54));
                    ui.add(Label::new(text).wrap());
                    if ui.button(cat.tr("Clear")).clicked() {
                        self.errors.task.clear();
                    }
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.submitted && !transferring && job.is_some(), Button::new(cat.tr("Print")))
                        .clicked()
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
                    if self.submitted && !transferring {
                        ui.label(cat.tr("Sent"));
                    }
                    if ui.add_enabled(running, Button::new(cat.tr("Stop"))).clicked() {
                        self.stop = true;
                    }
                });
            });
            bed = self.controls.show(&mut cols[0], cat, s, &mut cmd, native || self.link.agent.is_some());
            let ready = !self.submitted && !matches!(s.print_state.as_str(), "RUNNING" | "PREPARE" | "SLICING");
            motion = self.motion.show(&mut cols[0], cat, s, core_xy, ready);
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
                self.ams.show(ui, cat, s, bundle, idle && !self.submitted, &mut cmd);
            });
        });
        let model = self.dialogs.settings(s);
        ui.horizontal(|ui| {
            if s.print_options.has_dialog(&model) && ui.button(cat.tr("Print Options")).clicked() {
                self.dialogs.options.print = true;
            }
            if s.print_options.safety(&model).is_some() && ui.button(cat.tr("Safety Options")).clicked() {
                self.dialogs.options.safety = true;
            }
            if s.print_options.supports_skip
                && ui
                    .add_enabled(
                        s.print_options.supports_task_media && matches!(s.print_state.as_str(), "RUNNING" | "PAUSE"),
                        Button::new(cat.tr("Skip Objects")),
                    )
                    .clicked()
            {
                self.dialogs.skip = true;
            }
            for (id, ams) in
                s.ams_inventory.stations.iter().filter(|(_, ams)| ams.supports_drying(s.supports_remote_dry))
            {
                let name = if ams.name.is_empty() { id } else { &ams.name };
                if ui.button(format!("{} · {name}", cat.tr("AMS Drying"))).clicked() {
                    self.dialogs.dry = Some(dialogs::Drying::new(id, s, bundle, &self.dialogs.filament_ids));
                }
            }
        });
        self.preferences.show(ui, cat, s, &mut cmd);
        self.extrusion.show(ui, cat, s, bundle, idle && !self.submitted, &mut cmd);
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            self.dialogs.options.close();
            self.dialogs.skip = false;
            self.dialogs.dry = None;
        }
        if let Some(c) = self.dialogs.options.show(ui.ctx(), cat, s, &model) {
            cmd = Some(c);
        }
        if let Some(c) = self.dialogs.part_skip(ui.ctx(), cat, s) {
            cmd = Some(c);
        }
        if let Some(dry) = self.dialogs.dry.as_mut() {
            let (open, command) = dry.show(ui.ctx(), cat, s, bundle, &self.dialogs.filament_ids);
            if !open {
                self.dialogs.dry = None;
            }
            if command.is_some() {
                cmd = command;
            }
        }
        if self.stop {
            self.stop = release_dialogs::cancel_print(ui.ctx(), cat, running, &mut cmd);
        }
        if let Some(target) = bed {
            let sequence = self.sequence;
            self.sequence = sequence.wrapping_add(1);
            if let Some(agent) = &mut self.link.agent {
                agent.set_bed(target, sequence)?;
            } else if native {
                let message = json!({"print":{"command":"gcode_line","param":format!("M140 S{target} \n"),
                    "sequence_id":sequence.to_string()}});
                self.link.publish(ConnectionMode::Lan, &self.device.id, &message.to_string(), 0, 0)?;
            }
        }
        if let Some(c) = cmd {
            self.send(c)?;
        }
        if let Some(motion) = motion {
            self.run_motion(motion, core_xy)?;
        }
        if job.is_none() && self.mapping.take().is_some() {
            self.device.status.rack_mapping.clear();
        }
        let mut action = None;
        if let Some((out, e)) = job {
            let s = &self.device.status;
            if request {
                let mut dialog = mapping::Dialog::new(e, bundle, s, out, &self.root, &self.link.printer.dev_type);
                dialog.load(s, settings);
                self.device.status.rack_mapping.clear();
                self.mapping = Some(dialog);
            }
            if let Some(mut dialog) = self.mapping.take() {
                let s = &self.device.status;
                if !dialog.current(e, s) {
                    return Err("Plate or AMS changed. Review the mapping again.".into());
                }
                dialog.sync_rack(ui.ctx(), &mut self.device, &mut self.link, &mut self.sequence)?;
                let s = &self.device.status;
                let open;
                (open, action) = dialog.show(ui.ctx(), cat, s, &self.blacklist, settings, native);
                if let Some(mapping::Action::RackPosition(filament, position)) = action {
                    dialog.set_rack_position(&mut self.device.status, filament, position);
                }
                if matches!(action, Some(mapping::Action::Print | mapping::Action::Upload)) {
                    let upload = matches!(action, Some(mapping::Action::Upload));
                    let mut params = if upload {
                        dialog.archive_params(out, e)?
                    } else {
                        dialog.params(&self.link.printer, out, e, &self.device.status)?
                    };
                    let archive = dialog.all_plates().then(|| out.all_printer_archive(e.scene.current)).transpose()?;
                    if let Some(archive) = &archive {
                        params.filename = archive.path().to_str().ok_or("Invalid filename")?.to_owned();
                    }
                    self.network_notice.clear();
                    if upload {
                        if let LanTransport::Native(session) = &mut self.link.transport {
                            self.uploading_only = Some(session.upload(&params, false)?);
                        }
                    } else {
                        self.start(params)?;
                    }
                } else if open {
                    self.mapping = Some(dialog);
                } else {
                    self.device.status.rack_mapping.clear();
                }
            }
        }
        match action {
            Some(mapping::Action::Command(command)) => self.send(command)?,
            Some(mapping::Action::Files) => self.controls.page = controls::Page::Media,
            Some(mapping::Action::Print | mapping::Action::Upload | mapping::Action::RackPosition(..)) | None => {}
        }
        Ok(())
    }
}
/// The sliced file, if the checks let the current plate be printed.
pub(super) fn printable<'a>(
    output: &'a Option<((u64, usize), job::Output)>,
    editor: &Editor,
) -> Option<&'a job::Output> {
    let ((revision, _), out) = output.as_ref()?;
    let scene = &editor.scene;
    (*revision == editor.revision && scene.calibration.is_none() && out.ready(scene.current)).then_some(out)
}

impl App {
    fn compatible_monitor(&self) -> Option<&Monitor> {
        self.monitor.as_ref().filter(|monitor| {
            self.settings.bundle.as_ref().is_some_and(|b| {
                b.vendors.values().flat_map(|v| v.models.values()).any(|model| {
                    Some(model.name.as_str()) == self.editor.scene.config.string("printer_model")
                        && model.model_id == monitor.link.printer.dev_type
                })
            })
        })
    }

    pub(super) fn grouping_printer(&self) -> (bool, bool) {
        let Some(monitor) = self.compatible_monitor() else { return (false, false) };
        let status = &monitor.device.status;
        let stations = &status.ams_inventory.stations;
        (
            true,
            status.has_filament_track_switch
                && !stations.is_empty()
                && stations.values().all(|unit| unit.switch_input.is_some()),
        )
    }

    pub(super) fn grouping_inventory(&self) -> Option<orca_slicer::print::grouping::AmsSlots> {
        let trays = self.compatible_monitor()?.sync_trays();
        Some(std::array::from_fn(|head| {
            trays
                .iter()
                .filter(|tray| tray.ready && tray.extruders[head])
                .map(|tray| {
                    let material = &tray.filament.material;
                    orca_slicer::print::grouping::AmsSlot {
                        color: format!("#{:08x}", u32::from_be_bytes(tray.filament.rgba)),
                        material: material.clone(),
                        tray: mapping::slot_name(tray.ams, tray.slot),
                        id: tray.filament.filament_id.clone(),
                        support: material.starts_with("Sup.") || material.ends_with("-S"),
                    }
                })
                .collect()
        }))
    }

    pub(super) fn can_print_all(&self) -> bool {
        !self.preview.external()
            && self.editor.scene.calibration.is_none()
            && self.compatible_monitor().is_some_and(|m| m.live && !m.submitted)
            && self.output.as_ref().is_some_and(|((revision, _), out)| {
                *revision == self.editor.revision && out.all_ready() && out.ready(self.editor.scene.current)
            })
    }

    pub(super) fn print_all(&mut self, ctx: &Context) {
        if !self.can_print_all() {
            return;
        }
        let Some((_, out)) = &self.output else { return };
        let Some(monitor) = &mut self.monitor else { return };
        let status = &monitor.device.status;
        let mut dialog = mapping::Dialog::new(
            &self.editor,
            self.settings.bundle.as_ref(),
            status,
            out,
            &monitor.root,
            &monitor.link.printer.dev_type,
        );
        let project = self
            .files
            .project
            .as_deref()
            .and_then(Path::file_stem)
            .map(|name| name.to_string_lossy().into_owned())
            .or_else(|| self.editor.scene.model.objects.first().map(|o| o.name.clone()))
            .unwrap_or_else(|| self.cat.tr("Untitled").to_owned());
        dialog.select_all(project);
        dialog.load(status, &self.desktop.config.settings);
        monitor.controls.page = controls::Page::Status;
        monitor.device.status.rack_mapping.clear();
        monitor.mapping = Some(dialog);
        self.device(ctx);
    }

    pub(super) fn device_page(&mut self, ui: &mut Ui) {
        self.lan_picker(ui);
        if self.monitor.is_none() {
            picker::button(ui, &self.cat);
            if self.show_moonraker(ui) {
                return;
            }
        }
        let compatible = self.compatible_monitor().is_some();
        let Some(monitor) = &mut self.monitor else {
            ui.heading(self.tr("Device"));
            self.printer_buttons(ui);
            return;
        };
        let job = printable(&self.output, &self.editor).filter(|_| compatible).map(|out| (out, &self.editor));
        let settings = &mut self.desktop.config.settings;
        ScrollArea::vertical().show(ui, |ui| {
            if let Err(e) = monitor.show(ui, &self.cat, job, self.settings.bundle.as_ref(), settings) {
                self.message = e;
            }
        });
    }
    pub(super) fn poll_device(&mut self, ctx: &Context) {
        if let Some(monitor) = &mut self.monitor
            && !monitor.disconnected
        {
            monitor.camera.rest();
            if let Err(e) = monitor.poll() {
                self.message = e;
            }
            let data = self.desktop.path.as_deref().and_then(Path::parent);
            let folders = data.into_iter().chain([self.root.as_path()]).map(|p| p.join("hms")).collect();
            let model = monitor.link.printer.dev_id.get(..3).unwrap_or_default();
            monitor.errors.load(self.desktop.text("language"), folders, model);
            let replies = std::mem::take(&mut monitor.device.status.replies);
            monitor.errors.receive(replies, &self.cat);
            if let Some(outcome) = monitor.errors.show(ctx, &self.cat, &monitor.device.status) {
                if let Some(page) = outcome.page {
                    monitor.controls.page = page;
                    (self.home, self.preview.active, self.pages.selected) = (true, false, Some("Device"));
                }
                if let Some(Err(e)) = outcome.command.map(|c| monitor.send(c)) {
                    self.message = e;
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}

#[cfg(test)]
mod tests;

/// Binary channel supplied by the LAN backend. No proprietary DLL is loaded.
pub enum MediaPacket {
    Frame(Vec<u8>),
    Reply { header: serde_json::Value, body: Vec<u8> },
}

impl App {
    /// Sidebar::sync_ams_list checks the last printer report before opening the slot picker.
    pub(super) fn sync_ams_from_dial(&mut self) {
        let Some(monitor) = &self.monitor else {
            self.notices.regular(self.tr("Connect a printer to synchronize the AMS filament list."));
            return;
        };
        let trays = monitor.sync_trays();
        let name = self.editor.scene.config.string("printer_model").unwrap_or_default();
        let not_connected = || {
            self.tr("Printer not connected. Please go to the device page to connect %s before syncing.")
                .replace("%s", &name.replacen("Bambu Lab", "", 1))
        };
        let mut title = "Sync printer information";
        let warning = if trays.is_empty() {
            if monitor.device.status.received_status && !monitor.disconnected {
                self.tr("%s is connected, but no filament system (AMS, CFS or other multi-material unit) was found on it, so there are no filaments to synchronize.").replace("%s",&monitor.link.printer.dev_name.replacen("Bambu Lab","",1))
            } else {
                not_connected()
            }
        } else if !trays.iter().any(|t| t.loaded || !t.filament.material.is_empty()) {
            self.tr(if monitor.device.status.readiness.extruders.iter().any(|e|e.has_filament) {
                "The filaments on the printer are all unknown types. Please go to the printer screen or software device page to set the filament type."
            } else {
                "There are no filaments on the printer. Please load the filaments on the printer first."
            })
        } else if monitor.missing_nozzle_flow() {
            not_connected()
        } else if let Some(source) = self.settings.bundle.as_ref().and_then(|b| {
            b.vendors.values().flat_map(|v| v.models.values()).find(|m| m.name == name).map(|m| m.model_id.as_str())
        }) && !monitor.accepts_model(source)
        {
            title = "Synchronize AMS Filament Information";
            self.tr("The currently connected printer on the device page is not %s. Please switch to %s before syncing.")
                .replace("%s", &name.replacen("Bambu Lab", "", 1))
        } else {
            self.open_ams_sync(trays);
            return;
        };
        self.settings.profiles.tools.sync_warning = Some((title, warning));
    }
}
