//! Upstream `slic3r/Utils/Flashforge.cpp` upload protocols.

use std::{fs, path::Path, thread, time::Duration};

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

impl Flashforge {
    fn uses_api(&self) -> bool {
        !self.serial_number.is_empty() && !self.connection.api_key.is_empty()
    }

    fn api_url(&self, route: &str) -> Result<String> {
        let address = url::Url::parse(&http::url(self.host(), "")).map_err(|e| http::error(e.to_string()))?;
        let host = address.host_str().ok_or_else(|| http::error("Missing Flashforge address"))?;
        Ok(format!("http://{host}:8898/{route}"))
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
    let code = |name| match &parsed[name] {
        Value::String(s) => s.trim().parse::<i32>().ok(),
        Value::Bool(b) => Some(i32::from(*b)),
        number => number.as_i64().map(|n| n as i32),
    };
    if let Some(code) = code("code").or_else(|| code("err")).filter(|&n| n != 0) {
        let message = parsed["message"]
            .as_str()
            .or_else(|| parsed["msg"].as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Request failed");
        return Err(http::error(format!("Flashforge local API error {code}: {message}")));
    }
    Ok(())
}

impl PrintHost for Flashforge {
    fn name(&self) -> &'static str {
        "Flashforge"
    }
    fn host(&self) -> &str {
        &self.connection.host
    }
    fn test(&self) -> Result<()> {
        if self.uses_api() {
            let body = json!({"serialNumber": self.serial_number, "checkCode": self.connection.api_key}).to_string();
            let reply = http::response(
                http::agent(&self.connection)?
                    .post(&self.api_url("detail")?)
                    .set("Content-Type", "application/json")
                    .send_bytes(body.as_bytes()),
            )?;
            validate(&reply.body)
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
