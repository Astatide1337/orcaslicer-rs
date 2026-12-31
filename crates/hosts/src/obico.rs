//! Upstream `slic3r/Utils/Obico.cpp`.

use serde_json::Value;

use crate::{
    Connection, HostError, PostUploadAction, PrintHost, Result, START_PRINT, Upload, UploadObserver, http,
    octoprint::property_text,
};

pub struct Obico {
    pub connection: Connection,
    pub printer_id: String,
}

impl Obico {
    pub fn login_url(&self) -> String {
        http::url(&self.connection.host, "o/authorize?response_type=token&client_id=OrcaSlicer&hide_navbar=true")
    }

    fn request(&self, agent: &ureq::Agent, method: &str, path: &str) -> ureq::Request {
        agent
            .request(method, &http::url(&self.connection.host, path))
            .set("Authorization", &format!("Bearer {}", self.connection.api_key))
    }

    fn test_on(&self, agent: &ureq::Agent) -> Result<()> {
        if self.connection.api_key.is_empty() {
            return Err(http::error(""));
        }
        http::response(self.request(agent, "GET", "api/v1/version/").call())?;
        Ok(())
    }
}

impl PrintHost for Obico {
    fn is_cloud(&self) -> bool {
        true
    }
    fn name(&self) -> &'static str {
        "Obico"
    }

    fn host(&self) -> &str {
        &self.connection.host
    }

    fn test(&self) -> Result<()> {
        self.test_on(&http::agent(&self.connection)?)
    }

    fn test_ok_message(&self) -> String {
        "Connected to Obico successfully!".into()
    }

    fn test_failed_message(&self, error: &HostError) -> String {
        let error: String = error.to_string().chars().take(256).collect();
        format!("Could not connect to Obico: {error}")
    }

    fn printers(&self) -> Result<Vec<String>> {
        let agent = http::agent(&self.connection)?;
        let reply = http::response(self.request(&agent, "GET", "api/v1/printers/").call())?;
        if reply.status != 200 {
            return Err(http::error(format!("HTTP status: {}\nMessage body: \"{}\"", reply.status, reply.body)));
        }
        let body: Value = serde_json::from_str(&reply.body).map_err(|err| {
            http::error(format!("Parsing of host response failed.\nMessage body: \"{}\"\nError: \"{err}\"", reply.body))
        })?;
        if let Some(error) = body.get("error") {
            return Err(http::error(property_text(error)));
        }
        body.as_array()
            .ok_or_else(|| http::error("Enumeration of host printers failed."))?
            .iter()
            .map(|entry| {
                let field = |name| {
                    entry
                        .get(name)
                        .map(property_text)
                        .ok_or_else(|| http::error("Enumeration of host printers failed."))
                };
                Ok(format!("{} [{}]", field("name")?, field("id")?))
            })
            .collect()
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let agent = http::agent(&self.connection)?;
        self.test_on(&agent)?;
        let (name, path) = upload.filename_and_path();
        let print = if upload.action == PostUploadAction::StartPrint { "true" } else { "false" };
        http::multipart(
            self.request(&agent, "POST", "api/v1/g_code_files/"),
            &[("print", print), ("path", path), ("printer_id", &self.printer_id), ("filename", name)],
            upload,
            observer,
        )?;
        Ok(())
    }

    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        START_PRINT
    }
}
