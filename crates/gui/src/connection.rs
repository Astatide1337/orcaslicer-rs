//! PhysicalPrinterDialog.cpp, BonjourDialog.cpp and CrealityDiscoveryDialog.cpp: the connection to a printer, which is
//! a part of the printer preset.
use crate::{
    App,
    controls::{self, Modal, Tip},
    look::{self, Look},
    release_dialogs::message_box,
    save_preset::{Form, Status, check_name, save_as},
    typed::Message,
};
use eframe::egui::*;
use orca_config::{
    DynamicConfig, Value,
    defs::PRINT_CONFIG,
    enums::{AuthorizationType, ConfigEnum, PrintHostType as Host},
};
use orca_hosts::{self as hosts, HostError};
use orca_i18n::Language;
use orca_presets::Kind;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// `PhysicalPrinterDialog::check_host_key_valid`
const TEXTS: [&str; 8] = [
    "print_host",
    "print_host_webui",
    "printhost_apikey",
    "flashforge_serial_number",
    "printhost_cafile",
    "printhost_user",
    "printhost_password",
    "printhost_port",
];
/// What a print host needs to know of the printer preset.
const KEYS: [&str; 9] = [
    "host_type",
    "printhost_authorization_type",
    "printhost_ssl_ignore_revoke",
    "printer_technology",
    "printer_model",
    "gcode_flavor",
    "use_3mf",
    "bbl_use_printhost",
    "printer_agent",
];
const SIMPLYPRINT: &str = "https://simplyprint.io/panel";
const PRINTER_OS: &str = "https://cloud.3dprinteros.com";
const NO_HOST: &str = "Could not get a valid Printer Host reference";

/// The part of a printer preset that is about its connection.
pub fn settings(printer: &DynamicConfig) -> DynamicConfig {
    let mut out = DynamicConfig::default();
    for key in TEXTS {
        out.insert(key, Value::String(printer.string(key).unwrap_or_default().into()));
    }
    for key in KEYS {
        if let Some(option) = printer.get(key) {
            out.insert(key, option.value.clone());
        }
    }
    out
}

pub struct Window {
    name: String,
    ports: Vec<String>,
    work: Option<Work>,
    search: Option<Search>,
    question: Option<Question>,
}
#[derive(Clone, Copy, PartialEq)]
enum Question {
    LogOut,
    PrinterOs,
}
struct Work {
    replies: mpsc::Receiver<Reply>,
    stop: Arc<AtomicBool>,
    /// The window waits for a login in the browser.
    login: bool,
}
impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
enum Reply {
    Open(String),
    Tested(Result<String, (String, HostError)>),
    Credentials(Result<hosts::DigestCredentials, (String, HostError)>),
    Ports(Result<Vec<String>, String>),
    Found { rows: Vec<Vec<String>>, last: bool },
    Failed(String),
}
/// A list of printers in the network.
struct Search {
    host: Host,
    rows: Vec<Vec<String>>,
    picked: Option<usize>,
    done: bool,
}
type Answer<'a> = &'a dyn Fn(Reply);

impl Work {
    fn start(ctx: &Context, login: bool, run: impl FnOnce(Answer, &AtomicBool) + Send + 'static) -> Self {
        let (tx, replies) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (ctx, stopped) = (ctx.clone(), stop.clone());
        std::thread::spawn(move || {
            run(
                &|reply| {
                    let _ = tx.send(reply);
                    ctx.request_repaint();
                },
                &stopped,
            );
        });
        Self { replies, stop, login }
    }
}

fn host_type(c: &DynamicConfig) -> Host {
    c.get("host_type").and_then(|v| v.get_int().ok()).and_then(Host::from_i32).unwrap_or(Host::OctoPrint)
}
fn text<'a>(c: &'a DynamicConfig, key: &str) -> &'a str {
    c.string(key).unwrap_or_default()
}
fn set(c: &mut DynamicConfig, key: &str, text: impl Into<String>) {
    c.insert(key, Value::String(text.into()));
}

/// `PhysicalPrinterDialog::update`: every service has an address of its own.
fn fill_address(c: &mut DynamicConfig) {
    let own =
        ["https://connect.prusa3d.com", "https://app.obico.io", "https://simplyprint.io", SIMPLYPRINT, PRINTER_OS];
    if own.contains(&text(c, "print_host")) {
        set(c, "print_host", "");
    }
    let address = match host_type(c) {
        Host::PrusaConnect => own[0],
        Host::Obico => own[1],
        Host::SimplyPrint => {
            if !text(c, "print_host_webui").is_empty() {
                set(c, "print_host_webui", SIMPLYPRINT);
            }
            set(c, "print_host", SIMPLYPRINT);
            return;
        }
        Host::N3DPrinterOs => PRINTER_OS,
        _ => return,
    };
    if text(c, "print_host").is_empty() {
        set(c, "print_host", address);
    }
}
/// `PhysicalPrinterDialog::update_ports`: the page of the printer with the number in brackets.
fn obico_page(c: &DynamicConfig) -> String {
    let (host, port) = (text(c, "print_host"), text(c, "printhost_port"));
    let number = port.split('[').skip(1).find_map(|rest| {
        let digits = rest.split_once(']')?.0;
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(digits)
    });
    number.filter(|_| !host.is_empty()).map(|n| format!("{host}/printers/{n}/control")).unwrap_or_default()
}
/// The settings shown for a print host, in their order.
fn shown(c: &DynamicConfig, bambu: bool) -> Vec<&'static str> {
    let host = host_type(c);
    let digest = c.get("printhost_authorization_type").and_then(|v| v.get_int().ok())
        == Some(AuthorizationType::UserPassword.to_i32());
    let user = host == Host::UltiMaker || host == Host::PrusaLink && digest;
    let cloud = matches!(host, Host::SimplyPrint | Host::N3DPrinterOs);
    [
        ("host_type", true),
        ("print_host", true),
        ("print_host_webui", !cloud),
        ("bbl_use_print_host_webui", host == Host::SimplyPrint && bambu),
        ("printhost_authorization_type", host == Host::PrusaLink),
        ("printhost_apikey", !cloud && !user),
        ("flashforge_serial_number", host == Host::Flashforge),
        ("printhost_port", matches!(host, Host::Repetier | Host::Obico)),
        ("printhost_cafile", host != Host::UltiMaker),
        ("", true),
        ("printhost_user", user),
        ("printhost_password", user),
        ("printhost_ssl_ignore_revoke", cfg!(windows)),
    ]
    .into_iter()
    .filter_map(|(key, on)| on.then_some(key))
    .collect()
}
/// `get_test_failed_msg` in the language of the user.
fn failure(cat: &Language, message: &str, error: &HostError) -> String {
    const MARK: &str = "\u{1}";
    let (before, after) = message.split_once(MARK).unwrap_or((message, ""));
    let start = cat.tr(before.trim_end_matches(": "));
    let note = after.trim_start_matches('\n');
    let gap = &after[..after.len() - note.len()];
    let note = if note.is_empty() { "" } else { cat.tr(note) };
    format!("{start}: {}{gap}{note}", cat.tr(&error.to_string()))
}
/// The failure of a print host with a mark where the reason goes.
fn failed(host: &dyn hosts::PrintHost, error: HostError) -> (String, HostError) {
    (host.test_failed_message(&HostError::Message("\u{1}".into())), error)
}

fn button(ui: &mut Ui, left: f32, y: f32, enabled: bool, text: &str) -> bool {
    let rect = Rect::from_min_size(pos2(left, y - 13.), vec2(120., 26.));
    let enabled = enabled && ui.is_enabled();
    let r = ui.interact(
        rect,
        ui.id().with(("button", text, y as i32)),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    let (fill, ink, edge) = Look::of(ui).choice_button(enabled, false, r.hovered(), r.has_focus());
    ui.painter().rect(rect, 4., fill, Stroke::new(1., edge), StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(look::TEXT), ink);
    r.clicked()
}

enum Action {
    Save,
    Browse,
    Test,
    Generate,
    LogOut,
    Refresh,
    File,
}

impl App {
    /// The print host settings of the selected printer.
    pub fn connection_settings(&self) -> DynamicConfig {
        let edited = self.settings.bundle.as_ref().and_then(|b| b.printers.edited.as_ref());
        settings(edited.map_or(&DynamicConfig::default(), |p| &p.config))
    }
    pub(crate) fn data_folder(&self) -> Option<PathBuf> {
        self.settings.profiles.data.clone()
    }
    pub fn open_connection(&mut self) {
        let Some(p) = self.settings.bundle.as_ref().and_then(|b| b.printers.selected().ok()) else { return };
        let name = if p.vendor.is_some() {
            format!("{} - {}", p.name, self.cat.context("PresetName", "Copy"))
        } else {
            p.name.clone()
        };
        let mut config = self.connection_settings();
        fill_address(&mut config);
        self.connect(&config);
        self.connection = Some(Window { name, ports: Vec::new(), work: None, search: None, question: None });
    }
    /// The window changes the printer preset right away.
    fn connect(&mut self, config: &DynamicConfig) {
        if let Some(p) = self.settings.bundle.as_mut().and_then(|b| b.printers.edited.as_mut()) {
            for key in TEXTS.iter().chain(&KEYS[..3]) {
                if let Some(option) = config.get(key) {
                    p.config.insert(key, option.value.clone());
                }
            }
        }
    }
    pub(super) fn connection_error(&mut self, text: String) {
        self.settings.errors.push_back(crate::typed::error(&self.cat, text));
    }
    fn connection_success(&mut self, text: String) {
        let title = format!("Orca Slicer - {}", self.tr("Success!"));
        self.settings.errors.push_back(Message { title, text, logo: "info" });
    }
    pub fn connection_window(&mut self, ctx: &Context) {
        let Some(mut window) = self.connection.take() else { return };
        self.connection_replies(ctx, &mut window);
        let mut config = self.connection_settings();
        let before = config.clone();
        let mut action = None;
        let response = Modal::new(Id::new("Physical Printer")).margin(10).show(ctx, |ui| {
            controls::title(ui, self.tr("Physical Printer"));
            if window.work.as_ref().is_some_and(|w| !w.login) && window.search.is_none() {
                ui.ctx().set_cursor_icon(CursorIcon::Wait);
                ui.disable();
            }
            action = self.connection_form(ui, &mut window, &mut config);
        });
        for key in ["host_type", "printhost_port"] {
            if config.get(key).map(|v| v.serialize()) != before.get(key).map(|v| v.serialize()) {
                if key == "host_type" {
                    fill_address(&mut config);
                } else if host_type(&config) == Host::Obico {
                    let page = obico_page(&config);
                    set(&mut config, "print_host_webui", page);
                }
            }
        }
        self.connect(&config);
        let close = response.should_close() && window.search.is_none() && window.question.is_none();
        self.search_dialog(ctx, &mut window, &mut config);
        self.login_dialogs(ctx, &mut window, &config);
        match action {
            Some(Action::Save) => {
                if let Err(e) = self.finish_save(Form::named(Kind::Machine, &window.name)) {
                    self.connection_error(e.to_string());
                }
                return;
            }
            Some(Action::File) => {
                match crate::dialog::Chooser::new(self.tr("Open CA certificate file"))
                    .kind("Certificate files")
                    .pick("*.crt *.pem")
                {
                    Ok(Some(path)) => {
                        set(&mut config, "printhost_cafile", path.to_string_lossy());
                        self.connect(&config);
                    }
                    Ok(None) => {}
                    Err(e) => self.connection_error(e),
                }
            }
            Some(Action::LogOut) => window.question = Some(Question::LogOut),
            Some(action) => self.start_host_work(ctx, &mut window, &config, &action),
            None if close => return,
            None => {}
        }
        self.connection = Some(window);
    }

    fn connection_form(&self, ui: &mut Ui, window: &mut Window, c: &mut DynamicConfig) -> Option<Action> {
        const LABEL: f32 = 6.;
        const FIELD: f32 = 246.;
        let look = Look::of(ui);
        let font = FontId::proportional(look::TEXT);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let bundle = self.settings.bundle.as_ref()?;
        let hint =
            self.tr("HTTPS CA file is optional. It is only needed if you use HTTPS with a self-signed certificate.");
        let hint = ui.painter().layout_no_wrap(hint, font.clone(), look.text);
        ui.set_width((hint.size().x + 61.).max(FIELD + 144. + 4. + 120. + 4. + 120. + 28.));
        ui.add_space(1.);
        let label = save_as(&self.cat, Kind::Machine);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.), Sense::hover());
        ui.painter().text(row.min + vec2(10., 8.), Align2::LEFT_CENTER, label, font.clone(), look.text);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
        ui.painter().rect_stroke(row, 3., Stroke::new(1., look.line), StrokeKind::Inside);
        let edit = TextEdit::singleline(&mut window.name).frame(false).font(font.clone()).margin(Vec2::ZERO);
        ui.put(row.shrink2(vec2(15., 5.)), edit.vertical_align(Align::Center));
        let status = check_name(bundle, Kind::Machine, &window.name, &self.cat);
        if let Status::Warning(text) | Status::Invalid(text) = &status {
            ui.add_space(10.);
            ui.horizontal(|ui| {
                ui.add_space(10.);
                ui.colored_label(Color32::from_rgb(255, 111, 0), text);
            });
        }
        ui.add_space(29.);
        let top = ui.cursor().top();
        let left = ui.cursor().left();
        let mut y = top + 30.;
        let host = host_type(c);
        let tool = hosts::from_config(c, "en", self.data_folder().as_deref()).ok();
        let tool = tool.as_deref();
        let bambu = self.printer_kind(&self.editor.scene.config).0 || self.desktop.flag("use_printer_agents");
        let dots = |text: &str| format!("{} ...", self.tr(text));
        let mut action = None;
        for key in shown(c, bambu) {
            if key.is_empty() {
                ui.painter().galley(pos2(left + 16., y + 13. - hint.size().y / 2.), hint.clone(), look.text);
                y += 43.;
                continue;
            }
            let def = PRINT_CONFIG.get(key);
            let name = def.map_or("View print host webui in Device tab", |d| d.label);
            let tip = match def {
                Some(def) => crate::hints::text(&self.cat, "", def, None),
                None => {
                    self.tr("Replace the BambuLab's device tab with print host webui")
                        + &format!("\n\n{}: {key}", self.tr("parameter name"))
                }
            };
            let name = format!("{}:", self.cat.tr(name));
            let named = ui.painter().text(pos2(left + LABEL, y), Align2::LEFT_CENTER, name, font.clone(), look.text);
            ui.interact(named, ui.id().with((key, "name")), Sense::hover()).tip(&tip);
            let at = Rect::from_min_size(pos2(left + FIELD, (y - 13.5).round()), vec2(144., 27.));
            let fixed = host == Host::SimplyPrint && matches!(key, "print_host" | "printhost_cafile");
            let scope = UiBuilder::new().max_rect(at).id_salt(key).layout(Layout::left_to_right(Align::Center));
            let mut ui = ui.new_child(scope);
            if fixed {
                ui.disable();
            }
            let next = at.right() + 4.;
            match key {
                "host_type" | "printhost_authorization_type" => {
                    let def = def?;
                    let mut now = c.get(key).and_then(|v| v.get_int().ok()).unwrap_or_default();
                    let label = |i: usize| self.tr(def.enum_labels[i]);
                    let r =
                        look::choice(&mut ui, at.size(), 0, &label(now.max(0) as usize % def.enum_labels.len()), None);
                    controls::list(&r, |ui| {
                        for i in 0..def.enum_labels.len() {
                            controls::row_value(ui, &mut now, i as i32, label(i));
                        }
                    });
                    r.tip(tip);
                    c.insert(key, Value::Enum(now));
                }
                "printhost_ssl_ignore_revoke" => {
                    let mut on = c.bool(key) == Some(true);
                    look::check(&mut ui, &mut on).tip(tip);
                    c.insert(key, Value::Bool(on));
                }
                "bbl_use_print_host_webui" => {
                    let mut on = !text(c, "print_host_webui").is_empty();
                    if look::check(&mut ui, &mut on).tip(tip).changed() {
                        set(c, "print_host_webui", if on { SIMPLYPRINT } else { "" });
                    }
                }
                "printhost_port" => {
                    if window.ports.is_empty() {
                        ui.disable();
                    }
                    let mut now = text(c, key).to_owned();
                    let r = look::choice(&mut ui, at.size(), 0, &now, None);
                    controls::list(&r, |ui| {
                        for port in &window.ports {
                            controls::row_value(ui, &mut now, port.clone(), port);
                        }
                    });
                    r.tip(tip);
                    set(c, key, now);
                }
                _ => {
                    let mut now = text(c, key).to_owned();
                    let r = controls::field(&mut ui, &mut now, at.width());
                    if fixed {
                        ui.painter().rect_filled(at.shrink(1.), 0., look.disabled());
                        ui.painter().with_clip_rect(at.shrink(3.)).text(
                            at.left_center() + vec2(5., 0.),
                            Align2::LEFT_CENTER,
                            &now,
                            font.clone(),
                            look.soft,
                        );
                    }
                    r.tip(tip);
                    set(c, key, if key == "print_host" { now.trim() } else { &now });
                }
            }
            let ui = &mut ui;
            match key {
                "print_host" => {
                    let mut places = (0..4).map(|i| next + 124. * i as f32);
                    let mut place = || places.next().unwrap_or_default();
                    ui.reset_style();
                    if tool.is_some_and(|h| h.discovers()) && button(ui, place(), y, true, &dots("Browse")) {
                        action = Some(Action::Browse);
                    }
                    let cloud = tool.is_some_and(|h| h.is_cloud());
                    let known = tool.is_some() && !text(c, key).is_empty();
                    if button(ui, place(), y, known, &self.tr(if cloud { "Login/Test" } else { "Test" })) {
                        action = Some(Action::Test);
                    }
                    if host == Host::UltiMaker && button(ui, place(), y, true, &self.tr("Generate API Key")) {
                        action = Some(Action::Generate);
                    }
                    if tool.is_some_and(|h| h.is_logged_in()) && button(ui, place(), y, true, &self.tr("Log Out")) {
                        action = Some(Action::LogOut);
                    }
                }
                "printhost_port" if button(ui, next, y, true, &dots("Refresh")) => action = Some(Action::Refresh),
                "printhost_cafile" if button(ui, next, y, !fixed, &dots("Browse")) => action = Some(Action::File),
                _ => {}
            }
            y += if matches!(key, "print_host_webui" | "printhost_authorization_type") { 32. } else { 30. };
        }
        // The frame with the name of the group in its upper edge.
        let title = ui.painter().layout_no_wrap(self.tr("Print Host upload"), font, look.text);
        let frame = Rect::from_min_max(pos2(left, top), pos2(left + ui.available_width(), (y - 4.).round()));
        let line = Stroke::new(1., look.pick(0xC0C0C0, 0x54545B));
        ui.painter().vline(frame.left() + 0.5, (frame.top() + title.size().y / 2.)..=frame.bottom(), line);
        ui.painter().vline(frame.right() - 0.5, frame.y_range(), line);
        ui.painter().hline(frame.x_range(), frame.bottom() - 0.5, line);
        ui.painter().hline((frame.left() + title.size().x)..=frame.right(), frame.top() + 0.5, line);
        ui.painter().galley(pos2(frame.left() + 1., frame.top() - title.size().y / 2.), title, look.text);
        ui.allocate_rect(Rect::from_min_max(pos2(left, top), frame.max), Sense::hover());
        let valid = !matches!(status, Status::Invalid(_));
        controls::answers(ui, |ui| {
            if controls::main(ui, valid, self.tr("OK")).clicked() {
                action = Some(Action::Save);
            }
        });
        action
    }

    fn start_host_work(&mut self, ctx: &Context, window: &mut Window, c: &DynamicConfig, action: &Action) {
        let kind = host_type(c);
        if matches!(action, Action::Browse) {
            self.start_search(ctx, window, kind);
            return;
        }
        let Ok(host) = hosts::from_config(c, "en", self.data_folder().as_deref()) else {
            return self.connection_error(self.tr(NO_HOST));
        };
        window.work = Some(match action {
            Action::Refresh => Work::start(ctx, false, move |send, _| {
                send(Reply::Ports(host.printers().map_err(|e| e.to_string())));
            }),
            Action::Generate => {
                let maker = hosts::UltiMaker {
                    connection: hosts::connection(c),
                    credentials: hosts::DigestCredentials { username: String::new(), password: String::new() },
                };
                Work::start(ctx, false, move |send, _| {
                    send(Reply::Credentials(maker.request_credentials().map_err(|e| failed(&*host, e))));
                })
            }
            _ => Work::start(ctx, false, move |send, _| {
                send(Reply::Tested(host.test().map(|()| host.test_ok_message()).map_err(|e| failed(&*host, e))));
            }),
        });
    }
    fn start_login(&mut self, ctx: &Context, window: &mut Window, c: &DynamicConfig) {
        let Ok(host) = hosts::from_config(c, "en", self.data_folder().as_deref()) else {
            return self.connection_error(self.tr(NO_HOST));
        };
        window.work = Some(Work::start(ctx, true, move |send, stop| {
            let open = &mut |url: &str| send(Reply::Open(url.into()));
            let result = host.login(open, &mut || stop.load(Ordering::Relaxed));
            send(Reply::Tested(result.map(|()| host.test_ok_message()).map_err(|e| failed(&*host, e))));
        }));
    }
    fn start_search(&mut self, ctx: &Context, window: &mut Window, host: Host) {
        window.search = Some(Search { host, rows: Vec::new(), picked: None, done: false });
        window.work = Some(Work::start(ctx, false, move |send, stop| match host {
            Host::CrealityPrint => {
                let rows = hosts::discovery::creality().into_iter().map(|h| vec![h.model, h.hostname, h.ip]);
                send(Reply::Found { rows: rows.collect(), last: true });
            }
            Host::Flashforge => match hosts::discovery::flashforge() {
                Ok(found) if found.is_empty() => {
                    send(Reply::Failed("No Flashforge printers were discovered on the local network.".into()));
                }
                Ok(found) => {
                    let row =
                        |p: hosts::FlashforgeDiscoveredPrinter| vec![p.name, p.ip_address.to_string(), p.serial_number];
                    send(Reply::Found { rows: found.into_iter().map(row).collect(), last: true });
                }
                Err(e) => send(Reply::Failed(e.to_string())),
            },
            _ => hosts::discovery::octoprint(&mut |found, last| {
                let row = |r: &hosts::bonjour::BonjourReply| {
                    let version = r.txt.get("version").cloned().unwrap_or_default();
                    vec![r.full_address(), r.hostname.clone(), r.service_name.clone(), version]
                };
                send(Reply::Found { rows: found.iter().map(row).collect(), last });
                !stop.load(Ordering::Relaxed)
            }),
        }));
    }
    fn connection_replies(&mut self, ctx: &Context, window: &mut Window) {
        while let Some(work) = &window.work {
            let reply = match work.replies.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    window.work = None;
                    return;
                }
            };
            let login = work.login;
            match reply {
                Reply::Open(url) => ctx.open_url(OpenUrl::new_tab(url)),
                Reply::Tested(Ok(text)) => {
                    let text = match text.split_once(" Logged in as user: ") {
                        Some((text, user)) => {
                            let user = self.tr("Logged in as user: %1%").replace("%1%", user);
                            format!("{} {user}", self.cat.tr(text))
                        }
                        None => self.tr(&text),
                    };
                    self.connection_success(text);
                }
                Reply::Tested(Err((message, error))) => {
                    let config = self.connection_settings();
                    match host_type(&config) {
                        Host::SimplyPrint if !login => {
                            self.start_login(ctx, window, &config);
                            return;
                        }
                        Host::N3DPrinterOs if !login => window.question = Some(Question::PrinterOs),
                        _ => self.connection_error(failure(&self.cat, &message, &error)),
                    }
                }
                Reply::Credentials(result) => {
                    let error = match result {
                        Ok(keys) => {
                            let text = format!("Username: {}\nPassword: {}", keys.username, keys.password);
                            let mut config = self.connection_settings();
                            set(&mut config, "printhost_user", keys.username);
                            set(&mut config, "printhost_password", keys.password);
                            self.connect(&config);
                            let note = "API Key created. Go to the physical printer and hit \"authorize\" on the screen, then run \"Test\" again.";
                            let title = format!("Orca Slicer - {}", self.tr("API Key created."));
                            let text = format!("{}\n{text}", self.tr(note));
                            self.settings.errors.push_back(Message { title, text, logo: "info" });
                            continue;
                        }
                        Err((message, error)) => failure(&self.cat, &message, &error),
                    };
                    self.connection_error(error);
                }
                Reply::Ports(Ok(ports)) => window.ports = ports,
                Reply::Ports(Err(error)) => {
                    window.ports.clear();
                    let text = self.tr("Connection to printers connected via the print host failed.");
                    self.connection_error(format!("{text}\n\n{error}"));
                }
                Reply::Found { rows, last } => {
                    if let Some(search) = &mut window.search {
                        let picked = search.picked.and_then(|i| search.rows.get(i)).cloned();
                        search.picked = picked.and_then(|row| rows.iter().position(|r| *r == row));
                        if search.host == Host::CrealityPrint && !rows.is_empty() {
                            search.picked = Some(0);
                        }
                        (search.rows, search.done) = (rows, last);
                    }
                }
                Reply::Failed(error) => {
                    window.search = None;
                    self.connection_error(self.tr(&error));
                }
            }
        }
    }

    fn login_dialogs(&mut self, ctx: &Context, window: &mut Window, config: &DynamicConfig) {
        if window.work.as_ref().is_some_and(|w| w.login) {
            let mut cancel = false;
            let response = Modal::new(Id::new("Login")).show(ctx, |ui| {
                controls::title(ui, self.tr("Login"));
                ui.set_width(500.);
                ui.label(self.tr("Authorizing..."));
                controls::answers(ui, |ui| cancel = controls::other(ui, true, self.tr("Cancel")).clicked());
            });
            if cancel || response.should_close() {
                window.work = None;
            }
        }
        let Some(question) = window.question else { return };
        let (title, text, icon) = match question {
            Question::LogOut => {
                let title = self.tr("%s info").replace("%s", "Orca Slicer");
                (title, "Are you sure to log out?", "question")
            }
            Question::PrinterOs => {
                (self.tr("Proceed"), "Valid session not detected. Proceed with login to 3DPrinterOS?", "info")
            }
        };
        let (yes, no, logo) = (self.tr("Yes"), self.tr("No"), self.icon(icon));
        let Some(answer) = message_box(ctx, "print host question", (&title, &self.tr(text)), logo, &[&yes, &no]) else {
            return;
        };
        window.question = None;
        match question {
            Question::LogOut if answer == 0 => {
                if let Ok(host) = hosts::from_config(config, "en", self.data_folder().as_deref()) {
                    host.log_out();
                }
            }
            Question::PrinterOs if answer == 0 => self.start_login(ctx, window, config),
            Question::PrinterOs => self.connection_error(format!("{}: \n\n", self.tr("Error session check"))),
            Question::LogOut => {}
        }
    }

    /// The list of the printers found.
    fn search_dialog(&mut self, ctx: &Context, window: &mut Window, config: &mut DynamicConfig) {
        let Some(mut search) = window.search.take() else { return };
        let creality = search.host == Host::CrealityPrint;
        let mut answer = None;
        let mut again = false;
        let response = Modal::new(Id::new("printer search")).margin(12).show(ctx, |ui| {
            let (title, status) = self.search_texts(&search, ui.input(|i| i.time));
            controls::title(ui, title);
            let headers: Vec<(String, f32)> = match search.host {
                Host::CrealityPrint => vec![
                    (self.cat.context("Printer model", "Model").to_owned(), 96.),
                    (self.tr("Hostname"), 168.),
                    (self.tr("IP"), 336.),
                ],
                Host::Flashforge => Vec::new(),
                _ => vec![
                    (self.tr("Address"), 240.),
                    (self.tr("Hostname"), 120.),
                    (self.tr("Service name"), 240.),
                    (self.tr("OctoPrint version"), 360.),
                ],
            };
            let size = match search.host {
                Host::CrealityPrint => vec2(600., 216.),
                Host::Flashforge => vec2(420., 200.),
                _ => vec2(960., 360.),
            };
            ui.set_width(size.x.min(ui.ctx().content_rect().width() - 40.));
            ui.label(status);
            ui.add_space(6.);
            if table(ui, size.y, &headers, &search.rows, &mut search.picked) {
                answer = Some(true);
            }
            controls::answers(ui, |ui| {
                if creality {
                    again = controls::other(ui, search.done, self.tr("Scan")).clicked();
                }
                let use_it = self.tr(if creality { "Use Selected" } else { "OK" });
                if controls::main(ui, !creality || search.picked.is_some(), use_it).clicked() {
                    answer = Some(true);
                }
                if controls::other(ui, true, self.tr("Cancel")).clicked() {
                    answer = Some(false);
                }
            });
        });
        if !search.done {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        if again {
            return self.start_search(ctx, window, search.host);
        }
        match answer.or(response.should_close().then_some(false)) {
            None => window.search = Some(search),
            Some(used) => {
                window.work = None;
                if let Some(row) = search.picked.filter(|_| used).and_then(|i| search.rows.get(i)) {
                    let address = match search.host {
                        Host::CrealityPrint => format!("http://{}", row[2]),
                        Host::Flashforge => {
                            set(config, "flashforge_serial_number", &*row[2]);
                            row[1].clone()
                        }
                        _ => row[0].clone(),
                    };
                    set(config, "print_host", address);
                    self.connect(config);
                }
            }
        }
    }
    fn search_texts(&self, search: &Search, time: f64) -> (String, String) {
        match (search.host, search.done, search.rows.len()) {
            (Host::CrealityPrint, done, n) => {
                let status = match (done, n) {
                    (false, _) => self.tr("Scanning the LAN for K-series printers... this takes a few seconds."),
                    (_, 0) => self.tr("No K-series printers found. Make sure the printer is on the same network and not blocked by Wi-Fi client isolation, then click Scan again."),
                    _ => {
                        let one = "Found %zu Creality printer. Select it and click Use Selected.";
                        let many = "Found %zu Creality printers. Select one and click Use Selected.";
                        self.cat.plural(one, many, n as u32).replace("%zu", &n.to_string())
                    }
                };
                (self.tr("Detect Creality K-series printer"), status)
            }
            (Host::Flashforge, ..) => (self.tr("Discovered Printers"), self.tr("Select a Flashforge printer")),
            (_, done, _) => {
                let search = self.tr("Searching for devices");
                let status = if done {
                    format!("{search}: {}.", self.tr("Finished"))
                } else {
                    search + &".".repeat(time as usize % 3 + 1)
                };
                (self.tr("Network lookup"), status)
            }
        }
    }
}

/// `wxListView`: whether a row was clicked twice.
fn table(
    ui: &mut Ui,
    height: f32,
    headers: &[(String, f32)],
    rows: &[Vec<String>],
    picked: &mut Option<usize>,
) -> bool {
    let look = Look::of(ui);
    let font = FontId::proportional(look::TEXT);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect(area, 0., look.panel, Stroke::new(1., look.line), StrokeKind::Inside);
    let mut lefts = vec![];
    let mut left = area.left() + 6.;
    for (_, width) in headers {
        lefts.push(left);
        left += width;
    }
    let mut inner = area.shrink(1.);
    if !headers.is_empty() {
        for ((name, _), x) in headers.iter().zip(&lefts) {
            ui.painter().text(pos2(*x, inner.top() + 13.), Align2::LEFT_CENTER, name, font.clone(), look.text);
        }
        inner.min.y += 26.;
        ui.painter().hline(inner.x_range(), inner.top(), Stroke::new(1., look.line));
    }
    let mut twice = false;
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inner));
    ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        for (i, row) in rows.iter().enumerate() {
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::click());
            if *picked == Some(i) {
                ui.painter().rect_filled(rect, 0., look.table_selection());
            }
            // A list without columns has everything in one text.
            let whole = lefts.is_empty().then(|| format!("{} ({}) [{}]", row[0], row[1], row[2]));
            let cells: Vec<(f32, &str)> = match &whole {
                Some(text) => vec![(rect.left() + 6., text)],
                None => lefts.iter().copied().zip(row.iter().map(String::as_str)).collect(),
            };
            for (x, cell) in cells {
                ui.painter().text(pos2(x, rect.center().y), Align2::LEFT_CENTER, cell, font.clone(), look.text);
            }
            r.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, true, *picked == Some(i), row.join(" "))
            });
            if r.clicked() {
                *picked = Some(i);
            }
            twice |= r.double_clicked();
        }
    });
    twice
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(host: Host) -> DynamicConfig {
        let mut c = settings(&DynamicConfig::default());
        c.insert("host_type", Value::Enum(host.to_i32()));
        c
    }
    #[test]
    fn services_bring_their_address_and_take_it_along() {
        let mut c = with(Host::PrusaConnect);
        fill_address(&mut c);
        assert_eq!(text(&c, "print_host"), "https://connect.prusa3d.com");
        for (host, address) in [
            (Host::Obico, "https://app.obico.io"),
            (Host::SimplyPrint, SIMPLYPRINT),
            (Host::N3DPrinterOs, PRINTER_OS),
            (Host::OctoPrint, ""),
        ] {
            c.insert("host_type", Value::Enum(host.to_i32()));
            fill_address(&mut c);
            assert_eq!(text(&c, "print_host"), address);
        }
        set(&mut c, "print_host", "192.168.1.9");
        c.insert("host_type", Value::Enum(Host::Obico.to_i32()));
        fill_address(&mut c);
        assert_eq!(text(&c, "print_host"), "192.168.1.9");
    }
    #[test]
    fn a_printer_of_obico_has_a_page() {
        let mut c = with(Host::Obico);
        set(&mut c, "print_host", "https://app.obico.io");
        for (port, page) in
            [("Desk [x] [42]", "https://app.obico.io/printers/42/control"), ("Desk", ""), ("Desk []", "")]
        {
            set(&mut c, "printhost_port", port);
            assert_eq!(obico_page(&c), page);
        }
    }
    #[test]
    fn each_host_shows_its_own_settings() {
        let has = |host, key| shown(&with(host), false).contains(&key);
        assert!(has(Host::PrusaLink, "printhost_authorization_type") && has(Host::PrusaLink, "printhost_apikey"));
        assert!(!has(Host::PrusaLink, "printhost_user") && has(Host::UltiMaker, "printhost_user"));
        assert!(!has(Host::UltiMaker, "printhost_apikey") && !has(Host::UltiMaker, "printhost_cafile"));
        assert!(has(Host::Repetier, "printhost_port") && !has(Host::OctoPrint, "printhost_port"));
        assert!(has(Host::Flashforge, "flashforge_serial_number") && !has(Host::SimplyPrint, "printhost_apikey"));
        let mut digest = with(Host::PrusaLink);
        digest.insert("printhost_authorization_type", Value::Enum(AuthorizationType::UserPassword.to_i32()));
        assert!(!shown(&digest, false).contains(&"printhost_apikey"));
    }
    #[test]
    fn failures_keep_the_reason_and_the_note() {
        let cat = Language::load(std::path::Path::new("/"), "en").unwrap();
        let mut c = with(Host::OctoPrint);
        set(&mut c, "print_host", "printer");
        let host = hosts::from_config(&c, "en", None).unwrap();
        let (message, error) = failed(&*host, HostError::Message("no answer".into()));
        assert_eq!(failure(&cat, &message, &error), host.test_failed_message(&error));
    }
}
