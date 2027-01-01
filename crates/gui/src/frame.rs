//! The window frame of the original: BBLTopbar, the tabs of Notebook and the two button pairs of MainFrame.
use crate::controls::Tip;
use crate::look::{self, Look, TITLE, TOPBAR_CLOSE_HOVER, TOPBAR_DISABLED, TOPBAR_DIVIDER, TOPBAR_HOVER};
use crate::*;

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
    pub slice_all: bool,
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
        bar.frame(Frame::NONE.fill(Look::new(self.dark).tabs())).show(ctx, |ui| self.tab_bar(ui));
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
        let name = if self.dirty() { format!("*{name}") } else { name };
        let font = FontId::proportional(12.);
        let middle = pos2(bar.center().x + 116., bar.center().y);
        ui.painter().text(middle, Align2::CENTER_CENTER, &name, font, Color32::WHITE);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
        let ui = &mut inner;
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(10.);
        let file = self.bar_button(ui, "topbar_file", Some("File"), true);
        popup(&file, 260., |ui| self.file_items(ui));
        ui.add_space(4.);
        let menu = self.bar_button(ui, "topbar_dropdown", None, true);
        popup(&menu, 226., |ui| self.more_items(ui));
        ui.add_space(6.);
        let line = ui.cursor().left();
        ui.painter().vline(line, bar.top() + 6.0..=bar.bottom() - 6., Stroke::new(1., TOPBAR_DIVIDER));
        ui.add_space(19.);
        for (id, icon, tip) in [
            ("save_project", "topbar_save", "Save Project"),
            ("undo", "topbar_undo", "Undo"),
            ("redo", "topbar_redo", "Redo"),
        ] {
            let design = self.design_shown() && id != "save_project";
            let on = self.enabled(id) && (id == "save_project" || design || !self.home && !self.preview.active);
            // `EnableUndoRedoItems` switches both together.
            let icon = if on || !design && !self.home && !self.preview.active || id == "save_project" {
                icon.to_owned()
            } else {
                format!("{icon}_inactive")
            };
            let tip = self.tr(tip);
            if self.bar_button(ui, &icon, None, on).tip(tip).clicked() {
                self.action(id, &ctx);
            }
            ui.add_space(5.5);
        }
        ui.add_space(1.);
        let on = !self.home && !self.preview.active && self.job.is_none();
        let icon = if on { "calib_sf" } else { "calib_sf_inactive" };
        let calibration = self.bar_button(ui, icon, Some("Calibration"), on);
        if on {
            popup(&calibration, 200., |ui| self.calibration_menu(ui));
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
                right.painter().rect_filled(
                    rect,
                    0.,
                    if icon == "topbar_close" { TOPBAR_CLOSE_HOVER } else { TOPBAR_HOVER },
                );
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
        let colour = if on { Color32::WHITE } else { TOPBAR_DISABLED };
        let text = word.as_ref().map(|w| ui.painter().layout_no_wrap(w.clone(), FontId::proportional(12.), colour));
        let width = 30. + text.as_ref().map_or(0., |t| t.size().x + 3.);
        let sense = if on { Sense::click() } else { Sense::hover() };
        let (rect, r) = ui.allocate_exact_size(vec2(width, 26.), sense);
        if Popup::is_id_open(ui.ctx(), Popup::default_response_id(&r)) {
            ui.painter().rect_filled(rect, 0., Look::of(ui).accent());
        } else if on && r.hovered() {
            ui.painter().rect_filled(rect, 0., TOPBAR_HOVER);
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
        if cfg!(target_os = "macos")
            && self.menu_item(ui, "New Window", "", "", !self.desktop.flag("single_instance"))
            && let Err(e) = std::env::current_exe().and_then(|path| std::process::Command::new(path).spawn())
        {
            self.message = e.to_string();
        }
        self.menu_action(ui, "new_project", "New Project", "", false);
        self.menu_action(ui, "open_project", "Open Project", "menu_open", true);
        let recent = self.desktop.recent();
        submenu(ui, &self.tr("Recent files"), self.enabled("open_project") && !recent.is_empty(), |ui| {
            for p in recent.into_iter().map(PathBuf::from) {
                if self.menu_row(ui, &p.to_string_lossy(), "", "", true).clicked() {
                    ui.close();
                    self.request(files::Next::Open(p), ui.ctx());
                }
            }
        });
        self.menu_action(ui, "save_project", "Save Project", "menu_save", false);
        self.menu_action(ui, "save_project_as", "Save Project as", "menu_save", true);
        menu_separator(ui);
        self.menu_action(ui, "publish_3mf", "Publish 3MF", "menu_publish", true);
        menu_separator(ui);
        submenu(ui, &self.tr("Import"), true, |ui| self.import_items(ui));
        submenu(ui, &self.tr("Export"), true, |ui| self.export_items(ui));
        menu_separator(ui);
        self.menu_action(ui, "quit", "Quit", "menu_exit", false);
    }
    fn more_items(&mut self, ui: &mut Ui) {
        let edit = self.cat.context("Menu", "Edit").to_owned();
        submenu(ui, &edit, true, |ui| self.edit_items(ui));
        submenu(ui, &self.tr("View"), true, |ui| self.view_items(ui));
        self.menu_action(ui, "preferences", "Preferences", "", false);
        menu_separator(ui);
        self.menu_action(ui, "speed_dial", "Open Speed Dial", "", false);
        menu_separator(ui);
        if self.menu_item(ui, "Preset Bundle", "", "", self.settings.bundle.is_some()) {
            self.open_bundles();
        }
        let account = self.cloud_name().is_some() && !self.desktop.flag("stealth_mode");
        if self.menu_item(ui, "Sync Presets", "", "", account) {
            self.notices.regular("Syncing presets from cloud\u{2026}".into());
            self.cloud_sync(ui.ctx());
        }
        menu_separator(ui);
        if self.menu_item(ui, "Plugins", "", "", true) {
            self.open_plugins();
        }
        menu_separator(ui);
        submenu(ui, &self.tr("Help"), true, |ui| self.help_items(ui));
    }
    fn edit_items(&mut self, ui: &mut Ui) {
        for (id, label, icon) in [
            ("undo", "Undo", "menu_undo"),
            ("redo", "Redo", "menu_redo"),
            ("", "", ""),
            ("cut", "Cut", "menu_cut"),
            ("copy", "Copy", "menu_copy"),
            ("paste", "Paste", "menu_paste"),
            ("delete_selected", "Delete Selected", "menu_remove"),
            ("delete_all", "Delete All", "menu_remove"),
            ("", "", ""),
            ("clone_selected", "Clone Selected", "menu_remove"),
            ("", "", ""),
            ("duplicate_plate", "Duplicate Current Plate", "menu_remove"),
            ("", "", ""),
            ("select_all", "Select All", ""),
            ("deselect_all", "Deselect All", ""),
        ] {
            if id.is_empty() {
                menu_separator(ui);
            } else {
                self.menu_action(ui, id, label, icon, false);
            }
        }
    }
    pub(super) fn menu_action(&mut self, ui: &mut Ui, id: &'static str, label: &str, icon: &str, dots: bool) {
        let label = self.tr(label);
        let label = if dots { format!("{label}...") } else { label };
        let key = menu_shortcut(id);
        if self.menu_row(ui, &label, &key, icon, self.enabled(id)).clicked() {
            ui.close();
            self.action(id, ui.ctx());
        }
    }
    pub(super) fn menu_item(&mut self, ui: &mut Ui, label: &str, key: &str, icon: &str, on: bool) -> bool {
        let label = label.strip_suffix("...").map_or_else(|| self.tr(label), |label| format!("{}...", self.tr(label)));
        if self.menu_row(ui, &label, key, icon, on).clicked() {
            ui.close();
            true
        } else {
            false
        }
    }
    pub(super) fn menu_row(&mut self, ui: &mut Ui, label: &str, key: &str, icon: &str, on: bool) -> Response {
        let (rect, response) = menu_label(ui, label, key, on);
        if !icon.is_empty() {
            self.menu_icon(ui, rect, icon, on);
        }
        response
    }
    /// An icon keeps its own colours, like the original's bitmaps; a disabled one is grey.
    pub(super) fn menu_icon(&mut self, ui: &Ui, row: Rect, icon: &str, on: bool) {
        let name = if on { icon.to_owned() } else { format!("{icon}:white") };
        if let Some(image) = self.icon(&name) {
            let image = if on { image } else { image.tint(Look::of(ui).menu_disabled()) };
            image.paint_at(ui, Rect::from_center_size(row.left_center() + vec2(12., 0.), Vec2::splat(16.)));
        }
    }
    fn tab_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let bar = ui.max_rect();
        let current = self.tab();
        // `MainFrame::show_option`: the Design tab has no slicing buttons.
        if !self.home || !matches!(current, "Home" | "Design") {
            let mut right = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::right_to_left(Align::Center)));
            self.pills(&mut right);
            self.pills_width = bar.right() - right.min_rect().left();
        }
        let tabs = self.tabs();
        // `MainFrame::fit_tab_labels`: the last ones lose their word until the buttons have room.
        let room = bar.width() - self.pills_width - 15.;
        let worded = (0..tabs.len())
            .rev()
            .find(|&n| 49. + 163. * n as f32 + 49. * ((tabs.len() - 1 - n) as f32) < room)
            .unwrap_or_default();
        let mut left = bar.left();
        for (i, (name, icon)) in tabs.into_iter().enumerate() {
            let width = if i == 0 || i > worded { 49. } else { 163. };
            let rect = Rect::from_min_size(pos2(left, bar.top()), vec2(width, bar.height()));
            left += width;
            let r = ui.interact(rect, Id::new(("tab", name)), Sense::click());
            if name == current {
                ui.painter().rect_filled(rect, 0., Look::of(ui).accent());
            } else if r.hovered() {
                ui.painter().rect_filled(rect, 0., TOPBAR_HOVER);
            }
            let word = self.tr(name);
            let mut text = ui.painter().layout_no_wrap(word.clone(), FontId::proportional(14.5), Color32::WHITE);
            if width < 163. || text.size().x + 34. > width {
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
            if r.tip(word).clicked() {
                self.open_tab(name, &ctx);
            }
        }
    }
    fn pills(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(38.);
        if self.enabled("reload_gcode") {
            if look::pill(
                ui,
                &self.tr("Reload from disk"),
                pill_width(ui, &self.tr("Reload from disk")),
                true,
                [true, true],
            )
            .tip("F5")
            .clicked()
            {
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
        popup(&list, 200., |ui| {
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
        let on = self.enabled(id);
        let width = pill_width(ui, &word);
        let slice = look::pill(ui, &word, width, on, [false, true]);
        if slice.clicked() {
            self.action(id, &ctx);
        }
        if cfg!(not(target_os = "linux")) && !Popup::is_any_open(&ctx) {
            self.grouping_popup(&ctx, &slice);
        }
        ui.add_space(2.);
        let list = look::pill(ui, "", 24., true, [true, false]);
        popup(&list, 200., |ui| {
            for (all, word) in [(true, "Slice all"), (false, "Slice plate")] {
                if ui.button(self.tr(word)).clicked() {
                    self.buttons.slice_all = all;
                    ui.close();
                }
            }
        });
    }
    /// The result for the plate is there already, or a check refused it. `MainFrame::get_enable_slice_status`
    pub(super) fn sliced(&self) -> bool {
        let revision = self.editor.revision;
        self.notices.refused(revision, self.editor.scene.current)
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
            // The settings of the scene come without the address.
            let edited = self.settings.bundle.as_ref().and_then(|b| b.printers.edited.as_ref());
            let known = |k: &&str| edited.and_then(|p| p.config.string(k)).is_some_and(|v| !v.is_empty());
            let host = ["print_host_webui", "print_host"].iter().any(known);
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
        if self.preview.active
            && self.preview.all
            && matches!(id, "print_plate" | "send_gcode" | "export_gcode" | "export_sliced_file")
        {
            return false;
        }
        match id {
            "send_gcode" => self.can_send(),
            "print_all" => self.can_print_all(),
            "export_gcode" => self.enabled("export_toolbar_gcode"),
            _ => self.enabled(id),
        }
    }
    fn print_action(&mut self, id: &'static str, ctx: &Context) {
        match id {
            "send_gcode" => self.action("print_plate", ctx),
            "print_all" => self.print_all(ctx),
            "export_all_archive" | "export_gcode" => {
                let id = if id == "export_gcode" { "export_toolbar_gcode" } else { id };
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
    text.size().x + 38.
}
pub(super) fn menu_shortcut(id: &str) -> String {
    let key = shortcuts().find(|row| row.0 == id).map_or("", |row| row.2);
    match id {
        "deselect_all" => "Esc".into(),
        _ if key == "SPACE" => "Space".into(),
        _ => key.replace("Ctrl+Shift+", "Shift+Ctrl+").replace("DELETE", "Del"),
    }
}

pub(super) fn menu_style(ui: &mut Ui, width: f32) {
    ui.set_min_width(width);
    ui.spacing_mut().item_spacing.y = 0.;
    ui.spacing_mut().interact_size.y = 27.;
    ui.spacing_mut().button_padding = vec2(8., 2.);
    // The boxes of the menus that open from it
    ui.spacing_mut().menu_margin = Margin::symmetric(0, 3);
    let look = Look::of(ui);
    let visuals = ui.visuals_mut();
    visuals.window_fill = look.menu_fill();
    visuals.window_stroke = Stroke::new(1., look.menu_border());
    visuals.menu_corner_radius = CornerRadius::ZERO;
    visuals.popup_shadow = Shadow::NONE;
}

pub(super) fn menu_label(ui: &mut Ui, label: &str, key: &str, on: bool) -> (Rect, Response) {
    let look = Look::of(ui);
    let colour = if on { look.text } else { look.menu_disabled() };
    let font = FontId::proportional(look::TEXT);
    let label_galley = ui.painter().layout_no_wrap(label.into(), font.clone(), colour);
    let key_galley = ui.painter().layout_no_wrap(key.into(), font, look.menu_disabled());
    let text_width = label_galley.size().x + if key.is_empty() { 0. } else { key_galley.size().x + 20. };
    let width = ui.min_rect().width().max(40. + text_width);
    let (rect, r) = ui.allocate_exact_size(vec2(width, 27.), if on { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, label));
    if on && (r.hovered() || r.has_focus()) {
        ui.painter().rect_filled(rect, 0., look.hover);
    }
    let at = |x, height| pos2(x, rect.center().y - height / 2.);
    ui.painter().galley(at(rect.left() + 26., label_galley.size().y), label_galley, colour);
    ui.painter().galley(
        at(rect.right() - 8. - key_galley.size().x, key_galley.size().y),
        key_galley,
        look.menu_disabled(),
    );
    (rect, r)
}

pub(super) fn submenu(ui: &mut Ui, label: &str, on: bool, add: impl FnOnce(&mut Ui)) -> Option<Rect> {
    let (rect, response) = menu_label(ui, label, "", on);
    let look = Look::of(ui);
    let middle = rect.right_center() - vec2(10., 0.);
    let points = [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)].map(|d| middle + d);
    ui.painter().add(Shape::line(points.to_vec(), Stroke::new(1.5, if on { look.text } else { look.menu_disabled() })));
    if on {
        eframe::egui::containers::menu::SubMenu::new().show(ui, &response, |ui| {
            menu_style(ui, 225.);
            add(ui);
        });
    }
    Some(rect)
}

pub(super) fn menu_separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.min_rect().width(), 1.), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1., Look::of(ui).menu_separator()));
}

/// A list below a button.
fn popup(button: &Response, width: f32, add: impl FnOnce(&mut Ui)) {
    let look = Look::new(button.ctx.style().visuals.dark_mode);
    let frame = Frame::new()
        .fill(look.menu_fill())
        .stroke(Stroke::new(1., look.menu_border()))
        .inner_margin(Margin::symmetric(0, 3));
    Popup::menu(button).gap(2.).frame(frame).show(|ui| {
        menu_style(ui, width);
        add(ui);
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
