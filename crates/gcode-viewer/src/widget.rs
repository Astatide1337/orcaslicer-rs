//! Embeddable egui controls for an eframe host. Pass the returned frame to render::Scene.
use super::*;
use egui::{Align2, Area, Button, Color32, Rect, Ui, Window, vec2};
use std::sync::Arc;
mod legend;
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
    pub icons: [Option<egui::Image<'static>>; 5],
    pub one_layer: bool,
    /// Lengths in inches and weights in ounces.
    pub inches: bool,
    /// The names of the presets in a file that was opened on its own.
    pub ids: Option<Vec<(String, String)>>,
    pub lock_icon: Option<egui::Image<'static>>,
    pub tick_icons: [Option<egui::Image<'static>>; 3],
    saved_layer: usize,
    custom: String,
    color: [u8; 3],
    tool: usize,
    cached: Option<(Settings, Arc<Frame>)>,
    move_ends: Option<([usize; 2], Vec<usize>)>,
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
    "Internal Bridge",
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
        let lock = Rect::from_center_size(rect.right_bottom() - vec2(28., 28.), vec2(36., 36.));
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
        for k in 0..2 {
            if k == 0 && (self.one_layer || max == 0) {
                continue;
            }
            let n = s.layers[k];
            let offset = if self.one_layer || max == 0 {
                0.
            } else if k == 0 {
                19.
            } else {
                -19.
            };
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
        let button_pos = rail.at(id);
        let existing = p.ticks.get(&id);
        let tooltip =
            existing.map_or_else(|| tr("Layer commands"), |t| format!("{:?} {} {}", t.kind, t.color, t.extra));
        let remove = existing.is_some() && !self.read_only;
        let add_button = (!self.read_only).then(|| {
            let rect = Rect::from_center_size(
                button_pos - vec2(0., if self.lower && !self.one_layer { -17. } else { 17. }),
                vec2(18., 18.),
            );
            let r = ui.interact(rect, ui.id().with("layer command"), egui::Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &tooltip));
            if r.has_focus()
                || ui.rect_contains_pointer(Rect::from_center_size(button_pos, vec2(26., 55.)))
                || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r))
            {
                let stroke = egui::Stroke::new(1., Color32::WHITE);
                ui.painter().circle_filled(rect.center(), 6., Color32::from_rgb(0, 150, 136));
                if remove && let Some(icon) = &self.tick_icons[2] {
                    icon.paint_at(ui, rect.shrink(2.));
                } else {
                    let c = rect.center();
                    ui.painter().line_segment([c - vec2(3., 0.), c + vec2(3., 0.)], stroke);
                    if !remove {
                        ui.painter().line_segment([c - vec2(0., 3.), c + vec2(0., 3.)], stroke);
                    }
                }
            }
            r.on_hover_text(tooltip)
        });
        if remove && add_button.as_ref().is_some_and(egui::Response::clicked) {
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
        if !remove && let Some(add_button) = add_button {
            egui::Popup::menu(&add_button).show(menu);
        }
    }
    pub fn show(&mut self, ui: &mut Ui, p: &mut Preview) -> Frame {
        self.show_translated(ui, p, &str::to_owned)
    }
    pub fn show_translated(&mut self, ui: &mut Ui, p: &mut Preview, tr: &dyn Fn(&str) -> String) -> Frame {
        self.invalidate();
        let frame = self.show_cached(ui, p, tr);
        self.invalidate();
        Arc::unwrap_or_clone(frame)
    }

    pub fn invalidate(&mut self) {
        self.cached = None;
        self.move_ends = None;
    }

    fn frame(&mut self, p: &Preview) -> Arc<Frame> {
        let s = &self.settings;
        let (key, frame) = self.cached.get_or_insert_with(|| (s.clone(), Arc::new(p.frame(s))));
        if key != s {
            *key = s.clone();
            *frame = Arc::new(p.frame(s));
        }
        Arc::clone(frame)
    }

    /// Reuses the prepared paths until the settings change. Invalidate after replacing the preview or its vertices.
    pub fn show_cached(&mut self, ui: &mut Ui, p: &mut Preview, tr: &dyn Fn(&str) -> String) -> Arc<Frame> {
        if p.layers.is_empty() {
            ui.label(tr("No moves"));
            return Arc::default();
        }
        let rect = ui.max_rect();
        self.layer_slider(ui, p, rect, tr);
        let anchor = rect.right_top() + vec2(-slider::VERTICAL_SLIDER_WINDOW_WIDTH * slider::SCALE, 4.);
        let current = self.frame(p);
        let legend = self.legend(ui, p, rect, anchor, &current.range, tr);
        let mut f = self.frame(p);
        let s = &mut self.settings;
        let mode = s.stealth as usize;
        let [lo, hi] = f.enabled;
        let layers = s.layers;
        let [mut start, mut end] = f.visible;
        // G2/G3 expansion can produce several consecutive vertices for a single source move.
        if self.move_ends.as_ref().is_none_or(|(range, _)| *range != f.enabled) {
            let ends = (lo..=hi).filter(|&i| i == hi || p.vertices[i].gcode_id != p.vertices[i + 1].gcode_id).collect();
            self.move_ends = Some((f.enabled, ends));
        }
        let ends = &self.move_ends.as_ref().unwrap().1;
        let moves = Rail::moves(rect, ends.len() - 1);
        let value = ends.partition_point(|&i| i < end);
        let mut local = [0, value];
        let rail = moves.draw(ui, &mut local, &mut false, true);
        let label = moves.label(ui, local[1], local[1].to_string(), 0.);
        moves.drag_label(&label, &mut local[1]);
        if local[1] != value || rail.clicked() || rail.dragged() {
            end = ends[local[1]];
        }
        start = start.min(end);
        use egui::Key;
        if !ui.ctx().wants_keyboard_input() {
            ui.input(|i| {
                if i.modifiers.alt {
                    return;
                }
                let step = if i.modifiers.command || i.modifiers.shift { 5 } else { 1 };
                if i.key_pressed(Key::Home) && i.modifiers.is_none() {
                    end = ends[0];
                    start = lo;
                }
                if i.key_pressed(Key::End) && i.modifiers.is_none() {
                    end = hi;
                }
                if i.key_pressed(Key::ArrowLeft) {
                    if end <= ends[0] && s.layers[1] > 0 {
                        s.layers[1] -= 1;
                        s.layers[0] = s.layers[0].min(s.layers[1]);
                        start = 0;
                        end = usize::MAX;
                    } else {
                        let at = ends.partition_point(|&i| i < end);
                        end = ends[at.saturating_sub(step)].max(start);
                    }
                }
                if i.key_pressed(Key::ArrowRight) {
                    if end == hi && s.layers[1] + 1 < p.layers.len() {
                        s.layers[1] += 1;
                        start = 0;
                        end = 0;
                    } else {
                        let at = ends.partition_point(|&i| i < end);
                        end = ends[(at + step).min(ends.len() - 1)];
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
            f = self.frame(p);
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
            legend::gcode_window(ui, p, v.gcode_id as usize, legend.right_bottom(), rect);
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
        let ids: Vec<_> = preview.vertices.iter().map(|v| v.gcode_id).collect();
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
        // The keys step from one line of the file to the next.
        let line = |i: usize| ids[i];
        let mut lines: Vec<_> = (home.enabled[0]..=home.enabled[1]).map(line).collect();
        lines.dedup();
        let (_, next) = press(Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!(line(next.visible[1]), lines[5.min(lines.len() - 1)]);
        let (_, next) = press(Key::ArrowLeft, Modifiers::NONE);
        assert_eq!(line(next.visible[1]), lines[4.min(lines.len() - 2)]);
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
