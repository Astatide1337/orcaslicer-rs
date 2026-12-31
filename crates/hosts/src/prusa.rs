//! API-key connections for PrusaLink, Prusa Connect and SL1 from upstream
//! `slic3r/Utils/OctoPrint.cpp`.

use std::io::Read;

use serde_json::Value;

use crate::{
    Connection, DigestCredentials, HostError, PostUploadAction, PrintHost, Result, START_PRINT, Storage, Upload,
    UploadObserver, http,
    octoprint::{property_text, version},
};

#[derive(Clone, Copy, Default)]
pub enum PrusaService {
    #[default]
    Link,
    Connect,
    Sl1,
}

pub struct PrusaHost {
    pub connection: Connection,
    pub service: PrusaService,
    pub language: String,
    pub digest: Option<DigestCredentials>,
}

impl PrusaHost {
    fn test_on(&self, agent: &ureq::Agent) -> Result<Value> {
        let expected: &[&str] = match self.service {
            PrusaService::Sl1 => &["Prusa SLA"],
            _ => &["PrusaLink", "OctoPrint"],
        };
        version(http::response(self.call(self.request(agent, "GET", "api/version"))?)?, expected, false)
    }

    fn request(&self, agent: &ureq::Agent, method: &str, path: &str) -> ureq::Request {
        if self.digest.is_some() {
            agent.request(method, &http::url(&self.connection.host, path))
        } else {
            http::request(agent, &self.connection, method, path)
        }
    }

    fn call(&self, request: ureq::Request) -> Result<std::result::Result<ureq::Response, ureq::Error>> {
        match &self.digest {
            Some(digest) => digest.call(request),
            None => Ok(request.call()),
        }
    }

    fn language(&self) -> String {
        self.language.chars().take(2).collect()
    }
}

fn flag(value: Option<&Value>) -> Option<bool> {
    match value.map(property_text).as_deref() {
        Some("1" | "true") => Some(true),
        Some("0" | "false") => Some(false),
        _ => None,
    }
}

impl PrintHost for PrusaHost {
    fn discovers(&self) -> bool {
        true
    }
    fn name(&self) -> &'static str {
        match self.service {
            PrusaService::Link => "PrusaLink",
            PrusaService::Connect => "PrusaConnect",
            PrusaService::Sl1 => "SL1Host",
        }
    }

    fn host(&self) -> &str {
        &self.connection.host
    }

    fn test(&self) -> Result<()> {
        self.test_on(&http::agent(&self.connection)?).map(|_| ())
    }

    fn test_ok_message(&self) -> String {
        let label = match self.service {
            PrusaService::Link => "PrusaLink",
            PrusaService::Connect => "Prusa Connect",
            PrusaService::Sl1 => "Prusa SL1 / SL1S",
        };
        format!("Connection to {label} is working correctly.")
    }

    fn test_failed_message(&self, error: &HostError) -> String {
        let label = match self.service {
            PrusaService::Link => "PrusaLink",
            PrusaService::Connect => "Prusa Connect",
            PrusaService::Sl1 => "Prusa SLA",
        };
        format!("Could not connect to {label}: {error}")
    }

    fn storages(&self) -> Result<Vec<Storage>> {
        let agent = http::agent(&self.connection)?;
        let reply =
            self.call(self.request(&agent, "GET", "api/v1/storage").set("Accept-Language", &self.language()))?;
        let reply = match reply {
            Err(ureq::Error::Status(..)) => return Ok(vec![]),
            result => http::response(result).map_err(|error| {
                http::error(format!(
                    "Upload has failed. There is no suitable storage found at {}.\n\n{error}",
                    self.host()
                ))
            })?,
        };
        let Ok(body) = serde_json::from_str::<Value>(&reply.body) else { return Ok(vec![]) };
        let Some(items) = body["storage_list"].as_array() else { return Ok(vec![]) };
        let mut storage = Vec::new();
        let mut reasons = String::new();
        let mut invalid_space = false;
        for item in items {
            let Some(path) = item.get("path").map(property_text) else { continue };
            if flag(item.get("available")) == Some(false) {
                continue;
            }
            let read_only = flag(item.get("read_only")).or_else(|| flag(item.get("ro"))).unwrap_or(false);
            let space = item.get("free_space").map(property_text);
            let space = match space.as_deref().map(str::parse::<i64>).transpose() {
                Ok(space) => space.unwrap_or(1),
                Err(_) => {
                    invalid_space = true;
                    break;
                }
            };
            if read_only || space <= 0 {
                let reason = if read_only { "read only" } else { "no free space" };
                use std::fmt::Write;
                writeln!(reasons, "{path} : {reason}").unwrap();
            } else {
                storage.push(Storage { path, name: item.get("name").map(property_text).unwrap_or_default() });
            }
        }
        if storage.is_empty() && !invalid_space {
            let details = if reasons.is_empty() { String::new() } else { format!("\n\nStorages found: \n{reasons}") };
            return Err(http::error(format!(
                "Upload has failed. There is no suitable storage found at {}.{details}",
                self.host()
            )));
        }
        Ok(storage)
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let agent = http::agent(&self.connection)?;
        let version = self.test_on(&agent)?;
        let use_put = flag(version["capabilities"].get("upload-by-put")) == Some(true);
        let storage = if upload.storage.is_empty() { "/local" } else { &upload.storage };
        let want_print = upload.action == PostUploadAction::StartPrint;
        let connect = matches!(self.service, PrusaService::Connect);
        observer.info("set_complete_off", "");
        let reply = if use_put {
            let path = upload
                .destination
                .trim_start_matches('/')
                .split('/')
                .map(|part| http::percent_encode(part.as_bytes()))
                .collect::<Vec<_>>()
                .join("/");
            let request = self
                .request(&agent, "PUT", &format!("api/v1/files{storage}/{path}"))
                .set("Content-Type", "text/x.gcode")
                .set("Overwrite", "?1");
            let request = if want_print { request.set("Print-After-Upload", "?1") } else { request };
            let (file, len) = http::upload_file(upload)?;
            http::send_authenticated(request, file.take(len), len, observer, self.digest.as_ref())?
        } else {
            let request = self.request(&agent, "POST", &format!("api/files{storage}"));
            let mut fields = Vec::new();
            let request = if connect {
                match upload.action {
                    PostUploadAction::StartPrint => fields.push(("to_print", "True")),
                    PostUploadAction::QueuePrint => fields.push(("to_queue", "True")),
                    _ => {}
                }
                request.set("Accept-Language", &self.language())
            } else {
                fields.push(("print", if want_print { "true" } else { "false" }));
                request
            };
            fields.push(("path", upload.filename_and_path().1));
            http::multipart_authenticated(request, &fields, "file", upload, observer, self.digest.as_ref())?
        };
        let tag = if !use_put && connect && reply.status == 202 { "complete_with_warning" } else { "complete" };
        observer.info(tag, if connect { &reply.body } else { "" });
        Ok(())
    }

    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        match self.service {
            PrusaService::Connect => &[PostUploadAction::StartPrint, PostUploadAction::QueuePrint],
            PrusaService::Link => START_PRINT,
            PrusaService::Sl1 => &[],
        }
    }
}
