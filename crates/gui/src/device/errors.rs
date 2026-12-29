//! DeviceErrorDialog.cpp: what a printer reports, and the buttons the error catalog offers for it.
use super::{controls::Page, *};
use orca_device::{ErrorActions, MachineStatus, Reply};
use serde_json::Value;

const UNKNOWN: &str = "Unknown error.";
const REMOVE_CLOSE: i32 = 39;
const LIVE_VIEW: i32 = 13;
const RETRY: i32 = 10002;
const CONFIRM: i32 = 10004;
/// Older codes without catalog actions.
const RETRYABLE: [u32; 8] =
    [0x0701_8004, 0x0701_8005, 0x0701_8007, 0x0701_8012, 0x0702_8012, 0x0703_8012, 0x07FF_8012, 0x07FF_8013];
const SHOW_CAMERA: [u32; 3] = [0x0300_8003, 0x0300_8002, 0x0300_800A];

fn label(button: i32) -> Option<&'static str> {
    Some(match button {
        2 => "Resume Printing",
        3 => "Resume (defects acceptable)",
        4 => "Resume (problem solved)",
        5 => "Stop Printing",
        6 => "Check Assistant",
        7 => "Filament Extruded, Continue",
        8 => "Not Extruded Yet, Retry",
        9 => "Finished, Continue",
        10 => "Load",
        11 | 49 => "OK",
        12 => "Filament Loaded, Resume",
        LIVE_VIEW => "View Liveview",
        23 => "No Reminder Next Time",
        24 => "Recheck",
        25 => "Ignore. Don't Remind Next Time",
        27 => "Ignore this and Resume",
        28 => "Problem Solved and Resume",
        29 => "Got it, Turn off the Fire Alarm.",
        34 => "Retry (problem solved)",
        35 => "Stop Drying",
        37 => "Cancel",
        41 => "Proceed",
        51 => "Abort",
        54 => "Disable Purification for This Print",
        57 => "Don't Remind Me",
        RETRY => "Retry",
        CONFIRM => "Confirm",
        _ => return None,
    })
}
fn level(code: i32) -> &'static str {
    match (code & 0xF000) >> 12 {
        0x4 => "Error",
        0x8 => "Warning",
        0xC => "Info",
        _ => "Unknown",
    }
}
/// AppConfig::get_language_code and HMSQuery::hms_language_code. The original asks for `zh` when the
/// language is Traditional Chinese and downloads that catalog. Ours is the packaged one.
pub(super) fn locale(language: &str) -> String {
    let code = match language {
        "zh_CN" => "zh-cn",
        "zh_TW" => "zh-tw",
        _ => language.get(..2).unwrap_or(language),
    };
    match code {
        "" | "uk" | "cs" | "ru" | "tr" | "pt" | "ko" => "en".into(),
        _ => code.to_ascii_lowercase(),
    }
}

struct Dialog {
    code: i32,
    text: String,
    stamp: String,
    buttons: Vec<i32>,
    image: Option<PathBuf>,
    texture: Option<TextureHandle>,
    /// The command a printer refused.
    action: Value,
}
impl Dialog {
    /// Codes with an empty text are internal and stay hidden.
    fn new(code: i32, action: Value, errors: &Errors) -> Option<Self> {
        let text = match errors.catalog.print_error(&errors.locale, code) {
            Some("") => return None,
            Some(text) => text.to_owned(),
            None => UNKNOWN.into(),
        };
        let (mut buttons, mut image) = (vec![RETRY, CONFIRM], None);
        if !RETRYABLE.contains(&(code as u32)) {
            let (ids, picture) = errors.actions.get(code);
            buttons = ids.to_vec();
            if SHOW_CAMERA.contains(&(code as u32)) {
                buttons.push(LIVE_VIEW);
            }
            // The catalog names plain files. Anything else is an address or not ours to open.
            image = Path::new(picture)
                .file_name()
                .filter(|name| *name == picture)
                .and_then(|name| errors.folders.iter().map(|f| f.join("local_image").join(name)).find(|p| p.is_file()));
        }
        let stamp = chrono::Local::now().format("%H%M%d");
        let stamp = format!("[{:04X}-{:04X} {stamp}]", code as u32 >> 16, code as u32 & 0xFFFF);
        Some(Self { code, text, stamp, buttons, image, texture: None, action })
    }
    /// The button that was pressed, or `None` in the pair when the window was closed.
    fn show(&mut self, ctx: &Context, cat: &Language, id: Id) -> Option<Option<i32>> {
        if let Some(path) = self.image.take() {
            self.texture = std::fs::read(path).ok().and_then(|bytes| image::load_from_memory(&bytes).ok()).map(|im| {
                let im = im.resize_exact(640, 360, image::imageops::FilterType::Lanczos3).into_rgba8();
                let pixels = ColorImage::from_rgba_unmultiplied([640, 360], im.as_raw());
                ctx.load_texture("printer error", pixels, TextureOptions::LINEAR)
            });
        }
        let mut open = true;
        let mut window = Window::new(cat.tr(level(self.code)))
            .id(id)
            .collapsible(false)
            .resizable(false)
            .default_pos(ctx.content_rect().center() - vec2(180., 220.));
        if !self.buttons.contains(&REMOVE_CLOSE) {
            window = window.open(&mut open);
        }
        let mut pressed = None;
        window.show(ctx, |ui| {
            ui.set_width(330.);
            ui.vertical_centered(|ui| {
                ScrollArea::vertical().max_height(340.).show(ui, |ui| {
                    if let Some(texture) = &self.texture {
                        ui.image((texture.id(), vec2(320., 180.)));
                        ui.add_space(10.);
                    }
                    ui.label(&self.text);
                    ui.add_space(5.);
                    ui.weak(&self.stamp);
                });
                ui.add_space(5.);
                for (i, &button) in self.buttons.iter().enumerate() {
                    if let Some(text) = label(button)
                        && !self.buttons[..i].contains(&button)
                        && ui.add_sized([300., 30.], Button::new(cat.tr(text))).clicked()
                    {
                        pressed = Some(button);
                    }
                }
            });
        });
        if pressed.is_some() || !open { Some(pressed) } else { None }
    }
}

/// What pressing a button leads to.
#[derive(Default)]
pub(super) struct Outcome {
    pub command: Option<Command>,
    pub page: Option<Page>,
}
#[derive(Default)]
pub(super) struct Errors {
    pub catalog: ErrorCatalog,
    pub locale: String,
    actions: ErrorActions,
    /// Catalogs in the data directory are newer than the packaged ones.
    folders: Vec<PathBuf>,
    /// The error of the running print, and the one it was last opened for.
    print: Option<Dialog>,
    last: i32,
    /// Shown below the print progress until it is cleared.
    pub task: String,
    commands: Vec<Dialog>,
    notices: Vec<String>,
}
impl Errors {
    pub fn load(&mut self, language: &str, folders: Vec<PathBuf>, model: &str) {
        let locale = locale(language);
        if self.locale == locale {
            return;
        }
        let read = |name: &str| folders.iter().find_map(|f| std::fs::read_to_string(f.join(name)).ok());
        self.catalog = ErrorCatalog::default();
        if let Some(text) = read(&format!("hms_{locale}_{model}.json")) {
            let _ = self.catalog.extend(&text);
        }
        self.actions = folders.iter().find_map(|f| ErrorActions::load(f, model)).unwrap_or_default();
        (self.locale, self.folders) = (locale, folders);
    }
    /// StatusPanel::update_error_message.
    pub fn observe(&mut self, status: &MachineStatus) {
        let code = status.print_error;
        if code <= 0 {
            self.task.clear();
        } else if code != self.last {
            self.print = Dialog::new(code, Value::Null, self);
            if let Some(dialog) = &self.print {
                self.task.clone_from(&dialog.text);
            }
        }
        self.last = code;
    }
    pub fn receive(&mut self, replies: Vec<Reply>, cat: &Language) {
        for reply in replies {
            match reply {
                Reply::Error { code, action } => self.commands.extend(Dialog::new(code, action, self)),
                Reply::Notice(text, value) => {
                    let value = value.map(|v| v.to_string()).unwrap_or_default();
                    self.notices.push(cat.tr(text).replace("%d", &value));
                }
            }
        }
    }
    pub fn show(&mut self, ctx: &Context, cat: &Language, status: &MachineStatus) -> Option<Outcome> {
        if let Some(text) = self.notices.first() {
            let answer = Modal::new(Id::new("printer notice")).show(ctx, |ui| {
                ui.set_width(380.);
                ui.label(text);
                ui.button(cat.tr("OK")).clicked()
            });
            if answer.inner || answer.should_close() {
                self.notices.remove(0);
            }
        }
        let found = self
            .print
            .iter_mut()
            .chain(&mut self.commands)
            .enumerate()
            .find_map(|(i, dialog)| Some((i, dialog.show(ctx, cat, Id::new(("printer error", i)))?)));
        let (i, pressed) = found?;
        let index = i.checked_sub(usize::from(self.print.is_some()));
        let dialog = match index {
            None => self.print.as_ref()?,
            Some(i) => &self.commands[i],
        };
        let outcome = match pressed {
            Some(button) => self.press(button, dialog, cat, status),
            None => (Outcome { command: Some(Command::CloseErrorDialog(status.print_error)), page: None }, None),
        };
        // Retrying an extrusion keeps the question open.
        if pressed != Some(8) {
            match index {
                None => self.print = None,
                Some(i) => drop(self.commands.remove(i)),
            }
        }
        self.notices.extend(outcome.1);
        Some(outcome.0)
    }
    fn press(&self, button: i32, dialog: &Dialog, cat: &Language, status: &MachineStatus) -> (Outcome, Option<String>) {
        let text = |key| match status.job.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        let code = dialog.code;
        let answer = |action| Command::AnswerError { action, code, job_id: text("job_id") };
        let command = match button {
            2 | 3 | 4 | 12 | 28 => Some(answer("resume")),
            5 => Some(answer("stop")),
            25 | 27 => Some(answer("ignore")),
            23 => Some(Command::IgnoreIdleError(code)),
            7 => Some(Command::AmsControl("done")),
            8 | 9 | 34 | RETRY => Some(Command::AmsControl("resume")),
            51 => Some(Command::AmsControl("abort")),
            11 | CONFIRM => Some(Command::ClearPrintError { subtask_id: text("subtask_id"), code }),
            24 => Some(Command::RefreshNozzle),
            29 => Some(Command::StopBuzzer),
            35 => Some(Command::StopAmsDrying),
            41 => Command::proceed(dialog.action.clone()),
            54 => Some(Command::DisablePurification),
            57 => Command::dont_remind(&dialog.action),
            _ => None,
        };
        // Laser and cutting jobs may only go on at the printer.
        let resumes = matches!(
            command,
            Some(
                Command::AnswerError { action: "resume" | "ignore", .. }
                    | Command::IgnoreIdleError(_)
                    | Command::AmsControl("resume")
            )
        );
        if resumes && status.job_state > 1 {
            let text =
                "To ensure your safety, certain processing tasks (such as laser) can only be resumed on printer.";
            return (Outcome::default(), Some(cat.tr(text).into()));
        }
        let page = match button {
            6 => Some(Page::Assistant),
            LIVE_VIEW | 49 => Some(Page::Status),
            _ => None,
        };
        (Outcome { command, page }, None)
    }
}

#[test]
fn error_dialog_follows_the_catalog() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("local_image")).unwrap();
    std::fs::write(dir.path().join("local_image/a.png"), []).unwrap();
    let texts = serde_json::json!({"data":{"device_error":{"de":[
        {"ecode":"0300800A","intro":"Fehler"},{"ecode":"05004001","intro":""}]}}});
    std::fs::write(dir.path().join("hms_de_093.json"), texts.to_string()).unwrap();
    let actions = serde_json::json!({"data":[
        {"ecode":"0300800A","device":"093","actions":[2,6,2,99],"image":"a.png"},
        {"ecode":"03008003","device":"default","actions":[39],"image":"../a.png"}]});
    std::fs::write(dir.path().join("hms_action_093.json"), actions.to_string()).unwrap();
    let mut errors = Errors::default();
    errors.load("de_DE", vec![dir.path().join("missing"), dir.path().into()], "093");
    let mut status = MachineStatus::default();
    status.print_error = 0x0300_800A;
    errors.observe(&status);
    let dialog = errors.print.as_ref().unwrap();
    assert_eq!((dialog.text.as_str(), dialog.buttons.as_slice()), ("Fehler", &[2, 6, 2, 99, LIVE_VIEW][..]));
    assert!(dialog.image.is_some() && dialog.stamp.starts_with("[0300-800A "));
    assert_eq!(errors.task, "Fehler");
    // Cleared by the user, it stays away until the code changes.
    errors.print = None;
    errors.observe(&status);
    assert!(errors.print.is_none());
    let unknown = Dialog::new(0x0300_8003, Value::Null, &errors).unwrap();
    assert_eq!((unknown.text.as_str(), unknown.image.is_none()), (UNKNOWN, true));
    assert!(Dialog::new(0x0500_4001, Value::Null, &errors).is_none());
    assert_eq!(Dialog::new(0x0701_8004, Value::Null, &errors).unwrap().buttons, [RETRY, CONFIRM]);

    let cat = Language::load(Path::new("."), "en").unwrap();
    status.job.insert("job_id".into(), 42.into());
    let send = |button, status: &MachineStatus| {
        let (outcome, notice) = errors.press(button, &unknown, &cat, status);
        (outcome.command.map(|c| c.message(20001).0), notice.is_some())
    };
    let resume = serde_json::json!({"print":{"command":"resume","err":"50364419","param":"reserve","job_id":"42","sequence_id":"20001"}});
    assert_eq!(send(2, &status), (Some(resume), false));
    assert_eq!(send(37, &status), (None, false));
    status.job_state = 2;
    assert_eq!(send(2, &status), (None, true));
    assert!(send(5, &status).0.is_some());
    assert_eq!([locale("zh_CN"), locale("pt_BR"), locale("fr_FR"), locale("")], ["zh-cn", "en", "fr", "en"]);
}
