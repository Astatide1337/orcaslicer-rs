//! Preferences.cpp create_items. Rows are extracted by oracle/app_config/preferences.py.
use super::*;
use serde_json::json;

fn rows() -> impl Iterator<Item = [&'static str; 4]> {
    include_str!("preferences.tsv").lines().filter_map(|line| {
        let mut fields = line.split('\t');
        match fields.next()? {
            "_WIN32" if !cfg!(windows) => return None,
            "__linux__" if !cfg!(target_os = "linux") => return None,
            _ => (),
        }
        Some([fields.next()?, fields.next()?, fields.next()?, fields.next()?])
    })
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
            Modal::new(Id::new("desktop integration")).show(ctx, |ui| {
                ui.heading(self.tr("Desktop Integration"));
                ui.label(
                    self.tr(
                        "Install a desktop entry and set OrcaSlicer as the default for 3D models and slicer links?",
                    ),
                );
                ui.horizontal(|ui| {
                    if ui.button(self.tr("Install")).clicked() {
                        self.message = match associations::install(&self.root) {
                            Ok(()) => self.tr("Desktop integration completed successfully.").to_string(),
                            Err(e) => e.to_string(),
                        };
                        self.desktop.integration = false;
                    }
                    if ui.button(self.tr("Cancel")).clicked() {
                        self.desktop.integration = false;
                    }
                });
            });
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
                if ui.button(self.cat.tr("Copy to Clipboard")).clicked() {
                    ctx.copy_text(self.desktop.system.clone());
                }
            });
        }
        if !self.desktop.preferences {
            return;
        }
        let mut open = true;
        Window::new(self.tr("Preferences"))
            .id(Id::new("preferences"))
            .open(&mut open)
            .default_size([680., 530.])
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, [_, _, title, _]) in rows().filter(|v| v[0] == "tab").enumerate() {
                        ui.selectable_value(&mut self.desktop.tab, i, self.cat.tr(title));
                    }
                });
                ui.separator();
                ScrollArea::vertical().id_salt(self.desktop.tab).show(ui, |ui| {
                    let mut tab = 0;
                    for [kind, key, title, tip] in rows() {
                        if kind == "tab" {
                            tab += 1;
                            continue;
                        }
                        if tab != self.desktop.tab + 1 {
                            continue;
                        }
                        if kind == "title" {
                            ui.add_space(8.);
                            ui.strong(self.tr(title));
                            ui.separator();
                            continue;
                        }
                        let enabled = match key {
                            "opengl_skip_identical_frames" => self.desktop.flag("opengl_scene_cache"),
                            "sync_user_preset" | "cloud_providers" => !self.desktop.flag("stealth_mode"),
                            "speed_dial_recent_count" => self.desktop.flag("enable_speed_dial"),
                            "preview_dim_previous_layers_brightness" => {
                                self.desktop.flag("preview_dim_previous_layers")
                            }
                            _ => true,
                        };
                        ui.add_enabled_ui(enabled, |ui| {
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(vec2(310., 24.), Layout::top_down(Align::Min), |ui| {
                                    ui.set_width(310.);
                                    ui.add(Label::new(self.tr(title)).wrap())
                                        .on_hover_text(self.tr(&tip.replace("\\n", "\n")));
                                });
                                self.preference(ui, kind, key, title);
                            })
                        });
                    }
                });
            });
        self.desktop.preferences = open;
    }
    fn preference(&mut self, ui: &mut Ui, kind: &str, key: &str, title: &str) {
        let d = &mut self.desktop;
        let value = &d.config.settings["app"][key];
        let mut next = value.clone();
        match kind {
            _ if key == "preview_default_view_type" => {
                let names = [("auto", "Automatic"), ("last", "Last used")].into_iter().chain(
                    preview::VIEW_NAMES
                        .iter()
                        .map(|v| v.1)
                        .zip(orca_gcode_viewer::widget::VIEWS_MENU.iter().map(|v| v.1)),
                );
                let selected = names.clone().find(|v| v.0 == d.text(key)).map_or("Automatic", |v| v.1);
                ComboBox::from_id_salt(key).selected_text(self.cat.tr(selected)).show_ui(ui, |ui| {
                    for (k, name) in names {
                        if ui.selectable_label(k == d.text(key), self.cat.tr(name)).clicked() {
                            next = json!(k)
                        }
                    }
                });
            }
            "language_combobox" => {
                ComboBox::from_id_salt(key)
                    .selected_text(self.languages.iter().find(|v| v.0 == self.cat.code).map_or("English", |v| v.1))
                    .show_ui(ui, |ui| {
                        for &(code, name) in &self.languages {
                            if ui.selectable_label(code == self.cat.code, name).clicked() {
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
                if ui.button(self.cat.tr("Edit")).clicked() {
                    self.keys = true;
                }
            }
            "button" if !key.is_empty() => {
                if ui.button(self.cat.tr("Clear")).clicked() {
                    if key == "sync_after_load_file_show_flag" {
                        d.config.settings["app"].as_object_mut().unwrap().remove(key);
                        d.dirty = true;
                        return;
                    }
                    next = json!("");
                }
            }
            "checkbox" | "darkmode" | "backup" | "auto_reslice" | "bambu_cloud" => {
                let mut checked =
                    if kind == "bambu_cloud" { d.text(key).split(';').any(|v| v == "bbl") } else { d.flag(key) };
                if ui.checkbox(&mut checked, "").changed() {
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
                if matches!(kind, "backup" | "auto_reslice") {
                    let name = if kind == "backup" { "backup_interval" } else { "auto_slice_change_delay_seconds" };
                    let mut secs = d.number(name, 1);
                    if ui.add_enabled(checked, DragValue::new(&mut secs).range(1..=3600).suffix(" s")).changed() {
                        d.config.settings["app"][name] = json!(secs.to_string());
                        d.dirty = true;
                    }
                }
            }
            "orbit" | "decimal_input" => {
                let mut n = d.text(key).parse::<f64>().unwrap_or(1.);
                if ui.add(DragValue::new(&mut n).speed(0.01).range(0.001..=100.)).changed() {
                    next = json!(n.to_string())
                }
            }
            "input" | "spinctrl" => {
                let mut n = d.number(key, 0);
                if ui.add(DragValue::new(&mut n).range(0..=999)).changed() {
                    next = json!(n.to_string())
                }
            }
            _ if !choices(key).is_empty() => {
                let list = choices(key);
                let stored: &[&str] = match key {
                    "log_severity_level" | "region" => list,
                    "project_load_behaviour" => &["load_all", "ask_when_relevant", "always_ask", "load_geometry_only"],
                    "opengl_realistic_shadows" => &["off", "static", "orbit"],
                    "opengl_antialiasing_samples" => &["0", "2", "4", "8", "16"],
                    "auto_calculate_flush" => &["all", "color change", "disabled"],
                    _ => &["0", "1", "2", "3"],
                };
                let index = stored.iter().position(|&v| v == d.text(key)).unwrap_or_default();
                ComboBox::from_id_salt(key)
                    .selected_text(self.cat.tr(list.get(index).copied().unwrap_or_default()))
                    .show_ui(ui, |ui| {
                        for (i, &text) in list.iter().enumerate() {
                            if ui.selectable_label(i == index, self.cat.tr(text)).clicked() {
                                next = json!(stored[i]);
                            }
                        }
                    });
            }
            "downloads" => {
                let mut text = d.text(key).to_owned();
                if ui.text_edit_singleline(&mut text).changed() {
                    next = json!(text)
                }
            }
            _ => {
                ui.weak(if d.text(key).is_empty() { self.cat.tr("Not available") } else { d.text(key) });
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
            if key.starts_with("preview_") {
                self.preview.apply_preferences(d)
            }
            d.dirty = true;
        }
    }
}

impl App {
    pub fn speed_dial(&mut self, ctx: &Context) {
        if !self.desktop.speed_dial {
            return;
        }
        let mut open = true;
        let mut action = None;
        Window::new(self.tr("Speed Dial")).open(&mut open).collapsible(false).show(ctx, |ui| {
            let input = ui.text_edit_singleline(&mut self.desktop.filter);
            input.request_focus();
            let search = self.desktop.filter.to_lowercase();
            let mut items = shortcuts()
                .filter(|(id, label, _)| self.enabled(id) && self.cat.tr(label).to_lowercase().contains(&search))
                .collect::<Vec<_>>();
            let recent = self
                .desktop
                .text("speed_dial_recent")
                .split(';')
                .take(self.desktop.number("speed_dial_recent_count", 5) as usize)
                .collect::<Vec<_>>();
            items.sort_by_key(|(id, _, _)| recent.iter().position(|name| name == id).unwrap_or(usize::MAX));
            ScrollArea::vertical().max_height(360.).show(ui, |ui| {
                for (i, (id, label, key)) in items.into_iter().enumerate() {
                    if ui.add(Button::new(self.cat.tr(label)).shortcut_text(key)).clicked()
                        || i == 0 && ui.input(|i| i.key_pressed(Key::Enter))
                    {
                        action = Some(id);
                    }
                }
            });
        });
        self.desktop.speed_dial = open && action.is_none() && !ctx.input(|i| i.key_pressed(Key::Escape));
        if let Some(id) = action {
            let recent = std::iter::once(id)
                .chain(self.desktop.text("speed_dial_recent").split(';').filter(|s| !s.is_empty() && *s != id))
                .take(20)
                .collect::<Vec<_>>()
                .join(";");
            self.desktop.config.settings["app"]["speed_dial_recent"] = recent.into();
            self.desktop.dirty = true;
            self.action(id, ctx);
        }
    }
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
