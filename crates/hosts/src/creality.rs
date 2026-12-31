//! HTTP upload and WebSocket start from upstream `slic3r/Utils/CrealityPrint.cpp`.

use std::{
    net::TcpStream,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

use crate::{Connection, HostError, PostUploadAction, PrintHost, Result, START_PRINT, Upload, UploadObserver, http};

pub struct CrealityPrint(pub Connection);

/// What the window for sending a file asks a printer: `CrealityPrintHostSendDialog::start_cfs_query`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrealityPrinter {
    pub reachable: bool,
    /// Whether it may have several filaments.
    pub multi_color: bool,
    pub no_cfs: bool,
    pub model_name: String,
    /// The answer to `boxsInfo`.
    pub boxes: String,
}

impl CrealityPrint {
    fn request(&self, agent: &ureq::Agent, method: &str, route: &str) -> ureq::Request {
        agent
            .request(method, &http::url(self.host(), route))
            .set("Authorization", &format!("Bearer {}", self.0.api_key))
    }

    fn model(&self) -> Result<String> {
        let agent = http::agent(&self.0)?;
        let response = http::response(self.request(&agent, "GET", "info").timeout(Duration::from_secs(5)).call())?;
        Ok(serde_json::from_str::<Value>(&response.body)
            .ok()
            .and_then(|body| body["model"].as_str().map(str::to_owned))
            .unwrap_or_default())
    }

    fn socket(&self) -> Result<WebSocket<TcpStream>> {
        crate::websocket::connect(self.host(), 9999, "/", "Boost.Beast/351 websocket-client-coro", true)
    }

    pub fn read_printer(&self) -> CrealityPrinter {
        let Ok(model) = self.model() else { return CrealityPrinter::default() };
        let Some(name) = model_name(&model) else {
            return CrealityPrinter { reachable: true, ..Default::default() };
        };
        let (boxes, no_cfs) = self.query_boxes_info();
        CrealityPrinter { reachable: true, multi_color: true, no_cfs, model_name: name.into(), boxes }
    }

    /// Returns the unchanged boxsInfo reply and whether the printer reported
    /// no CFS and ended the query without a slot reply.
    pub fn query_boxes_info(&self) -> (String, bool) {
        self.read_boxes_info().unwrap_or_default()
    }

    fn read_boxes_info(&self) -> Result<(String, bool)> {
        let mut socket = self.socket()?;
        let sent = Instant::now();
        let mut deadline = sent + Duration::from_secs(5);
        let mut no_cfs = false;
        socket.get_mut().set_write_timeout(Some(Duration::from_secs(5))).map_err(io_error)?;
        socket.send(Message::Text(r#"{"method":"get","params":{"boxsInfo":1}}"#.into())).map_err(ws_error)?;
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
            socket.get_mut().set_read_timeout(Some(remaining)).map_err(io_error)?;
            let message = match socket.read() {
                Ok(Message::Text(message)) => message,
                Ok(_) => continue,
                Err(tungstenite::Error::Io(error))
                    if matches!(error.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) =>
                {
                    break;
                }
                Err(error) => return Err(ws_error(error)),
            };
            if message.contains("heart_beat") {
                socket.send(Message::Text("ok".into())).map_err(ws_error)?;
            } else if message.contains("boxsInfo") {
                let _ = socket.close(None);
                return Ok((message, false));
            } else if let Ok(status) = serde_json::from_str::<Value>(&message) {
                match status["cfsConnect"].as_f64() {
                    Some(0.0) if !no_cfs => {
                        no_cfs = true;
                        deadline = deadline.min(Instant::now() + Duration::from_secs(2));
                    }
                    Some(1.0) => {
                        no_cfs = false;
                        deadline = sent + Duration::from_secs(10);
                    }
                    _ => {}
                }
            }
        }
        let _ = socket.close(None);
        Ok((String::new(), no_cfs))
    }

    fn listed_path(&self, remote_path: &str) -> Result<Option<String>> {
        let mut socket = self.socket()?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut query = true;
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
            socket.get_mut().set_read_timeout(Some(remaining)).map_err(io_error)?;
            if query {
                socket
                    .send(Message::Text(r#"{"method":"get","params":{"reqGcodeFile":1}}"#.into()))
                    .map_err(ws_error)?;
                query = false;
            }
            let Ok(message) = socket.read() else { break };
            let Message::Text(message) = message else { continue };
            if message.contains("heart_beat") {
                let _ = socket.send(Message::Text("ok".into()));
            } else if message.contains("retGcodeFileInfo") {
                match listed_path(&message, remote_path) {
                    Some(path) if !path.is_empty() => {
                        let _ = socket.close(None);
                        return Ok(Some(path));
                    }
                    None => break,
                    _ => {
                        let delay = Duration::from_millis(500);
                        if Instant::now() + delay >= deadline {
                            break;
                        }
                        thread::sleep(delay);
                        query = true;
                    }
                }
            }
        }
        Ok(None)
    }

    fn start(&self, model: &str, remote: &str, upload: &Upload) -> Result<()> {
        let path = self.listed_path(remote)?.unwrap_or_else(|| {
            let root = if matches!(
                model,
                "K1" | "K1 Max" | "K1 Max_CFS-C" | "K1 SE" | "K1 SE_CFS-C" | "K1C" | "K1C_CFS-C" | "K1_CFS-C"
            ) || matches!(model, "F001" | "F002" | "F003" | "F004" | "F005" | "F016" | "Ender-3 V2 Neo")
            {
                "/usr/data"
            } else {
                "/mnt/UDISK"
            };
            format!("{root}/printer_data/gcodes/{}", remote.rsplit('/').next().unwrap_or(remote))
        });
        let commands = start_commands(multicolor(model), &path, upload)?;
        let mut socket = self.socket()?;
        socket.get_mut().set_read_timeout(Some(Duration::from_secs(10))).map_err(io_error)?;
        socket.get_mut().set_write_timeout(Some(Duration::from_secs(10))).map_err(io_error)?;
        for command in &commands {
            socket.send(Message::Text(command.to_string())).map_err(ws_error)?;
        }
        if commands.len() == 1 {
            let _ = socket.read();
        }
        let _ = socket.close(None);
        Ok(())
    }
}

fn io_error(err: std::io::Error) -> HostError {
    http::error(err.to_string())
}
fn ws_error(err: tungstenite::Error) -> HostError {
    http::error(err.to_string())
}

fn multicolor(model: &str) -> bool {
    model_name(model).is_some()
}
/// What a printer that may have several filaments is called.
pub(crate) fn model_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "F008" => "K2 Plus",
        "F012" => "K2 Pro",
        "F016" => "K2 SE",
        "F021" => "K2",
        "F022" => "SPARKX i7",
        "K1" => "K1",
        "K1 Max" => "K1 Max",
        "K1 Max_CFS-C" => "K1 Max_CFS-C",
        "K1 SE" => "K1 SE",
        "K1 SE_CFS-C" => "K1 SE_CFS-C",
        "K1C" => "K1C",
        "K1C_CFS-C" => "K1C_CFS-C",
        "K1_CFS-C" => "K1_CFS-C",
        _ => return None,
    })
}

fn listed_path(reply: &str, remote: &str) -> Option<String> {
    let reply: Value = serde_json::from_str(reply).ok()?;
    let suffix = format!("/printer_data/gcodes/{remote}");
    if let Some(entries) = reply["retGcodeFileInfo2"].as_array() {
        return Some(
            entries
                .iter()
                .filter_map(|file| file["path"].as_str())
                .find(|path| path.ends_with(&suffix))
                .unwrap_or_default()
                .to_owned(),
        );
    }
    let text = reply["retGcodeFileInfo"]["fileInfo"].as_str()?;
    let basename = remote.rsplit('/').next()?;
    let marker = format!(":{basename}:");
    Some(
        text.match_indices(&marker)
            .find_map(|(position, _)| {
                let folder = text[..position].rsplit(';').next()?;
                let path = format!("{folder}/{basename}");
                path.ends_with(&suffix).then_some(path)
            })
            .unwrap_or_default(),
    )
}

fn start_commands(multi: bool, path: &str, upload: &Upload) -> Result<Vec<Value>> {
    let mut entries = Vec::new();
    let mut spool_holder = false;
    let mut self_test = 0;
    if multi {
        let to_int = |s: &str| s.parse::<i32>().map_err(|e| http::error(e.to_string()));
        for key in (0..).map(|i| format!("colorMatch_{i}")) {
            let Some(value) = upload.extended.get(&key) else { break };
            let parts: Vec<_> = value.split('\t').collect();
            if let [id, material_type, color, box_id, material_id, ..] = parts.as_slice() {
                let box_id = to_int(box_id)?;
                spool_holder |= box_id == 0;
                entries.push(json!({"id": id, "type": material_type, "color": color, "boxId": box_id,
                    "materialId": to_int(material_id)?}));
            }
        }
        if let Some(value) = upload.extended.get("enableSelfTest") {
            self_test = to_int(value)?;
        }
    }
    if !spool_holder && !entries.is_empty() {
        return Ok(vec![
            json!({"method":"set","params":{"colorMatch":{"path":path,"list":entries}}}),
            json!({"method":"set","params":{"multiColorPrint":{"gcode":path,"enableSelfTest":self_test}}}),
        ]);
    }
    let mut params = json!({"opGcodeFile":format!("printprt:{path}")});
    if multi {
        params["enableSelfTest"] = json!(self_test);
    }
    Ok(vec![json!({"method":"set","params":params})])
}

impl PrintHost for CrealityPrint {
    fn discovers(&self) -> bool {
        true
    }
    fn name(&self) -> &'static str {
        "Creality Print"
    }
    fn host(&self) -> &str {
        &self.0.host
    }
    fn test(&self) -> Result<()> {
        self.model().map(|_| ())
    }
    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        START_PRINT
    }
    fn test_ok_message(&self) -> String {
        "Connected to CrealityPrint successfully!".into()
    }
    fn test_failed_message(&self, error: &HostError) -> String {
        let error: String = error.to_string().chars().take(256).collect();
        format!("Could not connect to CrealityPrint: {error}")
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let mut model = self.model()?;
        if model.is_empty() {
            model = self.model().unwrap_or_default();
        }
        let agent = http::agent(&self.0)?;
        let (name, path) = upload.filename_and_path();
        let name = name.replace(' ', "_");
        let fields = [("path", path)];
        let fields = if multicolor(&model) { &[][..] } else { &fields[..] };
        let remote = if !fields.is_empty() && !path.is_empty() { format!("{path}/{name}") } else { name.clone() };
        let mut file = upload.clone();
        file.destination = name.clone();
        let route = format!("upload/{}", http::percent_encode(name.as_bytes()));
        http::multipart(self.request(&agent, "POST", &route), fields, &file, observer)?;
        if upload.action == PostUploadAction::StartPrint {
            if model.is_empty() {
                model = self.model().unwrap_or_default();
            }
            self.start(&model, &remote, upload)?;
        }
        Ok(())
    }
}
