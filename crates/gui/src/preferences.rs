//! Preferences.cpp create_items. Rows are extracted by oracle/app_config/preferences.py.
use super::*;
use crate::look::Look;
use serde_json::json;

/// The size of the pages below the tabs (`DESIGN_WINDOW_SIZE` without the frame).
const SIZE: Vec2 = vec2(630., 613.);
/// `DESIGN_LEFT_MARGIN` and `DESIGN_TITLE_SIZE`.
const LEFT: f32 = 25.;
const LABEL: f32 = 280.;
const FIELD: f32 = 120.;

/// Kind, key, title, tooltip, the words behind the control and the unit in it.
fn rows() -> impl Iterator<Item = [&'static str; 6]> {
    include_str!("preferences.tsv").lines().filter_map(|line| {
        let mut fields = line.split('\t');
        match fields.next()? {
            "_WIN32" if !cfg!(windows) => return None,
            "__linux__" if !cfg!(target_os = "linux") => return None,
            _ => (),
        }
        let mut next = || fields.next().unwrap_or_default();
        Some([next(), next(), next(), next(), next(), next()])
    })
}
/// The tabs of `TabCtrl`: the chosen one bold over a line.
fn tabs(ui: &mut Ui, names: &[String], now: &mut usize) {
    let look = Look::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(SIZE.x, 35.), Sense::hover());
    let line = rect.bottom() - 1.;
    ui.painter().hline(rect.x_range(), line, Stroke::new(1., look.line));
    let mut x = rect.left() + 13.;
    for (i, name) in names.iter().enumerate() {
        let on = i == *now;
        let font = if on { look::bold(ui, look::TEXT) } else { FontId::proportional(look::TEXT) };
        let text = ui.painter().layout_no_wrap(name.clone(), font, if on { look.text } else { look.soft });
        let width = text.size().x;
        let place = Rect::from_min_size(pos2(x, rect.top() + 1.), vec2(width, 26.));
        let r = ui.interact(place.expand2(vec2(14., 4.)), ui.id().with(("tab", i)), Sense::click());
        r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, name));
        ui.painter().galley(pos2(x, place.center().y - text.size().y / 2.), text, look.text);
        if on {
            let under = Rect::from_min_max(pos2(x - 5., line - 2.), pos2(x + width + 5., line + 1.));
            ui.painter().rect_filled(under, 1., look::TEAL);
        }
        if r.clicked() {
            *now = i;
        }
        x += width + 29.;
    }
}
/// `StaticLine` with words: the head of a section.
fn head(ui: &mut Ui, text: &str) {
    let look = Look::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(SIZE.x, 31.), Sense::hover());
    let y = rect.center().y;
    let font = look::bold(ui, look::TEXT);
    let text = ui.painter().text(pos2(rect.left() + 15., y), Align2::LEFT_CENTER, text, font, look.text);
    let line = (text.right() + 8.)..=(rect.right() - 15.);
    ui.painter().hline(line, y + 1., Stroke::new(1., look.header));
}
/// The words behind a control or in front of it.
fn words(ui: &mut Ui, text: &str, tip: &str) {
    if !text.is_empty() {
        ui.add_space(5.);
        ui.label(text).tip(tip);
    }
}
/// A button of `ButtonType::Parameter`.
fn button(ui: &mut Ui, text: &str, tip: &str) -> bool {
    let look = Look::of(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(FIELD, 26.), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), text));
    let (fill, ink, edge) = look.choice_button(ui.is_enabled(), false, r.hovered(), r.has_focus());
    ui.painter().rect(rect, 4., fill, Stroke::new(1., edge), StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(look::TEXT), ink);
    r.tip(tip).clicked()
}
/// A `TextInput` with its unit, or a `SpinInput` when it has a `step` range.
/// Gives what was typed once the field is left, or the value after an arrow.
struct Entry<'a> {
    value: &'a str,
    width: f32,
    unit: &'a str,
    spin: Option<(u64, u64)>,
}
impl Entry<'_> {
    fn show(self, ui: &mut Ui, key: &str, tip: &str) -> Option<String> {
        let look = Look::of(ui);
        let id = Id::new(("preference", key));
        let (rect, hover) = ui.allocate_exact_size(vec2(self.width, 27.), Sense::hover());
        let fill = if ui.is_enabled() { look.panel } else { look.header };
        ui.painter().rect(rect, 0., fill, Stroke::new(1., look.line), StrokeKind::Inside);
        let font = FontId::proportional(look::TEXT * 12. / 14.);
        let unit = ui.painter().layout_no_wrap(self.unit.into(), font, look.soft);
        let end = rect.right() - 6. - unit.size().x;
        ui.painter().galley(pos2(end, rect.center().y - unit.size().y / 2. + 2.), unit, look.soft);
        let mut left = rect.left() + 5.;
        let mut result = None;
        if let Some((min, max)) = self.spin {
            let step = look::arrows(ui, rect, id);
            if step != 0 {
                let now = self.value.parse::<i64>().unwrap_or_default() + i64::from(step);
                result = Some(now.clamp(min as i64, max as i64).to_string());
                ui.data_mut(|d| d.remove::<String>(id));
            }
            left += 18.;
        }
        // A `SpinInput` shows a stored value outside its range as the nearest one inside it.
        let shown = match self.spin {
            Some((min, max)) => self.value.parse::<u64>().unwrap_or_default().clamp(min, max).to_string(),
            None => self.value.to_owned(),
        };
        let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or(shown);
        let place = Rect::from_min_max(pos2(left, rect.top() + 1.), pos2(end - 2., rect.bottom() - 1.));
        let edit = TextEdit::singleline(&mut text).id(id).frame(false).margin(vec2(0., 4.));
        let r = ui.place(place, edit.font(FontId::proportional(look::TEXT)).vertical_align(Align::Center));
        if r.has_focus() {
            ui.data_mut(|d| d.insert_temp(id, text.clone()));
        }
        if r.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(id));
            if let Some((min, max)) = self.spin {
                result = text.trim().parse::<u64>().ok().map(|v| v.clamp(min, max).to_string());
            } else {
                result = Some(text);
            }
        }
        if r.has_focus() || hover.hovered() {
            ui.painter().rect_stroke(rect, 0., Stroke::new(1., look::TEAL), StrokeKind::Inside);
        }
        hover.union(r).tip(tip);
        result
    }
}
/// The number that `create_item_decimal_input` and the orbit speed keep of what was typed.
fn decimal(typed: &str, min: f64, max: f64, digits: usize) -> Option<String> {
    let value = typed.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
    Some(format!("{:.digits$}", value.clamp(min, max)))
}
/// The digits of what was typed, as the filtered fields take them.
fn digits(typed: &str) -> String {
    typed.chars().filter(char::is_ascii_digit).collect()
}
fn spin_range(key: &str) -> (u64, u64) {
    match key {
        "drc_bits" => (8, 30),
        "filaments_area_preferred_count" => (8, 99),
        "speed_dial_recent_count" => (0, 10),
        "plugin_pages_visible_count" => (1, 10),
        "opengl_fps_cap" => (0, 240),
        "preview_dim_previous_layers_brightness" => (0, 99),
        _ => (0, 999),
    }
}
fn choices(key: &str) -> &'static [&'static str] {
    match key {
        "group_filament_presets" => &["All", "None", "By type", "By vendor"],
        "sync_ams_filament_mode" => &["Filament & Color", "Color only"],
        "region" => &["Asia-Pacific", "China", "Europe", "North America", "Others"],
        "project_load_behaviour" => &["Load All", "Ask When Relevant", "Always Ask", "Load Geometry Only"],
        "opengl_realistic_shadows" => &["Off", "Static", "Orbit"],
        "opengl_antialiasing_samples" => &["Disabled", "2x", "4x", "8x", "16x"],
        "auto_calculate_flush" => &["All", "Color", "None"],
        "default_page" => &["Home", "Prepare"],
        "use_inches" => &["Metric", "Imperial"],
        "camera_navigation_style" => &["Default", "Touchpad"],
        "left_mouse_drag_action" | "middle_mouse_drag_action" | "right_mouse_drag_action" => &["None", "Pan", "Rotate"],
        "log_severity_level" => &["fatal", "error", "warning", "info", "debug", "trace"],
        _ => &[],
    }
}
impl App {
    pub fn preferences(&mut self, ctx: &Context) {
        #[cfg(target_os = "linux")]
        if self.desktop.integration {
            let modal =
                Modal::new(Id::new("desktop integration")).show(ctx, |ui| {
                    crate::controls::title(ui, self.tr("Desktop Integration"));
                    ui.label(self.tr(
                        "Install a desktop entry and set OrcaSlicer as the default for 3D models and slicer links?",
                    ));
                    crate::controls::answers(ui, |ui| {
                        if crate::controls::main(ui, true, self.tr("Install")).clicked() {
                            self.message = match associations::install(&self.root) {
                                Ok(()) => self.tr("Desktop integration completed successfully.").to_string(),
                                Err(e) => e.to_string(),
                            };
                            self.desktop.integration = false;
                        }
                        if crate::controls::other(ui, true, self.tr("Cancel")).clicked() {
                            self.desktop.integration = false;
                        }
                    });
                });
            if modal.should_close() {
                self.desktop.integration = false;
            }
        }
        if self.desktop.about {
            let logo = self.icon("OrcaSlicer");
            Window::new(self.tr("About OrcaSlicer")).open(&mut self.desktop.about).show(ctx, |ui| {
                ui.set_max_width(480.);
                if let Some(image) = logo {
                    ui.add(image.fit_to_exact_size(vec2(80., 80.)));
                }
                ui.heading(concat!("OrcaSlicer ", env!("CARGO_PKG_VERSION")));
                if ui.button(self.cat.tr("Copy version")).clicked() {
                    ctx.copy_text(format!("{} {}", self.cat.tr("Version"), env!("CARGO_PKG_VERSION")));
                }
                ui.label(self.cat.tr("Orca Slicer is based on PrusaSlicer and BambuStudio"));
                ui.label(self.cat.tr("Copyright(C) 2026 OrcaSlicer Pte Ltd All Rights Reserved"));
                ui.hyperlink_to(
                    self.cat.tr("GNU Affero General Public License, version 3"),
                    "https://www.gnu.org/licenses/agpl-3.0.html",
                );
                ui.hyperlink("https://github.com/OrcaSlicer/OrcaSlicer");
            });
        }
        if self.desktop.info {
            Window::new(self.tr("System Info")).open(&mut self.desktop.info).show(ctx, |ui| {
                ui.monospace(&self.desktop.system);
                if ui.button(self.cat.tr("Copy to clipboard")).clicked() {
                    ctx.copy_text(self.desktop.system.clone());
                }
            });
        }
        if !self.desktop.preferences {
            return;
        }
        let names: Vec<String> = rows().filter(|v| v[0] == "tab").map(|v| self.tr(v[2])).collect();
        let shown = Modal::new(Id::new("preferences")).margin(0).show(ctx, |ui| {
            crate::controls::title(ui, self.tr("Preferences"));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(SIZE.x);
            ui.visuals_mut().clip_rect_margin = 0.;
            let height = SIZE.y.min(ui.ctx().content_rect().height() - 90.);
            tabs(ui, &names, &mut self.desktop.tab);
            let area = ScrollArea::vertical().id_salt(self.desktop.tab);
            area.max_height(height - 35.).min_scrolled_height(height - 35.).auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0., 4.);
                let mut tab = 0;
                for row in rows() {
                    if row[0] == "tab" {
                        tab += 1;
                    } else if tab == self.desktop.tab + 1 {
                        if row[0] == "title" {
                            head(ui, &self.tr(row[2]));
                        } else {
                            self.preference_row(ui, row);
                        }
                    }
                }
                ui.add_space(10.);
            });
        });
        if shown.should_close() {
            self.desktop.preferences = false;
        }
    }
    fn tr_unit(&self, unit: &str) -> String {
        if unit.is_empty() { String::new() } else { self.tr(unit) }
    }
    fn preference_row(&mut self, ui: &mut Ui, row: [&'static str; 6]) {
        let [_, key, title, tip, ..] = row;
        let enabled = match key {
            "opengl_skip_identical_frames" => self.desktop.flag("opengl_scene_cache"),
            "sync_user_preset" | "cloud_providers" => !self.desktop.flag("stealth_mode"),
            "speed_dial_recent_count" => self.desktop.flag("enable_speed_dial"),
            "preview_dim_previous_layers_brightness" => self.desktop.flag("preview_dim_previous_layers"),
            _ => true,
        };
        let name = self.tr(title);
        // The title is the tooltip of a row without one of its own.
        let tip = if tip.is_empty() { name.clone() } else { self.tr(&tip.replace("\\n", "\n")) };
        let font = FontId::proportional(look::TEXT);
        let text = ui.painter().layout(name, font, Look::of(ui).text, LABEL);
        let height = 29. + 21. * (text.rows.len().max(1) - 1) as f32;
        let (rect, _) = ui.allocate_exact_size(vec2(SIZE.x, height), Sense::hover());
        let layout = Layout::left_to_right(Align::Center);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
        ui.add_space(LEFT);
        let (place, label) = ui.allocate_exact_size(vec2(LABEL, height), Sense::hover());
        label.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text.text()));
        let ink = Look::of(&ui).text;
        ui.painter().galley(pos2(place.left(), place.center().y - text.size().y / 2.), text, ink);
        label.tip(&tip);
        ui.add_space(5.);
        if !enabled {
            ui.disable();
        }
        ui.spacing_mut().interact_size.y = 27.;
        self.preference(&mut ui, row, &tip);
    }
    fn preference(&mut self, ui: &mut Ui, row: [&'static str; 6], tip: &str) {
        let [kind, key, title, _, note, unit] = row;
        let (note, unit) = (if note.is_empty() { String::new() } else { self.tr(note) }, self.tr_unit(unit));
        let d = &mut self.desktop;
        let value = &d.config.settings["app"][key];
        let mut next = value.clone();
        let list = |ui: &mut Ui, key: &str, selected: String, add: &mut dyn FnMut(&mut Ui)| {
            let combo = ComboBox::from_id_salt(key).width(FIELD).selected_text(selected);
            combo.show_ui(ui, add).response.tip(tip);
        };
        match kind {
            _ if key == "preview_default_view_type" => {
                let names = [("auto", "Automatic"), ("last", "Last used")].into_iter().chain(
                    preview::VIEW_NAMES
                        .iter()
                        .map(|v| v.1)
                        .zip(orca_gcode_viewer::widget::VIEWS_MENU.iter().map(|v| v.1)),
                );
                let selected = names.clone().find(|v| v.0 == d.text(key)).map_or("Automatic", |v| v.1);
                let selected = self.cat.tr(selected).to_owned();
                list(ui, key, selected, &mut |ui| {
                    for (k, name) in names.clone() {
                        if crate::controls::row(ui, k == d.text(key), self.cat.tr(name)).clicked() {
                            next = json!(k)
                        }
                    }
                });
            }
            "language_combobox" => {
                let now = self.languages.iter().find(|v| v.0 == self.cat.code).map_or("English", |v| v.1);
                list(ui, key, now.to_owned(), &mut |ui| {
                    for &(code, name) in &self.languages {
                        if crate::controls::row(ui, code == self.cat.code, name).clicked() {
                            match Language::load(&self.root, code) {
                                Ok(lang) => {
                                    self.cat = lang;
                                    next = json!(code);
                                }
                                Err(e) => self.message = e,
                            }
                        }
                    }
                });
            }
            "button" if title == "Keyboard shortcuts" => {
                if button(ui, &format!("{}...", self.cat.tr(unit.as_str())), tip) {
                    self.keys = true;
                }
            }
            "button" if title == "3D scene benchmark" => {
                if button(ui, &format!("{unit} ..."), tip) {
                    d.preferences = false;
                    self.start_benchmark();
                    return;
                }
            }
            "button" if title == "Network test" => {
                if button(ui, &format!("{unit} ..."), tip) {
                    self.open_network_test();
                    return;
                }
            }
            "button" => {
                if button(ui, &unit, tip) {
                    if key == "sync_after_load_file_show_flag" {
                        if let Some(app) = d.config.settings["app"].as_object_mut() {
                            app.remove(key);
                        }
                        d.dirty = true;
                        return;
                    }
                    next = json!("");
                }
            }
            "checkbox" | "darkmode" | "backup" | "auto_reslice" | "bambu_cloud" => {
                let mut checked =
                    if kind == "bambu_cloud" { d.text(key).split(';').any(|v| v == "bbl") } else { d.flag(key) };
                let r = crate::controls::tick(ui, &mut checked, "");
                let changed = r.changed();
                r.tip(tip);
                if changed {
                    next = if kind == "bambu_cloud" {
                        json!(if checked { "orca;bbl" } else { "orca" })
                    } else if kind == "darkmode" || key == "recent_models" {
                        json!(u8::from(checked).to_string())
                    } else {
                        json!(checked)
                    };
                    if kind == "darkmode" {
                        self.dark = checked
                    }
                }
                words(ui, &note, tip);
                if matches!(kind, "backup" | "auto_reslice") {
                    let name = if kind == "backup" { "backup_interval" } else { "auto_slice_change_delay_seconds" };
                    let now = d.text(name).to_owned();
                    ui.add_space(5.);
                    let unit = self.cat.tr("sec");
                    let entry = Entry { value: &now, width: 97., unit, spin: None };
                    let typed = ui.add_enabled_ui(checked, |ui| entry.show(ui, name, tip)).inner;
                    if let Some(seconds) = typed.map(|t| digits(&t))
                        && seconds != now
                    {
                        d.config.settings["app"][name] = json!(seconds);
                        d.dirty = true;
                    }
                }
            }
            "orbit" | "decimal_input" => {
                let (min, max, places) = match key {
                    "linear_deflection" => (0.001, 0.1, 3),
                    "angle_deflection" => (0.01, 1., 2),
                    _ => (0.05, 2., 2),
                };
                let entry = Entry { value: d.text(key), width: FIELD, unit: &unit, spin: None };
                if let Some(typed) = entry.show(ui, key, tip)
                    && typed != d.text(key)
                    && let Some(kept) = decimal(&typed, min, max, places)
                {
                    next = json!(kept)
                }
                words(ui, &note, tip);
            }
            "input" | "spinctrl" => {
                let spin = (kind == "spinctrl").then(|| spin_range(key));
                let entry = Entry { value: d.text(key), width: FIELD, unit: &unit, spin };
                if let Some(typed) = entry.show(ui, key, tip) {
                    next = json!(digits(&typed))
                }
                words(ui, &note, tip);
            }
            _ if !choices(key).is_empty() => {
                let names = choices(key);
                let stored: &[&str] = match key {
                    "log_severity_level" | "region" => names,
                    "project_load_behaviour" => &["load_all", "ask_when_relevant", "always_ask", "load_geometry_only"],
                    "opengl_realistic_shadows" => &["off", "static", "orbit"],
                    "opengl_antialiasing_samples" => &["0", "2", "4", "8", "16"],
                    "auto_calculate_flush" => &["all", "color change", "disabled"],
                    _ => &["0", "1", "2", "3"],
                };
                let index = stored.iter().position(|&v| v == d.text(key)).unwrap_or_default();
                let cat = &self.cat;
                let shown = |i: usize| {
                    let text = cat.tr(names.get(i).copied().unwrap_or_default());
                    match (key, i) {
                        ("use_inches", 0) => format!("{text} (mm, g)"),
                        ("use_inches", _) => format!("{text} (in, oz)"),
                        _ => text.to_owned(),
                    }
                };
                list(ui, key, shown(index), &mut |ui| {
                    for (i, value) in stored.iter().enumerate().take(names.len()) {
                        if crate::controls::row(ui, i == index, shown(i)).clicked() {
                            next = json!(value);
                        }
                    }
                });
            }
            "downloads" => {
                let path = d.text(key).to_owned();
                if button(
                    ui,
                    &format!("{}...", self.cat.tr("Browse")),
                    self.cat.tr("Choose folder for downloaded items"),
                ) {
                    match crate::dialog::folder() {
                        Ok(Some(folder)) => next = json!(folder.to_string_lossy()),
                        Ok(None) => (),
                        Err(e) => self.message = e,
                    }
                }
                ui.add_space(10.);
                let soft = RichText::new(&path).color(Color32::from_gray(0xac));
                ui.allocate_ui(vec2(FIELD, 27.), |ui| ui.add(Label::new(soft).truncate()).tip(path.as_str()));
            }
            _ => {
                let now = if d.text(key).is_empty() { self.cat.tr("Not available") } else { d.text(key) }.to_owned();
                ui.add_enabled_ui(false, |ui| list(ui, key, now.clone(), &mut |_| ()));
            }
        }
        if d.config.settings["app"][key] != next {
            #[cfg(windows)]
            if key.starts_with("associate_")
                && let Err(error) = associations::set_extension(key, next == true)
            {
                self.message = error.to_string();
                return;
            }
            d.config.settings["app"][key] = next;
            if key == "max_recent_count" {
                d.limit_history();
            }
            if key == "developer_mode" {
                self.settings.mode = d.effective_mode();
            }
            if key.starts_with("preview_") {
                self.preview.apply_preferences(d)
            }
            d.dirty = true;
        }
    }
}

impl App {
    pub fn statistics(&mut self, ctx: &Context, start: std::time::Instant) {
        let d = &mut self.desktop;
        let fps = d.flag("opengl_show_fps_overlay");
        let timings = d.flag("opengl_show_render_timings");
        if !fps && !timings {
            return;
        }
        let since = d.frame_start.get_or_insert(start);
        d.frames += 1;
        let dt = since.elapsed().as_secs_f32();
        if dt >= 0.5 {
            d.fps = d.frames as f32 / dt;
            d.frames = 0;
            *since = start;
        }
        Area::new(Id::new("frame-stats")).anchor(Align2::RIGHT_BOTTOM, [-10., -12.]).interactable(false).show(
            ctx,
            |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    if fps {
                        ui.monospace(format!("{:.1} FPS", d.fps));
                    }
                    if timings {
                        ui.monospace(format!("CPU {:.2} ms", start.elapsed().as_secs_f32() * 1000.));
                    }
                });
            },
        );
        let limit = d.number("opengl_fps_cap", 0);
        if limit == 0 {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(1. / limit as f64));
        }
    }
}

#[test]
fn typed_numbers_are_kept_as_preferences_cpp_keeps_them() {
    assert_eq!(decimal("5", 0.05, 2., 2).as_deref(), Some("2.00"));
    assert_eq!(decimal("0.0001", 0.001, 0.1, 3).as_deref(), Some("0.001"));
    assert_eq!(decimal("x", 0.001, 0.1, 3), None);
    assert_eq!(digits(" 1a8 s"), "18");
}
#[test]
fn rows_carry_the_originals_tooltips_notes_and_units() {
    let row = |key: &str| rows().find(|r| r[1] == key).unwrap();
    // Only Linux has this setting.
    assert_eq!(rows().any(|r| r[1] == "window_buttons_on_left"), cfg!(target_os = "linux"));
    if cfg!(target_os = "linux") {
        assert_eq!(row("window_buttons_on_left")[3..5], ["", "(Requires restart)"]);
    }
    assert_eq!(row("group_filament_presets")[3], "Group user filament presets based on selection");
    assert_eq!(row("opengl_fps_cap")[4..], ["(0 = unlimited)", "FPS"]);
    assert_eq!(row("drc_bits")[5], "bits");
    assert_eq!(row("linear_deflection")[5], "mm");
}
