//! MultiMachineManagerPage and TaskManager. Each printer owns its command sequence.
use super::*;
use std::{
    collections::BTreeSet,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const MANAGED: usize = 6;
struct Task {
    id: String,
    name: String,
    revision: (u64, usize),
    params: PrintParams,
    result: Option<Result<u64, String>>,
}
pub(crate) struct Fleet {
    pub(crate) others: Vec<Monitor>,
    selected: BTreeSet<String>,
    tasks: Vec<Task>,
    batch: usize,
    minutes: u64,
    next: Option<Instant>,
    sort_status: bool,
    reverse: bool,
}
impl Default for Fleet {
    fn default() -> Self {
        Self {
            others: vec![],
            selected: BTreeSet::new(),
            tasks: vec![],
            batch: 10,
            minutes: 1,
            next: None,
            sort_status: false,
            reverse: false,
        }
    }
}
fn pending(m: &Monitor) -> bool {
    m.live
        && !m.submitted
        && matches!(m.device.status.print_state.as_str(), "IDLE" | "FINISH" | "FAILED")
        && controls::can_send(&m.device.status)
}
impl App {
    pub(crate) fn attach(&mut self, sessions: Vec<LanSession>, root: &Path) {
        let mut seen = BTreeSet::new();
        let mut monitors =
            sessions.into_iter().filter(|s| seen.insert(s.printer.dev_id.clone())).map(|link| Monitor::new(link, root));
        self.monitor = monitors.next();
        self.fleet.others = monitors.collect();
    }
    fn fleet_params(&self, m: &Monitor) -> Result<PrintParams, String> {
        if !pending(m) {
            return Err("Printer is not ready".into());
        }
        let Some(b) = self.settings.bundle.as_ref() else { return Err("No printer selected".into()) };
        let printer = &m.link.printer;
        if !b.vendors.values().flat_map(|v| v.models.values()).any(|model| {
            Some(model.name.as_str()) == self.editor.scene.config.string("printer_model")
                && model.model_id == printer.dev_type
        }) {
            return Err("Incompatible printer".into());
        }
        let Some((_, out)) = self.output.as_ref().filter(|((r, _), o)| {
            self.editor.scene.calibration.is_none()
                && *r == self.editor.revision
                && o.contains(self.editor.scene.current)
        }) else {
            return Err("Slice again before printing".into());
        };
        let (s, settings) = (&m.device.status, &self.desktop.config.settings);
        let mut dialog = mapping::Dialog::new(&self.editor, Some(b), s, out, &m.root, &printer.dev_type);
        dialog.load(s, settings);
        let notices = dialog.check(s, &m.blacklist, settings);
        if !dialog.allowed(&notices) {
            let text = notices.iter().find(|n| n.status.blocks()).map(|n| n.text(|t| self.cat.tr(t).into()));
            return Err(text.unwrap_or_else(|| "Check filament mapping".into()));
        }
        dialog.params(printer, out, &self.editor, s)
    }
    pub(crate) fn poll_fleet(&mut self, ctx: &Context) {
        for m in &mut self.fleet.others {
            if !m.disconnected
                && let Err(e) = m.poll()
            {
                self.message = e;
            }
        }
        if !self.fleet.others.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if self.fleet.next.is_some_and(|d| d > Instant::now()) {
            return;
        }
        let mut sent = 0;
        for i in 0..self.fleet.tasks.len() {
            let t = &self.fleet.tasks[i];
            if t.result.is_some() {
                continue;
            }
            let m = self.monitor.iter().chain(&self.fleet.others).find(|m| m.link.printer.dev_id == t.id);
            let result =
                m.ok_or_else(|| "Printer offline".to_string()).and_then(|m| self.fleet_params(m)).and_then(|params| {
                    if t.revision != (self.editor.revision, self.editor.scene.current) || params != t.params {
                        return Err("Plate or AMS changed. Review the mapping again.".into());
                    }
                    let m = self
                        .monitor
                        .iter_mut()
                        .chain(&mut self.fleet.others)
                        .find(|m| m.link.printer.dev_id == t.id)
                        .ok_or("Printer offline")?;
                    m.start(params)?;
                    Ok(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs())
                });
            self.fleet.tasks[i].result = Some(result);
            sent += 1;
            if sent >= self.fleet.batch {
                break;
            }
        }
        self.fleet.next = self
            .fleet
            .tasks
            .iter()
            .any(|t| t.result.is_none())
            .then(|| Instant::now() + Duration::from_secs(self.fleet.minutes * 60));
    }
    pub(crate) fn fleet_page(&mut self, ui: &mut Ui, section: usize) {
        let cat = &self.cat;
        if section != 0 {
            let mut cancel = None;
            Grid::new("lan tasks").striped(true).show(ui, |ui| {
                for label in ["Task Name", "Device Name", "Task Status", "Sent Time"] {
                    ui.strong(cat.tr(label));
                }
                ui.end_row();
                for (i, t) in
                    self.fleet.tasks.iter().enumerate().rev().filter(|(_, t)| t.result.is_some() == (section == 2))
                {
                    ui.label(&t.params.task_name);
                    ui.label(&t.name);
                    match &t.result {
                        None => {
                            ui.label(cat.tr("Waiting"));
                            if ui.button(cat.tr("Cancel")).clicked() {
                                cancel = Some(i);
                            }
                        }
                        Some(Ok(time)) => {
                            ui.label(cat.tr("Sent"));
                            ui.label(format!("{:02}:{:02}:{:02} UTC", time / 3600 % 24, time / 60 % 60, time % 60));
                        }
                        Some(Err(e)) => {
                            ui.label(e);
                        }
                    }
                    ui.end_row();
                }
            });
            if let Some(i) = cancel {
                self.fleet.tasks.remove(i);
            }
            return;
        }
        let mut order: Vec<_> = self
            .monitor
            .iter()
            .chain(&self.fleet.others)
            .enumerate()
            .map(|(i, m)| {
                (i, m.link.printer.dev_name.clone(), m.device.status.print_state.clone(), self.fleet_params(m))
            })
            .collect();
        order.sort_by(|a, b| if self.fleet.sort_status { a.2.cmp(&b.2) } else { a.1.cmp(&b.1) });
        if self.fleet.reverse {
            order.reverse();
        }
        let mut switch = None;
        ui.heading(cat.tr("Select Printers"));
        Grid::new("devices").striped(true).show(ui, |ui| {
            for label in ["Device Name", "Task Name", "Device Status", "Actions"] {
                if matches!(label, "Device Name" | "Device Status") {
                    if ui.button(cat.tr(label)).clicked() {
                        self.fleet.sort_status = label == "Device Status";
                        self.fleet.reverse = !self.fleet.reverse;
                    }
                } else {
                    ui.strong(cat.tr(label));
                }
            }
            ui.end_row();
            for (i, name, state, params) in &order {
                let Some(m) = self.monitor.iter_mut().chain(&mut self.fleet.others).nth(*i) else { continue };
                let id = m.link.printer.dev_id.clone();
                let mut checked = self.fleet.selected.contains(&id);
                if ui
                    .add_enabled(
                        checked || params.is_ok() && self.fleet.selected.len() < MANAGED,
                        Checkbox::new(&mut checked, name),
                    )
                    .changed()
                {
                    if checked {
                        self.fleet.selected.insert(id.clone());
                    } else {
                        self.fleet.selected.remove(&id);
                    }
                }
                ui.label(m.device.status.job.get("subtask_name").and_then(|j| j.as_str()).unwrap_or(cat.tr("No task")));
                ui.label(if m.live { state } else { cat.tr("Offline") });
                ui.horizontal(|ui| {
                    if ui.button(cat.tr("Device")).clicked() {
                        switch = Some(*i);
                    }
                    if m.live && matches!(state.as_str(), "RUNNING" | "PAUSE") {
                        let paused = state == "PAUSE";
                        if ui.button(cat.tr(if paused { "Resume" } else { "Pause" })).clicked()
                            && let Err(e) = m.send(if paused { Command::Resume } else { Command::Pause })
                        {
                            self.message = e;
                        }
                        if ui.button(cat.tr("Stop")).clicked() {
                            m.stop = true;
                            switch = Some(*i);
                        }
                    }
                    match params {
                        Ok(p) => {
                            ui.label(&p.ams_mapping);
                        }
                        Err(e) => {
                            ui.weak(e);
                        }
                    }
                });
                ui.end_row();
            }
        });
        if let Some(i) = switch {
            if i > 0
                && let Some(active) = self.monitor.as_mut()
            {
                std::mem::swap(active, &mut self.fleet.others[i - 1]);
            }
            if let Some(m) = self.monitor.as_mut() {
                m.controls.page = controls::Page::Status;
            }
            self.pages.selected = Some("Device");
            return;
        }
        ui.horizontal(|ui| {
            ui.label(cat.tr("Wait"));
            ui.add(DragValue::new(&mut self.fleet.minutes).range(0..=1440).suffix(" min"));
            ui.add(DragValue::new(&mut self.fleet.batch).range(1..=100).suffix(" / batch"));
            let targets: Vec<_> = order
                .iter()
                .filter_map(|(i, name, _, params)| {
                    let m = self.monitor.iter().chain(&self.fleet.others).nth(*i)?;
                    let id = &m.link.printer.dev_id;
                    if !self.fleet.selected.contains(id) {
                        return None;
                    }
                    Some(Task {
                        id: id.clone(),
                        name: name.clone(),
                        revision: (self.editor.revision, self.editor.scene.current),
                        params: params.as_ref().ok()?.clone(),
                        result: None,
                    })
                })
                .collect();
            if ui
                .add_enabled(
                    !targets.is_empty()
                        && targets.len() == self.fleet.selected.len()
                        && self.fleet.tasks.iter().all(|t| t.result.is_some()),
                    Button::new(cat.tr("Send to Multi-device")),
                )
                .clicked()
            {
                self.fleet.tasks.extend(targets);
                self.fleet.selected.clear();
                self.fleet.next = None;
                self.pages.section = 1;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    struct Offline;
    impl Transport for Offline {
        type Error = String;
        fn publish(&mut self, _: ConnectionMode, _: &str, _: &str, _: i32, _: i32) -> Result<(), String> {
            panic!("offline publish")
        }
        fn start_print(&mut self, _: ConnectionMode, _: &PrintParams) -> Result<(), String> {
            panic!("offline submit")
        }
    }
    #[test]
    fn deduplicate_and_recheck_delayed_tasks() {
        let root = Path::new("../../resources");
        let mut app = App::new(root);
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../../../../oracle/device/fixtures.json")).unwrap();
        let make = |id: &str| {
            let mut p = cases
                .as_array()
                .unwrap()
                .iter()
                .find_map(|f| Discovery::parse(&f[0]["discovery"].to_string()).ok().filter(|d| d.connect_type == "lan"))
                .unwrap();
            p.dev_id = id.to_owned();
            LanSession::new(p, mpsc::channel().1, Offline).unwrap()
        };
        app.attach(vec![make("one"), make("two"), make("two")], root);
        assert_eq!(app.fleet.others.len(), 1);
        app.fleet.batch = 1;
        for id in ["one", "two"] {
            app.fleet.tasks.push(Task {
                id: id.into(),
                name: id.into(),
                revision: (0, 0),
                params: Default::default(),
                result: None,
            });
        }
        let ctx = Context::default();
        app.poll_fleet(&ctx);
        assert!(matches!(app.fleet.tasks[0].result, Some(Err(_))));
        assert!(app.fleet.tasks[1].result.is_none());
        app.poll_fleet(&ctx);
        assert!(app.fleet.tasks[1].result.is_none());
        app.fleet.next = None;
        app.poll_fleet(&ctx);
        assert!(matches!(app.fleet.tasks[1].result, Some(Err(_))));
    }
}
