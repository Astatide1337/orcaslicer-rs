//! NetworkTestDialog.cpp: whether the two sites the original asks can be reached.
use super::*;
use std::{
    net::ToSocketAddrs,
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Orca,
    Bing,
}
impl Job {
    fn site(self) -> &'static str {
        match self {
            Self::Orca => "OrcaSlicer(GitHub)",
            Self::Bing => "Bing",
        }
    }
    fn url(self) -> &'static str {
        match self {
            Self::Orca => "https://github.com/OrcaSlicer/OrcaSlicer",
            Self::Bing => "http://www.bing.com",
        }
    }
}
/// A line for the log. One with a job is also its state.
#[derive(Debug, PartialEq)]
enum Line {
    Log(String),
    State(usize, &'static str, String),
    Done(usize),
}

pub struct NetworkTest {
    system: String,
    state: [Option<String>; 2],
    running: [bool; 2],
    log: String,
    lines: Receiver<Line>,
    sender: Sender<Line>,
}
impl NetworkTest {
    pub fn new() -> Self {
        let read = |name| fs::read_to_string(format!("/proc/sys/kernel/{name}")).unwrap_or_default().trim().to_owned();
        let release = read("osrelease");
        let system = if release.is_empty() {
            data::os_name().to_owned()
        } else {
            let numbers: Vec<_> = release.split(|c: char| !c.is_ascii_digit()).take(3).collect();
            format!("Linux {release} {}{}", std::env::consts::ARCH, numbers.join("."))
        };
        let (sender, lines) = channel();
        Self { system, state: [None, None], running: [false; 2], log: String::new(), lines, sender }
    }
    /// Test the sites one after the other. Closing the dialog ends the run after the current site.
    fn start(&mut self, jobs: &[Job], sequence: bool, ctx: &Context) {
        let jobs = jobs.to_vec();
        for &job in &jobs {
            self.running[job as usize] = true;
        }
        let (sender, ctx) = (self.sender.clone(), ctx.clone());
        std::thread::spawn(move || {
            if sequence {
                let _ = sender.send(Line::Log("start_test_sequence".into()));
            }
            for job in jobs {
                test(job as usize, job.site(), job.url(), &sender);
                if sender.send(Line::Done(job as usize)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            if sequence {
                let _ = sender.send(Line::Log("end_test_sequence".into()));
            }
            ctx.request_repaint();
        });
    }
    fn receive(&mut self, cat: &orca_i18n::Language) {
        while let Ok(line) = self.lines.try_recv() {
            let text = match line {
                Line::Log(text) => text,
                Line::State(job, format, value) => {
                    let mut text = cat.tr(format).to_owned();
                    for part in value.split('\0') {
                        text = text.replacen("%s", part, 1);
                    }
                    self.state[job] = Some(text.clone());
                    text
                }
                Line::Done(job) => {
                    self.running[job] = false;
                    continue;
                }
            };
            self.log.push_str(&format!("{}:{text}\n", Local::now().format("%a %b %d %H:%M:%S")));
        }
    }
}

fn test(job: usize, site: &str, url: &str, sender: &Sender<Line>) {
    let send = |line| sender.send(line).is_ok();
    let state = |format, value: String| send(Line::State(job, format, value));
    state("test %s start...", site.into());
    send(Line::Log(format!("[test {site}]: url={url}")));
    let (sender, name) = (sender.clone(), site.to_owned());
    let resolver = move |host: &str| {
        let found: Vec<_> = host.to_socket_addrs()?.collect();
        if let Some(address) = found.first() {
            let _ = sender.send(Line::State(job, "test %s IP resolved = %s", format!("{name}\0{}", address.ip())));
        }
        Ok(found)
    };
    let agent = ureq::builder().timeout(Duration::from_secs(10)).resolver(resolver).build();
    match agent.get(url).call() {
        Ok(answer) if answer.status() == 200 => {
            state("test %s ok", site.into());
        }
        Ok(_) => {}
        Err(e) => {
            state("test %s failed", site.into());
            let (status, body, error) = match e {
                ureq::Error::Status(status, answer) => {
                    (status, answer.into_string().unwrap_or_default(), String::new())
                }
                ureq::Error::Transport(e) => (0, String::new(), e.to_string()),
            };
            send(Line::Log(format!("status={status}, body={body}, error={error}")));
        }
    }
}

impl App {
    pub fn network_test(&mut self, ctx: &Context) {
        let Some(mut n) = self.help.network.take() else { return };
        n.receive(&self.cat);
        if n.running.contains(&true) {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        let tr = |s| self.cat.tr(s);
        let modal = Modal::new(Id::new("network test")).margin(5).show(ctx, |ui| {
            ui.set_width(432.);
            crate::controls::title(ui, tr("Network Test"));
            ui.spacing_mut().item_spacing = vec2(10., 0.);
            row(ui, 34., |ui| {
                if pill(ui, tr("Start Test Multi-Thread"), true, 145.) {
                    for job in [Job::Orca, Job::Bing] {
                        if !n.running[job as usize] {
                            n.start(&[job], false, ctx);
                        }
                    }
                }
                if pill(ui, tr("Start Test Single-Thread"), false, 152.) {
                    n.start(&[Job::Bing, Job::Orca], true, ctx);
                }
            });
            row(ui, 30., |ui| ui.label(tr("Basic Info")));
            for (title, value) in [("OrcaSlicer Version:", env!("CARGO_PKG_VERSION")), ("System Version:", &n.system)] {
                row(ui, 29., |ui| {
                    ui.label(tr(title));
                    ui.label(value);
                });
            }
            for (job, button, title) in [
                (Job::Orca, "Test OrcaSlicer (GitHub)", "Test OrcaSlicer (GitHub):"),
                (Job::Bing, "Test bing.com", "Test bing.com:"),
            ] {
                row(ui, 34., |ui| {
                    if pill(ui, tr(button), false, 149.) && !n.running[job as usize] {
                        n.start(&[job], false, ctx);
                    }
                    let layout = Layout::right_to_left(Align::Center);
                    ui.allocate_ui_with_layout(vec2(172., 34.), layout, |ui| ui.label(tr(title)));
                    ui.add_space(4.);
                    ui.label(n.state[job as usize].as_deref().unwrap_or(tr("N/A")));
                });
            }
            row(ui, 30., |ui| ui.label(tr("Log Info")));
            ui.add_space(4.);
            let line = crate::look::Look::of(ui).line;
            Frame::new().stroke(Stroke::new(1., line)).show(ui, |ui| {
                ScrollArea::vertical().max_height(46.).min_scrolled_height(46.).stick_to_bottom(true).show(ui, |ui| {
                    let edit = TextEdit::multiline(&mut n.log).desired_width(f32::INFINITY).desired_rows(3);
                    ui.add(edit.frame(false));
                });
            });
            ui.add_space(5.);
        });
        if !modal.should_close() {
            self.help.network = Some(n);
        }
    }
}

fn row<R>(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui) -> R) {
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(height);
        add(ui)
    });
}

/// A button of `ButtonType::Window`, the first of them in the accent colour.
fn pill(ui: &mut Ui, text: &str, main: bool, width: f32) -> bool {
    let mut label = RichText::new(text).size(crate::look::TEXT * 12. / 14.);
    if main {
        label = label.color(Color32::WHITE);
    }
    let mut button = egui::Button::new(label).min_size(vec2(width, 23.)).corner_radius(12);
    if main {
        button = button.fill(crate::look::TEAL);
    }
    ui.add(button).clicked()
}

#[test]
fn reports_each_step() {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let answers = ["200 OK\r\ncontent-length: 0", "503 Busy\r\ncontent-length: 4\r\n\r\nlate"];
    let worker = std::thread::spawn(move || {
        for answer in answers {
            let (mut stream, _) = server.accept().unwrap();
            let _ = stream.read(&mut [0; 2048]).unwrap();
            write!(stream, "HTTP/1.1 {answer}\r\n\r\n").unwrap();
        }
    });
    let mut n = NetworkTest::new();
    let cat = orca_i18n::Language::load(Path::new("."), "en").unwrap();
    let mut texts = || {
        test(1, "Site", &url, &n.sender);
        n.receive(&cat);
        let lines = n.log.lines().map(|l| l.splitn(4, ':').nth(3).unwrap().to_owned()).collect::<Vec<_>>();
        n.log.clear();
        (n.state[1].clone().unwrap(), lines)
    };
    let start = [
        "test Site start...".to_owned(),
        format!("[test Site]: url={url}"),
        "test Site IP resolved = 127.0.0.1".into(),
    ];
    let (state, lines) = texts();
    assert_eq!(state, "test Site ok");
    assert_eq!(lines, [&start[..], &["test Site ok".to_owned()]].concat());
    let (state, lines) = texts();
    assert_eq!(state, "test Site failed");
    assert_eq!(lines[3..], ["test Site failed", "status=503, body=late, error="]);
    worker.join().unwrap();
    // Nothing listens any more.
    let (state, lines) = texts();
    assert_eq!(state, "test Site failed");
    assert!(lines[4].starts_with("status=0, body=, error="));
}
