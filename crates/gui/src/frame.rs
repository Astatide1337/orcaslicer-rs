//! The window frame of the original: BBLTopbar, the tabs of Notebook and the two button pairs of MainFrame.
use crate::look::{self, Look, TABS, TEAL, TITLE};
use crate::*;

const HOVER: Color32 = Color32::from_rgb(107, 107, 107);
const EDIT: [&str; 9] =
    ["undo", "redo", "cut", "copy", "paste", "delete_selected", "delete_all", "clone_selected", "select_all"];
const GIZMOS: [&str; 12] = [
    "gizmo_cut",
    "gizmo_flatten",
    "gizmo_brim_ears",
    "gizmo_assembly",
    "gizmo_mesh_boolean",
    "gizmo_emboss",
    "gizmo_measure",
    "gizmo_displacement",
    "gizmo_fdm_supports",
    "gizmo_seam",
    "gizmo_mmu_segmentation",
    "gizmo_fuzzy_skin",
];
const VIEW: [&str; 13] = [
    "view_default",
    "view_top",
    "view_bottom",
    "view_front",
    "view_rear",
    "view_left",
    "view_right",
    "view_plate",
    "show_labels",
    "show_wireframe",
    "show_collision_volumes",
    "zoom_in",
    "zoom_out",
];

/// macOS keeps the title bar of the system.
pub const OWN_FRAME: bool = !cfg!(target_os = "macos");

/// `PrintSelectType` with the words on the button and in the list.
const PRINT: [(&str, &str, &str); 7] = [
    ("print_plate", "Print plate", "Print plate"),
    ("print_all", "Print all", "Print all"),
    ("send_gcode", "Print", "Print"),
    ("export_sliced_file", "Export plate sliced file", "Export plate sliced file"),
    ("export_all_archive", "Export all sliced file", "Export all sliced file"),
    ("export_gcode", "Export G-code file", "Export G-code file"),
    ("print_host_queue", "Print host upload queue", "Queue"),
];

/// The two button pairs at the right of the tabs.
#[derive(Default)]
pub struct Buttons {
    slice_all: bool,
    /// The chosen action, and the printer that it was chosen for.
    print: Option<(String, &'static str)>,
}

impl App {
    pub fn top(&mut self, ctx: &Context) {
        if OWN_FRAME {
            resize(ctx);
        }
        let bar = TopBottomPanel::top("menu").exact_height(34.).show_separator_line(false);
        bar.frame(Frame::NONE.fill(TITLE)).show(ctx, |ui| self.title_bar(ui));
        let bar = TopBottomPanel::top("tabs").exact_height(43.).show_separator_line(false);
        bar.frame(Frame::NONE.fill(TABS)).show(ctx, |ui| self.tab_bar(ui));
    }
    fn title_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let bar = ui.max_rect();
        let drag = ui.interact(bar, Id::new("title bar"), Sense::click_and_drag());
        if OWN_FRAME && drag.drag_started_by(PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if OWN_FRAME && drag.double_clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        let name = match &self.files.project {
            Some(path) => path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            None => self.tr("Untitled"),
        };
        let name = if self.dirty() || self.files.project.is_none() { format!("*{name}") } else { name };
        let font = FontId::proportional(12.);
        let middle = pos2(bar.center().x + 116., bar.center().y);
        ui.painter().text(middle, Align2::CENTER_CENTER, &name, font, Color32::WHITE);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
        let ui = &mut inner;
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(10.);
        let file = self.bar_button(ui, "topbar_file", Some("File"), true);
        popup(&file, |ui| self.file_items(ui));
        ui.add_space(4.);
        let menu = self.bar_button(ui, "topbar_dropdown", None, true);
        popup(&menu, |ui| self.more_items(ui));
        ui.add_space(6.);
        let line = ui.cursor().left();
        ui.painter().vline(line, bar.top() + 6.0..=bar.bottom() - 6., Stroke::new(1., Color32::from_gray(200)));
        ui.add_space(19.);
        for (id, icon, tip) in [
            ("save_project", "topbar_save", "Save Project"),
            ("undo", "topbar_undo", "Undo"),
            ("redo", "topbar_redo", "Redo"),
        ] {
            let on = self.enabled(id) && (id == "save_project" || !self.home && !self.preview.active);
            // `EnableUndoRedoItems` switches both together.
            let icon = if on || !self.home && !self.preview.active || id == "save_project" {
                icon.to_owned()
            } else {
                format!("{icon}_inactive")
            };
            let tip = self.tr(tip);
            if self.bar_button(ui, &icon, None, on).on_hover_text(tip).clicked() {
                self.action(id, &ctx);
            }
            ui.add_space(5.5);
        }
        ui.add_space(1.);
        let on = !self.home && !self.preview.active && self.job.is_none();
        let icon = if on { "calib_sf" } else { "calib_sf_inactive" };
        let calibration = self.bar_button(ui, icon, Some("Calibration"), on);
        if on {
            popup(&calibration, |ui| self.calibration_menu(ui));
        }
        if !OWN_FRAME {
            return;
        }
        let mut right = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::right_to_left(Align::Center)));
        right.spacing_mut().item_spacing.x = 0.;
        let middle = if maximized { "topbar_win" } else { "topbar_max" };
        for (icon, command) in [
            ("topbar_close", ViewportCommand::Close),
            (middle, ViewportCommand::Maximized(!maximized)),
            ("topbar_min", ViewportCommand::Minimized(true)),
        ] {
            let (rect, r) = right.allocate_exact_size(vec2(30., bar.height()), Sense::click());
            if r.hovered() {
                right.painter().rect_filled(rect, 0., if icon == "topbar_close" { Color32::RED } else { HOVER });
            }
            if let Some(image) = self.icon(icon) {
                image.paint_at(&right, Rect::from_center_size(rect.center(), Vec2::splat(18.)));
            }
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, icon));
            if r.clicked() {
                ctx.send_viewport_cmd(command);
            }
        }
    }
    /// A tool of `BBLTopbar`: a picture and maybe a word, teal while its list is open.
    fn bar_button(&mut self, ui: &mut Ui, icon: &str, word: Option<&str>, on: bool) -> Response {
        let word = word.map(|w| self.tr(w));
        let colour = if on { Color32::WHITE } else { Color32::from_gray(129) };
        let text = word.as_ref().map(|w| ui.painter().layout_no_wrap(w.clone(), FontId::proportional(12.), colour));
        let width = 30. + text.as_ref().map_or(0., |t| t.size().x + 3.);
        let sense = if on { Sense::click() } else { Sense::hover() };
        let (rect, r) = ui.allocate_exact_size(vec2(width, 26.), sense);
        if Popup::is_id_open(ui.ctx(), Popup::default_response_id(&r)) {
            ui.painter().rect_filled(rect, 0., TEAL);
        } else if on && r.hovered() {
            ui.painter().rect_filled(rect, 0., HOVER);
        }
        let place = pos2(rect.left() + 13., rect.center().y);
        if let Some(image) = self.icon(icon) {
            image.paint_at(ui, Rect::from_center_size(place, Vec2::splat(18.)));
        }
        if let Some(text) = text {
            ui.painter().galley(pos2(rect.left() + 25., rect.center().y - text.size().y / 2.), text, colour);
        }
        let name = word.unwrap_or_else(|| icon.to_owned());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, &name));
        r
    }
    fn file_items(&mut self, ui: &mut Ui) {
        self.items(ui, &["new_project", "open_project"]);
        ui.menu_button(self.tr("Recent files"), |ui| {
            for p in self.desktop.recent().into_iter().map(PathBuf::from) {
                if ui.button(p.to_string_lossy()).clicked() {
                    ui.close();
                    self.request(files::Next::Open(p), ui.ctx());
                }
            }
        });
        self.items(ui, &["save_project", "save_project_as"]);
        ui.separator();
        self.items(ui, &["publish_3mf"]);
        ui.separator();
        ui.menu_button(self.tr("Import"), |ui| self.import_items(ui));
        ui.menu_button(self.tr("Export"), |ui| self.export_items(ui));
        ui.separator();
        self.items(ui, &["quit"]);
    }
    fn more_items(&mut self, ui: &mut Ui) {
        ui.menu_button(self.cat.context("Menu", "Edit").to_owned(), |ui| {
            self.items(ui, &EDIT);
            ui.separator();
            self.items(ui, &GIZMOS);
        });
        ui.menu_button(self.tr("View"), |ui| {
            self.items(ui, &VIEW);
            self.view_items(ui);
        });
        self.items(ui, &["preferences"]);
        ui.separator();
        if self.desktop.flag("enable_speed_dial") {
            self.items(ui, &["speed_dial"]);
            ui.separator();
        }
        if self.settings.bundle.is_some() && ui.button(self.tr("Preset Bundle")).clicked() {
            ui.close();
            self.open_bundles();
        }
        ui.menu_button(self.tr("Physical Printer"), |ui| self.printer_buttons(ui));
        ui.separator();
        if ui.button(self.tr("Plugins")).clicked() {
            self.open_plugins();
            ui.close();
        }
        ui.separator();
        ui.menu_button(self.tr("Help"), |ui| self.help_items(ui));
    }
    fn tab_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let bar = ui.max_rect();
        let current = if self.home {
            self.pages.selected.unwrap_or("Home")
        } else if self.preview.active {
            "Preview"
        } else {
            "Prepare"
        };
        let tabs = self.tabs();
        let room = bar.width() - 49. - 334.;
        // Words that do not fit are hidden, like `MainFrame::fit_tab_labels`.
        let wide = (room / (tabs.len() - 1) as f32).min(163.);
        let mut left = bar.left();
        for (name, icon) in tabs {
            let width = if name == "Home" { 49. } else { wide };
            let rect = Rect::from_min_size(pos2(left, bar.top()), vec2(width, bar.height()));
            left += width;
            let r = ui.interact(rect, Id::new(("tab", name)), Sense::click());
            if name == current {
                ui.painter().rect_filled(rect, 0., TEAL);
            } else if r.hovered() {
                ui.painter().rect_filled(rect, 0., HOVER);
            }
            let word = self.tr(name);
            let mut text = ui.painter().layout_no_wrap(word.clone(), FontId::proportional(14.5), Color32::WHITE);
            if name == "Home" || text.size().x + 34. > width {
                text = ui.painter().layout_no_wrap(String::new(), FontId::proportional(14.5), Color32::WHITE);
            }
            let all = if text.size().x > 0. { 28. + text.size().x } else { 20. };
            let start = rect.center().x - all / 2.;
            if let Some(image) = self.icon(icon) {
                let place = pos2(start + 10., rect.center().y);
                image.paint_at(ui, Rect::from_center_size(place, Vec2::splat(20.)));
            }
            ui.painter().galley(pos2(start + 28., rect.center().y - text.size().y / 2.), text, Color32::WHITE);
            r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, name == current, &word));
            if r.on_hover_text(word).clicked() {
                self.open_tab(name, &ctx);
            }
        }
        if self.home && self.pages.selected.is_none() {
            return;
        }
        let mut right = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::right_to_left(Align::Center)));
        self.pills(&mut right);
    }
    fn pills(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(38.);
        if self.enabled("reload_gcode") {
            if look::pill(ui, &self.tr("Reload from disk"), 150., true, [true, true]).on_hover_text("F5").clicked() {
                self.action("reload_gcode", &ctx);
            }
            return;
        }
        let kinds = self.print_kinds();
        let print = self.print_choice(&kinds);
        let word = PRINT.iter().find(|p| p.0 == print).unwrap().1;
        let on = self.print_enabled(print);
        let word = self.tr(word);
        let width = pill_width(ui, &word);
        if look::pill(ui, &word, width, on, [false, true]).clicked() {
            self.print_action(print, &ctx);
        }
        ui.add_space(2.);
        let list = look::pill(ui, "", 24., true, [true, false]);
        popup(&list, |ui| {
            for id in kinds {
                let word = PRINT.iter().find(|p| p.0 == id).unwrap().2;
                if ui.button(self.tr(word)).clicked() {
                    self.choose_print(id);
                    ui.close();
                }
            }
        });
        ui.add_space(15.);
        let (id, word) =
            if self.buttons.slice_all { ("slice_all", "Slice all") } else { ("slice_plate", "Slice plate") };
        let word = self.tr(word);
        let on = self.enabled(id) && (self.buttons.slice_all || !self.sliced());
        let width = pill_width(ui, &word);
        if look::pill(ui, &word, width, on, [false, true]).clicked() {
            self.action(id, &ctx);
        }
        ui.add_space(2.);
        let list = look::pill(ui, "", 24., true, [true, false]);
        popup(&list, |ui| {
            for (all, word) in [(true, "Slice all"), (false, "Slice plate")] {
                if ui.button(self.tr(word)).clicked() {
                    self.buttons.slice_all = all;
                    ui.close();
                }
            }
        });
    }
    /// The result for the plate is there already, or a check refused it. `MainFrame::get_enable_slice_status`
    fn sliced(&self) -> bool {
        let revision = self.editor.revision;
        self.notices.refused(revision)
            || self
                .output
                .as_ref()
                .is_some_and(|((sliced, _), out)| *sliced == revision && out.contains(self.editor.scene.current))
    }
    /// `MainFrame::set_print_button_to_default`: every other printer brings back its own default.
    fn print_choice(&self, kinds: &[&'static str]) -> &'static str {
        let config = &self.editor.scene.config;
        let remembered = self.desktop.flag("remember_print_action").then(|| {
            let last = self.desktop.config.settings["app"]["last_print_action"].as_str().unwrap_or_default();
            kinds.iter().copied().find(|id| action_key(id) == last)
        });
        let printer = config.string("printer_settings_id").unwrap_or_default();
        let chosen = self.buttons.print.as_ref().filter(|(of, id)| of == printer && kinds.contains(id));
        remembered.flatten().or(chosen.map(|c| c.1)).unwrap_or_else(|| {
            let host =
                ["print_host_webui", "print_host"].iter().any(|k| config.string(k).is_some_and(|v| !v.is_empty()));
            match (self.printer_kind(config).0, host, config.bool("use_3mf") == Some(true)) {
                (true, ..) => "print_plate",
                (_, true, _) => "send_gcode",
                (.., true) => "export_sliced_file",
                _ => "export_gcode",
            }
        })
    }
    fn choose_print(&mut self, id: &'static str) {
        let printer = self.editor.scene.config.string("printer_settings_id").unwrap_or_default();
        self.buttons.print = Some((printer.to_owned(), id));
        if self.desktop.flag("remember_print_action") {
            self.desktop.config.settings["app"]["last_print_action"] = action_key(id).into();
            self.desktop.dirty = true;
        }
    }
    /// `MainFrame::available_print_actions`
    fn print_kinds(&self) -> Vec<&'static str> {
        let config = &self.editor.scene.config;
        let bambu = self.printer_kind(config).0;
        if bambu {
            return vec!["print_plate", "print_all", "export_sliced_file", "export_all_archive", "export_gcode"];
        }
        let bundle = (config.bool("use_3mf") == Some(true)).then_some("export_sliced_file");
        ["send_gcode"].into_iter().chain(bundle).chain(["export_gcode"]).collect()
    }
    fn print_enabled(&self, id: &str) -> bool {
        match id {
            "send_gcode" => self.enabled("print_plate"),
            "print_all" => self.can_print_all(),
            _ => self.enabled(id),
        }
    }
    fn print_action(&mut self, id: &'static str, ctx: &Context) {
        match id {
            "send_gcode" => self.action("print_plate", ctx),
            "print_all" => self.print_all(ctx),
            "export_all_archive" => {
                if let Err(e) = self.save_file(id) {
                    self.message = e;
                }
            }
            _ => self.action(id, ctx),
        }
    }
}

/// The name of an action in the settings file.
fn action_key(id: &str) -> &str {
    if id == "export_all_archive" { "export_all_sliced_file" } else { id }
}
fn pill_width(ui: &Ui, word: &str) -> f32 {
    let text = ui.painter().layout_no_wrap(word.into(), FontId::proportional(look::TEXT), Color32::WHITE);
    (text.size().x + 30.).max(107.)
}
/// A list below a button.
pub fn popup(button: &Response, add: impl FnOnce(&mut Ui)) {
    Popup::menu(button).show(|ui| {
        let look = Look::of(ui);
        ui.set_min_width(200.);
        ui.style_mut().spacing.button_padding = vec2(8., 4.);
        let hovered = &mut ui.visuals_mut().widgets;
        for w in [&mut hovered.hovered, &mut hovered.active, &mut hovered.open] {
            w.weak_bg_fill = look.hover;
        }
        add(ui)
    });
}
/// The edges of a window without the frame of the system.
fn resize(ctx: &Context) {
    use eframe::egui::viewport::ResizeDirection;
    let (free, area, at) = ctx.input(|i| {
        let v = i.viewport();
        (!v.maximized.unwrap_or(false) && !v.fullscreen.unwrap_or(false), i.viewport_rect(), i.pointer.latest_pos())
    });
    let Some(at) = at.filter(|_| free) else { return };
    const EDGE: f32 = 4.;
    let (w, e) = (at.x < area.left() + EDGE, at.x > area.right() - EDGE);
    let (n, s) = (at.y < area.top() + EDGE, at.y > area.bottom() - EDGE);
    let (direction, cursor) = match (n, s, w, e) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast),
        (_, true, true, _) => (ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast),
        (true, ..) => (ResizeDirection::North, CursorIcon::ResizeNorth),
        (_, true, ..) => (ResizeDirection::South, CursorIcon::ResizeSouth),
        (_, _, true, _) => (ResizeDirection::West, CursorIcon::ResizeWest),
        (_, _, _, true) => (ResizeDirection::East, CursorIcon::ResizeEast),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}
