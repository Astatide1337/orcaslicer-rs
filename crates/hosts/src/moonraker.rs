//! Upstream `slic3r/Utils/Moonraker.cpp`, Linux path.

use serde_json::Value;

use crate::{
    Connection, PostUploadAction, PrintHost, Result, START_PRINT, Storage, Upload, UploadObserver, http,
    octoprint::property_text,
};

pub struct Moonraker(pub Connection);

impl Moonraker {
    fn test_on(&self, agent: &ureq::Agent) -> Result<()> {
        let reply = http::response(http::request(agent, &self.0, "GET", "server/info").call())?;
        let body: Value = serde_json::from_str(&reply.body)
            .map_err(|e| http::error(format!("Could not parse Moonraker server response: {e}")))?;
        if body["result"].get("klippy_state").is_none() {
            return Err(http::error(
                "The host responded but it doesn't look like Moonraker (missing result.klippy_state).",
            ));
        }
        Ok(())
    }

    fn start(&self, agent: &ureq::Agent, path: &str, plate: Option<&str>) -> Result<()> {
        // Boost property_tree escapes forward slashes and terminates the JSON with a newline.
        let path = boost_json_string(path);
        let plate = plate.map_or_else(String::new, |plate| format!(",\"plateindex\":{}", boost_json_string(plate)));
        let body = format!("{{\"filename\":{path}{plate}}}\n");
        http::response(
            http::request(agent, &self.0, "POST", "printer/print/start")
                .set("Content-Type", "application/json")
                .send_bytes(body.as_bytes()),
        )?;
        Ok(())
    }
}

fn boost_json_string(value: &str) -> String {
    let mut output = String::from("\"");
    use std::fmt::Write;
    for ch in value.chars() {
        match ch {
            '/' | '"' | '\\' => {
                output.push('\\');
                output.push(ch);
            }
            '\u{8}' => output.push_str("\\b"),
            '\t' => output.push_str("\\t"),
            '\n' => output.push_str("\\n"),
            '\u{c}' => output.push_str("\\f"),
            '\r' => output.push_str("\\r"),
            '\u{0}'..='\u{1f}' => write!(output, "\\u{:04X}", ch as u32).unwrap(),
            _ => output.push(ch),
        }
    }
    output.push('"');
    output
}

fn print_flag(value: Option<&Value>) -> Option<bool> {
    match value.map(property_text).as_deref() {
        None | Some("false" | "0") => Some(false),
        Some("true" | "1") => Some(true),
        _ => None,
    }
}

impl PrintHost for Moonraker {
    fn name(&self) -> &'static str {
        "Moonraker"
    }

    fn host(&self) -> &str {
        &self.0.host
    }

    fn test(&self) -> Result<()> {
        self.test_on(&http::agent(&self.0)?)
    }

    fn storages(&self) -> Result<Vec<Storage>> {
        let agent = http::agent(&self.0)?;
        let Ok(reply) = http::response(http::request(&agent, &self.0, "GET", "server/files/roots").call()) else {
            return Ok(Vec::new());
        };
        let Ok(body) = serde_json::from_str::<Value>(&reply.body) else {
            return Ok(Vec::new());
        };
        let entries: Box<dyn Iterator<Item = &Value>> = match &body["result"] {
            Value::Array(items) => Box::new(items.iter()),
            Value::Object(items) => Box::new(items.values()),
            _ => return Ok(Vec::new()),
        };
        Ok(entries
            .filter_map(|entry| {
                let name = property_text(entry.get("name")?);
                let permissions = property_text(entry.get("permissions")?);
                (!name.is_empty() && permissions.contains('w')).then(|| Storage { path: name.clone(), name })
            })
            .collect())
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let agent = http::agent(&self.0)?;
        self.test_on(&agent)?;

        let root = if upload.storage.is_empty() { "gcodes" } else { &upload.storage };
        let mut fields = vec![("root", root)];
        let plate = upload.plate_index();
        if let Some(plate) = plate {
            fields.push(("plateindex", plate));
        }
        let start = upload.action == PostUploadAction::StartPrint;
        fields.push(("print", if start { "true" } else { "false" }));
        let reply =
            http::multipart(http::request(&agent, &self.0, "POST", "server/files/upload"), &fields, upload, observer)?;
        if start {
            let uploaded = serde_json::from_str::<Value>(&reply.body).ok().and_then(|body| {
                let started = print_flag(body.get("print_started"))?;
                let queued = started || print_flag(body.get("print_queued"))?;
                Some((body["item"].get("path").map(property_text), queued))
            });
            let (path, queued) = uploaded.unwrap_or_default();
            let path = path.as_deref().unwrap_or_else(|| upload.filename_and_path().0);
            if !queued && !path.is_empty() {
                self.start(&agent, path, plate)?;
            }
        }
        Ok(())
    }

    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        START_PRINT
    }
}
