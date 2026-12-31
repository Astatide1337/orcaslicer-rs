//! Upstream `slic3r/Utils/3DPrinterOS.cpp`.

use std::{io::Read, thread, time::Duration};

use serde_json::Value;

use crate::{
    Connection, HostError, PostUploadAction, PrintHost, Result, Upload, UploadObserver, http, octoprint::property_text,
};

pub struct PrinterOs {
    pub connection: Connection,
    pub printer_model: String,
    /// Where the login is kept.
    pub session: Option<std::path::PathBuf>,
}

impl PrinterOs {
    fn url(&self, path: &str) -> String {
        if self.host().contains("://") {
            http::url(self.host(), path)
        } else {
            format!("https://{}/{path}", self.host())
        }
    }

    fn form(&self, agent: &ureq::Agent, path: &str, form: &str) -> Result<Value> {
        let reply = agent
            .post(&self.url(path))
            .set("Content-Type", "application/x-www-form-urlencoded")
            .send_bytes(form.as_bytes());
        let response = match reply {
            Err(ureq::Error::Status(..)) => return Err(http::error("")),
            other => http::response(other)?,
        };
        serde_json::from_str(&response.body).map_err(|_| http::error("Could not parse server response."))
    }

    fn session(&self) -> String {
        format!("session={}", self.session_key())
    }

    fn session_key(&self) -> &str {
        &self.connection.api_key
    }

    fn check(&self, agent: &ureq::Agent) -> Result<()> {
        let value = self.form(agent, "apiglobal/check_session", &self.session())?;
        if succeeded(&value)? { Ok(()) } else { Err(http::error(property_text(&value["message"]))) }
    }

    pub fn begin_login(&self) -> Result<(String, String)> {
        let agent = http::agent(&self.connection)?;
        let response = self.form(&agent, "apiglobal/generate_login_token", "app_type=plugin&app_name=OrcaSlicer")?;
        let token = response["message"]
            .as_str()
            .filter(|token| !token.is_empty())
            .filter(|_| succeeded(&response).unwrap_or(false))
            .ok_or_else(|| http::error("Error. Can't get API token for authorization"))?;
        Ok((token.into(), self.url(&format!("noauth/apiglobal_login_with_token/{token}"))))
    }

    pub fn poll_login(&self, token: &str) -> Result<(String, String)> {
        self.login_attempt(token)?.ok_or_else(|| http::error("Could not parse server response."))
    }

    fn login_attempt(&self, token: &str) -> Result<Option<(String, String)>> {
        let agent = http::agent(&self.connection)?;
        let body = format!("token={token}");
        let request = agent
            .post(&self.url("apiglobal/login_with_token"))
            .timeout(self.connection.timeout.unwrap_or(Duration::from_secs(60)))
            .set("Content-Type", "application/x-www-form-urlencoded");
        let response = match request.send_bytes(body.as_bytes()) {
            Ok(response) if response.status() == 200 => http::response(Ok(response))?,
            Ok(response) | Err(ureq::Error::Status(_, response)) => {
                return Err(http::error(format!("HTTP error: {}", response.status())));
            }
            Err(_) => return Err(http::error("HTTP error: 0")),
        };
        let value: Value =
            serde_json::from_str(&response.body).map_err(|_| http::error("Could not parse server response."))?;
        if !succeeded(&value).unwrap_or(false) {
            return Err(http::error(
                value.get("message").map(property_text).unwrap_or_else(|| "Could not parse server response.".into()),
            ));
        }
        let Some(session) = value["message"].get("session") else {
            return Ok(None);
        };
        let email =
            value["message"]["email"].as_str().ok_or_else(|| http::error("Could not parse server response."))?;
        Ok(Some((property_text(session), email.into())))
    }

    /// Polls until the browser flow returns a session or the original ten
    /// attempts are exhausted. The caller owns browser launch and persistence.
    pub fn wait_for_login(&self, token: &str, mut cancelled: impl FnMut() -> bool) -> Result<(String, String)> {
        for attempt in 0..10 {
            if cancelled() {
                return Err(HostError::Cancelled);
            }
            if let Some(session) = self.login_attempt(token)? {
                return Ok(session);
            }
            if attempt < 9 {
                thread::sleep(Duration::from_millis(500));
            }
        }
        Err(http::error("Could not parse server response."))
    }
}

fn succeeded(value: &Value) -> Result<bool> {
    match value.get("result").map(property_text).as_deref() {
        Some("true" | "1") => Ok(true),
        Some("false" | "0") => Ok(false),
        _ => Err(http::error("Could not parse server response.")),
    }
}

fn lookup(value: &Value, key: &str, name: &str) -> Result<String> {
    if !succeeded(value)? || name.is_empty() {
        return Ok(String::new());
    }
    let items = value["message"].as_array().ok_or_else(|| http::error("Could not parse server response."))?;
    Ok(items
        .iter()
        .find(|item| item[key].as_str() == Some(name))
        .and_then(|item| item.get("id"))
        .map(property_text)
        .unwrap_or_default())
}

impl PrintHost for PrinterOs {
    fn is_cloud(&self) -> bool {
        true
    }
    fn is_logged_in(&self) -> bool {
        !self.connection.api_key.is_empty()
    }
    fn login(&self, open: &mut dyn FnMut(&str), cancelled: &mut dyn FnMut() -> bool) -> Result<()> {
        let (token, url) = self.begin_login()?;
        open(&url);
        let (session, email) = self.wait_for_login(&token, cancelled)?;
        let value = serde_json::json!({"session": session, "email": email});
        self.session.as_deref().map_or(Ok(()), |path| crate::simplyprint::keep(path, &value))
    }
    fn log_out(&self) {
        if let Some(path) = &self.session {
            let _ = std::fs::remove_file(path);
        }
    }
    fn name(&self) -> &'static str {
        "3DPrinterOS"
    }
    fn host(&self) -> &str {
        &self.connection.host
    }
    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        &[PostUploadAction::StartPrint, PostUploadAction::QueuePrint]
    }
    fn test(&self) -> Result<()> {
        self.check(&http::agent(&self.connection)?)
    }
    fn test_ok_message(&self) -> String {
        let email = crate::simplyprint::kept(self.session.as_deref(), ["session", "email"]).map(|[_, email]| email);
        let user = email.filter(|e| !e.is_empty()).map(|e| format!(" Logged in as user: {e}")).unwrap_or_default();
        format!("Connection to 3DPrinterOS cloud works correctly.{user}")
    }
    fn test_failed_message(&self, error: &HostError) -> String {
        format!("Error session check: {error}\n\n")
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let agent = http::agent(&self.connection)?;
        self.check(&agent)?;
        let session = self.session();
        let projects = self.form(&agent, "apiglobal/get_projects", &session)?;
        let mut filters = session.clone();
        if !self.printer_model.is_empty() {
            filters.push_str(&format!(
                "&description={}&software_version=OrcaSlicer",
                http::percent_encode(self.printer_model.as_bytes())
            ));
        }
        let types = self.form(&agent, "apiglobal/get_printer_types", &filters)?;
        let project = upload.extended.get("project").map_or("", String::as_str);
        let kind = upload.extended.get("printer_type").map_or(self.printer_model.as_str(), String::as_str);
        let project_id = lookup(&projects, "name", project)?;
        let printer_id = lookup(&types, "description", kind)?;
        let trailing = if !project_id.is_empty() {
            vec![("project_id", project_id.as_str())]
        } else if project.is_empty() {
            vec![]
        } else {
            vec![("project_name", project), ("project_color", "grey")]
        };
        let (file, size) = http::upload_file(upload)?;
        let reply = http::upload_part(
            agent.post(&self.url("apiglobal/upload")),
            &[
                ("session", self.session_key()),
                ("upload_type_id", "7"),
                ("upload_soft_name", "OrcaSlicer"),
                ("zip", "false"),
            ],
            http::MultipartFile {
                field: "file",
                name: upload.filename_and_path().0,
                data: file.take(size),
                size,
                trailing: &trailing,
            },
            observer,
            None,
        )?;
        let value: Value =
            serde_json::from_str(&reply.body).map_err(|_| http::error("Could not parse server response."))?;
        if !succeeded(&value)? {
            return Err(http::error(property_text(&value["message"])));
        }
        let file = value["message"]
            .get("file_id")
            .map(property_text)
            .ok_or_else(|| http::error("Error during file upload"))?;
        let form = format!(
            "{session}&updates[{file}][ptype]={printer_id}&updates[{file}][gtype]=OrcaSlicer&updates[{file}][zip]=false"
        );
        let _ = self.form(&agent, "apiglobal/file_update", &form);
        if upload.action == PostUploadAction::StartPrint && !upload.use_3mf {
            observer
                .info("open_url", &self.url(&format!("quickprint?file_id={}", http::percent_encode(file.as_bytes()))));
        }
        Ok(())
    }
}
