//! CC, CC2, and OctoPrint fallback from upstream `slic3r/Utils/ElegooLink.cpp`.

use serde_json::Value;
use std::{
    io::{Read, Seek, SeekFrom},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
use tungstenite::Message;

use crate::{
    Connection, HostError, OctoPrint, PostUploadAction, PrintHost, Result, START_PRINT, Upload, UploadObserver, http,
    octoprint::{self, property_text},
    simplyprint::ChunkObserver,
};

const CHUNK: u64 = 1_048_576;

pub struct ElegooLink {
    pub connection: Connection,
    pub model: String,
    pub serial_number: Mutex<String>,
}

impl ElegooLink {
    fn local(&self) -> bool {
        self.model.starts_with("Elegoo Centauri")
    }
    fn cc2(&self) -> bool {
        self.local() && self.model.trim_end().ends_with('2')
    }
    fn token(&self) -> &str {
        if self.connection.api_key.is_empty() { "123456" } else { &self.connection.api_key }
    }

    fn probe(&self, agent: &ureq::Agent) -> Result<()> {
        if self.cc2() {
            let url = http::url(
                self.host(),
                &format!("system/info?X-Token={}", http::percent_encode(self.token().as_bytes())),
            );
            let reply =
                http::response(agent.get(&url).set("X-Token", self.token()).set("Accept", "application/json").call())?;
            let body = cc2_response(&reply)?;
            let Some(info) = body.get("system_info") else {
                return Err(http::error(format!("HTTP {}: {}", reply.status, reply.body)));
            };
            let serial = info
                .get("sn")
                .map(property_text)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| http::error(format!("HTTP {}: {}", reply.status, reply.body)))?;
            *self.serial_number.lock().map_err(|_| http::error("Printer serial number unavailable"))? = serial;
        } else {
            let reply = http::response(http::request(agent, &self.connection, "GET", "").call())?;
            if !reply.body.to_ascii_lowercase().contains("elegoo") {
                return Err(http::error("ElegooLink not detected"));
            }
        }
        Ok(())
    }

    fn local_upload(&self, agent: &ureq::Agent, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let (mut file, size) = http::upload_file(upload)?;
        if size == 0 {
            return Err(if self.cc2() {
                http::error("The file is empty or could not be read.")
            } else {
                HostError::Rejected
            });
        }
        let mut hash = md5::Context::new();
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let n = file.read(&mut buffer).map_err(|e| http::error(e.to_string()))?;
            if n == 0 {
                break;
            }
            hash.consume(&buffer[..n]);
        }
        file.seek(SeekFrom::Start(0)).map_err(|e| http::error(e.to_string()))?;
        let hash = hash.finalize();
        let name = upload.filename_and_path().0;
        let id = uuid::Uuid::new_v4().to_string();
        for start in (0..size).step_by(CHUNK as usize) {
            let bytes = CHUNK.min(size - start);
            let mut chunk = ChunkObserver { observer, position: start, size };
            if self.cc2() {
                let range = format!("bytes {start}-{}/{size}", start + bytes - 1);
                let checksum = format!("{hash:x}");
                let headers = [
                    ("Accept", "application/json"),
                    ("Content-Type", "application/octet-stream"),
                    ("Content-Range", range.as_str()),
                    ("X-File-Name", name),
                    ("X-File-MD5", &checksum),
                    ("X-Token", self.token()),
                ];
                let mut data = vec![0; bytes as usize];
                file.read_exact(&mut data).map_err(|_| http::error("Failed to read file chunk for upload."))?;
                let mut connection = self.connection.clone();
                connection.timeout.get_or_insert(Duration::from_secs(180));
                cc2_response(&http::raw_request(&connection, "PUT", "upload", &headers, &data, &mut chunk)?)?;
            } else {
                let request = http::request(agent, &self.connection, "POST", "uploadFile/upload");
                let fields = [
                    ("Check", "1"),
                    ("S-File-MD5", &format!("{hash:X}")),
                    ("Offset", &start.to_string()),
                    ("Uuid", &id),
                    ("TotalSize", &size.to_string()),
                ];
                let reply = http::upload_part(
                    request,
                    &fields,
                    http::MultipartFile {
                        field: "File",
                        name,
                        data: (&mut file).take(bytes),
                        size: bytes,
                        trailing: &[],
                    },
                    &mut chunk,
                    None,
                )?;
                if reply.status != 200 {
                    return Err(http::error(format!("HTTP {}: {}", reply.status, reply.body)));
                }
                let value: Value =
                    serde_json::from_str(&reply.body).map_err(|_| http::error("Error parsing response"))?;
                let code = value.get("code").map(property_text).ok_or_else(|| http::error("Error parsing response"))?;
                if code != "000000" {
                    let items = value["messages"].as_array().ok_or_else(|| http::error("Error parsing response"))?;
                    let mut error = format!("Error code: {code}\n");
                    for item in items {
                        let (Some(field), Some(message)) = (item.get("field"), item.get("message")) else {
                            return Err(http::error("Error parsing response"));
                        };
                        error.push_str(&format!("{}:{}\n", property_text(field), property_text(message)));
                    }
                    return Err(http::error(error));
                }
            }
        }
        if !self.cc2() && upload.action == PostUploadAction::StartPrint {
            self.start(upload, name)?;
        }
        Ok(())
    }

    fn start(&self, upload: &Upload, name: &str) -> Result<()> {
        let mut socket = crate::websocket::connect(self.host(), 3030, "/websocket", "ElegooSlicer", false)?;
        let receive_error = |e: tungstenite::Error| http::error(format!("Start print failed\n{e}"));
        let status = sdcp_packet(0, "{}");
        thread::sleep(Duration::from_secs(1));
        let until = Instant::now() + Duration::from_secs(60);
        let mut query = true;
        loop {
            socket
                .get_mut()
                .set_read_timeout(Some(
                    until
                        .checked_duration_since(Instant::now())
                        .filter(|d| !d.is_zero())
                        .ok_or_else(|| http::error("Start print timeout"))?,
                ))
                .map_err(|e| http::error(e.to_string()))?;
            if query {
                socket.send(Message::Text(status.clone())).map_err(receive_error)?;
                query = false;
            }
            if let Message::Text(text) = socket.read().map_err(receive_error)? {
                let reply: Value =
                    serde_json::from_str(&text).map_err(|e| http::error(format!("Start print failed\n{e}")))?;
                if let Some(status) = reply.get("Status") {
                    if status["CurrentStatus"]
                        .as_array()
                        .is_some_and(|values| values.iter().any(|n| property_text(n) == "8"))
                    {
                        thread::sleep(Duration::from_secs(1));
                        query = true;
                    } else {
                        break;
                    }
                }
            }
        }
        thread::sleep(Duration::from_secs(1));
        let setting = |key| upload.extended.get(key).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
        let filename = serde_json::to_string(&format!("/local/{name}")).expect("JSON string");
        let calibration = setting("heatedBedLeveling");
        let bed = i32::from(setting("bedType") == 1);
        let time_lapse = setting("timeLapse");
        let parameters = format!(
            r#"{{
                                                "Filename":{filename},
                                                "StartLayer":0,
                                                "Calibration_switch":{calibration},
                                                "PrintPlatformType":{bed},
                                                "Tlp_Switch":{time_lapse}
                                            }}"#
        );
        socket.send(Message::Text(sdcp_packet(128, &parameters))).map_err(receive_error)?;
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            socket
                .get_mut()
                .set_read_timeout(Some(
                    until
                        .checked_duration_since(Instant::now())
                        .filter(|d| !d.is_zero())
                        .ok_or_else(|| http::error("Start print timeout"))?,
                ))
                .map_err(|e| http::error(e.to_string()))?;
            if let Message::Text(text) = socket.read().map_err(receive_error)? {
                let reply: Value =
                    serde_json::from_str(&text).map_err(|e| http::error(format!("Start print failed\n{e}")))?;
                if property_text(&reply["Data"]["Cmd"]) != "128" {
                    continue;
                }
                let ack = property_text(&reply["Data"]["Data"]["Ack"])
                    .parse::<i32>()
                    .map_err(|_| http::error("Error code not found"))?;
                let message = match ack {
                    0 => return Ok(()),
                    1 => {
                        "The printer is busy, please check the device page for the file and try to start printing again."
                    }
                    2 => "The file is lost, please check and try again.",
                    3 => "The file is corrupted, please check and try again.",
                    4..=6 => "Transmission abnormality, please check and try again.",
                    7 => "The file does not match the printer, please check and try again.",
                    _ => "Unknown error",
                };
                return Err(http::error(format!("{message} Error code: {ack}")));
            }
        }
    }
}

fn sdcp_packet(kind: u16, parameters: &str) -> String {
    let request = uuid::Uuid::new_v4();
    let time = chrono::Utc::now().timestamp_millis();
    format!(
        r#"{{
                                        "Id":"",
                                        "Data":{{
                                            "Cmd":{kind},
                                            "Data":{parameters},
                                            "RequestID":"{request}",
                                            "MainboardID":"",
                                            "TimeStamp":{time},
                                            "From":1
                                        }}
                                    }}"#
    )
}

fn cc2_response(reply: &http::Response) -> Result<Value> {
    let value: Value =
        serde_json::from_str(&reply.body).map_err(|_| http::error(format!("HTTP {}: {}", reply.status, reply.body)))?;
    if property_text(&value["error_code"]) != "0" {
        return Err(http::error(format!("HTTP {}: {}", reply.status, reply.body)));
    }
    Ok(value)
}

impl PrintHost for ElegooLink {
    fn name(&self) -> &'static str {
        "ElegooLink"
    }
    fn host(&self) -> &str {
        &self.connection.host
    }
    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        if self.cc2() { &[] } else { START_PRINT }
    }
    fn test(&self) -> Result<()> {
        let agent = http::agent(&self.connection)?;
        if self.local() {
            return self.probe(&agent);
        }
        let octo = OctoPrint(self.connection.clone()).test();
        if octo.is_ok() || self.probe(&agent).is_ok() { Ok(()) } else { octo }
    }
    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let agent = http::agent(&self.connection)?;
        if !self.local() {
            match OctoPrint(self.connection.clone()).test() {
                Ok(()) => return octoprint::upload_after_test(&agent, &self.connection, true, upload, observer),
                Err(error) => self.probe(&agent).map_err(|_| error)?,
            }
        } else {
            self.probe(&agent)?;
        }
        self.local_upload(&agent, upload, observer)
    }
}
