//! Embeddable egui controls for an eframe host. Pass the returned frame to render::Scene.
use super::*;
use egui::{Align2, Area, Button, Color32, ComboBox, Rect, RichText, Ui, Window, vec2};
mod slider;
use slider::Rail;
#[derive(Default)]
pub struct Controls {
    pub settings: Settings,
    pub show_shells: bool,
    pub show_marker: bool,
    pub show_text: bool,
    pub read_only: bool,
    pub has_template: bool,
    pub collapsed: bool,
    pub raw_belt: bool,
    lower: bool,
    jump: bool,
    destination: usize,
    pub one_layer: bool,
    pub lock_icon: Option<egui::Image<'static>>,
    pub tick_icons: [Option<egui::Image<'static>>; 3],
    saved_layer: usize,
    custom: String,
    color: [u8; 3],
    tool: usize,
}
const ROLE_NAMES: [&str; 20] = [
    "Unknown",
    "Inner wall",
    "Outer wall",
    "Overhang wall",
    "Sparse infill",
    "Internal solid infill",
    "Top surface",
    "Ironing",
    "Bridge",
    "Gap infill",
    "Skirt",
    "Support",
    "Support interface",
    "Prime tower",
    "Custom",
    "Bottom surface",
    "Internal bridge",
    "Brim",
    "Support transition",
    "Mixed",
];
fn swatch(ui: &mut Ui, [r, g, b]: Rgb) {
    ui.colored_label(Color32::from_rgb(r, g, b), "■");
}
fn time(t: f32) -> String {
    let s = t as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
// GCodeViewer::update_by_mode and get_view_type_string.
pub const VIEWS_MENU: &[(View, &str)] = &[
    (View::Summary, "Summary"),
    (View::FeatureType, "Line Type"),
    (View::ColorPrint, "Filament"),
    (View::Speed, "Speed"),
    (View::ActualSpeed, "Actual Speed"),
    (View::Acceleration, "Acceleration"),
    (View::Jerk, "Jerk"),
    (View::Height, "Layer Height"),
    (View::Width, "Line Width"),
    (View::VolumetricFlowRate, "Flow"),
    (View::ActualVolumetricFlowRate, "Actual Flow"),
    (View::LayerTimeLinear, "Layer Time"),
    (View::LayerTimeLogarithmic, "Layer Time (log)"),
    (View::FanSpeed, "Fan Speed"),
    (View::Temperature, "Temperature"),
    (View::PressureAdvance, "Pressure Advance"),
];

pub fn usage_table(
    ui: &mut Ui,
    usage: &std::collections::BTreeMap<usize, FilamentUsage>,
    tr: &dyn Fn(&str) -> String,
) -> [f64; 2] {
    let mut grand = [0., 0.];
    egui::Grid::new("Usage").min_col_width(0.).show(ui, |ui| {
        ui.strong(tr("Filament"));
        let show = [0, 1, 2, 3].map(|i| usage.values().any(|row| row.amounts[i][0] != 0.));
        for (title, used) in ["Model", "Support", "Flushed", "Tower"].into_iter().zip(show) {
            if used {
                ui.strong(tr(title));
            }
        }
        ui.strong(tr("Total"));
        ui.end_row();
        for (&tool, row) in usage {
            ui.label((tool + 1).to_string());
            let mut total = [0., 0.];
            for ([m, g], used) in row.amounts.into_iter().zip(show) {
                if used {
                    ui.label(format!("{m:.2} m\n{g:.2} g"));
                }
                total[0] += m;
                total[1] += g;
            }
            grand[0] += total[0];
            grand[1] += total[1];
            ui.label(format!("{:.2} m\n{:.2} g", total[0], total[1]));
            ui.end_row();
        }
    });
    grand
}
impl Controls {
    fn layer_slider(&mut self, ui: &mut Ui, p: &mut Preview, rect: Rect, tr: &dyn Fn(&str) -> String) {
        let s = &mut self.settings;
        let max = p.layers.len() - 1;
        let old = interval(s.layers, 0, max);
        s.layers = old;
        let ctx = ui.ctx().clone();
        let key = |k| {
            !ctx.wants_keyboard_input()
                && ctx.input(|i| {
                    i.key_pressed(k) && !i.modifiers.alt && !i.modifiers.command && i.modifiers.shift == (k == Key::G)
                })
        };
        use egui::Key;
        let lock = Rect::from_center_size(rect.right_bottom() - vec2(24., 24.), vec2(36., 36.));
        let lock_button = if let Some(icon) = self.lock_icon.clone() {
            Button::image(icon).frame(false)
        } else {
            Button::new("▤").selected(self.one_layer)
        };
        let toggle =
            ui.put(lock, lock_button).on_hover_text(format!("{} (L)", tr("One layer"))).clicked() || key(Key::L);
        if p.belt_tilt > 0. && key(Key::B) {
            self.raw_belt = !self.raw_belt;
        }
        if toggle {
            self.one_layer = !self.one_layer;
        }
        if key(Key::C) {
            self.show_text = !self.show_text;
        }
        if key(Key::G) {
            self.jump = true;
            self.destination = old[1] + 1;
        }
        let delta = ui.input(|i| {
            if i.modifiers.alt {
                return 0;
            }
            (i.key_pressed(Key::ArrowUp) as isize - i.key_pressed(Key::ArrowDown) as isize)
                * if i.modifiers.command || i.modifiers.shift { 5 } else { 1 }
        });
        if !ui.ctx().wants_keyboard_input() {
            let k = usize::from(!self.lower || self.one_layer);
            s.layers[k] = s.layers[k].saturating_add_signed(delta).min(max);
            s.layers[0] = s.layers[0].min(s.layers[1]);
        }
        if toggle {
            if self.one_layer {
                if self.saved_layer == 0 || self.saved_layer > max {
                    self.saved_layer = max / 2;
                    s.layers[1] = self.saved_layer;
                } else if s.layers[1] == max {
                    s.layers[1] = self.saved_layer;
                }
            } else {
                self.saved_layer = s.layers[1];
                s.layers = [0, max];
            }
        }
        let rail = Rail::layers(rect, max);
        let response = rail.draw(ui, &mut s.layers, &mut self.lower, self.one_layer);
        let close = (rail.at(s.layers[0]).y - rail.at(s.layers[1]).y) < 34.;
        for k in 0..2 {
            if k == 0 && (self.one_layer || max == 0) {
                continue;
            }
            let n = s.layers[k];
            let offset = if close && !self.one_layer && max != 0 { if k == 0 { 17. } else { -17. } } else { 0. };
            let label = rail
                .label(ui, n, format!("{}\n{:.2}", n + 1, p.layers[n].z), offset)
                .on_hover_text(time(p.layers[n].time[s.stealth as usize]));
            if label.is_pointer_button_down_on() {
                self.lower = k == 0;
            }
            rail.drag_label(&label, &mut s.layers[k]);
            if s.layers[0] > s.layers[1] {
                s.layers[1 - k] = s.layers[k];
            }
        }
        if self.jump {
            Window::new(tr("Jump to layer")).collapsible(false).show(ui.ctx(), |ui| {
                ui.add(egui::DragValue::new(&mut self.destination).range(1..=max + 1));
                if ui.button(tr("OK")).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                    s.layers[1] = self.destination.clamp(1, max + 1) - 1;
                    s.layers[0] = s.layers[0].min(s.layers[1]);
                    self.jump = false;
                }
                if ui.button(tr("Cancel")).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.jump = false;
                }
            });
        }
        if self.one_layer {
            s.layers[0] = s.layers[1];
        }
        if old[1] != s.layers[1] || (delta != 0 && !self.lower && !ctx.wants_keyboard_input()) {
            s.moves = [0, usize::MAX];
        }
        for (&i, tick) in &p.ticks {
            let pos = rail.at(i);
            let scale = slider::SCALE;
            let hover = Rect::from_center_size(pos, vec2(52., 16.) * scale);
            if ui.rect_contains_pointer(hover) {
                let color = if ui.visuals().dark_mode {
                    Color32::from_rgb(65, 65, 71)
                } else {
                    Color32::from_rgb(219, 253, 231)
                };
                for side in [-1., 1.] {
                    ui.painter().rect_filled(
                        Rect::from_center_size(pos + vec2(side * 16., 0.) * scale, vec2(20., 16.) * scale),
                        0.,
                        color,
                    );
                }
                ui.interact(hover, ui.id().with(("tick", i)), egui::Sense::hover())
                    .on_hover_text(format!("{:?} {} {}", tick.kind, tick.color, tick.extra));
            }
            for side in [-1., 1.] {
                ui.painter().line_segment(
                    [pos + vec2(side * 22., 0.) * scale, pos + vec2(side * 14., 0.) * scale],
                    egui::Stroke::new(scale, Color32::from_gray(144)),
                );
            }
            let icon = match tick.kind {
                Command::PausePrint => self.tick_icons[0].as_ref(),
                Command::Custom | Command::Template => self.tick_icons[1].as_ref(),
                _ => None,
            };
            if let Some(icon) = icon {
                icon.paint_at(ui, Rect::from_min_size(pos + vec2(16., -7.) * scale, vec2(14., 14.) * scale));
            }
            if tick.kind == Command::ColorChange
                && let Ok(color) = Color32::from_hex(&tick.color)
            {
                ui.painter().circle_filled(pos - vec2(18., 0.), 4., color);
            }
        }
        let id = s.layers[usize::from(!self.lower || self.one_layer)];
        let l = &p.layers[id];
        let button_pos = rail.at(id) - vec2(0., if self.lower && !self.one_layer { -23. } else { 23. });
        let existing = p.ticks.get(&id);
        let tooltip =
            existing.map_or_else(|| tr("Layer commands"), |t| format!("{:?} {} {}", t.kind, t.color, t.extra));
        let add_button = ui
            .put(
                Rect::from_center_size(button_pos, vec2(20., 20.)),
                if existing.is_some() && !self.read_only {
                    self.tick_icons[2].clone().map_or_else(|| Button::new("−"), Button::image)
                } else {
                    Button::new("+")
                },
            )
            .on_hover_text(tooltip);
        let remove = existing.is_some() && !self.read_only;
        if remove && add_button.clicked() {
            p.ticks.remove(&id);
        }
        let mut menu = |ui: &mut Ui| {
            if remove && ui.button(tr("Remove")).clicked() {
                p.ticks.remove(&id);
                ui.close();
                return;
            }

            if !self.read_only && !p.ticks.contains_key(&id) {
                ui.horizontal(|ui| {
                    ui.color_edit_button_srgb(&mut self.color);
                    ui.add(
                        egui::DragValue::new(&mut self.tool)
                            .range(1..=p.tools.len().max(1))
                            .prefix(format!("{} ", tr("Tool"))),
                    );
                });
                let [r, g, b] = self.color;
                let mut add = |kind, color: String, extra: String| {
                    p.ticks.insert(
                        id,
                        Tick { print_z: l.z.into(), kind, extruder: self.tool.max(1) as u32, color, extra },
                    );
                };
                if ui.button(tr("Add Pause")).clicked() {
                    add(Command::PausePrint, String::new(), String::new());
                    ui.close();
                }
                ui.text_edit_multiline(&mut self.custom);
                if ui.add_enabled(!self.custom.trim().is_empty(), egui::Button::new(tr("Add Custom G-code"))).clicked()
                {
                    add(Command::Custom, String::new(), std::mem::take(&mut self.custom));
                    ui.close();
                }
                if self.has_template && ui.button(tr("Add Custom Template")).clicked() {
                    add(Command::Template, String::new(), String::new());
                    ui.close();
                }
                if ui.button(tr("Color change")).clicked() {
                    add(Command::ColorChange, format!("#{r:02X}{g:02X}{b:02X}"), String::new());
                    ui.close();
                }
            }
            if ui.button(tr("Jump to layer")).clicked() {
                self.jump = true;
                self.destination = id + 1;
                ui.close();
            }
        };
        response.context_menu(&mut menu);
        if !remove {
            egui::Popup::menu(&add_button).show(menu);
        }
    }
    pub fn show(&mut self, ui: &mut Ui, p: &mut Preview) -> Frame {
        self.show_translated(ui, p, &str::to_owned)
    }
    pub fn show_translated(&mut self, ui: &mut Ui, p: &mut Preview, tr: &dyn Fn(&str) -> String) -> Frame {
        if p.layers.is_empty() {
            ui.label(tr("No moves"));
            return Frame::default();
        }
        let rect = ui.max_rect();
        self.layer_slider(ui, p, rect, tr);
        let anchor = rect.right_top() + vec2(-slider::VERTICAL_SLIDER_WINDOW_WIDTH * slider::SCALE, 4.);
        let legend =
            Area::new("Legend".into()).pivot(Align2::RIGHT_TOP).fixed_pos(anchor).movable(false).show(ui.ctx(), |ui| {
                egui::Frame::window(ui.style())
                    .corner_radius(8.)
                    .fill(ui.visuals().window_fill().gamma_multiply(0.8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let s = &mut self.settings;
                            ComboBox::from_id_salt("Preview view")
                                .selected_text(tr(VIEWS_MENU.iter().find(|x| x.0 == s.view).map_or("Tool", |x| x.1)))
                                .show_ui(ui, |ui| {
                                    for &(view, label) in VIEWS_MENU {
                                        ui.selectable_value(&mut s.view, view, tr(label));
                                    }
                                });
                            if ui.button(if self.collapsed { "▼" } else { "▲" }).clicked() {
                                self.collapsed = !self.collapsed;
                            }
                        });
                        if self.collapsed {
                            return;
                        }
                        egui::ScrollArea::vertical().max_height((0.75 * rect.height() - 50.).max(50.)).show(ui, |ui| {
                            let s = &mut self.settings;
                            if p.belt_tilt > 0. {
                                let mut designed = !self.raw_belt;
                                ui.checkbox(&mut designed, tr("Show as designed (B)"));
                                self.raw_belt = !designed;
                            }
                            if p.estimated_seconds(1) > 0. {
                                ui.checkbox(&mut s.stealth, tr("Stealth time"));
                            } else {
                                s.stealth = false;
                            }
                            let mode = s.stealth as usize;
                            if s.view == View::Summary || s.view == View::ColorPrint {
                                usage_table(ui, &p.usage, tr);
                                ui.label(format!("{}   {:.2}", tr("Total cost"), p.total_cost()));
                            }
                            if s.view == View::FeatureType {
                                egui::Grid::new("Line types").min_col_width(0.).spacing(vec2(5., 2.)).show(ui, |ui| {
                                    for col in ["", "Line Type", "Time", "%", "Filament"] {
                                        ui.strong(tr(col));
                                    }
                                    ui.end_row();
                                    for (i, role) in ROLE_NAMES.iter().enumerate().filter(|(i, _)| p.used_roles[*i]) {
                                        swatch(ui, ROLE_COLORS[i]);
                                        let t = p.roles[i][mode];
                                        let (m, g) = p.material[i];
                                        ui.checkbox(&mut s.roles[i], tr(role));
                                        ui.label(time(t));
                                        ui.label(format!(
                                            "{:.1}",
                                            100. * t / p.estimated_seconds(mode).max(f32::EPSILON)
                                        ));
                                        ui.label(format!("{m:.2} m  {g:.2} g"));
                                        ui.end_row();
                                    }
                                });
                            }
                            let (m, g) = p
                                .usage
                                .values()
                                .flat_map(|row| row.amounts)
                                .fold((0., 0.), |(a, b), [m, g]| (a + m, b + g));
                            ui.separator();
                            ui.label(format!(
                                "{}    {}    {}    {}",
                                tr("Estimated time"),
                                time(p.estimated_seconds(mode)),
                                tr("Travel"),
                                time(p.travel[mode])
                            ));
                            if p.prepare[mode] > 0. {
                                ui.label(format!(
                                    "{}    {}    {}    {}",
                                    tr("Prepare time"),
                                    time(p.prepare[mode]),
                                    tr("Model printing time"),
                                    time(p.estimated_seconds(mode) - p.prepare[mode])
                                ));
                            }
                            ui.label(format!("{}    {m:.2} m    {g:.2} g", tr("Filament")));
                            ui.separator();
                            ui.strong(tr("Options"));
                            for (i, k) in OPTIONS.iter().enumerate().filter(|(i, _)| p.used_options[*i]) {
                                ui.horizontal(|ui| {
                                    swatch(ui, OPTION_COLORS[i]);
                                    let stat = p.option_stats[i];
                                    ui.checkbox(
                                        &mut s.options[i],
                                        format!(
                                            "{}  ×{}  {}  {:.2} mm",
                                            tr(match k {
                                                Kind::ToolChange => "Tool Change",
                                                Kind::ColorChange => "Color Change",
                                                Kind::PausePrint => "Pause Print",
                                                Kind::CustomGCode => "Custom G-code",
                                                Kind::Travel => "Travel",
                                                Kind::Wipe => "Wipe",
                                                Kind::Retract => "Retract",
                                                Kind::Unretract => "Unretract",
                                                Kind::Seam => "Seam",
                                                _ => unreachable!(),
                                            }),
                                            stat.count,
                                            time(stat.time[mode]),
                                            stat.distance
                                        ),
                                    );
                                });
                            }
                            if matches!(s.view, View::Summary | View::Tool | View::ColorPrint) {
                                let palette = if s.view == View::Tool { &p.tools } else { &p.colors };
                                for (i, &[r, g, b, _]) in palette.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        swatch(ui, [r, g, b]);
                                        ui.label(format!("{} {}", tr("Filament"), i + 1));
                                    });
                                }
                                ui.checkbox(&mut s.translucent, tr("Translucent filaments"));
                            }
                            ui.checkbox(&mut s.top_layer_only, tr("Scrub top layer only"));
                            ui.checkbox(&mut self.show_shells, tr("Shells"));
                            ui.checkbox(&mut self.show_marker, tr("Tool position"));
                            ui.checkbox(&mut self.show_text, tr("G-code"));
                        });
                    });
            });
        let s = &mut self.settings;
        let mode = s.stealth as usize;
        let mut f = p.frame(s);
        let values = f.range.legend();
        if !self.collapsed && !values.is_empty() {
            Area::new("Scale".into())
                .pivot(Align2::RIGHT_TOP)
                .fixed_pos(legend.response.rect.left_top() - vec2(4., 0.))
                .movable(false)
                .show(ui.ctx(), |ui| {
                    egui::Frame::window(ui.style()).show(ui, |ui| {
                        for (value, c) in values.into_iter().rev() {
                            ui.horizontal(|ui| {
                                swatch(ui, c);
                                let digits = match s.view {
                                    View::PressureAdvance => 3,
                                    View::Height
                                    | View::Width
                                    | View::VolumetricFlowRate
                                    | View::ActualVolumetricFlowRate => 2,
                                    View::Jerk | View::LayerTimeLinear | View::LayerTimeLogarithmic => 1,
                                    _ => 0,
                                };
                                ui.label(format!("{value:.digits$}"));
                            });
                        }
                    });
                });
        }
        let [lo, hi] = f.enabled;
        let layers = s.layers;
        let [mut start, mut end] = f.visible;
        let moves = Rail::moves(rect, hi.saturating_sub(lo));
        let mut local = [0, end.saturating_sub(lo)];
        moves.draw(ui, &mut local, &mut false, true);
        let label = moves.label(ui, local[1], (local[1] + 1).to_string(), 0.);
        moves.drag_label(&label, &mut local[1]);
        end = local[1] + lo;
        start = start.min(end);
        use egui::Key;
        if !ui.ctx().wants_keyboard_input() {
            ui.input(|i| {
                if i.modifiers.alt {
                    return;
                }
                let step = if i.modifiers.command || i.modifiers.shift { 5 } else { 1 };
                if i.key_pressed(Key::Home) && i.modifiers.is_none() {
                    end = lo;
                    start = lo;
                }
                if i.key_pressed(Key::End) && i.modifiers.is_none() {
                    end = hi;
                }
                if i.key_pressed(Key::ArrowLeft) {
                    if end == lo && s.layers[1] > 0 {
                        s.layers[1] -= 1;
                        s.layers[0] = s.layers[0].min(s.layers[1]);
                        start = 0;
                        end = usize::MAX;
                    } else {
                        end = end.saturating_sub(step).max(start);
                    }
                }
                if i.key_pressed(Key::ArrowRight) {
                    if end == hi && s.layers[1] + 1 < p.layers.len() {
                        s.layers[1] += 1;
                        start = 0;
                        end = 0;
                    } else {
                        end = end.saturating_add(step).min(hi);
                    }
                }
                if self.one_layer {
                    s.layers[0] = s.layers[1];
                }
            });
        }
        if [start, end] != f.visible || s.layers != layers {
            self.show_marker |= end != hi;
            s.moves = [start, end];
            f = p.frame(s);
        }
        let end = f.visible[1];
        let v = &p.vertices[end];
        if self.show_marker {
            Window::new(tr("Tool position"))
                .pivot(Align2::CENTER_BOTTOM)
                .fixed_pos(rect.center_bottom() - vec2(0., 55.))
                .title_bar(false)
                .show(ui.ctx(), |ui| {
                    let [x, y, z] = v.position;
                    ui.monospace(format!("X {x:.3}  Y {y:.3}  Z {z:.3} mm"));
                    ui.label(format!("{:.2} mm/s · {}", v.actual_feedrate, time(p.elapsed(end).unwrap()[mode])));
                });
        }
        if self.show_text && v.gcode_id != 0 {
            Window::new(tr("G-code"))
                .title_bar(false)
                .pivot(Align2::RIGHT_TOP)
                .fixed_pos(legend.response.rect.right_bottom() + vec2(0., 6.))
                .show(ui.ctx(), |ui| {
                    ui.set_max_width(340.);
                    let rows = ((rect.bottom() - legend.response.rect.bottom() - 75.) / 40.).clamp(1., 6.) as usize;
                    let line = v.gcode_id as usize;
                    for i in line.saturating_sub(rows).max(1)..=(line + rows).min(p.lines.len()) {
                        let text = RichText::new(format!("{i:>6}  {}", p.lines[i - 1])).monospace();
                        ui.add(
                            egui::Label::new(if i == line {
                                text.background_color(ui.visuals().selection.bg_fill)
                            } else {
                                text
                            })
                            .truncate(),
                        )
                        .on_hover_text(&p.lines[i - 1]);
                    }
                });
        }
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slider_keys() {
        use egui::{Event, Key, Modifiers};
        let file = tempfile::NamedTempFile::new().unwrap();
        let gcode = include_str!("../tests/small.gcode")
            .replace("G1 Z0.2", "; CHANGE_LAYER\nG1 Z0.2")
            .replace(";LAYER_CHANGE", "; CHANGE_LAYER");
        std::fs::write(file.path(), gcode).unwrap();
        let mut preview = Preview::open(file.path(), 1).unwrap();
        let mut controls = Controls::default();
        let ctx = egui::Context::default();
        let mut press = |key, modifiers| {
            let events = [true, false]
                .map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers })
                .to_vec();
            let _ = ctx.run(egui::RawInput { events, modifiers, ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    controls.show(ui, &mut preview);
                });
            });
            (controls.settings.layers, preview.frame(&controls.settings))
        };
        let (layers, home) = press(Key::Home, Modifiers::NONE);
        assert!(layers[1] > 0);
        assert_eq!(home.visible[1], home.enabled[0]);
        let (_, next) = press(Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!(next.visible[1], (home.enabled[0] + 5).min(home.enabled[1]));
        let (_, end) = press(Key::End, Modifiers::NONE);
        assert_eq!(end.visible[1], end.enabled[1]);
        let (lower, f) = press(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(lower[1] + 1, layers[1]);
        assert_eq!(f.visible[1], f.enabled[1]);
        let (upper, f) = press(Key::ArrowRight, Modifiers::NONE);
        assert_eq!(upper, layers);
        assert_eq!(f.visible[1], f.enabled[0]);
        let (single, _) = press(Key::L, Modifiers::NONE);
        assert_eq!(single[0], single[1]);
    }
    #[test]
    fn headless_controls() {
        let mut preview = Preview::open(std::path::Path::new("tests/small.gcode"), 1).unwrap();
        let mut controls = Controls { show_marker: true, show_text: true, ..Default::default() };
        let ctx = egui::Context::default();
        for view in VIEWS {
            controls.settings.view = view;
            let expected = preview.frame(&controls.settings);
            let mut draw = |ui: &mut Ui| {
                let f = controls.show(ui, &mut preview);
                assert_eq!(f.segments, expected.segments);
                assert_eq!(f.colors, expected.colors);
            };
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, &mut draw);
            });
            assert!(!output.shapes.is_empty());
        }
    }
}
