//! Upstream `slic3r/Utils/Repetier.cpp`.

use serde_json::Value;

use crate::{
    Connection, HostError, PostUploadAction, PrintHost, Result, START_PRINT, Upload, UploadObserver, http,
    octoprint::property_text,
};

pub struct Repetier {
    pub connection: Connection,
    pub printer: String,
}

impl Repetier {
    fn test_on(&self, agent: &ureq::Agent) -> Result<()> {
        let reply = http::response(http::request(agent, &self.connection, "GET", "printer/info").call())?;
        let body: Value =
            serde_json::from_str(&reply.body).map_err(|_| http::error("Could not parse server response."))?;
        let name = body.get("name").map(property_text);
        let software = body.get("software").map(property_text);
        let valid = match &software {
            Some(software) => software == "Repetier-Server",
            None => name.as_deref().is_none_or(|s| s.starts_with("Repetier")),
        };
        if !valid {
            return Err(http::error(format!(
                "Mismatched type of print host: {}",
                software.or(name).as_deref().unwrap_or("Repetier")
            )));
        }
        Ok(())
    }
}

impl PrintHost for Repetier {
    fn name(&self) -> &'static str {
        "Repetier"
    }

    fn host(&self) -> &str {
        &self.connection.host
    }

    fn test(&self) -> Result<()> {
        self.test_on(&http::agent(&self.connection)?)
    }

    fn test_failed_message(&self, error: &HostError) -> String {
        format!("Could not connect to Repetier: {error}\n\nNote: Repetier version 0.90.0 or higher is required.")
    }

    fn groups(&self) -> Result<Vec<String>> {
        let agent = http::agent(&self.connection)?;
        let route = format!("printer/api/{}", self.printer);
        // Setting a libcurl legacy form changes the upstream GET constructor to POST.
        let request = http::request(&agent, &self.connection, "POST", &route);
        let Ok(reply) = http::form_fields(request, "a", "listModelGroups") else {
            return Ok(Vec::new());
        };
        let body: Value =
            serde_json::from_str(&reply.body).map_err(|_| http::error("Could not parse server response."))?;
        let items = body["groupNames"].as_array().ok_or_else(|| http::error("Could not parse server response."))?;
        Ok(items
            .iter()
            .map(|group| {
                let text = property_text(group);
                if text == "#" { "Default".into() } else { text }
            })
            .collect())
    }

    fn printers(&self) -> Result<Vec<String>> {
        let agent = http::agent(&self.connection)?;
        let reply = http::response(http::request(&agent, &self.connection, "GET", "printer/list").call())?;
        if reply.status != 200 {
            return Err(http::error(format!("HTTP status: {}\nMessage body: \"{}\"", reply.status, reply.body)));
        }
        let body: Value = serde_json::from_str(&reply.body).map_err(|err| {
            http::error(format!("Parsing of host response failed.\nMessage body: \"{}\"\nError: \"{err}\"", reply.body))
        })?;
        if let Some(error) = body.get("error") {
            return Err(http::error(property_text(error)));
        }
        body["data"]
            .as_array()
            .ok_or_else(|| http::error("Enumeration of host printers failed."))?
            .iter()
            .map(|entry| {
                entry.get("slug").map(property_text).ok_or_else(|| http::error("Enumeration of host printers failed."))
            })
            .collect()
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let agent = http::agent(&self.connection)?;
        self.test_on(&agent)?;
        let start = upload.action == PostUploadAction::StartPrint;
        let kind = if start { "job" } else { "model" };
        let route = format!("printer/{kind}/{}", self.printer);
        let mut fields = Vec::new();
        if !upload.group.is_empty() && upload.group != "Default" {
            fields.push(("group", upload.group.as_str()));
        }
        if start {
            fields.push(("name", upload.filename_and_path().0));
            fields.push(("autostart", "true"));
        }
        fields.push(("a", "upload"));
        http::multipart_named(
            http::request(&agent, &self.connection, "POST", &route),
            &fields,
            "filename",
            upload,
            observer,
        )?;
        Ok(())
    }

    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        START_PRINT
    }
}
