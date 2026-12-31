//! PrintHostDialogs.cpp and DeviceTab.
use super::*;
use orca_config::DynamicConfig;
use orca_hosts::{self as hosts, JobEvent, PostUploadAction as Action, Storage, Upload};
use std::sync::mpsc;
use tempfile::NamedTempFile;

mod dialog;
mod queue;
use dialog::SendFile;
use queue::{Row, State};

#[derive(Default)]
pub(super) struct Printers {
    /// The connection of the selected printer preset.
    config: DynamicConfig,
    data: Option<std::path::PathBuf>,
    queue: Option<hosts::JobQueue>,
    window: queue::Table,
    jobs: Vec<Row>,
    pending: Option<mpsc::Receiver<Result<SendFile, String>>>,
    send: Option<SendFile>,
    /// Shown in a box of its own.
    notice: String,
}
// Only the basename is suggested. A directory in a local template must not
// select a remote upload folder.
fn upload_name(template: &str, bundle: bool) -> String {
    let ascii = orca_i18n::fold_utf8_to_ascii(template, false);
    let basename = ascii.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut name = std::path::PathBuf::from(basename);
    if bundle {
        name.set_extension("gcode.3mf");
    }
    name.to_string_lossy().into_owned()
}

impl Printers {
    pub fn tasks(&self, ui: &mut Ui, finished: bool, cat: &Language) {
        Grid::new("Tasks").striped(true).show(ui, |ui| {
            for row in self.jobs.iter().filter(|r| r.file.is_none() == finished) {
                ui.label(&row.host);
                ui.label(&row.name);
                ui.label(cat.tr(row.state.text()));
                ui.label(format!("{}%", row.progress));
                ui.label(&row.message);
                ui.end_row();
            }
        });
    }
    fn device(&mut self, ctx: &Context) {
        let url = hosts::web_ui_url(&self.config);
        match url::Url::parse(&url) {
            Ok(u)
                if matches!(u.scheme(), "http" | "https")
                    && u.has_host()
                    && u.username().is_empty()
                    && u.password().is_none() =>
            {
                ctx.open_url(OpenUrl::new_tab(u.to_string()))
            }
            _ => self.notice = "Invalid printer web address".into(),
        }
    }
    pub(super) fn moonraker(&self) -> Option<(hosts::Connection, bool)> {
        use orca_config::enums::{ConfigEnum, PrintHostType};
        let config = &self.config;
        let agent = config.string("printer_agent").unwrap_or_default();
        (self.configured()
            && config.get("host_type")?.get_int().ok()? == PrintHostType::Moonraker.to_i32()
            && matches!(agent, "" | "moonraker" | "snapmaker"))
        .then(|| (hosts::connection(config), agent == "snapmaker"))
    }

    fn configured(&self) -> bool {
        self.config.string("print_host").is_some_and(|h| !h.trim().is_empty())
    }
    fn prepare(&mut self, revision: (u64, usize), bundle: bool, name: String, elegoo: bool) {
        let (c, data) = (self.config.clone(), self.data.clone());
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let run = move || {
            let host = hosts::from_config(&c, "en", data.as_deref()).map_err(|e| e.to_string())?;
            let groups = host.groups().unwrap_or_default();
            let storage = host.storages().map_err(|e| e.to_string())?;
            let print = host.post_upload_actions().contains(&Action::StartPrint);
            let extra = dialog::extra(&c, elegoo)?;
            Ok(SendFile { revision, groups, storage, bundle, name, print, extra, ..Default::default() })
        };
        std::thread::spawn(move || {
            let _ = tx.send(run());
        });
    }
    fn enqueue(
        &mut self,
        source: &Path,
        send: &SendFile,
        action: Action,
        mut process: impl FnMut(&Path, &Path) -> Result<(), String>,
    ) -> Result<(), String> {
        let host = hosts::from_config(&self.config, "en", self.data.as_deref()).map_err(|e| e.to_string())?;
        let address = host.host().to_owned();
        if action != Action::None && !host.post_upload_actions().contains(&action) {
            return Err("Unsupported upload action".into());
        }
        // Slicing again deletes the previous job directory. The queue owns a private copy.
        let mut file = NamedTempFile::new().map_err(|e| e.to_string())?;
        let name = Path::new(&send.name);
        if send.bundle {
            // Plater::send_gcode -> export_3mf runs the pipeline on the embedded
            // toolpaths. The host must receive the finished archive unchanged.
            job::printer_archive(source, file.as_file_mut(), send.revision.1, Some(&mut |path| process(path, name)))?;
        } else {
            std::fs::copy(source, file.path()).map_err(|e| e.to_string())?;
            process(file.path(), name)?;
        }
        // A plugin may replace the path, so query the final size by name.
        let size = file.path().metadata().map_err(|e| e.to_string())?.len();
        let upload = send.upload(file.path(), action);
        if self.queue.is_none() {
            self.queue = Some(hosts::JobQueue::new().map_err(|e| e.to_string())?);
        }
        let job = self.queue.as_mut().unwrap().enqueue(host, upload).map_err(|e| e.to_string())?;
        self.jobs.push(Row {
            job,
            file: Some(file),
            host: address,
            name: send.name.clone(),
            size,
            progress: 0,
            state: State::Queued,
            message: String::new(),
            switch: send.switch,
        });
        Ok(())
    }
}
impl App {
    pub fn printer_ui(&mut self, ctx: &Context) {
        self.printers.config = self.connection_settings();
        self.printers.data = self.settings.profiles.data.clone();
        let failed = std::mem::take(&mut self.printers.notice);
        if !failed.is_empty() {
            self.connection_error(self.tr(&failed));
        }
        if let Some(rx) = &self.printers.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.set_cursor_icon(CursorIcon::Wait);
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }
                result => {
                    self.printers.pending = None;
                    match result {
                        Ok(Ok(send)) => self.open_send(ctx, send),
                        Ok(Err(error)) => self.connection_error(self.tr(&error)),
                        Err(_) => {}
                    }
                }
            }
        }
        self.send_window(ctx);
        self.follow_uploads(ctx);
        self.queue_window(ctx);
    }
    fn finish_send(&mut self, send: SendFile, action: Action) {
        let plate = self.editor.scene.current;
        let current = (self.editor.revision, plate) == send.revision && !self.preview.external();
        let output = self
            .output
            .as_ref()
            .filter(|((rev, _), out)| current && *rev == self.editor.revision && out.contains(plate));
        let Some((_, out)) = output else {
            return self.connection_error(self.tr("Plate changed. Slice again."));
        };
        let config = &self.editor.scene.config;
        let process = |file: &Path, name: &Path| self.plugins.process(file, name, config);
        match self.printers.enqueue(&out.path(plate), &send, action, process) {
            Ok(()) => {
                let row = self.printers.jobs.last().unwrap();
                self.notices.upload(row.job.id, row.megabytes(), format!("{} -> {}", row.name, row.host));
            }
            Err(error) => self.connection_error(error),
        }
    }
    /// `get_current_printer_type`
    fn elegoo_with_choices(&self) -> bool {
        let model = self.editor.scene.config.string("printer_model").unwrap_or_default();
        self.settings.bundle.as_ref().is_some_and(|b| {
            let mut models = b.vendors.values().flat_map(|v| v.models.values());
            models.any(|m| m.name == model && matches!(m.model_id.as_str(), "Elegoo-CC" | "Elegoo-C"))
        })
    }
    pub fn printer_buttons(&mut self, ui: &mut Ui) {
        if ui.button("Queue").clicked() {
            self.printers.window.open = true;
        }
        if ui.add_enabled(self.enabled("print_plate"), Button::new("Send")).clicked() {
            self.action("print_plate", ui.ctx());
        }
    }
    pub fn print(&mut self) {
        if !self.printers.configured() {
            return self.open_connection();
        }
        let plate = self.editor.scene.current;
        let bundle = self.editor.scene.config.bool("use_3mf").unwrap_or_default()
            && (self.editor.scene.calibration.is_none()
                || self.output.as_ref().is_some_and(|(_, out)| out.contains(plate)));
        let name = self.output.as_ref().and_then(|(_, out)| out.names.get(&(plate + 1)));
        let name = match name {
            Some(Ok(template)) => upload_name(template, bundle),
            Some(Err(error)) => {
                self.printers.notice = error.clone();
                return;
            }
            None => upload_name(&format!("plate_{}.gcode", plate + 1), bundle),
        };
        let elegoo = self.elegoo_with_choices();
        self.printers.prepare((self.editor.revision, plate), bundle, name, elegoo);
    }
    pub fn device(&mut self, ctx: &Context) {
        if self.monitor.is_some()
            || self.printers.moonraker().is_some()
            || (!self.printers.configured()
                && self.editor.scene.config.string("printer_model").is_some_and(|m| m.starts_with("Bambu Lab")))
        {
            self.home = true;
            self.pages.selected = Some("Device");
            self.preview.active = false;
        } else if !self.printers.configured() {
            self.open_connection();
        } else {
            self.printers.device(ctx);
        }
    }
    pub fn queue(&mut self) {
        self.printers.window.open = true;
    }
    pub fn can_send(&self) -> bool {
        self.connection.is_none()
            && self.printers.pending.is_none()
            && self.printers.send.is_none()
            && self.finished_output().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use orca_config::Value;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        time::Duration,
    };

    #[test]
    fn send_suggests_the_finished_basename_only() {
        assert_eq!(upload_name("jobs/Bracket_PLA_9m33s.gcode", false), "Bracket_PLA_9m33s.gcode");
        assert_eq!(upload_name(r"jobs\part.2.gcode", true), "part.2.gcode.3mf");
    }

    #[test]
    fn calibration_send_uses_the_available_plain_gcode() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path());
        let c = &mut app.printers.config;
        c.set("host_type", Value::Enum(2)).unwrap();
        c.set("print_host", Value::String("http://127.0.0.1:1".into())).unwrap();
        app.editor.scene.config.set("use_3mf", Value::Bool(true)).unwrap();
        for calibration in [false, true] {
            app.editor.scene.calibration =
                calibration.then(|| (orca_calibration::Mode::PressureTower, Default::default()));
            app.print();
            let send = app.printers.pending.take().unwrap().recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(send.bundle, !calibration);
            assert_eq!(send.name, if calibration { "plate_1.gcode" } else { "plate_1.gcode.3mf" });
        }
    }

    #[test]
    fn only_bundled_uploads_name_the_one_based_plate() {
        let mut send = SendFile { revision: (11, 2), ..Default::default() };
        let path = Path::new("upload");
        assert_eq!(send.suffix(), ".gcode");
        let plain = send.upload(path, Action::None);
        assert!(!plain.use_3mf && !plain.extended.contains_key("plateindex"));
        send.bundle = true;
        let bundle = send.upload(path, Action::StartPrint);
        assert_eq!(send.suffix(), ".3mf");
        assert!(bundle.use_3mf);
        assert_eq!(bundle.extended["plateindex"], "3");
    }

    #[test]
    fn queued_octoprint_matches_cpp() {
        octoprint(false);
    }
    #[test]
    fn queued_octoprint_sends_processed_copy_only() {
        octoprint(true);
    }
    fn octoprint(process: bool) {
        // Captured by oracle/hosts/compare.py. Normalize only the ephemeral port
        // and multipart boundary, preserving the Content-Length and file bytes.
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../../../oracle/hosts/fixtures.json")).unwrap();
        let case = &cases[2][0];
        let expected = &cases[2][1]["requests"];
        assert_eq!(case["host"], "octoprint");
        assert_eq!(case["operation"], "print");
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let config = crate::connection::settings(&DynamicConfig::default());
        let mut p = Printers { config, ..Default::default() };
        let c = &mut p.config;
        c.set("host_type", Value::Enum(2)).unwrap();
        c.set("print_host", Value::String(format!("http://{addr}{}", case["prefix"].as_str().unwrap()))).unwrap();
        c.set("printhost_apikey", Value::String(case["api_key"].as_str().unwrap().into())).unwrap();
        let mut source = NamedTempFile::new().unwrap();
        let expected_bytes = b"; loopback fixture\nG28\nG1 X1 Y2\n";
        let original: &[u8] = if process { b"G28\n" } else { expected_bytes };
        source.write_all(original).unwrap();
        let send = SendFile { name: case["name"].as_str().unwrap().into(), ..Default::default() };
        if process {
            let result = p.enqueue(source.path(), &send, Action::StartPrint, |_, _| Err("failed plugin".into()));
            assert_eq!(result.unwrap_err(), "failed plugin");
            assert!(p.jobs.is_empty() && p.queue.is_none());
        }
        p.enqueue(source.path(), &send, Action::StartPrint, |path, name| {
            assert_eq!(name, Path::new(&send.name));
            assert_ne!(path, source.path());
            assert_eq!(std::fs::read(path).unwrap(), original);
            if process {
                std::fs::write(path, expected_bytes).unwrap();
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(std::fs::read(source.path()).unwrap(), original);
        assert_eq!(p.jobs[0].size, expected_bytes.len() as u64);
        drop(source);
        let timeout = std::time::Instant::now() + Duration::from_secs(12);
        server.set_nonblocking(true).unwrap();
        for (i, request) in expected.as_array().unwrap().iter().enumerate() {
            let mut socket = loop {
                if let Ok((s, _)) = server.accept() {
                    break s;
                }
                p.jobs[0].poll();
                assert!(std::time::Instant::now() < timeout && p.jobs[0].file.is_some(), "{}", p.jobs[0].message);
                std::thread::sleep(Duration::from_millis(10));
            };
            // Not every system gives the new socket the default mode.
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut reader = BufReader::new(&socket);
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut parts = first.split_whitespace();
            assert_eq!(parts.next(), request[0].as_str());
            assert_eq!(parts.next(), request[1].as_str());
            let mut headers = serde_json::Map::new();
            let mut boundary = None;
            for line in reader.by_ref().lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                let (key, value) = line.split_once(": ").unwrap();
                let key = key.to_ascii_lowercase();
                let mut value = value.to_owned();
                if key == "host" {
                    assert_eq!(value, addr.to_string());
                    value = "127.0.0.1:<port>".into();
                }
                if let Some((_, token)) = value.split_once("boundary=") {
                    boundary = Some(token.to_string());
                    value = value.replace(token, "<boundary>");
                }
                if key != "connection" {
                    headers.insert(key, value.into());
                }
            }
            assert_eq!(serde_json::Value::Object(headers), request[2]);
            let len = request[2]["content-length"].as_str().unwrap_or("0").parse().unwrap();
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            if let Some(token) = boundary {
                body = String::from_utf8(body).unwrap().replace(&token, "<boundary>").into_bytes();
            }
            assert_eq!(STANDARD.encode(body), request[3]);
            let reply = &case["replies"][i];
            let text = reply[1].as_str().unwrap();
            write!(socket, "HTTP/1.0 {} OK\r\nContent-Length: {}\r\n\r\n{text}", reply[0], text.len()).unwrap();
        }
        p.queue.take().unwrap().drain().unwrap();
        p.jobs[0].poll();
        assert_eq!(p.jobs[0].state, State::Completed);
        assert_eq!(p.jobs[0].progress, 100);
        assert!(p.jobs[0].file.is_none());
    }
}
