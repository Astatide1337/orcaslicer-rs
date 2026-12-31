//! `PrintHostQueueDialog`: the files sent since the program started.
use super::*;
use crate::{
    controls,
    look::{self, Look},
    notifications::Sent,
    release_dialogs::message_box,
};

pub(super) struct Row {
    pub job: hosts::Job,
    pub file: Option<NamedTempFile>,
    pub host: String,
    pub name: String,
    pub size: u64,
    pub progress: u8,
    pub state: State,
    pub message: String,
    pub switch: bool,
}
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub(super) enum State {
    Queued,
    Uploading,
    Error,
    Canceled,
    Completed,
}
impl State {
    pub fn text(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Uploading => "Uploading",
            Self::Error => "Error",
            Self::Canceled => "Canceled",
            Self::Completed => "Completed",
        }
    }
}
impl Row {
    pub fn megabytes(&self) -> f32 {
        self.size as f32 / 1024. / 1024.
    }
    pub fn poll(&mut self) {
        while self.file.is_some() {
            match self.job.events.try_recv() {
                Ok(JobEvent::Started) => self.state = State::Uploading,
                Ok(JobEvent::Progress(n)) => self.progress = n,
                // The original has switched off what it did with these.
                Ok(JobEvent::Info { .. }) => {}
                Ok(JobEvent::Finished(result)) => {
                    self.file = None;
                    self.state = match result {
                        Ok(()) => State::Completed,
                        Err(hosts::HostError::Cancelled) => State::Canceled,
                        Err(e) => {
                            self.message = e.to_string();
                            State::Error
                        }
                    };
                    self.progress = if self.state == State::Completed { 100 } else { 0 };
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.state = State::Error;
                    self.progress = 0;
                    self.file = None;
                }
            }
        }
    }
}
/// The window with the list.
#[derive(Default)]
pub(super) struct Table {
    pub open: bool,
    selected: usize,
    /// "The uploads are still ongoing", with the files.
    question: Option<String>,
    /// The user wants to stop the uploads and close the program.
    leave: bool,
}
const COLUMNS: [&str; 7] = ["ID", "Progress", "Status", "Host", "Size", "Filename", "Message"];
const SIZE: [&str; 2] = ["print_host_queue_dialog_height", "print_host_queue_dialog_width"];
const PLACE: [&str; 2] = ["print_host_queue_dialog_x", "print_host_queue_dialog_y"];
/// The width of an "m", in which the size of the window is kept.
const EM: f32 = 13.;
const ROW: f32 = 25.;

impl Printers {
    pub fn cancel(&mut self, id: u64) {
        if let Some(row) = self.jobs.iter().find(|row| row.job.id == id) {
            row.job.cancel();
        }
    }
    /// `check_print_host_queue`: whether files are still on their way when the program is closed, which is asked then.
    pub fn keeps_open(&mut self) -> bool {
        if self.window.leave {
            return false;
        }
        let running = self.jobs.iter().filter(|row| row.state < State::Error);
        let files: String = running.map(|row| format!("   {} : {} \n", row.host, row.name)).collect();
        let busy = !files.is_empty();
        self.window.question = busy.then_some(files);
        busy
    }
}
impl App {
    pub(super) fn follow_uploads(&mut self, ctx: &Context) {
        let mut errors = Vec::new();
        for row in &mut self.printers.jobs {
            if row.file.is_none() {
                continue;
            }
            let before = (row.state, row.progress);
            row.poll();
            if row.file.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            if before == (row.state, row.progress) {
                continue;
            }
            let state = match row.state {
                State::Queued | State::Uploading => Sent::Running(row.progress),
                State::Completed => Sent::Completed,
                State::Canceled => Sent::Canceled,
                State::Error => Sent::Error,
            };
            self.notices.uploaded(row.job.id, state);
            if row.state == State::Error {
                row.message = format!("{}:\n{}", self.cat.tr("Error uploading to print host"), row.message);
                errors.push(row.message.clone());
            }
            if row.state == State::Completed && row.switch {
                self.home = true;
                self.pages.selected = Some("Device");
                self.preview.active = false;
            }
        }
        for error in errors {
            self.connection_error(error);
        }
    }

    /// Closes the program although files are on their way. What to do with the project has been answered by now.
    pub(crate) fn stop_uploads(&mut self, ctx: &Context) {
        self.printers.window.leave = true;
        self.proceed(files::Next::Close, ctx);
    }
    pub(super) fn queue_window(&mut self, ctx: &Context) {
        if let Some(files) = &self.printers.window.question {
            let [head, end] = ["The uploads are still ongoing", "Stop them and continue anyway?"].map(|t| self.tr(t));
            let text = format!("{head}:\n\n{files}\n{end}");
            let title = format!("Orca Slicer - {}", self.tr("Ongoing uploads"));
            let logo = self.icon("OrcaSlicer");
            let [yes, no] = ["Yes", "No"].map(|t| self.tr(t));
            if let Some(answer) = message_box(ctx, "ongoing uploads", (&title, &text), logo, &[&yes, &no]) {
                self.printers.window.question = None;
                if answer == 0 {
                    self.stop_uploads(ctx);
                } else {
                    self.printers.window.open = true;
                }
            }
        }
        if !self.printers.window.open {
            return;
        }
        let id = Id::new("upload queue");
        let kept = |app: &Self, keys: [&str; 2]| {
            let value = |key| app.desktop.text(key).parse::<f32>().ok();
            Some(vec2(value(keys[0])?, value(keys[1])?))
        };
        let screen = ctx.content_rect();
        let size = kept(self, SIZE).map_or(vec2(780., 390.), |size| size * EM);
        let size = size.clamp(vec2(500., 160.), (screen.size() - vec2(20., 60.)).max(vec2(500., 160.)));
        let place = kept(self, PLACE).map(Vec2::to_pos2).unwrap_or(screen.center() - size / 2.);
        let place = place.clamp(screen.min, (screen.max - size - vec2(0., 30.)).max(screen.min));
        let look = Look::new(ctx.style().visuals.dark_mode);
        let mut frame = Frame::window(&ctx.style()).fill(look.panel).inner_margin(0);
        frame.corner_radius = CornerRadius::ZERO;
        let mut open = true;
        let shown = Area::new(id).order(Order::Foreground).current_pos(place).show(ctx, |ui| {
            frame
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let (bar, _) = ui.allocate_exact_size(vec2(size.x, 30.), Sense::hover());
                    let (crossed, moved) = controls::title_bar(ui, bar, &self.tr("Print host upload queue"), false);
                    open &= !crossed;
                    let (body, _) = ui.allocate_exact_size(size - vec2(0., 34. + 5.), Sense::hover());
                    self.queue_table(ui, body);
                    ui.add_space(5.);
                    let (row, _) = ui.allocate_exact_size(vec2(size.x, 34.), Sense::hover());
                    open &= !self.queue_buttons(ui, row);
                    let corner = Rect::from_min_max(row.max - Vec2::splat(12.), row.max);
                    let r = ui.interact(corner, id.with("size"), Sense::drag());
                    let r = r.on_hover_and_drag_cursor(CursorIcon::ResizeNwSe);
                    (moved, r.drag_delta())
                })
                .inner
        });
        let (moved, grown) = shown.inner;
        // Whole steps of an "m" are kept, so the rest of a drag has to be remembered.
        let rest = id.with("rest");
        let grown = ctx.data(|d| d.get_temp::<Vec2>(rest)).unwrap_or_default() + grown;
        let steps = (size + grown) / EM;
        let steps = vec2(steps.x.round(), steps.y.round());
        ctx.data_mut(|d| d.insert_temp(rest, size + grown - steps * EM));
        let mut keep = |keys: [&str; 2], value: Vec2| {
            for (key, value) in keys.into_iter().zip([value.x, value.y]) {
                self.desktop.config.settings["app"][key] = (value as i32).to_string().into();
            }
            self.desktop.dirty = true;
        };
        if steps * EM != size {
            keep(SIZE, steps);
        }
        if moved != Vec2::ZERO {
            keep(PLACE, (place + moved).to_vec2());
        }
        self.printers.window.open = open;
    }
    fn queue_table(&mut self, ui: &mut Ui, body: Rect) {
        let look = Look::of(ui);
        let font = FontId::proportional(look::TEXT);
        let bold = look::bold(ui, look::TEXT);
        let cell = |ui: &Ui, text: &str, ink: Color32| ui.painter().layout_no_wrap(text.into(), font.clone(), ink);
        let rows: Vec<[String; 7]> = self
            .printers
            .jobs
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let size = format!("{:.2}MB", row.megabytes());
                let state = self.tr(row.state.text());
                let message = row.message.replace('\n', " ");
                [(i + 1).to_string(), String::new(), state, row.host.clone(), size, row.name.clone(), message]
            })
            .collect();
        let names = COLUMNS.map(|name| match name {
            "Size" => self.cat.context("OfFile", "Size").to_owned(),
            name => self.tr(name),
        });
        // A column is as wide as its widest text until it is drawn wider.
        let widths: [f32; 7] = std::array::from_fn(|at| {
            let widest = rows.iter().map(|row| cell(ui, &row[at], look.text).size().x + 8.).fold(0., f32::max);
            let head = ui.painter().layout_no_wrap(names[at].clone(), bold.clone(), look.soft).size().x + 32.;
            let kept = self.desktop.text(&format!("print_host_queue_dialog_column_{at}")).parse().unwrap_or(0.);
            if kept > 0. { kept } else { widest.max(head) }
        });
        let mut child = ui.new_child(UiBuilder::new().max_rect(body).id_salt("table"));
        child.painter().rect_filled(body, 0., look.pick(0xFFFFFF, 0x2D2D31));
        let selected = self.printers.window.selected;
        let (mut chosen, mut drawn) = (None, None);
        ScrollArea::both().auto_shrink(false).show(&mut child, |ui| {
            let wide = widths.iter().sum::<f32>().max(body.width());
            let (head, _) = ui.allocate_exact_size(vec2(wide, 27.), Sense::hover());
            let mut x = head.left();
            for (at, name) in names.iter().enumerate() {
                let text = ui.painter().layout_no_wrap(name.clone(), bold.clone(), look.soft);
                ui.painter().galley(pos2(x + 8., head.center().y - text.size().y / 2.), text, look.soft);
                x += widths[at];
                let edge = Rect::from_center_size(pos2(x, head.center().y), vec2(6., head.height()));
                let r = ui.interact(edge, ui.id().with(("edge", at)), Sense::drag());
                let r = r.on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
                if r.dragged() {
                    drawn = Some((at, (widths[at] + r.drag_delta().x).max(20.)));
                }
                ui.painter().vline(x, head.y_range(), Stroke::new(1., look.line));
            }
            ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1., look.line));
            for (i, row) in rows.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(wide, ROW), Sense::click());
                r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, i == selected, row.join(" ")));
                if r.clicked() {
                    chosen = Some(i);
                }
                let mut ink = look.text;
                if i == selected {
                    ui.painter().rect_filled(rect, 0., look.table_selection());
                    ink = Color32::WHITE;
                }
                let mut x = rect.left();
                for (at, text) in row.iter().enumerate() {
                    if at == 1 {
                        // `wxDataViewProgressRenderer`
                        let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(widths[1], ROW));
                        let cell = cell.shrink2(vec2(2., 1.));
                        let part = f32::from(self.printers.jobs[i].progress) / 100.;
                        let ink = if i == selected { Color32::WHITE } else { look.table_selection() };
                        ui.painter().rect_filled(cell, 0., ink.gamma_multiply(0.3));
                        let done = cell.with_max_x(cell.left() + cell.width() * part);
                        ui.painter().rect_filled(done, 0., ink);
                    } else {
                        let clip = Rect::from_min_size(pos2(x, rect.top()), vec2(widths[at], ROW));
                        let text = cell(ui, text, ink);
                        let at = pos2(x + 4., rect.center().y - text.size().y / 2.);
                        ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).galley(at, text, ink);
                    }
                    x += widths[at];
                }
            }
        });
        if let Some(i) = chosen {
            self.printers.window.selected = i;
        }
        if let Some((at, width)) = drawn {
            for (i, now) in widths.iter().enumerate() {
                let width = if i == at { width } else { *now };
                self.desktop.config.settings["app"][format!("print_host_queue_dialog_column_{i}")] =
                    (width as i32).to_string().into();
            }
            self.desktop.dirty = true;
        }
    }
    /// Whether the window is closed.
    fn queue_buttons(&mut self, ui: &mut Ui, row: Rect) -> bool {
        let state = self.printers.jobs.get(self.printers.window.selected).map(|row| (row.job.id, row.state));
        let mut left = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)));
        left.spacing_mut().item_spacing.x = 5.;
        let running = state.filter(|s| s.1 < State::Error);
        if native_button(&mut left, running.is_some(), &self.tr("Cancel selected"))
            && let Some((id, _)) = running
        {
            self.printers.cancel(id);
        }
        let failed = state.is_some_and(|s| s.1 == State::Error);
        if native_button(&mut left, failed, &self.tr("Show error message")) {
            let text = self.printers.jobs[self.printers.window.selected].message.clone();
            self.connection_error(text);
        }
        let layout = Layout::right_to_left(Align::Center);
        let mut right = ui.new_child(UiBuilder::new().max_rect(row).layout(layout).id_salt("close"));
        native_button(&mut right, true, &self.tr("Close"))
    }
}
/// A `wxButton`, which GTK draws.
fn native_button(ui: &mut Ui, enabled: bool, text: &str) -> bool {
    let look = Look::of(ui);
    let ink = if enabled { look.text } else { look.soft.gamma_multiply(0.8) };
    let words = ui.painter().layout_no_wrap(text.into(), FontId::proportional(look::TEXT), ink);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, r) = ui.allocate_exact_size(vec2(words.size().x + 34., 34.), sense);
    let fill = if enabled && r.hovered() { look.hover } else { look.panel };
    ui.painter().rect(rect, 5., fill, Stroke::new(1., look.line), StrokeKind::Inside);
    ui.painter().galley(rect.center() - words.size() / 2., words, ink);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    r.clicked()
}
