//! LAN status and print operations from Utils/MoonrakerPrinterAgent.cpp.
use crate::{
    Connection, HostError, Result, UploadObserver, http,
    moonraker_filament::{self, Slot},
    moonraker_status::MoonrakerStatus,
    parse_creality_cfs_response,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, Read, Seek, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tungstenite::{
    Message, WebSocket,
    client::IntoClientRequest,
    http::HeaderValue,
    protocol::{CloseFrame, frame::coding::CloseCode},
};

#[derive(Clone)]
pub struct MoonrakerAgent(pub Connection);

pub enum MoonrakerEvent {
    Connected { name: String, version: String },
    Status(Value),
    Disconnected,
}

pub struct MoonrakerStream {
    _stop: Sender<()>,
    pub events: Receiver<MoonrakerEvent>,
}

pub struct MoonrakerJob<'a> {
    pub source_name: &'a str,
    pub project_name: &'a str,
    pub plate: i32,
    pub accepts_3mf: bool,
    pub start: bool,
}

trait Socket: Read + Write {
    fn tcp(&self) -> &TcpStream;
}
impl Socket for TcpStream {
    fn tcp(&self) -> &TcpStream {
        self
    }
}
impl Socket for rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    fn tcp(&self) -> &TcpStream {
        &self.sock
    }
}
type Stream = WebSocket<Box<dyn Socket>>;

impl MoonrakerAgent {
    fn request(&self, method: &str, path: &str, timeout: u64) -> Result<ureq::Request> {
        let mut connection = self.0.clone();
        let limit = Duration::from_secs(timeout);
        connection.timeout = Some(connection.timeout.map_or(limit, |timeout| timeout.min(limit)));
        let agent = http::agent_with_connect_timeout(&connection, Duration::from_secs(5))?;
        Ok(http::request(&agent, &connection, method, path))
    }

    fn get(&self, path: &str) -> Result<String> {
        checked(http::response(self.request("GET", path, 10)?.call())?)
    }

    fn get_json(&self, path: &str) -> Result<Value> {
        serde_json::from_str(&self.get(path)?).map_err(|err| http::error(err.to_string()))
    }

    fn post(&self, path: &str, payload: Value, timeout: u64) -> Result<()> {
        checked(http::response(
            self.request("POST", path, timeout)?
                .set("Content-Type", "application/json")
                .send_string(&payload.to_string()),
        )?)?;
        Ok(())
    }

    pub fn send_script(&self, script: &str) -> Result<()> {
        self.post("printer/gcode/script", json!({"script": script}), 10)
    }

    pub fn start_file(&self, name: &str) -> Result<()> {
        self.post("printer/print/start", json!({"filename": name}), 60)
    }

    /// Uploads a local job, optionally starting it after the upload succeeds.
    pub fn upload(&self, mut file: File, job: MoonrakerJob<'_>, observer: &mut dyn UploadObserver) -> Result<()> {
        let MoonrakerJob { source_name, project_name, plate, accepts_3mf, start } = job;
        let bundle = source_name.to_ascii_lowercase().ends_with(".3mf");
        if bundle && !accepts_3mf {
            file = extract_plate(file, plate)?;
        }
        let name = upload_name(if project_name.is_empty() { source_name } else { project_name }, bundle && accepts_3mf);
        let size = file.metadata().map_err(|e| http::error(e.to_string()))?.len();
        if size > 1024 * 1024 * 1024 {
            return Err(http::error("File too large"));
        }
        checked(http::upload_part(
            self.request("POST", "server/files/upload", 300)?,
            &[("root", "gcodes"), ("print", "false")],
            http::MultipartFile { field: "file", name: &name, data: file.take(size), size, trailing: &[] },
            observer,
            None,
        )?)?;
        if start {
            if observer.progress(crate::Progress { uploaded: size, total: size }) {
                return Err(HostError::Cancelled);
            }
            self.start_file(&name)?;
        }
        Ok(())
    }

    pub fn filament(&self, id_for: impl Fn(&str) -> String) -> Value {
        moonraker_filament::ams(
            self.get_json("server/database/item?namespace=lane_data").ok().as_ref().and_then(moonraker_filament::lanes),
            || self.get_json("printer/objects/query?mmu").ok().as_ref().and_then(moonraker_filament::happy_hare),
            || {
                let slots = parse_creality_cfs_response(&self.get("printer/objects/query?box").ok()?)?;
                moonraker_filament::topology(
                    slots
                        .into_iter()
                        .map(|slot| {
                            let mut tray = Slot::default();
                            tray.index = slot.slot;
                            tray.material = slot.material;
                            tray.color = slot.color;
                            tray
                        })
                        .collect(),
                )
            },
            |_, material, _| id_for(material),
        )
    }

    pub fn snapmaker_filament(&self, id_for: impl Fn(&str, &str, &str) -> String) -> Option<Value> {
        let response = self.get_json("printer/objects/query?print_task_config&filament_detect").ok()?;
        let slots = moonraker_filament::snapmaker(&response)?;
        Some(moonraker_filament::ams(Some(slots), || None, || None, id_for))
    }

    pub fn connect(&self) -> MoonrakerStream {
        let (stop, cancel) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let agent = self.clone();
        std::thread::spawn(move || agent.run(&tx, &cancel));
        MoonrakerStream { _stop: stop, events }
    }

    fn run(&self, tx: &Sender<MoonrakerEvent>, cancel: &Receiver<()>) {
        let mut failures = 0;
        let info = loop {
            if stopped(cancel) {
                return;
            }
            if let Ok(info) = self.get_json("server/info") {
                break info;
            }
            if retry(cancel, &mut failures) {
                return;
            }
        };
        if stopped(cancel) {
            return;
        }
        let mut state = MoonrakerStatus::default();
        if let Ok(initial) = self.get_json("printer/objects/query?print_stats&virtual_sdcard&extruder&heater_bed&fan") {
            state.update(&initial["result"]["status"]);
        }
        if stopped(cancel) {
            return;
        }
        let info = info.get("result").unwrap_or(&info);
        let name = info["machine_name"].as_str().or(info["hostname"].as_str()).unwrap_or_default().into();
        let version = info["moonraker_version"].as_str().unwrap_or_default().into();
        if tx.send(MoonrakerEvent::Connected { name, version }).is_err() {
            return;
        }

        failures = 0;
        while !stopped(cancel) {
            self.status_stream(tx, cancel, &mut state, &mut failures);
            if tx.send(MoonrakerEvent::Disconnected).is_err() || retry(cancel, &mut failures) {
                return;
            }
        }
    }

    fn status_stream(
        &self,
        tx: &Sender<MoonrakerEvent>,
        cancel: &Receiver<()>,
        state: &mut MoonrakerStatus,
        failures: &mut u32,
    ) {
        let Ok(mut ws) = self.websocket() else { return };
        let identify = json!({
            "jsonrpc":"2.0","id":0,"method":"server.connection.identify",
            "params":{"client_name":"OrcaSlicer","version":"1.0.0","type":"agent","url":"https://github.com/SoftFever/OrcaSlicer"}
        });
        if ws.send(Message::Text(identify.to_string())).is_err() || stopped(cancel) {
            return;
        }
        let mut subscription = BTreeSet::from(["print_stats".to_string(), "virtual_sdcard".to_string()]);
        if let Some(objects) = self.get_json("printer/objects/list").ok().and_then(|reply| {
            Some(reply["result"]["objects"].as_array()?.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        }) {
            state.objects = objects;
            for name in ["heater_bed", "fan", "toolhead", "display_status"] {
                if state.objects.contains(name) {
                    subscription.insert(name.into());
                }
            }
            if state.objects.contains("extruder") {
                subscription.insert("extruder".into());
            } else {
                subscription.extend(state.objects.iter().filter(|name| name.starts_with("extruder")).cloned());
            }
        } else {
            subscription.extend(["extruder", "heater_bed", "toolhead", "fan"].map(str::to_owned));
        }
        if !stopped(cancel) {
            state.storage = self.storage();
        }
        let objects: serde_json::Map<_, _> = subscription.into_iter().map(|name| (name, Value::Null)).collect();
        let subscribe =
            json!({"jsonrpc":"2.0","id":1,"method":"printer.objects.subscribe","params":{"objects":objects}});
        if !stopped(cancel) && ws.send(Message::Text(subscribe.to_string())).is_ok() {
            self.read_status(tx, cancel, state, failures, &mut ws);
        }
        let _ = ws.close(Some(CloseFrame {
            code: if stopped(cancel) { CloseCode::Away } else { CloseCode::Normal },
            reason: "".into(),
        }));
    }

    fn read_status(
        &self,
        tx: &Sender<MoonrakerEvent>,
        cancel: &Receiver<()>,
        state: &mut MoonrakerStatus,
        failures: &mut u32,
        ws: &mut Stream,
    ) {
        let mut dispatch: Option<Instant> = None;
        let mut emitted: Option<Instant> = None;
        let mut storage_checked = Instant::now();
        let mut message_at = storage_checked;
        let mut activity = message_at;
        let mut pinged = false;
        while !stopped(cancel) {
            let now = Instant::now();
            let mut report = false;
            let mut reconnect = false;
            match ws.read() {
                Ok(Message::Text(text)) => {
                    activity = now;
                    message_at = now;
                    pinged = false;
                    *failures = 0;
                    if let Ok(value) = serde_json::from_str(&text) {
                        let (updated, critical, retry) = state.notification(&value);
                        report =
                            updated && (critical || dispatch.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)));
                        if report {
                            dispatch = Some(now);
                        }
                        reconnect = retry;
                    }
                    if storage_checked.elapsed() >= Duration::from_secs(30) && !stopped(cancel) {
                        storage_checked = now;
                        let storage = self.storage();
                        report |= storage != state.storage && emitted.is_some();
                        state.storage = storage;
                    }
                }
                Ok(Message::Pong(_)) => {
                    activity = now;
                    pinged = false;
                    report = message_at.elapsed() >= Duration::from_secs(10)
                        && emitted.is_some_and(|at| at.elapsed() >= Duration::from_secs(10));
                }
                Ok(Message::Close(_)) => break,
                Ok(_) => {
                    activity = now;
                    pinged = false;
                }
                Err(tungstenite::Error::Io(err))
                    if matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
                {
                    if activity.elapsed() >= Duration::from_secs(30) {
                        break;
                    }
                    if !pinged && activity.elapsed() >= Duration::from_secs(15) {
                        if ws.send(Message::Ping(Vec::new())).is_err() {
                            break;
                        }
                        pinged = true;
                    }
                }
                Err(_) => break,
            }
            if report && !stopped(cancel) {
                emitted = Some(now);
                let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
                if tx.send(MoonrakerEvent::Status(state.report(timestamp))).is_err() {
                    break;
                }
            }
            if reconnect {
                break;
            }
        }
    }

    fn storage(&self) -> bool {
        self.get_json("server/files/directory?path=gcodes").is_ok_and(|reply| {
            reply.get("result").unwrap_or(&reply)["disk_usage"]["free"].as_f64().is_some_and(|free| free > 0.)
        })
    }

    fn websocket(&self) -> Result<Stream> {
        let url = url::Url::parse(&http::url(&self.0.host, "")).map_err(|err| http::error(err.to_string()))?;
        let host = url.host_str().ok_or_else(|| http::error("Missing WebSocket address"))?;
        let port = url.port_or_known_default().ok_or_else(|| http::error("Invalid WebSocket port"))?;
        let secure = url.scheme() == "https";
        let span = &url[url::Position::BeforeHost..url::Position::AfterPort];
        let endpoint = format!("{}://{span}/websocket", if secure { "wss" } else { "ws" });
        let mut request = endpoint.into_client_request().map_err(|err| http::error(err.to_string()))?;
        request.headers_mut().insert("User-Agent", HeaderValue::from_static("OrcaSlicer"));
        if !self.0.api_key.is_empty() {
            let value = HeaderValue::from_str(&self.0.api_key).map_err(|err| http::error(err.to_string()))?;
            request.headers_mut().insert("X-Api-Key", value);
        }
        let dns = host.trim_matches(['[', ']']);
        let timeout = Duration::from_secs(5);
        for address in (dns, port).to_socket_addrs().map_err(|err| http::error(err.to_string()))? {
            let Ok(tcp) = TcpStream::connect_timeout(&address, timeout) else { continue };
            tcp.set_read_timeout(Some(timeout)).map_err(|err| http::error(err.to_string()))?;
            tcp.set_write_timeout(Some(timeout)).map_err(|err| http::error(err.to_string()))?;
            let stream: Box<dyn Socket> = if secure {
                let server = rustls::pki_types::ServerName::try_from(dns.to_owned())
                    .map_err(|err| http::error(err.to_string()))?;
                let tls = rustls::ClientConnection::new(http::tls_config(&self.0)?, server)
                    .map_err(|err| http::error(err.to_string()))?;
                Box::new(rustls::StreamOwned::new(tls, tcp))
            } else {
                Box::new(tcp)
            };
            let (ws, _) = tungstenite::client(request, stream).map_err(|err| http::error(err.to_string()))?;
            // On Windows a clone of the socket would have a time limit of its own.
            let tcp = ws.get_ref().tcp();
            tcp.set_read_timeout(Some(Duration::from_millis(200))).map_err(|err| http::error(err.to_string()))?;
            tcp.set_write_timeout(Some(Duration::from_secs(1))).map_err(|err| http::error(err.to_string()))?;
            return Ok(ws);
        }
        Err(http::error("Could not connect to WebSocket"))
    }
}

fn checked(reply: http::Response) -> Result<String> {
    if reply.status == 200 {
        Ok(reply.body)
    } else {
        Err(http::error(format!("Moonraker returned HTTP {}", reply.status)))
    }
}

fn stopped(cancel: &Receiver<()>) -> bool {
    !matches!(cancel.try_recv(), Err(TryRecvError::Empty))
}

fn retry(cancel: &Receiver<()>, failures: &mut u32) -> bool {
    let delay = Duration::from_secs(1 << (*failures).min(5));
    *failures = failures.saturating_add(1);
    cancel.recv_timeout(delay) != Err(mpsc::RecvTimeoutError::Timeout)
}

fn upload_name(name: &str, bundle: bool) -> String {
    let mut stem = name;
    for suffix in [".3mf", ".gcode"] {
        if stem.to_ascii_lowercase().ends_with(suffix) {
            stem = &stem[..stem.len() - suffix.len()];
        }
    }
    let name: String =
        stem.chars().map(|ch| if ch.is_ascii_control() || "\"#;*/\\".contains(ch) { '_' } else { ch }).collect();
    let name = name.trim_start_matches(['.', ' ']);
    let mut end = name.len().min(255 - ".gcode.3mf".len());
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let name = if end == 0 { "print" } else { &name[..end] };
    format!("{name}{}", if bundle { ".gcode.3mf" } else { ".gcode" })
}

fn extract_plate(file: File, plate: i32) -> Result<File> {
    let mut zip = zip::ZipArchive::new(file).map_err(|err| http::error(err.to_string()))?;
    let name = format!("Metadata/plate_{plate}.gcode");
    let index = zip
        .index_for_name(&name)
        .or_else(|| {
            let mut plates = zip.file_names().filter_map(std::result::Result::ok).filter(|name| {
                name.strip_prefix("Metadata/plate_")
                    .and_then(|name| name.strip_suffix(".gcode"))
                    .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
            });
            let only = plates.next()?;
            plates.next().is_none().then(|| zip.index_for_name(&only)).flatten()
        })
        .ok_or_else(|| http::error(format!("No G-code for plate {plate}")))?;
    let entry = zip.by_index(index).map_err(|err| http::error(err.to_string()))?;
    const MAX: u64 = 1024 * 1024 * 1024;
    if entry.size() > MAX {
        return Err(http::error("File too large"));
    }
    let mut extracted = tempfile::tempfile().map_err(|err| http::error(err.to_string()))?;
    let size = io::copy(&mut entry.take(MAX + 1), &mut extracted).map_err(|err| http::error(err.to_string()))?;
    if size > MAX {
        return Err(http::error("File too large"));
    }
    extracted.rewind().map_err(|err| http::error(err.to_string()))?;
    Ok(extracted)
}

#[cfg(test)]
mod tests;
