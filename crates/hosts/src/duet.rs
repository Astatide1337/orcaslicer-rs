//! Upstream `slic3r/Utils/Duet.cpp`, including legacy RepRapFirmware and DSF.

use std::io::Read;

use serde_json::Value;

use crate::{Connection, PostUploadAction, PrintHost, Result, Upload, UploadObserver, http, octoprint::property_text};

pub struct Duet(pub Connection);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Firmware {
    Rrf,
    Dsf,
}

impl Duet {
    fn request(&self, agent: &ureq::Agent, method: &str, path: &str) -> ureq::Request {
        // For Duet this setting is the password to rr_connect, never an HTTP header.
        agent.request(method, &http::url(&self.0.host, path))
    }

    fn connect(&self, agent: &ureq::Agent) -> Result<Firmware> {
        let password = if self.0.api_key.is_empty() { "reprap" } else { &self.0.api_key };
        let path = format!("rr_connect?password={}&{}", http::percent_encode(password.as_bytes()), timestamp(),);
        match http::response(self.request(agent, "GET", &path).call()) {
            Ok(response) => match err_code(&response.body) {
                Some(0) => Ok(Firmware::Rrf),
                Some(1) => Err(http::error("Wrong password")),
                Some(2) => Err(http::error("Could not get resources to create a new connection")),
                _ => Err(http::error("Unknown error occurred")),
            },
            Err(_) => http::response(self.request(agent, "GET", "machine/status").call()).map(|_| Firmware::Dsf),
        }
    }

    fn disconnect(&self, agent: &ureq::Agent, firmware: Firmware) {
        if firmware == Firmware::Rrf {
            let _ = self.request(agent, "GET", "rr_disconnect").call();
        }
    }

    fn send(
        &self,
        agent: &ureq::Agent,
        firmware: Firmware,
        upload: &Upload,
        observer: &mut dyn UploadObserver,
    ) -> Result<()> {
        let encoded = http::percent_encode(upload.destination.as_bytes());
        let request = match firmware {
            Firmware::Rrf => self
                .request(agent, "POST", &format!("rr_upload?name=0:/gcodes/{encoded}&{}", timestamp()))
                .set("Content-Type", "application/x-www-form-urlencoded"),
            Firmware::Dsf => self.request(agent, "PUT", &format!("machine/file/gcodes/{encoded}")),
        };

        let (file, size) = http::upload_file(upload)?;
        let reply = http::send(request, file.take(size), size, observer)?;
        let ok = match firmware {
            Firmware::Dsf => reply.status == 201,
            Firmware::Rrf => err_code(&reply.body) == Some(0),
        };
        if !ok {
            return Err(http::error("Unknown error occurred"));
        }

        let command = match upload.action {
            PostUploadAction::StartPrint => "M32",
            PostUploadAction::StartSimulation => "M37",
            _ => return Ok(()),
        };
        let argument = if command == "M37" { "P" } else { "" };
        match firmware {
            Firmware::Dsf => {
                let body = format!("{command} {argument}\"0:/gcodes/{}\"", upload.destination);
                http::response(
                    self.request(agent, "POST", "machine/code")
                        .set("Content-Type", "application/x-www-form-urlencoded")
                        .send_bytes(body.as_bytes()),
                )?;
            }
            Firmware::Rrf => {
                http::get_legacy_target(
                    &self.0,
                    &format!("rr_gcode?gcode={command}%20{argument}\"0:/gcodes/{encoded}\""),
                )?;
            }
        }
        Ok(())
    }
}

fn timestamp() -> String {
    chrono::Local::now().format("time=%Y-%m-%dT%H:%M:%S").to_string()
}

pub(crate) fn err_code(body: &str) -> Option<i32> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    parsed.get("err").map_or(Some(0), |value| property_text(value).parse().ok())
}

impl PrintHost for Duet {
    fn name(&self) -> &'static str {
        "Duet"
    }

    fn host(&self) -> &str {
        &self.0.host
    }

    fn test(&self) -> Result<()> {
        let agent = http::agent(&self.0)?;
        let firmware = self.connect(&agent)?;
        self.disconnect(&agent, firmware);
        Ok(())
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        if self.post_upload_actions().contains(&upload.action)
            && upload.destination.contains(['"', '\\', '\0', '\n', '\r'])
        {
            return Err(http::error("The filename contains an invalid G-code character."));
        }
        let agent = http::agent(&self.0)?;
        let firmware = self.connect(&agent)?;
        let result = self.send(&agent, firmware, upload, observer);
        self.disconnect(&agent, firmware);
        result
    }

    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        &[PostUploadAction::StartPrint, PostUploadAction::StartSimulation]
    }
}
