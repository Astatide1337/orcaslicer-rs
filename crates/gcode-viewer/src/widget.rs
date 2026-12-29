//! Embeddable egui controls for an eframe host. Pass the returned frame to render::Scene.
use super::*;
use egui::{Color32, ComboBox, RichText, Slider, Ui, Window};
#[derive(Default)]
pub struct Controls {
    pub settings: Settings,
    pub show_shells: bool,
    pub show_marker: bool,
    pub show_text: bool,
    pub read_only: bool,
    pub has_template: bool,
    lower: bool,
    jump: bool,
    destination: usize,
    one_layer: bool,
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

fn scrub(ui: &mut Ui, value: &mut usize, range: std::ops::RangeInclusive<usize>, name: &str) -> egui::Response {
    let r = ui.add(
        Slider::new(value, range.clone())
            .custom_formatter(|x, _| format!("{}", x as usize + 1))
            .custom_parser(|x| Some(x.parse::<usize>().ok()?.saturating_sub(1) as f64))
            .text(name),
    );
    if r.hovered() {
        ui.input_mut(|i| {
            let delta = i.raw_scroll_delta.y + i.raw_scroll_delta.x;
            if delta != 0. {
                let step = if i.modifiers.command || i.modifiers.shift { 5 } else { 1 };
                *value =
                    value.saturating_add_signed(delta.signum() as isize * step).clamp(*range.start(), *range.end());
                i.smooth_scroll_delta = egui::Vec2::ZERO;
            }
        });
    }
    r
}

impl Controls {
    fn layer_slider(&mut self, ui: &mut Ui, p: &mut Preview, tr: &dyn Fn(&str) -> String) {
        let s = &mut self.settings;
        let max = p.layers.len() - 1;
        let old = interval(s.layers, 0, max);
        s.layers = old;
        let key = |k| !ui.ctx().wants_keyboard_input() && ui.input(|i| i.key_pressed(k));
        use egui::Key;
        let toggle = key(Key::L);
        if toggle {
            self.one_layer = !self.one_layer;
        }
        if key(Key::C) {
            self.show_text = !self.show_text;
        }
        if key(Key::G) && ui.input(|i| i.modifiers.shift) {
            self.jump = true;
            self.destination = old[1] + 1;
        }
        let delta = ui.input(|i| {
            (i.key_pressed(Key::ArrowUp) as isize - i.key_pressed(Key::ArrowDown) as isize)
                * if i.modifiers.any() { 5 } else { 1 }
        });
        if !ui.ctx().wants_keyboard_input() {
            let k = usize::from(!self.lower || self.one_layer);
            s.layers[k] = s.layers[k].saturating_add_signed(delta).min(max);
            s.layers[0] = s.layers[0].min(s.layers[1]);
        }
        if ui.checkbox(&mut self.one_layer, tr("One layer")).changed() || toggle {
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
        if !self.one_layer {
            let hi = s.layers[1];
            if scrub(ui, &mut s.layers[0], 0..=hi, &tr("First layer")).is_pointer_button_down_on() {
                self.lower = true;
            }
        }
        let lo = if self.one_layer { 0 } else { s.layers[0] };
        let response = scrub(ui, &mut s.layers[1], lo..=max, &tr("Layer"));
        if response.is_pointer_button_down_on() {
            self.lower = false;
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
        if old != s.layers {
            s.moves = [0, usize::MAX];
        }
        for &id in p.ticks.keys().filter(|&&id| id >= lo && id <= max) {
            let x = response.rect.left() + ui.spacing().slider_width * (id - lo) as f32 / (max - lo).max(1) as f32;
            ui.painter().circle_filled(egui::pos2(x, response.rect.bottom()), 2., Color32::ORANGE);
        }
        let id = s.layers[1];
        let l = &p.layers[id];
        ui.label(format!("{} {} · {:.3} mm · {}", tr("Layer"), id + 1, l.z, time(l.time[s.stealth as usize])));
        if let Some(tick) = p.ticks.get(&id)
            && ui
                .horizontal(|ui| {
                    ui.label(format!("{} {} {}", tr(&format!("{:?}", tick.kind)), tick.color, tick.extra));
                    !self.read_only && ui.small_button(tr("Remove")).clicked()
                })
                .inner
        {
            p.ticks.remove(&id);
        }
        let mut menu = |ui: &mut Ui| {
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
        ui.menu_button(tr("Layer commands"), menu);
    }
    pub fn show(&mut self, ui: &mut Ui, p: &mut Preview) -> Frame {
        self.show_translated(ui, p, &str::to_owned)
    }
    pub fn show_translated(&mut self, ui: &mut Ui, p: &mut Preview, tr: &dyn Fn(&str) -> String) -> Frame {
        if p.layers.is_empty() {
            ui.label(tr("No moves"));
            return Frame::default();
        }
        self.layer_slider(ui, p, tr);
        let s = &mut self.settings;
        ComboBox::from_id_salt("Preview view")
            .selected_text(tr(VIEWS_MENU.iter().find(|x| x.0 == s.view).map_or("Tool", |x| x.1)))
            .show_ui(ui, |ui| {
                for &(view, label) in VIEWS_MENU {
                    ui.selectable_value(&mut s.view, view, tr(label));
                }
            });
        if p.total[1] > 0. {
            ui.checkbox(&mut s.stealth, tr("Stealth time"));
        } else {
            s.stealth = false;
        }
        let mode = s.stealth as usize;
        ui.label(format!("{} {} · {} {}", tr("Total"), time(p.total[mode]), tr("Travel"), time(p.travel[mode])));
        for (i, role) in ROLE_NAMES.iter().enumerate().filter(|(i, _)| p.used_roles[*i]) {
            ui.horizontal(|ui| {
                swatch(ui, ROLE_COLORS[i]);
                let role = tr(role);
                let t = p.roles[i][mode];
                let (m, g) = p.material[i];
                ui.checkbox(
                    &mut s.roles[i],
                    format!(
                        "{role}  {}  {:.1}%  {m:.2} m  {g:.2} g",
                        time(t),
                        100. * t / p.total[mode].max(f32::EPSILON)
                    ),
                );
            });
        }
        for (i, k) in OPTIONS.iter().enumerate().filter(|(i, _)| p.used_options[*i]) {
            ui.horizontal(|ui| {
                swatch(ui, OPTION_COLORS[i]);
                let stat = p.option_stats[i];
                ui.checkbox(
                    &mut s.options[i],
                    format!(
                        "{}  ×{}  {}  {:.2} mm",
                        tr(&format!("{k:?}")),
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
        let mut f = p.frame(s);
        for (value, c) in f.range.legend().into_iter().rev() {
            ui.horizontal(|ui| {
                swatch(ui, c);
                let digits = match s.view {
                    View::PressureAdvance => 3,
                    View::Height | View::Width | View::VolumetricFlowRate | View::ActualVolumetricFlowRate => 2,
                    View::Jerk | View::LayerTimeLinear | View::LayerTimeLogarithmic => 1,
                    _ => 0,
                };
                ui.label(format!("{value:.digits$}"));
            });
        }
        let [lo, hi] = f.enabled;
        let [mut start, mut end] = f.visible;
        scrub(ui, &mut start, lo..=end, &tr("First move"));
        scrub(ui, &mut end, start..=hi, &tr("Move"));
        use egui::Key;
        if !ui.ctx().wants_keyboard_input() {
            ui.input(|i| {
                let step = if i.modifiers.any() { 5 } else { 1 };
                if i.key_pressed(Key::Home) {
                    end = lo;
                    start = lo;
                }
                if i.key_pressed(Key::End) {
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
        if [start, end] != f.visible {
            s.moves = [start, end];
            f = p.frame(s);
        }
        let end = f.visible[1];
        let v = &p.vertices[end];
        if self.show_marker {
            Window::new(tr("Tool position")).show(ui.ctx(), |ui| {
                let [x, y, z] = v.position;
                ui.monospace(format!("X {x:.3}  Y {y:.3}  Z {z:.3} mm"));
                ui.label(format!("{:.2} mm/s · {}", v.actual_feedrate, time(p.elapsed(end).unwrap()[mode])));
            });
        }
        if self.show_text && v.gcode_id != 0 {
            Window::new(tr("G-code")).show(ui.ctx(), |ui| {
                let line = v.gcode_id as usize;
                for i in line.saturating_sub(6).max(1)..=(line + 6).min(p.lines.len()) {
                    let text = RichText::new(format!("{i:>6}  {}", p.lines[i - 1])).monospace();
                    ui.label(if i == line { text.background_color(ui.visuals().selection.bg_fill) } else { text });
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
