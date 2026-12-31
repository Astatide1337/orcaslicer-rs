//! Upstream `slic3r/Utils/OctoPrint.cpp`, Linux path.

use serde_json::Value;

use crate::{Connection, HostError, PostUploadAction, PrintHost, Result, START_PRINT, Upload, UploadObserver, http};

pub struct OctoPrint(pub Connection);

pub struct AstroBox(pub Connection);

pub(crate) fn property_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(_) | Value::Object(_) => String::new(),
        scalar => scalar.to_string(),
    }
}

pub(crate) fn version(response: http::Response, expected: &[&str], missing_allowed: bool) -> Result<Value> {
    let body: Value =
        serde_json::from_str(&response.body).map_err(|_| http::error("Could not parse server response."))?;
    body.get("api").ok_or_else(|| http::error(""))?;
    if let Some(text) = body.get("text").map(property_text) {
        if !expected.iter().any(|name| text.starts_with(name)) {
            return Err(http::error(format!("Mismatched type of print host: {text}")));
        }
    } else if !missing_allowed {
        return Err(http::error("Mismatched type of print host: OctoPrint"));
    }
    Ok(body)
}

fn test_on(agent: &ureq::Agent, connection: &Connection, name: &str) -> Result<()> {
    version(http::response(http::request(agent, connection, "GET", "api/version").call())?, &[name], true)?;
    Ok(())
}

fn upload_octoprint(
    connection: &Connection,
    name: &str,
    upload: &Upload,
    observer: &mut dyn UploadObserver,
) -> Result<()> {
    let agent = http::agent(connection)?;
    test_on(&agent, connection, name)?;

    upload_after_test(&agent, connection, name == "OctoPrint", upload, observer)
}

pub(crate) fn upload_after_test(
    agent: &ureq::Agent,
    connection: &Connection,
    plate_index: bool,
    upload: &Upload,
    observer: &mut dyn UploadObserver,
) -> Result<()> {
    let print = if upload.action == PostUploadAction::StartPrint { "true" } else { "false" };
    let mut fields = vec![("print", print), ("path", upload.filename_and_path().1)];
    if plate_index && let Some(plate) = upload.plate_index() {
        fields.push(("plateindex", plate));
    }
    http::multipart(http::request(agent, connection, "POST", "api/files/local"), &fields, upload, observer)?;
    Ok(())
}

impl PrintHost for OctoPrint {
    fn discovers(&self) -> bool {
        true
    }
    fn name(&self) -> &'static str {
        "OctoPrint"
    }

    fn host(&self) -> &str {
        &self.0.host
    }

    fn test(&self) -> Result<()> {
        test_on(&http::agent(&self.0)?, &self.0, self.name())
    }

    fn test_failed_message(&self, error: &HostError) -> String {
        format!("Could not connect to OctoPrint: {error}\n\nNote: OctoPrint version 1.1.0 or higher is required.")
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        upload_octoprint(&self.0, self.name(), upload, observer)
    }

    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        START_PRINT
    }
}

// Upstream slic3r/Utils/AstroBox.cpp uses the same routes without plateindex.
impl PrintHost for AstroBox {
    fn discovers(&self) -> bool {
        true
    }
    fn name(&self) -> &'static str {
        "AstroBox"
    }

    fn host(&self) -> &str {
        &self.0.host
    }

    fn test(&self) -> Result<()> {
        test_on(&http::agent(&self.0)?, &self.0, self.name())
    }

    fn test_failed_message(&self, error: &HostError) -> String {
        format!("Could not connect to AstroBox: {error}\n\nNote: AstroBox version 1.1.0 or higher is required.")
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        upload_octoprint(&self.0, self.name(), upload, observer)
    }

    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        START_PRINT
    }
}
