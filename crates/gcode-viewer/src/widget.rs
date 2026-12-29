//! Embeddable egui controls for an eframe host. Pass the returned frame to render::Scene.
use super::*;
use egui::{Color32, ComboBox, RichText, Slider, Ui, Window};
#[cfg(not(feature = "render"))]
use egui_desktop as egui;
#[derive(Default)]
pub struct Controls {
    pub settings: Settings,
    pub show_shells: bool,
    pub show_marker: bool,
    pub show_text: bool,
    one_layer: bool,
    saved_layer: usize,
    custom: String,
    color: [u8; 3],
    tool: usize,
}
fn swatch(ui: &mut Ui, [r, g, b]: Rgb) {
    ui.colored_label(Color32::from_rgb(r, g, b), "■");
}
fn time(t: f32) -> String {
    let s = t as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
impl Controls {
    fn layer_slider(&mut self, ui: &mut Ui, p: &mut Preview) {
        let s = &mut self.settings;
        let max = p.layers.len() - 1;
        let old = interval(s.layers, 0, max);
        s.layers = old;
        if ui.checkbox(&mut self.one_layer, "One layer").changed() {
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
            ui.add(Slider::new(&mut s.layers[0], 0..=hi).text("First layer"));
        }
        let lo = if self.one_layer { 0 } else { s.layers[0] };
        let response = ui.add(Slider::new(&mut s.layers[1], lo..=max).text("Layer"));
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
        ui.label(format!("Layer {} · {:.3} mm · {}", id + 1, l.z, time(l.time[s.stealth as usize])));
        if let Some(tick) = p.ticks.get(&id) {
            if ui
                .horizontal(|ui| {
                    ui.label(format!("{:?} {} {}", tick.kind, tick.color, tick.extra));
                    ui.small_button("Remove").clicked()
                })
                .inner
            {
                p.ticks.remove(&id);
            }
        } else {
            ui.menu_button("Add layer command", |ui| {
                ui.horizontal(|ui| {
                    ui.color_edit_button_srgb(&mut self.color);
                    ui.add(egui::DragValue::new(&mut self.tool).range(1..=p.tools.len().max(1)).prefix("Tool "));
                });
                let [r, g, b] = self.color;
                let mut add = |kind, color: String, extra: String| {
                    p.ticks.insert(
                        id,
                        Tick { print_z: l.z.into(), kind, extruder: self.tool.max(1) as u32, color, extra },
                    );
                };
                for (label, kind) in [
                    ("Color change", Command::ColorChange),
                    ("Pause", Command::PausePrint),
                    ("Template", Command::Template),
                ] {
                    if ui.button(label).clicked() {
                        let color = if kind == Command::ColorChange {
                            format!("#{r:02X}{g:02X}{b:02X}")
                        } else {
                            String::new()
                        };
                        add(kind, color, String::new());
                        ui.close();
                    }
                }
                ui.text_edit_multiline(&mut self.custom);
                if ui.add_enabled(!self.custom.trim().is_empty(), egui::Button::new("Custom G-code")).clicked() {
                    add(Command::Custom, String::new(), std::mem::take(&mut self.custom));
                    ui.close();
                }
            });
        }
    }
    pub fn show(&mut self, ui: &mut Ui, p: &mut Preview) -> Frame {
        if p.layers.is_empty() {
            ui.label("No moves");
            return Frame::default();
        }
        self.layer_slider(ui, p);
        let s = &mut self.settings;
        ComboBox::from_id_salt("Preview view").selected_text(format!("{:?}", s.view)).show_ui(ui, |ui| {
            for view in VIEWS {
                ui.selectable_value(&mut s.view, view, format!("{view:?}"));
            }
        });
        if p.total[1] > 0. {
            ui.checkbox(&mut s.stealth, "Stealth time");
        } else {
            s.stealth = false;
        }
        let mode = s.stealth as usize;
        ui.label(format!("Total {} · Travel {}", time(p.total[mode]), time(p.travel[mode])));
        for (i, role) in ROLES.iter().enumerate().filter(|(i, _)| p.used_roles[*i]) {
            ui.horizontal(|ui| {
                swatch(ui, ROLE_COLORS[i]);
                let t = p.roles[i][mode];
                let (m, g) = p.material[i];
                ui.checkbox(
                    &mut s.roles[i],
                    format!(
                        "{role:?}  {}  {:.1}%  {m:.2} m  {g:.2} g",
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
                    format!("{k:?}  ×{}  {}  {:.2} mm", stat.count, time(stat.time[mode]), stat.distance),
                );
            });
        }
        if matches!(s.view, View::Summary | View::Tool | View::ColorPrint) {
            let palette = if s.view == View::Tool { &p.tools } else { &p.colors };
            for (i, &[r, g, b, _]) in palette.iter().enumerate() {
                ui.horizontal(|ui| {
                    swatch(ui, [r, g, b]);
                    ui.label(format!("Filament {}", i + 1));
                });
            }
            ui.checkbox(&mut s.translucent, "Translucent filaments");
        }
        ui.checkbox(&mut s.top_layer_only, "Scrub top layer only");
        ui.checkbox(&mut self.show_shells, "Shells");
        ui.checkbox(&mut self.show_marker, "Tool position");
        ui.checkbox(&mut self.show_text, "G-code");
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
        ui.add(Slider::new(&mut start, lo..=end).text("First move"));
        ui.add(Slider::new(&mut end, start..=hi).text("Move"));
        if [start, end] != f.visible {
            s.moves = [start, end];
            f = p.frame(s);
        }
        let v = &p.vertices[end];
        if self.show_marker {
            Window::new("Tool position").show(ui.ctx(), |ui| {
                let [x, y, z] = v.position;
                ui.monospace(format!("X {x:.3}  Y {y:.3}  Z {z:.3} mm"));
                ui.label(format!("{:.2} mm/s · {}", v.actual_feedrate, time(p.elapsed(end).unwrap()[mode])));
            });
        }
        if self.show_text && v.gcode_id != 0 {
            Window::new("G-code").show(ui.ctx(), |ui| {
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
            #[cfg(feature = "render")]
            let output = ctx.run_ui(Default::default(), &mut draw);
            #[cfg(not(feature = "render"))]
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, &mut draw);
            });
            assert!(!output.shapes.is_empty());
        }
    }
}
