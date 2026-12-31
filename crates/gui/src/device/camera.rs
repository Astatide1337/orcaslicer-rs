//! CameraPopup.cpp, and the camera of the user's own that takes the place of the printer's picture.
use super::*;
use orca_device::MachineStatus;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// The section of the program settings.
pub(crate) const SECTION: &str = "camera";
const LARGEST_FRAME: usize = 16 << 20;
const NO_STORAGE: &str = "Can't start this without storage.";
const SOURCE_TIP: &str = "URL of an MJPEG stream or of a web page that shows the camera, for example \
    http://192.168.1.10:8080/?action=stream";

#[derive(Default)]
pub(super) struct Camera {
    url: Option<String>,
    source: Option<Source>,
    /// The printer's own picture is shown although another source is set.
    own: bool,
    no_storage: bool,
    seen: bool,
}

/// What the user saved, as `custom_source_url` reads it.
fn saved(camera: &Value) -> Option<String> {
    let url = camera["custom_source"].as_str().map(str::trim).filter(|u| !u.is_empty())?;
    (camera["enable_custom_source"] == "true" || camera["enable_custom_source"] == true)
        .then(|| if url.contains("://") { url.into() } else { format!("http://{url}") })
}

struct Source {
    url: String,
    frames: mpsc::Receiver<Result<Vec<u8>, String>>,
    stop: Arc<AtomicBool>,
    error: Option<String>,
}
impl Drop for Source {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Source {
    fn open(url: String) -> Self {
        // One picture waits at most: a slow window drops behind instead of filling the memory.
        let (tx, frames) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let (address, stopped) = (url.clone(), stop.clone());
        std::thread::spawn(move || {
            let result = stream(&address, |frame| tx.send(Ok(frame)).is_ok() && !stopped.load(Ordering::Relaxed));
            if let Err(e) = result {
                let _ = tx.send(Err(e));
            }
        });
        Self { url, frames, stop, error: None }
    }
}

/// Reads a picture or the pictures of an MJPEG stream until `keep` says stop.
fn stream(url: &str, keep: impl FnMut(Vec<u8>) -> bool) -> Result<(), String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(10))
        .timeout_read(std::time::Duration::from_secs(20))
        .build();
    let reply = agent.get(url).call().map_err(|e| e.to_string())?;
    let kind = reply.header("Content-Type").unwrap_or_default().to_owned();
    parts(&kind, reply.into_reader(), keep)
}

fn parts(kind: &str, body: impl Read, mut keep: impl FnMut(Vec<u8>) -> bool) -> Result<(), String> {
    let mut body = BufReader::new(body);
    if kind.starts_with("image/") {
        let mut frame = vec![];
        body.take(LARGEST_FRAME as u64).read_to_end(&mut frame).map_err(|e| e.to_string())?;
        keep(frame);
        return Ok(());
    }
    if !kind.starts_with("multipart/") {
        return Err("Not a camera stream".into());
    }
    let mut frame = vec![];
    // Parts begin and end with the marks of a JPEG file. The lengths in the headers are optional and often wrong.
    loop {
        let found = body.read_until(0xd8, &mut frame).map_err(|e| e.to_string())?;
        if found == 0 {
            return Ok(());
        }
        if !frame.ends_with(&[0xff, 0xd8]) {
            frame.drain(..frame.len() - 1);
            continue;
        }
        frame.clear();
        frame.extend([0xff, 0xd8]);
        while !frame.ends_with(&[0xff, 0xd9]) {
            let part = (&mut body).take(LARGEST_FRAME as u64).read_until(0xd9, &mut frame);
            if part.map_err(|e| e.to_string())? == 0 {
                return Ok(());
            }
            if frame.len() > LARGEST_FRAME {
                return Err("Picture too large".into());
            }
        }
        if !keep(std::mem::take(&mut frame)) {
            return Ok(());
        }
    }
}

impl Camera {
    /// The buttons beside the title.
    pub fn menu(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        s: &MachineStatus,
        caps: &Value,
        settings: &mut Value,
        cmd: &mut Option<Command>,
    ) {
        if saved(settings).is_some() && ui.button("⇄").tip(cat.tr("Switch Camera View")).clicked() {
            self.own = !self.own;
        }
        let close = PopupCloseBehavior::CloseOnClickOutside;
        let button = Button::new("⚙");
        containers::menu::MenuButton::from_button(button)
            .config(containers::menu::MenuConfig::new().close_behavior(close))
            .ui(ui, |ui| {
                ui.set_width(300.);
                let camera = &s.camera_state;
                let mut recording = camera.recording;
                if crate::controls::tick(ui, &mut recording, cat.tr("Auto-record Monitoring")).clicked() {
                    if s.storage.has_sdcard {
                        *cmd = Some(Command::CameraRecord(recording));
                    } else {
                        self.no_storage = true;
                    }
                }
                let resolutions: Vec<_> =
                    ["720p", "1080p"].into_iter().filter(|r| camera.resolutions.iter().any(|v| v == r)).collect();
                if camera.resolutions.len() > 1 && caps["support_1080dpi"] == true {
                    ui.strong(cat.tr("Resolution"));
                    for r in resolutions {
                        let choice = RadioButton::new(camera.resolution == r, r);
                        if ui.add_enabled(camera.present, choice).clicked() {
                            *cmd = Some(Command::CameraResolution(r.into()));
                        }
                    }
                }
                self.source(ui, cat, settings);
            });
        if self.no_storage {
            let response = Modal::new("camera storage".into()).show(ui.ctx(), |ui| {
                crate::controls::title(ui, cat.tr("Warning"));
                ui.label(cat.tr(NO_STORAGE));
                if ui.button(cat.tr("Confirm")).clicked() {
                    ui.close();
                }
            });
            self.no_storage = !response.should_close();
        }
    }

    fn source(&mut self, ui: &mut Ui, cat: &Language, settings: &mut Value) {
        ui.strong(cat.tr("Custom camera source"));
        let enabled = saved(settings).is_some();
        let url = self.url.get_or_insert_with(|| settings["custom_source"].as_str().unwrap_or_default().into());
        ui.horizontal(|ui| {
            let edit = TextEdit::singleline(url).hint_text(cat.tr("Camera stream URL")).desired_width(200.);
            ui.add_enabled(!enabled, edit).tip(cat.tr(SOURCE_TIP));
            if ui.button(cat.tr(if enabled { "Disable" } else { "Enable" })).clicked()
                && (enabled || !url.trim().is_empty())
            {
                if !settings.is_object() {
                    *settings = serde_json::json!({});
                }
                if !enabled {
                    *url = url.trim().into();
                    settings["custom_source"] = url.clone().into();
                }
                settings["enable_custom_source"] = if enabled { "false" } else { "true" }.into();
                self.own = false;
            }
        });
    }

    /// The next picture of the user's camera. `None` leaves the place to the printer's.
    pub fn frame(&mut self, settings: &Value) -> Option<Result<Option<Vec<u8>>, &str>> {
        self.seen = true;
        let url = saved(settings).filter(|_| !self.own);
        if self.source.as_ref().map(|s| &s.url) != url.as_ref() {
            self.source = url.map(Source::open);
        }
        let source = self.source.as_mut()?;
        let mut frame = None;
        while let Ok(next) = source.frames.try_recv() {
            match next {
                Ok(next) => frame = Some(next),
                Err(e) => source.error = Some(e),
            }
        }
        Some(source.error.as_deref().map_or(Ok(frame), Err))
    }
    /// Once per frame of the window: a picture that nobody sees pulls no stream.
    pub fn rest(&mut self) {
        if !std::mem::take(&mut self.seen) {
            self.source = None;
        }
    }
}

#[test]
fn stream_is_cut_into_pictures() {
    let picture = |n: u8| [&[0xff, 0xd8, 0xff, 0xe0, 0xd8, 0xd9, n, n][..], &[0xff, 0xd9]].concat();
    let mut body = vec![];
    for n in 1..4 {
        body.extend(b"--frame\r\nContent-Type: image/jpeg\r\nContent-Length: 1\r\n\r\n");
        body.extend(picture(n));
        body.extend(b"\r\n");
    }
    let mut seen = vec![];
    parts("multipart/x-mixed-replace; boundary=frame", &body[..], |f| {
        seen.push(f);
        seen.len() < 2
    })
    .unwrap();
    assert_eq!(seen, [picture(1), picture(2)]);
    assert!(parts("text/html", &body[..], |_| true).is_err());
    seen.clear();
    parts("image/jpeg", &picture(7)[..], |f| {
        seen.push(f);
        true
    })
    .unwrap();
    assert_eq!(seen, [picture(7)]);
}
#[test]
fn saved_source() {
    let of = |v| saved(&v);
    assert_eq!(
        of(serde_json::json!({"custom_source": " cam:80/x ", "enable_custom_source": "true"})).unwrap(),
        "http://cam:80/x"
    );
    assert_eq!(of(serde_json::json!({"custom_source": "rtsp://a", "enable_custom_source": "false"})), None);
    assert_eq!(of(Value::Null), None);
}
