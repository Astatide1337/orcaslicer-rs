//! NotificationManager.cpp. Keep links and their scene revision together.
use super::*;
use orca_slicer::print::{Print, validate::Target};
use std::time::Duration;
pub(super) mod hints;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    ProgressBar,
    #[expect(dead_code, reason = "the original switches this notification off")]
    Hint,
    Regular,
    PrintInfo,
    PrintInfoShort,
    Important,
    Warning,
    SeriousWarning,
    Error,
}
impl Level {
    fn seconds(self) -> u32 {
        match self {
            Self::ProgressBar => 2,
            Self::Hint => 300,
            Self::Regular => 10,
            Self::PrintInfo => 10,
            Self::PrintInfoShort => 5,
            Self::Important => 20,
            Self::Warning => 0,
            Self::SeriousWarning => 0,
            Self::Error => 0,
        }
    }
}
#[derive(Clone, Default, PartialEq)]
pub(super) struct Jump {
    setting: String,
    object: Option<usize>,
    layer: Option<usize>,
}
#[derive(Clone, PartialEq, Default)]
enum Action {
    #[default]
    None,
    Export(PathBuf, Option<PathBuf>),
    Jump(Jump),
}
struct Notice {
    level: Level,
    text: String,
    action: Action,
    age: f32,
    revision: Option<u64>,
}
impl Notice {
    fn opacity(&self) -> f32 {
        let duration = self.level.seconds();
        if duration == 0 || matches!(self.action, Action::Export(_, Some(_))) {
            return 1.;
        }
        (1. - (self.age - duration as f32) / 2.).clamp(0., 1.)
    }
}
#[derive(Default)]
pub(super) struct Manager {
    items: Vec<Notice>,
    pub tips: hints::Tips,
}
impl Manager {
    fn push(&mut self, level: Level, text: String, action: Action, revision: Option<u64>) {
        self.items.retain(|n| {
            !((n.text == text && n.action == action)
                || matches!((&n.action, &action), (Action::Export(..), Action::Export(..))))
        });
        self.items.push(Notice { level, text, action, revision, age: 0. });
        self.items.sort_by_key(|n| n.level);
    }
    pub fn exported(&mut self, path: &Path) {
        let mount = removable(path);
        self.push(
            Level::Important,
            format!("Exported successfully\n{}", path.display()),
            Action::Export(path.into(), mount),
            None,
        );
    }
    pub fn regular(&mut self, text: String) {
        self.push(Level::Regular, text, Action::None, None);
    }
    pub fn error(&mut self, text: String) {
        self.push(Level::Error, text, Action::None, None);
    }
    pub fn warn(&mut self, text: String) {
        self.push(Level::Warning, text, Action::None, None);
    }
    pub fn result(&mut self, s: &scene::Scene, revision: u64, warnings: &str) {
        self.push(Level::ProgressBar, "Slicing complete".into(), Action::None, Some(revision));
        for line in warnings.lines().map(str::trim).filter(|s| !s.is_empty()) {
            let object = s.model.objects.iter().position(|o| !o.name.is_empty() && line.contains(&o.name));
            let lower = line.to_ascii_lowercase();
            let layer = lower.split_once("layer ").and_then(|(_, v)| {
                v.trim_start_matches('#')
                    .split(|c: char| !c.is_ascii_digit())
                    .next()?
                    .parse::<usize>()
                    .ok()?
                    .checked_sub(1)
            });
            let jump = Jump { object, layer, ..Default::default() };
            if let Some(msg) = line.strip_prefix("Serious warning:") {
                self.push(
                    Level::SeriousWarning,
                    msg.trim().into(),
                    if jump == Jump::default() { Action::None } else { Action::Jump(jump) },
                    Some(revision),
                );
            } else {
                self.issue(revision, line.into(), jump, true);
            }
        }
    }
    pub fn issue(&mut self, revision: u64, text: String, jump: Jump, warning: bool) {
        let action = if jump == Jump::default() { Action::None } else { Action::Jump(jump) };
        self.push(if warning { Level::Warning } else { Level::Error }, text, action, Some(revision));
    }
    pub fn failed(&mut self, text: String, revision: u64) {
        self.issue(revision, text, Jump::default(), false);
    }
}
fn removable(path: &Path) -> Option<PathBuf> {
    // Linux desktop automount roots. Do not offer eject on the root file system.
    let path = path.canonicalize().ok()?;
    std::fs::read_to_string("/proc/self/mountinfo")
        .ok()?
        .lines()
        .filter_map(|row| Some(PathBuf::from(row.split_whitespace().nth(4)?.replace("\\040", " "))))
        .filter(|p| (p.starts_with("/run/media") || p.starts_with("/media")) && path.starts_with(p))
        .max_by_key(|p| p.components().count())
}
pub(super) fn validate(s: &scene::Scene) -> Result<Vec<(String, Jump)>, (String, Jump)> {
    if let Some((setting, message)) = s.config.validate(false).into_iter().next() {
        return Err((message, Jump { setting, ..Default::default() }));
    }
    // Multi-plate CLI jobs transform each plate to local coordinates first.
    if s.plates.plates.len() != 1 {
        return Ok(vec![]);
    }
    let mut print = Print::default();
    print.apply(s.model.clone(), s.config.clone()).map_err(|e| (e.to_string(), Jump::default()))?;
    print.settings.is_bbl_printer = s.config.string("printer_model").is_some_and(|m| m.starts_with("Bambu Lab"));
    let report = print.validate();
    let target = |issue: orca_slicer::print::validate::Issue| {
        let object = match issue.object {
            Some(Target::Model(i) | Target::Instance(i, _)) => Some(i),
            Some(Target::Print(i)) => s.model.objects.iter().position(|o| o.id == print.objects[i].model.id),
            None => None,
        };
        (issue.message, Jump { setting: issue.opt_key.into(), object, layer: None })
    };
    if let Some(error) = report.error {
        return Err(target(error));
    }
    Ok(report.warnings.into_iter().map(target).collect())
}
impl App {
    fn jump(&mut self, j: Jump) {
        self.home = false;
        self.preview.active = false;
        if let Some(i) = j.object.filter(|&i| i < self.editor.scene.model.objects.len()) {
            self.editor.scene.selected = [i].into();
            self.fit = true;
        }
        if !j.setting.is_empty() {
            for tab in ["Process", "Filament", "Printer"] {
                if let Some((page, _, _)) = settings::fields(tab).find(|f| f.2 == j.setting) {
                    self.settings.tab = tab;
                    self.settings.page = page;
                    break;
                }
            }
            if self.settings.mode < orca_config::defs::Mode::Expert {
                self.settings.mode = orca_config::defs::Mode::Expert;
                self.desktop.select_mode(self.settings.mode);
            }
            self.settings.query = j.setting;
            self.settings.focus_search = true;
        }
        if let Some(layer) = j.layer {
            self.preview.jump(layer);
        }
    }
    pub fn notifications(&mut self, ctx: &Context) {
        let manager = &mut self.notices;
        if !self.message.is_empty() {
            let text = std::mem::take(&mut self.message);
            let level = if text.starts_with("Saved ") {
                Level::PrintInfoShort
            } else if text == "Plate changed. Slice again." {
                Level::Regular
            } else {
                Level::Error
            };
            manager.push(level, text, Action::None, None);
        }
        manager.items.retain(|n| n.revision.is_none_or(|r| r == self.editor.revision));
        if manager.items.is_empty() && self.job.is_none() {
            return;
        }
        let mut action = Action::None;
        let mut close = None;
        let (mut fold, unfolded) = (None, self.desktop.flag("show_hints"));
        let mut eject = None;
        let dt = ctx.input(|i| if i.focused { i.unstable_dt.min(0.5) } else { 0. });
        let cat = &self.cat;
        let job = &self.job;
        let response = Area::new("notifications".into())
            .order(Order::Foreground)
            .movable(false)
            .anchor(Align2::RIGHT_BOTTOM, [-82., -76.])
            .show(ctx, |ui| {
                ui.set_width(330.);
                ui.set_max_height(ctx.content_rect().height() * 0.56);
                ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.56).show(ui, |ui| {
                    for (i, n) in manager.items.iter_mut().enumerate().rev() {
                        ui.push_id(i, |ui| {
                            ui.multiply_opacity(n.opacity());
                            let (heading, color) = match n.level {
                                Level::Error => ("Error:", Color32::from_rgb(214, 58, 54)),
                                Level::SeriousWarning => ("Serious warning:", Color32::from_rgb(214, 58, 54)),
                                Level::Warning => ("Warning:", Color32::from_rgb(218, 144, 34)),
                                _ => ("", ui.visuals().selection.bg_fill),
                            };
                            Frame::popup(ui.style()).stroke(Stroke::new(1., color)).show(ui, |ui| {
                                ui.set_width(302.);
                                ui.horizontal_top(|ui| {
                                    if ui.small_button("×").clicked() {
                                        close = Some(i);
                                    }
                                    ui.vertical(|ui| {
                                        if !heading.is_empty() {
                                            ui.colored_label(color, cat.tr(heading));
                                        }
                                        if let Action::Export(path, _) = &n.action {
                                            ui.horizontal(|ui| {
                                                ui.label(cat.tr("Exported successfully"));
                                                if ui.link(cat.tr("Open Folder.")).clicked() {
                                                    action = n.action.clone();
                                                }
                                            });
                                            ui.label(path.display().to_string());
                                        } else {
                                            for line in n.text.lines() {
                                                ui.label(cat.tr(line));
                                            }
                                        }
                                        match &n.action {
                                            Action::None => {}
                                            Action::Jump(_) => {
                                                if ui.link(cat.tr("Jump to")).clicked() {
                                                    action = n.action.clone();
                                                }
                                            }
                                            Action::Export(_, mount) => {
                                                if let Some(path) = mount
                                                    && ui.button(cat.tr("Eject")).clicked()
                                                {
                                                    eject = Some(path.clone());
                                                    close = Some(i);
                                                }
                                            }
                                        }
                                    });
                                });
                                if n.level == Level::ProgressBar {
                                    fold = manager.tips.panel(ui, cat, &self.root, unfolded);
                                }
                            });
                        });
                    }
                    if let Some(job) = job {
                        Frame::popup(ui.style()).show(ui, |ui| {
                            if let Some((n, p, msg)) = &job.progress {
                                ui.label(format!("{} {n} · {}", cat.tr("Plate"), cat.tr(msg)));
                                ui.add(ProgressBar::new(*p as f32 / 100.).show_percentage());
                            } else {
                                ui.spinner();
                                ui.label(cat.tr("Preparing project…"));
                            }
                            if self.editor.scene.calibration.is_none() && ui.button(cat.tr("Cancel")).clicked() {
                                job.cancel();
                            }
                            fold = manager.tips.panel(ui, cat, &self.root, unfolded);
                        });
                    }
                });
            });
        if let Some(open) = fold {
            self.desktop.config.settings["app"]["show_hints"] = open.into();
        }
        if let Some(i) = close {
            manager.items.remove(i);
        }
        if !response.response.contains_pointer() {
            for n in &mut manager.items {
                n.age += dt;
            }
            manager.items.retain(|n| n.opacity() > 0.);
        }
        if job.is_some() || manager.items.iter().any(|n| n.level.seconds() > 0) {
            ctx.request_repaint_after(Duration::from_millis(if job.is_some() { 32 } else { 100 }));
        }
        if let Some(path) = eject {
            match std::process::Command::new("gio").args(["mount", "-e"]).arg(path).output() {
                Ok(r) if r.status.success() => manager.push(Level::PrintInfo, "Ejected".into(), Action::None, None),
                Ok(r) => self.message = String::from_utf8_lossy(&r.stderr).into_owned(),
                Err(e) => self.message = e.to_string(),
            }
        }
        match action {
            Action::Jump(j) => self.jump(j),
            Action::Export(path, _) => {
                if let Some(dir) = path.parent()
                    && let Err(e) = pages::open_path(dir)
                {
                    self.message = e;
                }
            }
            Action::None => {}
        }
    }
}
#[test]
fn blocking_validation_opens_the_offending_setting() {
    let mut app = App::new(Path::new("."));
    app.editor.scene.config.set("layer_height", orca_config::Value::Float(0.)).unwrap();
    let expected = app.editor.scene.config.validate(false);
    let job = job::Job::start(app.editor.scene.clone(), 0, PathBuf::new(), false);
    let job::Event::Issue(text, jump, false) = job.events.recv().unwrap() else {
        panic!("invalid config reached slicer")
    };
    assert_eq!(text, expected["layer_height"]);
    app.jump(jump);
    assert_eq!(app.settings.query, "layer_height");
    assert_eq!(app.settings.page, "Quality");
    assert!(app.settings.focus_search);
}
#[test]
fn warning_and_export_lifetime() {
    let mut m = Manager::default();
    m.exported(Path::new("/tmp/export.gcode"));
    m.failed("Print failed".into(), 4);
    m.failed("Print failed".into(), 4);
    assert_eq!(m.items.len(), 2);
    for item in &mut m.items {
        item.age = 21.;
    }
    assert_eq!(m.items[0].opacity(), 0.5);
    assert_eq!(m.items[1].opacity(), 1.);
}
