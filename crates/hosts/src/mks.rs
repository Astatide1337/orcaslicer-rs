//! Upstream `slic3r/Utils/MKS.cpp`.

use std::{io::Read, thread, time::Duration};

use crate::{
    Connection, ConsoleMessage, HostError, PostUploadAction, PrintHost, Progress, Result, START_PRINT, TcpConsole,
    Upload, UploadObserver, duet::err_code, http,
};

pub struct Mks(pub Connection);

impl Mks {
    fn console(&self) -> TcpConsole<'_> {
        TcpConsole { host: self.host(), port: 8080 }
    }
}

impl PrintHost for Mks {
    fn name(&self) -> &'static str {
        "MKS"
    }

    fn host(&self) -> &str {
        &self.0.host
    }

    fn test(&self) -> Result<()> {
        self.console().run(&[ConsoleMessage::Command("M105")])
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let print = upload.action == PostUploadAction::StartPrint;
        if print && upload.destination.contains(['\r', '\n', '\0']) {
            return Err(http::error("The filename contains an invalid G-code character."));
        }
        let agent = http::agent(&self.0)?;
        let name = http::percent_encode(upload.destination.as_bytes());
        let url = format!("http://{}/upload?X-Filename={name}", self.host());
        let request = agent.post(&url).set("Content-Type", "application/x-www-form-urlencoded");
        let (file, size) = http::upload_file(upload)?;
        let reply = http::send(request, file.take(size), size, observer)?;
        if err_code(&reply.body) != Some(0) {
            return Err(http::error("Unknown error occurred"));
        }
        if print {
            if observer.progress(Progress::default()) {
                return Err(HostError::Cancelled);
            }
            thread::sleep(Duration::from_millis(1500));
            if observer.progress(Progress::default()) {
                return Err(HostError::Cancelled);
            }
            let select = format!("M23 {}", upload.destination);
            self.console().run(&[ConsoleMessage::Command(&select), ConsoleMessage::Command("M24")])?;
        }
        Ok(())
    }

    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        START_PRINT
    }
}
