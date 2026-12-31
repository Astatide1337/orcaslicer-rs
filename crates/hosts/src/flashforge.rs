//! Upstream `slic3r/Utils/Flashforge.cpp` upload protocols.

use std::{
    collections::BTreeMap,
    fs, io,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use crate::{
    Connection, ConsoleMessage as Message, HostError, PostUploadAction, PrintHost, Result, START_PRINT, TcpConsole,
    Upload, UploadObserver, http,
};

pub struct Flashforge {
    pub connection: Connection,
    pub serial_number: String,
    pub klipper: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlashforgeMaterialSlot {
    pub slot_id: i32,
    pub has_filament: bool,
    pub material_name: String,
    pub material_color: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlashforgeDiscoveredPrinter {
    pub name: String,
    pub serial_number: String,
    pub ip_address: Ipv4Addr,
}

#[derive(Debug, Clone, Copy)]
pub struct FlashforgeDiscovery {
    pub timeout: Duration,
    pub idle_timeout: Duration,
    pub max_retries: usize,
}

impl Default for FlashforgeDiscovery {
    fn default() -> Self {
        Self { timeout: Duration::from_secs(10), idle_timeout: Duration::from_millis(1500), max_retries: 3 }
    }
}

impl FlashforgeDiscovery {
    /// Queries the caller's explicit broadcast addresses on the selected IPv4 interface.
    pub fn discover(self, interface: Ipv4Addr, targets: &[Ipv4Addr]) -> Result<Vec<FlashforgeDiscoveredPrinter>> {
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, None).map_err(discover_error)?;
        socket.set_broadcast(true).map_err(discover_error)?;
        socket.set_reuse_address(true).map_err(discover_error)?;
        socket.bind(&SocketAddr::from((interface, 18007)).into()).map_err(discover_error)?;
        self.query(&socket.into(), targets)
    }

    fn query(self, socket: &UdpSocket, targets: &[Ipv4Addr]) -> Result<Vec<FlashforgeDiscoveredPrinter>> {
        const COMMAND: [u8; 20] =
            [0x77, 0x77, 0x77, 0x2e, 0x75, 0x73, 0x72, 0x22, 0x65, 0x36, 0xc0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut printers = BTreeMap::new();
        let mut buffer = [0; 513];
        for _ in 0..self.max_retries.max(1) {
            for target in targets {
                let _ = socket.send_to(&COMMAND, (*target, 48899));
            }
            let start = Instant::now();
            let mut last_reply = start;
            loop {
                let remaining = self.timeout.saturating_sub(start.elapsed());
                let remaining = if printers.is_empty() {
                    remaining
                } else {
                    remaining.min(self.idle_timeout.saturating_sub(last_reply.elapsed()))
                };
                if remaining.is_zero() {
                    break;
                }
                socket.set_read_timeout(Some(remaining)).map_err(discover_error)?;
                match socket.recv_from(&mut buffer) {
                    Ok((size, SocketAddr::V4(peer))) if (0xc4..=512).contains(&size) => {
                        if let Some(printer) = FlashforgeDiscoveredPrinter::parse(&buffer[..size], *peer.ip()) {
                            printers.insert(printer.ip_address.to_string(), printer);
                            last_reply = Instant::now();
                        }
                    }
                    Ok(_) => {}
                    Err(error) if matches!(error.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => break,
                    Err(error) => return Err(discover_error(error)),
                }
            }
            if !printers.is_empty() {
                break;
            }
        }
        if printers.is_empty() {
            return Err(http::error("No Flashforge printers were discovered on the local network."));
        }
        let mut printers: Vec<_> = printers.into_values().collect();
        printers.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(printers)
    }
}

impl FlashforgeDiscoveredPrinter {
    fn parse(packet: &[u8], ip_address: Ipv4Addr) -> Option<Self> {
        let field = |offset| {
            let bytes = packet.get(offset..offset + 32)?;
            let bytes = bytes.split(|&byte| byte == 0).next()?;
            Some(String::from_utf8_lossy(bytes).trim_matches(|c: char| c.is_ascii_whitespace()).to_string())
        };
        let name = field(0)?;
        let serial_number = field(0x92)?;
        (!name.is_empty() || !serial_number.is_empty()).then_some(Self { name, serial_number, ip_address })
    }
}

fn discover_error(error: io::Error) -> HostError {
    http::error(error.to_string())
}

impl Flashforge {
    fn uses_api(&self) -> bool {
        !self.serial_number.is_empty() && !self.connection.api_key.is_empty()
    }

    fn api_url(&self, route: &str) -> Result<String> {
        let address = url::Url::parse(&http::url(self.host(), "")).map_err(|e| http::error(e.to_string()))?;
        let host = address.host_str().ok_or_else(|| http::error("Missing Flashforge address"))?;
        Ok(format!("http://{host}:8898/{route}"))
    }

    fn detail(&self) -> Result<String> {
        let body = json!({"serialNumber": self.serial_number, "checkCode": self.connection.api_key}).to_string();
        let reply = http::response(
            http::agent(&self.connection)?
                .post(&self.api_url("detail")?)
                .set("Content-Type", "application/json")
                .send_bytes(body.as_bytes()),
        )?;
        validate(&reply.body)?;
        Ok(reply.body)
    }

    pub fn material_slots(&self) -> Result<(bool, Vec<FlashforgeMaterialSlot>)> {
        if !self.uses_api() {
            return Err(http::error("Flashforge local API requires both serial number and access code."));
        }
        let body: Value = serde_json::from_str(&self.detail()?)
            .map_err(|_| http::error("Flashforge returned an invalid JSON response."))?;
        let detail = body.get("detail").unwrap_or(&body);
        let station = detail.get("matlStationInfo").unwrap_or(&detail["MatlStationInfo"]);
        let infos = station.get("slotInfos").unwrap_or(&station["SlotInfos"]);
        let flag = json_int(&detail["hasMatlStation"]).or_else(|| json_int(&detail["HasMatlStation"]));
        let count = json_int(&station["slotCnt"]).or_else(|| json_int(&station["SlotCnt"]));
        let supports =
            flag.unwrap_or(0) != 0 || count.unwrap_or(0) > 0 || infos.as_array().is_some_and(|items| !items.is_empty());
        let mut slots = Vec::new();
        for value in
            infos.as_array().into_iter().flatten().chain(infos.as_object().into_iter().flat_map(|v| v.values()))
        {
            if value.is_object() {
                slots.push(FlashforgeMaterialSlot {
                    slot_id: json_int(&value["slotId"]).unwrap_or(slots.len() as i32 + 1),
                    has_filament: json_int(&value["hasFilament"]).unwrap_or(0) != 0,
                    material_name: value["materialName"].as_str().unwrap_or_default().into(),
                    material_color: value["materialColor"].as_str().unwrap_or_default().into(),
                });
            }
        }
        Ok((supports, slots))
    }

    fn console(&self) -> TcpConsole<'_> {
        TcpConsole { host: self.host(), port: 8899 }
    }

    fn upload_api(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let agent = http::agent(&self.connection)?;
        let mut upload = upload.clone();
        upload.destination = filename(&upload, true);
        let flag =
            |key: &str| if upload.extended.get(key).is_some_and(|value| value == "1") { "true" } else { "false" };
        let size = fs::metadata(&upload.source).map_or(0, |m| m.len()).to_string();
        let mappings = upload.extended.get("materialMappings").map_or("[]", String::as_str);
        let mut request = agent
            .post(&self.api_url("uploadGcode")?)
            .set("serialNumber", &self.serial_number)
            .set("checkCode", &self.connection.api_key)
            .set("fileSize", &size)
            .set("printNow", if upload.action == PostUploadAction::StartPrint { "true" } else { "false" })
            .set("levelingBeforePrint", flag("levelingBeforePrint"))
            .set("flowCalibration", flag("flowCalibration"))
            .set("firstLayerInspection", "false")
            .set("timeLapseVideo", flag("timeLapseVideo"))
            .set("useMatlStation", flag("useMatlStation"))
            .set("materialMappings", &STANDARD.encode(mappings));
        if let Some(count) = upload.extended.get("gcodeToolCnt").filter(|count| !count.is_empty()) {
            request = request.set("gcodeToolCnt", count);
        }
        validate(&http::multipart_named(request, &[], "gcodeFile", &upload, observer)?.body)
    }
}

fn filename(upload: &Upload, local: bool) -> String {
    let name = upload.filename_and_path().0;
    let fallback;
    let name = if name.is_empty() {
        let extension = Path::new(&upload.source)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or(if local && upload.use_3mf { "3mf" } else { "gcode" });
        fallback = format!("print.{extension}");
        fallback.as_str()
    } else {
        name
    };
    let bytes: Vec<_> = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"._-".contains(&b) || local && b >= 0x20 && !b"<>[]:/\\|?*\"".contains(&b)
            {
                b
            } else {
                b'_'
            }
        })
        .collect();
    String::from_utf8(bytes).expect("Sanitization preserves UTF-8")
}

fn validate(body: &str) -> Result<()> {
    let parsed: Value =
        serde_json::from_str(body).map_err(|_| http::error("Flashforge returned an invalid JSON response."))?;
    if !parsed.is_object() {
        return Err(http::error("Flashforge returned an invalid JSON response."));
    }
    if let Some(code) = json_int(&parsed["code"]).or_else(|| json_int(&parsed["err"])).filter(|&n| n != 0) {
        let message = parsed["message"]
            .as_str()
            .or_else(|| parsed["msg"].as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Request failed");
        return Err(http::error(format!("Flashforge local API error {code}: {message}")));
    }
    Ok(())
}

fn json_int(value: &Value) -> Option<i32> {
    match value {
        Value::String(s) => s.trim().parse::<i64>().ok().map(|n| n as i32),
        Value::Bool(b) => Some(i32::from(*b)),
        number => number.as_i64().map(|n| n as i32).or_else(|| number.as_u64().map(|n| n as i32)),
    }
}

impl PrintHost for Flashforge {
    fn discovers(&self) -> bool {
        true
    }
    fn name(&self) -> &'static str {
        "Flashforge"
    }
    fn host(&self) -> &str {
        &self.connection.host
    }
    fn test(&self) -> Result<()> {
        if self.uses_api() {
            self.detail().map(|_| ())
        } else {
            self.console().run(&[Message::Command("~M601 S1\r\n")])
        }
    }
    fn test_ok_message(&self) -> String {
        if self.uses_api() {
            "Connected to Flashforge local API successfully."
        } else {
            "Serial connection to Flashforge is working correctly."
        }
        .into()
    }
    fn test_failed_message(&self, error: &HostError) -> String {
        let target = if self.uses_api() { "Flashforge local API" } else { "Flashforge via serial" };
        format!("Could not connect to {target}: {error}")
    }
    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        if self.uses_api() {
            return self.upload_api(upload, observer);
        }
        let bytes = fs::read(&upload.source).map_err(|e| http::error(e.to_string()))?;
        let console = self.console();
        console.run(&[
            Message::Command("~M601 S1\r\n"),
            Message::Command("~M115\r\n"),
            Message::Command(if self.klipper { "~M640\r\n" } else { "~M650\r\n" }),
            Message::Command("~M119\r\n"),
        ])?;
        let name = filename(upload, false);
        let init = format!("~M28 {} 0:/user/{name}", bytes.len());
        let mut messages = vec![Message::Command(&init)];
        messages.extend(bytes.chunks(4096).map(Message::Data));
        console.run(&messages)?;
        thread::sleep(Duration::from_secs(3));
        let saved = console.run(&[Message::Command("~M29\r\n")]);
        if upload.action == PostUploadAction::StartPrint {
            console.run(&[Message::Command(&format!("~M23 0:/user/{name}"))])
        } else {
            saved
        }
    }
    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        START_PRINT
    }
}
