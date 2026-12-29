//! Upstream `slic3r/Utils/FlashAir.cpp`.

use chrono::{Datelike, Timelike};

use crate::{Connection, HostError, PostUploadAction, PrintHost, Result, Upload, UploadObserver, http};

pub struct FlashAir(pub Connection);

impl FlashAir {
    fn request(&self, agent: &ureq::Agent, method: &str, path: &str) -> ureq::Request {
        let host = &self.0.host;
        // FlashAir avoids a second slash even when there is no explicit scheme.
        let host = if host.contains("://") { host.clone() } else { format!("http://{host}") };
        agent.request(method, &http::url(&host, path))
    }

    fn test_on(&self, agent: &ureq::Agent) -> Result<()> {
        let reply = http::response(self.request(agent, "GET", "command.cgi?op=118").call())?;
        if reply.body.starts_with('1') { Ok(()) } else { Err(http::error("Upload not enabled on FlashAir card.")) }
    }
}

fn fat_timestamp() -> String {
    let now = chrono::Local::now();
    let date = ((now.year() - 1980) << 25) | ((now.month() as i32) << 21) | ((now.day() as i32) << 16);
    let time = (now.hour() << 11) | (now.minute() << 5) | (now.second() >> 1);
    format!("{:#x}", (i64::from(date | time as i32)) as u64)
}

fn expect_success(reply: http::Response) -> Result<()> {
    if reply.body.to_ascii_uppercase().contains("SUCCESS") {
        Ok(())
    } else {
        Err(http::error("Unknown error occurred"))
    }
}

impl PrintHost for FlashAir {
    fn name(&self) -> &'static str {
        "FlashAir"
    }

    fn host(&self) -> &str {
        &self.0.host
    }

    fn test(&self) -> Result<()> {
        self.test_on(&http::agent(&self.0)?)
    }

    fn test_ok_message(&self) -> String {
        "Connection to FlashAir is working correctly and upload is enabled.".into()
    }

    fn test_failed_message(&self, error: &HostError) -> String {
        format!(
            "Could not connect to FlashAir: {error}\nNote: FlashAir with firmware 2.00.02 or newer and activated upload function is required."
        )
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let agent = http::agent(&self.0)?;
        self.test_on(&agent)?;
        let (_, directory) = upload.filename_and_path();
        let prefix = if directory.starts_with('/') { "" } else { "/" };
        let directory = format!("{prefix}{directory}");

        for path in
            [format!("upload.cgi?WRITEPROTECT=ON&FTIME={}", fat_timestamp()), format!("upload.cgi?UPDIR={directory}")]
        {
            expect_success(http::response(self.request(&agent, "GET", &path).call())?)?;
        }
        expect_success(http::multipart(self.request(&agent, "POST", "upload.cgi"), &[], upload, observer)?)
    }

    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        &[]
    }
}
