//! Upstream `slic3r/Utils/ESP3D.cpp`.

use std::{path::Path, thread, time::Duration};

use crate::{Connection, PostUploadAction, PrintHost, Result, START_PRINT, Upload, UploadObserver, http};

pub struct Esp3d(pub Connection);

impl Esp3d {
    fn get(&self, agent: &ureq::Agent, command: &str) -> Result<()> {
        let url = format!("http://{}/command?plain={command}", self.host());
        http::response(agent.get(&url).call()).map(|_| ())
    }
}

fn short_name(name: &str) -> String {
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("");
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    let prefix = |s: &str, max| {
        let end = (0..=s.len().min(max)).rev().find(|&n| s.is_char_boundary(n)).unwrap();
        s[..end].to_owned()
    };
    let mut name = prefix(stem, 8);
    if !extension.is_empty() {
        name.push('.');
        name.push_str(&prefix(extension, 3));
    }
    name
}

impl PrintHost for Esp3d {
    fn name(&self) -> &'static str {
        "ESP3D"
    }

    fn host(&self) -> &str {
        &self.0.host
    }

    fn test(&self) -> Result<()> {
        self.get(&http::agent(&self.0)?, "M105")
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let agent = http::agent(&self.0)?;
        let mut short = upload.clone();
        short.destination = short_name(&upload.destination);
        if upload.action == PostUploadAction::StartPrint && short.destination.contains(['\r', '\n', '\0']) {
            return Err(http::error("The filename contains an invalid G-code character."));
        }
        http::multipart(
            agent.post(&format!("http://{}/upload_serial", self.host())).set("Connection", "keep-alive"),
            &[],
            &short,
            observer,
        )?;
        if upload.action != PostUploadAction::StartPrint {
            // The upstream completion callback only sets the result for StartPrint.
            return Err(crate::HostError::Rejected);
        }
        if observer.progress(crate::Progress::default()) {
            return Err(crate::HostError::Cancelled);
        }
        thread::sleep(Duration::from_millis(1500));
        if observer.progress(crate::Progress::default()) {
            return Err(crate::HostError::Cancelled);
        }
        let select = http::percent_encode(format!("M23 {}", short.destination).as_bytes());
        for command in [select.as_str(), "M24"] {
            // For these commands the original reports only the transport error, so HTTP errors
            // leave the message empty.
            self.get(&agent, command).map_err(|error| {
                if error.to_string().starts_with("HTTP ") && !error.to_string().starts_with("HTTP transport error:") {
                    http::error("")
                } else {
                    error
                }
            })?;
        }
        Ok(())
    }

    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        START_PRINT
    }
}
