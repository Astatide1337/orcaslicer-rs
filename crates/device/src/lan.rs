//! Native Bambu LAN transport. Network operations run on worker threads.
mod discovery;
mod ftps;
mod mqtt;
mod tls;

use crate::{Command, ConnectionMode, Discovery, PrintParams, Transport};
pub use discovery::{DiscoveryListener, PORTS as DISCOVERY_PORTS, announcement, discover};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Write},
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy)]
pub struct Ports {
    pub mqtt: u16,
    pub ftps: u16,
}

impl Default for Ports {
    fn default() -> Self {
        Self { mqtt: 8883, ftps: 990 }
    }
}

// Deliberately has no Debug representation.
#[derive(Clone, Serialize, Deserialize)]
pub struct Printer {
    pub name: String,
    pub model: String,
    pub serial: String,
    pub ip: IpAddr,
    pub code: String,
}

impl Printer {
    pub fn identity(&self) -> Discovery {
        Discovery {
            dev_name: self.name.clone(),
            dev_id: self.serial.clone(),
            dev_ip: self.ip.to_string(),
            dev_type: self.model.clone(),
            dev_signal: String::new(),
            connect_type: "lan".into(),
            bind_state: String::new(),
            sec_link: "secure".into(),
            ssdp_version: String::new(),
            connection_name: String::new(),
        }
    }

    pub fn saved(dir: &Path) -> Vec<Self> {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension().is_none_or(|ext| ext != "json") {
                    return None;
                }
                let file = File::open(&path).ok()?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if file.metadata().ok()?.permissions().mode() & 0o077 != 0 {
                        return None;
                    }
                }
                let printer: Self = serde_json::from_reader(file).ok()?;
                (Some(printer.serial.as_str()) == path.file_stem()?.to_str() && printer.validate().is_ok())
                    .then_some(printer)
            })
            .collect()
    }

    fn validate(&self) -> Result<(), String> {
        if !valid_serial(&self.serial) {
            return Err("Enter a printer serial number using letters and numbers.".into());
        }
        if self.code.is_empty() || self.code.len() > 64 || !self.code.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("Enter the LAN access code shown on the printer.".into());
        }
        Ok(())
    }
}

struct Config {
    printer: Printer,
    ports: Ports,
    dir: PathBuf,
}

impl std::ops::Deref for Config {
    type Target = Printer;
    fn deref(&self) -> &Printer {
        &self.printer
    }
}

impl Config {
    fn pin(&self) -> PathBuf {
        self.dir.join(format!("{}.der", self.serial))
    }
    fn persist(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec(&self.printer).map_err(|_| "Could not encode the LAN printer settings.")?;
        let path = self.dir.join(format!("{}.json", self.serial));
        save(&path, &bytes, true).map_err(|_| "Could not save the LAN printer settings.".into())
    }
}

pub enum Event {
    Online,
    Offline(String),
    Notice(String),
    TransferFinished(Result<(), String>),
}

enum Request {
    Publish(String, bool),
    Print(Value, Arc<AtomicBool>),
}

struct Transfer {
    cancel: Arc<AtomicBool>,
    sent: Arc<AtomicU64>,
    total: u64,
}

pub struct Session {
    config: Arc<Config>,
    tx: SyncSender<Request>,
    events: Receiver<Event>,
    event_tx: mpsc::Sender<Event>,
    online: Arc<AtomicBool>,
    transfer: Option<Transfer>,
}

impl Session {
    pub fn connect(printer: Printer, dir: PathBuf, ports: Ports) -> Result<(Self, Receiver<String>), String> {
        printer.validate()?;
        let config = Arc::new(Config { printer, ports, dir });
        let online = Arc::new(AtomicBool::new(false));
        let (tx, requests) = mpsc::sync_channel(32);
        let (event_tx, events) = mpsc::channel();
        let (report_tx, reports) = mpsc::sync_channel(128);
        let worker = (config.clone(), online.clone(), event_tx.clone());
        std::thread::spawn(move || monitor(&worker.0, &worker.1, &worker.2, &requests, &report_tx));
        Ok((Self { config, tx, events, event_tx, online, transfer: None }, reports))
    }

    pub fn event(&mut self) -> Option<Event> {
        let event = self.events.try_recv().ok()?;
        if matches!(event, Event::TransferFinished(_)) {
            self.transfer = None;
        }
        Some(event)
    }

    pub fn progress(&self) -> Option<(u64, u64, bool)> {
        self.transfer
            .as_ref()
            .map(|task| (task.sent.load(Ordering::Relaxed), task.total, task.cancel.load(Ordering::Relaxed)))
    }

    pub fn cancel(&self) {
        if let Some(task) = &self.transfer {
            task.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn upload(&mut self, params: &PrintParams, print: bool) -> Result<String, String> {
        if !self.online.load(Ordering::Acquire) {
            return Err("Printer offline.".into());
        }
        if self.transfer.is_some() {
            return Err("Wait for the current transfer to finish.".into());
        }
        // Keep an open file so temporary archives survive the caller dropping their path.
        let file = File::open(&params.filename).map_err(|_| "Could not open the sliced project.")?;
        let total = file.metadata().map_err(|_| "Could not read the sliced project size.")?.len();
        let task = Transfer { cancel: Arc::new(AtomicBool::new(false)), sent: Arc::new(AtomicU64::new(0)), total };
        let (cancel, sent) = (task.cancel.clone(), task.sent.clone());
        let (config, tx, events) = (self.config.clone(), self.tx.clone(), self.event_tx.clone());
        static UPLOAD_ID: AtomicU64 = AtomicU64::new(0);
        let id = UPLOAD_ID.fetch_add(1, Ordering::Relaxed);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let name: String = params
            .task_name
            .chars()
            .take(64)
            .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' })
            .collect();
        let remote =
            format!("/{}-{now}-{}-{id}.3mf", if name.is_empty() { "plate" } else { &name }, std::process::id());
        let command = print.then(|| project_file(params, &remote));
        let destination = remote.trim_start_matches('/').to_owned();
        std::thread::spawn(move || {
            let result = ftps::upload(&config, &remote, file, &cancel, |bytes| sent.store(bytes, Ordering::Relaxed));
            if let Some(command) = command.filter(|_| result.is_ok()) {
                if cancel.load(Ordering::Relaxed) {
                    let _ = events.send(Event::TransferFinished(Err("Upload canceled.".into())));
                    return;
                }
                if tx.try_send(Request::Print(command, cancel)).is_err() {
                    let _ = events.send(Event::TransferFinished(Err(
                        "Uploaded, but the print request could not be queued.".into(),
                    )));
                }
            } else {
                let _ = events.send(Event::TransferFinished(result));
            }
        });
        self.transfer = Some(task);
        Ok(destination)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Transport for Session {
    type Error = String;

    fn publish(&mut self, mode: ConnectionMode, serial: &str, json: &str, qos: i32, _: i32) -> Result<(), String> {
        if mode != ConnectionMode::Lan || serial != self.config.serial || !self.online.load(Ordering::Acquire) {
            return Err("Printer offline.".into());
        }
        self.tx.try_send(Request::Publish(json.into(), qos > 0)).map_err(|error| match error {
            TrySendError::Full(_) => "Printer command queue is full.".into(),
            TrySendError::Disconnected(_) => "Printer offline.".into(),
        })
    }

    fn start_print(&mut self, _: ConnectionMode, params: &PrintParams) -> Result<(), String> {
        self.upload(params, true).map(drop)
    }
}

fn project_file(params: &PrintParams, remote: &str) -> Value {
    let mapping = |raw: &str| serde_json::from_str::<Value>(raw).unwrap_or(Value::Null);
    let mut command = json!({
        "command": "project_file", "param": format!("Metadata/plate_{}.gcode", params.plate_index.max(1)),
        "url": format!("file:///sdcard{remote}"), "subtask_name": params.task_name,
        "project_id": "0", "profile_id": "0", "task_id": "0", "subtask_id": "0",
        "bed_type": params.task_bed_type, "bed_leveling": params.task_bed_leveling,
        "flow_cali": params.task_flow_cali, "vibration_cali": params.task_vibration_cali,
        "layer_inspect": params.task_layer_inspect, "timelapse": params.task_record_timelapse,
        "use_ams": params.task_use_ams, "ams_mapping": mapping(&params.ams_mapping),
        "ams_mapping2": mapping(&params.ams_mapping2), "auto_bed_leveling": params.auto_bed_leveling,
        "auto_flow_cali": params.auto_flow_cali, "auto_offset_cali": params.auto_offset_cali,
        "extruder_cali_manual_mode": params.extruder_cali_manual_mode,
        "timelapse_use_internal": params.task_timelapse_use_internal,
        "ext_change_assist": params.task_ext_change_assist,
    });
    if !params.nozzle_mapping.is_empty() {
        command["nozzle_mapping"] = mapping(&params.nozzle_mapping);
    }
    json!({"print": command})
}

fn monitor(
    config: &Config,
    online: &AtomicBool,
    events: &mpsc::Sender<Event>,
    requests: &Receiver<Request>,
    reports: &SyncSender<String>,
) {
    let mut backoff = Duration::from_secs(1);
    let mut sequence = 1;
    loop {
        let result = mqtt::Broker::connect(config).and_then(|mut broker| {
            let (push, _) = Command::RequestSnapshot.message(sequence);
            sequence = next_sequence(sequence);
            broker.publish(&push.to_string(), false).map_err(|_| "Printer disconnected while requesting status.")?;
            if let Err(error) = config.persist() {
                let _ = events.send(Event::Notice(error));
            }
            // Asked for while the window showed the printer offline.
            for request in requests.try_iter() {
                refuse(request, events);
            }
            online.store(true, Ordering::Release);
            backoff = Duration::from_secs(1);
            let _ = events.send(Event::Online);
            run(&mut broker, requests, reports, events, &mut sequence)
        });
        online.store(false, Ordering::Release);
        let Err(reason) = result else { break };
        let blocked = matches!(reason.as_str(), mqtt::BAD_CODE | tls::CHANGED);
        if events.send(Event::Offline(reason)).is_err() {
            break;
        }
        // Wait for the user to correct the access code or deliberately re-pair.
        let delay = if blocked { Duration::from_secs(3600) } else { backoff };
        let until = Instant::now() + delay;
        loop {
            match requests.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(request) => refuse(request, events),
                Err(mpsc::RecvTimeoutError::Timeout) if !blocked => break,
                Err(mpsc::RecvTimeoutError::Timeout) => return,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        backoff = (backoff * 2).min(Duration::from_secs(30));
    }
}

fn refuse(request: Request, events: &mpsc::Sender<Event>) {
    if let Request::Print(..) = request {
        let error = "Uploaded, but the printer went offline before printing.";
        let _ = events.send(Event::TransferFinished(Err(error.into())));
    }
}

fn next_sequence(sequence: i32) -> i32 {
    sequence % 19_999 + 1
}

fn run(
    broker: &mut mqtt::Broker,
    requests: &Receiver<Request>,
    reports: &SyncSender<String>,
    events: &mpsc::Sender<Event>,
    sequence: &mut i32,
) -> Result<(), String> {
    let mut ping = None;
    let mut printing = None;
    let disconnected = "Printer offline. Reconnecting…";
    let result = (|| {
        loop {
            if ping.is_some_and(|sent: Instant| sent.elapsed() >= Duration::from_secs(10)) {
                return Err(disconnected.into());
            }
            if ping.is_none() && broker.last_write.elapsed() >= Duration::from_secs(10) {
                broker.ping().map_err(|_| disconnected)?;
                ping = Some(Instant::now());
            }
            if printing.is_some_and(|(_, sent): (i32, Instant)| sent.elapsed() >= Duration::from_secs(20)) {
                printing = None;
                let _ = events.send(Event::TransferFinished(Err(
                    "Printer did not confirm the print request. Check its screen before retrying.".into(),
                )));
            }
            for _ in 0..16 {
                match requests.try_recv() {
                    Ok(Request::Publish(json, qos)) => broker.publish(&json, qos).map_err(|_| disconnected)?,
                    Ok(Request::Print(mut command, cancel)) => {
                        if cancel.load(Ordering::Relaxed) {
                            let _ = events.send(Event::TransferFinished(Err("Upload canceled.".into())));
                            continue;
                        }
                        command["print"]["sequence_id"] = json!(sequence.to_string());
                        printing = Some((*sequence, Instant::now()));
                        *sequence = next_sequence(*sequence);
                        broker.publish(&command.to_string(), true).map_err(|_| disconnected)?;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                }
            }
            match broker.read().map_err(|_| disconnected)? {
                Some((0xd0, _)) => ping = None,
                Some((header, body)) if header >> 4 == 3 => {
                    if let Some(report) = broker.report(header, &body).map_err(|_| disconnected)? {
                        if let Ok(entries) = serde_json::from_str::<Value>(&report) {
                            if let Some(message) = developer_mode(&entries) {
                                let _ = events.send(Event::Notice(message.into()));
                            }
                            if let Some((id, _)) = printing
                                && let Some(result) = print_reply(&entries, id)
                            {
                                printing = None;
                                let _ = events.send(Event::TransferFinished(result));
                            }
                        }
                        match reports.try_send(report) {
                            Ok(()) => {}
                            Err(TrySendError::Disconnected(_)) => return Ok(()),
                            Err(TrySendError::Full(_)) => {
                                return Err("Printer status queue filled. Reconnecting for a fresh snapshot…".into());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    })();
    if printing.is_some() {
        let _ = events.send(Event::TransferFinished(Err(
            "Printer disconnected before confirming the print request. Check its screen before retrying.".into(),
        )));
    }
    result
}

fn print_reply(value: &Value, id: i32) -> Option<Result<(), String>> {
    let print = &value["print"];
    let sequence = &print["sequence_id"];
    if print["command"] != "project_file"
        || sequence.as_i64().or_else(|| sequence.as_str()?.parse().ok()) != Some(i64::from(id))
    {
        return None;
    }
    if let Some(message) = developer_mode(value) {
        return Some(Err(message.into()));
    }
    Some(match print["result"].as_str() {
        Some(result) if result.eq_ignore_ascii_case("success") => Ok(()),
        Some(_) => Err("Printer rejected the print request. Check the printer screen for details.".into()),
        None => return None,
    })
}

fn developer_mode(value: &Value) -> Option<&'static str> {
    let fields = value.as_object()?.values().filter_map(Value::as_object);
    for field in fields {
        for key in ["reason", "result", "message", "error", "error_message"] {
            if let Some(text) = field.get(key).and_then(Value::as_str) {
                let text = text.to_ascii_lowercase().replace('_', " ");
                if text.contains("developer mode")
                    || text.contains("signat")
                    || text.contains("unsigned")
                    // "mqtt message verify failed", as users of current firmware report it
                    || text.contains("verify failed")
                    || text.contains("verification failed")
                    || text.contains("authorization")
                    || text.contains("not authorized")
                {
                    return Some(
                        "Printer rejected the command. Enable Developer Mode on the printer to allow LAN commands.",
                    );
                }
            }
        }
    }
    None
}

fn valid_serial(text: &str) -> bool {
    !text.is_empty() && text.len() <= 63 && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn timed_out(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

fn save(path: &Path, bytes: &[u8], replace: bool) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    if replace {
        file.persist(path)?;
    } else if let Err(error) = file.persist_noclobber(path)
        && error.error.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(error.error);
    }
    Ok(())
}
