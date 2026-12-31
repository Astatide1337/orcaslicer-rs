//! Native Device page for a printer with Moonraker.
use super::*;
use orca_device::MachineStatus;
use orca_hosts::{Connection, MoonrakerAgent, MoonrakerEvent, MoonrakerJob, MoonrakerStream};
use serde_json::Value;
use std::{collections::BTreeMap, sync::mpsc};

pub(crate) struct Moonraker {
    agent: MoonrakerAgent,
    stream: Option<MoonrakerStream>,
    snapmaker: bool,
    status: MachineStatus,
    name: String,
    offline: bool,
    filament: Option<Value>,
    sync: Option<Receiver<Option<Value>>>,
    action: Option<Receiver<Result<(), String>>>,
    submitted: bool,
    stop: bool,
    error: String,
}

impl Moonraker {
    fn new(connection: Connection, snapmaker: bool) -> Self {
        let agent = MoonrakerAgent(connection);
        Self {
            stream: Some(agent.connect()),
            snapmaker,
            agent,
            status: Default::default(),
            name: String::new(),
            offline: false,
            filament: None,
            sync: None,
            action: None,
            submitted: false,
            stop: false,
            error: String::new(),
        }
    }

    fn sync(&mut self, presets: Filaments) {
        let (tx, rx) = mpsc::channel();
        self.sync = Some(rx);
        let agent = self.agent.clone();
        let snapmaker = self.snapmaker;
        std::thread::spawn(move || {
            let ams = if snapmaker {
                agent.snapmaker_filament(|vendor, material, color| presets.closest(vendor, material, color))
            } else {
                Some(agent.filament(|material| presets.for_type(material)))
            };
            let _ = tx.send(ams);
        });
    }

    fn work(&mut self, f: impl FnOnce(MoonrakerAgent) -> Result<(), orca_hosts::HostError> + Send + 'static) {
        self.error.clear();
        let agent = self.agent.clone();
        let (tx, rx) = mpsc::channel();
        self.action = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(f(agent).map_err(|e| e.to_string()));
        });
    }

    fn read(&mut self, ids: &dyn Fn() -> Filaments) {
        if let Some(sync) = &self.sync {
            match sync.try_recv() {
                Ok(Some(ams)) => {
                    self.filament = Some(ams.clone());
                    self.apply(serde_json::json!({"print": {"command": "push_status", "msg": 1, "ams": ams}}));
                    self.sync = None;
                }
                Ok(None) | Err(TryRecvError::Disconnected) => self.sync = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(result) = self.action.as_ref().and_then(|r| r.try_recv().ok()) {
            if let Err(err) = result {
                self.error = err;
                self.submitted = false;
            }
            self.action = None;
        }
        for _ in 0..64 {
            let Some(stream) = &self.stream else { break };
            match stream.events.try_recv() {
                Ok(MoonrakerEvent::Connected { name, .. }) => {
                    self.name = name;
                    self.sync(ids());
                }
                Ok(MoonrakerEvent::Status(mut report)) => {
                    self.offline = false;
                    if let Some(ams) = &self.filament {
                        report["print"]["ams"] = ams.clone();
                    }
                    self.apply(report);
                    if print_active(&self.status.print_state) {
                        self.submitted = false;
                    }
                }
                Ok(MoonrakerEvent::Disconnected) | Err(TryRecvError::Disconnected) => {
                    self.offline = true;
                    self.status = MachineStatus::default();
                    self.submitted = false;
                    self.stop = false;
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
    }

    fn apply(&mut self, report: Value) {
        if let Err(err) = self.status.apply(&report.to_string()) {
            self.error = err.to_string();
        }
    }
}

fn print_active(state: &str) -> bool {
    matches!(state, "RUNNING" | "PAUSE")
}

#[derive(Default)]
struct Filaments {
    ids: BTreeMap<String, String>,
    brand: Vec<(String, String, [u8; 3], String)>,
}

impl Filaments {
    fn load(bundle: Option<&orca_presets::PresetBundle>, match_color: bool) -> Self {
        let mut result = Self::default();
        let Some(bundle) = bundle else { return result };
        for preset in bundle.filaments.ordered().filter(|p| !p.filament_id.is_empty()) {
            let system = preset.vendor.is_some();
            if system && preset.name.starts_with("Generic ") && preset.name.ends_with(" @System") {
                result.ids.insert(preset.name.clone(), preset.filament_id.clone());
            }
            if !(system || preset.inherits().is_empty())
                || !bundle.printers.edited.as_ref().is_some_and(|machine| preset.compatible_with(machine))
            {
                continue;
            }
            let field = |name| preset.config.strings(name).and_then(|values| values.first()).map_or("", String::as_str);
            let kind = field("filament_type");
            if system {
                result.ids.entry(kind.into()).or_insert_with(|| preset.filament_id.clone());
            }
            if match_color {
                result.brand.push((
                    field("filament_vendor").into(),
                    kind.into(),
                    rgb(field("default_filament_colour")),
                    preset.filament_id.clone(),
                ));
            }
        }
        result
    }

    fn for_type(&self, material: &str) -> String {
        self.ids
            .get(material)
            .or_else(|| generic_family(material).and_then(|family| self.ids.get(&format!("Generic {family} @System"))))
            .cloned()
            .unwrap_or_default()
    }

    fn closest(&self, vendor: &str, material: &str, color: &str) -> String {
        let target = rgb(color.get(..6).unwrap_or_default());
        self.brand
            .iter()
            .filter(|(brand, kind, _, _)| brand == vendor && kind == material)
            .min_by_key(|(_, _, color, _)| {
                color.iter().zip(target).map(|(a, b)| (i32::from(*a) - i32::from(b)).pow(2)).sum::<i32>()
            })
            .map_or_else(|| self.for_type(material), |(_, _, _, id)| id.clone())
    }
}

fn rgb(color: &str) -> [u8; 3] {
    let [_, r, g, b] = u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or_default().to_be_bytes();
    [r, g, b]
}

fn generic_family(material: &str) -> Option<String> {
    let normalized = material.trim().to_ascii_uppercase();
    let family = match normalized.as_str() {
        "PLA+" | "PLA PRO" => "PLA",
        "PLA MATTE" | "PLA-MATTE" => "PLA Matte",
        "PLA SILK" | "PLA-SILK" => "PLA Silk",
        "PLA HIGH SPEED" | "PLA-HS" | "PLA HS" => "PLA High Speed",
        "ABS+" => "ABS",
        "PETG+" | "PET" => "PETG",
        "PETG HF" | "PETG-HF" => "PETG HF",
        "NYLON" => "PA",
        "PPA" => "PPA-CF",
        "COPE" => "CoPE",
        "PLA" | "PLA-CF" | "ABS" | "ASA" | "PETG" | "PETG-CF" | "PCTG" | "PA" | "PA-CF" | "PPA-CF" | "PPA-GF"
        | "PC" | "PE" | "PE-CF" | "PP" | "PP-CF" | "PP-GF" | "PVA" | "HIPS" | "BVOH" | "TPU" | "EVA" | "PHA"
        | "SBS" => &normalized,
        _ => return None,
    };
    Some(family.into())
}

impl App {
    pub(super) fn show_moonraker(&mut self, ui: &mut Ui) -> bool {
        let name = self.job_name(self.editor.scene.current);
        let printer = self.settings.bundle.as_ref().and_then(|b| b.printers.edited.as_ref());
        let printer = printer.map(|p| p.name.clone()).unwrap_or_default();
        let Some((connection, snapmaker)) = self.printers.moonraker() else {
            self.moonraker = None;
            return false;
        };
        if self.moonraker.as_ref().is_none_or(|m| m.agent.0 != connection || m.snapmaker != snapmaker) {
            self.moonraker = Some(Moonraker::new(connection, snapmaker));
        }
        let bambu = self.printer_kind(&self.editor.scene.config).0;
        let m = self.moonraker.as_mut().unwrap();
        let ids = || Filaments::load(self.settings.bundle.as_ref(), snapmaker);
        m.read(&ids);
        let cat = &self.cat;
        ui.horizontal(|ui| {
            ui.heading(if m.name.is_empty() { &printer } else { &m.name });
            if m.stream.is_some() && ui.button(cat.tr("Disconnect")).clicked() {
                m.stream = None;
                m.status = MachineStatus::default();
                m.filament = None;
                m.sync = None;
                m.submitted = false;
                m.stop = false;
            } else if m.stream.is_none() && ui.button(cat.tr("Connect")).clicked() {
                m.offline = false;
                m.stream = Some(m.agent.connect());
            }
        });
        if !m.error.is_empty() {
            ui.colored_label(Color32::RED, &m.error);
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        let state = &m.status.print_state;
        if state.is_empty() {
            ui.label(cat.tr(if m.offline || m.stream.is_none() { "Printer offline" } else { "Connecting…" }));
            return true;
        }
        let active = print_active(state);
        let paused = state == "PAUSE";
        let plate = self.editor.scene.current;
        let job = self
            .output
            .as_ref()
            .filter(|((rev, _), out)| *rev == self.editor.revision && out.contains(plate) && !self.preview.external());
        ui.heading(state);
        if let Some(name) = m.status.job.get("subtask_name").and_then(Value::as_str) {
            ui.label(name);
        }
        ui.add(ProgressBar::new(m.status.progress as f32 / 100.).show_percentage());
        ui.label(format!("{} min", m.status.remaining_seconds / 60));
        ui.horizontal(|ui| {
            let ready = m.action.is_none();
            if ui
                .add_enabled(
                    ready && !m.submitted && !active && m.status.storage.has_sdcard && job.is_some(),
                    Button::new(cat.tr("Print")),
                )
                .clicked()
                && let Some((_, job)) = job
            {
                let config = &self.editor.scene.config;
                let accepts_3mf = config.bool("use_3mf").unwrap_or_default();
                let finisher = crate::finalize::Finisher::new(job, &self.editor.scene, bambu, cat);
                let plugins = &mut self.plugins;
                let mut process = |file: &std::path::Path| {
                    let mut run = |file: &std::path::Path, name: &str, c: &_| plugins.process(file, name, c, cat);
                    finisher.run(file, "File", &mut name.clone(), &mut run)
                };
                match job.upload(plate, accepts_3mf, if finisher.needed() { Some(&mut process) } else { None }) {
                    Ok(file) => {
                        m.submitted = true;
                        m.work(move |agent| {
                            agent.upload(
                                file,
                                MoonrakerJob {
                                    source_name: if accepts_3mf { "sliced.gcode.3mf" } else { "sliced.gcode" },
                                    project_name: &name,
                                    plate: (plate + 1) as i32,
                                    accepts_3mf,
                                    start: true,
                                },
                                &mut (),
                            )
                        });
                    }
                    Err(err) => m.error = err.to_string(),
                }
            }
            if ui
                .add_enabled(
                    ready && active,
                    Button::new(if paused { cat.tr("Resume") } else { cat.context("Verb", "Pause") }),
                )
                .clicked()
            {
                m.work(move |agent| agent.send_script(if paused { "RESUME" } else { "PAUSE" }));
            }
            if ui.add_enabled(ready && active, Button::new(cat.tr("Stop"))).clicked() {
                m.stop = true;
            }
            if m.submitted {
                ui.label(cat.tr("Sent"));
            }
        });
        if m.stop {
            let mut open = active;
            Window::new(cat.tr("Stop")).collapsible(false).open(&mut open).show(ui.ctx(), |ui| {
                ui.label(cat.tr("Are you sure you want to stop this print?"));
                ui.horizontal(|ui| {
                    if ui.button(cat.tr("Stop")).clicked() {
                        m.work(|agent| agent.send_script("CANCEL_PRINT"));
                        m.stop = false;
                    }
                    if ui.button(cat.tr("Cancel")).clicked() {
                        m.stop = false;
                    }
                });
            });
            m.stop &= open;
        }
        Grid::new("moonraker-temperatures").show(ui, |ui| {
            for (label, [current, target]) in [("Nozzle", m.status.nozzle), ("Bed", m.status.bed)] {
                ui.label(cat.tr(label));
                ui.strong(format!("{current:.1} / {target:.0} °C"));
                ui.end_row();
            }
        });
        ui.horizontal(|ui| {
            ui.heading(cat.tr("Filament"));
            if ui.add_enabled(m.sync.is_none(), Button::new(cat.tr("Synchronize"))).clicked() {
                m.sync(ids());
            }
        });
        for tray in report_trays(&m.status) {
            ui.horizontal(|ui| {
                ui.label(slot_name(tray.ams, tray.slot));
                if tray.loaded {
                    let [r, g, b, a] = tray.filament.rgba;
                    ui.colored_label(Color32::from_rgba_unmultiplied(r, g, b, a), "■");
                    ui.label(tray.filament.material);
                } else {
                    ui.weak(cat.tr("Empty"));
                }
            });
        }
        self.printer_buttons(ui);
        true
    }
}
