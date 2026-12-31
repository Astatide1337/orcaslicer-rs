//! PhysicalPrinterDialog.cpp, PrintHostDialogs.cpp and DeviceTab.
use super::*;
use orca_config::{DynamicConfig, Value};
use orca_hosts::{self as hosts, JobEvent, PostUploadAction as Action, Storage, Upload};
use orca_presets::PhysicalPrinter;
use std::sync::mpsc;
use tempfile::NamedTempFile;

#[derive(Default)]
pub(super) struct Printers {
    name: String,
    commit: bool,
    saved: PhysicalPrinter,
    draft: PhysicalPrinter,
    edit: bool,
    queue_open: bool,
    queue: Option<hosts::JobQueue>,
    jobs: Vec<Row>,
    pending: Option<mpsc::Receiver<Result<Reply, String>>>,
    found: Vec<String>,
    ports: Vec<String>,
    send: Option<SendFile>,
    notice: String,
    selected: String,
}
#[derive(Default)]
struct SendFile {
    bundle: bool,
    revision: (u64, usize),
    name: String,
    groups: Vec<String>,
    storage: Vec<Storage>,
    group: usize,
    store: usize,
    print: bool,
    confirm: Option<Action>,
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

impl SendFile {
    fn suffix(&self) -> &'static str {
        if self.bundle { ".3mf" } else { ".gcode" }
    }

    fn upload(&self, source: &Path, action: Action) -> Upload {
        let mut upload = Upload {
            source: source.to_owned(),
            destination: self.name.clone(),
            action,
            storage: self.storage.get(self.store).map(|s| s.path.clone()).unwrap_or_default(),
            group: self.groups.get(self.group).cloned().unwrap_or_default(),
            use_3mf: self.bundle,
            ..Default::default()
        };
        if self.bundle {
            upload.extended.insert("plateindex".into(), (self.revision.1 + 1).to_string());
        }
        upload
    }
}
enum Reply {
    Test(String),
    Found(Vec<String>),
    Ports(Vec<String>),
    Send(SendFile),
}
struct Row {
    job: hosts::Job,
    file: Option<NamedTempFile>,
    host: String,
    name: String,
    size: u64,
    progress: u8,
    status: &'static str,
    message: String,
}
impl Row {
    fn poll(&mut self) {
        while self.file.is_some() {
            match self.job.events.try_recv() {
                Ok(JobEvent::Started) => self.status = "Uploading",
                Ok(JobEvent::Progress(n)) => self.progress = n,
                Ok(JobEvent::Info { message, .. }) => self.message = message,
                Ok(JobEvent::Finished(result)) => {
                    self.file = None;
                    self.status = match result {
                        Ok(()) => "Completed",
                        Err(hosts::HostError::Cancelled) => "Canceled",
                        Err(e) => {
                            self.message = format!("Error uploading to print host: {e}");
                            "Error"
                        }
                    };
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.status = "Error";
                    self.message = "Upload worker disconnected".into();
                    self.file = None;
                }
            }
        }
    }
}
fn input(ui: &mut Ui, c: &mut DynamicConfig, key: &str, label: &str) {
    let option = c.get_mut(key).expect("physical printer field");
    ui.horizontal(|ui| {
        ui.label(label);
        match &mut option.value {
            Value::String(s) => {
                ui.add(TextEdit::singleline(s).password(matches!(key, "printhost_password" | "printhost_apikey")));
            }
            Value::Enum(n) => {
                let map = option.enum_map.unwrap();
                ComboBox::from_id_salt(key).selected_text(map.name(*n).unwrap_or_default()).show_ui(ui, |ui| {
                    for &(name, i) in map.entries {
                        ui.selectable_value(n, i, name);
                    }
                });
            }
            _ => unreachable!(),
        }
    });
}
impl Printers {
    pub fn tasks(&self, ui: &mut Ui, finished: bool) {
        Grid::new("Tasks").striped(true).show(ui, |ui| {
            for row in self.jobs.iter().filter(|r| r.file.is_none() == finished) {
                ui.label(&row.host);
                ui.label(&row.name);
                ui.label(row.status);
                ui.label(format!("{}%", row.progress));
                ui.label(&row.message);
                ui.end_row();
            }
        });
    }
    fn persist(
        &mut self,
        dir: &Path,
        printers: &mut orca_presets::PhysicalPrinters,
        preset: &str,
    ) -> orca_presets::Result<()> {
        let name = self.name.trim();
        let old = self.selected.split_once(" * ").map(|v| v.0);
        if name.is_empty() {
            return Err("Enter a physical printer name".into());
        }
        if preset.is_empty() {
            return Err("Select a printer preset first".into());
        }
        if old != Some(name) && printers.printers().contains_key(name) {
            return Err("A physical printer with this name already exists".into());
        }
        let mut printer = self.draft.clone();
        printer.preset_names.insert(preset.to_owned());
        printers.save(&dir.join("physical_printer"), name, printer, old)?;
        printers.select(&format!("{name} * {preset}"));
        self.selected = printers.selected_full_name();
        self.saved = printers.printers()[name].clone();
        self.edit = false;
        Ok(())
    }
    pub fn configure(&mut self) {
        self.name = self.selected.split_once(" * ").map_or("", |v| v.0).to_owned();
        self.draft = self.saved.clone();
        self.found.clear();
        self.ports.clear();
        self.notice.clear();
        self.edit = true;
    }
    fn device(&mut self, ctx: &Context) {
        if !self.configured() {
            self.configure();
            return;
        }
        let url = hosts::web_ui_url(&self.saved.config);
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
        let config = &self.saved.config;
        let agent = config.string("printer_agent").unwrap_or_default();
        (self.configured()
            && config.get("host_type")?.get_int().ok()? == PrintHostType::Moonraker.to_i32()
            && matches!(agent, "" | "moonraker" | "snapmaker"))
        .then(|| (hosts::connection(config), agent == "snapmaker"))
    }

    pub(super) fn physical_name(&self) -> &str {
        self.selected.split_once(" * ").map_or("", |(name, _)| name)
    }

    fn configured(&self) -> bool {
        self.saved.config.string("print_host").is_some_and(|h| !h.trim().is_empty())
    }
    fn worker(&mut self, run: impl FnOnce() -> Result<Reply, String> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.notice.clear();
        std::thread::spawn(move || {
            let _ = tx.send(run());
        });
    }
    fn prepare(&mut self, revision: (u64, usize), bundle: bool, name: String) {
        if !self.configured() {
            self.configure();
            return;
        }
        let c = self.saved.config.clone();
        self.worker(move || {
            let host = hosts::from_config(&c, "en").map_err(|e| e.to_string())?;
            let groups = host.groups().map_err(|e| e.to_string())?;
            let storage = host.storages().map_err(|e| e.to_string())?;
            Ok(Reply::Send(SendFile {
                revision,
                groups,
                storage,
                bundle,
                name,
                print: host.post_upload_actions().contains(&Action::StartPrint),
                ..Default::default()
            }))
        });
    }
    fn enqueue(
        &mut self,
        source: &Path,
        send: &SendFile,
        action: Action,
        mut process: impl FnMut(&Path, &Path) -> Result<(), String>,
    ) -> Result<(), String> {
        let host = hosts::from_config(&self.saved.config, "en").map_err(|e| e.to_string())?;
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
            status: "Queued",
            message: String::new(),
        });
        self.queue_open = true;
        Ok(())
    }
    fn physical(&mut self, ctx: &Context) {
        let mut open = self.edit;
        Window::new("Physical Printer").open(&mut open).collapsible(false).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Physical printer name");
                ui.text_edit_singleline(&mut self.name);
            });
            ui.heading("Print Host upload");
            ui.add_enabled_ui(self.pending.is_none(), |ui| {
                let mut search = false;
                let mut test = false;
                let mut refresh = false;
                let c = &mut self.draft.config;
                let old = c.string("print_host").unwrap_or_default().to_owned();
                let kind = c.get("host_type").and_then(|v| v.get_int().ok());
                input(ui, c, "host_type", "Host Type");
                input(ui, c, "print_host", "Hostname, IP or URL");
                ui.horizontal(|ui| {
                    search = ui.button("Browse").clicked();
                    test = ui.button("Test").clicked();
                    if matches!(c.get("host_type").and_then(|v| v.get_int().ok()), Some(7 | 11)) {
                        refresh = ui.button("Refresh").clicked();
                    }
                });
                for h in &self.found {
                    if ui.button(h).clicked() {
                        c.set("print_host", Value::String(h.clone())).unwrap();
                    }
                }
                if c.string("print_host") != Some(old.as_str())
                    || c.get("host_type").and_then(|v| v.get_int().ok()) != kind
                {
                    for key in [
                        "printhost_apikey",
                        "printhost_password",
                        "printhost_user",
                        "printhost_port",
                        "print_host_webui",
                    ] {
                        c.set(key, Value::String(String::new())).unwrap();
                    }
                    self.ports.clear();
                }
                input(ui, c, "print_host_webui", "Device UI");
                if matches!(c.get("host_type").and_then(|v| v.get_int().ok()), Some(7 | 11)) {
                    input(ui, c, "printhost_port", "Printer");
                }
                for h in &self.ports {
                    if ui.button(h).clicked() {
                        c.set("printhost_port", Value::String(h.clone())).unwrap();
                    }
                }
                if matches!(c.get("host_type").and_then(|v| v.get_int().ok()), Some(0 | 1)) {
                    input(ui, c, "printhost_authorization_type", "Authorization Type");
                }
                if c.get("printhost_authorization_type").and_then(|v| v.get_int().ok()) == Some(1)
                    && matches!(c.get("host_type").and_then(|v| v.get_int().ok()), Some(0 | 1))
                {
                    input(ui, c, "printhost_user", "User");
                    input(ui, c, "printhost_password", "Password");
                } else {
                    input(ui, c, "printhost_apikey", "API Key / Password");
                }
                input(ui, c, "printhost_cafile", "HTTPS CA File");
                if ui.button("Browse…").clicked() {
                    match dialog::pick("*.crt *.pem") {
                        Ok(Some(p)) => {
                            c.set("printhost_cafile", Value::String(p.to_string_lossy().into_owned())).unwrap();
                        }
                        Err(e) => self.notice = e,
                        _ => {}
                    }
                }
                ui.label(
                    "HTTPS CA file is optional. It is only needed if you use HTTPS with a self-signed certificate.",
                );
                if ui.button("OK").clicked() {
                    let address = c.string("print_host").unwrap_or_default().trim().to_owned();
                    c.set("print_host", Value::String(address.clone())).unwrap();
                    if address.is_empty() {
                        self.notice = "Enter a printer address".into();
                    } else {
                        match hosts::from_config(c, "en") {
                            Ok(_) => {
                                self.commit = true;
                            }
                            Err(e) => self.notice = e.to_string(),
                        }
                    }
                }
                if ui.button("Cancel").clicked() {
                    self.edit = false;
                }
                if search {
                    self.worker(|| {
                        let (socket, target) = hosts::bonjour::Bonjour::interface_v4(std::net::Ipv4Addr::UNSPECIFIED)
                            .map_err(|e| e.to_string())?;
                        let list =
                            hosts::bonjour::Bonjour::new("http").lookup(&socket, target).map_err(|e| e.to_string())?;
                        Ok(Reply::Found(list.iter().map(|r| r.full_address()).collect()))
                    });
                } else if test || refresh {
                    let config = self.draft.config.clone();
                    self.worker(move || {
                        let host = hosts::from_config(&config, "en").map_err(|e| e.to_string())?;
                        if refresh {
                            return host.printers().map(Reply::Ports).map_err(|e| e.to_string());
                        }
                        Ok(Reply::Test(match host.test() {
                            Ok(()) => host.test_ok_message(),
                            Err(e) => host.test_failed_message(&e),
                        }))
                    });
                }
            });
        });
        self.edit &= open;
    }
    fn draw(
        &mut self,
        ctx: &Context,
        output: Option<&job::Output>,
        revision: (u64, usize),
        process: impl FnMut(&Path, &Path) -> Result<(), String>,
    ) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    Window::new("Print Host upload").show(ctx, |ui| {
                        ui.spinner();
                    });
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                result => {
                    self.pending = None;
                    match result {
                        Ok(Ok(Reply::Test(message))) => self.notice = message,
                        Ok(Ok(Reply::Ports(list))) => {
                            if list.is_empty() {
                                self.notice = "No printers found".into();
                            }
                            self.ports = list;
                        }
                        Ok(Ok(Reply::Found(list))) => {
                            if list.is_empty() {
                                self.notice = "No printers found".into();
                            }
                            self.found = list;
                        }
                        Ok(Ok(Reply::Send(file))) => self.send = Some(file),
                        Ok(Err(e)) => self.notice = e,
                        Err(_) => self.notice = "Printer worker disconnected".into(),
                    }
                }
            }
        }
        self.physical(ctx);
        if let Some(mut send) = self.send.take() {
            let mut open = true;
            let mut action = None;
            let mut canceled = false;
            Window::new("Send G-code to printer host").open(&mut open).collapsible(false).show(ctx, |ui| {
                ui.label(self.saved.config.string("print_host").unwrap_or_default());
                ui.label("Upload to Printer Host with the following filename:");
                if let Some(a) = send.confirm {
                    ui.label(format!(
                        "Upload filename doesn't end with \"{}\". Do you wish to continue?",
                        send.suffix()
                    ));
                    ui.label(&send.name);
                    if ui.button("Yes").clicked() {
                        action = Some(a);
                    }
                    if ui.button("No").clicked() {
                        send.confirm = None;
                    }
                    return;
                }
                ui.text_edit_singleline(&mut send.name);
                ui.label("Use forward slashes ( / ) as a directory separator if needed.");
                if !send.groups.is_empty() {
                    ComboBox::from_label("Group")
                        .show_index(ui, &mut send.group, send.groups.len(), |i| &send.groups[i]);
                }
                if !send.storage.is_empty() {
                    ComboBox::from_label("Upload to storage").show_index(
                        ui,
                        &mut send.store,
                        send.storage.len(),
                        |i| &send.storage[i].name,
                    );
                }
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!send.name.trim().is_empty(), |ui| {
                        if ui.button("Upload").clicked() {
                            action = Some(Action::None);
                        }
                        if send.print && ui.button("Upload and Print").clicked() {
                            action = Some(Action::StartPrint);
                        }
                    });
                    if ui.button("Cancel").clicked() {
                        canceled = true;
                    }
                });
                if !send.name.to_lowercase().ends_with(send.suffix()) {
                    send.confirm = action.take();
                }
            });
            if let Some(a) = action {
                if let Some(out) = output.filter(|_| revision == send.revision) {
                    if let Err(e) = self.enqueue(&out.path(revision.1), &send, a, process) {
                        self.notice = e;
                    }
                } else {
                    self.notice = "Plate changed. Slice again.".into();
                }
            } else if open && !canceled {
                self.send = Some(send);
            }
        }
        for row in &mut self.jobs {
            row.poll();
            if row.file.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        Window::new("Print host upload queue").open(&mut self.queue_open).hscroll(true).vscroll(true).show(ctx, |ui| {
            Grid::new("uploads").striped(true).show(ui, |ui| {
                for label in ["ID", "Progress", "Status", "Host", "Size", "Filename", "Message"] {
                    ui.strong(label);
                }
                ui.end_row();
                for row in &mut self.jobs {
                    ui.label((row.job.id + 1).to_string());
                    ui.add(ProgressBar::new(f32::from(row.progress) / 100.).desired_width(110.).show_percentage());
                    ui.label(row.status);
                    ui.label(&row.host);
                    ui.label(format!("{} B", row.size));
                    ui.label(&row.name);
                    ui.label(&row.message);
                    if row.file.is_some() && ui.button("Cancel selected").clicked() {
                        row.job.cancel();
                        row.status = "Canceling";
                    }
                    ui.end_row();
                }
            });
        });
        if !self.notice.is_empty() {
            Window::new("Print Host").show(ctx, |ui| {
                ui.label(&self.notice);
                if ui.button("OK").clicked() {
                    self.notice.clear();
                }
            });
        }
    }
}
impl App {
    pub fn printer_ui(&mut self, ctx: &Context) {
        let p = &mut self.printers;
        if let Some(b) = &self.settings.bundle {
            let name = b.physical_printers.selected_full_name();
            if name != p.selected && !p.edit && p.send.is_none() && p.pending.is_none() {
                p.saved = name
                    .split_once(" * ")
                    .and_then(|(key, _)| b.physical_printers.printers().get(key))
                    .cloned()
                    .unwrap_or_default();
                p.selected = name;
            }
        }
        let rev = (self.editor.revision, self.editor.scene.current);
        p.draw(
            ctx,
            self.output
                .as_ref()
                .filter(|o| o.0.0 == rev.0 && o.1.contains(rev.1) && !self.preview.external())
                .map(|o| &o.1),
            rev,
            |file, name| self.plugins.process(file, name, &self.editor.scene.config),
        );
        if std::mem::take(&mut p.commit) {
            match (&self.settings.profiles.data, &mut self.settings.bundle) {
                (Some(dir), Some(b)) => {
                    let preset = b.printers.edited.as_ref().map_or("", |v| v.name.as_str());
                    if let Err(e) = p
                        .persist(dir, &mut b.physical_printers, preset)
                        .and_then(|_| self.settings.persist(&mut self.desktop))
                    {
                        p.notice = e.to_string();
                    }
                }
                (_, None) => p.notice = "Select a printer preset first".into(),
                _ => p.notice = "No application data directory".into(),
            }
        }
    }
    pub fn printer_buttons(&mut self, ui: &mut Ui) {
        if ui.button("Queue").clicked() {
            self.printers.queue_open = true;
        }
        if ui.add_enabled(self.enabled("print_plate"), Button::new("Send")).clicked() {
            self.action("print_plate", ui.ctx());
        }
        if ui
            .add_enabled(
                self.printers.pending.is_none() && self.printers.send.is_none(),
                Button::new("Physical Printer"),
            )
            .clicked()
        {
            self.printers.configure();
        }
    }
    pub fn print(&mut self) {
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
        self.printers.prepare((self.editor.revision, plate), bundle, name);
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
        } else {
            self.printers.device(ctx);
        }
    }
    pub fn queue(&mut self) {
        self.printers.queue_open = true;
    }
    pub fn can_send(&self) -> bool {
        !self.printers.edit
            && self.printers.pending.is_none()
            && self.printers.send.is_none()
            && self.enabled("export_gcode")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        time::Duration,
    };

    #[test]
    fn printer_round_trip() -> orca_presets::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut p = Printers { name: "Loopback".into(), ..Default::default() };
        p.draft.config.set("print_host", Value::String("127.0.0.1".into()))?;
        let mut printers = orca_presets::PhysicalPrinters::default();
        p.persist(dir.path(), &mut printers, "Machine")?;
        let mut fresh = orca_presets::PhysicalPrinters::default();
        let mut ctx = orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
        assert!(fresh.load(&dir.path().join("physical_printer"), &mut ctx)?.is_empty());
        let printer = &fresh.printers()["Loopback"];
        assert_eq!(printer.config.string("print_host"), Some("127.0.0.1"));
        assert!(printer.preset_names.contains("Machine"));
        p.name = "Renamed".into();
        p.persist(dir.path(), &mut fresh, "Machine")?;
        assert!(!dir.path().join("physical_printer/Loopback.json").exists());
        assert_eq!(fresh.selected_full_name(), "Renamed * Machine");
        Ok(())
    }
    #[test]
    fn send_suggests_the_finished_basename_only() {
        assert_eq!(upload_name("jobs/Bracket_PLA_9m33s.gcode", false), "Bracket_PLA_9m33s.gcode");
        assert_eq!(upload_name(r"jobs\part.2.gcode", true), "part.2.gcode.3mf");
    }

    #[test]
    fn calibration_send_uses_the_available_plain_gcode() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path());
        let c = &mut app.printers.saved.config;
        c.set("host_type", Value::Enum(2)).unwrap();
        c.set("print_host", Value::String("http://127.0.0.1:1".into())).unwrap();
        app.editor.scene.config.set("use_3mf", Value::Bool(true)).unwrap();
        for calibration in [false, true] {
            app.editor.scene.calibration =
                calibration.then(|| (orca_calibration::Mode::PressureTower, Default::default()));
            app.print();
            let reply = app.printers.pending.take().unwrap().recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            let Reply::Send(send) = reply else { panic!("expected Send dialog") };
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
        let mut p = Printers::default();
        p.configure();
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| p.physical(ctx));
        let c = &mut p.saved.config;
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
        assert_eq!(p.jobs[0].status, "Completed");
        assert_eq!(p.jobs[0].progress, 100);
        assert!(p.jobs[0].file.is_none());
    }
}
